use std::collections::{HashMap, HashSet};

use arch_schema::{Opening, OpeningKind, Point2, Segment2, Wall, WallRole};
use rstar::{RTree, AABB};

use crate::spatial::{
    build_segment_rtree, compute_segment_splits_rtree, IndexedEdge, IndexedPoint, SpatialNodePool,
};

/// 建筑构造上下文：为平面半边图重建提供图纸中的结构与构造语义线索
pub struct ArchContext<'a> {
    /// 顶层实线墙段（已排除虚线梁、嵌套块内部线与 4cm 保温贴片）
    pub solid_wall_segs: &'a [(String, Segment2)],
    /// 顶层虚线（ACAD_ISO / DASH / 原始梁线）：严禁进入落地实墙，用于重建顶面下挂结构梁
    pub dashed_segs: &'a [(String, Segment2)],
    /// 实心填充多边形（IHY-column hatch / SOLID）：精准识别不可拆承重剪力墙与构造柱
    pub structural_hatches: &'a [Vec<Point2>],
    /// 飘窗轮廓矩形 (min, max)：用于生成飘窗底座台板 + 顶板降板，并校正飘窗窗台标高
    pub bay_window_boxes: &'a [(Point2, Point2)],
    /// 空调格栅线：辅助区分室外空调机位与室内烟道/包立管
    pub ac_louver_segs: &'a [Segment2],
    /// 图纸中的「A C / AC / 空调」文字标记中心点：权威界定空调机位（AcLedge），绝不误判为烟道或实墙
    pub ac_markers: &'a [Point2],
    /// 下水落水管圆心：精准识别厨房/卫生间包立管全高实心竖井
    pub pipe_circles: &'a [Point2],
}

/// 基于平面半边图拓扑（Planar Half-Edge Face Extraction）+ 建筑构造语义分类的室内三维重建引擎：
/// 1. 构造柱/剪力墙（StructuralColumn）：绑定 SOLID HATCH，与普通隔墙分组合并，零缝隙且防误拆
/// 2. 普通隔墙（Wall）：通过消除内部相反半边合并为无缝、零重叠截面
/// 3. 烟道/包立管（Flue）：识别室内对角叉小竖井与落水管套框，合并为实心全高封闭竖井（不再中空）
/// 4. 飘窗（BayWindowSill + BayWindowSoffit）：生成 0~0.50m 实体台座 + 2.25m~层高顶板降板
/// 5. 空调板（AcLedge）：识别室外 X 叉号设备平台，生成低矮悬挑机位板，不砌室外假房间
/// 6. 顶面结构梁（Beam）：由平行成对虚线自动重建为天花板下挂 380mm 结构梁，下方完全贯通
/// 7. 门窗过梁（Lintel）：门洞/推拉门/窗洞上方与两侧实墙同厚齐平
pub fn extract_walls_planar(
    ctx: &ArchContext<'_>,
    openings: &[Opening],
    default_height_m: f64,
) -> (Vec<Wall>, Vec<Opening>, Vec<Vec<Point2>>) {
    // 1. 分离实线正交墙段与对角斜线（对角斜线用于区分烟道 vs 室外空调板）
    let mut ortho_segs: Vec<Segment2> = Vec::new();
    let mut diag_segs: Vec<Segment2> = Vec::new();

    for (_, s) in ctx.solid_wall_segs {
        let len = s.length();
        if len < 0.002 {
            continue;
        }
        let dx = (s.end.x - s.start.x).abs();
        let dy = (s.end.y - s.start.y).abs();
        let deg = dy.atan2(dx).to_degrees();
        if deg > 10.0 && deg < 80.0 {
            diag_segs.push(*s);
        } else {
            ortho_segs.push(*s);
        }
    }

    if ortho_segs.is_empty() {
        return (Vec::new(), Vec::new(), Vec::new());
    }

    // 2. 精确求交与 T 字打断（6mm 容差，R-Tree O(N log N) 空间加速）
    let n = ortho_segs.len();
    let split_ts = compute_segment_splits_rtree(&ortho_segs, 0.006);

    // 3. 节点归并建图（8mm 网格哈希 O(1) 吸附）
    let mut node_pool = SpatialNodePool::new(0.008);

    let mut edges: HashSet<(usize, usize)> = HashSet::new();
    for i in 0..n {
        let mut ts = split_ts[i].clone();
        ts.sort_by(|a, b| a.total_cmp(b));
        let a1 = ortho_segs[i].start;
        let a2 = ortho_segs[i].end;
        for w in ts.windows(2) {
            if w[1] - w[0] < 1e-4 {
                continue;
            }
            let p0 = Point2::new(a1.x + w[0] * (a2.x - a1.x), a1.y + w[0] * (a2.y - a1.y));
            let p1 = Point2::new(a1.x + w[1] * (a2.x - a1.x), a1.y + w[1] * (a2.y - a1.y));
            let u = node_pool.get_or_insert(p0);
            let v = node_pool.get_or_insert(p1);
            if u != v {
                edges.insert((u.min(v), u.max(v)));
            }
        }
    }
    let mut nodes = node_pool.into_nodes();

    // 3.5 L 形墙体漏封内边自动闭合（R-Tree 加速：仅查询 1.05m 邻域候选节点与平行墙边）
    let mut adj: HashMap<usize, HashSet<usize>> = HashMap::new();
    for &(u, v) in &edges {
        adj.entry(u).or_default().insert(v);
        adj.entry(v).or_default().insert(u);
    }
    let node_rtree: RTree<IndexedPoint> = RTree::bulk_load(
        nodes
            .iter()
            .enumerate()
            .map(|(idx, &pt)| IndexedPoint { idx, pt })
            .collect(),
    );
    let edge_rtree: RTree<IndexedEdge> = RTree::bulk_load(
        edges
            .iter()
            .map(|&(u, v)| IndexedEdge {
                u,
                v,
                p0: nodes[u],
                p1: nodes[v],
            })
            .collect(),
    );
    let mut extra_close_edges: Vec<(usize, usize)> = Vec::new();
    let d1_leaves: Vec<(usize, usize)> = adj
        .iter()
        .filter(|(_, nbrs)| nbrs.len() == 1)
        .map(|(&u, nbrs)| (u, *nbrs.iter().next().unwrap()))
        .collect();
    for (u, v) in d1_leaves {
        let pu = nodes[u];
        let pv = nodes[v];
        let edge_vert = (pv.y - pu.y).abs() > (pv.x - pu.x).abs();
        let dir_sign = if edge_vert {
            (pv.y - pu.y).signum()
        } else {
            (pv.x - pu.x).signum()
        };
        // 向垂直方向寻找已有节点 w（距离 0.08..1.05m），且在 u->v 同侧 0.10..0.30m 处存在平行实墙对边
        let cand_env = if edge_vert {
            AABB::from_corners([pu.x - 1.06, pu.y - 0.02], [pu.x + 1.06, pu.y + 0.02])
        } else {
            AABB::from_corners([pu.x - 0.02, pu.y - 1.06], [pu.x + 0.02, pu.y + 1.06])
        };
        let aligned_nodes: Vec<(usize, Point2)> = node_rtree
            .locate_in_envelope_intersecting(&cand_env)
            .map(|ip| (ip.idx, ip.pt))
            .collect();

        let mut best_w: Option<(f64, usize)> = None;
        for &(w, pw) in &aligned_nodes {
            if w == u || w == v {
                continue;
            }
            let (aligned, dist) = if edge_vert {
                ((pw.y - pu.y).abs() < 0.015, (pw.x - pu.x).abs())
            } else {
                ((pw.x - pu.x).abs() < 0.015, (pw.y - pu.y).abs())
            };
            if !aligned || dist < 0.08 || dist > 1.05 {
                continue;
            }
            // 严格平面图守卫：禁止跨过任何中间节点或与已有边重合，确保 100% 严格平面性！
            let (lo, hi) = if edge_vert {
                (pu.x.min(pw.x), pu.x.max(pw.x))
            } else {
                (pu.y.min(pw.y), pu.y.max(pw.y))
            };
            let crosses_node = aligned_nodes.iter().any(|&(k, pk)| {
                if k == u || k == w {
                    return false;
                }
                if edge_vert {
                    (pk.y - pu.y).abs() < 0.015 && pk.x > lo + 0.01 && pk.x < hi - 0.01
                } else {
                    (pk.x - pu.x).abs() < 0.015 && pk.y > lo + 0.01 && pk.y < hi - 0.01
                }
            });
            if crosses_node || edges.contains(&(u.min(w), u.max(w))) {
                continue;
            }
            // R-Tree 局部查询在 u->v 同侧 100~300mm 处的平行实墙对边
            let par_env = if edge_vert {
                let y_a = pu.y + dir_sign * 0.09;
                let y_b = pu.y + dir_sign * 0.31;
                AABB::from_corners([lo - 0.02, y_a.min(y_b)], [hi + 0.02, y_a.max(y_b)])
            } else {
                let x_a = pu.x + dir_sign * 0.09;
                let x_b = pu.x + dir_sign * 0.31;
                AABB::from_corners([x_a.min(x_b), lo - 0.02], [x_a.max(x_b), hi + 0.02])
            };
            let mut ov_sum = 0.0_f64;
            for ie in edge_rtree.locate_in_envelope_intersecting(&par_env) {
                let pa = ie.p0;
                let pb = ie.p1;
                if edge_vert {
                    if (pa.y - pb.y).abs() > 0.015 {
                        continue;
                    }
                    let dy = (pa.y - pu.y) * dir_sign;
                    if (0.10..=0.30).contains(&dy) {
                        let e_lo = pa.x.min(pb.x);
                        let e_hi = pa.x.max(pb.x);
                        ov_sum += (e_hi.min(hi) - e_lo.max(lo)).max(0.0);
                    }
                } else {
                    if (pa.x - pb.x).abs() > 0.015 {
                        continue;
                    }
                    let dx = (pa.x - pu.x) * dir_sign;
                    if (0.10..=0.30).contains(&dx) {
                        let e_lo = pa.y.min(pb.y);
                        let e_hi = pa.y.max(pb.y);
                        ov_sum += (e_hi.min(hi) - e_lo.max(lo)).max(0.0);
                    }
                }
            }
            if ov_sum >= dist * 0.50 && best_w.map_or(true, |(bd, _)| dist < bd) {
                best_w = Some((dist, w));
            }
        }
        if let Some((_, w)) = best_w {
            extra_close_edges.push((u, w));
        }
    }
    for (u, w) in extra_close_edges {
        edges.insert((u.min(w), u.max(w)));
        adj.entry(u).or_default().insert(w);
        adj.entry(w).or_default().insert(u);
    }

    // 3.6 封闭双线实墙端头漏画的墙垛封口线（如窗洞/门洞两侧双线墙未封口时，两个同向平行悬挂端点间距 90~340mm）
    let rem_leaves: Vec<(usize, usize)> = adj
        .iter()
        .filter(|(_, nbrs)| nbrs.len() == 1)
        .map(|(&u, nbrs)| (u, *nbrs.iter().next().unwrap()))
        .collect();
    let mut cap_pairs: Vec<(usize, usize)> = Vec::new();
    let mut used_leaf: HashSet<usize> = HashSet::new();
    for i in 0..rem_leaves.len() {
        let (u, vu) = rem_leaves[i];
        if used_leaf.contains(&u) {
            continue;
        }
        let pu = nodes[u];
        let pvu = nodes[vu];
        let du_x = pvu.x - pu.x;
        let du_y = pvu.y - pu.y;
        let du_len = (du_x * du_x + du_y * du_y).sqrt();
        if du_len < 0.05 {
            continue;
        }
        let u_vert = du_y.abs() > du_x.abs();
        let u_sign = if u_vert { du_y.signum() } else { du_x.signum() };
        let mut best_j: Option<(f64, usize)> = None;
        for j in (i + 1)..rem_leaves.len() {
            let (w, vw) = rem_leaves[j];
            if used_leaf.contains(&w) || w == u || w == vu {
                continue;
            }
            let pw = nodes[w];
            let pvw = nodes[vw];
            let dw_x = pvw.x - pw.x;
            let dw_y = pvw.y - pw.y;
            let dw_len = (dw_x * dw_x + dw_y * dw_y).sqrt();
            if dw_len < 0.05 {
                continue;
            }
            let w_vert = dw_y.abs() > dw_x.abs();
            if w_vert != u_vert {
                continue;
            }
            let w_sign = if w_vert { dw_y.signum() } else { dw_x.signum() };
            if w_sign != u_sign {
                continue;
            }
            let (along_diff, perp_dist) = if u_vert {
                ((pw.y - pu.y).abs(), (pw.x - pu.x).abs())
            } else {
                ((pw.x - pu.x).abs(), (pw.y - pu.y).abs())
            };
            // 两平行壁端点间距 90~340mm（标准 100/120/200/240/280mm 墙厚），端面错位 <= 16cm
            if (0.09..=0.34).contains(&perp_dist) && along_diff <= 0.16 {
                let cost = perp_dist + along_diff * 2.0;
                if best_j.map_or(true, |(bc, _)| cost < bc) {
                    best_j = Some((cost, w));
                }
            }
        }
        if let Some((_, w)) = best_j {
            used_leaf.insert(u);
            used_leaf.insert(w);
            cap_pairs.push((u, w));
        }
    }
    for (u, w) in cap_pairs {
        edges.insert((u.min(w), u.max(w)));
        adj.entry(u).or_default().insert(w);
        adj.entry(w).or_default().insert(u);
    }

    // 3.7 封闭 L 形正交转角漏封窗垛（当水平墙线端点与竖直外墙线端点呈 90° 正交敞口、
    // 沿各自前向延伸 40~340mm 恰好相交于同一外角点 P_corner 时，自动补全角点与两条短边，
    // 防止因窗洞封口线落在其他图层导致整段 L 形入户墙被悬挂枝条裁剪误删！）
    let rem_leaves2: Vec<(usize, usize)> = adj
        .iter()
        .filter(|(_, nbrs)| nbrs.len() == 1)
        .map(|(&u, nbrs)| (u, *nbrs.iter().next().unwrap()))
        .collect();
    let mut corner_additions: Vec<(usize, usize, Point2)> = Vec::new();
    let mut used_l2: HashSet<usize> = HashSet::new();
    for i in 0..rem_leaves2.len() {
        let (u, vu) = rem_leaves2[i];
        if used_l2.contains(&u) {
            continue;
        }
        let pu = nodes[u];
        let pvu = nodes[vu];
        let u_vert = (pvu.y - pu.y).abs() > (pvu.x - pu.x).abs();
        // 从邻居 vu 指向悬挂端点 u 的「前向延伸方向」
        let u_fwd = if u_vert {
            (pu.y - pvu.y).signum()
        } else {
            (pu.x - pvu.x).signum()
        };
        let mut best_j: Option<(f64, usize, Point2)> = None;
        for j in (i + 1)..rem_leaves2.len() {
            let (w, vw) = rem_leaves2[j];
            if used_l2.contains(&w) || w == u || w == vu {
                continue;
            }
            let pw = nodes[w];
            let pvw = nodes[vw];
            let w_vert = (pvw.y - pw.y).abs() > (pvw.x - pw.x).abs();
            if w_vert == u_vert {
                continue;
            }
            let w_fwd = if w_vert {
                (pw.y - pvw.y).signum()
            } else {
                (pw.x - pvw.x).signum()
            };
            // 计算两条正交射线交点 P_corner
            let (corner, dist_u, dist_w) = if u_vert {
                let c = Point2::new(pu.x, pw.y);
                (c, (c.y - pu.y) * u_fwd, (c.x - pw.x) * w_fwd)
            } else {
                let c = Point2::new(pw.x, pu.y);
                (c, (c.x - pu.x) * u_fwd, (c.y - pw.y) * w_fwd)
            };
            if (0.04..=0.34).contains(&dist_u) && (0.04..=0.34).contains(&dist_w) {
                let cost = dist_u + dist_w;
                if best_j.map_or(true, |(bc, _, _)| cost < bc) {
                    best_j = Some((cost, w, corner));
                }
            }
        }
        if let Some((_, w, corner)) = best_j {
            used_l2.insert(u);
            used_l2.insert(w);
            corner_additions.push((u, w, corner));
        }
    }
    for (u, w, corner) in corner_additions {
        // 复用或新建外角节点，连成 (u, c) + (c, w)
        let c_idx = nodes
            .iter()
            .position(|&p| p.dist(corner) < 0.015)
            .unwrap_or_else(|| {
                let id = nodes.len();
                nodes.push(corner);
                id
            });
        for (a, b) in [(u, c_idx), (c_idx, w)] {
            if a != b {
                edges.insert((a.min(b), a.max(b)));
                adj.entry(a).or_default().insert(b);
                adj.entry(b).or_default().insert(a);
            }
        }
    }

    // 4. 迭代裁剪剩余悬挂枝条（degree <= 1）
    loop {
        let leaves: Vec<usize> = adj
            .iter()
            .filter(|(_, nbrs)| nbrs.len() <= 1)
            .map(|(&u, _)| u)
            .collect();
        if leaves.is_empty() {
            break;
        }
        for u in leaves {
            if let Some(nbrs) = adj.remove(&u) {
                for v in nbrs {
                    if let Some(vn) = adj.get_mut(&v) {
                        vn.remove(&u);
                    }
                }
            }
        }
    }

    // 5. 半边角度遍历提取全部极小逆时针闭合面
    let mut out_sorted: HashMap<usize, Vec<usize>> = HashMap::new();
    for (&u, nbrs) in &adj {
        let mut list: Vec<usize> = nbrs.iter().copied().collect();
        let pu = nodes[u];
        list.sort_by(|&a, &b| {
            let ang_a = (nodes[a].y - pu.y).atan2(nodes[a].x - pu.x);
            let ang_b = (nodes[b].y - pu.y).atan2(nodes[b].x - pu.x);
            ang_a.total_cmp(&ang_b)
        });
        out_sorted.insert(u, list);
    }

    let mut visited: HashSet<(usize, usize)> = HashSet::new();
    let mut structural_faces: Vec<Vec<usize>> = Vec::new();
    let mut partition_faces: Vec<Vec<usize>> = Vec::new();
    let mut flue_faces: Vec<Vec<usize>> = Vec::new();
    let mut ac_ledge_faces: Vec<Vec<Point2>> = Vec::new();
    let mut window_wall_faces: Vec<(Vec<Point2>, f64, f64)> = Vec::new();
    let mut extra_openings: Vec<Opening> = Vec::new();
    let mut matched_hatch_indices: HashSet<usize> = HashSet::new();

    // 收集候选极小面，先初步分类，再把紧贴烟道/包立管核心的薄套壳一并归入烟道
    struct RawFace {
        nodes: Vec<usize>,
        pts: Vec<Point2>,
        area: f64,
        eff_thick: f64,
        bw: f64,
        bh: f64,
        centroid: Point2,
        has_x: bool,
        has_pipe: bool,
        near_ac_louver: bool,
        has_ac_marker: bool,
    }
    let mut raw_faces: Vec<RawFace> = Vec::new();

    for (&u, nbrs) in &adj {
        for &v in nbrs {
            if visited.contains(&(u, v)) {
                continue;
            }
            let mut face_nodes: Vec<usize> = Vec::new();
            let mut cur = (u, v);
            while !visited.contains(&cur) {
                visited.insert(cur);
                face_nodes.push(cur.0);
                let ns = &out_sorted[&cur.1];
                let pos = ns.iter().position(|&x| x == cur.0).unwrap_or(0);
                let nxt = ns[(pos + ns.len() - 1) % ns.len()];
                cur = (cur.1, nxt);
                if face_nodes.len() > 600 {
                    break;
                }
            }
            if face_nodes.len() < 3 {
                continue;
            }
            let pts: Vec<Point2> = face_nodes.iter().map(|&id| nodes[id]).collect();
            let area = signed_area(&pts);
            if area <= 0.003 {
                continue;
            }
            let perim = perimeter(&pts);
            let eff_thick = 2.0 * area / perim.max(1e-6);
            let (min_x, min_y, max_x, max_y) = bbox_of(&pts);
            let bw = max_x - min_x;
            let bh = max_y - min_y;
            let centroid = Point2::new((min_x + max_x) * 0.5, (min_y + max_y) * 0.5);

            let has_x = diag_segs.iter().any(|d| {
                let mid = Point2::new((d.start.x + d.end.x) * 0.5, (d.start.y + d.end.y) * 0.5);
                point_in_poly(mid, &pts)
            });
            let has_pipe = ctx.pipe_circles.iter().any(|&c| point_in_poly(c, &pts));
            let near_ac_louver = ctx.ac_louver_segs.iter().any(|ls| {
                let mid = Point2::new((ls.start.x + ls.end.x) * 0.5, (ls.start.y + ls.end.y) * 0.5);
                mid.x >= min_x - 0.12
                    && mid.x <= max_x + 0.12
                    && mid.y >= min_y - 0.12
                    && mid.y <= max_y + 0.12
            });

            let has_ac_marker = ctx.ac_markers.iter().any(|&m| point_in_poly(m, &pts));

            raw_faces.push(RawFace {
                nodes: face_nodes,
                pts,
                area,
                eff_thick,
                bw,
                bh,
                centroid,
                has_x,
                has_pipe,
                near_ac_louver,
                has_ac_marker,
            });
        }
    }

    // 预扫描 1：识别「烟道/包立管核心面」外包框（凡含 A C 空调标记的面绝不归入烟道）
    let mut flue_bboxes: Vec<(f64, f64, f64, f64)> = Vec::new();
    for rf in &raw_faces {
        let is_flue_core = !rf.has_ac_marker
            && rf.area <= 0.36
            && rf.bw <= 0.72
            && rf.bh <= 0.72
            && (rf.has_pipe || (rf.has_x && !rf.near_ac_louver));
        if is_flue_core {
            let (x0, y0, x1, y1) = bbox_of(&rf.pts);
            flue_bboxes.push((x0 - 0.08, y0 - 0.08, x1 + 0.08, y1 + 0.08));
        }
    }

    // 预扫描 2：收集全部室外空调板（命中「A C / AC」图例标记、或带对角叉+格栅线的设备平台）
    let mut ac_ledge_bboxes: Vec<(f64, f64, f64, f64)> = Vec::new();
    for rf in &raw_faces {
        let is_ac_face = (rf.has_ac_marker && rf.bw.min(rf.bh) >= 0.35 && rf.area <= 3.5)
            || (rf.has_x && rf.area >= 0.36)
            || (rf.has_x && rf.near_ac_louver && rf.area >= 0.25);
        if is_ac_face {
            let poly = simplify_collinear(&rf.pts);
            ac_ledge_bboxes.push(bbox_of(&poly));
            ac_ledge_faces.push(poly);
        }
    }
    for d in &diag_segs {
        let dx = (d.end.x - d.start.x).abs();
        let dy = (d.end.y - d.start.y).abs();
        let area = dx * dy;
        let x0 = d.start.x.min(d.end.x);
        let x1 = d.start.x.max(d.end.x);
        let y0 = d.start.y.min(d.end.y);
        let y1 = d.start.y.max(d.end.y);
        let has_ac_in_box = ctx.ac_markers.iter().any(|m| {
            m.x >= x0 - 0.15 && m.x <= x1 + 0.15 && m.y >= y0 - 0.15 && m.y <= y1 + 0.15
        });
        if (!has_ac_in_box && (area < 0.36 || dx < 0.45 || dy < 0.45))
            || (has_ac_in_box && area < 0.18)
        {
            continue;
        }
        let mid = Point2::new((d.start.x + d.end.x) * 0.5, (d.start.y + d.end.y) * 0.5);
        let already_covered = ac_ledge_faces.iter().any(|p| point_in_poly(mid, p))
            || flue_bboxes
                .iter()
                .any(|&(fx0, fy0, fx1, fy1)| mid.x >= fx0 && mid.x <= fx1 && mid.y >= fy0 && mid.y <= fy1);
        if !already_covered {
            ac_ledge_bboxes.push((x0, y0, x1, y1));
            ac_ledge_faces.push(vec![
                Point2::new(x0, y0),
                Point2::new(x1, y0),
                Point2::new(x1, y1),
                Point2::new(x0, y1),
            ]);
        }
    }

    // 预扫描 3：识别「Layer 0 四线窗（3 条并排窄条合成真实墙厚 160~300mm）」及「门连窗（MLC）」！
    let mut four_line_consumed: HashSet<usize> = HashSet::new();
    let mut next_extra_open = openings.len() + 1;
    {
        struct NarrowStrip {
            idx: usize,
            is_vert: bool,
            lo_along: f64,
            hi_along: f64,
            lo_perp: f64,
            hi_perp: f64,
        }
        let mut strips: Vec<NarrowStrip> = Vec::new();
        for (idx, rf) in raw_faces.iter().enumerate() {
            let narrow = rf.bw.min(rf.bh);
            let long = rf.bw.max(rf.bh);
            if narrow < 0.04 || narrow > 0.125 || long < 0.40 || long > 2.80 {
                continue;
            }
            if rf.has_x || rf.has_pipe {
                continue;
            }
            let clean = simplify_collinear(&rf.pts);
            if clean.len() != 4 {
                continue;
            }
            // 不覆盖已命中门窗图块或烟道套壳的面
            let is_flue_c = flue_bboxes.iter().any(|&(x0, y0, x1, y1)| {
                rf.centroid.x >= x0
                    && rf.centroid.x <= x1
                    && rf.centroid.y >= y0
                    && rf.centroid.y <= y1
            });
            let is_matched_o = openings.iter().any(|o| {
                let hw = (o.width_m * 0.5).max(0.20) + 0.08;
                let hd = (o.depth_m * 0.5).max(0.20) + 0.08;
                (rf.centroid.x - o.center.x).abs() <= hw && (rf.centroid.y - o.center.y).abs() <= hd
            });
            if is_flue_c || is_matched_o {
                continue;
            }
            let (x0, y0, x1, y1) = bbox_of(&rf.pts);
            let is_vert = rf.bh >= rf.bw;
            strips.push(NarrowStrip {
                idx,
                is_vert,
                lo_along: if is_vert { y0 } else { x0 },
                hi_along: if is_vert { y1 } else { x1 },
                lo_perp: if is_vert { x0 } else { y0 },
                hi_perp: if is_vert { x1 } else { y1 },
            });
        }

        // 将起止端面一致（误差 <= 3cm）的同向窄条分组，检测 3 联并排四线窗
        let mut used_s = vec![false; strips.len()];
        for i in 0..strips.len() {
            if used_s[i] {
                continue;
            }
            let mut group = vec![i];
            for j in (i + 1)..strips.len() {
                if used_s[j] || strips[j].is_vert != strips[i].is_vert {
                    continue;
                }
                if (strips[j].lo_along - strips[i].lo_along).abs() <= 0.03
                    && (strips[j].hi_along - strips[i].hi_along).abs() <= 0.03
                {
                    group.push(j);
                }
            }
            if group.len() < 3 {
                continue;
            }
            group.sort_by(|&a, &b| strips[a].lo_perp.total_cmp(&strips[b].lo_perp));
            // 检查是否存在连续 3 条紧密相贴且总厚在 160~300mm 的四线窗组合
            for win3 in group.windows(3) {
                let a = &strips[win3[0]];
                let b = &strips[win3[1]];
                let c = &strips[win3[2]];
                let gap1 = (b.lo_perp - a.hi_perp).abs();
                let gap2 = (c.lo_perp - b.hi_perp).abs();
                let total_thick = c.hi_perp - a.lo_perp;
                if gap1 <= 0.015 && gap2 <= 0.015 && (0.16..=0.30).contains(&total_thick) {
                    for &si in win3 {
                        used_s[si] = true;
                        four_line_consumed.insert(strips[si].idx);
                    }
                    let lo_a = a.lo_along.min(b.lo_along).min(c.lo_along);
                    let hi_a = a.hi_along.max(b.hi_along).max(c.hi_along);
                    let span = hi_a - lo_a;
                    let (x0, y0, x1, y1, js, je, yaw_deg) = if a.is_vert {
                        let cx = (a.lo_perp + c.hi_perp) * 0.5;
                        (
                            a.lo_perp,
                            lo_a,
                            c.hi_perp,
                            hi_a,
                            Point2::new(cx, lo_a),
                            Point2::new(cx, hi_a),
                            90.0_f64,
                        )
                    } else {
                        let cy = (a.lo_perp + c.hi_perp) * 0.5;
                        (
                            lo_a,
                            a.lo_perp,
                            hi_a,
                            c.hi_perp,
                            Point2::new(lo_a, cy),
                            Point2::new(hi_a, cy),
                            0.0_f64,
                        )
                    };
                    let center = Point2::new((x0 + x1) * 0.5, (y0 + y1) * 0.5);

                    // 检测是否紧贴一扇平开门/推拉门构成「门连窗（MLC）」：若命中，窗顶自动与门顶 100% 齐平！
                    let adjacent_door = openings.iter().find(|o| {
                        if !matches!(
                            o.kind,
                            OpeningKind::Door | OpeningKind::EntryDoor | OpeningKind::SlidingDoor
                        ) {
                            return false;
                        }
                        match (o.jamb_start, o.jamb_end) {
                            (Some(d0), Some(d1)) => {
                                js.dist(d0) < 0.08
                                    || js.dist(d1) < 0.08
                                    || je.dist(d0) < 0.08
                                    || je.dist(d1) < 0.08
                            }
                            _ => false,
                        }
                    });

                    let (sill_h, win_h, layer_tag) = if let Some(door) = adjacent_door {
                        let door_top = (door.sill_height_m + door.height_m).min(default_height_m - 0.15);
                        let sh = 0.85_f64;
                        (sh, (door_top - sh).max(0.60), "door_window_combo")
                    } else if span <= 0.70 {
                        // 卫生间/辅助空间窄高窗（窗台 1.35m，保护隐私）
                        (1.35, 1.05, "four_line_window")
                    } else {
                        (0.85, 1.55, "four_line_window")
                    };

                    window_wall_faces.push((
                        vec![
                            Point2::new(x0, y0),
                            Point2::new(x1, y0),
                            Point2::new(x1, y1),
                            Point2::new(x0, y1),
                        ],
                        sill_h,
                        win_h,
                    ));
                    extra_openings.push(Opening {
                        id: format!("O-{:03}", next_extra_open),
                        kind: OpeningKind::Window,
                        center,
                        width_m: if a.is_vert {
                            (total_thick * 100.0).round() / 100.0
                        } else {
                            (span * 100.0).round() / 100.0
                        },
                        depth_m: if a.is_vert {
                            (span * 100.0).round() / 100.0
                        } else {
                            (total_thick * 100.0).round() / 100.0
                        },
                        sill_height_m: sill_h,
                        height_m: win_h,
                        yaw_deg,
                        jamb_start: Some(js),
                        jamb_end: Some(je),
                        swing_dir: None,
                        source_block: Some(layer_tag.to_string()),
                        layer: layer_tag.to_string(),
                    });
                    next_extra_open += 1;
                    break;
                }
            }
        }
    }

    // 供室外空调板挑檐判断使用的户型外包框
    let mut apt_x0 = f64::INFINITY;
    let mut apt_y0 = f64::INFINITY;
    let mut apt_x1 = f64::NEG_INFINITY;
    let mut apt_y1 = f64::NEG_INFINITY;
    for s in &ortho_segs {
        for p in [s.start, s.end] {
            apt_x0 = apt_x0.min(p.x);
            apt_y0 = apt_y0.min(p.y);
            apt_x1 = apt_x1.max(p.x);
            apt_y1 = apt_y1.max(p.y);
        }
    }

    for (rf_idx, rf) in raw_faces.into_iter().enumerate() {
        if four_line_consumed.contains(&rf_idx) {
            continue;
        }
        // A. 室外空调板（已在预扫描中收入 ac_ledge_faces）
        if (rf.has_ac_marker && rf.bw.min(rf.bh) >= 0.35 && rf.area <= 3.5)
            || (rf.has_x && rf.area >= 0.36)
            || (rf.has_x && rf.near_ac_louver && rf.area >= 0.25)
        {
            continue;
        }

        // B. 烟道 / 包立管（室内小尺寸对角叉竖井、含落水管圆圈的管井，以及紧贴其外圈的薄包管套壳）
        let is_flue_core = !rf.has_ac_marker
            && rf.area <= 0.36
            && rf.bw <= 0.72
            && rf.bh <= 0.72
            && (rf.has_pipe || (rf.has_x && !rf.near_ac_louver));
        let is_flue_collar = rf.eff_thick <= 0.085
            && rf.area <= 0.14
            && flue_bboxes.iter().any(|&(x0, y0, x1, y1)| {
                rf.centroid.x >= x0
                    && rf.centroid.x <= x1
                    && rf.centroid.y >= y0
                    && rf.centroid.y <= y1
            });
        if is_flue_core || is_flue_collar {
            flue_faces.push(rf.nodes);
            continue;
        }

        // C. 飘窗内部空腔（由专用飘窗台板 + 飘窗顶板构造生成，避免生成错误落地墙）
        let in_bay_window = ctx.bay_window_boxes.iter().any(|&(bmin, bmax)| {
            rf.centroid.x >= bmin.x - 0.02
                && rf.centroid.x <= bmax.x + 0.02
                && rf.centroid.y >= bmin.y - 0.02
                && rf.centroid.y <= bmax.y + 0.02
        });
        if in_bay_window && rf.area > 0.20 {
            continue;
        }

        // D. 普通室内大房间空腔（280~320mm 厚连续 L/T/U 形外墙的 eff_thick 可达 ~0.30m，而最小房间/走廊均 >= 0.60m）
        if rf.eff_thick >= 0.42
            || (rf.bw > 0.65 && rf.bh > 0.65 && rf.area > 0.45 && rf.eff_thick > 0.36)
        {
            continue;
        }

        // E. 窗洞 / 阳台栏杆多线带（拆分为窗台/反坎下墙 + 顶部过梁）
        // 严格区分「沿窗洞跨度方向」与「沿墙厚法向」：跨度方向必须真正重叠窗洞 >= 50%，
        // 严禁把窗洞旁边的 80~150mm 实墙垛（如 O-003 西侧 90mm 砖垛）误吞成窗台+过梁！
        let (rf_x0, rf_y0, rf_x1, rf_y1) = bbox_of(&rf.pts);
        let matched_win = openings.iter().find(|o| {
            if !matches!(o.kind, OpeningKind::Window | OpeningKind::BayWindow) {
                return false;
            }
            let win_horiz = o.width_m >= o.depth_m;
            if win_horiz {
                let win_x0 = o.center.x - o.width_m * 0.5;
                let win_x1 = o.center.x + o.width_m * 0.5;
                let ov_x = (rf_x1.min(win_x1) - rf_x0.max(win_x0)).max(0.0);
                let perp_ok = (rf.centroid.y - o.center.y).abs() <= (o.depth_m * 0.5).max(0.18) + 0.08;
                let span_ok = ov_x >= rf.bw * 0.50 && rf.centroid.x >= win_x0 - 0.01 && rf.centroid.x <= win_x1 + 0.01;
                perp_ok && span_ok && rf.bw <= o.width_m + 0.25
            } else {
                let win_y0 = o.center.y - o.depth_m * 0.5;
                let win_y1 = o.center.y + o.depth_m * 0.5;
                let ov_y = (rf_y1.min(win_y1) - rf_y0.max(win_y0)).max(0.0);
                let perp_ok = (rf.centroid.x - o.center.x).abs() <= (o.width_m * 0.5).max(0.18) + 0.08;
                let span_ok = ov_y >= rf.bh * 0.50 && rf.centroid.y >= win_y0 - 0.01 && rf.centroid.y <= win_y1 + 0.01;
                perp_ok && span_ok && rf.bh <= o.depth_m + 0.25
            }
        });

        if let Some(win) = matched_win {
            // 飘窗外窗的底座与顶板由专用 BayWindowSill / BayWindowSoffit 一体化生成，避免共面重叠
            if win.kind != OpeningKind::BayWindow {
                window_wall_faces.push((simplify_collinear(&rf.pts), win.sill_height_m, win.height_m));
            }
            continue;
        }

        // F. 区分承重剪力墙/构造柱（命中 SOLID HATCH）vs 室外空调板外挑顶檐连梁 vs 轻体砌块隔墙
        let mut hit_hatch = None;
        for (hidx, hpoly) in ctx.structural_hatches.iter().enumerate() {
            if point_in_poly(rf.centroid, hpoly) {
                hit_hatch = Some(hidx);
                break;
            }
        }
        if let Some(hidx) = hit_hatch {
            matched_hatch_indices.insert(hidx);
            structural_faces.push(rf.nodes);
        } else {
            // 注意：空调板三面实体围护墙（如 AC#3 北侧 240mm 立面挡墙）在建筑上用于遮挡室外机、
            // 仅在空调格栅侧通风，因此保持全高实墙，避免在阳台栏杆东侧凭空露出悬空缺口
            partition_faces.push(rf.nodes);
        }
    }

    let mut walls: Vec<Wall> = Vec::new();
    let mut next_id = 1usize;

    // 6. 分别将「承重剪力墙/构造柱」「普通隔墙」「烟道/包立管」按共享相反半边消除，合成无缝多边形
    emit_stitched_group(
        &structural_faces,
        &nodes,
        default_height_m,
        0.0,
        WallRole::StructuralColumn,
        true,
        "structural_column",
        "wall_structural_concrete",
        &mut walls,
        &mut next_id,
    );
    emit_stitched_group(
        &partition_faces,
        &nodes,
        default_height_m,
        0.0,
        WallRole::Wall,
        false,
        "0",
        "wall_latex_pearl_white",
        &mut walls,
        &mut next_id,
    );
    emit_stitched_group(
        &flue_faces,
        &nodes,
        default_height_m,
        0.0,
        WallRole::Flue,
        true,
        "flue_shaft",
        "wall_latex_pearl_white",
        &mut walls,
        &mut next_id,
    );

    // 补建孤立的 SOLID HATCH 构造柱（若某些构造柱没有闭合在 Layer 0 线段中）
    for (hidx, hpoly) in ctx.structural_hatches.iter().enumerate() {
        if matched_hatch_indices.contains(&hidx) {
            continue;
        }
        let mut clean = simplify_collinear(hpoly);
        if clean.len() < 3 {
            continue;
        }
        let area = signed_area(&clean);
        if area.abs() < 0.02 || area.abs() > 2.5 {
            continue;
        }
        if area < 0.0 {
            clean.reverse();
        }
        let (x0, y0, x1, y1) = bbox_of(&clean);
        walls.push(Wall {
            id: format!("W-{:03}", next_id),
            start: Point2::new(x0, (y0 + y1) * 0.5),
            end: Point2::new(x1, (y0 + y1) * 0.5),
            thickness_m: (x1 - x0).min(y1 - y0).clamp(0.12, 0.35),
            height_m: default_height_m,
            base_z_m: 0.0,
            footprint: Some(clean),
            holes: Vec::new(),
            role: WallRole::StructuralColumn,
            is_structural: true,
            layer: "structural_column".to_string(),
            material_key: "wall_structural_concrete".to_string(),
        });
        next_id += 1;
    }

    // 7. 飘窗完整建筑构造：实体底座台板（0.00 ~ 0.50m）+ 上方降板顶板（2.25m ~ 层高）
    for &(bmin, bmax) in ctx.bay_window_boxes {
        let bw = bmax.x - bmin.x;
        let bd = bmax.y - bmin.y;
        // 飘窗外沿若有 10~15cm 外墙框延伸（对应外墙面），略微贴齐匹配到的飘窗外窗外缘
        let mut x0 = bmin.x;
        let mut y0 = bmin.y;
        let mut x1 = bmax.x;
        let mut y1 = bmax.y;
        for o in openings {
            if o.kind == OpeningKind::BayWindow {
                let is_h = o.width_m >= o.depth_m;
                let near_x = o.center.x >= x0 - 0.12 && o.center.x <= x1 + 0.12;
                let near_y = o.center.y >= y0 - 0.12 && o.center.y <= y1 + 0.12;
                if near_x && near_y {
                    // 仅沿外窗法向微贴齐窗框外缘，不向侧向盲目外扩避免压入两侧实墙垛
                    if is_h {
                        y0 = y0.min(o.center.y - o.depth_m * 0.5);
                        y1 = y1.max(o.center.y + o.depth_m * 0.5);
                    } else {
                        x0 = x0.min(o.center.x - o.width_m * 0.5);
                        x1 = x1.max(o.center.x + o.width_m * 0.5);
                    }
                }
            }
        }
        let poly = vec![
            Point2::new(x0, y0),
            Point2::new(x1, y0),
            Point2::new(x1, y1),
            Point2::new(x0, y1),
        ];
        let sill_h = 0.50;
        let soffit_z = 2.25_f64.min(default_height_m - 0.20);

        walls.push(Wall {
            id: format!("W-{:03}", next_id),
            start: Point2::new(x0, (y0 + y1) * 0.5),
            end: Point2::new(x1, (y0 + y1) * 0.5),
            thickness_m: bw.min(bd),
            height_m: sill_h,
            base_z_m: 0.0,
            footprint: Some(poly.clone()),
            holes: Vec::new(),
            role: WallRole::BayWindowSill,
            is_structural: true,
            layer: "bay_window_sill".to_string(),
            material_key: "wall_latex_pearl_white".to_string(),
        });
        next_id += 1;

        if default_height_m - soffit_z > 0.05 {
            walls.push(Wall {
                id: format!("W-{:03}", next_id),
                start: Point2::new(x0, (y0 + y1) * 0.5),
                end: Point2::new(x1, (y0 + y1) * 0.5),
                thickness_m: bw.min(bd),
                height_m: default_height_m - soffit_z,
                base_z_m: soffit_z,
                footprint: Some(poly),
                holes: Vec::new(),
                role: WallRole::BayWindowSoffit,
                is_structural: true,
                layer: "bay_window_soffit".to_string(),
                material_key: "wall_latex_pearl_white".to_string(),
            });
            next_id += 1;
        }
    }

    // 8. 室外空调板（低矮悬挑混凝土机位底板：-0.04m ~ +0.10m，绝不封成室内房间）
    for poly in ac_ledge_faces {
        let (x0, y0, x1, y1) = bbox_of(&poly);
        walls.push(Wall {
            id: format!("W-{:03}", next_id),
            start: Point2::new(x0, (y0 + y1) * 0.5),
            end: Point2::new(x1, (y0 + y1) * 0.5),
            thickness_m: (x1 - x0).min(y1 - y0),
            height_m: 0.14,
            base_z_m: -0.04,
            footprint: Some(poly),
            holes: Vec::new(),
            role: WallRole::AcLedge,
            is_structural: true,
            layer: "ac_ledge".to_string(),
            material_key: "ac_concrete_pad".to_string(),
        });
        next_id += 1;
    }

    // 9. 普通窗洞的「窗台下墙 + 窗顶过梁」
    for (poly, sill_h, win_h) in &window_wall_faces {
        let (x0, y0, x1, y1) = bbox_of(poly);
        let start = Point2::new(x0, (y0 + y1) * 0.5);
        let end = Point2::new(x1, (y0 + y1) * 0.5);
        if *sill_h > 0.04 {
            walls.push(Wall {
                id: format!("W-{:03}", next_id),
                start,
                end,
                thickness_m: 0.24,
                height_m: *sill_h,
                base_z_m: 0.0,
                footprint: Some(poly.clone()),
                holes: Vec::new(),
                role: WallRole::WindowSill,
                is_structural: false,
                layer: "window_sill".to_string(),
                material_key: "wall_latex_pearl_white".to_string(),
            });
            next_id += 1;
        }
        let top = (*sill_h + *win_h).min(default_height_m);
        if default_height_m - top > 0.05 {
            walls.push(Wall {
                id: format!("W-{:03}", next_id),
                start,
                end,
                thickness_m: 0.24,
                height_m: default_height_m - top,
                base_z_m: top,
                footprint: Some(poly.clone()),
                holes: Vec::new(),
                role: WallRole::Lintel,
                is_structural: false,
                layer: "window_lintel".to_string(),
                material_key: "wall_latex_pearl_white".to_string(),
            });
            next_id += 1;
        }
    }

    // 9.5 兜底补建「留空型墙体窗洞」的窗台下墙与窗顶过梁（R-Tree 局部邻域查询两侧实墙厚度）
    let ortho_rtree = build_segment_rtree(&ortho_segs, 0.0);
    for o in openings {
        if o.kind != OpeningKind::Window {
            continue;
        }
        let covered = window_wall_faces.iter().any(|(poly, _, _)| {
            let (x0, y0, x1, y1) = bbox_of(poly);
            o.center.x >= x0 - 0.15
                && o.center.x <= x1 + 0.15
                && o.center.y >= y0 - 0.15
                && o.center.y <= y1 + 0.15
        });
        if covered {
            continue;
        }
        let (s, e) = match (o.jamb_start, o.jamb_end) {
            (Some(a), Some(b)) => (a, b),
            _ => continue,
        };
        if s.dist(e) < 0.35 {
            continue;
        }
        // 精确探测窗洞两侧实墙（ortho_rtree 局部邻域）的真实厚度与法向中心线，确保窗台下墙与窗顶过梁和两侧实墙 100% 同厚齐平！
        let is_horiz = (e.x - s.x).abs() >= (e.y - s.y).abs();
        let (mut s_adj, mut e_adj) = (s, e);
        let mut t = o.width_m.min(o.depth_m).clamp(0.12, 0.36);
        let mut perp_vals: Vec<f64> = Vec::new();
        let q_env = AABB::from_corners(
            [s.x.min(e.x) - 0.25, s.y.min(e.y) - 0.25],
            [s.x.max(e.x) + 0.25, s.y.max(e.y) + 0.25],
        );
        for cand in ortho_rtree.locate_in_envelope_intersecting(&q_env) {
            let ws = &cand.seg;
            let w_horiz = (ws.end.x - ws.start.x).abs() >= (ws.end.y - ws.start.y).abs();
            if w_horiz != is_horiz || ws.length() < 0.25 {
                continue;
            }
            if is_horiz {
                let wy = (ws.start.y + ws.end.y) * 0.5;
                if (wy - o.center.y).abs() > 0.22 {
                    continue;
                }
                let lo = ws.start.x.min(ws.end.x);
                let hi = ws.start.x.max(ws.end.x);
                let near_s = (hi - s.x).abs() < 0.20 || (lo - s.x).abs() < 0.20;
                let near_e = (hi - e.x).abs() < 0.20 || (lo - e.x).abs() < 0.20;
                if near_s || near_e {
                    perp_vals.push(wy);
                }
            } else {
                let wx = (ws.start.x + ws.end.x) * 0.5;
                if (wx - o.center.x).abs() > 0.22 {
                    continue;
                }
                let lo = ws.start.y.min(ws.end.y);
                let hi = ws.start.y.max(ws.end.y);
                let near_s = (hi - s.y).abs() < 0.20 || (lo - s.y).abs() < 0.20;
                let near_e = (hi - e.y).abs() < 0.20 || (lo - e.y).abs() < 0.20;
                if near_s || near_e {
                    perp_vals.push(wx);
                }
            }
        }
        // 在候选法向墙面线中找跨过窗洞中心、间距 100~360mm 的内外墙皮对
        let c_perp = if is_horiz { o.center.y } else { o.center.x };
        let mut best_pair: Option<(f64, f64, f64)> = None;
        for i in 0..perp_vals.len() {
            for j in (i + 1)..perp_vals.len() {
                let lo = perp_vals[i].min(perp_vals[j]);
                let hi = perp_vals[i].max(perp_vals[j]);
                let sep = hi - lo;
                if (0.10..=0.36).contains(&sep) && c_perp >= lo - 0.04 && c_perp <= hi + 0.04 {
                    let mid = (lo + hi) * 0.5;
                    let cost = (mid - c_perp).abs() - sep * 0.1;
                    if best_pair.map_or(true, |b| cost < b.0) {
                        best_pair = Some((cost, sep, mid));
                    }
                }
            }
        }
        if let Some((_, sep, mid)) = best_pair {
            t = sep;
            if is_horiz {
                s_adj.y = mid;
                e_adj.y = mid;
            } else {
                s_adj.x = mid;
                e_adj.x = mid;
            }
        }
        if o.sill_height_m > 0.04 {
            walls.push(Wall {
                id: format!("W-{:03}", next_id),
                start: s_adj,
                end: e_adj,
                thickness_m: t,
                height_m: o.sill_height_m,
                base_z_m: 0.0,
                footprint: None,
                holes: Vec::new(),
                role: WallRole::WindowSill,
                is_structural: false,
                layer: "window_sill".to_string(),
                material_key: "wall_latex_pearl_white".to_string(),
            });
            next_id += 1;
        }
        let top = (o.sill_height_m + o.height_m).min(default_height_m);
        if default_height_m - top > 0.05 {
            walls.push(Wall {
                id: format!("W-{:03}", next_id),
                start: s_adj,
                end: e_adj,
                thickness_m: t,
                height_m: default_height_m - top,
                base_z_m: top,
                footprint: None,
                holes: Vec::new(),
                role: WallRole::Lintel,
                is_structural: false,
                layer: "window_lintel".to_string(),
                material_key: "wall_latex_pearl_white".to_string(),
            });
            next_id += 1;
        }
    }

    // 10. 门洞上方过梁（Lintel）：与门两侧实墙 100% 同厚齐平
    for o in openings {
        if matches!(
            o.kind,
            OpeningKind::Door | OpeningKind::EntryDoor | OpeningKind::SlidingDoor
        ) {
            let top = (o.sill_height_m + o.height_m).min(default_height_m);
            if default_height_m - top > 0.05 {
                let (s, e) = match (o.jamb_start, o.jamb_end) {
                    (Some(a), Some(b)) => (a, b),
                    _ => {
                        if o.width_m >= o.depth_m {
                            (
                                Point2::new(o.center.x - o.width_m * 0.5, o.center.y),
                                Point2::new(o.center.x + o.width_m * 0.5, o.center.y),
                            )
                        } else {
                            (
                                Point2::new(o.center.x, o.center.y - o.depth_m * 0.5),
                                Point2::new(o.center.x, o.center.y + o.depth_m * 0.5),
                            )
                        }
                    }
                };
                let t = o.width_m.min(o.depth_m).clamp(0.12, 0.36);
                walls.push(Wall {
                    id: format!("W-{:03}", next_id),
                    start: s,
                    end: e,
                    thickness_m: t,
                    height_m: default_height_m - top,
                    base_z_m: top,
                    footprint: None,
                    holes: Vec::new(),
                    role: WallRole::Lintel,
                    is_structural: false,
                    layer: "door_lintel".to_string(),
                    material_key: "wall_latex_pearl_white".to_string(),
                });
                next_id += 1;

                // 自动桥接门垛端面与实墙之间的微小悬空缝隙（如 CAD 原图漏延的 3~16cm 门垛短段，如 O-013 上端）
                let dx = e.x - s.x;
                let dy = e.y - s.y;
                let dlen = (dx * dx + dy * dy).sqrt();
                if dlen > 0.4 {
                    let ux = dx / dlen;
                    let uy = dy / dlen;
                    let solid_polys: Vec<&Vec<Point2>> = walls
                        .iter()
                        .filter(|w| {
                            matches!(w.role, WallRole::Wall | WallRole::StructuralColumn)
                                && w.base_z_m < 0.01
                        })
                        .filter_map(|w| w.footprint.as_ref())
                        .collect();

                    let inside_solid = |pt: Point2| -> bool {
                        solid_polys.iter().any(|poly| point_in_poly(pt, poly))
                    };

                    let mut bridges: Vec<(Point2, Point2)> = Vec::new();
                    for (anchor, dir_x, dir_y) in [(s, -ux, -uy), (e, ux, uy)] {
                        let probe_near = Point2::new(anchor.x + dir_x * 0.025, anchor.y + dir_y * 0.025);
                        if !inside_solid(probe_near) {
                            // 沿墙轴向外搜索最多 18cm，若碰到实墙则自动补全全高门垛桥接段
                            let mut hit_dist = None;
                            for step in 3..=18 {
                                let dist = step as f64 * 0.01;
                                let probe = Point2::new(anchor.x + dir_x * dist, anchor.y + dir_y * dist);
                                if inside_solid(probe) {
                                    hit_dist = Some(dist);
                                    break;
                                }
                            }
                            if let Some(gap) = hit_dist {
                                if (0.03..=0.17).contains(&gap) {
                                    bridges.push((
                                        anchor,
                                        Point2::new(anchor.x + dir_x * gap, anchor.y + dir_y * gap),
                                    ));
                                }
                            }
                        }
                    }
                    drop(solid_polys);
                    for (b_start, b_end) in bridges {
                        walls.push(Wall {
                            id: format!("W-{:03}", next_id),
                            start: b_start,
                            end: b_end,
                            thickness_m: t,
                            height_m: default_height_m,
                            base_z_m: 0.0,
                            footprint: None,
                            holes: Vec::new(),
                            role: WallRole::Wall,
                            is_structural: false,
                            layer: "door_jamb_bridge".to_string(),
                            material_key: "wall_latex_pearl_white".to_string(),
                        });
                        next_id += 1;
                    }
                }
            }
        }
    }

    // 11. 顶面结构梁（Beam）：从平行成对虚线重建天花板下挂 380mm 结构梁，并自动将梁端延接至支座实墙（消除 4cm 悬空缝）
    extract_beams_from_dashed(ctx.dashed_segs, default_height_m, &mut walls, &mut next_id);

    // 12. 计算精确贴合阶梯/L形户型的室内地板与顶板外轮廓（封闭全部入户门/推拉门/阳台结构梁边界后合并所有非室外空调板的内面）
    let floor_footprint = extract_indoor_slab_footprint(
        &ortho_segs,
        openings,
        &ac_ledge_bboxes,
        &extra_openings,
        &walls,
    );

    (walls, extra_openings, floor_footprint)
}

/// 基于平面半边图精确提取户型室内地板/顶板外轮廓多边形：
/// - 临时封住所有门洞外缘（如入户门）以及划分室内阳台与室外空调板边界的顶面结构梁（Beam）
/// - 排除室外空调板（AcLedge）
/// - 对剩余全部室内面（房间 + 室内阳台 + 墙体 + 飘窗 + 烟道）消除内部相反半边，得到毫米级精确的阶梯/L形外包轮廓！
fn extract_indoor_slab_footprint(
    ortho_segs: &[Segment2],
    openings: &[Opening],
    ac_ledge_bboxes: &[(f64, f64, f64, f64)],
    extra_openings: &[Opening],
    walls: &[Wall],
) -> Vec<Vec<Point2>> {
    let mut segs: Vec<Segment2> = ortho_segs.to_vec();
    // 引入结构梁（Beam）、外飘窗底座（BayWindowSill）以及门垛桥接段（door_jamb_bridge）的投影边，
    // 确保半开放式阳台、外凸飘窗与入户门墙垛均能形成严格闭合的室内地面面片！
    for w in walls {
        if !(matches!(w.role, WallRole::Beam | WallRole::BayWindowSill)
            || w.layer == "door_jamb_bridge")
        {
            continue;
        }
        if let Some(fp) = &w.footprint {
            for i in 0..fp.len() {
                segs.push(Segment2 {
                    start: fp[i],
                    end: fp[(i + 1) % fp.len()],
                });
            }
        } else {
            let dx = w.end.x - w.start.x;
            let dy = w.end.y - w.start.y;
            let len = (dx * dx + dy * dy).sqrt();
            if len > 0.1 {
                let ht = w.thickness_m * 0.5;
                let nx = -dy / len * ht;
                let ny = dx / len * ht;
                let p0 = Point2::new(w.start.x + nx, w.start.y + ny);
                let p1 = Point2::new(w.end.x + nx, w.end.y + ny);
                let p2 = Point2::new(w.end.x - nx, w.end.y - ny);
                let p3 = Point2::new(w.start.x - nx, w.start.y - ny);
                segs.push(Segment2 { start: p0, end: p1 });
                segs.push(Segment2 { start: p1, end: p2 });
                segs.push(Segment2 { start: p2, end: p3 });
                segs.push(Segment2 { start: p3, end: p0 });
            }
        }
    }
    for o in openings.iter().chain(extra_openings.iter()) {
        if let (Some(a), Some(b)) = (o.jamb_start, o.jamb_end) {
            let dx = b.x - a.x;
            let dy = b.y - a.y;
            let len = (dx * dx + dy * dy).sqrt();
            if len < 0.2 {
                continue;
            }
            let half_t = (o.width_m.min(o.depth_m) * 0.5).clamp(0.06, 0.14);
            let ux = dx / len;
            let uy = dy / len;
            // 沿门洞两端微延 10cm 咬入两侧实墙，彻底防止 5~9cm 绘图门垛缝隙导致整个房间漏出楼板外轮廓！
            let ext = 0.10;
            let ax = Point2::new(a.x - ux * ext, a.y - uy * ext);
            let bx = Point2::new(b.x + ux * ext, b.y + uy * ext);
            let nx = -uy * half_t;
            let ny = ux * half_t;
            segs.push(Segment2 {
                start: Point2::new(ax.x + nx, ax.y + ny),
                end: Point2::new(bx.x + nx, bx.y + ny),
            });
            segs.push(Segment2 {
                start: Point2::new(ax.x - nx, ax.y - ny),
                end: Point2::new(bx.x - nx, bx.y - ny),
            });
            segs.push(Segment2 { start: ax, end: bx });
        }
    }

    let n = segs.len();
    let split_ts = compute_segment_splits_rtree(&segs, 0.012);

    let mut node_pool = SpatialNodePool::new(0.015);
    let mut edges: HashSet<(usize, usize)> = HashSet::new();
    for i in 0..n {
        let mut ts = split_ts[i].clone();
        ts.sort_by(|a, b| a.total_cmp(b));
        let a1 = segs[i].start;
        let a2 = segs[i].end;
        for w in ts.windows(2) {
            if w[1] - w[0] < 1e-4 {
                continue;
            }
            let p0 = Point2::new(a1.x + w[0] * (a2.x - a1.x), a1.y + w[0] * (a2.y - a1.y));
            let p1 = Point2::new(a1.x + w[1] * (a2.x - a1.x), a1.y + w[1] * (a2.y - a1.y));
            let u = node_pool.get_or_insert(p0);
            let v = node_pool.get_or_insert(p1);
            if u != v {
                edges.insert((u.min(v), u.max(v)));
            }
        }
    }
    let nodes = node_pool.into_nodes();

    let mut adj: HashMap<usize, HashSet<usize>> = HashMap::new();
    for &(u, v) in &edges {
        adj.entry(u).or_default().insert(v);
        adj.entry(v).or_default().insert(u);
    }
    loop {
        let leaves: Vec<usize> = adj
            .iter()
            .filter(|(_, nb)| nb.len() <= 1)
            .map(|(&u, _)| u)
            .collect();
        if leaves.is_empty() {
            break;
        }
        for u in leaves {
            if let Some(nb) = adj.remove(&u) {
                for v in nb {
                    if let Some(vn) = adj.get_mut(&v) {
                        vn.remove(&u);
                    }
                }
            }
        }
    }

    let mut out_sorted: HashMap<usize, Vec<usize>> = HashMap::new();
    for (&u, nb) in &adj {
        let mut list: Vec<usize> = nb.iter().copied().collect();
        let pu = nodes[u];
        list.sort_by(|&a, &b| {
            let ang_a = (nodes[a].y - pu.y).atan2(nodes[a].x - pu.x);
            let ang_b = (nodes[b].y - pu.y).atan2(nodes[b].x - pu.x);
            ang_a.total_cmp(&ang_b)
        });
        out_sorted.insert(u, list);
    }

    let mut visited: HashSet<(usize, usize)> = HashSet::new();
    let mut indoor_faces: Vec<Vec<usize>> = Vec::new();
    for (&u, nb) in &adj {
        for &v in nb {
            if visited.contains(&(u, v)) {
                continue;
            }
            let mut face_nodes: Vec<usize> = Vec::new();
            let mut cur = (u, v);
            while !visited.contains(&cur) {
                visited.insert(cur);
                face_nodes.push(cur.0);
                let ns = &out_sorted[&cur.1];
                let pos = ns.iter().position(|&x| x == cur.0).unwrap_or(0);
                let nxt = ns[(pos + ns.len() - 1) % ns.len()];
                cur = (cur.1, nxt);
                if face_nodes.len() > 800 {
                    break;
                }
            }
            if face_nodes.len() < 3 {
                continue;
            }
            let pts: Vec<Point2> = face_nodes.iter().map(|&id| nodes[id]).collect();
            let area = signed_area(&pts);
            if area <= 0.005 {
                continue;
            }
            let (fx0, fy0, fx1, fy1) = bbox_of(&pts);
            let cx = (fx0 + fx1) * 0.5;
            let cy = (fy0 + fy1) * 0.5;
            // 排除室外空调板区域，其余全部室内房间+墙体+飘窗合并成精确户型轮廓
            let is_ac = ac_ledge_bboxes.iter().any(|&(ax0, ay0, ax1, ay1)| {
                cx >= ax0 + 0.02
                    && cx <= ax1 - 0.02
                    && cy >= ay0 + 0.02
                    && cy <= ay1 - 0.02
                    && area <= (ax1 - ax0) * (ay1 - ay0) * 1.25
            });
            if !is_ac {
                indoor_faces.push(face_nodes);
            }
        }
    }

    let mut half_edges: HashSet<(usize, usize)> = HashSet::new();
    for face in &indoor_faces {
        let m = face.len();
        for i in 0..m {
            let a = face[i];
            let b = face[(i + 1) % m];
            if half_edges.contains(&(b, a)) {
                half_edges.remove(&(b, a));
            } else {
                half_edges.insert((a, b));
            }
        }
    }
    let mut out_map: HashMap<usize, Vec<usize>> = HashMap::new();
    for &(a, b) in &half_edges {
        out_map.entry(a).or_default().push(b);
    }
    let mut used_he: HashSet<(usize, usize)> = HashSet::new();
    let mut outer_loops: Vec<Vec<Point2>> = Vec::new();
    for &(start_a, start_b) in &half_edges {
        if used_he.contains(&(start_a, start_b)) {
            continue;
        }
        let mut loop_pts: Vec<Point2> = Vec::new();
        let mut cur = (start_a, start_b);
        while !used_he.contains(&cur) {
            used_he.insert(cur);
            loop_pts.push(nodes[cur.0]);
            let prev_pt = nodes[cur.0];
            let cur_pt = nodes[cur.1];
            let in_ang = (prev_pt.y - cur_pt.y).atan2(prev_pt.x - cur_pt.x);
            let Some(cands) = out_map.get(&cur.1) else {
                break;
            };
            let mut best_next = None;
            let mut best_delta = f64::INFINITY;
            for &nxt in cands {
                if used_he.contains(&(cur.1, nxt)) {
                    continue;
                }
                let nxt_pt = nodes[nxt];
                let out_ang = (nxt_pt.y - cur_pt.y).atan2(nxt_pt.x - cur_pt.x);
                let mut delta = out_ang - in_ang;
                while delta <= 0.0 {
                    delta += std::f64::consts::TAU;
                }
                if delta < best_delta {
                    best_delta = delta;
                    best_next = Some(nxt);
                }
            }
            if let Some(nxt) = best_next {
                cur = (cur.1, nxt);
            } else {
                break;
            }
            if loop_pts.len() > 2000 {
                break;
            }
        }
        let clean = simplify_collinear(&loop_pts);
        if clean.len() >= 3 && signed_area(&clean) > 1.0 {
            outer_loops.push(clean);
        }
    }
    outer_loops
}

#[allow(clippy::too_many_arguments)]
fn emit_stitched_group(
    faces: &[Vec<usize>],
    nodes: &[Point2],
    height_m: f64,
    base_z_m: f64,
    role: WallRole,
    is_structural: bool,
    layer: &str,
    material_key: &str,
    walls: &mut Vec<Wall>,
    next_id: &mut usize,
) {
    if faces.is_empty() {
        return;
    }
    let mut half_edges: HashSet<(usize, usize)> = HashSet::new();
    for face in faces {
        let m = face.len();
        for i in 0..m {
            let a = face[i];
            let b = face[(i + 1) % m];
            if half_edges.contains(&(b, a)) {
                half_edges.remove(&(b, a));
            } else {
                half_edges.insert((a, b));
            }
        }
    }

    let mut out_map: HashMap<usize, Vec<usize>> = HashMap::new();
    for &(a, b) in &half_edges {
        out_map.entry(a).or_default().push(b);
    }
    let mut used_he: HashSet<(usize, usize)> = HashSet::new();
    let mut outer_loops: Vec<Vec<Point2>> = Vec::new();
    let mut hole_loops: Vec<Vec<Point2>> = Vec::new();

    for &(start_a, start_b) in &half_edges {
        if used_he.contains(&(start_a, start_b)) {
            continue;
        }
        let mut loop_pts: Vec<Point2> = Vec::new();
        let mut cur = (start_a, start_b);
        while !used_he.contains(&cur) {
            used_he.insert(cur);
            loop_pts.push(nodes[cur.0]);
            let prev_pt = nodes[cur.0];
            let cur_pt = nodes[cur.1];
            let in_ang = (prev_pt.y - cur_pt.y).atan2(prev_pt.x - cur_pt.x);
            let Some(cands) = out_map.get(&cur.1) else {
                break;
            };
            let mut best_next = None;
            let mut best_delta = f64::INFINITY;
            for &nxt in cands {
                if used_he.contains(&(cur.1, nxt)) {
                    continue;
                }
                let nxt_pt = nodes[nxt];
                let out_ang = (nxt_pt.y - cur_pt.y).atan2(nxt_pt.x - cur_pt.x);
                let mut delta = out_ang - in_ang;
                while delta <= 0.0 {
                    delta += std::f64::consts::TAU;
                }
                if delta < best_delta {
                    best_delta = delta;
                    best_next = Some(nxt);
                }
            }
            if let Some(nxt) = best_next {
                cur = (cur.1, nxt);
            } else {
                break;
            }
            if loop_pts.len() > 2000 {
                break;
            }
        }

        let clean = simplify_collinear(&loop_pts);
        if clean.len() >= 3 {
            let area = signed_area(&clean);
            if area > 0.005 {
                outer_loops.push(clean);
            } else if area < -0.005 {
                hole_loops.push(clean);
            }
        }
    }

    let mut island_holes: Vec<Vec<Vec<Point2>>> = vec![Vec::new(); outer_loops.len()];
    for hole in hole_loops {
        let probe = hole[0];
        let mut best_parent: Option<(usize, f64)> = None;
        for (idx, outer) in outer_loops.iter().enumerate() {
            if point_in_poly(probe, outer) {
                let a = signed_area(outer);
                if best_parent.is_none_or(|(_, ba)| a < ba) {
                    best_parent = Some((idx, a));
                }
            }
        }
        if let Some((pidx, _)) = best_parent {
            island_holes[pidx].push(hole);
        }
    }

    for (idx, outer) in outer_loops.into_iter().enumerate() {
        let (x0, y0, x1, y1) = bbox_of(&outer);
        let (start, end, thick) = if (x1 - x0) >= (y1 - y0) {
            (
                Point2::new(x0, (y0 + y1) * 0.5),
                Point2::new(x1, (y0 + y1) * 0.5),
                (y1 - y0).min(0.26),
            )
        } else {
            (
                Point2::new((x0 + x1) * 0.5, y0),
                Point2::new((x0 + x1) * 0.5, y1),
                (x1 - x0).min(0.26),
            )
        };
        walls.push(Wall {
            id: format!("W-{:03}", *next_id),
            start,
            end,
            thickness_m: thick,
            height_m,
            base_z_m,
            footprint: Some(outer),
            holes: std::mem::take(&mut island_holes[idx]),
            role,
            is_structural,
            layer: layer.to_string(),
            material_key: material_key.to_string(),
        });
        *next_id += 1;
    }
}

/// 从平行成对的虚线（如 ACAD_ISO02W100 / 原始梁线）重建顶面下挂结构梁
fn extract_beams_from_dashed(
    dashed_segs: &[(String, Segment2)],
    default_height_m: f64,
    walls: &mut Vec<Wall>,
    next_id: &mut usize,
) {
    let mut used = vec![false; dashed_segs.len()];
    let beam_drop = 0.38_f64.min(default_height_m * 0.20);

    for i in 0..dashed_segs.len() {
        if used[i] {
            continue;
        }
        let s1 = dashed_segs[i].1;
        let l1 = s1.length();
        if l1 < 0.45 {
            continue;
        }
        let dx1 = (s1.end.x - s1.start.x) / l1;
        let dy1 = (s1.end.y - s1.start.y) / l1;
        let nx1 = -dy1;
        let ny1 = dx1;

        let mut best_j = None;
        let mut best_sep = f64::INFINITY;
        let mut best_span = (0.0_f64, 0.0_f64, 0.0_f64); // (t_start, t_end, perp_signed)

        for j in (i + 1)..dashed_segs.len() {
            if used[j] {
                continue;
            }
            let s2 = dashed_segs[j].1;
            let l2 = s2.length();
            if l2 < 0.45 {
                continue;
            }
            let dx2 = (s2.end.x - s2.start.x) / l2;
            let dy2 = (s2.end.y - s2.start.y) / l2;
            if (dx1 * dx2 + dy1 * dy2).abs() < 0.97 {
                continue;
            }
            let perp = (s2.start.x - s1.start.x) * nx1 + (s2.start.y - s1.start.y) * ny1;
            let sep = perp.abs();
            if sep < 0.14 || sep > 0.45 {
                continue;
            }
            let a = (s2.start.x - s1.start.x) * dx1 + (s2.start.y - s1.start.y) * dy1;
            let b = (s2.end.x - s1.start.x) * dx1 + (s2.end.y - s1.start.y) * dy1;
            let ov_start = 0.0_f64.max(a.min(b));
            let ov_end = l1.min(a.max(b));
            if ov_end - ov_start >= 0.45 && sep < best_sep {
                best_sep = sep;
                best_j = Some(j);
                best_span = (0.0_f64.min(a.min(b)), l1.max(a.max(b)), perp);
            }
        }

        if let Some(j) = best_j {
            used[i] = true;
            used[j] = true;
            let (ts, te, perp) = best_span;
            let mid_n = perp * 0.5;
            let mut p_start = Point2::new(
                s1.start.x + dx1 * ts + nx1 * mid_n,
                s1.start.y + dy1 * ts + ny1 * mid_n,
            );
            let mut p_end = Point2::new(
                s1.start.x + dx1 * te + nx1 * mid_n,
                s1.start.y + dy1 * te + ny1 * mid_n,
            );

            // 结构梁两端必须可靠搭接在支座实墙/剪力墙上：若端头距实墙存在 1~12cm 间隙（如保温层让位），自动延接齐平
            let solid_polys: Vec<Vec<Point2>> = walls
                .iter()
                .filter(|w| {
                    matches!(w.role, WallRole::Wall | WallRole::StructuralColumn) && w.base_z_m < 0.01
                })
                .filter_map(|w| w.footprint.clone())
                .collect();
            let inside_solid = |pt: Point2| solid_polys.iter().any(|p| point_in_poly(pt, p));

            if !inside_solid(Point2::new(p_start.x - dx1 * 0.01, p_start.y - dy1 * 0.01)) {
                for step in 1..=14 {
                    let dist = step as f64 * 0.01;
                    let probe = Point2::new(p_start.x - dx1 * dist, p_start.y - dy1 * dist);
                    if inside_solid(probe) {
                        p_start = probe;
                        break;
                    }
                }
            }
            if !inside_solid(Point2::new(p_end.x + dx1 * 0.01, p_end.y + dy1 * 0.01)) {
                for step in 1..=14 {
                    let dist = step as f64 * 0.01;
                    let probe = Point2::new(p_end.x + dx1 * dist, p_end.y + dy1 * dist);
                    if inside_solid(probe) {
                        p_end = probe;
                        break;
                    }
                }
            }

            walls.push(Wall {
                id: format!("W-{:03}", *next_id),
                start: p_start,
                end: p_end,
                thickness_m: best_sep,
                height_m: beam_drop,
                base_z_m: (default_height_m - beam_drop).max(1.8),
                footprint: None,
                holes: Vec::new(),
                role: WallRole::Beam,
                is_structural: true,
                layer: "structural_beam".to_string(),
                material_key: "wall_latex_pearl_white".to_string(),
            });
            *next_id += 1;
        }
    }
}

fn signed_area(pts: &[Point2]) -> f64 {
    let n = pts.len();
    if n < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        sum += a.x * b.y - b.x * a.y;
    }
    sum * 0.5
}

fn perimeter(pts: &[Point2]) -> f64 {
    let n = pts.len();
    let mut p = 0.0;
    for i in 0..n {
        p += pts[i].dist(pts[(i + 1) % n]);
    }
    p
}

fn bbox_of(pts: &[Point2]) -> (f64, f64, f64, f64) {
    let mut x0 = f64::INFINITY;
    let mut y0 = f64::INFINITY;
    let mut x1 = f64::NEG_INFINITY;
    let mut y1 = f64::NEG_INFINITY;
    for p in pts {
        x0 = x0.min(p.x);
        y0 = y0.min(p.y);
        x1 = x1.max(p.x);
        y1 = y1.max(p.y);
    }
    (x0, y0, x1, y1)
}

fn point_in_poly(p: Point2, poly: &[Point2]) -> bool {
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        if ((a.y > p.y) != (b.y > p.y))
            && (p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y + 1e-12) + a.x)
        {
            inside = !inside;
        }
    }
    inside
}

/// 简化多边形上共线的冗余中间顶点，确保导出线稿干净无碎点
fn simplify_collinear(pts: &[Point2]) -> Vec<Point2> {
    if pts.len() <= 3 {
        return pts.to_vec();
    }
    let mut out: Vec<Point2> = Vec::with_capacity(pts.len());
    let n = pts.len();
    for i in 0..n {
        let prev = pts[(i + n - 1) % n];
        let cur = pts[i];
        let next = pts[(i + 1) % n];
        let v1x = cur.x - prev.x;
        let v1y = cur.y - prev.y;
        let v2x = next.x - cur.x;
        let v2y = next.y - cur.y;
        let l1 = (v1x * v1x + v1y * v1y).sqrt();
        let l2 = (v2x * v2x + v2y * v2y).sqrt();
        if l1 < 1e-4 || l2 < 1e-4 {
            continue;
        }
        let cross = (v1x * v2y - v1y * v2x).abs() / (l1 * l2);
        if cross > 0.015 {
            out.push(cur);
        }
    }
    if out.len() >= 3 {
        out
    } else {
        pts.to_vec()
    }
}
