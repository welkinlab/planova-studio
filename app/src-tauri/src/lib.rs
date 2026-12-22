use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use arch_schema::{
    CadLegend, CadUnderlay, CameraPreset, FurnitureKind, FurnitureProxy, ImportReport,
    InteriorDocument, Opening, OpeningKind, Point2, ProjectMeta, SunState, Wall, WallRole,
};
use bob_bridge::{
    builtin_presets, detect_bob, eval_bob_script, render_scene_with_bob, BobEvalRequest,
    BobPartDiagnostic, BobPresetTemplate, BobSceneRenderRequest, BobStatus,
};
use cad_import::import_dxf_interior;
use image_gen::{assemble_interior_prompt, PromptInput};
use interior_model::{Command, DocumentStore, Transaction};
use mesh_gen::{build_document_meshes, MeshChunk};
use serde::{Deserialize, Serialize};
use tauri::{Manager, State};

struct AppState {
    store: Mutex<DocumentStore>,
    last_report: Mutex<Option<ImportReport>>,
    cad_underlay: Mutex<CadUnderlay>,
    legends: Mutex<Vec<CadLegend>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScenePayload {
    pub report: Option<ImportReport>,
    pub document: InteriorDocument,
    pub meshes: Vec<MeshChunk>,
    pub cad_underlay: CadUnderlay,
    pub legends: Vec<CadLegend>,
}

#[derive(Debug, Deserialize)]
pub struct PassUpload {
    pub filename: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Deserialize)]
pub struct SavePassesArgs {
    pub tag: String,
    pub room_name: String,
    pub style_preset: String,
    pub user_prompt: String,
    pub camera: Option<CameraPreset>,
    pub sun: SunState,
    pub passes: Vec<PassUpload>,
}

#[derive(Debug, Serialize)]
pub struct SavePassesResult {
    pub output_dir: String,
    pub prompt: String,
    pub files: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct BobEvalPayload {
    pub ok: bool,
    pub elapsed_ms: u64,
    pub error: Option<String>,
    pub parts: HashMap<String, BobPartDiagnostic>,
    pub warnings: Vec<String>,
    pub log: Vec<String>,
    pub render_stats: Option<String>,
    pub glb_base64: Option<String>,
    pub preview_data_url: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct BobSceneRenderArgs {
    #[serde(flatten)]
    pub request: BobSceneRenderRequest,
    pub save_tag: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct BobSceneRenderPayload {
    pub image_data_url: String,
    pub elapsed_ms: u64,
    pub render_stats: Option<String>,
    pub pipe_script: String,
    pub warnings: Vec<String>,
    pub saved_path: Option<String>,
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[derive(Debug, Deserialize)]
pub struct AddWallArgs {
    pub start_x: f64,
    pub start_y: f64,
    pub end_x: f64,
    pub end_y: f64,
    pub thickness_m: f64,
}

#[derive(Debug, Deserialize)]
pub struct AddOpeningArgs {
    pub kind: OpeningKind,
    pub start_x: f64,
    pub start_y: f64,
    pub end_x: f64,
    pub end_y: f64,
    pub sill_height_m: f64,
    pub height_m: f64,
}

fn find_dev_workspace_root() -> Option<PathBuf> {
    let cwd = std::env::current_dir().ok()?;
    for ancestor in cwd.ancestors() {
        if ancestor.join("Cargo.toml").exists() && ancestor.join("crates").exists() {
            return Some(ancestor.to_path_buf());
        }
    }
    None
}

fn resolve_exports_root(app: &tauri::AppHandle) -> PathBuf {
    if let Some(dev_root) = find_dev_workspace_root() {
        return dev_root.join("exports");
    }
    if let Ok(app_data) = app.path().app_data_dir() {
        return app_data.join("exports");
    }
    std::env::temp_dir().join("planova-studio").join("exports")
}

fn build_payload(state: &State<'_, AppState>) -> ScenePayload {
    let doc = state.store.lock().unwrap().document().clone();
    let meshes = build_document_meshes(&doc);
    let report = state.last_report.lock().unwrap().clone();
    let cad_underlay = state.cad_underlay.lock().unwrap().clone();
    let legends = state.legends.lock().unwrap().clone();
    ScenePayload {
        report,
        document: doc,
        meshes,
        cad_underlay,
        legends,
    }
}

#[tauri::command]
fn load_default_dxf(state: State<'_, AppState>) -> Result<ScenePayload, String> {
    let mut candidates = Vec::new();
    if let Ok(env_path) = std::env::var("PLANOVA_DEFAULT_DXF") {
        if !env_path.trim().is_empty() {
            candidates.push(PathBuf::from(env_path));
        }
    }
    if let Some(root) = find_dev_workspace_root() {
        candidates.push(root.join("施工图 修改版_导出_t3.dxf"));
        if let Ok(entries) = std::fs::read_dir(&root) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) == Some("dxf") {
                    candidates.push(p);
                }
            }
        }
    }
    let target = candidates
        .into_iter()
        .find(|p| p.exists())
        .ok_or_else(|| "请点击左上角「导入 DXF」选择施工图纸".to_string())?;

    import_dxf_internal(&target, &state)
}

#[tauri::command]
fn load_sample_apartment(state: State<'_, AppState>) -> Result<ScenePayload, String> {
    let (doc, underlay, legends) = build_sample_apartment();
    let report = ImportReport {
        source_file: "内置体验样板房（现代两室一厅）".to_string(),
        acad_version: Some("Sample-v1".to_string()),
        detected_encoding: "UTF-8".to_string(),
        unit_scale_to_meters: 1.0,
        apartment_bbox_m: [-4.8, -3.4, 4.8, 3.4],
        layers: Vec::new(),
        wall_count: doc.walls.len(),
        opening_count: doc.openings.len(),
        furniture_count: doc.furniture.len(),
        warnings: Vec::new(),
    };
    *state.store.lock().unwrap() = DocumentStore::new(doc);
    *state.last_report.lock().unwrap() = Some(report);
    *state.cad_underlay.lock().unwrap() = underlay;
    *state.legends.lock().unwrap() = legends;
    Ok(build_payload(&state))
}

fn build_sample_apartment() -> (InteriorDocument, CadUnderlay, Vec<CadLegend>) {
    let ceiling_h = 2.85;
    let make_wall = |id: &str,
                     x0: f64,
                     y0: f64,
                     x1: f64,
                     y1: f64,
                     thick: f64,
                     structural: bool| Wall {
        id: id.to_string(),
        start: Point2::new(x0, y0),
        end: Point2::new(x1, y1),
        thickness_m: thick,
        height_m: ceiling_h,
        base_z_m: 0.0,
        footprint: None,
        holes: Vec::new(),
        role: if structural {
            WallRole::StructuralColumn
        } else {
            WallRole::Wall
        },
        is_structural: structural,
        layer: if structural { "WALL_EXT" } else { "WALL_INT" }.to_string(),
        material_key: "wall_latex_pearl_white".to_string(),
    };

    let walls = vec![
        // Exterior perimeter
        make_wall("W-001", -4.8, -3.4, 4.8, -3.4, 0.24, true), // South
        make_wall("W-002", 4.8, -3.4, 4.8, 3.4, 0.24, true),   // East
        make_wall("W-003", 4.8, 3.4, -4.8, 3.4, 0.24, true),   // North
        make_wall("W-004", -4.8, 3.4, -4.8, -3.4, 0.24, true), // West
        // Bedroom / Living divider
        make_wall("W-005", -0.6, -3.4, -0.6, 1.2, 0.16, false),
        make_wall("W-006", -0.6, 1.2, -0.6, 3.4, 0.16, false),
        // Bathroom partition in NW corner
        make_wall("W-007", -4.8, 1.2, -0.6, 1.2, 0.14, false),
        // Kitchen peninsula wall in NE
        make_wall("W-008", 2.0, 1.6, 4.8, 1.6, 0.14, false),
    ];

    let openings = vec![
        // Living room panoramic south window
        Opening {
            id: "O-001".to_string(),
            kind: OpeningKind::Window,
            center: Point2::new(2.1, -3.4),
            width_m: 2.8,
            depth_m: 0.24,
            sill_height_m: 0.55,
            height_m: 1.85,
            yaw_deg: 0.0,
            jamb_start: Some(Point2::new(0.7, -3.4)),
            jamb_end: Some(Point2::new(3.5, -3.4)),
            swing_dir: None,
            source_block: Some("SAMPLE_WIN".to_string()),
            layer: "WINDOW".to_string(),
        },
        // Bedroom south window
        Opening {
            id: "O-002".to_string(),
            kind: OpeningKind::Window,
            center: Point2::new(-2.7, -3.4),
            width_m: 2.0,
            depth_m: 0.24,
            sill_height_m: 0.75,
            height_m: 1.65,
            yaw_deg: 0.0,
            jamb_start: Some(Point2::new(-3.7, -3.4)),
            jamb_end: Some(Point2::new(-1.7, -3.4)),
            swing_dir: None,
            source_block: Some("SAMPLE_WIN".to_string()),
            layer: "WINDOW".to_string(),
        },
        // East balcony sliding glass door
        Opening {
            id: "O-003".to_string(),
            kind: OpeningKind::SlidingDoor,
            center: Point2::new(4.8, -0.8),
            width_m: 0.24,
            depth_m: 2.2,
            sill_height_m: 0.04,
            height_m: 2.35,
            yaw_deg: 90.0,
            jamb_start: Some(Point2::new(4.8, -1.9)),
            jamb_end: Some(Point2::new(4.8, 0.3)),
            swing_dir: None,
            source_block: Some("SAMPLE_SLIDE".to_string()),
            layer: "DOOR".to_string(),
        },
        // Main entry door on north wall
        Opening {
            id: "O-004".to_string(),
            kind: OpeningKind::EntryDoor,
            center: Point2::new(0.6, 3.4),
            width_m: 0.98,
            depth_m: 0.24,
            sill_height_m: 0.0,
            height_m: 2.15,
            yaw_deg: 0.0,
            jamb_start: Some(Point2::new(0.11, 3.4)),
            jamb_end: Some(Point2::new(1.09, 3.4)),
            swing_dir: Some([0.0, -1.0]),
            source_block: Some("SAMPLE_DOOR".to_string()),
            layer: "DOOR".to_string(),
        },
        // Bedroom swing door
        Opening {
            id: "O-005".to_string(),
            kind: OpeningKind::Door,
            center: Point2::new(-0.6, 0.3),
            width_m: 0.16,
            depth_m: 0.88,
            sill_height_m: 0.0,
            height_m: 2.10,
            yaw_deg: 90.0,
            jamb_start: Some(Point2::new(-0.6, -0.14)),
            jamb_end: Some(Point2::new(-0.6, 0.74)),
            swing_dir: Some([-1.0, 0.0]),
            source_block: Some("SAMPLE_DOOR".to_string()),
            layer: "DOOR".to_string(),
        },
        // Bathroom door
        Opening {
            id: "O-006".to_string(),
            kind: OpeningKind::Door,
            center: Point2::new(-1.5, 1.2),
            width_m: 0.80,
            depth_m: 0.14,
            sill_height_m: 0.0,
            height_m: 2.05,
            yaw_deg: 0.0,
            jamb_start: Some(Point2::new(-1.9, 1.2)),
            jamb_end: Some(Point2::new(-1.1, 1.2)),
            swing_dir: Some([0.0, 1.0]),
            source_block: Some("SAMPLE_DOOR".to_string()),
            layer: "DOOR".to_string(),
        },
    ];

    let furniture = vec![
        FurnitureProxy {
            id: "F-001".to_string(),
            label: "客厅三人布艺沙发".to_string(),
            kind: FurnitureKind::Sofa,
            center: Point2::new(0.45, -1.1),
            size_m: [0.95, 2.55, 0.82],
            yaw_deg: 90.0,
            room_id: Some("living".to_string()),
            source_block: Some("SOFA_3S".to_string()),
            material_hint: "sofa_boucle_cream".to_string(),
        },
        FurnitureProxy {
            id: "F-002".to_string(),
            label: "客厅地毯".to_string(),
            kind: FurnitureKind::Rug,
            center: Point2::new(1.85, -1.1),
            size_m: [2.4, 3.0, 0.02],
            yaw_deg: 0.0,
            room_id: Some("living".to_string()),
            source_block: Some("RUG".to_string()),
            material_hint: "furn_rug".to_string(),
        },
        FurnitureProxy {
            id: "F-003".to_string(),
            label: "客厅茶几".to_string(),
            kind: FurnitureKind::CoffeeTable,
            center: Point2::new(1.85, -1.1),
            size_m: [0.70, 1.30, 0.40],
            yaw_deg: 90.0,
            room_id: Some("living".to_string()),
            source_block: Some("COFFEE_TABLE".to_string()),
            material_hint: "furn_table".to_string(),
        },
        FurnitureProxy {
            id: "F-004".to_string(),
            label: "悬浮电视柜".to_string(),
            kind: FurnitureKind::TvCabinet,
            center: Point2::new(3.55, -1.1),
            size_m: [0.42, 2.30, 0.45],
            yaw_deg: 90.0,
            room_id: Some("living".to_string()),
            source_block: Some("TV_CAB".to_string()),
            material_hint: "cabinet_matte_skin_beige".to_string(),
        },
        FurnitureProxy {
            id: "F-005".to_string(),
            label: "原木四人餐桌".to_string(),
            kind: FurnitureKind::DiningTable,
            center: Point2::new(0.95, 1.65),
            size_m: [1.50, 0.85, 0.75],
            yaw_deg: 0.0,
            room_id: Some("dining".to_string()),
            source_block: Some("DINING".to_string()),
            material_hint: "furn_table".to_string(),
        },
        FurnitureProxy {
            id: "F-006".to_string(),
            label: "开放式厨房橱柜".to_string(),
            kind: FurnitureKind::KitchenCounter,
            center: Point2::new(3.4, 2.85),
            size_m: [2.45, 0.65, 0.86],
            yaw_deg: 0.0,
            room_id: Some("kitchen".to_string()),
            source_block: Some("KITCHEN".to_string()),
            material_hint: "cabinet_matte_skin_beige".to_string(),
        },
        FurnitureProxy {
            id: "F-007".to_string(),
            label: "主卧双人床".to_string(),
            kind: FurnitureKind::BedDouble,
            center: Point2::new(-3.25, -1.25),
            size_m: [2.10, 1.80, 0.96],
            yaw_deg: 90.0,
            room_id: Some("bedroom".to_string()),
            source_block: Some("BED_2P".to_string()),
            material_hint: "furn_bed".to_string(),
        },
        FurnitureProxy {
            id: "F-008".to_string(),
            label: "主卧通顶衣柜".to_string(),
            kind: FurnitureKind::Wardrobe,
            center: Point2::new(-2.75, 0.78),
            size_m: [2.60, 0.60, 2.65],
            yaw_deg: 0.0,
            room_id: Some("bedroom".to_string()),
            source_block: Some("WARDROBE".to_string()),
            material_hint: "cabinet_matte_skin_beige".to_string(),
        },
        FurnitureProxy {
            id: "F-009".to_string(),
            label: "卫生间洗手台".to_string(),
            kind: FurnitureKind::Vanity,
            center: Point2::new(-2.5, 2.9),
            size_m: [1.10, 0.52, 0.85],
            yaw_deg: 0.0,
            room_id: Some("bath".to_string()),
            source_block: Some("VANITY".to_string()),
            material_hint: "furn_bath".to_string(),
        },
        FurnitureProxy {
            id: "F-010".to_string(),
            label: "步入式淋浴间".to_string(),
            kind: FurnitureKind::Shower,
            center: Point2::new(-4.1, 2.3),
            size_m: [1.0, 1.2, 2.1],
            yaw_deg: 0.0,
            room_id: Some("bath".to_string()),
            source_block: Some("SHOWER".to_string()),
            material_hint: "furn_bath".to_string(),
        },
    ];

    let mut underlay = CadUnderlay::default();
    for w in &walls {
        underlay.wall_lines.extend_from_slice(&[
            w.start.x as f32,
            w.start.y as f32,
            w.end.x as f32,
            w.end.y as f32,
        ]);
        underlay
            .snap_points
            .extend_from_slice(&[w.start.x as f32, w.start.y as f32, w.end.x as f32, w.end.y as f32]);
    }
    for o in &openings {
        if let (Some(a), Some(b)) = (o.jamb_start, o.jamb_end) {
            underlay
                .opening_lines
                .extend_from_slice(&[a.x as f32, a.y as f32, b.x as f32, b.y as f32]);
        }
    }

    let legends = vec![
        CadLegend {
            id: "L-01".to_string(),
            block_name: "SOFA_3S".to_string(),
            layer: "FURN".to_string(),
            category: "furniture".to_string(),
            suggested_label: "客厅三人沙发".to_string(),
            count: 1,
            size_m: [2.55, 0.95],
            instance_centers: vec![[0.45, -1.1]],
            preview_lines: vec![
                10.0, 15.0, 90.0, 15.0, 90.0, 15.0, 90.0, 55.0, 90.0, 55.0, 10.0, 55.0, 10.0,
                55.0, 10.0, 15.0, 10.0, 26.0, 90.0, 26.0,
            ],
            preview_viewbox: [100.0, 70.0],
        },
        CadLegend {
            id: "L-02".to_string(),
            block_name: "BED_2P".to_string(),
            layer: "FURN".to_string(),
            category: "furniture".to_string(),
            suggested_label: "主卧双人床".to_string(),
            count: 1,
            size_m: [1.80, 2.10],
            instance_centers: vec![[-3.25, -1.25]],
            preview_lines: vec![
                15.0, 10.0, 85.0, 10.0, 85.0, 10.0, 85.0, 90.0, 85.0, 90.0, 15.0, 90.0, 15.0,
                90.0, 15.0, 10.0, 22.0, 18.0, 46.0, 18.0, 54.0, 18.0, 78.0, 18.0,
            ],
            preview_viewbox: [100.0, 100.0],
        },
        CadLegend {
            id: "L-03".to_string(),
            block_name: "SAMPLE_WIN".to_string(),
            layer: "WINDOW".to_string(),
            category: "window".to_string(),
            suggested_label: "全景采光窗".to_string(),
            count: 2,
            size_m: [2.80, 0.24],
            instance_centers: vec![[2.1, -3.4], [-2.7, -3.4]],
            preview_lines: vec![
                8.0, 20.0, 92.0, 20.0, 8.0, 32.0, 92.0, 32.0, 8.0, 26.0, 92.0, 26.0, 8.0, 20.0,
                8.0, 32.0, 92.0, 20.0, 92.0, 32.0,
            ],
            preview_viewbox: [100.0, 52.0],
        },
        CadLegend {
            id: "L-04".to_string(),
            block_name: "SAMPLE_DOOR".to_string(),
            layer: "DOOR".to_string(),
            category: "door".to_string(),
            suggested_label: "标准平开门".to_string(),
            count: 3,
            size_m: [0.90, 0.90],
            instance_centers: vec![[-0.6, 0.3], [0.6, 3.4], [-1.5, 1.2]],
            preview_lines: vec![
                20.0, 80.0, 20.0, 20.0, 20.0, 20.0, 55.0, 28.0, 55.0, 28.0, 76.0, 52.0, 76.0,
                52.0, 80.0, 80.0,
            ],
            preview_viewbox: [100.0, 100.0],
        },
    ];

    let doc = InteriorDocument {
        meta: ProjectMeta {
            name: "现代样板房（一室一厅）".to_string(),
            default_ceiling_height_m: ceiling_h,
            north_angle_deg: 0.0,
            origin_offset_m: [0.0, 0.0],
        },
        rooms: Vec::new(),
        walls,
        openings,
        furniture,
        floor_footprint: vec![vec![
            Point2::new(-4.92, -3.52),
            Point2::new(4.92, -3.52),
            Point2::new(4.92, 3.52),
            Point2::new(-4.92, 3.52),
        ]],
        cameras: Vec::new(),
        sun: SunState {
            azimuth_deg: 158.0,
            altitude_deg: 28.0,
            color_temp_k: 5200.0,
        },
    };

    (doc, underlay, legends)
}

#[tauri::command]
fn import_dxf(path: String, state: State<'_, AppState>) -> Result<ScenePayload, String> {
    let candidate = PathBuf::from(&path);
    let ext = candidate
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    if !matches!(ext.as_deref(), Some("dxf") | Some("dwg")) {
        return Err("仅支持导入 .dxf 或 .dwg 图纸文件".to_string());
    }
    if !candidate.is_file() {
        return Err("指定的图纸文件不存在或不是常规文件".to_string());
    }
    import_dxf_internal(&candidate, &state)
}

fn import_dxf_internal(path: &PathBuf, state: &State<'_, AppState>) -> Result<ScenePayload, String> {
    let output = import_dxf_interior(path).map_err(|e| format!("解析 DXF 失败: {e:#}"))?;
    *state.store.lock().unwrap() = DocumentStore::new(output.document);
    *state.last_report.lock().unwrap() = Some(output.report);
    *state.cad_underlay.lock().unwrap() = output.underlay;
    *state.legends.lock().unwrap() = output.legends;
    Ok(build_payload(state))
}

#[tauri::command]
fn set_ceiling_height(height_m: f64, state: State<'_, AppState>) -> Result<ScenePayload, String> {
    {
        let mut store = state.store.lock().unwrap();
        let tx = Transaction {
            label: format!("调整层高至 {:.2}m", height_m),
            commands: vec![Command::SetGlobalCeilingHeight { height_m }],
        };
        store.commit(&tx).map_err(|e| e.to_string())?;
    }
    Ok(build_payload(&state))
}

#[tauri::command]
fn add_wall(args: AddWallArgs, state: State<'_, AppState>) -> Result<ScenePayload, String> {
    {
        let mut store = state.store.lock().unwrap();
        let tx = Transaction {
            label: "补画墙体".to_string(),
            commands: vec![Command::AddWall {
                start: Point2::new(args.start_x, args.start_y),
                end: Point2::new(args.end_x, args.end_y),
                thickness_m: args.thickness_m,
            }],
        };
        store.commit(&tx).map_err(|e| e.to_string())?;
    }
    Ok(build_payload(&state))
}

#[tauri::command]
fn delete_element(element_id: String, state: State<'_, AppState>) -> Result<ScenePayload, String> {
    {
        let mut store = state.store.lock().unwrap();
        let cmd = if element_id.starts_with("W-") {
            Command::DeleteWall {
                wall_id: element_id.clone(),
            }
        } else if element_id.starts_with("O-") {
            Command::DeleteOpening {
                opening_id: element_id.clone(),
            }
        } else {
            return Err(format!("暂不支持删除构件: {}", element_id));
        };
        let tx = Transaction {
            label: format!("删除 {}", element_id),
            commands: vec![cmd],
        };
        store.commit(&tx).map_err(|e| e.to_string())?;
    }
    Ok(build_payload(&state))
}

#[tauri::command]
fn add_opening(args: AddOpeningArgs, state: State<'_, AppState>) -> Result<ScenePayload, String> {
    {
        let mut store = state.store.lock().unwrap();
        let tx = Transaction {
            label: format!("补画 {:?}", args.kind),
            commands: vec![Command::AddOpening {
                kind: args.kind,
                start: Point2::new(args.start_x, args.start_y),
                end: Point2::new(args.end_x, args.end_y),
                sill_height_m: args.sill_height_m,
                height_m: args.height_m,
            }],
        };
        store.commit(&tx).map_err(|e| e.to_string())?;
    }
    Ok(build_payload(&state))
}

#[tauri::command]
fn undo_edit(state: State<'_, AppState>) -> Result<ScenePayload, String> {
    state.store.lock().unwrap().undo();
    Ok(build_payload(&state))
}

#[tauri::command]
fn redo_edit(state: State<'_, AppState>) -> Result<ScenePayload, String> {
    state.store.lock().unwrap().redo();
    Ok(build_payload(&state))
}

fn validate_safe_tag(tag: &str) -> Result<&str, String> {
    let trimmed = tag.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return Err("导出目录标识不能为空且长度不能超过 128 字符".to_string());
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err("导出目录标识仅允许使用字母、数字、下划线和连字符".to_string());
    }
    Ok(trimmed)
}

fn validate_safe_pass_filename(filename: &str) -> Result<&str, String> {
    let path = std::path::Path::new(filename);
    let mut components = path.components();
    match (components.next(), components.next()) {
        (Some(std::path::Component::Normal(_)), None) => {}
        _ => return Err(format!("非法导出文件名: {filename}")),
    }
    if filename.is_empty()
        || filename.len() > 128
        || filename.starts_with('.')
        || !filename
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        return Err(format!("导出文件名包含非法字符: {filename}"));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    if !matches!(ext.as_deref(), Some("png") | Some("jpg") | Some("jpeg") | Some("webp")) {
        return Err(format!("不支持的导出通道文件类型: {filename}"));
    }
    Ok(filename)
}

#[tauri::command]
fn save_passes(app: tauri::AppHandle, args: SavePassesArgs) -> Result<SavePassesResult, String> {
    let safe_tag = validate_safe_tag(&args.tag)?;
    let passes_root = resolve_exports_root(&app).join("passes");
    std::fs::create_dir_all(&passes_root).map_err(|e| format!("创建导出根目录失败: {e}"))?;
    let canonical_passes_root = passes_root
        .canonicalize()
        .map_err(|e| format!("解析导出根目录失败: {e}"))?;

    let out_dir = canonical_passes_root.join(safe_tag);
    std::fs::create_dir_all(&out_dir).map_err(|e| format!("创建导出目录失败: {e}"))?;
    let canonical_out_dir = out_dir
        .canonicalize()
        .map_err(|e| format!("解析导出目录失败: {e}"))?;
    if !canonical_out_dir.starts_with(&canonical_passes_root) {
        return Err("导出路径越界，已拒绝写入".to_string());
    }

    let mut files = Vec::new();
    for p in &args.passes {
        let safe_name = validate_safe_pass_filename(&p.filename)?;
        let fp = canonical_out_dir.join(safe_name);
        std::fs::write(&fp, &p.bytes).map_err(|e| format!("写入 {} 失败: {e}", safe_name))?;
        files.push(fp.display().to_string());
    }

    let prompt = assemble_interior_prompt(&PromptInput {
        room_name: args.room_name,
        style_preset: args.style_preset,
        user_prompt: args.user_prompt,
        material_prompts: vec![],
        camera: args.camera,
        sun: args.sun,
    });
    let prompt_path = canonical_out_dir.join("prompt.txt");
    std::fs::write(&prompt_path, &prompt).map_err(|e| format!("写入 prompt.txt 失败: {e}"))?;
    files.push(prompt_path.display().to_string());

    Ok(SavePassesResult {
        output_dir: canonical_out_dir.display().to_string(),
        prompt,
        files,
    })
}

#[tauri::command]
fn bob_status() -> BobStatus {
    let root = find_dev_workspace_root();
    detect_bob(root.as_deref())
}

#[tauri::command]
fn bob_presets() -> Vec<BobPresetTemplate> {
    builtin_presets()
}

#[tauri::command]
async fn bob_eval_model(args: BobEvalRequest) -> Result<BobEvalPayload, String> {
    let root = find_dev_workspace_root();
    let res = tauri::async_runtime::spawn_blocking(move || eval_bob_script(&args, root.as_deref()))
        .await
        .map_err(|e| format!("Bob 执行任务异常: {e}"))?
        .map_err(|e| format!("{e:#}"))?;

    Ok(BobEvalPayload {
        ok: res.ok,
        elapsed_ms: res.elapsed_ms,
        error: res.error,
        parts: res.parts,
        warnings: res.warnings,
        log: res.log,
        render_stats: res.render_stats,
        glb_base64: res.glb_bytes.as_deref().map(encode_base64),
        preview_data_url: res
            .preview_png_bytes
            .as_deref()
            .map(|b| format!("data:image/png;base64,{}", encode_base64(b))),
    })
}

#[tauri::command]
async fn bob_render_scene(
    app: tauri::AppHandle,
    args: BobSceneRenderArgs,
    state: State<'_, AppState>,
) -> Result<BobSceneRenderPayload, String> {
    let doc = state.store.lock().unwrap().document().clone();
    let root = find_dev_workspace_root();
    let exports_root = resolve_exports_root(&app);
    let safe_tag = match args.save_tag.as_deref() {
        Some(t) if !t.trim().is_empty() => Some(validate_safe_tag(t)?.to_string()),
        _ => None,
    };
    let request = args.request;

    let res = tauri::async_runtime::spawn_blocking(move || {
        let meshes = build_document_meshes(&doc);
        render_scene_with_bob(&request, &meshes, root.as_deref())
    })
    .await
    .map_err(|e| format!("Bob 渲染任务异常: {e}"))?
    .map_err(|e| format!("{e:#}"))?;

    let mut saved_path = None;
    if let Some(tag) = safe_tag {
        let renders_root = exports_root.join("renders");
        std::fs::create_dir_all(&renders_root)
            .map_err(|e| format!("创建渲染根目录失败: {e}"))?;
        let canonical_root = renders_root
            .canonicalize()
            .map_err(|e| format!("解析渲染根目录失败: {e}"))?;
        let out_dir = canonical_root.join(&tag);
        std::fs::create_dir_all(&out_dir).map_err(|e| format!("创建渲染目录失败: {e}"))?;
        let canonical_out = out_dir
            .canonicalize()
            .map_err(|e| format!("解析渲染目录失败: {e}"))?;
        if !canonical_out.starts_with(&canonical_root) {
            return Err("渲染保存路径越界，已拒绝写入".to_string());
        }
        let png_path = canonical_out.join("bob_render.png");
        std::fs::write(&png_path, &res.png_bytes)
            .map_err(|e| format!("写入渲染图失败: {e}"))?;
        let _ = std::fs::write(canonical_out.join("scene.pipe"), &res.pipe_script);
        saved_path = Some(png_path.display().to_string());
    }

    Ok(BobSceneRenderPayload {
        image_data_url: format!("data:image/png;base64,{}", encode_base64(&res.png_bytes)),
        elapsed_ms: res.elapsed_ms,
        render_stats: res.render_stats,
        pipe_script: res.pipe_script,
        warnings: res.warnings,
        saved_path,
    })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState {
            store: Mutex::new(DocumentStore::new(InteriorDocument::default())),
            last_report: Mutex::new(None),
            cad_underlay: Mutex::new(CadUnderlay::default()),
            legends: Mutex::new(Vec::new()),
        })
        .invoke_handler(tauri::generate_handler![
            load_default_dxf,
            load_sample_apartment,
            import_dxf,
            set_ceiling_height,
            add_wall,
            add_opening,
            delete_element,
            undo_edit,
            redo_edit,
            save_passes,
            bob_status,
            bob_presets,
            bob_eval_model,
            bob_render_scene,
        ])
        .run(tauri::generate_context!())
        .expect("启动 Planova Studio 失败");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_path_traversal_tags() {
        assert!(validate_safe_tag("shot-2026-12-23T00-33-25").is_ok());
        assert!(validate_safe_tag("verify_living").is_ok());
        assert!(validate_safe_tag("").is_err());
        assert!(validate_safe_tag("..").is_err());
        assert!(validate_safe_tag("../escape").is_err());
        assert!(validate_safe_tag("/etc/passwd").is_err());
        assert!(validate_safe_tag("a/b").is_err());
        assert!(validate_safe_tag("a\\b").is_err());
    }

    #[test]
    fn rejects_unsafe_pass_filenames() {
        assert!(validate_safe_pass_filename("clay.png").is_ok());
        assert!(validate_safe_pass_filename("depth_01.webp").is_ok());
        assert!(validate_safe_pass_filename("../evil.png").is_err());
        assert!(validate_safe_pass_filename("/tmp/evil.png").is_err());
        assert!(validate_safe_pass_filename("sub/clay.png").is_err());
        assert!(validate_safe_pass_filename(".hidden.png").is_err());
        assert!(validate_safe_pass_filename("shell.sh").is_err());
    }

    #[test]
    fn sample_apartment_builds_valid_meshes() {
        let (doc, underlay, legends) = build_sample_apartment();
        assert!(doc.walls.len() >= 8);
        assert!(doc.openings.len() >= 6);
        assert!(doc.furniture.len() >= 10);
        assert!(!underlay.wall_lines.is_empty());
        assert!(!legends.is_empty());
        let meshes = build_document_meshes(&doc);
        assert!(meshes.len() >= 15);
    }
}
