use serde::{Deserialize, Serialize};

/// 坐标系约定（全项目单一事实来源）：
/// - Rust 内核：Z 向上、右手坐标系、单位：米（m）
/// - Three.js / glTF：Y 向上、右手坐标系、单位：米（前端根节点绕 X 轴旋转 -90°）
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Point2 {
    pub x: f64,
    pub y: f64,
}

impl Point2 {
    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn dist(self, other: Self) -> f64 {
        ((self.x - other.x).powi(2) + (self.y - other.y).powi(2)).sqrt()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Segment2 {
    pub start: Point2,
    pub end: Point2,
}

impl Segment2 {
    pub fn length(self) -> f64 {
        self.start.dist(self.end)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerRole {
    Wall,
    Door,
    Window,
    BayWindow,
    Curtain,
    Column,
    Furniture,
    Annotation,
    Utility,
    Ignore,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoomKind {
    LivingRoom,
    DiningRoom,
    Bedroom,
    Kitchen,
    Bathroom,
    Balcony,
    Hallway,
    Study,
    Storage,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpeningKind {
    Door,
    SlidingDoor,
    EntryDoor,
    Window,
    BayWindow,
    PassThrough,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FurnitureKind {
    Sofa,
    LShapedSofa,
    CoffeeTable,
    TvCabinet,
    BedDouble,
    BedSingle,
    Nightstand,
    Wardrobe,
    DiningTable,
    Desk,
    KitchenCounter,
    Fridge,
    Toilet,
    Vanity,
    Shower,
    Curtain,
    Rug,
    BayWindowBench,
    GenericBox,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectMeta {
    pub name: String,
    pub default_ceiling_height_m: f64,
    pub north_angle_deg: f64,
    /// 导入时为了居中扣除的原始 CAD 偏移量（米）
    pub origin_offset_m: [f64; 2],
}

impl Default for ProjectMeta {
    fn default() -> Self {
        Self {
            name: "未命名住宅项目".to_string(),
            default_ceiling_height_m: 2.85,
            north_angle_deg: 0.0,
            origin_offset_m: [0.0, 0.0],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WallRole {
    /// 普通隔墙 / 砌体墙
    #[default]
    Wall,
    /// 承重剪力墙 / 构造柱（CAD SOLID 实心填充，不可拆除）
    StructuralColumn,
    /// 顶面结构梁（CAD 虚线双线，下挂于顶板下方）
    Beam,
    /// 门窗过梁（门窗洞口上方，与两侧实墙同厚齐平）
    Lintel,
    /// 烟道 / 包立管（全高实心封闭竖井）
    Flue,
    /// 飘窗底座实心台板（0.00 ~ 0.50m）
    BayWindowSill,
    /// 飘窗上方降板 / 反梁顶板（2.25m ~ 层高）
    BayWindowSoffit,
    /// 室外空调板（悬挑机位底板 / 矮反坎）
    AcLedge,
    /// 普通窗台下墙（0.00 ~ 0.85m）
    WindowSill,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Wall {
    pub id: String,
    pub start: Point2,
    pub end: Point2,
    pub thickness_m: f64,
    pub height_m: f64,
    #[serde(default)]
    pub base_z_m: f64,
    /// 若存在，表示由平面图拓扑精确提取的二维闭合墙体截面外轮廓（零重叠、无拐角错台）
    #[serde(default)]
    pub footprint: Option<Vec<Point2>>,
    /// 墙体截面内部洞口环（如闭合外墙环围出的室内空腔，供 earcutr 精准挖空）
    #[serde(default)]
    pub holes: Vec<Vec<Point2>>,
    #[serde(default)]
    pub role: WallRole,
    pub is_structural: bool,
    pub layer: String,
    pub material_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Opening {
    pub id: String,
    pub kind: OpeningKind,
    pub center: Point2,
    pub width_m: f64,
    pub depth_m: f64,
    pub sill_height_m: f64,
    pub height_m: f64,
    pub yaw_deg: f64,
    /// 精确门洞墙体中心线起止点（铰链端 -> 锁舌端）
    #[serde(default)]
    pub jamb_start: Option<Point2>,
    #[serde(default)]
    pub jamb_end: Option<Point2>,
    /// 门扇开启方向单位向量（指向室内开启侧，垂直于门洞）
    #[serde(default)]
    pub swing_dir: Option<[f64; 2]>,
    pub source_block: Option<String>,
    pub layer: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FurnitureProxy {
    pub id: String,
    pub label: String,
    pub kind: FurnitureKind,
    pub center: Point2,
    /// [宽 W, 深 D, 高 H]（米）
    pub size_m: [f64; 3],
    pub yaw_deg: f64,
    pub room_id: Option<String>,
    pub source_block: Option<String>,
    pub material_hint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Room {
    pub id: String,
    pub name: String,
    pub kind: RoomKind,
    pub polygon: Vec<Point2>,
    pub floor_material: String,
    pub ceiling_height_m: f64,
    pub baseboard_height_m: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CameraPreset {
    pub id: String,
    pub name: String,
    pub position: [f64; 3],
    pub target: [f64; 3],
    /// 物理焦距（mm，基于 36mm 全画幅等效）
    pub focal_length_mm: f64,
    pub sensor_width_mm: f64,
    pub shift_x: f64,
    pub shift_y: f64,
    pub two_point_perspective: bool,
    pub aspect_ratio: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SunState {
    pub azimuth_deg: f64,
    pub altitude_deg: f64,
    pub color_temp_k: f64,
}

impl Default for SunState {
    fn default() -> Self {
        Self {
            azimuth_deg: 215.0,
            altitude_deg: 32.0,
            color_temp_k: 5200.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InteriorDocument {
    pub meta: ProjectMeta,
    pub rooms: Vec<Room>,
    pub walls: Vec<Wall>,
    pub openings: Vec<Opening>,
    pub furniture: Vec<FurnitureProxy>,
    /// 精确户型室内地板/顶板外轮廓多边形（自动贴合阶梯/L形户型，排除室外空调位，避免矩形地板悬空探出室外）
    #[serde(default)]
    pub floor_footprint: Vec<Vec<Point2>>,
    pub cameras: Vec<CameraPreset>,
    pub sun: SunState,
}

impl Default for InteriorDocument {
    fn default() -> Self {
        Self {
            meta: ProjectMeta::default(),
            rooms: Vec::new(),
            walls: Vec::new(),
            openings: Vec::new(),
            furniture: Vec::new(),
            floor_footprint: Vec::new(),
            cameras: Vec::new(),
            sun: SunState::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayerSummary {
    pub name: String,
    pub suggested_role: LayerRole,
    pub entity_count: usize,
    pub segment_count: usize,
    pub insert_count: usize,
    pub text_count: usize,
    pub bbox_m: Option<[f64; 4]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CadLegend {
    pub id: String,
    pub block_name: String,
    pub layer: String,
    /// "door" | "window" | "furniture" | "fixture" | "other"
    pub category: String,
    pub suggested_label: String,
    pub count: usize,
    /// 首个实例的真实世界外包尺寸 [宽 W, 深 D]（米）
    pub size_m: [f64; 2],
    /// 所有实例在居中 CAD 坐标系中的中心坐标 [x, y]
    pub instance_centers: Vec<[f64; 2]>,
    /// 切割后的矢量图例线段 [x1, y1, x2, y2, ...]（SVG 坐标系，已归一化到 [0..vw, 0..vh]）
    pub preview_lines: Vec<f32>,
    pub preview_viewbox: [f32; 2],
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CadUnderlay {
    /// 扁平线段坐标 [x1, y1, x2, y2, ...]（CAD 居中米坐标，Z 向上坐标系）
    pub wall_lines: Vec<f32>,
    pub opening_lines: Vec<f32>,
    pub furniture_lines: Vec<f32>,
    pub other_lines: Vec<f32>,
    /// 关键吸附点 [x, y, ...]（墙体/门窗端点，供补画时精准捕捉）
    pub snap_points: Vec<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportReport {
    pub source_file: String,
    pub acad_version: Option<String>,
    pub detected_encoding: String,
    pub unit_scale_to_meters: f64,
    pub apartment_bbox_m: [f64; 4],
    pub layers: Vec<LayerSummary>,
    pub wall_count: usize,
    pub opening_count: usize,
    pub furniture_count: usize,
    pub warnings: Vec<String>,
}
