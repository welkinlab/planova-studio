use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use arch_schema::SunState;
use mesh_gen::MeshChunk;
use serde::{Deserialize, Serialize};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

const MAX_USER_SCRIPT_BYTES: usize = 256 * 1024;
const DEFAULT_TIMEOUT_SECS: u64 = 120;

/// RAII 临时工作目录，离开作用域时自动清理
struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Result<Self> {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "planova_{}_{}_{}_{}",
            prefix,
            std::process::id(),
            nanos,
            seq
        ));
        std::fs::create_dir(&dir)
            .with_context(|| format!("创建 Bob 临时工作目录失败: {}", dir.display()))?;
        Ok(Self { path: dir })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BobStatus {
    pub available: bool,
    #[serde(default)]
    pub bundled: bool,
    pub binary_path: Option<String>,
    pub version: Option<String>,
    pub devices: Vec<String>,
    pub supports_gpu: bool,
    pub install_hint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BobPresetTemplate {
    pub id: String,
    pub name: String,
    pub category: String,
    pub description: String,
    pub default_material: String,
    pub script: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BobPartDiagnostic {
    #[serde(default)]
    pub faces: u64,
    #[serde(default)]
    pub watertight: bool,
    #[serde(default)]
    pub volume: f64,
    #[serde(default)]
    pub bbox_min: [f64; 3],
    #[serde(default)]
    pub bbox_max: [f64; 3],
    #[serde(default)]
    pub material: Option<String>,
    #[serde(default)]
    pub boundary_edges: u64,
    #[serde(default)]
    pub non_manifold_edges: u64,
    #[serde(default)]
    pub components: Option<u64>,
    #[serde(default)]
    pub genus: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
struct RawBobEvalJson {
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    elapsed_ms: u64,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    parts: HashMap<String, BobPartDiagnostic>,
    #[serde(default)]
    warnings: Vec<String>,
    #[serde(default)]
    log: Vec<String>,
    #[serde(default)]
    render: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BobEvalRequest {
    pub script: String,
    #[serde(default = "default_true")]
    pub export_glb: bool,
    #[serde(default = "default_true")]
    pub render_preview: bool,
    #[serde(default = "default_preview_w")]
    pub width: u32,
    #[serde(default = "default_preview_h")]
    pub height: u32,
    #[serde(default = "default_preview_spp")]
    pub spp: u32,
    #[serde(default = "default_true")]
    pub use_gpu: bool,
}

fn default_true() -> bool {
    true
}
fn default_preview_w() -> u32 {
    640
}
fn default_preview_h() -> u32 {
    420
}
fn default_preview_spp() -> u32 {
    24
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BobEvalResult {
    pub ok: bool,
    pub elapsed_ms: u64,
    pub error: Option<String>,
    pub parts: HashMap<String, BobPartDiagnostic>,
    pub warnings: Vec<String>,
    pub log: Vec<String>,
    pub render_stats: Option<String>,
    pub glb_bytes: Option<Vec<u8>>,
    pub preview_png_bytes: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BobPlacedModel {
    pub id: String,
    pub name: String,
    pub script: String,
    pub position_cad: [f64; 3],
    #[serde(default)]
    pub yaw_deg: f64,
    #[serde(default = "default_scale")]
    pub scale: f64,
    #[serde(default = "default_placed_mat")]
    pub material_preset: String,
}

fn default_scale() -> f64 {
    1.0
}
fn default_placed_mat() -> String {
    "walnut".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BobSceneRenderRequest {
    pub camera_pos_cad: [f64; 3],
    pub camera_target_cad: [f64; 3],
    pub focal_length_mm: f64,
    pub sun: SunState,
    #[serde(default)]
    pub show_ceiling: bool,
    #[serde(default = "default_true")]
    pub show_furniture: bool,
    #[serde(default = "default_render_w")]
    pub width: u32,
    #[serde(default = "default_render_h")]
    pub height: u32,
    #[serde(default = "default_render_spp")]
    pub spp: u32,
    #[serde(default = "default_true")]
    pub use_gpu: bool,
    /// "interior_daylight" | "clay_studio" | "warm_evening"
    #[serde(default = "default_style_mode")]
    pub style_mode: String,
    #[serde(default)]
    pub placed_models: Vec<BobPlacedModel>,
}

fn default_render_w() -> u32 {
    1280
}
fn default_render_h() -> u32 {
    854
}
fn default_render_spp() -> u32 {
    48
}
fn default_style_mode() -> String {
    "interior_daylight".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BobSceneRenderResult {
    pub png_bytes: Vec<u8>,
    pub elapsed_ms: u64,
    pub render_stats: Option<String>,
    pub pipe_script: String,
    pub warnings: Vec<String>,
}

fn sidecar_binary_filename() -> &'static str {
    if cfg!(windows) {
        "bob.exe"
    } else {
        "bob"
    }
}

fn host_sidecar_filename() -> Option<&'static str> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("bob-aarch64-apple-darwin")
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Some("bob-x86_64-apple-darwin")
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("bob-x86_64-unknown-linux-gnu")
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some("bob-aarch64-unknown-linux-gnu")
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some("bob-x86_64-pc-windows-msvc.exe")
    } else {
        None
    }
}

fn is_bundled_bob_path(path: &Path) -> bool {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            if path.parent() == Some(exe_dir) {
                return true;
            }
        }
    }
    path.components()
        .any(|c| c.as_os_str() == "binaries")
}

/// 定位本机 Bob 可执行文件（优先级：环境变量 > 打包内置 Sidecar > 开发目录 Sidecar > 系统安装 > PATH）
pub fn locate_bob(workspace_root: Option<&Path>) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    for env_key in ["PLANOVA_BOB_BIN", "BOB_BIN"] {
        if let Ok(val) = std::env::var(env_key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                candidates.push(PathBuf::from(trimmed));
            }
        }
    }

    // 1. Tauri 打包后与主程序同目录的内置 Sidecar（如 Planova Studio.app/Contents/MacOS/bob）
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            candidates.push(exe_dir.join(sidecar_binary_filename()));
            if let Some(triple_name) = host_sidecar_filename() {
                candidates.push(exe_dir.join(triple_name));
            }
        }
    }

    // 2. 开发工作区中的 Sidecar 目录与本地 bin 目录
    if let Some(root) = workspace_root {
        if let Some(triple_name) = host_sidecar_filename() {
            candidates.push(
                root.join("app")
                    .join("src-tauri")
                    .join("binaries")
                    .join(triple_name),
            );
        }
        candidates.push(root.join("bin").join(sidecar_binary_filename()));
    }

    // 3. 用户与系统常见安装路径
    if let Ok(home) = std::env::var("HOME") {
        candidates.push(
            PathBuf::from(&home)
                .join(".local")
                .join("bin")
                .join(sidecar_binary_filename()),
        );
        candidates.push(
            PathBuf::from(&home)
                .join(".bob")
                .join("bin")
                .join(sidecar_binary_filename()),
        );
    }
    candidates.push(PathBuf::from("/opt/homebrew/bin/bob"));
    candidates.push(PathBuf::from("/usr/local/bin/bob"));
    candidates.push(PathBuf::from("/usr/bin/bob"));

    for p in candidates {
        if p.is_file() {
            return Some(p);
        }
    }

    // 4. 回退到 PATH 查找
    if Command::new(sidecar_binary_filename())
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
    {
        return Some(PathBuf::from(sidecar_binary_filename()));
    }

    None
}

/// 检测本机 Bob 安装状态与加速设备（CPU / Apple Silicon Metal）
pub fn detect_bob(workspace_root: Option<&Path>) -> BobStatus {
    let install_hint = "运行 `./scripts/prepare-bob-sidecar.sh` 自动准备内置 Bob 引擎，或安装 https://github.com/Bndrwe/bob 后设置环境变量 PLANOVA_BOB_BIN".to_string();

    let Some(bin) = locate_bob(workspace_root) else {
        return BobStatus {
            available: false,
            bundled: false,
            binary_path: None,
            version: None,
            devices: Vec::new(),
            supports_gpu: false,
            install_hint,
        };
    };

    let bundled = is_bundled_bob_path(&bin);

    let version = Command::new(&bin)
        .arg("--version")
        .output()
        .ok()
        .and_then(|o| {
            let text = String::from_utf8_lossy(&o.stdout);
            text.lines().next().map(|l| l.trim().to_string())
        })
        .filter(|s| !s.is_empty());

    let devices: Vec<String> = Command::new(&bin)
        .arg("devices")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect()
        })
        .unwrap_or_default();

    let supports_gpu = devices.iter().any(|d| {
        let lower = d.to_ascii_lowercase();
        lower.starts_with("metal") || lower.starts_with("cuda") || lower.starts_with("optix")
    });

    BobStatus {
        available: true,
        bundled,
        binary_path: Some(bin.display().to_string()),
        version,
        devices,
        supports_gpu,
        install_hint,
    }
}

/// 内置参数化室内家具 / 软装 Bob-Pipe 模板（Z 向上、单位米）
pub fn builtin_presets() -> Vec<BobPresetTemplate> {
    vec![
        BobPresetTemplate {
            id: "walnut_coffee_table".to_string(),
            name: "现代胡桃木圆角茶几".to_string(),
            category: "客厅家具".to_string(),
            description: "1.20×0.65×0.42m 倒角胡桃木桌面配圆柱桌腿，带真实木纹拼板".to_string(),
            default_material: "walnut".to_string(),
            script: r#"# 现代胡桃木圆角茶几（单位：米，Z 向上）
w = 1.20
d = 0.65
h = 0.42

_leg = cyl(0.024, h - 0.03, z0=0, segs=24)
_top = box(w, d, 0.042, z0=h - 0.042) | bevel(vertical, 0.08, segs=8) | bevel(top_rim, 0.008, segs=3)
_shelf = box(w - 0.24, d - 0.20, 0.024, z0=0.14) | bevel(vertical, 0.05, segs=6)

coffee_table = _top
  | add(_shelf)
  | add(_leg, at=[(x, y, 0) for x in (-w * 0.40, w * 0.40) for y in (-d * 0.34, d * 0.34)])
  | mat("walnut", plank=0.14, roughness=0.42)
"#
            .to_string(),
        },
        BobPresetTemplate {
            id: "wabi_side_table".to_string(),
            name: "侘寂柱形石材边几".to_string(),
            category: "软装边几".to_string(),
            description: "Ø0.48×0.52m 微水泥/洞石雕塑感圆柱边几，适合沙发旁或床头".to_string(),
            default_material: "marble".to_string(),
            script: r#"# 侘寂柱形边几（单位：米，Z 向上）
_base = cone(0.18, 0.12, 0.26, z0=0, segs=48)
_neck = cone(0.12, 0.21, 0.22, z0=0.25, segs=48)
_top = cyl(0.24, 0.048, z0=0.46, segs=48) | bevel(top_rim, 0.012, segs=4)

side_table = _base
  | add(_neck)
  | add(_top)
  | mat("marble", color=(0.89, 0.86, 0.81), roughness=0.58)
"#
            .to_string(),
        },
        BobPresetTemplate {
            id: "brass_floor_lamp".to_string(),
            name: "极简黄铜落地灯".to_string(),
            category: "室内灯具".to_string(),
            description: "高 1.62m 大理石底座 + 细黄铜立杆 + 柔光织物圆锥灯罩".to_string(),
            default_material: "brass".to_string(),
            script: r#"# 极简黄铜落地灯（单位：米，Z 向上）
base = cyl(0.16, 0.036, z0=0, segs=48) | bevel(top_rim, 0.008, segs=4) | mat("marble", color=(0.91, 0.89, 0.86))
stem = cyl(0.011, 1.38, z0=0.03, segs=24) | mat("brass", roughness=0.28)
shade = cone(0.22, 0.13, 0.30, z0=1.32, segs=48) | shell(0.008, open_top=true)
  | mat("fabric", color=(0.96, 0.93, 0.86), emissive=(1.0, 0.88, 0.68), emission=0.45)
"#
            .to_string(),
        },
        BobPresetTemplate {
            id: "oak_dining_table".to_string(),
            name: "原木极简餐桌".to_string(),
            category: "餐厅家具".to_string(),
            description: "1.60×0.85×0.75m 橡木圆角长餐桌，支持四人至六人就餐".to_string(),
            default_material: "wood".to_string(),
            script: r#"# 原木极简餐桌（单位：米，Z 向上）
w = 1.60
d = 0.85
h = 0.75

_apron = box(w - 0.18, d - 0.16, 0.06, z0=h - 0.095)
_top = box(w, d, 0.04, z0=h - 0.04) | bevel(vertical, 0.06, segs=8) | bevel(top_rim, 0.006, segs=3)
_leg = box(0.055, 0.055, h - 0.035, z0=0) | bevel(vertical, 0.012, segs=4)

dining_table = _top
  | add(_apron)
  | add(_leg, at=[(x, y, 0) for x in (-w * 0.42, w * 0.42) for y in (-d * 0.38, d * 0.38)])
  | mat("wood", color=(0.76, 0.61, 0.44), plank=0.16, roughness=0.45)
"#
            .to_string(),
        },
        BobPresetTemplate {
            id: "lounge_chair".to_string(),
            name: "中古休闲单椅".to_string(),
            category: "客厅单椅".to_string(),
            description: "0.72×0.74×0.78m 实木框架配柔和米白布艺坐垫靠背".to_string(),
            default_material: "fabric".to_string(),
            script: r#"# 中古休闲单椅（单位：米，Z 向上）
_leg = cyl(0.022, 0.40, z0=0, segs=20)
frame = box(0.66, 0.64, 0.05, z0=0.36) | bevel(vertical, 0.04, segs=6)
  | add(_leg, at=[(x, y, 0) for x in (-0.28, 0.28) for y in (-0.26, 0.26)])
  | mat("walnut", roughness=0.42)
seat = box(0.62, 0.60, 0.13, z0=0.40) | bevel(all, 0.035, segs=4)
  | mat("fabric", color=(0.90, 0.87, 0.81), roughness=0.92)
back = box(0.62, 0.12, 0.34, z0=0.48) | move(0, -0.24, 0) | bevel(all, 0.035, segs=4)
  | mat("fabric", color=(0.90, 0.87, 0.81), roughness=0.92)
"#
            .to_string(),
        },
        BobPresetTemplate {
            id: "minimal_desk".to_string(),
            name: "极简学习书桌".to_string(),
            category: "书房家具".to_string(),
            description: "1.40×0.65×0.75m 悬挑桌面带抽屉盒，适配书房或卧室".to_string(),
            default_material: "wood".to_string(),
            script: r#"# 极简学习书桌（单位：米，Z 向上）
w = 1.40
d = 0.65
h = 0.75

_top = box(w, d, 0.036, z0=h - 0.036) | bevel(vertical, 0.03, segs=6) | bevel(top_rim, 0.005, segs=3)
_drawer = box(0.42, d - 0.08, 0.12, z0=h - 0.15) | move(w * 0.28, 0, 0)
_leg_l = box(0.045, d - 0.10, h - 0.03, z0=0) | move(-w * 0.45, 0, 0)
_leg_r = box(0.045, d - 0.10, h - 0.03, z0=0) | move(w * 0.45, 0, 0)

study_desk = _top
  | add(_drawer)
  | add(_leg_l)
  | add(_leg_r)
  | mat("wood", color=(0.79, 0.67, 0.52), plank=0.14, roughness=0.45)
"#
            .to_string(),
        },
    ]
}

/// 校验用户输入的 .pipe 脚本，防止通过文件加载原语读取宿主磁盘任意文件
pub fn validate_user_pipe_script(script: &str) -> Result<()> {
    if script.trim().is_empty() {
        bail!("Bob 脚本内容不能为空");
    }
    if script.len() > MAX_USER_SCRIPT_BYTES {
        bail!(
            "Bob 脚本大小超出上限（最大 {} KB）",
            MAX_USER_SCRIPT_BYTES / 1024
        );
    }

    // 逐行剥离注释后检查文件系统读取相关调用
    let forbidden_tokens = [
        "load(",
        "import(",
        "hdri=",
        "texture=",
        "rough_tex=",
        "bump_tex=",
        "normal_tex=",
        "clearcoat_tex=",
    ];
    for (idx, line) in script.lines().enumerate() {
        let code = line.split('#').next().unwrap_or("");
        let compact: String = code
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
            .to_ascii_lowercase();
        for tok in forbidden_tokens {
            if compact.contains(tok) {
                bail!(
                    "出于沙箱安全策略，第 {} 行禁止使用外部文件加载指令 `{}`",
                    idx + 1,
                    tok
                );
            }
        }
    }
    Ok(())
}

/// 带超时控制执行子进程，避免复杂脚本卡死桌面端
fn run_command_with_timeout(mut cmd: Command, timeout: Duration) -> Result<std::process::Output> {
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().context("启动 bob 进程失败")?;
    let start = Instant::now();

    loop {
        if let Some(_status) = child.try_wait().context("等待 bob 进程失败")? {
            return child.wait_with_output().context("读取 bob 输出失败");
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            bail!("bob 执行超时（超过 {} 秒），已自动终止", timeout.as_secs());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// 从 stdout 解析 Bob `--json` 输出（过滤可能夹杂的非 JSON 日志行）
fn parse_bob_json(stdout: &str) -> Result<RawBobEvalJson> {
    if let Ok(parsed) = serde_json::from_str::<RawBobEvalJson>(stdout.trim()) {
        return Ok(parsed);
    }
    for line in stdout.lines().rev() {
        let t = line.trim();
        if t.starts_with('{') && t.ends_with('}') {
            if let Ok(parsed) = serde_json::from_str::<RawBobEvalJson>(t) {
                return Ok(parsed);
            }
        }
    }
    bail!(
        "无法解析 bob JSON 输出: {}",
        stdout.trim().chars().take(400).collect::<String>()
    )
}

/// 执行用户 `.pipe` 脚本，返回结构化拓扑诊断、GLB 模型字节流与可选光追预览图
pub fn eval_bob_script(
    req: &BobEvalRequest,
    workspace_root: Option<&Path>,
) -> Result<BobEvalResult> {
    validate_user_pipe_script(&req.script)?;

    let status = detect_bob(workspace_root);
    let bin = status
        .binary_path
        .as_deref()
        .ok_or_else(|| anyhow::anyhow!("未检测到 bob 可执行文件。{}", status.install_hint))?;

    let tmp = TempDirGuard::new("bob_eval")?;
    let script_path = tmp.path().join("model.pipe");
    let glb_path = tmp.path().join("model.glb");
    let png_path = tmp.path().join("preview.png");

    // 若脚本没有显式 render(...) 且要求渲染预览，附加基础预览参数确保渲染快速干净
    let mut full_script = req.script.clone();
    if req.render_preview && !script_contains_call(&req.script, "render") && !script_contains_call(&req.script, "photo") {
        let w = req.width.clamp(160, 2048);
        let h = req.height.clamp(120, 1536);
        let spp = req.spp.clamp(4, 256);
        let _ = writeln!(
            full_script,
            "\nrender(size=({}, {}), spp={}, denoise=true, tonemap=\"aces\")",
            w, h, spp
        );
    }
    std::fs::write(&script_path, &full_script).context("写入临时 .pipe 脚本失败")?;

    let mut cmd = Command::new(bin);
    cmd.current_dir(tmp.path())
        .arg("eval")
        .arg("--json")
        .arg("--scene");

    if status.supports_gpu {
        cmd.arg(if req.use_gpu { "--gpu" } else { "--cpu" });
    }
    if req.export_glb {
        cmd.arg("--out").arg(&glb_path);
    }
    if req.render_preview {
        cmd.arg("--render").arg(&png_path);
        cmd.arg("--size")
            .arg(format!("{}x{}", req.width.clamp(160, 2048), req.height.clamp(120, 1536)));
        cmd.arg("--spp").arg(req.spp.clamp(4, 256).to_string());
    }
    cmd.arg(&script_path);

    let output = run_command_with_timeout(cmd, Duration::from_secs(DEFAULT_TIMEOUT_SECS))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    let parsed = match parse_bob_json(&stdout) {
        Ok(p) => p,
        Err(_) => {
            let msg = if !stderr.trim().is_empty() {
                stderr.trim().to_string()
            } else {
                stdout.trim().to_string()
            };
            return Ok(BobEvalResult {
                ok: false,
                elapsed_ms: 0,
                error: Some(if msg.is_empty() {
                    format!("bob 进程异常退出: {:?}", output.status.code())
                } else {
                    msg
                }),
                parts: HashMap::new(),
                warnings: Vec::new(),
                log: Vec::new(),
                render_stats: None,
                glb_bytes: None,
                preview_png_bytes: None,
            });
        }
    };

    let glb_bytes = if req.export_glb && glb_path.is_file() {
        std::fs::read(&glb_path).ok()
    } else {
        None
    };
    let preview_png_bytes = if req.render_preview && png_path.is_file() {
        std::fs::read(&png_path).ok()
    } else {
        None
    };

    Ok(BobEvalResult {
        ok: parsed.ok,
        elapsed_ms: parsed.elapsed_ms,
        error: parsed.error,
        parts: parsed.parts,
        warnings: parsed.warnings,
        log: parsed.log,
        render_stats: parsed.render,
        glb_bytes,
        preview_png_bytes,
    })
}

fn script_contains_call(script: &str, fn_name: &str) -> bool {
    let needle = format!("{}(", fn_name);
    script.lines().any(|line| {
        let code = line.split('#').next().unwrap_or("");
        let compact: String = code.chars().filter(|c| !c.is_whitespace()).collect();
        compact.contains(&needle)
    })
}

/// 将 36mm 全画幅等效焦距与宽高比换算为 Bob / Three.js 的垂直视场角（度）
pub fn focal_length_to_vfov_deg(focal_length_mm: f64, width: u32, height: u32) -> f64 {
    let focal = focal_length_mm.clamp(10.0, 200.0);
    let aspect = (width.max(1) as f64) / (height.max(1) as f64);
    // 与 Three.js PerspectiveCamera(filmGauge = 36) 保持一致
    let film_height = 36.0 / aspect.max(1.0);
    (2.0 * (film_height / (2.0 * focal)).atan())
        .to_degrees()
        .clamp(12.0, 120.0)
}

/// 将 Planova 太阳方位角/高度角转换为 CAD/Bob Z-up 坐标系中指向太阳的单位向量
pub fn sun_state_to_bob_dir(sun: &SunState) -> [f64; 3] {
    let az = sun.azimuth_deg.to_radians();
    let alt = sun.altitude_deg.clamp(4.0, 88.0).to_radians();
    [alt.cos() * az.sin(), -alt.cos() * az.cos(), alt.sin()]
}

/// 将若干 MeshChunk 合并序列化为 Z-up 波前 OBJ 文本（带法线与 UV）
pub fn write_chunks_as_obj(chunks: &[&MeshChunk]) -> String {
    let mut out = String::with_capacity(chunks.len() * 1024);
    let mut v_offset: u32 = 1;

    for chunk in chunks {
        let vert_count = chunk.positions.len() / 3;
        if vert_count == 0 || chunk.indices.len() < 3 {
            continue;
        }
        let has_normals = chunk.normals.len() == chunk.positions.len();
        let has_uvs = chunk.uvs.len() == vert_count * 2;

        let _ = writeln!(out, "o {}", chunk.element_id);
        for i in 0..vert_count {
            let x = chunk.positions[i * 3];
            let y = chunk.positions[i * 3 + 1];
            let z = chunk.positions[i * 3 + 2];
            let _ = writeln!(out, "v {:.5} {:.5} {:.5}", x, y, z);
        }
        if has_uvs {
            for i in 0..vert_count {
                let u = chunk.uvs[i * 2];
                let v = chunk.uvs[i * 2 + 1];
                let _ = writeln!(out, "vt {:.5} {:.5}", u, v);
            }
        }
        if has_normals {
            for i in 0..vert_count {
                let nx = chunk.normals[i * 3];
                let ny = chunk.normals[i * 3 + 1];
                let nz = chunk.normals[i * 3 + 2];
                let _ = writeln!(out, "vn {:.5} {:.5} {:.5}", nx, ny, nz);
            }
        }

        for tri in chunk.indices.chunks_exact(3) {
            let a = tri[0] + v_offset;
            let b = tri[1] + v_offset;
            let c = tri[2] + v_offset;
            if has_uvs && has_normals {
                let _ = writeln!(out, "f {a}/{a}/{a} {b}/{b}/{b} {c}/{c}/{c}");
            } else if has_normals {
                let _ = writeln!(out, "f {a}//{a} {b}//{b} {c}//{c}");
            } else {
                let _ = writeln!(out, "f {a} {b} {c}");
            }
        }
        v_offset += vert_count as u32;
    }

    out
}

fn material_bucket_for_chunk(chunk: &MeshChunk) -> &'static str {
    match chunk.category.as_str() {
        "floor" => "floor",
        "ceiling" => "ceiling",
        "glass" => "glass",
        "frame" => {
            if chunk.material_key.contains("wood") || chunk.material_key.contains("door") {
                "door_wood"
            } else {
                "metal_frame"
            }
        }
        "rug" => "furn_rug",
        "structural_column" | "beam" | "flue" | "lintel" | "bay_window_sill" | "bay_window_soffit"
        | "window_sill" | "ac_ledge" | "wall" => "wall",
        _ => match chunk.material_key.as_str() {
            "door_wood_matte" => "door_wood",
            "furn_bed" | "furn_sofa" => "furn_fabric",
            "furn_table" | "furn_cabinet" | "furn_nightstand" => "furn_wood",
            "furn_bath" | "furn_appliance" => "furn_ceramic",
            "furn_curtain" => "furn_curtain",
            "furn_rug" => "furn_rug",
            _ => "furn_other",
        },
    }
}

fn bob_material_expr(bucket: &str, style_mode: &str) -> &'static str {
    if style_mode == "clay_studio" {
        return match bucket {
            "glass" => r#"mat("glass", color=(0.94, 0.97, 1.0), ior=1.45, roughness=0.04)"#,
            "metal_frame" => r#"mat("aluminum", color=(0.30, 0.32, 0.35), metallic=0.6, roughness=0.4)"#,
            "floor" => r#"mat("clay", color=(0.82, 0.80, 0.77), roughness=0.88)"#,
            _ => r#"mat("clay", color=(0.93, 0.92, 0.90), roughness=0.90, round=0.004)"#,
        };
    }

    match bucket {
        "wall" => r#"mat("clay", color=(0.94, 0.92, 0.89), roughness=0.88, round=0.004)"#,
        "ceiling" => r#"mat("clay", color=(0.96, 0.96, 0.95), roughness=0.92)"#,
        "floor" => r#"mat("wood", color=(0.76, 0.62, 0.45), roughness=0.46, plank=0.14)"#,
        "metal_frame" => r#"mat("aluminum", color=(0.18, 0.19, 0.21), metallic=0.85, roughness=0.35)"#,
        "door_wood" => r#"mat("walnut", color=(0.66, 0.52, 0.38), roughness=0.48)"#,
        "glass" => r#"mat("glass", color=(0.96, 0.99, 1.0), ior=1.5, roughness=0.02)"#,
        "furn_fabric" => r#"mat("fabric", color=(0.89, 0.85, 0.79), roughness=0.92, sheen=0.45)"#,
        "furn_wood" => r#"mat("walnut", color=(0.56, 0.42, 0.30), roughness=0.44)"#,
        "furn_ceramic" => r#"mat("ceramic", color=(0.95, 0.95, 0.96), roughness=0.16)"#,
        "furn_curtain" => r#"mat("fabric", color=(0.95, 0.93, 0.89), roughness=0.90, alpha=0.74)"#,
        "furn_rug" => r#"mat("fabric", color=(0.78, 0.74, 0.68), roughness=0.96)"#,
        _ => r#"mat("clay", color=(0.86, 0.84, 0.80), roughness=0.78)"#,
    }
}

fn sanitize_material_preset(preset: &str) -> &'static str {
    match preset.trim().to_ascii_lowercase().as_str() {
        "walnut" => "walnut",
        "wood" => "wood",
        "marble" => "marble",
        "brass" => "brass",
        "steel" => "steel",
        "aluminum" => "aluminum",
        "ceramic" => "ceramic",
        "fabric" => "fabric",
        "glass" => "glass",
        "concrete" => "concrete",
        "leather" => "leather",
        _ => "walnut",
    }
}

/// 将当前 Planova 3D 室内场景（户型 + 门窗 + 家具 + 已放置的 Bob 模型）通过 Bob 物理光追渲染成 PNG
pub fn render_scene_with_bob(
    req: &BobSceneRenderRequest,
    meshes: &[MeshChunk],
    workspace_root: Option<&Path>,
) -> Result<BobSceneRenderResult> {
    let status = detect_bob(workspace_root);
    let bin = status
        .binary_path
        .as_deref()
        .ok_or_else(|| anyhow::anyhow!("未检测到 bob 可执行文件。{}", status.install_hint))?;

    let tmp = TempDirGuard::new("bob_scene")?;

    // 1. 按材质桶分组导出 OBJ（Z 向上，米）
    let mut buckets: HashMap<&'static str, Vec<&MeshChunk>> = HashMap::new();
    for chunk in meshes {
        if chunk.category == "ceiling" && !req.show_ceiling {
            continue;
        }
        if !req.show_furniture && (chunk.category == "furniture" || chunk.category == "rug") {
            continue;
        }
        let bucket = material_bucket_for_chunk(chunk);
        buckets.entry(bucket).or_default().push(chunk);
    }

    if buckets.is_empty() && req.placed_models.is_empty() {
        bail!("当前场景没有任何可渲染的几何网格，请先导入 DXF 图纸");
    }

    let mut pipe = String::with_capacity(4096);
    let _ = writeln!(pipe, "# Generated by Planova Studio -> Bob Path Tracer");

    let mut bucket_keys: Vec<&'static str> = buckets.keys().copied().collect();
    bucket_keys.sort_unstable();

    for key in bucket_keys {
        let chunks = &buckets[key];
        let obj_text = write_chunks_as_obj(chunks);
        if obj_text.trim().is_empty() {
            continue;
        }
        let obj_filename = format!("grp_{}.obj", key);
        std::fs::write(tmp.path().join(&obj_filename), obj_text)
            .with_context(|| format!("写入场景网格 {} 失败", obj_filename))?;
        let mat_expr = bob_material_expr(key, &req.style_mode);
        let _ = writeln!(
            pipe,
            "grp_{} = load(\"{}\") | {}",
            key, obj_filename, mat_expr
        );
    }

    // 2. 将用户通过 Bob 建模并放置到视口的自定义模型导出为独立 OBJ 并按位姿加载进渲染场景
    for (idx, placed) in req.placed_models.iter().enumerate() {
        validate_user_pipe_script(&placed.script)?;
        let model_pipe = tmp.path().join(format!("placed_{}.pipe", idx));
        let model_obj = tmp.path().join(format!("placed_{}.obj", idx));
        std::fs::write(&model_pipe, &placed.script)?;

        let mut sub_cmd = Command::new(bin);
        sub_cmd
            .current_dir(tmp.path())
            .arg("eval")
            .arg("--scene")
            .arg("--out")
            .arg(&model_obj)
            .arg(&model_pipe);
        let sub_out = run_command_with_timeout(sub_cmd, Duration::from_secs(45))?;
        if sub_out.status.success() && model_obj.is_file() {
            let s = placed.scale.clamp(0.05, 20.0);
            let mat = sanitize_material_preset(&placed.material_preset);
            let [px, py, pz] = placed.position_cad;
            let _ = writeln!(
                pipe,
                "placed_{idx} = load(\"placed_{idx}.obj\") | scale({s:.4}) | rot(0, 0, {yaw:.2}) | move({px:.4}, {py:.4}, {pz:.4}) | mat(\"{mat}\")",
                idx = idx,
                s = s,
                yaw = placed.yaw_deg,
                px = px,
                py = py,
                pz = pz,
                mat = mat
            );
        }
    }

    // 3. 配置物理天空、太阳与室内柔光环境
    let sun_dir = sun_state_to_bob_dir(&req.sun);
    let cam = req.camera_pos_cad;
    let tgt = req.camera_target_cad;

    match req.style_mode.as_str() {
        "warm_evening" => {
            let _ = writeln!(
                pipe,
                "world(physical=3.5, sun=({:.4}, {:.4}, {:.4}), strength=0.35)",
                sun_dir[0], sun_dir[1], 0.14
            );
            let _ = writeln!(
                pipe,
                "light(\"area\", at=({:.3}, {:.3}, {:.3}), look=({:.3}, {:.3}, {:.3}), color=(1.0, 0.86, 0.68), power=160, size=(1.6, 1.6))",
                (cam[0] + tgt[0]) * 0.5,
                (cam[1] + tgt[1]) * 0.5,
                2.55,
                tgt[0],
                tgt[1],
                0.6
            );
        }
        "clay_studio" => {
            let _ = writeln!(
                pipe,
                "world(top=(0.88, 0.91, 0.96), horizon=(0.95, 0.95, 0.96), bottom=(0.70, 0.70, 0.72), strength=0.85, sun=({:.4}, {:.4}, {:.4}), sun_strength=3.2)",
                sun_dir[0], sun_dir[1], sun_dir[2]
            );
        }
        _ => {
            // interior_daylight: 物理天光 + 柔和室内补光避免纯室内暗角过黑
            let _ = writeln!(
                pipe,
                "world(physical=2.0, sun=({:.4}, {:.4}, {:.4}))",
                sun_dir[0], sun_dir[1], sun_dir[2]
            );
            if req.show_ceiling {
                let _ = writeln!(
                    pipe,
                    "light(\"area\", at=({:.3}, {:.3}, {:.3}), look=({:.3}, {:.3}, {:.3}), color=(1.0, 0.96, 0.90), power=95, size=(1.8, 1.8))",
                    (cam[0] + tgt[0]) * 0.5,
                    (cam[1] + tgt[1]) * 0.5,
                    2.58,
                    tgt[0],
                    tgt[1],
                    0.7
                );
            }
        }
    }

    let width = req.width.clamp(320, 2560);
    let height = req.height.clamp(240, 1600);
    let spp = req.spp.clamp(8, 256);
    let vfov = focal_length_to_vfov_deg(req.focal_length_mm, width, height);

    let _ = writeln!(
        pipe,
        "camera(({:.4}, {:.4}, {:.4}), ({:.4}, {:.4}, {:.4}), fov={:.2})",
        cam[0], cam[1], cam[2], tgt[0], tgt[1], tgt[2], vfov
    );
    let _ = writeln!(
        pipe,
        "render(size=({}, {}), spp={}, bounces=8, denoise=true, ground=false, tonemap=\"aces\")",
        width, height, spp
    );

    let scene_pipe_path = tmp.path().join("scene.pipe");
    let render_png_path = tmp.path().join("render.png");
    std::fs::write(&scene_pipe_path, &pipe).context("写入场景 .pipe 文件失败")?;

    let mut cmd = Command::new(bin);
    cmd.current_dir(tmp.path())
        .arg("eval")
        .arg("--json")
        .arg("--scene")
        .arg("--render")
        .arg(&render_png_path);
    if status.supports_gpu {
        cmd.arg(if req.use_gpu { "--gpu" } else { "--cpu" });
    }
    cmd.arg(&scene_pipe_path);

    let output = run_command_with_timeout(cmd, Duration::from_secs(DEFAULT_TIMEOUT_SECS))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    let parsed = parse_bob_json(&stdout).with_context(|| {
        format!(
            "Bob 场景渲染失败: {}",
            if !stderr.trim().is_empty() {
                stderr.trim()
            } else {
                stdout.trim()
            }
        )
    })?;

    if !parsed.ok {
        bail!(
            "Bob 场景渲染报错: {}",
            parsed.error.unwrap_or_else(|| "unknown error".to_string())
        );
    }

    let png_bytes = std::fs::read(&render_png_path)
        .context("Bob 执行成功但未生成渲染图片 render.png")?;

    Ok(BobSceneRenderResult {
        png_bytes,
        elapsed_ms: parsed.elapsed_ms,
        render_stats: parsed.render,
        pipe_script: pipe,
        warnings: parsed.warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_file_access_in_user_pipe_scripts() {
        assert!(validate_user_pipe_script("a = box(1, 1, 1) | mat(\"walnut\")").is_ok());
        assert!(validate_user_pipe_script("# load(\"/etc/passwd\") comment is fine\na = box(1)").is_ok());
        assert!(validate_user_pipe_script("a = load(\"/etc/passwd\")").is_err());
        assert!(validate_user_pipe_script("a = import(\"secret.obj\")").is_err());
        assert!(validate_user_pipe_script("world(hdri=\"/etc/hosts\")").is_err());
        assert!(validate_user_pipe_script("a = box(1) | mat(\"wood\", texture=\"/tmp/a.png\")").is_err());
        assert!(validate_user_pipe_script("   ").is_err());
    }

    #[test]
    fn computes_fov_and_sun_vectors_consistently() {
        // 36mm horizontal sensor on 3:2 landscape -> film_height = 24mm; 24mm lens -> vfov ~ 53.13 deg
        let vfov = focal_length_to_vfov_deg(24.0, 1536, 1024);
        assert!((vfov - 53.13).abs() < 0.2, "got vfov={vfov}");

        let sun = SunState {
            azimuth_deg: 180.0,
            altitude_deg: 30.0,
            color_temp_k: 5200.0,
        };
        let d = sun_state_to_bob_dir(&sun);
        assert!(d[0].abs() < 1e-6);
        assert!((d[1] - 30.0_f64.to_radians().cos()).abs() < 1e-6);
        assert!((d[2] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn serializes_mesh_chunk_to_valid_obj() {
        let chunk = MeshChunk {
            element_id: "W-001".to_string(),
            category: "wall".to_string(),
            material_key: "wall_latex_pearl_white".to_string(),
            semantic_id: 1,
            positions: vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            normals: vec![0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0],
            uvs: vec![0.0, 0.0, 1.0, 0.0, 0.0, 1.0],
            indices: vec![0, 1, 2],
        };
        let obj = write_chunks_as_obj(&[&chunk]);
        assert!(obj.contains("o W-001"));
        assert!(obj.contains("f 1/1/1 2/2/2 3/3/3"));
    }

    #[test]
    fn evaluates_builtin_presets_when_bob_installed() {
        let status = detect_bob(None);
        if !status.available {
            return; // CI without bob binary skips gracefully
        }
        for preset in builtin_presets() {
            let res = eval_bob_script(
                &BobEvalRequest {
                    script: preset.script,
                    export_glb: true,
                    render_preview: false,
                    width: 320,
                    height: 240,
                    spp: 8,
                    use_gpu: status.supports_gpu,
                },
                None,
            )
            .expect("eval preset");
            assert!(res.ok, "preset {} failed: {:?}", preset.id, res.error);
            assert!(
                res.glb_bytes.as_ref().map(|b| b.len()).unwrap_or(0) > 256,
                "preset {} should emit non-empty GLB",
                preset.id
            );
        }
    }

    #[test]
    fn renders_scene_with_placed_bob_model_end_to_end() {
        let status = detect_bob(None);
        if !status.available {
            return;
        }
        // Build a minimal floor + wall chunk in Z-up meters
        let floor = MeshChunk {
            element_id: "FLOOR-001".to_string(),
            category: "floor".to_string(),
            material_key: "floor_oak_herringbone".to_string(),
            semantic_id: 2,
            positions: vec![
                -2.0, -2.0, 0.0, 2.0, -2.0, 0.0, 2.0, 2.0, 0.0, -2.0, 2.0, 0.0,
            ],
            normals: vec![
                0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0,
            ],
            uvs: vec![0.0, 0.0, 4.0, 0.0, 4.0, 4.0, 0.0, 4.0],
            indices: vec![0, 1, 2, 0, 2, 3],
        };
        let preset = builtin_presets().remove(0);
        let req = BobSceneRenderRequest {
            camera_pos_cad: [2.4, -2.8, 1.6],
            camera_target_cad: [0.0, 0.0, 0.35],
            focal_length_mm: 28.0,
            sun: SunState::default(),
            show_ceiling: false,
            show_furniture: true,
            width: 480,
            height: 320,
            spp: 12,
            use_gpu: status.supports_gpu,
            style_mode: "interior_daylight".to_string(),
            placed_models: vec![BobPlacedModel {
                id: "m1".to_string(),
                name: preset.name,
                script: preset.script,
                position_cad: [0.0, 0.0, 0.0],
                yaw_deg: 15.0,
                scale: 1.0,
                material_preset: preset.default_material,
            }],
        };
        let rendered =
            render_scene_with_bob(&req, &[floor], None).expect("end-to-end bob scene render");
        // Verify PNG magic signature
        assert!(rendered.png_bytes.len() > 1024);
        assert_eq!(&rendered.png_bytes[..8], b"\x89PNG\r\n\x1a\n");
    }
}
