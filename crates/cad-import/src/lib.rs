pub mod door_extract;
pub mod dxf_parser;
pub mod spatial;
pub mod wall_extract;

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Instant;

use anyhow::Result;
use arch_schema::{
    CadLegend, CadUnderlay, FurnitureKind, FurnitureProxy, ImportReport, InteriorDocument,
    LayerRole, LayerSummary, Opening, OpeningKind, Point2, ProjectMeta, Segment2,
};
use rstar::AABB;
use serde::{Deserialize, Serialize};

use crate::door_extract::resolve_swing_door_indexed;
use crate::dxf_parser::{
    discover_dxf_sheets, flatten_dxf_with_roi, parse_dxf_file, CadSheetCandidate, TopInsertBBox,
};
use crate::spatial::build_segment_rtree;
use crate::wall_extract::{extract_walls_planar, ArchContext};

/// CAD 导入配置：支持大图按子图索引或显式世界坐标 ROI（米）精准裁剪解析。
#[derive(Debug, Clone, Default)]
pub struct ImportOptions {
    /// 显式世界坐标裁剪框 `[min_x, min_y, max_x, max_y]`（单位：米），优先级高于 `sheet_index`
    pub roi: Option<[f64; 4]>,
    /// 多图幅 CAD 文件中指定导入第几个子图（按 `discover_dxf_sheets` 评分排序后的索引，默认 0）
    pub sheet_index: Option<usize>,
}

/// 各阶段毫秒级耗时统计（便于大型 CAD 平面图性能分析）
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CadTimingStats {
    pub parse_ms: f64,
    pub sheet_discover_ms: f64,
    pub flatten_ms: f64,
    pub openings_furn_ms: f64,
    pub wall_extract_ms: f64,
    pub total_ms: f64,
    pub skipped_noise_entities: usize,
    pub skipped_non_solid_hatches: usize,
    pub pruned_out_of_roi_inserts: usize,
}

pub struct ImportOutput {
    pub document: InteriorDocument,
    pub report: ImportReport,
    pub underlay: CadUnderlay,
    pub legends: Vec<CadLegend>,
    pub sheets: Vec<CadSheetCandidate>,
    pub timing: CadTimingStats,
}

/// 快速扫描并列出大型/多图幅 CAD 文件中的所有候选子图框（零图块炸开）。
pub fn list_dxf_sheets(path: &Path) -> Result<Vec<CadSheetCandidate>> {
    let parsed = parse_dxf_file(path)?;
    Ok(discover_dxf_sheets(&parsed))
}

/// 根据中文天正 T3 家装施工图常见图层命名做默认归类
pub fn classify_layer_name(name: &str, seg_count_in_bbox: usize) -> LayerRole {
    let lower = name.to_lowercase();
    if name.contains("标注") || lower.contains("dim") || name.contains("图纸") || name.contains("文字")
    {
        return LayerRole::Annotation;
    }
    if name.contains("飘窗") {
        return LayerRole::BayWindow;
    }
    if name.contains("窗帘") || lower.contains("curtain") {
        return LayerRole::Curtain;
    }
    if name.contains("窗") || lower.contains("window") || lower.contains("win") {
        return LayerRole::Window;
    }
    if name.contains("门") || lower.contains("door") {
        return LayerRole::Door;
    }
    if name.contains("家具") || lower.contains("furn") || lower == "jj" {
        return LayerRole::Furniture;
    }
    if name.contains("柱") || lower.contains("column") {
        return LayerRole::Column;
    }
    if name.contains("墙") || lower.contains("wall") || name.contains("保温") {
        return LayerRole::Wall;
    }
    if name.contains("地漏")
        || name.contains("下水")
        || name.contains("落水管")
        || name.contains("气表")
        || name.contains("空调")
        || name.contains("栏杆")
        || lower.contains("wipeout")
    {
        return LayerRole::Utility;
    }
    // 实测经验：很多施工图 T3 导出后主体墙线落在图层 0
    if name == "0" && seg_count_in_bbox >= 20 {
        return LayerRole::Wall;
    }
    LayerRole::Unknown
}

fn compute_dense_bbox(segments: &[dxf_parser::FlatSegment]) -> [f64; 4] {
    let mut xs: Vec<f64> = Vec::with_capacity(segments.len() * 2);
    let mut ys: Vec<f64> = Vec::with_capacity(segments.len() * 2);
    for fs in segments {
        if fs.seg.start.x.abs() < 1e-3 && fs.seg.start.y.abs() < 1e-3 {
            continue;
        }
        xs.push(fs.seg.start.x);
        xs.push(fs.seg.end.x);
        ys.push(fs.seg.start.y);
        ys.push(fs.seg.end.y);
    }
    if xs.is_empty() {
        return [0.0, 0.0, 10.0, 10.0];
    }
    xs.sort_by(|a, b| a.total_cmp(b));
    ys.sort_by(|a, b| a.total_cmp(b));
    // Use 1st..99th percentile + 1.5m margin to ignore stray origin entities
    let lo = (xs.len() as f64 * 0.01) as usize;
    let hi = ((xs.len() as f64 * 0.99) as usize).min(xs.len() - 1);
    let margin = 1.5;
    [
        xs[lo] - margin,
        ys[lo] - margin,
        xs[hi] + margin,
        ys[hi] + margin,
    ]
}

/// 结合四项真实建筑与图纸信号求解床头朝向（不再盲信 DXF 块的局部 rot_deg）：
/// 1. 靠墙检测：床头紧贴全高实墙/剪力墙，床尾面对开阔室内空间
/// 2. 床头柜对齐：两侧相邻的 Nightstand 永远紧贴床头那一端
/// 3. 长短轴约束：标准住宅床（如 2.1×1.6m / 2.1×1.9m）床头沿床宽短边布置、垂直于床长轴
/// 4. CAD 图块内部重心：枕头+床头板线条密度明显偏向床头侧
///
/// 朝向约定（与 mesh-gen 一致，床头位于局部 -Y，即世界 (+sin(yaw), -cos(yaw))）：
/// - yaw =   0° -> 床头在南 (-Y)，人面向北 (+Y)
/// - yaw =  90° -> 床头在东 (+X)，人面向西 (-X)
/// - yaw = 180° -> 床头在北 (+Y)，人面向南 (-Y)
/// - yaw = 270° -> 床头在西 (-X)，人面向东 (+X)
fn resolve_bed_orientations(
    furniture: &mut [FurnitureProxy],
    raw_furn_dense: &[Point2],
    walls: &[arch_schema::Wall],
) {
    let nightstands: Vec<Point2> = furniture
        .iter()
        .filter(|f| f.kind == FurnitureKind::Nightstand)
        .map(|f| f.center)
        .collect();

    let solid_polys: Vec<&Vec<Point2>> = walls
        .iter()
        .filter(|w| {
            matches!(
                w.role,
                arch_schema::WallRole::Wall | arch_schema::WallRole::StructuralColumn
            ) && w.base_z_m < 0.01
        })
        .filter_map(|w| w.footprint.as_ref())
        .collect();

    let hits_wall = |pt: Point2| -> bool {
        solid_polys.iter().any(|poly| point_in_poly_2d(pt, poly))
    };

    for (idx, f) in furniture.iter_mut().enumerate() {
        if !matches!(f.kind, FurnitureKind::BedDouble | FurnitureKind::BedSingle) {
            continue;
        }
        let cx = f.center.x;
        let cy = f.center.y;
        let bw = f.size_m[0];
        let bd = f.size_m[1];
        let dense = raw_furn_dense.get(idx).copied();

        // 候选：(headboard_dir_x, headboard_dir_y, yaw_deg, bed_len_along_dir, bed_width_perp)
        let candidates = [
            (0.0_f64, -1.0_f64, 0.0_f64, bd, bw),   // 南墙床头
            (1.0_f64, 0.0_f64, 90.0_f64, bw, bd),   // 东墙床头
            (0.0_f64, 1.0_f64, 180.0_f64, bd, bw),  // 北墙床头
            (-1.0_f64, 0.0_f64, 270.0_f64, bw, bd), // 西墙床头
        ];

        let mut best_yaw = f.yaw_deg;
        let mut best_score = f64::NEG_INFINITY;

        for (hx, hy, yaw_deg, bed_len, bed_w) in candidates {
            let mut score = 0.0_f64;
            let px_u = -hy;
            let py_u = hx;

            // 1. 长轴约束：床长通常大于床宽（2.0~2.2m vs 1.2~1.95m）
            if bed_len > bed_w + 0.06 {
                score += 3.0;
            } else if bed_w > bed_len + 0.06 {
                score -= 2.0;
            }

            // 2. 实墙靠背 vs 床尾开阔（在床头外侧 8cm/16cm 采样 3 个点）
            let mut head_wall_hits = 0usize;
            let mut foot_wall_hits = 0usize;
            for frac in [-0.30_f64, 0.0, 0.30] {
                let lat = frac * bed_w;
                let h_hit = [0.08, 0.16].iter().any(|&off| {
                    hits_wall(Point2::new(
                        cx + hx * (bed_len * 0.5 + off) + px_u * lat,
                        cy + hy * (bed_len * 0.5 + off) + py_u * lat,
                    ))
                });
                if h_hit {
                    head_wall_hits += 1;
                }
                let f_hit = hits_wall(Point2::new(
                    cx - hx * (bed_len * 0.5 + 0.14) + px_u * lat,
                    cy - hy * (bed_len * 0.5 + 0.14) + py_u * lat,
                ));
                if f_hit {
                    foot_wall_hits += 1;
                }
            }
            score += (head_wall_hits as f64) * 2.2;
            if foot_wall_hits == 0 {
                score += 1.5;
            } else {
                score -= (foot_wall_hits as f64) * 1.5;
            }

            // 3. 床头柜位置对齐（床头柜永远紧贴床头两端）
            for &ns in &nightstands {
                let dx = ns.x - cx;
                let dy = ns.y - cy;
                let along = dx * hx + dy * hy;
                let lateral = (dx * px_u + dy * py_u).abs();
                if along.abs() <= bed_len * 0.65
                    && lateral >= bed_w * 0.42
                    && lateral <= bed_w * 0.5 + 0.85
                {
                    if along > bed_len * 0.18 {
                        score += 4.5;
                    } else if along < -bed_len * 0.18 {
                        score -= 4.5;
                    }
                }
            }

            // 4. CAD 图块内部枕头/床头线密度重心偏向
            if let Some(dc) = dense {
                let d_proj = (dc.x - cx) * hx + (dc.y - cy) * hy;
                if d_proj > 0.04 {
                    score += 2.5;
                } else if d_proj < -0.04 {
                    score -= 1.5;
                }
            }

            if score > best_score {
                best_score = score;
                best_yaw = yaw_deg;
            }
        }

        f.yaw_deg = best_yaw;
    }
}

fn point_in_poly_2d(p: Point2, poly: &[Point2]) -> bool {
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

/// 将打包成一个长条图块的「休闲椅 + 圆茶几 + 凳子」组合块按长轴空隙拆分为独立低矮代理体块，
/// 彻底避免把阳台休闲桌椅误判为 2.55m 通顶大衣柜堵死阳台
fn split_curved_seating_group(
    ins: &TopInsertBBox,
    origin: [f64; 2],
) -> Vec<(FurnitureKind, &'static str, Point2, [f64; 3])> {
    if ins.inner_segs.is_empty() {
        return Vec::new();
    }
    let horiz = (ins.max.x - ins.min.x) >= (ins.max.y - ins.min.y);
    let mut intervals: Vec<(f64, f64, f64, f64)> = Vec::new(); // (long_min, long_max, short_min, short_max)
    for s in &ins.inner_segs {
        let ax = s.start.x - origin[0];
        let ay = s.start.y - origin[1];
        let bx = s.end.x - origin[0];
        let by = s.end.y - origin[1];
        if horiz {
            intervals.push((ax.min(bx), ax.max(bx), ay.min(by), ay.max(by)));
        } else {
            intervals.push((ay.min(by), ay.max(by), ax.min(bx), ax.max(bx)));
        }
    }
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut clusters: Vec<(f64, f64, f64, f64, usize)> = Vec::new();
    for (l0, l1, s0, s1) in intervals {
        if let Some(last) = clusters.last_mut() {
            if l0 <= last.1 + 0.06 {
                last.1 = last.1.max(l1);
                last.2 = last.2.min(s0);
                last.3 = last.3.max(s1);
                last.4 += 1;
                continue;
            }
        }
        clusters.push((l0, l1, s0, s1, 1));
    }

    let mut out = Vec::new();
    for (idx, &(l0, l1, s0, s1, cnt)) in clusters.iter().enumerate() {
        let lw = l1 - l0;
        let sw = s1 - s0;
        if lw < 0.28 || sw < 0.22 || cnt < 3 {
            continue;
        }
        let (cx, cy, w, d) = if horiz {
            ((l0 + l1) * 0.5, (s0 + s1) * 0.5, lw, sw)
        } else {
            ((s0 + s1) * 0.5, (l0 + l1) * 0.5, sw, lw)
        };
        // 位于两侧椅子之间且直径更大的圆桌作为矮茶几（0.50m），两侧略小的为休闲椅（0.68m）
        let is_center_table =
            idx > 0 && idx + 1 < clusters.len() && (w - d).abs() < 0.08 && w.min(d) >= 0.48;
        let (kind, label, h) = if is_center_table {
            (FurnitureKind::CoffeeTable, "阳台小茶几", 0.50)
        } else {
            (FurnitureKind::GenericBox, "阳台休闲椅", 0.68)
        };
        out.push((
            kind,
            label,
            Point2::new(cx, cy),
            [(w * 100.0).round() / 100.0, (d * 100.0).round() / 100.0, h],
        ));
    }
    out
}

/// 识别建筑 CAD 图纸中的「A C / AC / A/C / 空调」图例标记：
/// - 独立出现的 "AC" / "A/C" / "空调"（排除「空调检修口」等纯说明文字或键盘字母串 Q/W/E/A/S）
/// - 分开标注在空调位斜线两侧的成对单字母 "A" 与 "C"（间距 0.15~1.25m，自动排除周边有 Q/W/E/S 键帽字母的电脑键盘块）
fn extract_ac_markers(shifted_texts: &[(String, Point2, String)]) -> Vec<Point2> {
    let mut markers: Vec<Point2> = Vec::new();
    let mut a_pts: Vec<Point2> = Vec::new();
    let mut c_pts: Vec<Point2> = Vec::new();
    let mut keyboard_pts: Vec<Point2> = Vec::new();

    for (_, pos, txt) in shifted_texts {
        let clean: String = txt
            .trim()
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        let up = clean.to_uppercase();
        if matches!(up.as_str(), "Q" | "W" | "E" | "S" | "D" | "F") {
            keyboard_pts.push(*pos);
        } else if up == "A" {
            a_pts.push(*pos);
        } else if up == "C" {
            c_pts.push(*pos);
        } else if up == "AC"
            || up == "A/C"
            || (clean.contains("空调") && !clean.contains("检修口"))
        {
            markers.push(*pos);
        }
    }

    // 配对最近的 A 和 C（跳过周围 25cm 内出现 Q/W/E/S 的电脑键盘字母）
    let near_keyboard = |p: Point2| keyboard_pts.iter().any(|&kp| kp.dist(p) < 0.25);
    let mut used_c = vec![false; c_pts.len()];
    for &ap in &a_pts {
        if near_keyboard(ap) {
            continue;
        }
        let mut best_ci = None;
        let mut best_d = 1.25_f64;
        for (ci, &cp) in c_pts.iter().enumerate() {
            if used_c[ci] || near_keyboard(cp) {
                continue;
            }
            let d = ap.dist(cp);
            if d >= 0.10 && d < best_d {
                best_d = d;
                best_ci = Some(ci);
            }
        }
        if let Some(ci) = best_ci {
            used_c[ci] = true;
            let cp = c_pts[ci];
            markers.push(Point2::new((ap.x + cp.x) * 0.5, (ap.y + cp.y) * 0.5));
        }
    }
    markers
}

fn in_bbox(p: Point2, bbox: [f64; 4]) -> bool {
    p.x >= bbox[0] && p.x <= bbox[2] && p.y >= bbox[1] && p.y <= bbox[3]
}

fn guess_furniture_kind(w: f64, d: f64, nearby_text: Option<&str>) -> (FurnitureKind, f64) {
    let (long_side, short_side) = if w >= d { (w, d) } else { (d, w) };
    if let Some(txt) = nearby_text {
        if txt.contains("冰箱") {
            return (FurnitureKind::Fridge, 1.85);
        }
        if txt.contains("窗帘") {
            return (FurnitureKind::Curtain, 2.60);
        }
    }
    if long_side >= 1.9 && long_side <= 2.35 && short_side >= 1.45 && short_side <= 2.15 {
        return (FurnitureKind::BedDouble, 1.15);
    }
    if long_side >= 2.0 && short_side >= 0.72 && short_side <= 2.3 {
        return (FurnitureKind::Sofa, 0.80);
    }
    if long_side >= 2.2 && short_side >= 0.35 && short_side <= 0.70 {
        return (FurnitureKind::Wardrobe, 2.55);
    }
    if long_side >= 0.90 && long_side <= 1.35 && short_side >= 0.50 && short_side <= 0.80 {
        return (FurnitureKind::CoffeeTable, 0.42);
    }
    if long_side >= 1.2 && long_side <= 1.8 && short_side >= 0.8 && short_side <= 1.5 {
        return (FurnitureKind::DiningTable, 0.75);
    }
    if long_side >= 0.40 && long_side <= 0.60 && short_side >= 0.38 && short_side <= 0.55 {
        return (FurnitureKind::Nightstand, 0.52);
    }
    if long_side >= 0.55 && long_side <= 0.85 && short_side >= 0.40 && short_side <= 0.60 {
        return (FurnitureKind::Vanity, 0.82);
    }
    (FurnitureKind::GenericBox, 0.75)
}

/// 自动定位主户型有效边界：
/// - 单户型图纸（宽/高 <= 36m）：直接取 1%..99% 稳健外包框
/// - 多图幅 / 含总平或楼栋大图的图纸（如 04.dxf 左侧 121m 楼栋总平 + 右下 10m 精装户型图）：
///   按 1.5m 空间网格对「墙体/门窗/家具」图层做连通分量聚类，结合室内门窗密度、家具密度、
///   室内房间标注关键词（卧/厅/厨/卫/阳台）及单户合理尺度（5~32m）自动选中真正的主户型！
fn select_primary_apartment_bbox(flat: &dxf_parser::FlattenedDxf) -> [f64; 4] {
    let dense = compute_dense_bbox(&flat.segments);
    let span_x = dense[2] - dense[0];
    let span_y = dense[3] - dense[1];
    if span_x <= 36.0 && span_y <= 36.0 {
        return dense;
    }

    // 预统计各图层总线段数，过滤掉与室内户型无关的标注/轴网/图框/总平虚线
    let mut layer_counts: HashMap<&str, usize> = HashMap::new();
    for fs in &flat.segments {
        *layer_counts.entry(fs.layer.as_str()).or_insert(0) += 1;
    }
    let role_of = |lay: &str| -> LayerRole {
        classify_layer_name(lay, *layer_counts.get(lay).unwrap_or(&0))
    };

    // 1.5m 网格聚类所有室内相关图元（Wall / Column / Door / Window / BayWindow / Furniture / Curtain）
    let cell_size = 1.5_f64;
    let mut cells: HashMap<(i32, i32), [f64; 4]> = HashMap::new();
    let mut cell_furn: HashMap<(i32, i32), usize> = HashMap::new();
    let mut cell_open: HashMap<(i32, i32), usize> = HashMap::new();

    for fs in &flat.segments {
        if fs.seg.start.x.abs() < 1e-3 && fs.seg.start.y.abs() < 1e-3 {
            continue;
        }
        let r = role_of(&fs.layer);
        if !matches!(
            r,
            LayerRole::Wall
                | LayerRole::Column
                | LayerRole::Door
                | LayerRole::Window
                | LayerRole::BayWindow
                | LayerRole::Furniture
                | LayerRole::Curtain
        ) {
            continue;
        }
        let mx = (fs.seg.start.x + fs.seg.end.x) * 0.5;
        let my = (fs.seg.start.y + fs.seg.end.y) * 0.5;
        let key = ((mx / cell_size).floor() as i32, (my / cell_size).floor() as i32);
        let b = cells
            .entry(key)
            .or_insert([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY]);
        for p in [fs.seg.start, fs.seg.end] {
            b[0] = b[0].min(p.x);
            b[1] = b[1].min(p.y);
            b[2] = b[2].max(p.x);
            b[3] = b[3].max(p.y);
        }
        if matches!(r, LayerRole::Furniture | LayerRole::Curtain) {
            *cell_furn.entry(key).or_insert(0) += 1;
        } else if matches!(r, LayerRole::Door | LayerRole::Window | LayerRole::BayWindow) {
            *cell_open.entry(key).or_insert(0) += 1;
        }
    }
    if cells.is_empty() {
        return dense;
    }

    // BFS 合并相邻网格（1 格 Chebyshev 邻域，容忍 <= 2.5m 走廊/门洞，自动隔开 >= 4m 的其他图幅）
    let mut visited: HashSet<(i32, i32)> = HashSet::new();
    let mut best_score = f64::NEG_INFINITY;
    let mut best_bbox = dense;

    for &start_cell in cells.keys() {
        if visited.contains(&start_cell) {
            continue;
        }
        let mut queue = vec![start_cell];
        visited.insert(start_cell);
        let mut cb = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        let mut furn_segs = 0usize;
        let mut open_segs = 0usize;
        let mut cell_cnt = 0usize;
        while let Some(c) = queue.pop() {
            cell_cnt += 1;
            if let Some(b) = cells.get(&c) {
                cb[0] = cb[0].min(b[0]);
                cb[1] = cb[1].min(b[1]);
                cb[2] = cb[2].max(b[2]);
                cb[3] = cb[3].max(b[3]);
            }
            furn_segs += *cell_furn.get(&c).unwrap_or(&0);
            open_segs += *cell_open.get(&c).unwrap_or(&0);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    let nb = (c.0 + dx, c.1 + dy);
                    if cells.contains_key(&nb) && !visited.contains(&nb) {
                        visited.insert(nb);
                        queue.push(nb);
                    }
                }
            }
        }
        let cw = cb[2] - cb[0];
        let ch = cb[3] - cb[1];
        let max_s = cw.max(ch);
        let min_s = cw.min(ch);
        if max_s < 3.5 || cell_cnt < 4 {
            continue;
        }

        // 统计该连通块内的门窗/家具 INSERT 与室内房间标注词
        let mut open_ins = 0usize;
        let mut furn_ins = 0usize;
        for ins in &flat.top_inserts {
            let cx = (ins.min.x + ins.max.x) * 0.5;
            let cy = (ins.min.y + ins.max.y) * 0.5;
            if cx >= cb[0] - 0.5 && cx <= cb[2] + 0.5 && cy >= cb[1] - 0.5 && cy <= cb[3] + 0.5 {
                match role_of(&ins.layer) {
                    LayerRole::Door | LayerRole::Window | LayerRole::BayWindow => open_ins += 1,
                    LayerRole::Furniture | LayerRole::Curtain => furn_ins += 1,
                    _ => {}
                }
            }
        }
        let mut room_texts = 0usize;
        for t in &flat.texts {
            if t.pos.x >= cb[0] - 0.5
                && t.pos.x <= cb[2] + 0.5
                && t.pos.y >= cb[1] - 0.5
                && t.pos.y <= cb[3] + 0.5
            {
                let s = t.text.as_str();
                if s.contains("卧")
                    || s.contains("厅")
                    || s.contains("厨")
                    || s.contains("卫")
                    || s.contains("阳台")
                    || s.contains("书房")
                    || s.contains("玄关")
                {
                    room_texts += 1;
                }
            }
        }

        let mut score = 0.0_f64;
        score += ((open_segs as f64) * 3.0 + (open_ins as f64) * 40.0).min(500.0);
        score += ((furn_segs as f64) * 0.6 + (furn_ins as f64) * 20.0).min(450.0);
        score += ((room_texts as f64) * 65.0).min(400.0);
        if (5.0..=32.0).contains(&max_s) && min_s >= 3.5 {
            score += 350.0;
        } else if max_s > 45.0 {
            score -= 260.0; // 楼栋总平 / 多拼大图惩罚
        }
        if score > best_score {
            best_score = score;
            let margin = 0.85;
            best_bbox = [cb[0] - margin, cb[1] - margin, cb[2] + margin, cb[3] + margin];
        }
    }
    best_bbox
}

pub fn import_dxf_interior(path: &Path) -> Result<ImportOutput> {
    import_dxf_interior_with_options(path, &ImportOptions::default())
}

pub fn import_dxf_interior_with_options(
    path: &Path,
    opts: &ImportOptions,
) -> Result<ImportOutput> {
    let t_total = Instant::now();

    // 阶段 1：流式解析 DXF（跳过 TABLES/OBJECTS/非结构 HATCH/标注噪声）
    let t_parse = Instant::now();
    let parsed = parse_dxf_file(path)?;
    let parse_ms = t_parse.elapsed().as_secs_f64() * 1000.0;

    // 阶段 2：零图块炸开快速发现所有子图框，选定目标 ROI
    let t_disc = Instant::now();
    let sheets = discover_dxf_sheets(&parsed);
    let sheet_discover_ms = t_disc.elapsed().as_secs_f64() * 1000.0;

    let selected_roi = if let Some(explicit) = opts.roi {
        Some(explicit)
    } else if let Some(idx) = opts.sheet_index {
        sheets.get(idx).or_else(|| sheets.first()).map(|s| s.bbox_m)
    } else if sheets.len() > 1 {
        sheets.first().map(|s| s.bbox_m)
    } else {
        None
    };

    // 阶段 3：ROI 裁剪扁平化（多图幅大图自动跳过 90%+ 框外 INSERT 图块展开！）
    let t_flat = Instant::now();
    let flat = flatten_dxf_with_roi(&parsed, selected_roi);
    let flatten_ms = t_flat.elapsed().as_secs_f64() * 1000.0;

    let t_of = Instant::now();
    let raw_bbox = if let Some(explicit) = opts.roi {
        explicit
    } else if let Some(idx) = opts.sheet_index {
        sheets
            .get(idx)
            .or_else(|| sheets.first())
            .map(|s| s.bbox_m)
            .unwrap_or_else(|| select_primary_apartment_bbox(&flat))
    } else if sheets.len() > 1 {
        sheets
            .first()
            .map(|s| s.bbox_m)
            .unwrap_or_else(|| select_primary_apartment_bbox(&flat))
    } else {
        select_primary_apartment_bbox(&flat)
    };
    let origin = [
        (raw_bbox[0] + raw_bbox[2]) * 0.5,
        (raw_bbox[1] + raw_bbox[3]) * 0.5,
    ];

    let mut layer_names: HashSet<String> = HashSet::new();
    for k in flat.layer_entity_counts.keys() {
        layer_names.insert(k.clone());
    }
    for k in flat.layer_insert_counts.keys() {
        layer_names.insert(k.clone());
    }

    let mut segs_per_layer: HashMap<String, Vec<Segment2>> = HashMap::new();
    for fs in &flat.segments {
        if in_bbox(fs.seg.start, raw_bbox) && in_bbox(fs.seg.end, raw_bbox) {
            let shifted = Segment2 {
                start: Point2::new(fs.seg.start.x - origin[0], fs.seg.start.y - origin[1]),
                end: Point2::new(fs.seg.end.x - origin[0], fs.seg.end.y - origin[1]),
            };
            segs_per_layer
                .entry(fs.layer.clone())
                .or_default()
                .push(shifted);
        }
    }

    let mut texts_per_layer: HashMap<String, usize> = HashMap::new();
    let mut shifted_texts = Vec::new();
    for t in &flat.texts {
        *texts_per_layer.entry(t.layer.clone()).or_insert(0) += 1;
        if in_bbox(t.pos, raw_bbox) {
            shifted_texts.push((
                t.layer.clone(),
                Point2::new(t.pos.x - origin[0], t.pos.y - origin[1]),
                t.text.clone(),
            ));
        }
    }

    let mut warnings = Vec::new();
    let mut layers = Vec::new();
    let mut layer_roles: HashMap<String, LayerRole> = HashMap::new();

    for name in layer_names {
        let segs = segs_per_layer.get(&name).map(|v| v.as_slice()).unwrap_or(&[]);
        let role = classify_layer_name(&name, segs.len());
        if name == "0" && role == LayerRole::Wall {
            warnings.push(
                "检测到图层 0 包含大量建筑墙体线段，已自动归类为 Wall（导入确认界面可手动调整）"
                    .to_string(),
            );
        }
        layer_roles.insert(name.clone(), role);

        let bbox_m = if segs.is_empty() {
            None
        } else {
            let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
            for s in segs {
                for p in [s.start, s.end] {
                    b[0] = b[0].min(p.x);
                    b[1] = b[1].min(p.y);
                    b[2] = b[2].max(p.x);
                    b[3] = b[3].max(p.y);
                }
            }
            Some(b)
        };

        layers.push(LayerSummary {
            name: name.clone(),
            suggested_role: role,
            entity_count: *flat.layer_entity_counts.get(&name).unwrap_or(&0),
            segment_count: segs.len(),
            insert_count: *flat.layer_insert_counts.get(&name).unwrap_or(&0),
            text_count: *texts_per_layer.get(&name).unwrap_or(&0),
            bbox_m,
        });
    }
    layers.sort_by(|a, b| b.segment_count.cmp(&a.segment_count));

    // Collect TOP-LEVEL wall segments, separating SOLID walls vs DASHED overhead beams/projections!
    let mut top_wall_segs: Vec<(String, Segment2)> = Vec::new();
    let mut dashed_segs: Vec<(String, Segment2)> = Vec::new();
    let mut ac_louver_segs: Vec<Segment2> = Vec::new();
    for fs in &flat.segments {
        if fs.from_block {
            continue;
        }
        if !in_bbox(fs.seg.start, raw_bbox) || !in_bbox(fs.seg.end, raw_bbox) {
            continue;
        }
        let shifted = Segment2 {
            start: Point2::new(fs.seg.start.x - origin[0], fs.seg.start.y - origin[1]),
            end: Point2::new(fs.seg.end.x - origin[0], fs.seg.end.y - origin[1]),
        };
        if fs.layer.contains("空调格栅") || fs.layer.contains("格栅") {
            ac_louver_segs.push(shifted);
            continue;
        }
        if fs.is_dashed {
            dashed_segs.push((fs.layer.clone(), shifted));
            continue;
        }
        if fs.layer.contains("贴砖") || fs.layer.contains("保温") {
            continue;
        }
        if matches!(
            layer_roles.get(&fs.layer),
            Some(LayerRole::Wall | LayerRole::Column)
        ) {
            top_wall_segs.push((fs.layer.clone(), shifted));
        }
    }

    // Extract SOLID HATCH boundary loops (承重剪力墙 / 构造柱)
    let mut structural_hatches: Vec<Vec<Point2>> = Vec::new();
    for h in &flat.solid_hatches {
        let is_struct = h.pattern.eq_ignore_ascii_case("SOLID")
            || h.layer.to_lowercase().contains("column")
            || h.layer.contains("柱")
            || h.layer.contains("剪力");
        if !is_struct {
            continue;
        }
        if h.pts.iter().any(|&p| in_bbox(p, raw_bbox)) {
            structural_hatches.push(
                h.pts
                    .iter()
                    .map(|p| Point2::new(p.x - origin[0], p.y - origin[1]))
                    .collect(),
            );
        }
    }

    // Extract «A C» / «AC» / «空调» marker positions (architectural CAD convention: A + C straddling a diagonal = Air Conditioner!)
    let ac_markers = extract_ac_markers(&shifted_texts);

    // Extract vertical drain pipe circles (下水落水管标志 -> 包立管竖井)
    let mut pipe_circles: Vec<Point2> = Vec::new();
    for c in &flat.circles {
        if (c.layer.contains("落水管") || c.layer.contains("下水") || c.layer.contains("立管"))
            && in_bbox(c.center, raw_bbox)
        {
            pipe_circles.push(Point2::new(c.center.x - origin[0], c.center.y - origin[1]));
        }
    }

    let default_h = 2.85;

    // Extract openings and furniture proxies FIRST so planar wall builder knows exact window/door locations!
    let mut openings = Vec::new();
    let mut furniture = Vec::new();
    let mut open_idx = 1usize;
    let mut furn_idx = 1usize;

    // Collect architectural Bay Window boxes from 飘窗轮廓线 (built as real BayWindowSill + BayWindowSoffit)
    let mut bay_window_boxes: Vec<(Point2, Point2)> = Vec::new();
    for poly in &flat.closed_polys {
        if !in_bbox(poly.min, raw_bbox) || !in_bbox(poly.max, raw_bbox) {
            continue;
        }
        if matches!(layer_roles.get(&poly.layer), Some(LayerRole::BayWindow)) {
            let w = poly.max.x - poly.min.x;
            let d = poly.max.y - poly.min.y;
            if w.max(d) >= 1.0 && w.min(d) >= 0.45 {
                let bmin = Point2::new(poly.min.x - origin[0], poly.min.y - origin[1]);
                let bmax = Point2::new(poly.max.x - origin[0], poly.max.y - origin[1]);
                bay_window_boxes.push((bmin, bmax));
            }
        }
    }

    // 构建顶层实墙 R-Tree，供平开门吸附 O(log N) 局部邻域查询
    let top_wall_only_segs: Vec<Segment2> = top_wall_segs.iter().map(|(_, s)| *s).collect();
    let top_wall_rtree = build_segment_rtree(&top_wall_only_segs, 0.0);

    let mut raw_furn_dense: Vec<Point2> = Vec::new();
    let mut raw_furn_ent_counts: Vec<usize> = Vec::new();
    let mut raw_furn_arc_counts: Vec<usize> = Vec::new();

    for ins in &flat.top_inserts {
        if !in_bbox(ins.min, raw_bbox) || !in_bbox(ins.max, raw_bbox) {
            continue;
        }
        let mut role = *layer_roles.get(&ins.layer).unwrap_or(&LayerRole::Unknown);
        // Promote Layer 0 INSERTs whose inner geometry lives on 原始窗线 / 门 layers,
        // and promote 原始栏杆/护栏 INSERTs as panoramic balcony glazing/railing openings!
        let is_railing = ins.layer.contains("栏杆")
            || ins.layer.contains("护栏")
            || ins.layer.to_lowercase().contains("railing");
        if ins.layer == "0" {
            if ins.inner_layers.iter().any(|l| l.contains("窗")) {
                role = LayerRole::Window;
            } else if ins.inner_layers.iter().any(|l| l.contains("门")) {
                role = LayerRole::Door;
            }
        } else if is_railing {
            role = LayerRole::Window;
        }

        let w = ins.max.x - ins.min.x;
        let d = ins.max.y - ins.min.y;
        let center = Point2::new(
            (ins.min.x + ins.max.x) * 0.5 - origin[0],
            (ins.min.y + ins.max.y) * 0.5 - origin[1],
        );

        match role {
            LayerRole::Door | LayerRole::Window | LayerRole::BayWindow => {
                // 跨图层门扇检测：不仅检查 Door 图层，也检查 WINDOW 图层上的 90° 平开门块（如天正门窗合层图块 M_A23MCU）
                if role == LayerRole::Door
                    || (role == LayerRole::Window && !ins.inner_arcs.is_empty())
                {
                    if let Some(door) =
                        resolve_swing_door_indexed(ins, origin, &top_wall_segs, &top_wall_rtree)
                    {
                        let is_h = (door.jamb_end.x - door.jamb_start.x).abs()
                            >= (door.jamb_end.y - door.jamb_start.y).abs();
                        let (ow, od) = if is_h {
                            (door.span_m, door.wall_thickness_m)
                        } else {
                            (door.wall_thickness_m, door.span_m)
                        };
                        openings.push(Opening {
                            id: format!("O-{:03}", open_idx),
                            kind: if door.span_m >= 0.94
                                && (ins.layer.contains("原始") || role == LayerRole::Window)
                            {
                                OpeningKind::EntryDoor
                            } else {
                                OpeningKind::Door
                            },
                            center: door.center,
                            width_m: (ow * 100.0).round() / 100.0,
                            depth_m: (od * 100.0).round() / 100.0,
                            sill_height_m: 0.0,
                            height_m: 2.10,
                            yaw_deg: door.yaw_deg,
                            jamb_start: Some(door.jamb_start),
                            jamb_end: Some(door.jamb_end),
                            swing_dir: Some(door.swing_dir),
                            source_block: Some(ins.block_name.clone()),
                            layer: ins.layer.clone(),
                        });
                        open_idx += 1;
                        continue;
                    }
                }
                let is_on_bay = role == LayerRole::Window
                    && bay_window_boxes.iter().any(|&(bmin, bmax)| {
                        center.x >= bmin.x - 0.25
                            && center.x <= bmax.x + 0.25
                            && center.y >= bmin.y - 0.25
                            && center.y <= bmax.y + 0.25
                    });
                let (kind, sill, height) = match role {
                    LayerRole::BayWindow => (OpeningKind::BayWindow, 0.50, 1.75),
                    LayerRole::Window if is_railing => (OpeningKind::Window, 0.15, 2.25),
                    LayerRole::Window if is_on_bay => (OpeningKind::BayWindow, 0.50, 1.75),
                    LayerRole::Window => (OpeningKind::Window, 0.85, 1.55),
                    _ => {
                        if w.max(d) > 1.8 {
                            (OpeningKind::SlidingDoor, 0.02, 2.35)
                        } else {
                            (OpeningKind::Door, 0.0, 2.10)
                        }
                    }
                };
                let (js, je) = if w >= d {
                    (
                        Point2::new(center.x - w * 0.5, center.y),
                        Point2::new(center.x + w * 0.5, center.y),
                    )
                } else {
                    (
                        Point2::new(center.x, center.y - d * 0.5),
                        Point2::new(center.x, center.y + d * 0.5),
                    )
                };
                openings.push(Opening {
                    id: format!("O-{:03}", open_idx),
                    kind,
                    center,
                    width_m: (w * 100.0).round() / 100.0,
                    depth_m: (d * 100.0).round() / 100.0,
                    sill_height_m: sill,
                    height_m: height,
                    yaw_deg: ins.rot_deg,
                    jamb_start: Some(js),
                    jamb_end: Some(je),
                    swing_dir: None,
                    source_block: Some(ins.block_name.clone()),
                    layer: ins.layer.clone(),
                });
                open_idx += 1;
            }
            LayerRole::Furniture | LayerRole::Curtain => {
                if w < 0.25 && d < 0.25 {
                    continue;
                }
                // 1) 若外包框异常超大（> 6m，典型原点漂移离群点），做百分位裁剪；
                // 2) 若是长条靠墙电视柜带前方视线箭头（长边 >= 2.0m、完整深度 0.60~1.25m、但主体 8%~92% 密集区深度 <= 0.55m），
                //    用主体密集区厚度还原真实电视柜体（避免视线箭头把 45cm 电视柜误撑成 90cm 沙发！）
                let tw = ins.trimmed_max.x - ins.trimmed_min.x;
                let td = ins.trimmed_max.y - ins.trimmed_min.y;
                let is_outlier_block = (w > 6.0 || d > 6.0)
                    && ((tw > 0.2 && tw < w * 0.65) || (td > 0.2 && td < d * 0.65));
                let is_tv_with_rays = role == LayerRole::Furniture
                    && ((d >= 2.0 && w > 0.58 && w <= 1.25 && tw >= 0.25 && tw <= 0.55)
                        || (w >= 2.0 && d > 0.58 && d <= 1.25 && td >= 0.25 && td <= 0.55));
                let (fw, fd, fcenter) = if is_outlier_block {
                    (
                        tw,
                        td,
                        Point2::new(
                            (ins.trimmed_min.x + ins.trimmed_max.x) * 0.5 - origin[0],
                            (ins.trimmed_min.y + ins.trimmed_max.y) * 0.5 - origin[1],
                        ),
                    )
                } else if is_tv_with_rays {
                    if d >= w {
                        (
                            tw,
                            d,
                            Point2::new(
                                (ins.trimmed_min.x + ins.trimmed_max.x) * 0.5 - origin[0],
                                center.y,
                            ),
                        )
                    } else {
                        (
                            w,
                            td,
                            Point2::new(
                                center.x,
                                (ins.trimmed_min.y + ins.trimmed_max.y) * 0.5 - origin[1],
                            ),
                        )
                    }
                } else {
                    (w, d, center)
                };

                // 识别「多件弧形休闲桌椅组合块」（如阳台两把弧形椅+圆茶几打包成一个 1.6~3.8m 块），
                // 严禁误判成通顶衣柜，按长轴空隙拆分成独立的低矮座椅与小圆茶几！
                if role == LayerRole::Furniture
                    && fw.max(fd) >= 1.55
                    && fw.min(fd) <= 0.75
                    && ins.inner_arcs.len() >= 10
                {
                    let split_items = split_curved_seating_group(ins, origin);
                    // 只有真正拆出 >= 2 件独立低矮桌椅时才替换（避免把单件带衣架弧线的 1.8m 衣柜拆错！）
                    if split_items.len() >= 2 {
                        for (sub_kind, sub_label, sub_center, sub_size) in split_items {
                            furniture.push(FurnitureProxy {
                                id: format!("F-{:02}", furn_idx),
                                label: format!("{} {}", sub_label, furn_idx),
                                kind: sub_kind,
                                center: sub_center,
                                size_m: sub_size,
                                yaw_deg: ins.rot_deg,
                                room_id: None,
                                source_block: Some(ins.block_name.clone()),
                                material_hint: "default_clay".to_string(),
                            });
                            raw_furn_dense.push(sub_center);
                            raw_furn_ent_counts.push(20);
                            raw_furn_arc_counts.push(4);
                            furn_idx += 1;
                        }
                        continue;
                    }
                }

                let nearby = shifted_texts
                    .iter()
                    .find(|(_, pos, _)| pos.dist(fcenter) < 0.8)
                    .map(|(_, _, txt)| txt.as_str());
                let (kind, height) = if role == LayerRole::Curtain {
                    (FurnitureKind::Curtain, 2.65)
                } else if fw.max(fd) >= 2.2 && fw.min(fd) <= 0.55 {
                    (FurnitureKind::TvCabinet, 0.45)
                } else if is_wardrobe_hanger_block(ins, fw, fd) {
                    (FurnitureKind::Wardrobe, 2.20)
                } else {
                    guess_furniture_kind(fw, fd, nearby)
                };
                furniture.push(FurnitureProxy {
                    id: format!("F-{:02}", furn_idx),
                    label: format!("{:?} {}", kind, furn_idx),
                    kind,
                    center: fcenter,
                    size_m: [
                        (fw * 100.0).round() / 100.0,
                        (fd * 100.0).round() / 100.0,
                        height,
                    ],
                    yaw_deg: ins.rot_deg,
                    room_id: None,
                    source_block: Some(ins.block_name.clone()),
                    material_hint: "default_clay".to_string(),
                });
                raw_furn_dense.push(Point2::new(
                    ins.dense_center.x - origin[0],
                    ins.dense_center.y - origin[1],
                ));
                raw_furn_ent_counts.push(ins.entity_count);
                raw_furn_arc_counts.push(ins.inner_arcs.len());
                furn_idx += 1;
            }
            _ => {}
        }
    }

    // 补充识别「散线型窗户 / 外凸飘窗 / 阳台 L 形护栏 / 阳台推拉门」（直接用 LINE/LWPOLYLINE 画在 WINDOW 图层而未成块的图纸，如 04.dxf）
    extract_loose_window_openings(
        &flat,
        raw_bbox,
        origin,
        &layer_roles,
        &top_wall_segs,
        &mut openings,
        &mut bay_window_boxes,
        &mut open_idx,
    );

    // 补充识别「炸开（EXPLODE）的散线家具图层」（如 04.dxf 中家具全部散落在 家具 图层而非 INSERT 图块）
    extract_loose_furniture_clusters(
        &flat,
        raw_bbox,
        origin,
        &layer_roles,
        &shifted_texts,
        &mut furniture,
        &mut raw_furn_dense,
        &mut raw_furn_ent_counts,
        &mut raw_furn_arc_counts,
        &mut furn_idx,
    );

    // 先剔除叠在大型家具（沙发/床）之上的高密度 2D 人物/配景手绘图块（如坐在沙发上敲电脑的人像 *U32），
    // 而不误伤独立摆放在餐厅空地上的精细餐桌椅图块！
    let mut remove_entourage = vec![false; furniture.len()];
    for j in 0..furniture.len() {
        let area_j = (furniture[j].size_m[0] * furniture[j].size_m[1]).max(0.05);
        let ents_j = raw_furn_ent_counts.get(j).copied().unwrap_or(0);
        if area_j > 2.2 || ents_j < 450 || (ents_j as f64 / area_j) < 250.0 {
            continue;
        }
        let cj = furniture[j].center;
        let on_larger_furn = furniture.iter().enumerate().any(|(i, fi)| {
            if i == j {
                return false;
            }
            let area_i = fi.size_m[0] * fi.size_m[1];
            area_i >= area_j * 1.8
                && (cj.x - fi.center.x).abs() <= fi.size_m[0] * 0.52
                && (cj.y - fi.center.y).abs() <= fi.size_m[1] * 0.52
        });
        if on_larger_furn {
            remove_entourage[j] = true;
        }
    }
    if remove_entourage.iter().any(|&r| r) {
        let mut new_f = Vec::with_capacity(furniture.len());
        let mut new_d = Vec::with_capacity(raw_furn_dense.len());
        let mut new_e = Vec::with_capacity(raw_furn_ent_counts.len());
        let mut new_a = Vec::with_capacity(raw_furn_arc_counts.len());
        for (idx, f) in furniture.into_iter().enumerate() {
            if !remove_entourage[idx] {
                new_f.push(f);
                if let Some(&d) = raw_furn_dense.get(idx) {
                    new_d.push(d);
                }
                if let Some(&ec) = raw_furn_ent_counts.get(idx) {
                    new_e.push(ec);
                }
                if let Some(&ac) = raw_furn_arc_counts.get(idx) {
                    new_a.push(ac);
                }
            }
        }
        furniture = new_f;
        raw_furn_dense = new_d;
        raw_furn_ent_counts = new_e;
        raw_furn_arc_counts = new_a;
    }

    // Smart Sofa + Rug + CoffeeTable disambiguation:
    // 针对大型客厅「沙发+茶几+地毯」组合图块（面积 >= 4.2m² 且非床）：
    // 将底块转为 2cm 地毯，沿背对电视柜（或最靠墙）一侧生成 0.90m 深主沙发，并在沙发正前方 0.36m 处居中生成独立茶几，零重叠！
    let bay_offset = furniture.len().saturating_sub(raw_furn_dense.len());
    let tv_centers: Vec<Point2> = furniture
        .iter()
        .filter(|f| f.kind == FurnitureKind::TvCabinet)
        .map(|f| f.center)
        .collect();
    let mut split_additions = Vec::new();
    for i in bay_offset..furniture.len() {
        let area_i = furniture[i].size_m[0] * furniture[i].size_m[1];
        let min_side = furniture[i].size_m[0].min(furniture[i].size_m[1]);
        if area_i < 4.2
            || min_side < 1.6
            || matches!(
                furniture[i].kind,
                FurnitureKind::BedDouble | FurnitureKind::BedSingle | FurnitureKind::Rug
            )
        {
            continue;
        }
        let c_i = furniture[i].center;
        // 若附近有“卧”字房间标注（卧室床+床头柜合并块），绝不误拆为客厅地毯+沙发！
        let in_bedroom = shifted_texts.iter().any(|(_, tp, txt)| {
            txt.contains("卧") && tp.dist(c_i) <= 2.4
        });
        if in_bedroom {
            continue;
        }
        let orig_w = furniture[i].size_m[0];
        let orig_d = furniture[i].size_m[1];
        let dense_pt = raw_furn_dense[i - bay_offset];

        // 若有独立茶几落在内部则保留并归类；否则在沙发前方自动生成零重叠茶几
        let mut has_inner_table = false;
        for j in bay_offset..furniture.len() {
            if i == j {
                continue;
            }
            let c_j = furniture[j].center;
            let area_j = furniture[j].size_m[0] * furniture[j].size_m[1];
            if area_j < area_i * 0.45
                && (c_j.x - c_i.x).abs() < orig_w * 0.45
                && (c_j.y - c_i.y).abs() < orig_d * 0.45
            {
                furniture[j].kind = FurnitureKind::CoffeeTable;
                furniture[j].size_m[2] = 0.40;
                furniture[j].label = format!("CoffeeTable {}", furniture[j].id);
                has_inner_table = true;
                break;
            }
        }

        // 将外框转为 2cm 贴地地毯
        furniture[i].kind = FurnitureKind::Rug;
        furniture[i].size_m[2] = 0.02;
        furniture[i].label = format!("Rug {}", furniture[i].id);

        // 根据附近电视柜朝向决定主沙发贴在哪一侧（沙发永远正对电视柜！）
        let nearest_tv = tv_centers
            .iter()
            .copied()
            .min_by(|a, b| a.dist(c_i).total_cmp(&b.dist(c_i)));

        let sofa_depth = 0.90;
        let (sofa_center, sofa_size, sofa_yaw, table_center, table_size) = if orig_d >= orig_w {
            let on_right = if let Some(tv) = nearest_tv {
                tv.x < c_i.x // 电视在西侧 -> 沙发坐东朝西！
            } else {
                dense_pt.x >= c_i.x
            };
            let sx = if on_right {
                c_i.x + orig_w * 0.5 - sofa_depth * 0.5
            } else {
                c_i.x - orig_w * 0.5 + sofa_depth * 0.5
            };
            // mesh-gen 约定：yaw=90° 靠背在东(+X)朝西，yaw=270° 靠背在西(-X)朝东
            let syaw = if on_right { 90.0 } else { 270.0 };
            let tx = if on_right {
                sx - sofa_depth * 0.5 - 0.36 - 0.28
            } else {
                sx + sofa_depth * 0.5 + 0.36 + 0.28
            };
            (
                Point2::new(sx, c_i.y),
                [sofa_depth, (orig_d * 0.88).min(2.65), 0.80],
                syaw,
                Point2::new(tx, c_i.y),
                [0.56, 1.12, 0.40],
            )
        } else {
            let on_top = if let Some(tv) = nearest_tv {
                tv.y < c_i.y // 电视在南侧 -> 沙发坐北朝南！
            } else {
                dense_pt.y >= c_i.y
            };
            let sy = if on_top {
                c_i.y + orig_d * 0.5 - sofa_depth * 0.5
            } else {
                c_i.y - orig_d * 0.5 + sofa_depth * 0.5
            };
            let syaw = if on_top { 180.0 } else { 0.0 };
            let ty = if on_top {
                sy - sofa_depth * 0.5 - 0.36 - 0.28
            } else {
                sy + sofa_depth * 0.5 + 0.36 + 0.28
            };
            (
                Point2::new(c_i.x, sy),
                [(orig_w * 0.88).min(2.65), sofa_depth, 0.80],
                syaw,
                Point2::new(c_i.x, ty),
                [1.12, 0.56, 0.40],
            )
        };

        split_additions.push(FurnitureProxy {
            id: format!("F-{:02}", furn_idx),
            label: format!("Sofa {}", furn_idx),
            kind: FurnitureKind::Sofa,
            center: sofa_center,
            size_m: sofa_size,
            yaw_deg: sofa_yaw,
            room_id: None,
            source_block: furniture[i].source_block.clone(),
            material_hint: "sofa_boucle_cream".to_string(),
        });
        furn_idx += 1;

        if !has_inner_table {
            split_additions.push(FurnitureProxy {
                id: format!("F-{:02}", furn_idx),
                label: format!("CoffeeTable {}", furn_idx),
                kind: FurnitureKind::CoffeeTable,
                center: table_center,
                size_m: table_size,
                yaw_deg: sofa_yaw,
                room_id: None,
                source_block: furniture[i].source_block.clone(),
                material_hint: "default_clay".to_string(),
            });
            furn_idx += 1;
        }
    }
    furniture.extend(split_additions);

    // Now build seamless zero-overlap planar architectural structures!
    let arch_ctx = ArchContext {
        solid_wall_segs: &top_wall_segs,
        dashed_segs: &dashed_segs,
        structural_hatches: &structural_hatches,
        bay_window_boxes: &bay_window_boxes,
        ac_louver_segs: &ac_louver_segs,
        ac_markers: &ac_markers,
        pipe_circles: &pipe_circles,
    };
    let openings_furn_ms = t_of.elapsed().as_secs_f64() * 1000.0;
    let t_wall = Instant::now();
    let (walls, extra_openings, floor_footprint) =
        extract_walls_planar(&arch_ctx, &openings, default_h);
    let wall_extract_ms = t_wall.elapsed().as_secs_f64() * 1000.0;
    openings.extend(extra_openings);

    // 语义纠偏（完全基于客观空间邻接与图元几何特征，零硬编码）：
    // 1) 床头柜（Nightstand）只可能紧挨着床；远离床且靠近湿区（落水管/烟道）的按图元弧线数量区分座便/洁具（Toilet）或洗手台（Vanity）；
    // 2) 湿区内靠近冰箱或含多圆环灶具图元的台面（水槽/燃气灶）归类为厨房台面（KitchenCounter）；
    // 3) 干燥卧室/书房内远离湿区的 0.70~1.50m × 0.45~0.70m 方台归类为书桌/梳妆台（Desk）而非浴室柜（Vanity）。
    let bed_centers: Vec<(Point2, f64)> = furniture
        .iter()
        .filter(|f| matches!(f.kind, FurnitureKind::BedDouble | FurnitureKind::BedSingle))
        .map(|f| (f.center, f.size_m[0].max(f.size_m[1]) * 0.5 + 0.95))
        .collect();
    let fridge_centers: Vec<Point2> = furniture
        .iter()
        .filter(|f| f.kind == FurnitureKind::Fridge)
        .map(|f| f.center)
        .collect();
    let wet_anchors: Vec<Point2> = pipe_circles
        .iter()
        .copied()
        .chain(
            walls
                .iter()
                .filter(|w| w.role == arch_schema::WallRole::Flue)
                .map(|w| Point2::new((w.start.x + w.end.x) * 0.5, (w.start.y + w.end.y) * 0.5)),
        )
        .chain(
            furniture
                .iter()
                .filter(|f| matches!(f.kind, FurnitureKind::Toilet | FurnitureKind::KitchenCounter))
                .map(|f| f.center),
        )
        .chain(
            shifted_texts
                .iter()
                .filter(|(_, _, txt)| txt.contains("卫") || txt.contains("浴") || txt.contains("厨"))
                .map(|(_, pos, _)| *pos),
        )
        .collect();
    for (idx, f) in furniture.iter_mut().enumerate() {
        let near_wet = wet_anchors.iter().any(|&wp| f.center.dist(wp) <= 2.3);
        let near_fridge = fridge_centers.iter().any(|&fp| f.center.dist(fp) <= 2.85);
        let ent_cnt = raw_furn_ent_counts.get(idx).copied().unwrap_or(0);
        let arc_cnt = raw_furn_arc_counts.get(idx).copied().unwrap_or(0);
        let long = f.size_m[0].max(f.size_m[1]);
        let short = f.size_m[0].min(f.size_m[1]);

        if f.kind == FurnitureKind::Nightstand {
            let near_bed = bed_centers.iter().any(|&(bc, rad)| f.center.dist(bc) <= rad);
            if !near_bed {
                if near_wet && long <= 0.72 && short >= 0.35 && arc_cnt >= 8 {
                    f.kind = FurnitureKind::Toilet;
                    f.size_m[2] = 0.78;
                } else if near_wet && near_fridge {
                    f.kind = FurnitureKind::KitchenCounter;
                    f.size_m[2] = 0.82;
                } else if near_wet {
                    f.kind = FurnitureKind::Vanity;
                    f.size_m[2] = 0.82;
                } else {
                    f.kind = FurnitureKind::GenericBox;
                    f.size_m[2] = 0.75;
                }
                f.label = format!("{:?} {}", f.kind, f.id);
            }
        } else if f.kind == FurnitureKind::Vanity {
            if !near_wet {
                f.kind = FurnitureKind::Desk;
                f.size_m[2] = 0.75;
                f.label = format!("Desk {}", f.id);
            } else if near_fridge || (ent_cnt >= 150 && long <= 0.95 && short <= 0.55) {
                f.kind = FurnitureKind::KitchenCounter;
                f.size_m[2] = 0.82;
                f.label = format!("KitchenCounter {}", f.id);
            }
        }
    }

    // 过滤掉中心落入室外空调板（AcLedge）内部的越界家具碎片（如组合块超出阳台边界落到室外机位上的虚椅）
    let ac_polys: Vec<&Vec<Point2>> = walls
        .iter()
        .filter(|w| w.role == arch_schema::WallRole::AcLedge)
        .filter_map(|w| w.footprint.as_ref())
        .collect();
    if !ac_polys.is_empty() {
        furniture.retain(|f| !ac_polys.iter().any(|poly| point_in_poly_2d(f.center, poly)));
    }

    // 根据「床长轴 + 实墙靠背 + 床头柜位置 + 图块枕头密度重心」四因子精确求解每张床的真实床头朝向
    resolve_bed_orientations(&mut furniture, &raw_furn_dense, &walls);

    if furniture
        .iter()
        .all(|f| f.source_block.as_deref().unwrap_or("").starts_with("A$C") || f.source_block.as_deref().unwrap_or("").starts_with("*U"))
        && !furniture.is_empty()
    {
        warnings.push(
            "家具块均为匿名块名（A$C.../*U...），建议在阶段 1 使用「2D 标注框快照 + 视觉大模型」自动精准命名所有房间与家具品类及朝向"
                .to_string(),
        );
    }

    let shifted_bbox = [
        raw_bbox[0] - origin[0],
        raw_bbox[1] - origin[1],
        raw_bbox[2] - origin[0],
        raw_bbox[3] - origin[1],
    ];

    let report = ImportReport {
        source_file: path.display().to_string(),
        acad_version: parsed.header.acad_version.clone(),
        detected_encoding: parsed.encoding,
        unit_scale_to_meters: parsed.header.unit_scale_to_meters(),
        apartment_bbox_m: shifted_bbox,
        layers,
        wall_count: walls.len(),
        opening_count: openings.len(),
        furniture_count: furniture.len(),
        warnings,
    };

    let document = InteriorDocument {
        meta: ProjectMeta {
            name: path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("未命名")
                .to_string(),
            default_ceiling_height_m: default_h,
            north_angle_deg: 0.0,
            origin_offset_m: origin,
        },
        rooms: Vec::new(),
        walls,
        openings,
        furniture,
        floor_footprint,
        cameras: Vec::new(),
        sun: Default::default(),
    };

    // Build compact CAD underlay line buffers (by semantic role) + deduplicated snap points
    let mut underlay = CadUnderlay::default();
    let mut snap_grid: HashSet<(i32, i32)> = HashSet::new();
    for (lay, segs) in &segs_per_layer {
        let role = *layer_roles.get(lay).unwrap_or(&LayerRole::Unknown);
        if matches!(role, LayerRole::Annotation | LayerRole::Ignore) {
            continue;
        }
        let target = match role {
            LayerRole::Wall | LayerRole::Column => &mut underlay.wall_lines,
            LayerRole::Door | LayerRole::Window | LayerRole::BayWindow | LayerRole::Curtain => {
                &mut underlay.opening_lines
            }
            LayerRole::Furniture => &mut underlay.furniture_lines,
            _ => &mut underlay.other_lines,
        };
        let collect_snaps = matches!(
            role,
            LayerRole::Wall | LayerRole::Column | LayerRole::Door | LayerRole::Window | LayerRole::BayWindow
        );
        for s in segs {
            let x1 = s.start.x as f32;
            let y1 = s.start.y as f32;
            let x2 = s.end.x as f32;
            let y2 = s.end.y as f32;
            target.extend_from_slice(&[x1, y1, x2, y2]);
            if collect_snaps {
                for (px, py) in [(x1, y1), (x2, y2)] {
                    let key = ((px * 50.0).round() as i32, (py * 50.0).round() as i32); // 2cm dedup
                    if snap_grid.insert(key) {
                        underlay.snap_points.extend_from_slice(&[px, py]);
                    }
                }
            }
        }
    }

    // Extract all distinct CAD legends (vector cutouts grouped by layer + block_name + detected A C air-conditioner ledges)
    let mut legends =
        build_cad_legends(&flat.top_inserts, raw_bbox, origin, &layer_roles, &shifted_texts);
    if !ac_markers.is_empty() {
        // 矢量示意：矩形框 + 对角斜线 + A / C 笔画，直接纳入图例画廊便于核查定位
        let preview_lines: Vec<f32> = vec![
            // 外框 (6,14)..(94,66)
            6.0, 14.0, 94.0, 14.0, 94.0, 14.0, 94.0, 66.0, 94.0, 66.0, 6.0, 66.0, 6.0, 66.0, 6.0, 14.0,
            // 对角斜线
            6.0, 66.0, 94.0, 14.0,
            // 左上字母 A
            22.0, 36.0, 29.0, 20.0, 29.0, 20.0, 36.0, 36.0, 24.5, 31.0, 33.5, 31.0,
            // 右下字母 C
            76.0, 44.0, 66.0, 44.0, 66.0, 44.0, 66.0, 58.0, 66.0, 58.0, 76.0, 58.0,
        ];
        legends.push(CadLegend {
            id: format!("L{:02}", legends.len() + 1),
            block_name: "AC_MARKER".to_string(),
            layer: "0".to_string(),
            category: "fixture".to_string(),
            suggested_label: "空调位 (A C)".to_string(),
            count: ac_markers.len(),
            size_m: [1.15, 0.80],
            instance_centers: ac_markers.iter().map(|p| [p.x, p.y]).collect(),
            preview_lines,
            preview_viewbox: [100.0, 80.0],
        });
    }

    let total_ms = t_total.elapsed().as_secs_f64() * 1000.0;
    let timing = CadTimingStats {
        parse_ms,
        sheet_discover_ms,
        flatten_ms,
        openings_furn_ms,
        wall_extract_ms,
        total_ms,
        skipped_noise_entities: parsed.skipped_entities,
        skipped_non_solid_hatches: parsed.skipped_non_solid_hatches,
        pruned_out_of_roi_inserts: flat.pruned_inserts,
    };

    Ok(ImportOutput {
        document,
        report,
        underlay,
        legends,
        sheets,
        timing,
    })
}

fn build_cad_legends(
    top_inserts: &[TopInsertBBox],
    raw_bbox: [f64; 4],
    origin: [f64; 2],
    layer_roles: &HashMap<String, LayerRole>,
    shifted_texts: &[(String, Point2, String)],
) -> Vec<CadLegend> {
    let mut grouped: HashMap<(String, String), Vec<&TopInsertBBox>> = HashMap::new();
    for ins in top_inserts {
        if !in_bbox(ins.min, raw_bbox) || !in_bbox(ins.max, raw_bbox) {
            continue;
        }
        grouped
            .entry((ins.layer.clone(), ins.block_name.clone()))
            .or_default()
            .push(ins);
    }

    let mut entries: Vec<((String, String), Vec<&TopInsertBBox>)> = grouped.into_iter().collect();
    entries.sort_by(|a, b| a.0.0.cmp(&b.0.0).then_with(|| b.1.len().cmp(&a.1.len())));

    let mut legends = Vec::new();
    for (idx, ((layer, block_name), instances)) in entries.into_iter().enumerate() {
        let rep = instances[0];
        let mut role = *layer_roles.get(&layer).unwrap_or(&LayerRole::Unknown);
        if layer == "0" {
            if rep.inner_layers.iter().any(|l| l.contains("窗")) {
                role = LayerRole::Window;
            } else if rep.inner_layers.iter().any(|l| l.contains("门")) {
                role = LayerRole::Door;
            }
        }
        // 墙体新建填充线里的块如果内部是家具图层，归到厨卫/设备图例
        let is_inner_furn = rep.inner_layers.iter().any(|l| l.contains("家具"));

        let w = (rep.max.x - rep.min.x).max(0.01);
        let d = (rep.max.y - rep.min.y).max(0.01);
        let center_rep = Point2::new(
            (rep.min.x + rep.max.x) * 0.5 - origin[0],
            (rep.min.y + rep.max.y) * 0.5 - origin[1],
        );
        let nearby = shifted_texts
            .iter()
            .find(|(_, pos, _)| pos.dist(center_rep) < 0.8)
            .map(|(_, _, txt)| txt.as_str());

        let (category, suggested_label) = match role {
            LayerRole::Door => {
                let lbl = if w.max(d) > 1.8 {
                    "推拉门"
                } else if layer.contains("原始") {
                    "原始平开门"
                } else {
                    "新建平开门"
                };
                ("door", lbl.to_string())
            }
            LayerRole::Window | LayerRole::BayWindow => ("window", "窗户图例".to_string()),
            LayerRole::Curtain => ("window", "窗帘图例".to_string()),
            LayerRole::Furniture => {
                let (kind, _) = guess_furniture_kind(w, d, nearby);
                let zh = match kind {
                    FurnitureKind::BedDouble => "双人床",
                    FurnitureKind::BedSingle => "单人床",
                    FurnitureKind::Sofa | FurnitureKind::LShapedSofa => "沙发/组合",
                    FurnitureKind::CoffeeTable => "茶几/书桌",
                    FurnitureKind::TvCabinet => "电视柜/长柜",
                    FurnitureKind::Wardrobe => "衣柜/通顶柜",
                    FurnitureKind::DiningTable => "餐桌椅",
                    FurnitureKind::Nightstand => "床头柜/小洁具",
                    FurnitureKind::Fridge => "冰箱",
                    FurnitureKind::Vanity => "洗手台/厨卫器具",
                    _ => "家具图例",
                };
                ("furniture", zh.to_string())
            }
            LayerRole::Utility => {
                let lbl = if layer.contains("地漏") {
                    "地漏标志"
                } else if layer.contains("气表") {
                    "燃气表标志"
                } else if layer.contains("栏杆") {
                    "阳台栏杆"
                } else {
                    "设备标志"
                };
                ("fixture", lbl.to_string())
            }
            _ if is_inner_furn => ("fixture", "厨卫洁具/设备".to_string()),
            _ => ("other", format!("其他图例 ({})", layer)),
        };

        // Cut out vector segments from representative instance into clean SVG viewBox (max side = 100)
        let mut bx0 = f64::INFINITY;
        let mut by0 = f64::INFINITY;
        let mut bx1 = f64::NEG_INFINITY;
        let mut by1 = f64::NEG_INFINITY;
        for s in &rep.inner_segs {
            for p in [s.start, s.end] {
                bx0 = bx0.min(p.x);
                by0 = by0.min(p.y);
                bx1 = bx1.max(p.x);
                by1 = by1.max(p.y);
            }
        }
        let span_x = (bx1 - bx0).max(0.02);
        let span_y = (by1 - by0).max(0.02);
        let scale = 92.0 / span_x.max(span_y);
        let vw = (span_x * scale).max(16.0) as f32 + 8.0;
        let vh = (span_y * scale).max(16.0) as f32 + 8.0;

        // Uniform stride downsampling if an ornate CAD block has > 900 segments
        let stride = (rep.inner_segs.len() / 900).max(1);
        let mut preview_lines = Vec::with_capacity(rep.inner_segs.len().min(900) * 4);
        for (si, s) in rep.inner_segs.iter().enumerate() {
            if si % stride != 0 {
                continue;
            }
            let x1 = ((s.start.x - bx0) * scale) as f32 + 4.0;
            let y1 = ((by1 - s.start.y) * scale) as f32 + 4.0;
            let x2 = ((s.end.x - bx0) * scale) as f32 + 4.0;
            let y2 = ((by1 - s.end.y) * scale) as f32 + 4.0;
            preview_lines.extend_from_slice(&[x1, y1, x2, y2]);
        }

        let instance_centers = instances
            .iter()
            .map(|inst| {
                [
                    (inst.min.x + inst.max.x) * 0.5 - origin[0],
                    (inst.min.y + inst.max.y) * 0.5 - origin[1],
                ]
            })
            .collect();

        legends.push(CadLegend {
            id: format!("L{:02}", idx + 1),
            block_name,
            layer,
            category: category.to_string(),
            suggested_label,
            count: instances.len(),
            size_m: [(w * 100.0).round() / 100.0, (d * 100.0).round() / 100.0],
            instance_centers,
            preview_lines,
            preview_viewbox: [vw, vh],
        });
    }

    // Sort cleanly by category order: door -> window -> furniture -> fixture -> other
    let cat_rank = |c: &str| match c {
        "door" => 0,
        "window" => 1,
        "furniture" => 2,
        "fixture" => 3,
        _ => 4,
    };
    legends.sort_by(|a, b| {
        cat_rank(&a.category)
            .cmp(&cat_rank(&b.category))
            .then_with(|| b.count.cmp(&a.count))
    });
    for (i, l) in legends.iter_mut().enumerate() {
        l.id = format!("L{:02}", i + 1);
    }
    legends
}

/// 识别通用 CAD 衣柜平面图例（矩形柜体 450~720mm 深 × 1.0~3.6m 长，内部含沿长轴均匀排列的横向挂衣杆/衣架条纹）
fn is_wardrobe_hanger_block(ins: &TopInsertBBox, fw: f64, fd: f64) -> bool {
    let short = fw.min(fd);
    let long = fw.max(fd);
    if !(0.45..=0.72).contains(&short) || !(1.00..=3.60).contains(&long) || long / short < 1.6 {
        return false;
    }
    let long_x = fw >= fd;
    let mut hanger_positions: Vec<f64> = Vec::new();
    for s in &ins.inner_segs {
        let dx = (s.end.x - s.start.x).abs();
        let dy = (s.end.y - s.start.y).abs();
        let (along_d, cross_d, mid_along) = if long_x {
            (dx, dy, (s.start.x + s.end.x) * 0.5)
        } else {
            (dy, dx, (s.start.y + s.end.y) * 0.5)
        };
        if cross_d >= (short * 0.38).max(0.20) && cross_d >= along_d * 2.0 {
            hanger_positions.push(mid_along);
        }
    }
    if hanger_positions.len() < 8 {
        return false;
    }
    let min_p = hanger_positions.iter().copied().fold(f64::INFINITY, f64::min);
    let max_p = hanger_positions.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    (max_p - min_p) >= long * 0.50
}

/// 聚类连通线段组件（按轴对齐外包框间隙 <= gap 合并）
fn cluster_segments_by_gap(segs: &[Segment2], gap: f64) -> Vec<Vec<usize>> {
    let n = segs.len();
    if n == 0 {
        return Vec::new();
    }
    // R-Tree 空间加速连通分量聚类：从 O(N^2) 降至 O(N log N)，大图炸开家具/散线窗洞毫秒级完成
    let tree = build_segment_rtree(segs, gap);
    let mut visited = vec![false; n];
    let mut clusters = Vec::new();
    for i in 0..n {
        if visited[i] {
            continue;
        }
        visited[i] = true;
        let mut stack = vec![i];
        let mut comp = Vec::new();
        while let Some(u) = stack.pop() {
            comp.push(u);
            let su = segs[u];
            let env = AABB::from_corners(
                [su.start.x.min(su.end.x) - gap, su.start.y.min(su.end.y) - gap],
                [su.start.x.max(su.end.x) + gap, su.start.y.max(su.end.y) + gap],
            );
            for cand in tree.locate_in_envelope_intersecting(&env) {
                let v = cand.idx;
                if !visited[v] {
                    visited[v] = true;
                    stack.push(v);
                }
            }
        }
        clusters.push(comp);
    }
    clusters
}

/// 识别直接绘制在 WINDOW 图层上的散线窗户、外凸飘窗、L 形阳台栏杆/窗及阳台推拉门（如 04.dxf）
#[allow(clippy::too_many_arguments)]
fn extract_loose_window_openings(
    flat: &dxf_parser::FlattenedDxf,
    raw_bbox: [f64; 4],
    origin: [f64; 2],
    layer_roles: &HashMap<String, LayerRole>,
    top_wall_segs: &[(String, Segment2)],
    openings: &mut Vec<Opening>,
    bay_window_boxes: &mut Vec<(Point2, Point2)>,
    open_idx: &mut usize,
) {
    let mut loose_segs: Vec<Segment2> = Vec::new();
    for fs in &flat.segments {
        if fs.from_block {
            continue;
        }
        if !matches!(layer_roles.get(&fs.layer), Some(LayerRole::Window)) {
            continue;
        }
        if !in_bbox(fs.seg.start, raw_bbox) || !in_bbox(fs.seg.end, raw_bbox) {
            continue;
        }
        let s = Segment2 {
            start: Point2::new(fs.seg.start.x - origin[0], fs.seg.start.y - origin[1]),
            end: Point2::new(fs.seg.end.x - origin[0], fs.seg.end.y - origin[1]),
        };
        if s.length() < 0.03 {
            continue;
        }
        let mid = Point2::new((s.start.x + s.end.x) * 0.5, (s.start.y + s.end.y) * 0.5);
        // 跳过已被已有门窗 INSERT 覆盖的线段
        let covered = openings.iter().any(|o| {
            let hw = (o.width_m * 0.5).max(0.18) + 0.10;
            let hd = (o.depth_m * 0.5).max(0.18) + 0.10;
            (mid.x - o.center.x).abs() <= hw && (mid.y - o.center.y).abs() <= hd
        });
        if !covered {
            loose_segs.push(s);
        }
    }
    if loose_segs.len() < 2 {
        return;
    }

    // 计算主体墙体外包框，用于判断某窗线位于外墙外缘还是室内阳台隔断
    let mut wx0 = f64::INFINITY;
    let mut wy0 = f64::INFINITY;
    let mut wx1 = f64::NEG_INFINITY;
    let mut wy1 = f64::NEG_INFINITY;
    for (_, ws) in top_wall_segs {
        for p in [ws.start, ws.end] {
            wx0 = wx0.min(p.x);
            wy0 = wy0.min(p.y);
            wx1 = wx1.max(p.x);
            wy1 = wy1.max(p.y);
        }
    }

    let clusters = cluster_segments_by_gap(&loose_segs, 0.14);
    for comp in clusters {
        if comp.len() < 2 {
            continue;
        }
        let mut x0 = f64::INFINITY;
        let mut y0 = f64::INFINITY;
        let mut x1 = f64::NEG_INFINITY;
        let mut y1 = f64::NEG_INFINITY;
        let mut h_segs: Vec<Segment2> = Vec::new();
        let mut v_segs: Vec<Segment2> = Vec::new();
        for &si in &comp {
            let s = loose_segs[si];
            for p in [s.start, s.end] {
                x0 = x0.min(p.x);
                y0 = y0.min(p.y);
                x1 = x1.max(p.x);
                y1 = y1.max(p.y);
            }
            if (s.end.x - s.start.x).abs() >= (s.end.y - s.start.y).abs() {
                h_segs.push(s);
            } else {
                v_segs.push(s);
            }
        }
        let bw = x1 - x0;
        let bh = y1 - y0;
        let short = bw.min(bh);
        let long = bw.max(bh);
        if long < 0.45 {
            continue;
        }

        // Case A: 外凸飘窗（统一支持 3 种真实建筑构造，完全由两侧有无实墙与窗线客观判定）：
        // 1) 三面窗外凸飘窗（两侧均无实墙、三面环绕窗线）-> 正面 + 左/右两侧回折玻璃窗
        // 2) 两面转角飘窗（一侧有实墙、另一侧敞口且有窗线）-> 正面 + 敞口侧玻璃窗
        // 3) 单面飘窗（两侧均为实墙夹持）-> 仅正面玻璃窗
        let is_bay_cand = (0.30..=1.05).contains(&short)
            && (1.10..=3.80).contains(&long)
            && h_segs.len() >= 2
            && v_segs.len() >= 2
            && {
                if bh >= bw {
                    let top_h = h_segs.iter().any(|s| ((s.start.y + s.end.y) * 0.5 - y1).abs() < 0.25);
                    let bot_h = h_segs.iter().any(|s| ((s.start.y + s.end.y) * 0.5 - y0).abs() < 0.25);
                    top_h || bot_h
                } else {
                    let left_v = v_segs.iter().any(|s| ((s.start.x + s.end.x) * 0.5 - x0).abs() < 0.25);
                    let right_v = v_segs.iter().any(|s| ((s.start.x + s.end.x) * 0.5 - x1).abs() < 0.25);
                    left_v || right_v
                }
            };

        if is_bay_cand {
            let dup_bay = bay_window_boxes.iter().any(|&(bmin, bmax)| {
                let cx = (x0 + x1) * 0.5;
                let cy = (y0 + y1) * 0.5;
                cx >= bmin.x - 0.25 && cx <= bmax.x + 0.25 && cy >= bmin.y - 0.25 && cy <= bmax.y + 0.25
            });
            if dup_bay {
                continue;
            }
            let cx = (x0 + x1) * 0.5;
            let cy = (y0 + y1) * 0.5;
            let frame_d = 0.08_f64;

            // 检测飘窗某条凸出侧边是否存在全高实墙夹持（若实墙沿凸出深度方向覆盖 >= 15cm，则该侧为实墙而非窗户）
            let side_has_solid_wall = |is_horiz_side: bool, coord_perp: f64, lo_depth: f64, hi_depth: f64| -> bool {
                top_wall_segs.iter().any(|(_, ws)| {
                    if is_horiz_side {
                        // 水平侧墙（例如西向飘窗的北侧或南侧墙）
                        if (ws.start.y - ws.end.y).abs() > 0.03 {
                            return false;
                        }
                        if (ws.start.y - coord_perp).abs() > 0.22 {
                            return false;
                        }
                        let slo = ws.start.x.min(ws.end.x);
                        let shi = ws.start.x.max(ws.end.x);
                        (shi.min(hi_depth) - slo.max(lo_depth)) >= 0.15
                    } else {
                        // 竖直侧墙（例如南向飘窗的西侧或东侧墙）
                        if (ws.start.x - ws.end.x).abs() > 0.03 {
                            return false;
                        }
                        if (ws.start.x - coord_perp).abs() > 0.22 {
                            return false;
                        }
                        let slo = ws.start.y.min(ws.end.y);
                        let shi = ws.start.y.max(ws.end.y);
                        (shi.min(hi_depth) - slo.max(lo_depth)) >= 0.15
                    }
                })
            };

            if bh >= bw {
                // 竖向飘窗（凸向西或东）
                let outer_west = (x0 - wx0).abs() <= (x1 - wx1).abs();
                let side_bot_win = h_segs
                    .iter()
                    .any(|s| ((s.start.y + s.end.y) * 0.5 - y0).abs() < 0.25 && s.length() >= 0.14);
                let side_top_win = h_segs
                    .iter()
                    .any(|s| ((s.start.y + s.end.y) * 0.5 - y1).abs() < 0.25 && s.length() >= 0.14);
                let side_bot_wall = side_has_solid_wall(true, y0, x0, x1);
                let side_top_wall = side_has_solid_wall(true, y1, x0, x1);
                let glaze_bot = side_bot_win && !side_bot_wall;
                let glaze_top = side_top_win && !side_top_wall;
                let side_count = 1 + usize::from(glaze_bot) + usize::from(glaze_top);
                let tag = format!("bay_window_{}side", side_count);

                // 建筑共线原则：外凸飘窗的侧边必须与主墙窗洞边线共线对齐（取最内侧平行窗线作为真实墙洞净宽 [span_lo, span_hi]，
                // 避免天正四线窗最外层装饰挑檐把飘窗左右拉宽 30cm 压到实墙外侧！）
                let (span_lo, span_hi) = v_segs
                    .iter()
                    .filter(|s| s.length() >= 0.8)
                    .min_by(|a, b| a.length().total_cmp(&b.length()))
                    .map(|s| (s.start.y.min(s.end.y), s.start.y.max(s.end.y)))
                    .unwrap_or((y0, y1));
                let (span_lo, span_hi) = if span_hi - span_lo >= 0.6 {
                    (span_lo, span_hi)
                } else {
                    (y0, y1)
                };

                // 一体化共线飘窗台板 + 顶板（从外窗面直通主墙内缘，左右两侧与墙洞边线 100% 共线、零 T 形外耳、零墙体重叠！）
                let (bx0, bx1) = if outer_west {
                    (x0, x1 + 0.28)
                } else {
                    (x0 - 0.28, x1)
                };
                bay_window_boxes.push((
                    Point2::new(bx0, span_lo),
                    Point2::new(bx1, span_hi),
                ));

                // 正面主玻璃窗（外缘齐平外凸面，两端与侧窗转角挺共线交汇）
                let gx = if outer_west {
                    x0 + frame_d * 0.5
                } else {
                    x1 - frame_d * 0.5
                };
                let front_y0 = if glaze_bot { span_lo + frame_d * 0.5 } else { span_lo + 0.02 };
                let front_y1 = if glaze_top { span_hi - frame_d * 0.5 } else { span_hi - 0.02 };
                let front_span = (front_y1 - front_y0).max(0.6);
                let front_cy = (front_y0 + front_y1) * 0.5;
                openings.push(Opening {
                    id: format!("O-{:03}", *open_idx),
                    kind: OpeningKind::BayWindow,
                    center: Point2::new(gx, front_cy),
                    width_m: frame_d,
                    depth_m: (front_span * 100.0).round() / 100.0,
                    sill_height_m: 0.50,
                    height_m: 1.75,
                    yaw_deg: 90.0,
                    jamb_start: Some(Point2::new(gx, front_y0)),
                    jamb_end: Some(Point2::new(gx, front_y1)),
                    swing_dir: None,
                    source_block: Some(tag.clone()),
                    layer: "WINDOW".to_string(),
                });
                *open_idx += 1;

                // 敞口侧回折玻璃窗（外边线严格与主墙洞边线 span_lo / span_hi 共线！）
                let side_x0 = if outer_west { x0 + frame_d * 0.5 } else { x0 };
                let side_x1 = if outer_west { x1 } else { x1 - frame_d * 0.5 };
                let side_span = (side_x1 - side_x0).max(0.18);
                let side_cx = (side_x0 + side_x1) * 0.5;
                for (enabled, sy) in [
                    (glaze_bot, span_lo + frame_d * 0.5),
                    (glaze_top, span_hi - frame_d * 0.5),
                ] {
                    if !enabled {
                        continue;
                    }
                    openings.push(Opening {
                        id: format!("O-{:03}", *open_idx),
                        kind: OpeningKind::BayWindow,
                        center: Point2::new(side_cx, sy),
                        width_m: (side_span * 100.0).round() / 100.0,
                        depth_m: frame_d,
                        sill_height_m: 0.50,
                        height_m: 1.75,
                        yaw_deg: 0.0,
                        jamb_start: Some(Point2::new(side_x0, sy)),
                        jamb_end: Some(Point2::new(side_x1, sy)),
                        swing_dir: None,
                        source_block: Some(tag.clone()),
                        layer: "WINDOW".to_string(),
                    });
                    *open_idx += 1;
                }
            } else {
                // 横向飘窗（凸向南或北）
                let outer_south = (y0 - wy0).abs() <= (y1 - wy1).abs();
                let side_left_win = v_segs
                    .iter()
                    .any(|s| ((s.start.x + s.end.x) * 0.5 - x0).abs() < 0.25 && s.length() >= 0.14);
                let side_right_win = v_segs
                    .iter()
                    .any(|s| ((s.start.x + s.end.x) * 0.5 - x1).abs() < 0.25 && s.length() >= 0.14);
                let side_left_wall = side_has_solid_wall(false, x0, y0, y1);
                let side_right_wall = side_has_solid_wall(false, x1, y0, y1);
                let glaze_left = side_left_win && !side_left_wall;
                let glaze_right = side_right_win && !side_right_wall;
                let side_count = 1 + usize::from(glaze_left) + usize::from(glaze_right);
                let tag = format!("bay_window_{}side", side_count);

                // 建筑共线原则：左右侧边严格与主墙窗洞边线共线（取最内侧平行窗线 [span_lo, span_hi]）
                let (span_lo, span_hi) = h_segs
                    .iter()
                    .filter(|s| s.length() >= 0.8)
                    .min_by(|a, b| a.length().total_cmp(&b.length()))
                    .map(|s| (s.start.x.min(s.end.x), s.start.x.max(s.end.x)))
                    .unwrap_or((x0, x1));
                let (span_lo, span_hi) = if span_hi - span_lo >= 0.6 {
                    (span_lo, span_hi)
                } else {
                    (x0, x1)
                };

                let (by0, by1) = if outer_south {
                    (y0, y1 + 0.28)
                } else {
                    (y0 - 0.28, y1)
                };
                bay_window_boxes.push((
                    Point2::new(span_lo, by0),
                    Point2::new(span_hi, by1),
                ));

                let gy = if outer_south {
                    y0 + frame_d * 0.5
                } else {
                    y1 - frame_d * 0.5
                };
                let front_x0 = if glaze_left { span_lo + frame_d * 0.5 } else { span_lo + 0.02 };
                let front_x1 = if glaze_right { span_hi - frame_d * 0.5 } else { span_hi - 0.02 };
                let front_span = (front_x1 - front_x0).max(0.6);
                let front_cx = (front_x0 + front_x1) * 0.5;
                openings.push(Opening {
                    id: format!("O-{:03}", *open_idx),
                    kind: OpeningKind::BayWindow,
                    center: Point2::new(front_cx, gy),
                    width_m: (front_span * 100.0).round() / 100.0,
                    depth_m: frame_d,
                    sill_height_m: 0.50,
                    height_m: 1.75,
                    yaw_deg: 0.0,
                    jamb_start: Some(Point2::new(front_x0, gy)),
                    jamb_end: Some(Point2::new(front_x1, gy)),
                    swing_dir: None,
                    source_block: Some(tag.clone()),
                    layer: "WINDOW".to_string(),
                });
                *open_idx += 1;

                let side_y0 = if outer_south { y0 + frame_d * 0.5 } else { y0 };
                let side_y1 = if outer_south { y1 } else { y1 - frame_d * 0.5 };
                let side_span = (side_y1 - side_y0).max(0.18);
                let side_cy = (side_y0 + side_y1) * 0.5;
                for (enabled, sx) in [
                    (glaze_left, span_lo + frame_d * 0.5),
                    (glaze_right, span_hi - frame_d * 0.5),
                ] {
                    if !enabled {
                        continue;
                    }
                    openings.push(Opening {
                        id: format!("O-{:03}", *open_idx),
                        kind: OpeningKind::BayWindow,
                        center: Point2::new(sx, side_cy),
                        width_m: frame_d,
                        depth_m: (side_span * 100.0).round() / 100.0,
                        sill_height_m: 0.50,
                        height_m: 1.75,
                        yaw_deg: 90.0,
                        jamb_start: Some(Point2::new(sx, side_y0)),
                        jamb_end: Some(Point2::new(sx, side_y1)),
                        swing_dir: None,
                        source_block: Some(tag.clone()),
                        layer: "WINDOW".to_string(),
                    });
                    *open_idx += 1;
                }
            }
            let _ = (cx, cy);
            continue;
        }

        // Case B: L 形阳台转角栏杆 / 落地窗（如南侧长条 + 西侧回折短段）
        if bw >= 0.70 && bh >= 0.70 && h_segs.len() >= 2 && v_segs.len() >= 2 {
            for (is_h, sub) in [(true, &h_segs), (false, &v_segs)] {
                let (mut sx0, mut sy0, mut sx1, mut sy1) =
                    (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
                for s in sub {
                    for p in [s.start, s.end] {
                        sx0 = sx0.min(p.x);
                        sy0 = sy0.min(p.y);
                        sx1 = sx1.max(p.x);
                        sy1 = sy1.max(p.y);
                    }
                }
                let sw = sx1 - sx0;
                let sh = sy1 - sy0;
                let span = if is_h { sw } else { sh };
                let thick = if is_h { sh } else { sw };
                if span < 0.55 || thick > 0.35 {
                    continue;
                }
                let c = Point2::new((sx0 + sx1) * 0.5, (sy0 + sy1) * 0.5);
                let (js, je, yaw) = if is_h {
                    (Point2::new(sx0, c.y), Point2::new(sx1, c.y), 0.0)
                } else {
                    (Point2::new(c.x, sy0), Point2::new(c.x, sy1), 90.0)
                };
                openings.push(Opening {
                    id: format!("O-{:03}", *open_idx),
                    kind: OpeningKind::Window,
                    center: c,
                    width_m: ((if is_h { span } else { thick.max(0.08) }) * 100.0).round() / 100.0,
                    depth_m: ((if is_h { thick.max(0.08) } else { span }) * 100.0).round() / 100.0,
                    sill_height_m: 0.15,
                    height_m: 2.25,
                    yaw_deg: yaw,
                    jamb_start: Some(js),
                    jamb_end: Some(je),
                    swing_dir: None,
                    source_block: Some("loose_balcony_railing".to_string()),
                    layer: "原始栏杆".to_string(),
                });
                *open_idx += 1;
            }
            continue;
        }

        // Case C: 直线型窗户或客厅-阳台推拉门
        if short <= 0.38 && long >= 0.45 {
            let is_h = bw >= bh;
            // 若外侧窗线比内侧窗线多伸出一截（例如直达相邻转角实墙中心线，如 O-010 南端多伸 14cm 插入 L 形墙内），
            // 自动按同向窗线中最短真实净跨（内皮净宽）裁剪窗洞两端，确保窗框、窗台与过梁绝不插入相邻实墙！
            let (mut ex0, mut ey0, mut ex1, mut ey1) = (x0, y0, x1, y1);
            if is_h && h_segs.len() >= 2 {
                if let Some(inner) = h_segs
                    .iter()
                    .filter(|s| s.length() >= 0.40)
                    .min_by(|a, b| a.length().total_cmp(&b.length()))
                {
                    let ilo = inner.start.x.min(inner.end.x);
                    let ihi = inner.start.x.max(inner.end.x);
                    if (ilo - x0).abs() <= 0.20 && (x1 - ihi).abs() <= 0.20 && (ihi - ilo) >= 0.45 {
                        ex0 = ilo;
                        ex1 = ihi;
                    }
                }
            } else if !is_h && v_segs.len() >= 2 {
                if let Some(inner) = v_segs
                    .iter()
                    .filter(|s| s.length() >= 0.40)
                    .min_by(|a, b| a.length().total_cmp(&b.length()))
                {
                    let ilo = inner.start.y.min(inner.end.y);
                    let ihi = inner.start.y.max(inner.end.y);
                    if (ilo - y0).abs() <= 0.20 && (y1 - ihi).abs() <= 0.20 && (ihi - ilo) >= 0.45 {
                        ey0 = ilo;
                        ey1 = ihi;
                    }
                }
            }
            let span_len = if is_h { ex1 - ex0 } else { ey1 - ey0 };
            let c = Point2::new((ex0 + ex1) * 0.5, (ey0 + ey1) * 0.5);
            let (js, je, yaw) = if is_h {
                (Point2::new(ex0, c.y), Point2::new(ex1, c.y), 0.0)
            } else {
                (Point2::new(c.x, ey0), Point2::new(c.x, ey1), 90.0)
            };
            // 宽 >= 2.2m 且未贴在户型最外缘（外侧还有阳台延伸 >= 0.8m）-> 阳台推拉门！
            let near_outer_edge = if is_h {
                (c.y - wy0).abs() < 0.45 || (c.y - wy1).abs() < 0.45
            } else {
                (c.x - wx0).abs() < 0.45 || (c.x - wx1).abs() < 0.45
            };
            let (kind, sill_h, win_h, lay) = if span_len >= 2.20 && !near_outer_edge {
                (OpeningKind::SlidingDoor, 0.02, 2.35, "WINDOW")
            } else if span_len >= 2.20 {
                (OpeningKind::Window, 0.15, 2.25, "原始栏杆")
            } else {
                (OpeningKind::Window, 0.85, 1.55, "WINDOW")
            };
            openings.push(Opening {
                id: format!("O-{:03}", *open_idx),
                kind,
                center: c,
                width_m: ((if is_h { span_len } else { short.max(0.08) }) * 100.0).round() / 100.0,
                depth_m: ((if is_h { short.max(0.08) } else { span_len }) * 100.0).round() / 100.0,
                sill_height_m: sill_h,
                height_m: win_h,
                yaw_deg: yaw,
                jamb_start: Some(js),
                jamb_end: Some(je),
                swing_dir: None,
                source_block: Some("loose_window".to_string()),
                layer: lay.to_string(),
            });
            *open_idx += 1;
        }
    }
}

/// 识别「炸开（EXPLODE）成散线」的家具图层图元（如 04.dxf 中全部床/沙发/电视柜/灶台/洁具都在 家具 图层以散线绘制）
#[allow(clippy::too_many_arguments)]
fn extract_loose_furniture_clusters(
    flat: &dxf_parser::FlattenedDxf,
    raw_bbox: [f64; 4],
    origin: [f64; 2],
    layer_roles: &HashMap<String, LayerRole>,
    shifted_texts: &[(String, Point2, String)],
    furniture: &mut Vec<FurnitureProxy>,
    raw_furn_dense: &mut Vec<Point2>,
    raw_furn_ent_counts: &mut Vec<usize>,
    raw_furn_arc_counts: &mut Vec<usize>,
    furn_idx: &mut usize,
) {
    // 若图纸已经通过标准家具 INSERT 块提取出主家具集（>= 5 件），跳过散线聚类避免与块叠加重复
    if furniture.len() >= 5 {
        return;
    }
    let mut loose_segs: Vec<Segment2> = Vec::new();
    for fs in &flat.segments {
        if fs.from_block {
            continue;
        }
        if !matches!(layer_roles.get(&fs.layer), Some(LayerRole::Furniture)) {
            continue;
        }
        if !in_bbox(fs.seg.start, raw_bbox) || !in_bbox(fs.seg.end, raw_bbox) {
            continue;
        }
        let s = Segment2 {
            start: Point2::new(fs.seg.start.x - origin[0], fs.seg.start.y - origin[1]),
            end: Point2::new(fs.seg.end.x - origin[0], fs.seg.end.y - origin[1]),
        };
        if s.length() < 0.015 {
            continue;
        }
        let mid = Point2::new((s.start.x + s.end.x) * 0.5, (s.start.y + s.end.y) * 0.5);
        let covered = furniture.iter().any(|f| {
            (mid.x - f.center.x).abs() <= f.size_m[0] * 0.55 + 0.05
                && (mid.y - f.center.y).abs() <= f.size_m[1] * 0.55 + 0.05
        });
        if !covered {
            loose_segs.push(s);
        }
    }
    if loose_segs.len() < 12 {
        return;
    }

    // 紧邻 3.8cm 聚类（保住沙发靠垫/扶手椅完整性），再合并完全包含的子图元，并对「床体 + 联体床头板/床头柜条」做解耦拆分
    let clusters = cluster_segments_by_gap(&loose_segs, 0.038);
    struct LooseCluster {
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        dense: Point2,
        count: usize,
    }
    let mut raw_clusters: Vec<LooseCluster> = Vec::new();
    for comp in clusters {
        if comp.len() < 4 {
            continue;
        }
        let mut x0 = f64::INFINITY;
        let mut y0 = f64::INFINITY;
        let mut x1 = f64::NEG_INFINITY;
        let mut y1 = f64::NEG_INFINITY;
        let mut sum_x = 0.0;
        let mut sum_y = 0.0;
        for &si in &comp {
            let s = loose_segs[si];
            for p in [s.start, s.end] {
                x0 = x0.min(p.x);
                y0 = y0.min(p.y);
                x1 = x1.max(p.x);
                y1 = y1.max(p.y);
            }
            sum_x += (s.start.x + s.end.x) * 0.5;
            sum_y += (s.start.y + s.end.y) * 0.5;
        }
        let fw = x1 - x0;
        let fd = y1 - y0;
        if fw.max(fd) < 0.35 || fw.min(fd) < 0.25 || fw.max(fd) > 4.2 {
            continue;
        }
        raw_clusters.push(LooseCluster {
            x0,
            y0,
            x1,
            y1,
            dense: Point2::new(sum_x / comp.len() as f64, sum_y / comp.len() as f64),
            count: comp.len(),
        });
    }
    // 剔除完全被另一个更大散线家具包含的内部细节簇（如洗手盆椭圆包在浴室柜台面内、被褥花纹包在床框内）
    let mut keep = vec![true; raw_clusters.len()];
    for i in 0..raw_clusters.len() {
        let a = &raw_clusters[i];
        let area_a = (a.x1 - a.x0) * (a.y1 - a.y0);
        for (j, b) in raw_clusters.iter().enumerate() {
            if i == j {
                continue;
            }
            let area_b = (b.x1 - b.x0) * (b.y1 - b.y0);
            if area_b > area_a * 1.15
                && a.x0 >= b.x0 - 0.03
                && a.x1 <= b.x1 + 0.03
                && a.y0 >= b.y0 - 0.03
                && a.y1 <= b.y1 + 0.03
            {
                keep[i] = false;
                break;
            }
        }
    }

    // 筛选最近的「房间名称关键词标注」（卧/厅/厨/卫/阳台/书房/餐），避免被面积数字 "11.20" 或图号干扰！
    let nearest_room_label = |pt: Point2| -> Option<&str> {
        shifted_texts
            .iter()
            .filter(|(_, _, txt)| {
                txt.contains("卧")
                    || txt.contains("厅")
                    || txt.contains("厨")
                    || txt.contains("卫")
                    || txt.contains("阳台")
                    || txt.contains("书房")
                    || txt.contains("餐")
            })
            .filter(|(_, pos, _)| pos.dist(pt) < 5.2)
            .min_by(|a, b| a.1.dist(pt).total_cmp(&b.1.dist(pt)))
            .map(|(_, _, txt)| txt.as_str())
    };

    let start_idx = furniture.len();
    for (ci, cl) in raw_clusters.into_iter().enumerate() {
        if !keep[ci] {
            continue;
        }
        let fw = cl.x1 - cl.x0;
        let fd = cl.y1 - cl.y0;
        let short = fw.min(fd);
        let long = fw.max(fd);
        let fcenter = Point2::new((cl.x0 + cl.x1) * 0.5, (cl.y0 + cl.y1) * 0.5);
        let dense = cl.dense;
        let nearby = nearest_room_label(fcenter);

        // 卧室中「床 + 两侧/单侧紧贴床头柜」在散线聚类中合并成 1.75~2.35m × 2.20~3.40m 矩形时，
        // 自动拆回标准双人床（1.75m 宽）+ 独立床头柜，确保所有卧室床被准确识别并由四因子求解真实床头朝向！
        if nearby.is_some_and(|t| t.contains("卧"))
            && (1.75..=2.38).contains(&short)
            && (2.22..=3.45).contains(&long)
        {
            let bed_w = 1.72_f64;
            let bed_len = short;
            let vert_span = fd >= fw;
            let overhang = long - bed_w;
            if overhang >= 0.85 {
                // 两侧对称双床头柜：床居中，两侧各留独立床头柜
                let (bw, bd) = if vert_span { (bed_len, bed_w) } else { (bed_w, bed_len) };
                furniture.push(FurnitureProxy {
                    id: format!("F-{:02}", *furn_idx),
                    label: format!("BedDouble {}", *furn_idx),
                    kind: FurnitureKind::BedDouble,
                    center: fcenter,
                    size_m: [(bw * 100.0).round() / 100.0, (bd * 100.0).round() / 100.0, 1.15],
                    yaw_deg: if vert_span { 270.0 } else { 0.0 },
                    room_id: None,
                    source_block: Some("loose_furniture".to_string()),
                    material_hint: "default_clay".to_string(),
                });
                raw_furn_dense.push(dense);
                raw_furn_ent_counts.push(cl.count);
                raw_furn_arc_counts.push(0);
                *furn_idx += 1;

                let ns_w = ((overhang * 0.5) - 0.06).clamp(0.40, 0.56);
                let ns_d = 0.48_f64;
                // 紧贴床头侧（靠近 dense 一侧）生成两个对称床头柜
                for sign in [-1.0_f64, 1.0_f64] {
                    let ns_c = if vert_span {
                        let hx = if dense.x <= fcenter.x {
                            cl.x0 + ns_d * 0.5
                        } else {
                            cl.x1 - ns_d * 0.5
                        };
                        Point2::new(hx, fcenter.y + sign * (bed_w * 0.5 + 0.05 + ns_w * 0.5))
                    } else {
                        let hy = if dense.y <= fcenter.y {
                            cl.y0 + ns_d * 0.5
                        } else {
                            cl.y1 - ns_d * 0.5
                        };
                        Point2::new(fcenter.x + sign * (bed_w * 0.5 + 0.05 + ns_w * 0.5), hy)
                    };
                    let (sw, sd) = if vert_span { (ns_d, ns_w) } else { (ns_w, ns_d) };
                    furniture.push(FurnitureProxy {
                        id: format!("F-{:02}", *furn_idx),
                        label: format!("Nightstand {}", *furn_idx),
                        kind: FurnitureKind::Nightstand,
                        center: ns_c,
                        size_m: [(sw * 100.0).round() / 100.0, (sd * 100.0).round() / 100.0, 0.52],
                        yaw_deg: 0.0,
                        room_id: None,
                        source_block: Some("loose_nightstand".to_string()),
                        material_hint: "default_clay".to_string(),
                    });
                    raw_furn_dense.push(ns_c);
                    raw_furn_ent_counts.push(10);
                    raw_furn_arc_counts.push(0);
                    *furn_idx += 1;
                }
            } else {
                // 单侧床头柜：偏离重心/一侧留出床头柜
                let (bw, bd) = if vert_span { (bed_len, bed_w) } else { (bed_w, bed_len) };
                let (bed_c, ns_c) = if vert_span {
                    let ns_south = dense.y >= fcenter.y;
                    let bc_y = if ns_south { cl.y1 - bed_w * 0.5 } else { cl.y0 + bed_w * 0.5 };
                    let ns_y = if ns_south { cl.y0 + 0.25 } else { cl.y1 - 0.25 };
                    let hx = if dense.x <= fcenter.x { cl.x0 + 0.24 } else { cl.x1 - 0.24 };
                    (Point2::new(fcenter.x, bc_y), Point2::new(hx, ns_y))
                } else {
                    let ns_west = dense.x >= fcenter.x;
                    let bc_x = if ns_west { cl.x1 - bed_w * 0.5 } else { cl.x0 + bed_w * 0.5 };
                    let ns_x = if ns_west { cl.x0 + 0.25 } else { cl.x1 - 0.25 };
                    let hy = if dense.y <= fcenter.y { cl.y0 + 0.24 } else { cl.y1 - 0.24 };
                    (Point2::new(bc_x, fcenter.y), Point2::new(ns_x, hy))
                };
                furniture.push(FurnitureProxy {
                    id: format!("F-{:02}", *furn_idx),
                    label: format!("BedDouble {}", *furn_idx),
                    kind: FurnitureKind::BedDouble,
                    center: bed_c,
                    size_m: [(bw * 100.0).round() / 100.0, (bd * 100.0).round() / 100.0, 1.15],
                    yaw_deg: if vert_span { 270.0 } else { 0.0 },
                    room_id: None,
                    source_block: Some("loose_furniture".to_string()),
                    material_hint: "default_clay".to_string(),
                });
                raw_furn_dense.push(dense);
                raw_furn_ent_counts.push(cl.count);
                raw_furn_arc_counts.push(0);
                *furn_idx += 1;

                furniture.push(FurnitureProxy {
                    id: format!("F-{:02}", *furn_idx),
                    label: format!("Nightstand {}", *furn_idx),
                    kind: FurnitureKind::Nightstand,
                    center: ns_c,
                    size_m: [0.48, 0.48, 0.52],
                    yaw_deg: 0.0,
                    room_id: None,
                    source_block: Some("loose_nightstand".to_string()),
                    material_hint: "default_clay".to_string(),
                });
                raw_furn_dense.push(ns_c);
                raw_furn_ent_counts.push(10);
                raw_furn_arc_counts.push(0);
                *furn_idx += 1;
            }
            continue;
        }

        let (kind, height) = if nearby.is_some_and(|t| t.contains("厨"))
            && short >= 0.40
            && short <= 0.78
            && long >= 0.70
        {
            (FurnitureKind::KitchenCounter, 0.82)
        } else if nearby.is_some_and(|t| t.contains("卫")) && long <= 1.05 && short <= 0.72 {
            // 靠墙窄条洗手台（厚 <= 0.38m）优先识别为 Vanity，其余较方圆马桶轮廓为 Toilet
            if short <= 0.38 || long >= 0.78 {
                (FurnitureKind::Vanity, 0.82)
            } else {
                (FurnitureKind::Toilet, 0.78)
            }
        } else if nearby.is_some_and(|t| t.contains("卧"))
            && long >= 1.65
            && long <= 2.45
            && short >= 1.30
            && short <= 2.25
        {
            (FurnitureKind::BedDouble, 1.15)
        } else if long >= 1.35 && short <= 0.52 && nearby.is_some_and(|t| t.contains("厅")) {
            (FurnitureKind::TvCabinet, 0.45)
        } else if long >= 2.0 && short <= 0.62 {
            (FurnitureKind::TvCabinet, 0.45)
        } else if long >= 1.75 && long <= 2.35 && short >= 1.35 && short <= 2.15 {
            (FurnitureKind::BedDouble, 1.15)
        } else if long >= 0.78 && long <= 1.35 && short >= 0.72 && short <= 1.10
            && nearby.is_some_and(|t| t.contains("厅"))
        {
            (FurnitureKind::Sofa, 0.80)
        } else {
            guess_furniture_kind(fw, fd, nearby)
        };

        let yaw_deg = if fd > fw { 90.0 } else { 0.0 };
        furniture.push(FurnitureProxy {
            id: format!("F-{:02}", *furn_idx),
            label: format!("{:?} {}", kind, *furn_idx),
            kind,
            center: fcenter,
            size_m: [
                (fw * 100.0).round() / 100.0,
                (fd * 100.0).round() / 100.0,
                height,
            ],
            yaw_deg,
            room_id: None,
            source_block: Some("loose_furniture".to_string()),
            material_hint: "default_clay".to_string(),
        });
        raw_furn_dense.push(dense);
        raw_furn_ent_counts.push(cl.count);
        raw_furn_arc_counts.push(0);
        *furn_idx += 1;
    }

    // 客厅「扶手单人沙发 + 茶几」组合识别与朝向对齐：
    // 紧邻茶几（<= 2.2m）且尺寸在 0.72..1.10m × 0.78..1.35m 的扶手椅统一归类为 Sofa，并将靠背朝向外侧、正面朝向茶几！
    let coffee_centers: Vec<Point2> = furniture[start_idx..]
        .iter()
        .filter(|f| f.kind == FurnitureKind::CoffeeTable)
        .map(|f| f.center)
        .collect();
    if !coffee_centers.is_empty() {
        for f in &mut furniture[start_idx..] {
            let short = f.size_m[0].min(f.size_m[1]);
            let long = f.size_m[0].max(f.size_m[1]);
            let nearest_ct = coffee_centers
                .iter()
                .copied()
                .min_by(|a, b| a.dist(f.center).total_cmp(&b.dist(f.center)));
            if let Some(ct) = nearest_ct {
                let d = f.center.dist(ct);
                if d <= 2.3
                    && (0.72..=1.10).contains(&short)
                    && (0.78..=1.35).contains(&long)
                    && matches!(f.kind, FurnitureKind::DiningTable | FurnitureKind::Sofa | FurnitureKind::GenericBox)
                {
                    f.kind = FurnitureKind::Sofa;
                    f.size_m[2] = 0.80;
                    f.label = format!("Sofa {}", f.id);
                    // 按茶几相对方位设置沙发靠背朝向（mesh-gen：0°背南面北，180°背北面南，90°背东面西，270°背西面东）
                    let dx = ct.x - f.center.x;
                    let dy = ct.y - f.center.y;
                    f.yaw_deg = if dy.abs() >= dx.abs() {
                        if dy > 0.0 { 0.0 } else { 180.0 }
                    } else if dx < 0.0 {
                        90.0
                    } else {
                        270.0
                    };
                }
            }
        }
    }

    // 卧室「联体床头板+床头柜长条」与床体解耦：
    // 若某细长条（厚 <= 0.65m）在床头侧与床体相交，将其归入床头重心指示床头朝向，并将伸出床宽两侧的末端拆分为独立床头柜（零重叠）！
    let mut remove_rail = vec![false; furniture.len()];
    let mut extra_ns: Vec<(FurnitureProxy, Point2)> = Vec::new();
    for i in start_idx..furniture.len() {
        let short_i = furniture[i].size_m[0].min(furniture[i].size_m[1]);
        if short_i > 0.68 || matches!(furniture[i].kind, FurnitureKind::BedDouble | FurnitureKind::BedSingle) {
            continue;
        }
        let ci = furniture[i].center;
        let (ix0, ix1) = (ci.x - furniture[i].size_m[0] * 0.5, ci.x + furniture[i].size_m[0] * 0.5);
        let (iy0, iy1) = (ci.y - furniture[i].size_m[1] * 0.5, ci.y + furniture[i].size_m[1] * 0.5);
        let mut matched_bed = None;
        for j in start_idx..furniture.len() {
            if i == j || !matches!(furniture[j].kind, FurnitureKind::BedDouble | FurnitureKind::BedSingle) {
                continue;
            }
            let cj = furniture[j].center;
            let (jx0, jx1) = (cj.x - furniture[j].size_m[0] * 0.5, cj.x + furniture[j].size_m[0] * 0.5);
            let (jy0, jy1) = (cj.y - furniture[j].size_m[1] * 0.5, cj.y + furniture[j].size_m[1] * 0.5);
            let ov_x = (ix1.min(jx1) - ix0.max(jx0)).max(0.0);
            let ov_y = (iy1.min(jy1) - iy0.max(jy0)).max(0.0);
            if ov_x * ov_y >= 0.15 {
                matched_bed = Some(j);
                break;
            }
        }
        if let Some(bj) = matched_bed {
            remove_rail[i] = true;
            // 把联体床头板的质心写入床的 dense_center，强力锁定床头朝向！
            if let Some(dc) = raw_furn_dense.get_mut(bj) {
                *dc = ci;
            }
            let cj = furniture[bj].center;
            let (jx0, jx1) = (cj.x - furniture[bj].size_m[0] * 0.5, cj.x + furniture[bj].size_m[0] * 0.5);
            let (jy0, jy1) = (cj.y - furniture[bj].size_m[1] * 0.5, cj.y + furniture[bj].size_m[1] * 0.5);
            let rail_vert = furniture[i].size_m[1] > furniture[i].size_m[0];
            if rail_vert {
                // 上下两端伸出床宽 >= 0.35m -> 拆分为独立床头柜
                if iy1 - jy1 >= 0.35 {
                    let h_ns = (iy1 - jy1 - 0.04).clamp(0.38, 0.58);
                    let c_ns = Point2::new(ci.x, jy1 + 0.04 + h_ns * 0.5);
                    extra_ns.push((
                        FurnitureProxy {
                            id: format!("F-{:02}", *furn_idx),
                            label: format!("Nightstand {}", *furn_idx),
                            kind: FurnitureKind::Nightstand,
                            center: c_ns,
                            size_m: [(furniture[i].size_m[0]).min(0.55), h_ns, 0.52],
                            yaw_deg: 0.0,
                            room_id: None,
                            source_block: Some("loose_nightstand".to_string()),
                            material_hint: "default_clay".to_string(),
                        },
                        c_ns,
                    ));
                    *furn_idx += 1;
                }
                if jy0 - iy0 >= 0.35 {
                    let h_ns = (jy0 - iy0 - 0.04).clamp(0.38, 0.58);
                    let c_ns = Point2::new(ci.x, jy0 - 0.04 - h_ns * 0.5);
                    extra_ns.push((
                        FurnitureProxy {
                            id: format!("F-{:02}", *furn_idx),
                            label: format!("Nightstand {}", *furn_idx),
                            kind: FurnitureKind::Nightstand,
                            center: c_ns,
                            size_m: [(furniture[i].size_m[0]).min(0.55), h_ns, 0.52],
                            yaw_deg: 0.0,
                            room_id: None,
                            source_block: Some("loose_nightstand".to_string()),
                            material_hint: "default_clay".to_string(),
                        },
                        c_ns,
                    ));
                    *furn_idx += 1;
                }
            } else {
                if ix1 - jx1 >= 0.35 {
                    let w_ns = (ix1 - jx1 - 0.04).clamp(0.38, 0.58);
                    let c_ns = Point2::new(jx1 + 0.04 + w_ns * 0.5, ci.y);
                    extra_ns.push((
                        FurnitureProxy {
                            id: format!("F-{:02}", *furn_idx),
                            label: format!("Nightstand {}", *furn_idx),
                            kind: FurnitureKind::Nightstand,
                            center: c_ns,
                            size_m: [w_ns, (furniture[i].size_m[1]).min(0.55), 0.52],
                            yaw_deg: 0.0,
                            room_id: None,
                            source_block: Some("loose_nightstand".to_string()),
                            material_hint: "default_clay".to_string(),
                        },
                        c_ns,
                    ));
                    *furn_idx += 1;
                }
                if jx0 - ix0 >= 0.35 {
                    let w_ns = (jx0 - ix0 - 0.04).clamp(0.38, 0.58);
                    let c_ns = Point2::new(jx0 - 0.04 - w_ns * 0.5, ci.y);
                    extra_ns.push((
                        FurnitureProxy {
                            id: format!("F-{:02}", *furn_idx),
                            label: format!("Nightstand {}", *furn_idx),
                            kind: FurnitureKind::Nightstand,
                            center: c_ns,
                            size_m: [w_ns, (furniture[i].size_m[1]).min(0.55), 0.52],
                            yaw_deg: 0.0,
                            room_id: None,
                            source_block: Some("loose_nightstand".to_string()),
                            material_hint: "default_clay".to_string(),
                        },
                        c_ns,
                    ));
                    *furn_idx += 1;
                }
            }
        }
    }
    if remove_rail.iter().any(|&r| r) {
        let mut nf = Vec::new();
        let mut nd = Vec::new();
        let mut ne = Vec::new();
        let mut na = Vec::new();
        for idx in 0..furniture.len() {
            if !remove_rail[idx] {
                nf.push(furniture[idx].clone());
                if let Some(&d) = raw_furn_dense.get(idx) { nd.push(d); }
                if let Some(&e) = raw_furn_ent_counts.get(idx) { ne.push(e); }
                if let Some(&a) = raw_furn_arc_counts.get(idx) { na.push(a); }
            }
        }
        for (ns, dc) in extra_ns {
            nf.push(ns);
            nd.push(dc);
            ne.push(10);
            na.push(0);
        }
        *furniture = nf;
        *raw_furn_dense = nd;
        *raw_furn_ent_counts = ne;
        *raw_furn_arc_counts = na;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arch_schema::{Wall, WallRole};
    use std::path::PathBuf;

    fn poly_bbox_2d(pts: &[Point2]) -> (f64, f64, f64, f64) {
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

    fn wall_poly(w: &Wall) -> Vec<Point2> {
        if let Some(fp) = &w.footprint {
            return fp.clone();
        }
        let dx = w.end.x - w.start.x;
        let dy = w.end.y - w.start.y;
        let len = (dx * dx + dy * dy).sqrt().max(1e-6);
        let nx = -dy / len * w.thickness_m * 0.5;
        let ny = dx / len * w.thickness_m * 0.5;
        vec![
            Point2::new(w.start.x + nx, w.start.y + ny),
            Point2::new(w.end.x + nx, w.end.y + ny),
            Point2::new(w.end.x - nx, w.end.y - ny),
            Point2::new(w.start.x - nx, w.start.y - ny),
        ]
    }

    fn overlap_area_grid(p1: &[Point2], p2: &[Point2], step: f64) -> f64 {
        let b1 = poly_bbox_2d(p1);
        let b2 = poly_bbox_2d(p2);
        let x0 = b1.0.max(b2.0);
        let x1 = b1.2.min(b2.2);
        let y0 = b1.1.max(b2.1);
        let y1 = b1.3.min(b2.3);
        if x1 - x0 < 0.015 || y1 - y0 < 0.015 {
            return 0.0;
        }
        let nx = ((x1 - x0) / step).ceil().max(2.0) as usize;
        let ny = ((y1 - y0) / step).ceil().max(2.0) as usize;
        let dx = (x1 - x0) / nx as f64;
        let dy = (y1 - y0) / ny as f64;
        let mut hits = 0usize;
        for ix in 0..nx {
            let x = x0 + (ix as f64 + 0.5) * dx;
            for iy in 0..ny {
                let y = y0 + (iy as f64 + 0.5) * dy;
                let pt = Point2::new(x, y);
                if point_in_poly_2d(pt, p1) && point_in_poly_2d(pt, p2) {
                    hits += 1;
                }
            }
        }
        hits as f64 * dx * dy
    }

    #[test]
    fn test_dxf_negative_extrusion_arc_and_ellipse_ocs() {
        // Minimal ASCII DXF containing an ARC and ELLIPSE with code 230 = -1.0 inside a BLOCK + INSERT
        let dxf = "\
0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n\
0\nSECTION\n2\nBLOCKS\n\
0\nBLOCK\n8\n0\n2\nTESTBLK\n10\n0.0\n20\n0.0\n\
0\nARC\n8\n0\n10\n1000.0\n20\n0.0\n40\n500.0\n50\n0.0\n51\n90.0\n230\n-1.0\n\
0\nELLIPSE\n8\n0\n10\n0.0\n20\n0.0\n11\n1000.0\n21\n0.0\n40\n0.5\n41\n0.0\n42\n1.57079632679\n230\n-1.0\n\
0\nENDBLK\n0\nENDSEC\n\
0\nSECTION\n2\nENTITIES\n\
0\nINSERT\n8\n家具轮廓线\n2\nTESTBLK\n10\n0.0\n20\n0.0\n\
0\nENDSEC\n0\nEOF\n";
        let tmp = std::env::temp_dir().join("test_negative_extrusion_ocs.dxf");
        std::fs::write(&tmp, dxf.as_bytes()).expect("write temp dxf");
        let parsed = dxf_parser::parse_dxf_file(&tmp).expect("parse minimal dxf");
        let _ = std::fs::remove_file(&tmp);
        let flat = dxf_parser::flatten_dxf(&parsed);
        assert_eq!(flat.top_inserts.len(), 1, "expected 1 flattened INSERT");
        let ins = &flat.top_inserts[0];
        // For ARC at OCS (1000, 0) with ez=-1.0, WCS X must be negated to around -1.0m..-1.5m
        let has_neg_x_arc = ins
            .inner_segs
            .iter()
            .any(|s| s.start.x < -0.9 && s.end.x < -0.9);
        assert!(has_neg_x_arc, "ARC with extrusion_z=-1.0 must negate OCS X");
        // For ELLIPSE with major=(+1,0), ratio=0.5, param in [0, pi/2], ez=-1.0 -> minor axis=(0, -0.5) so Y <= 0
        let has_neg_y_ellipse = ins
            .inner_segs
            .iter()
            .any(|s| s.start.x > 0.1 && s.end.y < -0.2);
        assert!(
            has_neg_y_ellipse,
            "ELLIPSE with extrusion_z=-1.0 must orient minor axis via extrusion x major"
        );
    }

    #[test]
    fn test_reference_apartment_structural_and_spatial_invariants() {
        let dxf_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../施工图 修改版_导出_t3.dxf");
        if !dxf_path.exists() {
            return; // Skip gracefully in CI environments without local reference DXF
        }
        let res = import_dxf_interior(&dxf_path).expect("import reference DXF");
        let doc = &res.document;

        // 1. Exact stepped floor footprint exists & covers all indoor furniture
        assert_eq!(doc.floor_footprint.len(), 1, "expected 1 continuous stepped floor ring");
        let floor_ring = &doc.floor_footprint[0];
        assert!(floor_ring.len() >= 16, "stepped floor ring should hug apartment perimeter");
        for f in &doc.furniture {
            assert!(
                point_in_poly_2d(f.center, floor_ring),
                "furniture {} ({:?}) fell outside indoor floor slab at ({:.2},{:.2})",
                f.id,
                f.kind,
                f.center.x,
                f.center.y
            );
        }

        // 2. Zero 3D wall-wall polygon overlaps (> 80 cm^2)
        let w_polys: Vec<Vec<Point2>> = doc.walls.iter().map(wall_poly).collect();
        for i in 0..doc.walls.len() {
            let wi = &doc.walls[i];
            let (z0i, z1i) = (wi.base_z_m, wi.base_z_m + wi.height_m);
            for j in (i + 1)..doc.walls.len() {
                let wj = &doc.walls[j];
                let (z0j, z1j) = (wj.base_z_m, wj.base_z_m + wj.height_m);
                if z1i.min(z1j) - z0i.max(z0j) <= 0.02 {
                    continue;
                }
                let ov = overlap_area_grid(&w_polys[i], &w_polys[j], 0.02);
                assert!(
                    ov <= 0.008,
                    "wall overlap between {} ({:?}) and {} ({:?}): {:.4} m^2",
                    wi.id,
                    wi.role,
                    wj.id,
                    wj.role,
                    ov
                );
            }
        }

        // 3. Every opening has both jambs attached (wall or adjacent opening) and zero wall blockage
        for op in &doc.openings {
            let (cx, cy) = (op.center.x, op.center.y);
            let (wx, wy) = (op.width_m, op.depth_m);
            let (z0, z1) = (op.sill_height_m, op.sill_height_m + op.height_m);
            let (p1, p2, hw, hd) = if wx >= wy {
                (
                    Point2::new(cx - wx * 0.5 - 0.04, cy),
                    Point2::new(cx + wx * 0.5 + 0.04, cy),
                    (wx * 0.5 - 0.04).max(0.05),
                    (wy * 0.5).max(0.03),
                )
            } else {
                (
                    Point2::new(cx, cy - wy * 0.5 - 0.04),
                    Point2::new(cx, cy + wy * 0.5 + 0.04),
                    (wx * 0.5).max(0.03),
                    (wy * 0.5 - 0.04).max(0.05),
                )
            };
            let opoly = vec![
                Point2::new(cx - hw, cy - hd),
                Point2::new(cx + hw, cy - hd),
                Point2::new(cx + hw, cy + hd),
                Point2::new(cx - hw, cy + hd),
            ];
            let mut j1 = false;
            let mut j2 = false;
            for (idx, w) in doc.walls.iter().enumerate() {
                let (wz0, wz1) = (w.base_z_m, w.base_z_m + w.height_m);
                if wz0 < z1 - 0.02 && wz1 > z0 + 0.02 {
                    for (dx, dy) in [(0.0, 0.0), (0.04, 0.0), (-0.04, 0.0), (0.0, 0.04), (0.0, -0.04)] {
                        if point_in_poly_2d(Point2::new(p1.x + dx, p1.y + dy), &w_polys[idx]) {
                            j1 = true;
                        }
                        if point_in_poly_2d(Point2::new(p2.x + dx, p2.y + dy), &w_polys[idx]) {
                            j2 = true;
                        }
                    }
                    if w.role != WallRole::AcLedge {
                        let ov = overlap_area_grid(&opoly, &w_polys[idx], 0.02);
                        assert!(
                            ov <= 0.008,
                            "opening {} blocked by {} ({:?}): {:.4} m^2",
                            op.id,
                            w.id,
                            w.role,
                            ov
                        );
                    }
                }
            }
            for op2 in &doc.openings {
                if op2.id == op.id {
                    continue;
                }
                let wx2 = op2.width_m * 0.5 + 0.08;
                let wy2 = op2.depth_m * 0.5 + 0.08;
                if (p1.x - op2.center.x).abs() <= wx2 && (p1.y - op2.center.y).abs() <= wy2 {
                    j1 = true;
                }
                if (p2.x - op2.center.x).abs() <= wx2 && (p2.y - op2.center.y).abs() <= wy2 {
                    j2 = true;
                }
            }
            assert!(j1 && j2, "opening {} ({:?}) detached jambs: j1={} j2={}", op.id, op.kind, j1, j2);
        }

        // 4. Every Beam has solid wall/column support at both ends
        for (idx, w) in doc.walls.iter().enumerate() {
            if w.role != WallRole::Beam {
                continue;
            }
            let (mut s1, mut s2) = (false, false);
            for (j, w2) in doc.walls.iter().enumerate() {
                if j == idx
                    || !matches!(
                        w2.role,
                        WallRole::Wall | WallRole::StructuralColumn | WallRole::Flue | WallRole::Lintel
                    )
                {
                    continue;
                }
                if w2.base_z_m + w2.height_m < w.base_z_m - 0.05 {
                    continue;
                }
                for (dx, dy) in [(0.0, 0.0), (0.06, 0.0), (-0.06, 0.0), (0.0, 0.06), (0.0, -0.06)] {
                    if point_in_poly_2d(Point2::new(w.start.x + dx, w.start.y + dy), &w_polys[j]) {
                        s1 = true;
                    }
                    if point_in_poly_2d(Point2::new(w.end.x + dx, w.end.y + dy), &w_polys[j]) {
                        s2 = true;
                    }
                }
            }
            assert!(s1 && s2, "beam {} unsupported at end(s): s1={} s2={}", w.id, s1, s2);
        }

        // 5. Zero furniture-wall clipping and zero non-rug furniture-furniture overlaps
        for f in &doc.furniture {
            let (cx, cy) = (f.center.x, f.center.y);
            let (sx, sy, sz) = (f.size_m[0], f.size_m[1], f.size_m[2]);
            let fpoly = vec![
                Point2::new(cx - sx * 0.5 + 0.02, cy - sy * 0.5 + 0.02),
                Point2::new(cx + sx * 0.5 - 0.02, cy - sy * 0.5 + 0.02),
                Point2::new(cx + sx * 0.5 - 0.02, cy + sy * 0.5 - 0.02),
                Point2::new(cx - sx * 0.5 + 0.02, cy + sy * 0.5 - 0.02),
            ];
            for (idx, w) in doc.walls.iter().enumerate() {
                if matches!(w.role, WallRole::Lintel | WallRole::Beam | WallRole::BayWindowSoffit)
                    || w.base_z_m >= sz
                {
                    continue;
                }
                let ov = overlap_area_grid(&fpoly, &w_polys[idx], 0.02);
                assert!(
                    ov <= 0.01,
                    "furniture {} ({:?}) clips wall {} ({:?}): {:.4} m^2",
                    f.id,
                    f.kind,
                    w.id,
                    w.role,
                    ov
                );
            }
        }
        for i in 0..doc.furniture.len() {
            let fi = &doc.furniture[i];
            if fi.kind == FurnitureKind::Rug {
                continue;
            }
            let p1 = vec![
                Point2::new(fi.center.x - fi.size_m[0] * 0.5, fi.center.y - fi.size_m[1] * 0.5),
                Point2::new(fi.center.x + fi.size_m[0] * 0.5, fi.center.y - fi.size_m[1] * 0.5),
                Point2::new(fi.center.x + fi.size_m[0] * 0.5, fi.center.y + fi.size_m[1] * 0.5),
                Point2::new(fi.center.x - fi.size_m[0] * 0.5, fi.center.y + fi.size_m[1] * 0.5),
            ];
            for j in (i + 1)..doc.furniture.len() {
                let fj = &doc.furniture[j];
                if fj.kind == FurnitureKind::Rug {
                    continue;
                }
                let p2 = vec![
                    Point2::new(fj.center.x - fj.size_m[0] * 0.5, fj.center.y - fj.size_m[1] * 0.5),
                    Point2::new(fj.center.x + fj.size_m[0] * 0.5, fj.center.y - fj.size_m[1] * 0.5),
                    Point2::new(fj.center.x + fj.size_m[0] * 0.5, fj.center.y + fj.size_m[1] * 0.5),
                    Point2::new(fj.center.x - fj.size_m[0] * 0.5, fj.center.y + fj.size_m[1] * 0.5),
                ];
                let ov = overlap_area_grid(&p1, &p2, 0.02);
                assert!(
                    ov <= 0.01,
                    "furniture overlap between {} ({:?}) and {} ({:?}): {:.4} m^2",
                    fi.id,
                    fi.kind,
                    fj.id,
                    fj.kind,
                    ov
                );
            }
        }

        // 6. Verify key semantic categories recognized objectively from geometry
        let has_kind = |k: FurnitureKind| doc.furniture.iter().any(|f| f.kind == k);
        assert!(has_kind(FurnitureKind::Wardrobe), "wardrobe hanger block should be recognized");
        assert!(has_kind(FurnitureKind::TvCabinet), "TV cabinet with sightline rays should be recognized");
        assert!(has_kind(FurnitureKind::Sofa), "sofa should be separated from rug combo");
        assert!(has_kind(FurnitureKind::DiningTable), "standalone dining table must be retained");
        assert!(has_kind(FurnitureKind::Toilet), "wet-zone curved bowl fixture should be Toilet");
        assert!(has_kind(FurnitureKind::KitchenCounter), "kitchen stove/sink should be KitchenCounter");
        assert!(has_kind(FurnitureKind::Desk), "dry-zone bedroom desks should be Desk");
    }

    #[test]
    fn test_three_bay_window_types_1side_2side_3side() {
        // Synthetic DXF containing a 10m x 8m apartment shell with all 3 bay window types:
        // - South (Y=-4.0): Type 1 (3-sided bay window, NO side walls -> 3 BayWindow glazing panels)
        // - West  (X=-5.0): Type 2 (2-sided corner bay window, North side has solid wall, South side open -> 2 BayWindow panels)
        // - North (Y=+4.0): Type 3 (1-sided bay window, BOTH East & West sides have solid walls -> 1 BayWindow panel)
        let mut dxf = String::from(
            "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n",
        );
        let mut add_line = |lay: &str, x1: f64, y1: f64, x2: f64, y2: f64| {
            dxf.push_str(&format!(
                "0\nLINE\n8\n{lay}\n10\n{:.1}\n20\n{:.1}\n11\n{:.1}\n21\n{:.1}\n",
                x1 * 1000.0,
                y1 * 1000.0,
                x2 * 1000.0,
                y2 * 1000.0
            ));
        };
        // Outer apartment perimeter walls (10m x 8m)
        add_line("WALL", -5.0, -4.0, 5.0, -4.0);
        add_line("WALL", 5.0, -4.0, 5.0, 4.0);
        add_line("WALL", 5.0, 4.0, -5.0, 4.0);
        add_line("WALL", -5.0, 4.0, -5.0, -4.0);

        // Type 1 (South, X=-1.0..+1.0, Y=-4.5..-4.0): 3-sided bay window (NO side walls!)
        add_line("WINDOW", -1.0, -4.5, 1.0, -4.5);
        add_line("WINDOW", -0.8, -4.3, 0.8, -4.3);
        add_line("WINDOW", -1.0, -4.0, -1.0, -4.5);
        add_line("WINDOW", 1.0, -4.0, 1.0, -4.5);

        // Type 2 (West, X=-5.5..-5.0, Y=-1.0..+1.0): 2-sided bay window (North Y=+1.0 has solid wall, South Y=-1.0 open!)
        add_line("WALL", -5.5, 1.0, -5.0, 1.0);
        add_line("WINDOW", -5.5, -1.0, -5.5, 1.0);
        add_line("WINDOW", -5.3, -0.8, -5.3, 0.8);
        add_line("WINDOW", -5.5, -1.0, -5.0, -1.0);
        add_line("WINDOW", -5.5, 1.0, -5.0, 1.0);

        // Type 3 (North, X=-1.0..+1.0, Y=4.0..4.5): 1-sided bay window (BOTH West X=-1.0 & East X=+1.0 have solid walls!)
        add_line("WALL", -1.0, 4.0, -1.0, 4.5);
        add_line("WALL", 1.0, 4.0, 1.0, 4.5);
        add_line("WINDOW", -1.0, 4.5, 1.0, 4.5);
        add_line("WINDOW", -0.8, 4.3, 0.8, 4.3);
        add_line("WINDOW", -1.0, 4.0, -1.0, 4.5);
        add_line("WINDOW", 1.0, 4.0, 1.0, 4.5);

        dxf.push_str("0\nENDSEC\n0\nEOF\n");
        let tmp = std::env::temp_dir().join("test_three_bay_window_types.dxf");
        std::fs::write(&tmp, dxf.as_bytes()).expect("write synthetic bay dxf");
        let res = import_dxf_interior(&tmp).expect("import synthetic bay dxf");
        let _ = std::fs::remove_file(&tmp);

        let count_tag = |tag: &str| {
            res.document
                .openings
                .iter()
                .filter(|o| o.source_block.as_deref() == Some(tag))
                .count()
        };
        assert_eq!(count_tag("bay_window_3side"), 3, "Type 1 (3-sided) must emit 3 glazing panels");
        assert_eq!(count_tag("bay_window_2side"), 2, "Type 2 (2-sided) must emit 2 glazing panels");
        assert_eq!(count_tag("bay_window_1side"), 1, "Type 3 (1-sided) must emit 1 glazing panel");
    }

    #[test]
    fn test_multi_sheet_discovery_and_roi_block_pruning() {
        // Synthesize a 12-sheet multi-drawing CAD file (120m x 90m ModelSpace) with:
        // - Dense nested INSERT blocks on decoy sheets
        // - 300 DIMENSION noise entities & 30 non-solid ANSI31 tile hatches
        // - One rich apartment sheet labeled 客厅 / 主卧室 / 卫生间
        let mut dxf = String::from(
            "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n\
             0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nLAYER\n0\nENDTAB\n0\nENDSEC\n\
             0\nSECTION\n2\nBLOCKS\n\
             0\nBLOCK\n2\nDENSE_FURN\n10\n0\n20\n0\n",
        );
        for k in 0..20 {
            let y = (k as f64) * 50.0;
            dxf.push_str(&format!(
                "0\nLINE\n8\nFURN\n10\n0.0\n20\n{y:.1}\n11\n1200.0\n21\n{y:.1}\n"
            ));
        }
        dxf.push_str("0\nENDBLK\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n");

        fn add_rect(dxf: &mut String, lay: &str, x0: f64, y0: f64, x1: f64, y1: f64) {
            let pts = [(x0, y0, x1, y0), (x1, y0, x1, y1), (x1, y1, x0, y1), (x0, y1, x0, y0)];
            for (ax, ay, bx, by) in pts {
                dxf.push_str(&format!(
                    "0\nLINE\n8\n{lay}\n10\n{:.1}\n20\n{:.1}\n11\n{:.1}\n21\n{:.1}\n",
                    ax * 1000.0,
                    ay * 1000.0,
                    bx * 1000.0,
                    by * 1000.0
                ));
            }
        }

        // 12 separated 12m x 10m sheets arranged on a 4 x 3 grid (30m spacing)
        for row in 0..3 {
            for col in 0..4 {
                let ox = (col as f64) * 30.0 + 10.0;
                let oy = (row as f64) * 30.0 + 10.0;
                // Double-line outer perimeter wall (240mm thick) + 1 interior partition wall dividing 2 rooms
                add_rect(&mut dxf, "WALL", ox, oy, ox + 12.0, oy + 10.0);
                add_rect(&mut dxf, "WALL", ox + 0.24, oy + 0.24, ox + 11.76, oy + 9.76);
                add_rect(&mut dxf, "WALL", ox + 5.88, oy, ox + 6.12, oy + 10.0);
                // 10 furniture INSERTs per sheet (120 total across file)
                for j in 0..10 {
                    let fx = (ox + 1.0 + (j % 5) as f64 * 2.0) * 1000.0;
                    let fy = (oy + 2.0 + (j / 5) as f64 * 4.0) * 1000.0;
                    dxf.push_str(&format!(
                        "0\nINSERT\n8\nFURN\n2\nDENSE_FURN\n10\n{fx:.1}\n20\n{fy:.1}\n"
                    ));
                }
                // Target primary apartment sheet at (row=1, col=2) with room labels + windows
                if row == 1 && col == 2 {
                    for (txt, dx, dy) in [("客厅", 4.0, 5.0), ("主卧室", 9.0, 5.0), ("卫生间", 2.0, 8.0)] {
                        dxf.push_str(&format!(
                            "0\nTEXT\n8\nTEXT\n10\n{:.1}\n20\n{:.1}\n1\n{txt}\n",
                            (ox + dx) * 1000.0,
                            (oy + dy) * 1000.0
                        ));
                    }
                    add_rect(&mut dxf, "WINDOW", ox + 3.0, oy, ox + 5.0, oy + 0.24);
                }
            }
        }
        // Inject 200 DIMENSION noise entities & 25 non-solid ANSI31 tile hatches
        for i in 0..200 {
            dxf.push_str(&format!(
                "0\nDIMENSION\n8\nDIM\n10\n{:.1}\n20\n0.0\n",
                (i as f64) * 100.0
            ));
        }
        for i in 0..25 {
            let x = (i as f64) * 1000.0;
            dxf.push_str(&format!(
                "0\nHATCH\n8\nFLOOR_TILE\n2\nANSI31\n92\n1\n10\n{x:.1}\n20\n0.0\n10\n{:.1}\n20\n0.0\n10\n{:.1}\n20\n1000.0\n97\n0\n",
                x + 1000.0,
                x + 1000.0
            ));
        }
        dxf.push_str("0\nENDSEC\n0\nEOF\n");

        let tmp = std::env::temp_dir().join("test_multi_sheet_pruning.dxf");
        std::fs::write(&tmp, dxf.as_bytes()).expect("write synthetic multi-sheet dxf");

        let sheets = list_dxf_sheets(&tmp).expect("list sheets");
        assert!(
            sheets.len() >= 10,
            "expected >= 10 discovered sheets, got {}",
            sheets.len()
        );
        assert!(
            sheets[0].room_text_count >= 3,
            "top-ranked sheet must be the labeled apartment sheet, got {:?}",
            sheets[0]
        );

        let res = import_dxf_interior(&tmp).expect("import primary sheet");
        assert_eq!(res.timing.skipped_noise_entities, 200);
        assert_eq!(res.timing.skipped_non_solid_hatches, 25);
        assert!(
            res.timing.pruned_out_of_roi_inserts >= 100,
            "ROI pruning must skip >= 100 out-of-ROI INSERT blocks, got {}",
            res.timing.pruned_out_of_roi_inserts
        );
        assert!(
            !res.document.walls.is_empty(),
            "primary sheet walls must be extracted"
        );

        // Verify explicit sheet_index selection works on a secondary sheet
        let res_alt = import_dxf_interior_with_options(
            &tmp,
            &ImportOptions {
                roi: None,
                sheet_index: Some(1),
            },
        )
        .expect("import secondary sheet #1");
        assert!(!res_alt.document.walls.is_empty());

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_large_floorplan_rtree_scalability() {
        // Large 60m x 40m multi-room floor plan (~1,900 wall segments) verifying R-Tree + SpatialNodePool speed
        let mut wall_segs: Vec<(String, Segment2)> = Vec::new();
        let cols = 12usize;
        let rows = 8usize;
        let rw = 5.0_f64;
        let rh = 5.0_f64;
        let t = 0.24_f64;

        // Horizontal double-line wall strips across all grid rows
        for r in 0..=rows {
            let y0 = (r as f64) * rh;
            let y1 = y0 + t;
            for c in 0..cols {
                let x0 = (c as f64) * rw;
                let x1 = x0 + rw + t;
                wall_segs.push((
                    "WALL".to_string(),
                    Segment2 {
                        start: Point2::new(x0, y0),
                        end: Point2::new(x1, y0),
                    },
                ));
                wall_segs.push((
                    "WALL".to_string(),
                    Segment2 {
                        start: Point2::new(x0, y1),
                        end: Point2::new(x1, y1),
                    },
                ));
            }
            // Left and right end caps
            wall_segs.push((
                "WALL".to_string(),
                Segment2 {
                    start: Point2::new(0.0, y0),
                    end: Point2::new(0.0, y1),
                },
            ));
            wall_segs.push((
                "WALL".to_string(),
                Segment2 {
                    start: Point2::new((cols as f64) * rw + t, y0),
                    end: Point2::new((cols as f64) * rw + t, y1),
                },
            ));
        }
        // Vertical double-line wall strips across all grid columns
        for c in 0..=cols {
            let x0 = (c as f64) * rw;
            let x1 = x0 + t;
            for r in 0..rows {
                let y0 = (r as f64) * rh;
                let y1 = y0 + rh + t;
                wall_segs.push((
                    "WALL".to_string(),
                    Segment2 {
                        start: Point2::new(x0, y0),
                        end: Point2::new(x0, y1),
                    },
                ));
                wall_segs.push((
                    "WALL".to_string(),
                    Segment2 {
                        start: Point2::new(x1, y0),
                        end: Point2::new(x1, y1),
                    },
                ));
            }
        }
        // Also stress-test R-Tree segment clustering with 2,500 scattered segments
        let cluster_input: Vec<Segment2> = (0..2500)
            .map(|i| {
                let gx = (i % 50) as f64 * 1.0;
                let gy = (i / 50) as f64 * 1.0;
                Segment2 {
                    start: Point2::new(gx, gy),
                    end: Point2::new(gx + 0.3, gy),
                }
            })
            .collect();

        let t0 = Instant::now();
        let clusters = cluster_segments_by_gap(&cluster_input, 0.14);
        assert_eq!(clusters.len(), 2500);

        let arch_ctx = ArchContext {
            solid_wall_segs: &wall_segs,
            dashed_segs: &[],
            structural_hatches: &[],
            bay_window_boxes: &[],
            ac_louver_segs: &[],
            ac_markers: &[],
            pipe_circles: &[],
        };
        let (walls, _, footprint) = extract_walls_planar(&arch_ctx, &[], 2.85);
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;

        assert!(!walls.is_empty(), "large 60m x 40m floorplan must extract merged walls");
        assert!(!footprint.is_empty(), "large 60m x 40m floorplan must extract outer floor footprint");
        // Even in unoptimized debug test mode, R-Tree + SpatialNodePool should finish well under 3s
        assert!(
            elapsed_ms < 3000.0,
            "R-Tree large floorplan extraction too slow: {:.1}ms",
            elapsed_ms
        );
    }
}
