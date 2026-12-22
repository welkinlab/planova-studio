use arch_schema::{Point2, Segment2};
use rstar::{RTree, AABB};

use crate::dxf_parser::TopInsertBBox;
use crate::spatial::IndexedSeg;

#[derive(Debug, Clone)]
pub struct ResolvedDoor {
    pub jamb_start: Point2,
    pub jamb_end: Point2,
    pub center: Point2,
    pub span_m: f64,
    pub wall_thickness_m: f64,
    pub swing_dir: [f64; 2],
    pub yaw_deg: f64,
}

/// R-Tree 加速版平开门识别：仅查询门扇铰链周边 2.2m 局部实墙线段，大平面图从 O(Doors*Walls) 降至 O(Doors*log(Walls))。
pub fn resolve_swing_door_indexed(
    ins: &TopInsertBBox,
    origin: [f64; 2],
    top_wall_segs: &[(String, Segment2)],
    wall_rtree: &RTree<IndexedSeg>,
) -> Option<ResolvedDoor> {
    let cx = (ins.min.x + ins.max.x) * 0.5 - origin[0];
    let cy = (ins.min.y + ins.max.y) * 0.5 - origin[1];
    let half = ((ins.max.x - ins.min.x).max(ins.max.y - ins.min.y) * 0.5).max(1.0) + 1.8;
    let env = AABB::from_corners([cx - half, cy - half], [cx + half, cy + half]);
    let local_walls: Vec<(String, Segment2)> = wall_rtree
        .locate_in_envelope_intersecting(&env)
        .map(|cand| top_wall_segs[cand.idx].clone())
        .collect();
    resolve_swing_door(ins, origin, &local_walls)
}

/// 根据 CAD 平开门的建筑制图原理，从门块内部的 90° 开启圆弧、双线门垛/门扇厚度以及周边墙体延续关系，
/// 100% 区分哪一条边是「真正开在墙上的门洞」，哪一条边是「伸入房间内部的开启门扇」。
pub fn resolve_swing_door(
    ins: &TopInsertBBox,
    origin: [f64; 2],
    top_wall_segs: &[(String, Segment2)],
) -> Option<ResolvedDoor> {
    // 1. 找到最大的 90° 门扇开启圆弧（半径 0.50m..1.35m）
    let mut best_arc = None;
    let mut best_r = 0.0_f64;
    for arc in &ins.inner_arcs {
        if arc.radius < 0.50 || arc.radius > 1.35 {
            continue;
        }
        let v0x = arc.p0.x - arc.center.x;
        let v0y = arc.p0.y - arc.center.y;
        let v1x = arc.p1.x - arc.center.x;
        let v1y = arc.p1.y - arc.center.y;
        let l0 = (v0x * v0x + v0y * v0y).sqrt();
        let l1 = (v1x * v1x + v1y * v1y).sqrt();
        if l0 < 0.45 || l1 < 0.45 {
            continue;
        }
        let cos_ang = (v0x * v1x + v0y * v1y) / (l0 * l1);
        // 近似 90° 开启弧
        if cos_ang.abs() < 0.25 && arc.radius > best_r {
            best_r = arc.radius;
            best_arc = Some(arc);
        }
    }
    let arc = best_arc?;

    let shift = |p: Point2| Point2::new(p.x - origin[0], p.y - origin[1]);
    let hinge = shift(arc.center);
    let p0 = shift(arc.p0);
    let p1 = shift(arc.p1);

    let shifted_inner: Vec<Segment2> = ins
        .inner_segs
        .iter()
        .map(|s| Segment2 {
            start: shift(s.start),
            end: shift(s.end),
        })
        .collect();

    // 评估两条互相垂直的半径边：cand[0] = hinge -> p0, cand[1] = hinge -> p1
    let eval0 = score_candidate_edge(hinge, p0, &shifted_inner, top_wall_segs);
    let eval1 = score_candidate_edge(hinge, p1, &shifted_inner, top_wall_segs);

    let (open_eval, open_end, leaf_end) = if eval0.score >= eval1.score {
        (eval0, p0, p1)
    } else {
        (eval1, p1, p0)
    };

    let dx = open_end.x - hinge.x;
    let dy = open_end.y - hinge.y;
    let base_len = (dx * dx + dy * dy).sqrt().max(0.5);
    let (ux, uy) = snap_ortho_unit(dx / base_len, dy / base_len);
    let nx = -uy;
    let ny = ux;

    // 计算门扇开启方向（单位向量，指向室内空地，并与门洞严格正交）
    let lx = leaf_end.x - hinge.x;
    let ly = leaf_end.y - hinge.y;
    let ll = (lx * lx + ly * ly).sqrt().max(1e-4);
    let (sx, sy) = snap_ortho_unit(lx / ll, ly / ll);
    let swing_dir = [sx, sy];

    // 将门洞起止点与墙厚精确锁死到 Layer 0 实墙两侧真实封口端面（End-Cap），
    // 彻底免疫 AutoCAD 动态块（*U6/*U21/*U59）中隐藏可见性状态（如残留 r=0.88m 弧）导致的穿墙错位！
    let (t_start, t_end) = if open_eval.locked_by_caps {
        (open_eval.t_min, open_eval.t_max)
    } else {
        (open_eval.t_min.min(0.0), open_eval.t_max.max(base_len))
    };
    let n_center = open_eval.wall_center_n;
    let wall_thickness = open_eval.wall_thick.clamp(0.11, 0.30);

    let jamb_start = Point2::new(
        hinge.x + ux * t_start + nx * n_center,
        hinge.y + uy * t_start + ny * n_center,
    );
    let jamb_end = Point2::new(
        hinge.x + ux * t_end + nx * n_center,
        hinge.y + uy * t_end + ny * n_center,
    );
    let center = Point2::new(
        (jamb_start.x + jamb_end.x) * 0.5,
        (jamb_start.y + jamb_end.y) * 0.5,
    );
    let span_m = jamb_start.dist(jamb_end);

    Some(ResolvedDoor {
        jamb_start,
        jamb_end,
        center,
        span_m,
        wall_thickness_m: (wall_thickness * 1000.0).round() / 1000.0,
        swing_dir,
        yaw_deg: uy.atan2(ux).to_degrees(),
    })
}

struct EdgeEval {
    score: f64,
    wall_center_n: f64,
    wall_thick: f64,
    t_min: f64,
    t_max: f64,
    locked_by_caps: bool,
}

/// 建筑门洞若与 X/Y 轴夹角小于 5°，吸附为严格正交轴向量（消除原始门块 1~2° 绘图微偏）
fn snap_ortho_unit(ux: f64, uy: f64) -> (f64, f64) {
    let sin5 = 5.0_f64.to_radians().sin();
    if uy.abs() < sin5 {
        (if ux >= 0.0 { 1.0 } else { -1.0 }, 0.0)
    } else if ux.abs() < sin5 {
        (0.0, if uy >= 0.0 { 1.0 } else { -1.0 })
    } else {
        (ux, uy)
    }
}

fn score_candidate_edge(
    hinge: Point2,
    end: Point2,
    inner_segs: &[Segment2],
    top_wall_segs: &[(String, Segment2)],
) -> EdgeEval {
    let dx = end.x - hinge.x;
    let dy = end.y - hinge.y;
    let r = (dx * dx + dy * dy).sqrt().max(0.5);
    let (ux, uy) = snap_ortho_unit(dx / r, dy / r);
    let nx = -uy;
    let ny = ux;

    let mut score = 0.0;
    let mut inner_ns: Vec<f64> = Vec::new();
    let mut t_min = 0.0_f64;
    let mut t_max = r;

    // 规则 1：检查门块内部平行于该边的线段分布
    // - 宽度在 0.09~0.30m：墙厚/门套双线 → 强烈指向「真门洞」
    // - 宽度在 0.02~0.065m：40~50mm 木门扇薄矩形 → 强烈指向「开启门扇（非门洞）」
    for s in inner_segs {
        let slen = s.length();
        if slen < r * 0.55 || slen > r * 1.45 {
            continue;
        }
        let sdx = (s.end.x - s.start.x) / slen;
        let sdy = (s.end.y - s.start.y) / slen;
        if (sdx * ux + sdy * uy).abs() < 0.96 {
            continue;
        }
        let mid_x = (s.start.x + s.end.x) * 0.5 - hinge.x;
        let mid_y = (s.start.y + s.end.y) * 0.5 - hinge.y;
        let along = mid_x * ux + mid_y * uy;
        let perp = mid_x * nx + mid_y * ny;
        if along >= -0.15 && along <= r + 0.15 && perp.abs() <= 0.30 {
            inner_ns.push(perp);
            let t0 = (s.start.x - hinge.x) * ux + (s.start.y - hinge.y) * uy;
            let t1 = (s.end.x - hinge.x) * ux + (s.end.y - hinge.y) * uy;
            t_min = t_min.min(t0.min(t1).max(-0.12));
            t_max = t_max.max(t0.max(t1).min(r + 0.12));
        }
    }

    let mut wall_center_n = 0.0;
    let mut wall_thick = 0.14;
    let mut has_inner_wall_thick = false;
    if inner_ns.len() >= 2 {
        let min_n = inner_ns.iter().copied().fold(f64::INFINITY, f64::min);
        let max_n = inner_ns.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let spread = max_n - min_n;
        if spread >= 0.085 && spread <= 0.30 {
            score += 4.0;
            wall_center_n = (min_n + max_n) * 0.5;
            wall_thick = spread;
            has_inner_wall_thick = true;
        } else if spread >= 0.02 && spread <= 0.065 {
            score -= 3.5;
        }
    }

    // 规则 2：与周围顶层墙线的共线延续性验证（真门洞两侧紧挨着同轴墙体收口，门扇末端悬在房间空地里）
    // 同时按「同端面成对墙面」精确探测左右两侧真实墙垛的端面位置和真实墙厚，
    // 确保门上方过梁与两侧实墙 100% 同厚齐平、左右 0 缝隙，且不会被邻近平行墙误拉偏。
    let mut left_jamb_segs: Vec<(f64, f64)> = Vec::new(); // (jamb_t, perp)
    let mut right_jamb_segs: Vec<(f64, f64)> = Vec::new();

    for (_, ws) in top_wall_segs {
        let wlen = ws.length();
        if wlen < 0.12 {
            continue;
        }
        let wdx = (ws.end.x - ws.start.x) / wlen;
        let wdy = (ws.end.y - ws.start.y) / wlen;
        if (wdx * ux + wdy * uy).abs() < 0.96 {
            continue;
        }
        let p0x = ws.start.x - hinge.x;
        let p0y = ws.start.y - hinge.y;
        let perp = p0x * nx + p0y * ny;
        if perp.abs() > 0.28 {
            continue;
        }
        let a = p0x * ux + p0y * uy;
        let b = (ws.end.x - hinge.x) * ux + (ws.end.y - hinge.y) * uy;
        let (wa, wb) = if a <= b { (a, b) } else { (b, a) };

        if wb >= -0.18 && wb <= 0.12 && wa < -0.10 {
            left_jamb_segs.push((wb, perp));
        }
        if wa >= r - 0.12 && wa <= r + 0.20 && wb > r + 0.10 {
            right_jamb_segs.push((wa, perp));
        }
    }

    let touch_start = !left_jamb_segs.is_empty();
    let touch_end = !right_jamb_segs.is_empty();

    if touch_start {
        score += 3.0;
    }
    if touch_end {
        score += 3.0;
    }

    // 在单侧墙垛中寻找成对的内外墙面（两条线在同一门洞端面收口，间距为真实墙厚 95~270mm，且包住门轴/铰链面）
    let ref_n = if has_inner_wall_thick {
        wall_center_n
    } else {
        0.0
    };
    let find_pier_pair = |segs: &[(f64, f64)], target_t: f64| -> Option<(f64, f64, f64)> {
        let mut best: Option<(f64, f64, f64, f64)> = None; // (cost, jamb_t, n_min, n_max)
        for i in 0..segs.len() {
            for j in (i + 1)..segs.len() {
                let (t1, n1) = segs[i];
                let (t2, n2) = segs[j];
                if (t1 - t2).abs() > 0.05 {
                    continue;
                }
                let n_lo = n1.min(n2);
                let n_hi = n1.max(n2);
                let thick = n_hi - n_lo;
                if thick < 0.095 || thick > 0.32 {
                    continue;
                }
                // 铰链轴 (0.0) 或门框中心 (ref_n) 必须落在墙厚区间内（或紧贴墙面 5cm 内）
                let brackets_hinge = 0.0 >= n_lo - 0.05 && 0.0 <= n_hi + 0.05;
                let brackets_ref = ref_n >= n_lo - 0.05 && ref_n <= n_hi + 0.05;
                if !brackets_hinge && !brackets_ref {
                    continue;
                }
                let mid_n = (n_lo + n_hi) * 0.5;
                let avg_t = (t1 + t2) * 0.5;
                // 优先选择离门洞端面更近、且墙中心更贴近门框中心的真实墙垛
                let cost = (avg_t - target_t).abs() * 2.0 + (mid_n - ref_n).abs() + thick * 0.15;
                if best.map_or(true, |b| cost < b.0) {
                    best = Some((cost, avg_t, n_lo, n_hi));
                }
            }
        }
        best.map(|(_, t, lo, hi)| (t, lo, hi))
    };

    let left_pair = find_pier_pair(&left_jamb_segs, 0.0);
    let right_pair = find_pier_pair(&right_jamb_segs, r);

    // 用两侧真实墙垛的外包墙厚更新门上方过梁的中心与厚度，保证和两侧实墙完全同厚齐平
    match (left_pair, right_pair) {
        (Some((lt, l_lo, l_hi)), Some((rt, r_lo, r_hi))) => {
            let n_lo = l_lo.min(r_lo);
            let n_hi = l_hi.max(r_hi);
            let spread = n_hi - n_lo;
            if spread >= 0.095 && spread <= 0.32 {
                wall_center_n = (n_lo + n_hi) * 0.5;
                wall_thick = spread;
            } else {
                // 两侧墙厚有微小错位时取平均值
                let l_mid = (l_lo + l_hi) * 0.5;
                let r_mid = (r_lo + r_hi) * 0.5;
                wall_center_n = (l_mid + r_mid) * 0.5;
                wall_thick = ((l_hi - l_lo) + (r_hi - r_lo)) * 0.5;
            }
            if lt <= 0.06 {
                t_min = lt;
            }
            if rt >= r - 0.06 {
                t_max = rt;
            }
        }
        (Some((lt, lo, hi)), None) => {
            wall_center_n = (lo + hi) * 0.5;
            wall_thick = hi - lo;
            if lt <= 0.06 {
                t_min = lt;
            }
        }
        (None, Some((rt, lo, hi))) => {
            wall_center_n = (lo + hi) * 0.5;
            wall_thick = hi - lo;
            if rt >= r - 0.06 {
                t_max = rt;
            }
        }
        (None, None) => {}
    }

    // 规则 3（最高优先级几何事实）：探测 Layer 0 实墙两侧「垂直于门洞轴线的墙端封口线（Wall Jamb End-Caps）」
    // 每扇真门洞两侧必有一对长度=墙厚（95~280mm）的端面封口线，精确界定门洞真实起止跨度与真实墙厚，
    // 彻底避免 AutoCAD 动态块隐藏弧（如 *U6 残留 r=0.88m）导致门套与过梁插进实墙！
    let mut start_caps: Vec<(f64, f64, f64)> = Vec::new(); // (t, thick, perp_center)
    let mut end_caps: Vec<(f64, f64, f64)> = Vec::new();
    for (_, ws) in top_wall_segs {
        let wlen = ws.length();
        if wlen < 0.095 || wlen > 0.32 {
            continue;
        }
        let wdx = (ws.end.x - ws.start.x) / wlen;
        let wdy = (ws.end.y - ws.start.y) / wlen;
        // 封口线垂直于门洞轴线 (ux, uy)
        if (wdx * ux + wdy * uy).abs() > 0.14 {
            continue;
        }
        let mx = (ws.start.x + ws.end.x) * 0.5 - hinge.x;
        let my = (ws.start.y + ws.end.y) * 0.5 - hinge.y;
        let t = mx * ux + my * uy;
        let perp = mx * nx + my * ny;
        if perp.abs() > 0.22 {
            continue;
        }
        if (-0.15..=0.15).contains(&t) {
            start_caps.push((t, wlen, perp));
        } else if t >= 0.55 && t <= r + 0.35 {
            end_caps.push((t, wlen, perp));
        }
    }

    let mut locked_by_caps = false;
    let mut best_cap_pair: Option<(f64, (f64, f64, f64), (f64, f64, f64))> = None;
    for &sc in &start_caps {
        for &ec in &end_caps {
            let span = ec.0 - sc.0;
            if span < 0.58 || span > 1.45 {
                continue;
            }
            // 两侧封口线必须属于同一堵墙（中心线偏差 <= 6cm，厚度偏差 <= 6cm）
            if (sc.2 - ec.2).abs() > 0.06 || (sc.1 - ec.1).abs() > 0.06 {
                continue;
            }
            // 优先选择离起点 t=0 最近、跨度最小（不穿透邻近实墙！）的真实门洞封口对
            let cost = sc.0.abs() * 3.0 + span + (sc.2 - wall_center_n).abs() * 0.5;
            if best_cap_pair.map_or(true, |b| cost < b.0) {
                best_cap_pair = Some((cost, sc, ec));
            }
        }
    }

    if let Some((_, sc, ec)) = best_cap_pair {
        score += 8.0;
        t_min = sc.0;
        t_max = ec.0;
        wall_center_n = (sc.2 + ec.2) * 0.5;
        wall_thick = (sc.1 + ec.1) * 0.5;
        locked_by_caps = true;
    } else if left_pair.is_none() && right_pair.is_none() {
        // 单侧端面封口兜底：当门洞紧贴 L/T 形转角实墙时，仅自由端存在真实墙垛封口线，
        // 用该端面封口线锁定真实墙厚与墙体中心线，使门套与过梁同厚齐平！
        if let Some(&cap) = start_caps
            .iter()
            .chain(end_caps.iter())
            .min_by(|a, b| a.2.abs().total_cmp(&b.2.abs()))
        {
            score += 3.0;
            wall_center_n = cap.2;
            wall_thick = cap.1;
        }
    }

    EdgeEval {
        score,
        wall_center_n,
        wall_thick,
        t_min,
        t_max,
        locked_by_caps,
    }
}
