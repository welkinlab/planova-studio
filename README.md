# Planova Studio — 图境 AI 空间设计工作室

[![CI](https://github.com/welkinlab/planova-studio/actions/workflows/ci.yml/badge.svg)](https://github.com/welkinlab/planova-studio/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-2024%20Edition-orange.svg)](https://www.rust-lang.org/)
[![Tauri](https://img.shields.io/badge/Tauri-v2-24C8DB.svg)](https://v2.tauri.app/)

**Planova Studio** 是一款基于 **Rust + Tauri v2 + React + Three.js** 构建的桌面端 CAD 转 3D 室内空间白模与 AI 辅助渲染工作台，内置 **[Bob](https://github.com/Bndrwe/bob)** 物理路径追踪与 `.pipe` 参数化建模引擎（支持 Tauri Sidecar 零安装打包，双击即用）。

它专注于将国内家装常见 **天正 T3 `.dxf` / `.dwg` 施工图** 高精度解析为无重叠的 3D 室内建筑空间模型，同时内置 **现代一室一厅 3D 样板房**（无图纸也能直接上手），支持顶视交互修墙开洞、3D 摆件直接地面拖放、3D 尺子测距、两点透视摄影取景、4 通道 AI 参照图导出以及一键本地物理光追渲染。

---

## 核心特性

### 1. 高精度 CAD（DXF / DWG）室内解析引擎 (`cad-import`)
- **中文天正 T3 图纸适配**：自动编码探测（UTF-8 / GBK / GB18030）、图层语义自动归类（墙体、门窗、飘窗、窗帘、构造柱、家具、标注等）。
- **多子图框发现 & ROI 块剪枝**：支持多图框施工图自动识别与空间 R-Tree 加速，CLI 工具 `cad-inspect` 可直接输出诊断报告与 JSON。
- **6 类建筑构造精准建模**：区分普通隔墙、承重剪力墙/构造柱、顶面结构梁、门窗过梁、烟道/包立管、飘窗台板/降板及室外空调板，并按真实户型阶梯/L 型边界贴合生成地板与顶板轮廓。
- **CAD 图例切片库**：按块定义矢量切割并归类所有门窗与家具图例，点击任意图例即可瞬移定位至 3D 视口。
- **原生 `.dwg` 支持**：检测本机 LibreDWG (`dwg2dxf`) 时自动完成隔离临时目录转换导入。

### 2. 直观高效的 3D 室内空间工作台 (`interior-model` + `mesh-gen` + `Three.js`)
- **纯净启动与内置样板房**：未打开图纸时自动收起空白侧栏，支持直接导入 `.dxf`/`.dwg` 或一键打开内置现代一室一厅 3D 样板房。
- **零重叠多边形墙体与交互修图**：基于 `earcutr` 精确挖空墙体闭合环，支持沿墙自动切出门窗洞口、真实开启方向门扇与通透玻璃窗；在顶视平面支持端点吸附与正交补画墙体、房门、窗户、推拉门及删除构件，内置原子事务型 `Undo / Redo`。
- **一键视觉模式 & 3D 尺子测距 (`M`)**：左侧支持「白模效果 / 透视看图 / 结构核查」一键切换；底部内置 `测距 M` 工具，点击任意两点即可在 3D 空间悬浮显示精确净距与 `ΔX / ΔY`（单位：米）。
- **建筑摄影相机与高效导航**：36mm 全画幅等效焦段（16/20/24/28/35/50mm）、严格两点透视（竖线垂直 + 竖向移轴）、按实际户型自动对焦的鸟瞰/客厅/主卧快捷机位、WASD 第一人称漫游、平面小地图点击瞬移、`⌘K` 快速命令面板与 `Tab` 全屏禅模式。

### 3. 内置 Bob 物理光追与直接拖放参数化家具 (`bob-bridge`)
- **6 套简图插画家具卡片 + 3D 直接拖放**：内置 6 套参数化 `.pipe` 室内家具模板（现代胡桃木圆角茶几、侘寂柱形石材边几、极简黄铜落地灯、原木极简餐桌、中古休闲单椅、极简学习书桌），一键生成 GLB 放入当前视角中心，支持 3D 选中光环、地面 5cm 磁吸拖拽（按住 `Shift` 取消吸附）、浮动快捷条（旋转/复制/聚焦/删除）及折叠式 `.pipe` 专业脚本编辑器。
- **一键本地物理光追渲染**：将户型网格、玻璃、原有家具及已摆放的 Bob 摆件导出为 Z 向上 OBJ，精确同步 Planova 相机位姿、FOV 与太阳角，支持「自然采光 / 纯净白模 / 暖调黄昏」三种氛围、历史成图对比缩略条与一键保存图片（Apple Silicon 原生 **Metal GPU 硬件光追**，单帧 24spp 仅数十毫秒级）。
- **统一渲染面板（本地光追 + AI 4 通道）**：同一面板内无缝切换本地光追与 4 通道 AI 参照图（`Clay` / `Depth` / `Lineart` / `Segment` + 结构化 `prompt.txt`）。

---

## 架构与目录结构

```text
planova-studio/
├── app/                              # Tauri v2 桌面端应用
│   ├── src/                          # React 19 + TypeScript + Three.js 前端
│   │   ├── api/                      # Tauri IPC / 浏览器预览双端适配层及单测
│   │   ├── viewport/                 # 3D 视口、GTAO、GLTFLoader、地面拖拽、3D 测距、4通道导出
│   │   └── components/               # 摆件库、渲染出图、命令面板、小地图、图例库、SVG 图标及单测
│   ├── src-tauri/                    # Tauri Rust 宿主、IPC 命令与 binaries/ Sidecar 目录
│   └── vitest.config.ts              # Vitest + Testing Library 前端测试配置
├── crates/
│   ├── arch-schema/                  # 统一数据契约（Z 向上、右手系、单位米）
│   ├── cad-import/                   # DXF/DWG 解析、墙体/门窗拓扑提取与 cad-inspect CLI
│   ├── interior-model/               # 事务式编辑命令与 Undo/Redo 状态库
│   ├── mesh-gen/                     # earcutr 墙体/板片拉伸与家具特征白模网格生成
│   ├── bob-bridge/                   # Bob 引擎发现、OBJ/pipe 场景导出、沙箱评估与光追桥接
│   ├── image-gen/                    # 室内摄影 Prompt 组装器
│   ├── ai-agent/                     # 面向大模型的紧凑室内场景摘要
│   └── project-store/                # 工程目录持久化读写
├── assets/materials/                 # 默认室内材质与语义配色词典
├── scripts/
│   ├── prepare-bob-sidecar.sh        # 自动准备并校验对应平台的 Bob Sidecar 二进制
│   ├── install-bob-macos.sh          # Apple Silicon 编译安装原生 Metal 版 bob
│   ├── e2e-ego.sh                    # 基于 ego-browser 的自动化 E2E 与 1024px 防重叠校验
│   └── verify.sh                     # L1–L4 一键标准测试与发版验收脚本
├── TESTING.md                        # L1–L4 标准测试流程文档
├── SECURITY.md                       # 安全架构与漏洞披露说明
├── CONTRIBUTING.md                   # 开发与贡献指南
├── CHANGELOG.md                      # 版本变更记录
└── .github/workflows/ci.yml          # GitHub Actions 自动化构建与测试
```

### 坐标系约定
- **Rust 内核 / CAD / Bob-Pipe**：**Z 向上**、右手坐标系、单位 **米（m）**
- **Three.js / glTF (GLB)**：**Y 向上**、右手坐标系、单位 **米（m）**，CAD 坐标 `(x, y, z)` 映射为 Three.js `(x, z, -y)`

---

## 快速开始

### 环境依赖
- **Rust**：1.85+（Workspace 使用 Rust 2024 Edition）
- **Node.js & pnpm**：Node 20+、`pnpm` 9+
- **Tauri v2 系统依赖**：参考 [Tauri Prerequisites](https://v2.tauri.app/start/prerequisites/)
- **可选（直接导入 `.dwg`）**：`brew install libredwg`（提供 `dwg2dxf`）

### 1. 安装依赖、准备内置 Bob 并启动开发

```bash
# 安装前端依赖
cd app && pnpm install

# 自动准备当前平台的 Bob Sidecar 并启动 Tauri 开发模式
pnpm tauri:dev
```

### 2. 打包开箱即用的桌面应用（自带 Bob Sidecar，双击即用）

```bash
cd app

# 仅打包 macOS .app（体积约 13.7 MiB，已内置 1.6 MiB 原生 bob-metal）
pnpm tauri:build:app

# 打包完整安装包（macOS .app + .dmg / Linux AppImage + deb）
pnpm tauri:build
```

打包脚本会自动调用 `scripts/prepare-bob-sidecar.sh` 准备对应目标架构的 `app/src-tauri/binaries/bob-<triple>` 并打入应用包（macOS 位于 `Planova Studio.app/Contents/MacOS/bob`），终端用户双击运行即可直接使用 Bob 物理光追与 `.pipe` 建模，无需额外安装任何依赖或 Docker：
- **Apple Silicon macOS (`aarch64-apple-darwin`)**：自动编译/复用原生 **Metal GPU 光追版 `bob-metal`**（需要 Xcode Command Line Tools、Python 3.9+ 与 Rust）。
- **Linux x86_64 (`x86_64-unknown-linux-gnu`)**：自动从 [Bndrwe/bob Releases](https://github.com/Bndrwe/bob/releases/latest) 下载官方静态二进制并校验 `SHA256SUMS`。
- 如需手动指定外部二进制路径，可设置环境变量 `export PLANOVA_BOB_BIN=/path/to/bob`。

### 3. 使用 `cad-inspect` 命令行工具诊断 DXF 图纸

```bash
# 列出图纸中检测到的候选子图框
cargo run --release -p cad-import --bin cad-inspect -- path/to/floorplan.dxf --list-sheets

# 输出墙体/门窗/家具识别报告并导出 JSON
cargo run --release -p cad-import --bin cad-inspect -- path/to/floorplan.dxf --out result.json
```

---

## 常用快捷键

| 快捷键 | 功能 |
| :--- | :--- |
| `Cmd/Ctrl + K` | 打开快速命令面板（模糊搜索全部视角、工具与命令） |
| `Tab` | 全屏 3D 禅模式（一键收放双侧栏） |
| `[` / `]` | 单独展开 / 收起左侧或右侧面板 |
| `0` / `1` / `F` | 顶视平面绘制 / 3D 鸟瞰全景 / 居中适配全屋 |
| `2` / `3` | 智能跳转至客厅 / 主卧人视角 |
| `V` / `Esc` | 返回浏览模式 / 取消当前绘制或选中 |
| `W` / `N` / `D` | 补画墙体 / 补画窗户 / 补画房门 |
| `M` | 3D 尺子测距工具 |
| `X` | 删除构件模式 |
| `R` / `Shift + R` | 将已选中的 3D 摆件顺/逆时针旋转 45° |
| `Delete` / `Backspace` | 移除当前选中的 3D 摆件 |
| `Cmd/Ctrl + Z` | 撤销编辑（`+ Shift` 重做） |
| `WASD`（漫游模式） | 室内第一人称前后左右移动（按住 `Shift` 加速） |

---

## 测试与构建

项目提供 **L1–L4 四层标准测试流程**（详见 [TESTING.md](TESTING.md)）：

```bash
# 快速自测（L1 静态检查 + L2 Rust 22 项 + 前端 8 项单测 + 构建）
./scripts/verify.sh --quick

# 完整回归（额外运行 L3 ego-browser 自动化 E2E 与 1024px 防重叠校验）
./scripts/verify.sh --full

# 发版验收（全套测试 + L4 桌面端 .app 打包与内置 Bob Sidecar 冒烟验证）
./scripts/verify.sh --release
```

---

## 安全与隐私说明

- 所有 CAD 图纸解析、3D 网格构建与 Bob 物理光追渲染均在**本地离线完成**，不上传任何用户图纸或场景数据。
- Tauri WebView 启用最小权限 CSP；导出通道图与渲染图时强制校验路径与文件名并限制在安全导出目录内，防止路径穿越写入。
- 用户输入的 Bob `.pipe` 脚本运行于独立自动清理的临时沙箱目录，且禁止调用外部文件加载原语（`load`/`import`/`texture`/`hdri`）并受超时保护。
- 更多细节请参阅 [SECURITY.md](SECURITY.md)。

---

## 路线图

- [x] 天正 T3 DXF/DWG 多图框解析与 6 类建筑构造提取
- [x] 顶视 CAD 衬底交互修墙/开洞与事务型 Undo/Redo
- [x] 36mm 两点透视摄影机位与 4 通道 AI 参照图导出
- [x] 集成 Bob 物理路径追踪（含 Apple Silicon Metal）与 Tauri Sidecar 零安装打包
- [x] 内置现代一室一厅样板房、6 套简图家具 3D 直接拖放、3D 尺子测距、`⌘K` 命令面板与 `Tab` 禅模式
- [x] L1–L4 四层标准测试流程（Rust 全量单测 + Vitest + `ego-browser` E2E + CI）
- [ ] 参数化全屋家具替换（将 CAD 识别到的沙发/床/餐桌一键升级为高精 Bob GLB）
- [ ] 接入 `crates/ai-agent` 实现自然语言对话建模与自动拓扑纠错闭环
- [ ] 一键导出标准 `.glb` / `.obj` 完整室内场景工程

---

## 致谢与许可

- 本项目基于 [MIT License](LICENSE) 开源。
- 物理路径追踪与 `.pipe` 参数化建模能力由开源项目 **[Bndrwe/bob](https://github.com/Bndrwe/bob)**（MIT License）驱动，特此致谢。
