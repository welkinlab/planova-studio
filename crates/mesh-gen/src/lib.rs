use arch_schema::{
    FurnitureKind, FurnitureProxy, InteriorDocument, Opening, OpeningKind, Wall, WallRole,
};
use serde::{Deserialize, Serialize};

/// 面向前端 Three.js 与二期 glTF 导出的统一网格包（右手系，Z 向上，单位：米）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeshChunk {
    pub element_id: String,
    pub category: String, // "wall" | "floor" | "ceiling" | "frame" | "glass" | "furniture" | "rug"
    pub material_key: String,
    pub semantic_id: u8,
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    pub uvs: Vec<f32>,
    pub indices: Vec<u32>,
}

/// 室内语义色块编号（与前端 PassExporter 对应）
pub const SEMANTIC_WALL: u8 = 1;
pub const SEMANTIC_FLOOR: u8 = 2;
pub const SEMANTIC_CEILING: u8 = 3;
pub const SEMANTIC_DOOR: u8 = 4;
pub const SEMANTIC_WINDOW: u8 = 5;
pub const SEMANTIC_FURNITURE: u8 = 10;
pub const SEMANTIC_BED: u8 = 11;
pub const SEMANTIC_SOFA: u8 = 12;
pub const SEMANTIC_CABINET: u8 = 13;
pub const SEMANTIC_CURTAIN: u8 = 14;
pub const SEMANTIC_RUG: u8 = 15;

pub fn build_document_meshes(doc: &InteriorDocument) -> Vec<MeshChunk> {
    let mut chunks = Vec::new();

    // Compute floor/ceiling slab bounds from wall footprints + endpoints
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for w in &doc.walls {
        if w.role == WallRole::AcLedge {
            continue;
        }
        if let Some(ref poly) = w.footprint {
            for p in poly {
                min_x = min_x.min(p.x);
                min_y = min_y.min(p.y);
                max_x = max_x.max(p.x);
                max_y = max_y.max(p.y);
            }
        } else {
            for p in [w.start, w.end] {
                min_x = min_x.min(p.x);
                min_y = min_y.min(p.y);
                max_x = max_x.max(p.x);
                max_y = max_y.max(p.y);
            }
        }
    }

    let slab_t = 0.14_f32;
    let ceil_h = doc.meta.default_ceiling_height_m as f32;

    if !doc.floor_footprint.is_empty() {
        // 使用精确户型外包多边形拉伸地板与顶板（完美贴合阶梯/L形户型，绝不向室外悬空探出！）
        if let Some(floor) = build_polygonal_slab_mesh(
            "FLOOR-001",
            "floor",
            "floor_oak_herringbone",
            SEMANTIC_FLOOR,
            -slab_t,
            0.0,
            &doc.floor_footprint,
        ) {
            chunks.push(floor);
        }
        if let Some(ceiling) = build_polygonal_slab_mesh(
            "CEILING-001",
            "ceiling",
            "wall_latex_pearl_white",
            SEMANTIC_CEILING,
            ceil_h,
            ceil_h + slab_t,
            &doc.floor_footprint,
        ) {
            chunks.push(ceiling);
        }
    } else if min_x.is_finite() && max_x > min_x {
        let pad = 0.20;
        let cx = ((min_x + max_x) * 0.5) as f32;
        let cy = ((min_y + max_y) * 0.5) as f32;
        let sx = (max_x - min_x + pad * 2.0) as f32;
        let sy = (max_y - min_y + pad * 2.0) as f32;

        // Floor slab (top surface at z = 0)
        let mut floor = new_chunk("FLOOR-001", "floor", "floor_oak_herringbone", SEMANTIC_FLOOR);
        append_oriented_box(&mut floor, [cx, cy, -slab_t * 0.5], [sx, sy, slab_t], 0.0);
        chunks.push(floor);

        // Ceiling slab (bottom surface at z = ceil_h)
        let mut ceiling = new_chunk("CEILING-001", "ceiling", "wall_latex_pearl_white", SEMANTIC_CEILING);
        append_oriented_box(
            &mut ceiling,
            [cx, cy, ceil_h + slab_t * 0.5],
            [sx, sy, slab_t],
            0.0,
        );
        chunks.push(ceiling);
    }

    // Build walls with real door & window cutouts!
    for wall in &doc.walls {
        if let Some(chunk) = build_wall_mesh_with_cutouts(wall, &doc.openings) {
            chunks.push(chunk);
        }
    }

    // Build sleek architectural window frames + clear glass + door jambs
    for opening in &doc.openings {
        chunks.extend(build_opening_meshes(opening));
    }

    // Build feature-rich architectural furniture proxies
    for furn in &doc.furniture {
        chunks.push(build_furniture_proxy_mesh(furn));
    }
    chunks
}

fn wall_role_category(role: WallRole) -> &'static str {
    match role {
        WallRole::Wall => "wall",
        WallRole::StructuralColumn => "structural_column",
        WallRole::Beam => "beam",
        WallRole::Lintel => "lintel",
        WallRole::Flue => "flue",
        WallRole::BayWindowSill => "bay_window_sill",
        WallRole::BayWindowSoffit => "bay_window_soffit",
        WallRole::AcLedge => "ac_ledge",
        WallRole::WindowSill => "window_sill",
    }
}

fn new_chunk(id: &str, category: &str, material_key: &str, semantic_id: u8) -> MeshChunk {
    MeshChunk {
        element_id: id.to_string(),
        category: category.to_string(),
        material_key: material_key.to_string(),
        semantic_id,
        positions: Vec::new(),
        normals: Vec::new(),
        uvs: Vec::new(),
        indices: Vec::new(),
    }
}

/// 沿墙面切出真实的门洞/窗洞（对于精确平面多边形墙体直接用 earcutr 零重叠拉伸；手工中心线墙支持自动切洞）
pub fn build_wall_mesh_with_cutouts(wall: &Wall, openings: &[Opening]) -> Option<MeshChunk> {
    if let Some(ref outer) = wall.footprint {
        if outer.len() >= 3 {
            return build_polygonal_wall_mesh(wall, outer, &wall.holes);
        }
    }

    let dx = wall.end.x - wall.start.x;
    let dy = wall.end.y - wall.start.y;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 0.05 {
        return None;
    }
    let ux = dx / len;
    let uy = dy / len;
    let nx = -uy;
    let ny = ux;
    let yaw = dy.atan2(dx) as f32;
    let thick = wall.thickness_m as f32;
    let base_z = wall.base_z_m as f32;
    let full_h = wall.height_m as f32;

    // Lintel / WindowSill / Beam / elevated segments are already exact sub-wall pieces — don't re-cut openings
    let cat = wall_role_category(wall.role);
    if base_z > 0.05
        || matches!(
            wall.role,
            WallRole::WindowSill | WallRole::Lintel | WallRole::Beam | WallRole::BayWindowSill | WallRole::BayWindowSoffit
        )
    {
        let mut chunk = new_chunk(&wall.id, cat, &wall.material_key, SEMANTIC_WALL);
        let cx = ((wall.start.x + wall.end.x) * 0.5) as f32;
        let cy = ((wall.start.y + wall.end.y) * 0.5) as f32;
        append_oriented_box(&mut chunk, [cx, cy, base_z + full_h * 0.5], [len as f32, thick, full_h], yaw);
        return Some(chunk);
    }

    // Project nearby openings onto this wall
    let mut cuts: Vec<(f64, f64, f32, f32)> = Vec::new();
    for o in openings {
        let vx = o.center.x - wall.start.x;
        let vy = o.center.y - wall.start.y;
        let perp = (vx * nx + vy * ny).abs();
        let max_perp = if matches!(o.kind, OpeningKind::Door) {
            0.55
        } else {
            0.38
        };
        if perp > max_perp {
            continue;
        }
        let along = vx * ux + vy * uy;
        let span = if ux.abs() >= uy.abs() {
            o.width_m
        } else {
            o.depth_m
        };
        // Doors in CAD include swing arc (~0.9m square); use opening span cleanly
        let half = (span.clamp(0.65, 3.0)) * 0.5;
        let c0 = (along - half).max(0.0);
        let c1 = (along + half).min(len);
        if c1 - c0 >= 0.30 {
            cuts.push((c0, c1, o.sill_height_m as f32, o.height_m as f32));
        }
    }
    cuts.sort_by(|a, b| a.0.total_cmp(&b.0));

    // Merge overlapping cuts
    let mut merged_cuts: Vec<(f64, f64, f32, f32)> = Vec::new();
    for cut in cuts {
        if let Some(last) = merged_cuts.last_mut() {
            if cut.0 <= last.1 + 0.05 {
                last.1 = last.1.max(cut.1);
                last.2 = last.2.min(cut.2);
                last.3 = last.3.max(cut.3);
                continue;
            }
        }
        merged_cuts.push(cut);
    }

    let mut chunk = new_chunk(&wall.id, "wall", &wall.material_key, SEMANTIC_WALL);

    let add_span = |chunk: &mut MeshChunk, t0: f64, t1: f64, z0: f32, z1: f32| {
        let seg_len = (t1 - t0) as f32;
        let seg_h = z1 - z0;
        if seg_len < 0.03 || seg_h < 0.03 {
            return;
        }
        let mid_t = (t0 + t1) * 0.5;
        let cx = (wall.start.x + ux * mid_t) as f32;
        let cy = (wall.start.y + uy * mid_t) as f32;
        append_oriented_box(chunk, [cx, cy, z0 + seg_h * 0.5], [seg_len, thick, seg_h], yaw);
    };

    let mut cursor = 0.0;
    for (c0, c1, sill, open_h) in merged_cuts {
        if c0 > cursor + 0.03 {
            add_span(&mut chunk, cursor, c0, 0.0, full_h);
            // Subtle 6cm baseboard along floor-touching solid wall
            let mid_t = (cursor + c0) * 0.5;
            append_oriented_box(
                &mut chunk,
                [(wall.start.x + ux * mid_t) as f32, (wall.start.y + uy * mid_t) as f32, 0.03],
                [(c0 - cursor) as f32, thick + 0.022, 0.06],
                yaw,
            );
        }
        // Sill wall under window
        if sill > 0.04 {
            add_span(&mut chunk, c0, c1, 0.0, sill.min(full_h));
        }
        // Lintel header above door/window
        let top_open = (sill + open_h).min(full_h);
        if full_h - top_open > 0.04 {
            add_span(&mut chunk, c0, c1, top_open, full_h);
        }
        cursor = c1;
    }

    if len > cursor + 0.03 {
        add_span(&mut chunk, cursor, len, 0.0, full_h);
        let mid_t = (cursor + len) * 0.5;
        append_oriented_box(
            &mut chunk,
            [(wall.start.x + ux * mid_t) as f32, (wall.start.y + uy * mid_t) as f32, 0.03],
            [(len - cursor) as f32, thick + 0.022, 0.06],
            yaw,
        );
    }

    if chunk.positions.is_empty() {
        None
    } else {
        Some(chunk)
    }
}

/// 用 earcutr 精确拉伸二维闭合墙体多边形（支持带洞多边形、精确外法线与世界尺度 UV，零 Z-fighting）
fn build_polygonal_wall_mesh(
    wall: &Wall,
    outer: &[arch_schema::Point2],
    holes: &[Vec<arch_schema::Point2>],
) -> Option<MeshChunk> {
    let z0 = wall.base_z_m as f32;
    let z1 = (wall.base_z_m + wall.height_m) as f32;
    if z1 - z0 < 0.02 {
        return None;
    }

    let mut chunk = new_chunk(
        &wall.id,
        wall_role_category(wall.role),
        &wall.material_key,
        SEMANTIC_WALL,
    );

    // Prepare earcutr input: flat [x0, y0, x1, y1, ...] + hole start vertex indices
    let mut flat_coords: Vec<f64> = Vec::with_capacity(outer.len() * 2);
    let mut all_pts: Vec<[f32; 2]> = Vec::with_capacity(outer.len());
    for p in outer {
        flat_coords.push(p.x);
        flat_coords.push(p.y);
        all_pts.push([p.x as f32, p.y as f32]);
    }
    let mut hole_indices: Vec<usize> = Vec::new();
    for h in holes {
        if h.len() < 3 {
            continue;
        }
        hole_indices.push(all_pts.len());
        for p in h {
            flat_coords.push(p.x);
            flat_coords.push(p.y);
            all_pts.push([p.x as f32, p.y as f32]);
        }
    }

    let tris = earcutr::earcut(&flat_coords, &hole_indices, 2).ok()?;
    if tris.is_empty() {
        return None;
    }

    // Top cap (+Z normal, CCW)
    let top_base = (chunk.positions.len() / 3) as u32;
    for &[x, y] in &all_pts {
        chunk.positions.extend_from_slice(&[x, y, z1]);
        chunk.normals.extend_from_slice(&[0.0, 0.0, 1.0]);
        chunk.uvs.extend_from_slice(&[x, y]);
    }
    for tri in tris.chunks_exact(3) {
        chunk.indices.extend_from_slice(&[
            top_base + tri[0] as u32,
            top_base + tri[1] as u32,
            top_base + tri[2] as u32,
        ]);
    }

    // Bottom cap (-Z normal, reversed winding)
    let bot_base = (chunk.positions.len() / 3) as u32;
    for &[x, y] in &all_pts {
        chunk.positions.extend_from_slice(&[x, y, z0]);
        chunk.normals.extend_from_slice(&[0.0, 0.0, -1.0]);
        chunk.uvs.extend_from_slice(&[x, y]);
    }
    for tri in tris.chunks_exact(3) {
        chunk.indices.extend_from_slice(&[
            bot_base + tri[0] as u32,
            bot_base + tri[2] as u32,
            bot_base + tri[1] as u32,
        ]);
    }

    // Extrude vertical side walls for outer CCW ring and CW hole rings
    // For CCW outer ring, outward normal of edge a->b is (dy, -dx).
    // For CW hole ring, outward-into-hole normal of edge a->b is ALSO (dy, -dx)!
    let mut extrude_ring = |ring: &[arch_schema::Point2]| {
        let m = ring.len();
        if m < 3 {
            return;
        }
        let mut u_acc = 0.0_f32;
        for i in 0..m {
            let a = ring[i];
            let b = ring[(i + 1) % m];
            let dx = (b.x - a.x) as f32;
            let dy = (b.y - a.y) as f32;
            let len = (dx * dx + dy * dy).sqrt();
            if len < 1e-4 {
                continue;
            }
            let nx = dy / len;
            let ny = -dx / len;
            let base = (chunk.positions.len() / 3) as u32;
            let verts = [
                [a.x as f32, a.y as f32, z0],
                [b.x as f32, b.y as f32, z0],
                [b.x as f32, b.y as f32, z1],
                [a.x as f32, a.y as f32, z1],
            ];
            let uvs = [
                [u_acc, z0],
                [u_acc + len, z0],
                [u_acc + len, z1],
                [u_acc, z1],
            ];
            for k in 0..4 {
                chunk.positions.extend_from_slice(&verts[k]);
                chunk.normals.extend_from_slice(&[nx, ny, 0.0]);
                chunk.uvs.extend_from_slice(&uvs[k]);
            }
            chunk.indices.extend_from_slice(&[
                base,
                base + 1,
                base + 2,
                base,
                base + 2,
                base + 3,
            ]);
            u_acc += len;
        }
    };

    extrude_ring(outer);
    for h in holes {
        extrude_ring(h);
    }

    Some(chunk)
}

/// 用 earcutr 精确拉伸多环户型地板/顶板轮廓（严丝合缝贴合阶梯/L形外墙，零室外悬空多余板面）
fn build_polygonal_slab_mesh(
    id: &str,
    category: &str,
    material_key: &str,
    semantic_id: u8,
    z0: f32,
    z1: f32,
    polys: &[Vec<arch_schema::Point2>],
) -> Option<MeshChunk> {
    if polys.is_empty() || z1 - z0 < 0.01 {
        return None;
    }
    let mut chunk = new_chunk(id, category, material_key, semantic_id);

    for outer in polys {
        if outer.len() < 3 {
            continue;
        }
        let mut flat_coords: Vec<f64> = Vec::with_capacity(outer.len() * 2);
        let mut all_pts: Vec<[f32; 2]> = Vec::with_capacity(outer.len());
        for p in outer {
            flat_coords.push(p.x);
            flat_coords.push(p.y);
            all_pts.push([p.x as f32, p.y as f32]);
        }
        let Ok(tris) = earcutr::earcut(&flat_coords, &[], 2) else {
            continue;
        };
        if tris.len() < 3 {
            continue;
        }

        // Top face (+Z)
        let top_base = (chunk.positions.len() / 3) as u32;
        for p in &all_pts {
            chunk.positions.extend_from_slice(&[p[0], p[1], z1]);
            chunk.normals.extend_from_slice(&[0.0, 0.0, 1.0]);
            chunk.uvs.extend_from_slice(&[p[0], p[1]]);
        }
        for tri in tris.chunks_exact(3) {
            chunk.indices.extend_from_slice(&[
                top_base + tri[0] as u32,
                top_base + tri[1] as u32,
                top_base + tri[2] as u32,
            ]);
        }

        // Bottom face (-Z)
        let bot_base = (chunk.positions.len() / 3) as u32;
        for p in &all_pts {
            chunk.positions.extend_from_slice(&[p[0], p[1], z0]);
            chunk.normals.extend_from_slice(&[0.0, 0.0, -1.0]);
            chunk.uvs.extend_from_slice(&[p[0], p[1]]);
        }
        for tri in tris.chunks_exact(3) {
            chunk.indices.extend_from_slice(&[
                bot_base + tri[0] as u32,
                bot_base + tri[2] as u32,
                bot_base + tri[1] as u32,
            ]);
        }

        // Side perimeter rim
        let m = outer.len();
        let mut u_acc = 0.0_f32;
        for i in 0..m {
            let a = outer[i];
            let b = outer[(i + 1) % m];
            let dx = (b.x - a.x) as f32;
            let dy = (b.y - a.y) as f32;
            let len = (dx * dx + dy * dy).sqrt();
            if len < 1e-4 {
                continue;
            }
            let nx = dy / len;
            let ny = -dx / len;
            let base = (chunk.positions.len() / 3) as u32;
            let verts = [
                [a.x as f32, a.y as f32, z0],
                [b.x as f32, b.y as f32, z0],
                [b.x as f32, b.y as f32, z1],
                [a.x as f32, a.y as f32, z1],
            ];
            let uvs = [
                [u_acc, z0],
                [u_acc + len, z0],
                [u_acc + len, z1],
                [u_acc, z1],
            ];
            for k in 0..4 {
                chunk.positions.extend_from_slice(&verts[k]);
                chunk.normals.extend_from_slice(&[nx, ny, 0.0]);
                chunk.uvs.extend_from_slice(&uvs[k]);
            }
            chunk.indices.extend_from_slice(&[
                base,
                base + 1,
                base + 2,
                base,
                base + 2,
                base + 3,
            ]);
            u_acc += len;
        }
    }

    if chunk.positions.is_empty() {
        None
    } else {
        Some(chunk)
    }
}

/// 生成精细的门窗框：
/// - 窗户 / 推拉门：炭灰细框 + 分格挺 + 极薄通透玻璃（不遮挡阳光）
/// - 平开门 / 入户门：沿真实门洞边（jamb_start -> jamb_end）生成门套（左/右/顶框）+ 按真实 CAD 开启方向打开 85° 的门扇！
pub fn build_opening_meshes(o: &Opening) -> Vec<MeshChunk> {
    let mut out = Vec::new();
    let is_window = matches!(o.kind, OpeningKind::Window | OpeningKind::BayWindow);
    let is_sliding = matches!(o.kind, OpeningKind::SlidingDoor);
    let is_swing_door = matches!(o.kind, OpeningKind::Door | OpeningKind::EntryDoor);

    if is_swing_door {
        let (p0, p1) = match (o.jamb_start, o.jamb_end) {
            (Some(a), Some(b)) => (a, b),
            _ => return out,
        };
        let dx = (p1.x - p0.x) as f32;
        let dy = (p1.y - p0.y) as f32;
        let span = (dx * dx + dy * dy).sqrt();
        if span < 0.45 {
            return out;
        }
        let ux = dx / span;
        let uy = dy / span;
        let yaw = dy.atan2(dx);
        let h = o.height_m as f32;
        let wall_t = (o.width_m.min(o.depth_m) as f32).clamp(0.12, 0.26);
        let jamb_w = 0.045_f32;
        let jamb_d = wall_t + 0.025; // 门套微凸出墙面 1.25cm，真实立体感

        let mut frame = new_chunk(
            &format!("{}-FRAME", o.id),
            "frame",
            "door_wood_matte",
            SEMANTIC_DOOR,
        );
        // 铰链侧门框
        append_oriented_box(
            &mut frame,
            [p0.x as f32 + ux * jamb_w * 0.5, p0.y as f32 + uy * jamb_w * 0.5, h * 0.5],
            [jamb_w, jamb_d, h],
            yaw,
        );
        // 锁舌侧门框
        append_oriented_box(
            &mut frame,
            [p1.x as f32 - ux * jamb_w * 0.5, p1.y as f32 - uy * jamb_w * 0.5, h * 0.5],
            [jamb_w, jamb_d, h],
            yaw,
        );
        // 顶部横框
        append_oriented_box(
            &mut frame,
            [(p0.x + p1.x) as f32 * 0.5, (p0.y + p1.y) as f32 * 0.5, h - jamb_w * 0.5],
            [span, jamb_d, jamb_w],
            yaw,
        );

        // 沿 CAD 真实开启方向（swing_dir）生成 85° 打开状态的 4cm 门扇，精准贴合底图门扇线且不堵通道
        if let Some(sdir) = o.swing_dir {
            let sx = sdir[0] as f32;
            let sy = sdir[1] as f32;
            let leaf_len = (span - jamb_w * 2.0).max(0.55);
            let leaf_thick = 0.04_f32;
            let leaf_h = (h - jamb_w - 0.01).max(1.8);
            // 门扇从铰链内缘沿 swing_dir 伸入房间
            let hinge_x = p0.x as f32 + ux * (jamb_w + leaf_thick * 0.5) + sx * (wall_t * 0.45);
            let hinge_y = p0.y as f32 + uy * (jamb_w + leaf_thick * 0.5) + sy * (wall_t * 0.45);
            let leaf_cx = hinge_x + sx * (leaf_len * 0.5);
            let leaf_cy = hinge_y + sy * (leaf_len * 0.5);
            let leaf_yaw = sy.atan2(sx);

            let mut leaf = new_chunk(
                &format!("{}-LEAF", o.id),
                "furniture",
                "door_wood_matte",
                SEMANTIC_DOOR,
            );
            append_oriented_box(
                &mut leaf,
                [leaf_cx, leaf_cy, leaf_h * 0.5 + 0.01],
                [leaf_len, leaf_thick, leaf_h],
                leaf_yaw,
            );
            out.push(leaf);
        }

        out.push(frame);
        return out;
    }

    if !is_window && !is_sliding {
        return out;
    }

    let w_x = o.width_m.max(0.08) as f32;
    let d_y = o.depth_m.max(0.08) as f32;
    let (span, depth, yaw) = if w_x >= d_y {
        (w_x, d_y.clamp(0.06, 0.14), 0.0_f32)
    } else {
        (d_y, w_x.clamp(0.06, 0.14), std::f32::consts::FRAC_PI_2)
    };
    let h = o.height_m as f32;
    let z0 = o.sill_height_m as f32;
    let cx = o.center.x as f32;
    let cy = o.center.y as f32;
    let frame_t = 0.045_f32;
    let (sa, ca) = yaw.sin_cos();

    let mut frame = new_chunk(
        &format!("{}-FRAME", o.id),
        "frame",
        "metal_frame_dark",
        if is_window { SEMANTIC_WINDOW } else { SEMANTIC_DOOR },
    );
    // Top & bottom rails (+ 1.10m safety handrail bar for balcony railing openings)
    append_oriented_box(&mut frame, [cx, cy, z0 + frame_t * 0.5], [span, depth, frame_t], yaw);
    append_oriented_box(&mut frame, [cx, cy, z0 + h - frame_t * 0.5], [span, depth, frame_t], yaw);
    if o.layer.contains("栏杆") || o.layer.contains("护栏") {
        let handrail_z = 1.10_f32.clamp(z0 + 0.40, z0 + h - 0.30);
        append_oriented_box(&mut frame, [cx, cy, handrail_z], [span, depth + 0.02, 0.055], yaw);
    }
    // Left, right & center mullions
    let mullions: Vec<f32> = if span >= 1.8 {
        vec![-span * 0.5 + frame_t * 0.5, -span * 0.16, span * 0.16, span * 0.5 - frame_t * 0.5]
    } else if span >= 1.1 {
        vec![-span * 0.5 + frame_t * 0.5, 0.0, span * 0.5 - frame_t * 0.5]
    } else {
        vec![-span * 0.5 + frame_t * 0.5, span * 0.5 - frame_t * 0.5]
    };
    for lx in mullions {
        append_oriented_box(
            &mut frame,
            [cx + lx * ca, cy + lx * sa, z0 + h * 0.5],
            [frame_t, depth, h],
            yaw,
        );
    }
    out.push(frame);

    // Thin clear glass pane (does NOT cast shadows so golden sunlight pours into the room!)
    let mut glass = new_chunk(
        &format!("{}-GLASS", o.id),
        "glass",
        "glass_clear",
        SEMANTIC_WINDOW,
    );
    append_oriented_box(
        &mut glass,
        [cx, cy, z0 + h * 0.5],
        [(span - frame_t * 2.0).max(0.1), 0.015, (h - frame_t * 2.0).max(0.1)],
        yaw,
    );
    out.push(glass);

    out
}

/// 生成特征可辨的室内极简家具白模体块（非纯长方体），确保 AI 一眼识别品类和朝向
pub fn build_furniture_proxy_mesh(f: &FurnitureProxy) -> MeshChunk {
    let (category, semantic_id, mat_key) = match f.kind {
        FurnitureKind::BedDouble | FurnitureKind::BedSingle => ("furniture", SEMANTIC_BED, "furn_bed"),
        FurnitureKind::Nightstand => ("furniture", SEMANTIC_CABINET, "furn_nightstand"),
        FurnitureKind::Sofa | FurnitureKind::LShapedSofa => ("furniture", SEMANTIC_SOFA, "furn_sofa"),
        FurnitureKind::CoffeeTable | FurnitureKind::DiningTable | FurnitureKind::Desk => {
            ("furniture", SEMANTIC_FURNITURE, "furn_table")
        }
        FurnitureKind::Wardrobe | FurnitureKind::TvCabinet | FurnitureKind::KitchenCounter => {
            ("furniture", SEMANTIC_CABINET, "furn_cabinet")
        }
        FurnitureKind::Fridge => ("furniture", SEMANTIC_CABINET, "furn_appliance"),
        FurnitureKind::Toilet | FurnitureKind::Vanity | FurnitureKind::Shower => {
            ("furniture", SEMANTIC_FURNITURE, "furn_bath")
        }
        FurnitureKind::Curtain => ("furniture", SEMANTIC_CURTAIN, "furn_curtain"),
        FurnitureKind::Rug => ("rug", SEMANTIC_RUG, "furn_rug"),
        FurnitureKind::BayWindowBench => ("wall", SEMANTIC_WALL, "wall_latex_pearl_white"),
        FurnitureKind::GenericBox => ("furniture", SEMANTIC_FURNITURE, "furn_other"),
    };
    let mut chunk = new_chunk(&f.id, category, mat_key, semantic_id);
    let cx = f.center.x as f32;
    let cy = f.center.y as f32;
    let world_w = f.size_m[0].max(0.04) as f32;
    let world_d = f.size_m[1].max(0.04) as f32;
    let h = f.size_m[2].max(0.015) as f32;
    let yaw = (f.yaw_deg as f32).to_radians();
    let (w, d) = if yaw.sin().abs() > 0.707 {
        (world_d, world_w)
    } else {
        (world_w, world_d)
    };
    let (sa, ca) = yaw.sin_cos();

    match f.kind {
        FurnitureKind::Rug => {
            append_oriented_box(&mut chunk, [cx, cy, 0.01], [world_w, world_d, 0.02], 0.0);
        }
        FurnitureKind::BayWindowBench => {
            // Concrete bench + overhanging stone cap
            let base_h = (h - 0.04).max(0.35);
            append_oriented_box(&mut chunk, [cx, cy, base_h * 0.5], [world_w, world_d, base_h], 0.0);
            append_oriented_box(
                &mut chunk,
                [cx, cy, base_h + 0.02],
                [world_w + 0.04, world_d + 0.04, 0.04],
                0.0,
            );
        }
        FurnitureKind::BedDouble | FurnitureKind::BedSingle => {
            let mattress_h = (h * 0.44).min(0.48);
            append_oriented_box(&mut chunk, [cx, cy, mattress_h * 0.5], [w, d, mattress_h], yaw);
            let hb_thick = 0.11_f32.min(d * 0.12);
            let offset_y = -d * 0.5 + hb_thick * 0.5;
            append_oriented_box(
                &mut chunk,
                [cx - sa * offset_y, cy + ca * offset_y, h * 0.5],
                [w, hb_thick, h],
                yaw,
            );
            // Two simplified pillows
            let pw = (w * 0.34).min(0.62);
            let pd = 0.36_f32.min(d * 0.22);
            let ph = 0.13_f32;
            let py_local = -d * 0.5 + hb_thick + pd * 0.5 + 0.08;
            for sign in [-1.0_f32, 1.0_f32] {
                let px_local = sign * (w * 0.22);
                append_oriented_box(
                    &mut chunk,
                    [cx + px_local * ca - py_local * sa, cy + px_local * sa + py_local * ca, mattress_h + ph * 0.5],
                    [pw, pd, ph],
                    yaw,
                );
            }
        }
        FurnitureKind::Sofa | FurnitureKind::LShapedSofa => {
            let leg_h = 0.08_f32;
            let seat_h = 0.40_f32;
            // Base seat cushion
            append_oriented_box(
                &mut chunk,
                [cx, cy, leg_h + (seat_h - leg_h) * 0.5],
                [w, d, seat_h - leg_h],
                yaw,
            );
            // Backrest
            let back_d = 0.22_f32.min(d * 0.26);
            let offset_y = -d * 0.5 + back_d * 0.5;
            append_oriented_box(
                &mut chunk,
                [cx - sa * offset_y, cy + ca * offset_y, seat_h + (h - seat_h) * 0.5],
                [w, back_d, (h - seat_h).max(0.28)],
                yaw,
            );
            // Left & right armrests
            let arm_w = 0.15_f32.min(w * 0.12);
            let arm_h = 0.62_f32;
            for sign in [-1.0_f32, 1.0_f32] {
                let lx = sign * (w * 0.5 - arm_w * 0.5);
                append_oriented_box(
                    &mut chunk,
                    [cx + lx * ca, cy + lx * sa, leg_h + (arm_h - leg_h) * 0.5],
                    [arm_w, d, arm_h - leg_h],
                    yaw,
                );
            }
        }
        FurnitureKind::TvCabinet => {
            // Sleek floating/low TV console + wall-mounted 65" TV rectangle
            append_oriented_box(&mut chunk, [cx, cy, 0.14 + 0.16], [w, d.min(0.45), 0.32], yaw);
            let tv_w = (w * 0.56).clamp(1.2, 1.75);
            let tv_h = tv_w * 0.56;
            append_oriented_box(&mut chunk, [cx, cy, 0.95 + tv_h * 0.5], [tv_w, 0.04, tv_h], yaw);
        }
        FurnitureKind::CoffeeTable | FurnitureKind::DiningTable => {
            let top_t = 0.05_f32;
            append_oriented_box(&mut chunk, [cx, cy, h - top_t * 0.5], [w, d, top_t], yaw);
            let leg_s = 0.045_f32;
            let leg_h = (h - top_t).max(0.1);
            for sx in [-1.0_f32, 1.0_f32] {
                for sy in [-1.0_f32, 1.0_f32] {
                    let lx = sx * (w * 0.5 - 0.10).max(0.04);
                    let ly = sy * (d * 0.5 - 0.10).max(0.04);
                    append_oriented_box(
                        &mut chunk,
                        [cx + lx * ca - ly * sa, cy + lx * sa + ly * ca, leg_h * 0.5],
                        [leg_s, leg_s, leg_h],
                        yaw,
                    );
                }
            }
        }
        FurnitureKind::Curtain => {
            // Smooth continuous wavy pleated fabric ribbon (zero chunky bars!)
            let segments = 18usize;
            let wave_amp = 0.045_f32;
            let thick = 0.016_f32;
            let step = w / segments as f32;
            for i in 0..segments {
                let x0 = -w * 0.5 + i as f32 * step;
                let x1 = x0 + step;
                let xm = (x0 + x1) * 0.5;
                let phase = (i as f32 + 0.5) / segments as f32 * std::f32::consts::TAU * 3.5;
                let ym = phase.sin() * wave_amp;
                let slope = ((phase + 0.2).sin() - (phase - 0.2).sin()) * wave_amp / (step.max(0.02));
                let seg_yaw = yaw + slope.atan() * 0.45;
                let seg_len = step * 1.18;
                append_oriented_box(
                    &mut chunk,
                    [cx + xm * ca - ym * sa, cy + xm * sa + ym * ca, h * 0.5],
                    [seg_len, thick, h],
                    seg_yaw,
                );
            }
        }
        _ => {
            append_oriented_box(&mut chunk, [cx, cy, h * 0.5], [w, d, h], yaw);
        }
    }
    chunk
}

fn append_oriented_box(chunk: &mut MeshChunk, center: [f32; 3], size: [f32; 3], yaw: f32) {
    let hx = size[0] * 0.5;
    let hy = size[1] * 0.5;
    let hz = size[2] * 0.5;
    let (sa, ca) = yaw.sin_cos();

    let to_world = |lx: f32, ly: f32, lz: f32| -> [f32; 3] {
        [
            center[0] + lx * ca - ly * sa,
            center[1] + lx * sa + ly * ca,
            center[2] + lz,
        ]
    };
    let rot_n = |nx: f32, ny: f32, nz: f32| -> [f32; 3] { [nx * ca - ny * sa, nx * sa + ny * ca, nz] };

    let faces: [([[f32; 3]; 4], [f32; 3], [[f32; 2]; 4]); 6] = [
        (
            [[-hx, -hy, hz], [hx, -hy, hz], [hx, hy, hz], [-hx, hy, hz]],
            [0.0, 0.0, 1.0],
            [[0.0, 0.0], [size[0], 0.0], [size[0], size[1]], [0.0, size[1]]],
        ),
        (
            [[-hx, hy, -hz], [hx, hy, -hz], [hx, -hy, -hz], [-hx, -hy, -hz]],
            [0.0, 0.0, -1.0],
            [[0.0, 0.0], [size[0], 0.0], [size[0], size[1]], [0.0, size[1]]],
        ),
        (
            [[hx, hy, -hz], [-hx, hy, -hz], [-hx, hy, hz], [hx, hy, hz]],
            [0.0, 1.0, 0.0],
            [[0.0, 0.0], [size[0], 0.0], [size[0], size[2]], [0.0, size[2]]],
        ),
        (
            [[-hx, -hy, -hz], [hx, -hy, -hz], [hx, -hy, hz], [-hx, -hy, hz]],
            [0.0, -1.0, 0.0],
            [[0.0, 0.0], [size[0], 0.0], [size[0], size[2]], [0.0, size[2]]],
        ),
        (
            [[hx, -hy, -hz], [hx, hy, -hz], [hx, hy, hz], [hx, -hy, hz]],
            [1.0, 0.0, 0.0],
            [[0.0, 0.0], [size[1], 0.0], [size[1], size[2]], [0.0, size[2]]],
        ),
        (
            [[-hx, hy, -hz], [-hx, -hy, -hz], [-hx, -hy, hz], [-hx, hy, hz]],
            [-1.0, 0.0, 0.0],
            [[0.0, 0.0], [size[1], 0.0], [size[1], size[2]], [0.0, size[2]]],
        ),
    ];

    for (verts, n, uvs) in faces {
        let base = (chunk.positions.len() / 3) as u32;
        let wn = rot_n(n[0], n[1], n[2]);
        for (idx, v) in verts.iter().enumerate() {
            let wp = to_world(v[0], v[1], v[2]);
            chunk.positions.extend_from_slice(&wp);
            chunk.normals.extend_from_slice(&wn);
            chunk.uvs.extend_from_slice(&uvs[idx]);
        }
        chunk
            .indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

#[cfg(test)]
mod tests {
    use super::build_document_meshes;
    use arch_schema::{InteriorDocument, Point2};

    #[test]
    fn test_polygonal_floor_and_ceiling_slab_mesh_validity() {
        let mut doc = InteriorDocument::default();
        // L-shaped stepped apartment footprint (CCW)
        doc.floor_footprint = vec![vec![
            Point2::new(-4.0, -3.0),
            Point2::new(4.0, -3.0),
            Point2::new(4.0, 1.0),
            Point2::new(1.0, 1.0),
            Point2::new(1.0, 3.0),
            Point2::new(-4.0, 3.0),
        ]];
        let chunks = build_document_meshes(&doc);
        let floor = chunks
            .iter()
            .find(|c| c.element_id == "FLOOR-001")
            .expect("FLOOR-001 generated");
        let ceil = chunks
            .iter()
            .find(|c| c.element_id == "CEILING-001")
            .expect("CEILING-001 generated");
        assert!(!floor.positions.is_empty() && !floor.indices.is_empty());
        assert!(!ceil.positions.is_empty() && !ceil.indices.is_empty());
        for c in [floor, ceil] {
            assert!(c.positions.iter().all(|v| v.is_finite()));
            assert!(c.normals.iter().all(|v| v.is_finite()));
            let vcount = (c.positions.len() / 3) as u32;
            assert!(c.indices.iter().all(|&i| i < vcount));
        }
        // Verify no vertex escapes the L-shaped cutout corner (x > 1.01 && y > 1.01)
        for v in floor.positions.chunks_exact(3) {
            assert!(
                !(v[0] > 1.01 && v[1] > 1.01),
                "polygonal floor slab leaked into L-cutout at ({:.2},{:.2})",
                v[0],
                v[1]
            );
        }
    }
}
