use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};
use arch_schema::{LayerRole, Point2, Segment2};
use serde::{Deserialize, Serialize};

use crate::classify_layer_name;

#[derive(Debug, Clone)]
pub struct DxfHeader {
    pub acad_version: Option<String>,
    pub codepage: Option<String>,
    pub insunits: i32,
}

impl Default for DxfHeader {
    fn default() -> Self {
        Self {
            acad_version: None,
            codepage: None,
            insunits: 4, // mm default for Chinese CAD drawings
        }
    }
}

impl DxfHeader {
    pub fn unit_scale_to_meters(&self) -> f64 {
        match self.insunits {
            1 => 0.0254, // inches
            2 => 0.3048, // feet
            4 => 0.001,  // mm
            5 => 0.01,   // cm
            6 => 1.0,    // m
            _ => 0.001,  // fallback to mm for interior T3 drawings
        }
    }
}

#[derive(Debug, Clone)]
pub enum RawEntityKind {
    Line {
        p1: [f64; 2],
        p2: [f64; 2],
    },
    LwPolyline {
        pts: Vec<[f64; 2]>,
        closed: bool,
    },
    Arc {
        center: [f64; 2],
        radius: f64,
        start_deg: f64,
        end_deg: f64,
        extrusion_z: f64,
    },
    Circle {
        center: [f64; 2],
        radius: f64,
    },
    Ellipse {
        center: [f64; 2],
        major: [f64; 2],
        ratio: f64,
        start_param: f64,
        end_param: f64,
        extrusion_z: f64,
    },
    Spline {
        pts: Vec<[f64; 2]>,
    },
    Insert {
        block_name: String,
        pos: [f64; 2],
        scale: [f64; 2],
        rot_deg: f64,
    },
    Text {
        pos: [f64; 2],
        content: String,
    },
    Hatch {
        pattern: String,
        loops: Vec<Vec<[f64; 2]>>,
    },
    Other(String),
}

#[derive(Debug, Clone)]
pub struct RawEntity {
    pub layer: String,
    pub ltype: String,
    pub kind: RawEntityKind,
}

#[derive(Debug, Clone)]
pub struct RawBlock {
    pub name: String,
    pub base: [f64; 2],
    pub entities: Vec<RawEntity>,
}

#[derive(Debug, Clone)]
pub struct ParsedDxf {
    pub encoding: String,
    pub header: DxfHeader,
    pub blocks: HashMap<String, RawBlock>,
    pub model_entities: Vec<RawEntity>,
    pub skipped_entities: usize,
    pub skipped_non_solid_hatches: usize,
}

/// Discovered sub-drawing / sheet candidate inside a (potentially large multi-sheet) CAD file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CadSheetCandidate {
    pub index: usize,
    /// World-space bounding box in meters: [min_x, min_y, max_x, max_y] (including safe margin).
    pub bbox_m: [f64; 4],
    pub width_m: f64,
    pub height_m: f64,
    pub entity_count: usize,
    pub insert_count: usize,
    pub room_text_count: usize,
    pub sample_labels: Vec<String>,
    pub score: f64,
}

#[derive(Debug, Clone)]
pub struct FlatSegment {
    pub layer: String,
    pub seg: Segment2,
    pub from_block: bool,
    pub is_dashed: bool,
}

#[derive(Debug, Clone)]
pub struct SolidHatchLoop {
    pub layer: String,
    pub pattern: String,
    pub pts: Vec<Point2>,
}

#[derive(Debug, Clone)]
pub struct FlatCircle {
    pub layer: String,
    pub center: Point2,
    pub radius: f64,
}

#[derive(Debug, Clone)]
pub struct FlatText {
    pub layer: String,
    pub pos: Point2,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct BlockArc {
    pub layer: String,
    pub center: Point2,
    pub radius: f64,
    pub p0: Point2,
    pub p1: Point2,
}

#[derive(Debug, Clone)]
pub struct TopInsertBBox {
    pub layer: String,
    pub block_name: String,
    pub inner_layers: Vec<String>,
    pub inner_arcs: Vec<BlockArc>,
    pub inner_segs: Vec<Segment2>,
    pub min: Point2,
    pub max: Point2,
    pub trimmed_min: Point2,
    pub trimmed_max: Point2,
    pub dense_center: Point2,
    pub rot_deg: f64,
    pub entity_count: usize,
}

#[derive(Debug, Clone)]
pub struct ClosedPoly {
    pub layer: String,
    pub min: Point2,
    pub max: Point2,
}

pub fn decode_dxf_bytes(bytes: &[u8]) -> (String, String) {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return ("utf-8".to_string(), s.to_string());
    }
    let (cow, _, _) = encoding_rs::GB18030.decode(bytes);
    ("gb18030".to_string(), cow.into_owned())
}

/// Zero-allocation streaming iterator of DXF `(group_code, value)` pairs directly over `str::Lines`.
struct DxfPairStream<'a> {
    lines: std::str::Lines<'a>,
    peeked: Option<(i32, &'a str)>,
}

impl<'a> DxfPairStream<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            lines: text.lines(),
            peeked: None,
        }
    }

    #[inline]
    fn read_next(&mut self) -> Option<(i32, &'a str)> {
        let code_line = self.lines.next()?;
        let val_line = self.lines.next()?;
        let code = code_line.trim().parse::<i32>().unwrap_or(-1);
        Some((code, val_line.trim()))
    }

    #[inline]
    fn next_pair(&mut self) -> Option<(i32, &'a str)> {
        if let Some(p) = self.peeked.take() {
            return Some(p);
        }
        self.read_next()
    }

    #[inline]
    fn peek_pair(&mut self) -> Option<(i32, &'a str)> {
        if self.peeked.is_none() {
            self.peeked = self.read_next();
        }
        self.peeked
    }

    /// Fast-forward past an entire irrelevant DXF section (TABLES, CLASSES, OBJECTS, ACDSDATA, THUMBNAILIMAGE)
    /// with zero heap allocations.
    #[inline]
    fn skip_until_endsec(&mut self) {
        while let Some((code, val)) = self.next_pair() {
            if code == 0 && val == "ENDSEC" {
                break;
            }
        }
    }

    /// Fast-forward past the current entity's group codes until the next `code == 0` record.
    #[inline]
    fn skip_current_entity(&mut self) {
        while let Some((code, _)) = self.peek_pair() {
            if code == 0 {
                break;
            }
            self.next_pair();
        }
    }
}

#[inline]
fn is_structural_hatch(layer: &str, pattern: &str) -> bool {
    pattern.eq_ignore_ascii_case("SOLID")
        || layer.contains("柱")
        || layer.contains("剪力")
        || layer.to_ascii_lowercase().contains("column")
}

#[inline]
fn is_noise_entity_type(etype: &str) -> bool {
    matches!(
        etype,
        "DIMENSION"
            | "LEADER"
            | "MULTILEADER"
            | "MLEADER"
            | "WIPEOUT"
            | "IMAGE"
            | "OLE2FRAME"
            | "POINT"
            | "ATTDEF"
            | "ATTRIB"
            | "VIEWPORT"
            | "3DFACE"
            | "RAY"
            | "XLINE"
            | "SEQEND"
            | "VERTEX"
            | "ACAD_PROXY_ENTITY"
            | "MULTILINE"
    )
}

fn locate_dwg2dxf() -> Option<PathBuf> {
    for cand in [
        "dwg2dxf",
        "/opt/homebrew/bin/dwg2dxf",
        "/usr/local/bin/dwg2dxf",
        "/usr/bin/dwg2dxf",
    ] {
        let p = PathBuf::from(cand);
        if cand.contains('/') {
            if p.is_file() {
                return Some(p);
            }
        } else if Command::new(cand)
            .arg("--version")
            .output()
            .is_ok()
        {
            return Some(p);
        }
    }
    None
}

/// Convert a binary `.dwg` file into raw DXF bytes via LibreDWG `dwg2dxf` (keeping native DXF version
/// so AC1021/UTF-8 Chinese layers and entities are preserved cleanly).
fn read_dwg_as_dxf_bytes(path: &Path) -> Result<Vec<u8>> {
    let bin = locate_dwg2dxf().ok_or_else(|| {
        anyhow::anyhow!(
            "直接导入 .dwg 需要本机安装 dwg2dxf (LibreDWG: `brew install libredwg`)，或在 CAD 中另存为 T3 .dxf 后导入"
        )
    })?;

    let canonical_input = path
        .canonicalize()
        .with_context(|| format!("无法解析 DWG 文件路径: {}", path.display()))?;

    let unique = format!(
        "planova_dwg_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    let tmp_dir = std::env::temp_dir().join(unique);
    std::fs::create_dir(&tmp_dir)
        .with_context(|| format!("创建临时转换目录失败: {}", tmp_dir.display()))?;
    let tmp_dxf = tmp_dir.join("converted.dxf");

    let output = Command::new(&bin)
        .arg("-y")
        .arg("-o")
        .arg(&tmp_dxf)
        .arg(&canonical_input)
        .output()
        .with_context(|| {
            let _ = std::fs::remove_dir_all(&tmp_dir);
            format!("调用 {} 转换 DWG 失败: {}", bin.display(), path.display())
        })?;

    let bytes = std::fs::read(&tmp_dxf).ok();
    let _ = std::fs::remove_dir_all(&tmp_dir);

    match bytes {
        Some(b) if !b.is_empty() => Ok(b),
        _ => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = String::from_utf8_lossy(&output.stdout);
            let detail = if !stderr.trim().is_empty() {
                stderr.trim()
            } else {
                stdout.trim()
            };
            bail!(
                "dwg2dxf 未能导出有效 DXF（可能是较新 DWG 版本或加密/天正自定义实体）：{} [{}]",
                path.display(),
                detail.lines().last().unwrap_or("unknown error")
            )
        }
    }
}

pub fn parse_dxf_file(path: &Path) -> Result<ParsedDxf> {
    let is_dwg = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("dwg"))
        .unwrap_or(false);
    let bytes = if is_dwg {
        read_dwg_as_dxf_bytes(path)?
    } else {
        std::fs::read(path).with_context(|| format!("读取 DXF 失败: {}", path.display()))?
    };
    Ok(parse_dxf_bytes(&bytes))
}

pub fn parse_dxf_bytes(bytes: &[u8]) -> ParsedDxf {
    let (encoding, text) = decode_dxf_bytes(bytes);
    let mut stream = DxfPairStream::new(&text);

    let mut header = DxfHeader::default();
    let mut blocks = HashMap::new();
    let mut model_entities = Vec::new();
    let mut skipped_entities = 0usize;
    let mut skipped_non_solid_hatches = 0usize;

    while let Some((code, val)) = stream.next_pair() {
        if code == 0 && val == "SECTION" {
            if let Some((ncode, sec_name)) = stream.next_pair() {
                if ncode == 2 {
                    match sec_name {
                        "HEADER" => header = parse_header_stream(&mut stream),
                        "BLOCKS" => {
                            blocks = parse_blocks_stream(
                                &mut stream,
                                &mut skipped_entities,
                                &mut skipped_non_solid_hatches,
                            )
                        }
                        "ENTITIES" => {
                            model_entities = parse_entities_stream(
                                &mut stream,
                                false,
                                &mut skipped_entities,
                                &mut skipped_non_solid_hatches,
                            )
                        }
                        _ => stream.skip_until_endsec(),
                    }
                } else {
                    stream.skip_until_endsec();
                }
            }
        }
    }

    ParsedDxf {
        encoding,
        header,
        blocks,
        model_entities,
        skipped_entities,
        skipped_non_solid_hatches,
    }
}

fn parse_header_stream(stream: &mut DxfPairStream<'_>) -> DxfHeader {
    let mut h = DxfHeader::default();
    let mut cur_var: Option<&str> = None;
    while let Some((code, val)) = stream.next_pair() {
        if code == 0 && val == "ENDSEC" {
            break;
        }
        if code == 9 {
            cur_var = Some(val);
        } else if let Some(var) = cur_var {
            match (var, code) {
                ("$ACADVER", 1) => h.acad_version = Some(val.to_string()),
                ("$DWGCODEPAGE", 3) => h.codepage = Some(val.to_string()),
                ("$INSUNITS", 70) => {
                    if let Ok(u) = val.parse::<i32>() {
                        h.insunits = u;
                    }
                }
                _ => {}
            }
        }
    }
    h
}

fn parse_blocks_stream(
    stream: &mut DxfPairStream<'_>,
    skipped_entities: &mut usize,
    skipped_non_solid_hatches: &mut usize,
) -> HashMap<String, RawBlock> {
    let mut map = HashMap::new();
    while let Some((code, val)) = stream.next_pair() {
        if code == 0 && val == "ENDSEC" {
            break;
        }
        if code == 0 && val == "BLOCK" {
            let mut name = String::new();
            let mut bx = 0.0;
            let mut by = 0.0;
            while let Some((c, v)) = stream.peek_pair() {
                if c == 0 {
                    break;
                }
                stream.next_pair();
                match c {
                    2 => name = v.to_string(),
                    10 => bx = v.parse().unwrap_or(0.0),
                    20 => by = v.parse().unwrap_or(0.0),
                    _ => {}
                }
            }
            let entities = parse_entities_stream(
                stream,
                true,
                skipped_entities,
                skipped_non_solid_hatches,
            );
            if !name.is_empty() {
                map.insert(
                    name.clone(),
                    RawBlock {
                        name,
                        base: [bx, by],
                        entities,
                    },
                );
            }
        }
    }
    map
}

fn parse_entities_stream(
    stream: &mut DxfPairStream<'_>,
    in_block: bool,
    skipped_entities: &mut usize,
    skipped_non_solid_hatches: &mut usize,
) -> Vec<RawEntity> {
    let mut result = Vec::new();
    while let Some((code, etype)) = stream.next_pair() {
        if code != 0 {
            continue;
        }
        if etype == "ENDSEC" || (in_block && etype == "ENDBLK") {
            break;
        }
        if is_noise_entity_type(etype) {
            *skipped_entities += 1;
            stream.skip_current_entity();
            continue;
        }
        // Inside BLOCK definitions, HATCH loops are never used by top-level structural hatch analysis.
        if in_block && etype == "HATCH" {
            *skipped_non_solid_hatches += 1;
            stream.skip_current_entity();
            continue;
        }

        let mut layer: &str = "0";
        let mut ltype: &str = "";

        let kind = match etype {
            "LINE" => {
                let (mut x1, mut y1, mut x2, mut y2) = (0.0, 0.0, 0.0, 0.0);
                while let Some((c, v)) = stream.peek_pair() {
                    if c == 0 {
                        break;
                    }
                    stream.next_pair();
                    match c {
                        8 => layer = v,
                        6 => ltype = v,
                        10 => x1 = v.parse().unwrap_or(0.0),
                        20 => y1 = v.parse().unwrap_or(0.0),
                        11 => x2 = v.parse().unwrap_or(0.0),
                        21 => y2 = v.parse().unwrap_or(0.0),
                        _ => {}
                    }
                }
                RawEntityKind::Line {
                    p1: [x1, y1],
                    p2: [x2, y2],
                }
            }
            "LWPOLYLINE" => {
                let mut pts: Vec<[f64; 2]> = Vec::new();
                let mut closed = false;
                while let Some((c, v)) = stream.peek_pair() {
                    if c == 0 {
                        break;
                    }
                    stream.next_pair();
                    match c {
                        8 => layer = v,
                        6 => ltype = v,
                        90 => {
                            if let Ok(cap) = v.parse::<usize>() {
                                pts.reserve(cap.min(4096));
                            }
                        }
                        10 => pts.push([v.parse().unwrap_or(0.0), 0.0]),
                        20 => {
                            if let Some(last) = pts.last_mut() {
                                last[1] = v.parse().unwrap_or(0.0);
                            }
                        }
                        70 => closed = (v.parse::<i32>().unwrap_or(0) & 1) != 0,
                        _ => {}
                    }
                }
                RawEntityKind::LwPolyline { pts, closed }
            }
            "ARC" => {
                let (mut cx, mut cy, mut r, mut a0, mut a1, mut ez) =
                    (0.0, 0.0, 0.0, 0.0, 360.0, 1.0);
                while let Some((c, v)) = stream.peek_pair() {
                    if c == 0 {
                        break;
                    }
                    stream.next_pair();
                    match c {
                        8 => layer = v,
                        6 => ltype = v,
                        10 => cx = v.parse().unwrap_or(0.0),
                        20 => cy = v.parse().unwrap_or(0.0),
                        40 => r = v.parse().unwrap_or(0.0),
                        50 => a0 = v.parse().unwrap_or(0.0),
                        51 => a1 = v.parse().unwrap_or(360.0),
                        230 => ez = v.parse().unwrap_or(1.0),
                        _ => {}
                    }
                }
                RawEntityKind::Arc {
                    center: [cx, cy],
                    radius: r,
                    start_deg: a0,
                    end_deg: a1,
                    extrusion_z: ez,
                }
            }
            "CIRCLE" => {
                let (mut cx, mut cy, mut r) = (0.0, 0.0, 0.0);
                while let Some((c, v)) = stream.peek_pair() {
                    if c == 0 {
                        break;
                    }
                    stream.next_pair();
                    match c {
                        8 => layer = v,
                        6 => ltype = v,
                        10 => cx = v.parse().unwrap_or(0.0),
                        20 => cy = v.parse().unwrap_or(0.0),
                        40 => r = v.parse().unwrap_or(0.0),
                        _ => {}
                    }
                }
                RawEntityKind::Circle {
                    center: [cx, cy],
                    radius: r,
                }
            }
            "ELLIPSE" => {
                let (mut cx, mut cy, mut mx, mut my, mut ratio, mut ez) =
                    (0.0, 0.0, 1.0, 0.0, 1.0, 1.0);
                let (mut p0, mut p1) = (0.0, std::f64::consts::TAU);
                while let Some((c, v)) = stream.peek_pair() {
                    if c == 0 {
                        break;
                    }
                    stream.next_pair();
                    match c {
                        8 => layer = v,
                        6 => ltype = v,
                        10 => cx = v.parse().unwrap_or(0.0),
                        20 => cy = v.parse().unwrap_or(0.0),
                        11 => mx = v.parse().unwrap_or(1.0),
                        21 => my = v.parse().unwrap_or(0.0),
                        40 => ratio = v.parse().unwrap_or(1.0),
                        41 => p0 = v.parse().unwrap_or(0.0),
                        42 => p1 = v.parse().unwrap_or(std::f64::consts::TAU),
                        230 => ez = v.parse().unwrap_or(1.0),
                        _ => {}
                    }
                }
                RawEntityKind::Ellipse {
                    center: [cx, cy],
                    major: [mx, my],
                    ratio,
                    start_param: p0,
                    end_param: p1,
                    extrusion_z: ez,
                }
            }
            "SPLINE" => {
                let mut pts: Vec<[f64; 2]> = Vec::new();
                while let Some((c, v)) = stream.peek_pair() {
                    if c == 0 {
                        break;
                    }
                    stream.next_pair();
                    match c {
                        8 => layer = v,
                        6 => ltype = v,
                        10 => pts.push([v.parse().unwrap_or(0.0), 0.0]),
                        20 => {
                            if let Some(last) = pts.last_mut() {
                                last[1] = v.parse().unwrap_or(0.0);
                            }
                        }
                        _ => {}
                    }
                }
                RawEntityKind::Spline { pts }
            }
            "INSERT" => {
                let mut bname = String::new();
                let (mut x, mut y, mut sx, mut sy, mut rot) = (0.0, 0.0, 1.0, 1.0, 0.0);
                while let Some((c, v)) = stream.peek_pair() {
                    if c == 0 {
                        break;
                    }
                    stream.next_pair();
                    match c {
                        8 => layer = v,
                        6 => ltype = v,
                        2 => bname = v.to_string(),
                        10 => x = v.parse().unwrap_or(0.0),
                        20 => y = v.parse().unwrap_or(0.0),
                        41 => sx = v.parse().unwrap_or(1.0),
                        42 => sy = v.parse().unwrap_or(1.0),
                        50 => rot = v.parse().unwrap_or(0.0),
                        _ => {}
                    }
                }
                RawEntityKind::Insert {
                    block_name: bname,
                    pos: [x, y],
                    scale: [sx, sy],
                    rot_deg: rot,
                }
            }
            "TEXT" | "MTEXT" => {
                let (mut x, mut y) = (0.0, 0.0);
                let mut content = String::new();
                while let Some((c, v)) = stream.peek_pair() {
                    if c == 0 {
                        break;
                    }
                    stream.next_pair();
                    match c {
                        8 => layer = v,
                        6 => ltype = v,
                        10 => x = v.parse().unwrap_or(0.0),
                        20 => y = v.parse().unwrap_or(0.0),
                        1 | 3 => content.push_str(v),
                        _ => {}
                    }
                }
                let cleaned = clean_mtext(&content);
                if cleaned.is_empty() {
                    continue;
                }
                RawEntityKind::Text {
                    pos: [x, y],
                    content: cleaned,
                }
            }
            "HATCH" => {
                let mut pattern = String::new();
                let mut loops: Vec<Vec<[f64; 2]>> = Vec::new();
                let mut cur_pts: Vec<[f64; 2]> = Vec::new();
                let mut in_loop = false;
                let mut pending_x: Option<f64> = None;
                let mut skip_rest = false;

                while let Some((c, v)) = stream.peek_pair() {
                    if c == 0 {
                        break;
                    }
                    stream.next_pair();
                    if skip_rest {
                        continue;
                    }
                    match c {
                        8 => layer = v,
                        6 => ltype = v,
                        2 => {
                            pattern = v.to_string();
                            // Skip massive non-solid tile/grid/concrete pattern hatches early!
                            if !is_structural_hatch(layer, &pattern) {
                                *skipped_non_solid_hatches += 1;
                                skip_rest = true;
                            }
                        }
                        92 => {
                            if !is_structural_hatch(layer, &pattern) {
                                *skipped_non_solid_hatches += 1;
                                skip_rest = true;
                                continue;
                            }
                            if cur_pts.len() >= 3 {
                                loops.push(std::mem::take(&mut cur_pts));
                            } else {
                                cur_pts.clear();
                            }
                            in_loop = true;
                            pending_x = None;
                        }
                        97 => {
                            if cur_pts.len() >= 3 {
                                loops.push(std::mem::take(&mut cur_pts));
                            } else {
                                cur_pts.clear();
                            }
                            in_loop = false;
                            pending_x = None;
                        }
                        10 if in_loop => {
                            pending_x = v.parse().ok();
                        }
                        20 if in_loop => {
                            if let (Some(x), Ok(y)) = (pending_x.take(), v.parse::<f64>()) {
                                cur_pts.push([x, y]);
                            }
                        }
                        _ => {}
                    }
                }
                if skip_rest {
                    continue;
                }
                if cur_pts.len() >= 3 {
                    loops.push(cur_pts);
                }
                if loops.is_empty() {
                    continue;
                }
                RawEntityKind::Hatch { pattern, loops }
            }
            other => {
                while let Some((c, v)) = stream.peek_pair() {
                    if c == 0 {
                        break;
                    }
                    stream.next_pair();
                    if c == 8 {
                        layer = v;
                    } else if c == 6 {
                        ltype = v;
                    }
                }
                RawEntityKind::Other(other.to_string())
            }
        };

        result.push(RawEntity {
            layer: layer.to_string(),
            ltype: ltype.to_string(),
            kind,
        });
    }
    result
}

fn clean_mtext(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '{' || ch == '}' {
            i += 1;
            continue;
        }
        if ch == '\\' && i + 1 < chars.len() {
            let next = chars[i + 1];
            if next == 'P' || next == 'p' {
                out.push(' ');
                i += 2;
                continue;
            }
            if next.is_ascii_alphabetic() {
                i += 2;
                while i < chars.len() && chars[i] != ';' {
                    i += 1;
                }
                if i < chars.len() && chars[i] == ';' {
                    i += 1;
                }
                continue;
            }
        }
        out.push(ch);
        i += 1;
    }
    out.trim().to_string()
}

#[derive(Debug, Clone, Copy)]
struct Mat2D {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    tx: f64,
    ty: f64,
}

impl Mat2D {
    fn from_insert(pos: [f64; 2], scale: [f64; 2], rot_deg: f64, base: [f64; 2]) -> Self {
        let rad = rot_deg.to_radians();
        let (sa, ca) = rad.sin_cos();
        let a = ca * scale[0];
        let b = -sa * scale[1];
        let c = sa * scale[0];
        let d = ca * scale[1];
        Self {
            a,
            b,
            c,
            d,
            tx: pos[0] - (a * base[0] + b * base[1]),
            ty: pos[1] - (c * base[0] + d * base[1]),
        }
    }

    fn compose(self, rhs: Self) -> Self {
        Self {
            a: self.a * rhs.a + self.b * rhs.c,
            b: self.a * rhs.b + self.b * rhs.d,
            c: self.c * rhs.a + self.d * rhs.c,
            d: self.c * rhs.b + self.d * rhs.d,
            tx: self.a * rhs.tx + self.b * rhs.ty + self.tx,
            ty: self.c * rhs.tx + self.d * rhs.ty + self.ty,
        }
    }

    #[inline]
    fn apply(self, p: [f64; 2]) -> Point2 {
        Point2::new(
            self.a * p[0] + self.b * p[1] + self.tx,
            self.c * p[0] + self.d * p[1] + self.ty,
        )
    }

    #[inline]
    fn transform_bbox(self, b: [f64; 4]) -> [f64; 4] {
        let corners = [
            self.apply([b[0], b[1]]),
            self.apply([b[2], b[1]]),
            self.apply([b[2], b[3]]),
            self.apply([b[0], b[3]]),
        ];
        let mut out = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        for p in corners {
            out[0] = out[0].min(p.x);
            out[1] = out[1].min(p.y);
            out[2] = out[2].max(p.x);
            out[3] = out[3].max(p.y);
        }
        out
    }
}

#[inline]
fn bboxes_intersect(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] <= b[2] && a[2] >= b[0] && a[1] <= b[3] && a[3] >= b[1]
}

#[inline]
fn expand_bbox(b: [f64; 4], pad: f64) -> [f64; 4] {
    [b[0] - pad, b[1] - pad, b[2] + pad, b[3] + pad]
}

#[inline]
fn union_bbox(acc: &mut [f64; 4], b: [f64; 4]) {
    acc[0] = acc[0].min(b[0]);
    acc[1] = acc[1].min(b[1]);
    acc[2] = acc[2].max(b[2]);
    acc[3] = acc[3].max(b[3]);
}

#[inline]
fn extend_bbox_pt(acc: &mut [f64; 4], p: Point2) {
    acc[0] = acc[0].min(p.x);
    acc[1] = acc[1].min(p.y);
    acc[2] = acc[2].max(p.x);
    acc[3] = acc[3].max(p.y);
}

/// Compute exact local AABB `[min_x, min_y, max_x, max_y]` in block space for a single entity.
fn entity_local_bbox(
    ent: &RawEntity,
    blocks: &HashMap<String, RawBlock>,
    cache: &mut HashMap<String, Option<[f64; 4]>>,
    visiting: &mut HashSet<String>,
    depth: usize,
) -> Option<[f64; 4]> {
    match &ent.kind {
        RawEntityKind::Line { p1, p2 } => Some([
            p1[0].min(p2[0]),
            p1[1].min(p2[1]),
            p1[0].max(p2[0]),
            p1[1].max(p2[1]),
        ]),
        RawEntityKind::LwPolyline { pts, .. } | RawEntityKind::Spline { pts } => {
            if pts.is_empty() {
                return None;
            }
            let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
            for p in pts {
                b[0] = b[0].min(p[0]);
                b[1] = b[1].min(p[1]);
                b[2] = b[2].max(p[0]);
                b[3] = b[3].max(p[1]);
            }
            Some(b)
        }
        RawEntityKind::Arc {
            center,
            radius,
            extrusion_z,
            ..
        } => {
            let cx = if *extrusion_z < 0.0 { -center[0] } else { center[0] };
            let r = radius.abs();
            Some([cx - r, center[1] - r, cx + r, center[1] + r])
        }
        RawEntityKind::Circle { center, radius } => {
            let r = radius.abs();
            Some([center[0] - r, center[1] - r, center[0] + r, center[1] + r])
        }
        RawEntityKind::Ellipse { center, major, .. } => {
            let r = (major[0] * major[0] + major[1] * major[1]).sqrt();
            Some([center[0] - r, center[1] - r, center[0] + r, center[1] + r])
        }
        RawEntityKind::Text { pos, .. } => Some([pos[0], pos[1], pos[0], pos[1]]),
        RawEntityKind::Hatch { loops, .. } => {
            let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
            let mut any = false;
            for lp in loops {
                for p in lp {
                    any = true;
                    b[0] = b[0].min(p[0]);
                    b[1] = b[1].min(p[1]);
                    b[2] = b[2].max(p[0]);
                    b[3] = b[3].max(p[1]);
                }
            }
            if any { Some(b) } else { None }
        }
        RawEntityKind::Insert {
            block_name,
            pos,
            scale,
            rot_deg,
        } => {
            if depth >= 10 {
                return None;
            }
            let child = block_local_bbox(block_name, blocks, cache, visiting, depth + 1)?;
            let blk = blocks.get(block_name)?;
            let m = Mat2D::from_insert(*pos, *scale, *rot_deg, blk.base);
            Some(m.transform_bbox(child))
        }
        RawEntityKind::Other(_) => None,
    }
}

fn block_local_bbox(
    name: &str,
    blocks: &HashMap<String, RawBlock>,
    cache: &mut HashMap<String, Option<[f64; 4]>>,
    visiting: &mut HashSet<String>,
    depth: usize,
) -> Option<[f64; 4]> {
    if let Some(&cached) = cache.get(name) {
        return cached;
    }
    if depth >= 10 || !visiting.insert(name.to_string()) {
        return None;
    }
    let res = if let Some(blk) = blocks.get(name) {
        let mut acc = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        let mut any = false;
        for ent in &blk.entities {
            if let Some(eb) = entity_local_bbox(ent, blocks, cache, visiting, depth) {
                any = true;
                union_bbox(&mut acc, eb);
            }
        }
        if any { Some(acc) } else { None }
    } else {
        None
    };
    visiting.remove(name);
    cache.insert(name.to_string(), res);
    res
}

fn compute_all_block_bboxes(blocks: &HashMap<String, RawBlock>) -> HashMap<String, Option<[f64; 4]>> {
    let mut cache: HashMap<String, Option<[f64; 4]>> = HashMap::with_capacity(blocks.len());
    let mut visiting: HashSet<String> = HashSet::new();
    for name in blocks.keys() {
        block_local_bbox(name, blocks, &mut cache, &mut visiting, 0);
    }
    cache
}

/// Fast, zero-block-explosion multi-sheet discovery on a `ParsedDxf`.
/// Uses cached block local BBoxes and 1.5m spatial grid clustering to isolate individual floor plans
/// in large multi-sheet CAD files before any expensive block explosion or geometric extraction.
pub fn discover_dxf_sheets(dxf: &ParsedDxf) -> Vec<CadSheetCandidate> {
    let scale = dxf.header.unit_scale_to_meters();
    let root_mat = Mat2D {
        a: scale,
        b: 0.0,
        c: 0.0,
        d: scale,
        tx: 0.0,
        ty: 0.0,
    };
    let block_bboxes = compute_all_block_bboxes(&dxf.blocks);

    // Pre-count entities per layer so layer "0" with >= 20 entities classifies as Wall.
    let mut layer_counts: HashMap<&str, usize> = HashMap::new();
    for ent in &dxf.model_entities {
        *layer_counts.entry(ent.layer.as_str()).or_insert(0) += 1;
    }
    let role_of = |lay: &str| -> LayerRole {
        classify_layer_name(lay, *layer_counts.get(lay).unwrap_or(&0))
    };

    // Collect coarse world bboxes for top-level entities & inserts (NO block explosion!)
    let mut all_xs: Vec<f64> = Vec::with_capacity(dxf.model_entities.len() * 2);
    let mut all_ys: Vec<f64> = Vec::with_capacity(dxf.model_entities.len() * 2);

    struct CoarseItem<'a> {
        bbox: [f64; 4],
        role: LayerRole,
        is_insert: bool,
        text: Option<&'a str>,
    }
    let mut items: Vec<CoarseItem<'_>> = Vec::with_capacity(dxf.model_entities.len());

    for ent in &dxf.model_entities {
        let role = role_of(&ent.layer);
        let (wb_opt, is_insert, text_opt) = match &ent.kind {
            RawEntityKind::Insert {
                block_name,
                pos,
                scale: iscale,
                rot_deg,
            } => {
                let wb = block_bboxes
                    .get(block_name)
                    .and_then(|&b| b)
                    .and_then(|lb| {
                        let blk = dxf.blocks.get(block_name)?;
                        let m = root_mat.compose(Mat2D::from_insert(*pos, *iscale, *rot_deg, blk.base));
                        Some(m.transform_bbox(lb))
                    });
                (wb, true, None)
            }
            RawEntityKind::Text { pos, content } => {
                let p = root_mat.apply(*pos);
                (Some([p.x, p.y, p.x, p.y]), false, Some(content.as_str()))
            }
            _ => {
                let mut dummy_cache = HashMap::new();
                let mut dummy_vis = HashSet::new();
                let wb = entity_local_bbox(ent, &dxf.blocks, &mut dummy_cache, &mut dummy_vis, 0)
                    .map(|lb| root_mat.transform_bbox(lb));
                (wb, false, None)
            }
        };

        if let Some(wb) = wb_opt {
            if wb[0].abs() < 1e-3 && wb[1].abs() < 1e-3 && wb[2].abs() < 1e-3 && wb[3].abs() < 1e-3 {
                continue;
            }
            // Skip absurdly huge frame/border lines (> 500m) from distorting overall span
            if (wb[2] - wb[0]) < 500.0 && (wb[3] - wb[1]) < 500.0 {
                all_xs.push(wb[0]);
                all_xs.push(wb[2]);
                all_ys.push(wb[1]);
                all_ys.push(wb[3]);
            }
            items.push(CoarseItem {
                bbox: wb,
                role,
                is_insert,
                text: text_opt,
            });
        }
    }

    if all_xs.is_empty() {
        return Vec::new();
    }

    all_xs.sort_by(|a, b| a.total_cmp(b));
    all_ys.sort_by(|a, b| a.total_cmp(b));
    let lo = (all_xs.len() as f64 * 0.01) as usize;
    let hi = ((all_xs.len() as f64 * 0.99) as usize).min(all_xs.len() - 1);
    let dense = [
        all_xs[lo] - 1.5,
        all_ys[lo] - 1.5,
        all_xs[hi] + 1.5,
        all_ys[hi] + 1.5,
    ];
    let span_x = dense[2] - dense[0];
    let span_y = dense[3] - dense[1];

    // Compact single-plan drawing: return single sheet directly (identical to legacy single-plan behavior)
    if span_x <= 36.0 && span_y <= 36.0 {
        let mut labels: Vec<String> = Vec::new();
        let mut room_texts = 0usize;
        let mut insert_cnt = 0usize;
        for it in &items {
            if it.is_insert {
                insert_cnt += 1;
            }
            if let Some(txt) = it.text {
                if is_room_keyword(txt) {
                    room_texts += 1;
                    if labels.len() < 6 && !labels.iter().any(|l| l == txt) {
                        labels.push(txt.to_string());
                    }
                }
            }
        }
        return vec![CadSheetCandidate {
            index: 0,
            bbox_m: dense,
            width_m: span_x,
            height_m: span_y,
            entity_count: items.len(),
            insert_count: insert_cnt,
            room_text_count: room_texts,
            sample_labels: labels,
            score: 1000.0,
        }];
    }

    // Multi-sheet / large ModelSpace: cluster indoor-relevant items into 1.5m spatial grid cells
    let cell_size = 1.5_f64;
    let mut cells: HashMap<(i32, i32), [f64; 4]> = HashMap::new();
    let mut cell_ents: HashMap<(i32, i32), usize> = HashMap::new();
    let mut cell_furn: HashMap<(i32, i32), usize> = HashMap::new();
    let mut cell_open: HashMap<(i32, i32), usize> = HashMap::new();

    for it in &items {
        if !matches!(
            it.role,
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
        // Ignore single mega-border rectangles (> 80m) that could bridge separate sheets
        let iw = it.bbox[2] - it.bbox[0];
        let ih = it.bbox[3] - it.bbox[1];
        if iw > 80.0 || ih > 80.0 {
            continue;
        }
        // Stamp all 1.5m grid cells touched by this entity's bbox (so long 8~20m exterior walls
        // stay topologically connected across cells while sheets >= 4m apart stay cleanly split).
        let gx0 = (it.bbox[0] / cell_size).floor() as i32;
        let gy0 = (it.bbox[1] / cell_size).floor() as i32;
        let gx1 = (it.bbox[2] / cell_size).floor() as i32;
        let gy1 = (it.bbox[3] / cell_size).floor() as i32;
        let is_furn = matches!(it.role, LayerRole::Furniture | LayerRole::Curtain);
        let is_open = matches!(
            it.role,
            LayerRole::Door | LayerRole::Window | LayerRole::BayWindow
        );
        let nx = (gx1 - gx0 + 1).max(1);
        let ny = (gy1 - gy0 + 1).max(1);
        let mut stamp_cell = |key: (i32, i32)| {
            let b = cells.entry(key).or_insert([
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ]);
            union_bbox(b, it.bbox);
            *cell_ents.entry(key).or_insert(0) += 1;
            if is_furn {
                *cell_furn.entry(key).or_insert(0) += 1;
            } else if is_open {
                *cell_open.entry(key).or_insert(0) += 1;
            }
        };
        if nx * ny <= 36 {
            for gx in gx0..=gx1 {
                for gy in gy0..=gy1 {
                    stamp_cell((gx, gy));
                }
            }
        } else {
            // For large polylines / blocks, stamp perimeter cells to preserve outline connectivity in O(W+H)
            for gx in gx0..=gx1 {
                stamp_cell((gx, gy0));
                stamp_cell((gx, gy1));
            }
            for gy in (gy0 + 1)..gy1 {
                stamp_cell((gx0, gy));
                stamp_cell((gx1, gy));
            }
        }
    }

    if cells.is_empty() {
        return vec![CadSheetCandidate {
            index: 0,
            bbox_m: dense,
            width_m: span_x,
            height_m: span_y,
            entity_count: items.len(),
            insert_count: 0,
            room_text_count: 0,
            sample_labels: Vec::new(),
            score: 100.0,
        }];
    }

    // BFS connected components across 3x3 Chebyshev grid neighborhood
    let mut visited: HashSet<(i32, i32)> = HashSet::new();
    let mut candidates: Vec<CadSheetCandidate> = Vec::new();

    for &start_cell in cells.keys() {
        if visited.contains(&start_cell) {
            continue;
        }
        let mut queue = vec![start_cell];
        visited.insert(start_cell);
        let mut cb = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        let mut ent_cnt = 0usize;
        let mut furn_cnt = 0usize;
        let mut open_cnt = 0usize;
        let mut cell_cnt = 0usize;

        while let Some(c) = queue.pop() {
            cell_cnt += 1;
            if let Some(&b) = cells.get(&c) {
                union_bbox(&mut cb, b);
            }
            ent_cnt += *cell_ents.get(&c).unwrap_or(&0);
            furn_cnt += *cell_furn.get(&c).unwrap_or(&0);
            open_cnt += *cell_open.get(&c).unwrap_or(&0);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    let nb = (c.0 + dx, c.1 + dy);
                    if cells.contains_key(&nb) && visited.insert(nb) {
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

        let expanded = expand_bbox(cb, 0.5);
        let mut open_ins = 0usize;
        let mut furn_ins = 0usize;
        let mut total_ins = 0usize;
        let mut room_texts = 0usize;
        let mut labels: Vec<String> = Vec::new();

        for it in &items {
            if !bboxes_intersect(it.bbox, expanded) {
                continue;
            }
            if it.is_insert {
                total_ins += 1;
                match it.role {
                    LayerRole::Door | LayerRole::Window | LayerRole::BayWindow => open_ins += 1,
                    LayerRole::Furniture | LayerRole::Curtain => furn_ins += 1,
                    _ => {}
                }
            }
            if let Some(txt) = it.text {
                if is_room_keyword(txt) {
                    room_texts += 1;
                    if labels.len() < 6 && !labels.iter().any(|l| l == txt) {
                        labels.push(txt.to_string());
                    }
                }
            }
        }

        let mut score = 0.0_f64;
        score += ((open_cnt as f64) * 3.0 + (open_ins as f64) * 40.0).min(500.0);
        score += ((furn_cnt as f64) * 0.6 + (furn_ins as f64) * 20.0).min(450.0);
        score += ((room_texts as f64) * 65.0).min(400.0);
        if (5.0..=36.0).contains(&max_s) && min_s >= 3.5 {
            score += 350.0;
        } else if (36.0..=85.0).contains(&max_s) && min_s >= 8.0 && room_texts >= 2 {
            // Large single-floor villa / commercial interior plan with genuine room labels
            score += 220.0;
        } else if max_s > 60.0 {
            score -= 260.0;
        }

        let margin = 0.85;
        candidates.push(CadSheetCandidate {
            index: 0,
            bbox_m: [cb[0] - margin, cb[1] - margin, cb[2] + margin, cb[3] + margin],
            width_m: cw,
            height_m: ch,
            entity_count: ent_cnt,
            insert_count: total_ins,
            room_text_count: room_texts,
            sample_labels: labels,
            score,
        });
    }

    candidates.sort_by(|a, b| b.score.total_cmp(&a.score));
    for (idx, c) in candidates.iter_mut().enumerate() {
        c.index = idx;
    }

    if candidates.is_empty() {
        candidates.push(CadSheetCandidate {
            index: 0,
            bbox_m: dense,
            width_m: span_x,
            height_m: span_y,
            entity_count: items.len(),
            insert_count: 0,
            room_text_count: 0,
            sample_labels: Vec::new(),
            score: 100.0,
        });
    }
    candidates
}

#[inline]
fn is_room_keyword(s: &str) -> bool {
    s.contains("卧")
        || s.contains("厅")
        || s.contains("厨")
        || s.contains("卫")
        || s.contains("阳台")
        || s.contains("书房")
        || s.contains("玄关")
        || s.contains("衣帽")
        || s.contains("办公")
        || s.contains("会议")
        || s.contains("走廊")
        || s.contains("大堂")
        || s.contains("茶室")
}

pub struct FlattenedDxf {
    pub segments: Vec<FlatSegment>,
    pub texts: Vec<FlatText>,
    pub top_inserts: Vec<TopInsertBBox>,
    pub closed_polys: Vec<ClosedPoly>,
    pub solid_hatches: Vec<SolidHatchLoop>,
    pub circles: Vec<FlatCircle>,
    pub layer_entity_counts: HashMap<String, usize>,
    pub layer_insert_counts: HashMap<String, usize>,
    pub pruned_inserts: usize,
}

fn is_dashed_ltype(ltype: &str, layer: &str) -> bool {
    let lt = ltype.to_uppercase();
    if !lt.is_empty() && lt != "BYLAYER" && lt != "BYBLOCK" && lt != "CONTINUOUS" {
        if lt.contains("DASH")
            || lt.contains("ISO")
            || lt.contains("HIDDEN")
            || lt.contains("DOT")
            || lt.contains("CENTER")
        {
            return true;
        }
    }
    layer.contains("梁")
}

pub fn flatten_dxf(dxf: &ParsedDxf) -> FlattenedDxf {
    flatten_dxf_with_roi(dxf, None)
}

/// Flatten DXF entities into meters, optionally pruning any top-level entity or INSERT block
/// whose world bounding box lies completely outside `roi` (`[min_x, min_y, max_x, max_y]`).
/// On large multi-sheet CAD files, this avoids exploding 90%+ of out-of-ROI nested blocks!
pub fn flatten_dxf_with_roi(dxf: &ParsedDxf, roi: Option<[f64; 4]>) -> FlattenedDxf {
    let scale = dxf.header.unit_scale_to_meters();
    let mut out = FlattenedDxf {
        segments: Vec::new(),
        texts: Vec::new(),
        top_inserts: Vec::new(),
        closed_polys: Vec::new(),
        solid_hatches: Vec::new(),
        circles: Vec::new(),
        layer_entity_counts: HashMap::new(),
        layer_insert_counts: HashMap::new(),
        pruned_inserts: 0,
    };
    let root_mat = Mat2D {
        a: scale,
        b: 0.0,
        c: 0.0,
        d: scale,
        tx: 0.0,
        ty: 0.0,
    };
    let block_bboxes = roi.map(|_| compute_all_block_bboxes(&dxf.blocks));
    walk_entities(
        &dxf.model_entities,
        &dxf.blocks,
        block_bboxes.as_ref(),
        roi,
        root_mat,
        "0",
        0,
        None,
        None,
        None,
        None,
        &mut out,
    );
    out
}

#[allow(clippy::too_many_arguments)]
fn walk_entities(
    ents: &[RawEntity],
    blocks: &HashMap<String, RawBlock>,
    block_bboxes: Option<&HashMap<String, Option<[f64; 4]>>>,
    roi: Option<[f64; 4]>,
    mat: Mat2D,
    parent_layer: &str,
    depth: usize,
    mut acc_pts: Option<&mut Vec<Point2>>,
    mut acc_layers: Option<&mut Vec<String>>,
    mut acc_arcs: Option<&mut Vec<BlockArc>>,
    mut acc_segs: Option<&mut Vec<Segment2>>,
    out: &mut FlattenedDxf,
) {
    if depth > 10 {
        return;
    }
    let roi_pad = roi.map(|r| expand_bbox(r, 0.8));

    for ent in ents {
        let lay = if ent.layer == "0" {
            parent_layer
        } else {
            ent.layer.as_str()
        };
        if let Some(ls) = acc_layers.as_deref_mut() {
            if !ls.iter().any(|x| x == lay) {
                ls.push(lay.to_string());
            }
        }
        let dashed = is_dashed_ltype(&ent.ltype, lay);
        match &ent.kind {
            RawEntityKind::Line { p1, p2 } => {
                let a = mat.apply(*p1);
                let b = mat.apply(*p2);
                if depth == 0 {
                    if let Some(r) = roi_pad {
                        let eb = [a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)];
                        if !bboxes_intersect(eb, r) {
                            continue;
                        }
                    }
                }
                *out.layer_entity_counts.entry(lay.to_string()).or_insert(0) += 1;
                if a.dist(b) > 1e-4 {
                    let s = Segment2 { start: a, end: b };
                    out.segments.push(FlatSegment {
                        layer: lay.to_string(),
                        seg: s,
                        from_block: depth > 0,
                        is_dashed: dashed,
                    });
                    if let Some(segs) = acc_segs.as_deref_mut() {
                        segs.push(s);
                    }
                }
                if let Some(pts) = acc_pts.as_deref_mut() {
                    pts.push(a);
                    pts.push(b);
                }
            }
            RawEntityKind::LwPolyline { pts, closed } => {
                if pts.len() >= 2 {
                    let world: Vec<Point2> = pts.iter().map(|p| mat.apply(*p)).collect();
                    let mut pb = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
                    for &p in &world {
                        extend_bbox_pt(&mut pb, p);
                    }
                    if depth == 0 {
                        if let Some(r) = roi_pad {
                            if !bboxes_intersect(pb, r) {
                                continue;
                            }
                        }
                    }
                    *out.layer_entity_counts.entry(lay.to_string()).or_insert(0) += 1;
                    if depth == 0
                        && (*closed
                            || (world.len() >= 4 && world[0].dist(world[world.len() - 1]) < 0.05))
                    {
                        out.closed_polys.push(ClosedPoly {
                            layer: lay.to_string(),
                            min: Point2::new(pb[0], pb[1]),
                            max: Point2::new(pb[2], pb[3]),
                        });
                    }
                    for win in world.windows(2) {
                        if win[0].dist(win[1]) > 1e-4 {
                            let s = Segment2 {
                                start: win[0],
                                end: win[1],
                            };
                            out.segments.push(FlatSegment {
                                layer: lay.to_string(),
                                seg: s,
                                from_block: depth > 0,
                                is_dashed: dashed,
                            });
                            if let Some(segs) = acc_segs.as_deref_mut() {
                                segs.push(s);
                            }
                        }
                    }
                    if *closed && world[world.len() - 1].dist(world[0]) > 1e-4 {
                        let s = Segment2 {
                            start: world[world.len() - 1],
                            end: world[0],
                        };
                        out.segments.push(FlatSegment {
                            layer: lay.to_string(),
                            seg: s,
                            from_block: depth > 0,
                            is_dashed: dashed,
                        });
                        if let Some(segs) = acc_segs.as_deref_mut() {
                            segs.push(s);
                        }
                    }
                    if let Some(acc) = acc_pts.as_deref_mut() {
                        acc.extend(world);
                    }
                }
            }
            RawEntityKind::Arc {
                center,
                radius,
                start_deg,
                end_deg,
                extrusion_z,
            } => {
                // AutoCAD DXF Arbitrary Axis Algorithm: 当 extrusion_z < 0 时，OCS X 轴取反 (-x, y)
                let x_sign = if *extrusion_z < 0.0 { -1.0 } else { 1.0 };
                let ocs_to_local = |p: [f64; 2]| [p[0] * x_sign, p[1]];
                let wc = mat.apply(ocs_to_local(*center));
                let a0 = *start_deg;
                let a1 = if *end_deg <= *start_deg {
                    *end_deg + 360.0
                } else {
                    *end_deg
                };
                let p0 = mat.apply(ocs_to_local([
                    center[0] + radius * a0.to_radians().cos(),
                    center[1] + radius * a0.to_radians().sin(),
                ]));
                let wr = wc.dist(p0);
                if depth == 0 {
                    if let Some(r) = roi_pad {
                        let eb = [wc.x - wr, wc.y - wr, wc.x + wr, wc.y + wr];
                        if !bboxes_intersect(eb, r) {
                            continue;
                        }
                    }
                }
                *out.layer_entity_counts.entry(lay.to_string()).or_insert(0) += 1;
                let p1 = mat.apply(ocs_to_local([
                    center[0] + radius * a1.to_radians().cos(),
                    center[1] + radius * a1.to_radians().sin(),
                ]));
                if let Some(arcs) = acc_arcs.as_deref_mut() {
                    arcs.push(BlockArc {
                        layer: lay.to_string(),
                        center: wc,
                        radius: wr,
                        p0,
                        p1,
                    });
                }
                let steps = 8usize;
                let mut pts = Vec::with_capacity(steps + 1);
                for s in 0..=steps {
                    let rad = (a0 + (a1 - a0) * (s as f64 / steps as f64)).to_radians();
                    pts.push(mat.apply(ocs_to_local([
                        center[0] + radius * rad.cos(),
                        center[1] + radius * rad.sin(),
                    ])));
                }
                for win in pts.windows(2) {
                    if win[0].dist(win[1]) > 1e-4 {
                        let s = Segment2 {
                            start: win[0],
                            end: win[1],
                        };
                        out.segments.push(FlatSegment {
                            layer: lay.to_string(),
                            seg: s,
                            from_block: depth > 0,
                            is_dashed: dashed,
                        });
                        if let Some(segs) = acc_segs.as_deref_mut() {
                            segs.push(s);
                        }
                    }
                }
                if let Some(acc) = acc_pts.as_deref_mut() {
                    acc.extend(pts);
                }
            }
            RawEntityKind::Circle { center, radius } => {
                let wc = mat.apply(*center);
                let rp = mat.apply([center[0] + radius, center[1]]);
                let wr = wc.dist(rp);
                if depth == 0 {
                    if let Some(r) = roi_pad {
                        let eb = [wc.x - wr, wc.y - wr, wc.x + wr, wc.y + wr];
                        if !bboxes_intersect(eb, r) {
                            continue;
                        }
                    }
                }
                *out.layer_entity_counts.entry(lay.to_string()).or_insert(0) += 1;
                if depth == 0 {
                    out.circles.push(FlatCircle {
                        layer: lay.to_string(),
                        center: wc,
                        radius: wr,
                    });
                }
                let steps = 16usize;
                let mut pts = Vec::with_capacity(steps + 1);
                for s in 0..=steps {
                    let ang = (s as f64 / steps as f64) * std::f64::consts::TAU;
                    pts.push(mat.apply([
                        center[0] + radius * ang.cos(),
                        center[1] + radius * ang.sin(),
                    ]));
                }
                for win in pts.windows(2) {
                    if win[0].dist(win[1]) > 1e-4 {
                        if let Some(segs) = acc_segs.as_deref_mut() {
                            segs.push(Segment2 {
                                start: win[0],
                                end: win[1],
                            });
                        }
                    }
                }
                if let Some(acc) = acc_pts.as_deref_mut() {
                    acc.extend(pts);
                }
            }
            RawEntityKind::Ellipse {
                center,
                major,
                ratio,
                start_param,
                end_param,
                extrusion_z,
            } => {
                let wc = mat.apply(*center);
                let mp = mat.apply([center[0] + major[0], center[1] + major[1]]);
                let wr = wc.dist(mp);
                if depth == 0 {
                    if let Some(r) = roi_pad {
                        let eb = [wc.x - wr, wc.y - wr, wc.x + wr, wc.y + wr];
                        if !bboxes_intersect(eb, r) {
                            continue;
                        }
                    }
                }
                *out.layer_entity_counts.entry(lay.to_string()).or_insert(0) += 1;
                let minor = if *extrusion_z < 0.0 {
                    [major[1] * ratio, -major[0] * ratio]
                } else {
                    [-major[1] * ratio, major[0] * ratio]
                };
                let p0 = *start_param;
                let p1 = if *end_param <= *start_param {
                    *end_param + std::f64::consts::TAU
                } else {
                    *end_param
                };
                let steps = 10usize;
                let mut pts = Vec::with_capacity(steps + 1);
                for s in 0..=steps {
                    let t = p0 + (p1 - p0) * (s as f64 / steps as f64);
                    let (st, ct) = t.sin_cos();
                    pts.push(mat.apply([
                        center[0] + major[0] * ct + minor[0] * st,
                        center[1] + major[1] * ct + minor[1] * st,
                    ]));
                }
                for win in pts.windows(2) {
                    if win[0].dist(win[1]) > 1e-4 {
                        if let Some(segs) = acc_segs.as_deref_mut() {
                            segs.push(Segment2 {
                                start: win[0],
                                end: win[1],
                            });
                        }
                    }
                }
                if let Some(acc) = acc_pts.as_deref_mut() {
                    acc.extend(pts);
                }
            }
            RawEntityKind::Spline { pts } => {
                if pts.len() >= 2 {
                    let world: Vec<Point2> = pts.iter().map(|p| mat.apply(*p)).collect();
                    if depth == 0 {
                        if let Some(r) = roi_pad {
                            let mut pb =
                                [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
                            for &p in &world {
                                extend_bbox_pt(&mut pb, p);
                            }
                            if !bboxes_intersect(pb, r) {
                                continue;
                            }
                        }
                    }
                    *out.layer_entity_counts.entry(lay.to_string()).or_insert(0) += 1;
                    for win in world.windows(2) {
                        if win[0].dist(win[1]) > 1e-4 {
                            if let Some(segs) = acc_segs.as_deref_mut() {
                                segs.push(Segment2 {
                                    start: win[0],
                                    end: win[1],
                                });
                            }
                        }
                    }
                    if let Some(acc) = acc_pts.as_deref_mut() {
                        acc.extend(world);
                    }
                }
            }
            RawEntityKind::Text { pos, content } => {
                let wp = mat.apply(*pos);
                if depth == 0 {
                    if let Some(r) = roi_pad {
                        if wp.x < r[0] || wp.x > r[2] || wp.y < r[1] || wp.y > r[3] {
                            continue;
                        }
                    }
                }
                *out.layer_entity_counts.entry(lay.to_string()).or_insert(0) += 1;
                if !content.is_empty() {
                    out.texts.push(FlatText {
                        layer: lay.to_string(),
                        pos: wp,
                        text: content.clone(),
                    });
                }
            }
            RawEntityKind::Insert {
                block_name,
                pos,
                scale,
                rot_deg,
            } => {
                if let Some(blk) = blocks.get(block_name) {
                    let local = Mat2D::from_insert(*pos, *scale, *rot_deg, blk.base);
                    let next_mat = mat.compose(local);

                    // ROI-scoped block pruning at top level: skip exploding blocks completely outside ROI!
                    if depth == 0 {
                        if let (Some(r), Some(bb_map)) = (roi_pad, block_bboxes) {
                            match bb_map.get(block_name).and_then(|&b| b) {
                                Some(lb) => {
                                    let wb = next_mat.transform_bbox(lb);
                                    if !bboxes_intersect(wb, r) {
                                        out.pruned_inserts += 1;
                                        continue;
                                    }
                                }
                                None => {
                                    out.pruned_inserts += 1;
                                    continue;
                                }
                            }
                        }
                    }

                    *out.layer_insert_counts.entry(lay.to_string()).or_insert(0) += 1;
                    if depth == 0 {
                        let mut local_pts = Vec::new();
                        let mut inner_layers = Vec::new();
                        let mut inner_arcs = Vec::new();
                        let mut inner_segs = Vec::new();
                        let before = out.segments.len();
                        walk_entities(
                            &blk.entities,
                            blocks,
                            block_bboxes,
                            None,
                            next_mat,
                            lay,
                            depth + 1,
                            Some(&mut local_pts),
                            Some(&mut inner_layers),
                            Some(&mut inner_arcs),
                            Some(&mut inner_segs),
                            out,
                        );
                        let added = out.segments.len().saturating_sub(before);
                        if !local_pts.is_empty() {
                            let mut xs: Vec<f64> = local_pts.iter().map(|p| p.x).collect();
                            let mut ys: Vec<f64> = local_pts.iter().map(|p| p.y).collect();
                            xs.sort_by(|a, b| a.total_cmp(b));
                            ys.sort_by(|a, b| a.total_cmp(b));
                            let min_x = xs[0];
                            let max_x = xs[xs.len() - 1];
                            let min_y = ys[0];
                            let max_y = ys[ys.len() - 1];
                            let (t_min_x, t_max_x, t_min_y, t_max_y) = if xs.len() >= 14 {
                                let lo = (xs.len() as f64 * 0.08) as usize;
                                let hi = ((xs.len() as f64 * 0.92) as usize).min(xs.len() - 1);
                                (xs[lo], xs[hi], ys[lo], ys[hi])
                            } else {
                                (min_x, max_x, min_y, max_y)
                            };
                            let med_x = xs[xs.len() / 2];
                            let med_y = ys[ys.len() / 2];
                            out.top_inserts.push(TopInsertBBox {
                                layer: lay.to_string(),
                                block_name: block_name.clone(),
                                inner_layers,
                                inner_arcs,
                                inner_segs,
                                min: Point2::new(min_x, min_y),
                                max: Point2::new(max_x, max_y),
                                trimmed_min: Point2::new(t_min_x, t_min_y),
                                trimmed_max: Point2::new(t_max_x, t_max_y),
                                dense_center: Point2::new(med_x, med_y),
                                rot_deg: *rot_deg,
                                entity_count: added,
                            });
                        }
                    } else {
                        walk_entities(
                            &blk.entities,
                            blocks,
                            block_bboxes,
                            None,
                            next_mat,
                            lay,
                            depth + 1,
                            acc_pts.as_deref_mut(),
                            acc_layers.as_deref_mut(),
                            acc_arcs.as_deref_mut(),
                            acc_segs.as_deref_mut(),
                            out,
                        );
                    }
                }
            }
            RawEntityKind::Hatch { pattern, loops } => {
                if depth == 0 {
                    for lp in loops {
                        let world: Vec<Point2> = lp.iter().map(|p| mat.apply(*p)).collect();
                        if world.len() >= 3 {
                            if let Some(r) = roi_pad {
                                let mut pb = [
                                    f64::INFINITY,
                                    f64::INFINITY,
                                    f64::NEG_INFINITY,
                                    f64::NEG_INFINITY,
                                ];
                                for &p in &world {
                                    extend_bbox_pt(&mut pb, p);
                                }
                                if !bboxes_intersect(pb, r) {
                                    continue;
                                }
                            }
                            out.solid_hatches.push(SolidHatchLoop {
                                layer: lay.to_string(),
                                pattern: pattern.clone(),
                                pts: world,
                            });
                        }
                    }
                }
            }
            RawEntityKind::Other(_) => {
                *out.layer_entity_counts.entry(lay.to_string()).or_insert(0) += 1;
            }
        }
    }
}
