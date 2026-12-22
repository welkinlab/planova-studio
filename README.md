# Planova Studio — 图境 AI 空间设计工作室

[![CI](https://github.com/welkinlab/planova-studio/actions/workflows/ci.yml/badge.svg)](https://github.com/welkinlab/planova-studio/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-2024%20Edition-orange.svg)](https://www.rust-lang.org/)
[![Tauri](https://img.shields.io/badge/Tauri-v2-24C8DB.svg)](https://v2.tauri.app/)

**Planova Studio** 是一款基于 **Rust + Tauri v2 + React + Three.js** 构建的桌面端 CAD 转 3D 室内空间白模与 AI 辅助渲染工作台，并集成了 **[Bob](https://github.com/Bndrwe/bob)** 物理路径追踪与 `.pipe` 参数化建模引擎。

它专注于将国内家装常见 **天正 T3 `.dxf` / `.dwg` 施工图** 高精度解析为无重叠的 3D 室内建筑空间模型，支持顶视交互修墙/开洞、室内两点透视摄影取景、4 通道 AI 参照图导出，以及一键本地物理光追渲染与参数化 GLB 家具置入。

---

## 核心特性

### 1. 高精度 CAD（DXF / DWG）室内解析引擎 (`cad-import`)
- **中文天正 T3 图纸适配**：自动编码探测（UTF-8 / GBK / GB18030）、图层语义自动归类（墙体、门窗、飘窗、窗帘、构造柱、家具、标注等）。
- **多子图框发现 & ROI 块剪枝**：支持多图框施工图自动识别与空间 R-Tree 加速，CLI 工具 `cad-inspect` 可直接输出诊断报告与 JSON。
- **6 类建筑构造精准建模**：区分普通隔墙、承重剪力墙/构造柱、顶面结构梁、门窗过梁、烟道/包立管、飘窗台板/降板及室外空调板，并按真实户型阶梯/L 型边界贴合生成地板与顶板轮廓。
- **CAD 图例切片库**：按块定义矢量切割并归类所有门窗与家具图例，点击任意图例即可瞬移定位至 3D 视口。
- **原生 `.dwg` 支持**：检测本机 LibreDWG (`dwg2dxf`) 时自动完成安全沙箱转换导入。

### 2. 实时 3D 室内白模与交互修图 (`interior-model` + `mesh-gen` + `Three.js`)
- **零重叠多边形墙体拉伸**：基于 `earcutr` 精确挖空墙体闭合环，支持沿墙自动切出门窗洞口、门套与按 CAD 真实开启方向打开的门扇、低遮挡通透玻璃窗。
- **交互式顶视绘墙与编辑**：支持在 CAD 衬底上自动端点吸附与正交补画墙体、房门、窗户、推拉门及删除构件，内置完整事务型 `Undo / Redo`（`Cmd/Ctrl+Z`）。
- **建筑室内摄影相机**：36mm 全画幅等效焦段（16/20/24/28/35/50mm）、严格两点透视（竖线垂直 + 竖向移轴）、WASD 第一人称室内漫游、实时 FOV 视锥户型小地图点击瞬移、GTAO 环境光遮蔽与室内自动藏近墙。
- **4 通道 AI 参照图导出**：按当前机位一键导出像素级对齐的 `Clay (白模光影)`、`Depth (线性深度)`、`Lineart (结构线稿)`、`Segment (室内语义分割)` 四张参考图及结构化 `prompt.txt`，可直接喂给 ControlNet / 图生图工作流。

### 3. 集成 Bob 物理光追与参数化建模 (`bob-bridge`)
- **一键本地物理光追渲染**：将当前户型网格、玻璃、家具及自定义模型导出为 Z 向上 OBJ，精确同步 Planova 相机位姿、36mm 等效焦距 FOV 与物理天光太阳角，调用 Bob 路径追踪器本地渲染成图（Apple Silicon 支持原生 **Metal GPU 硬件光追**，单帧 24spp 仅需数十毫秒级）。
- **参数化 `.pipe` 建模 → 实时 GLB 置入**：内置 4 套室内软装模板（现代胡桃木圆角茶几、侘寂柱形石材边几、极简黄铜落地灯、原木极简餐桌），可在线编辑 `.pipe` 脚本，实时获取流形/封闭性/体积拓扑诊断，并直接以 GLB 加载进 Three.js 视口调整坐标、旋转与缩放。
- **双向同步**：已置入 3D 视口的 Bob 模型会自动同步参与一键本地光追渲染。

---

## 架构与目录结构

```text
planova-studio/
├── app/                          # Tauri v2 桌面端应用
│   ├── src/                      # React 19 + TypeScript + Three.js 前端
│   │   ├── viewport/             # 3D 视口、GTAO、4通道导出、GLTFLoader
│   │   └── components/           # 户型小地图、CAD 图例库、Bob 光追建模面板
│   └── src-tauri/                # Tauri Rust 宿主与 IPC 命令
├── crates/
│   ├── arch-schema/              # 统一数据契约（Z 向上、右手系、单位米）
│   ├── cad-import/               # DXF/DWG 解析、墙体/门窗拓扑提取与 cad-inspect CLI
│   ├── interior-model/           # 事务式编辑命令与 Undo/Redo 状态库
│   ├── mesh-gen/                 # earcutr 墙体/板片拉伸与家具特征白模网格生成
│   ├── bob-bridge/               # Bob 引擎发现、OBJ/pipe 场景导出、沙箱评估与光追桥接
│   ├── image-gen/                # 室内摄影 Prompt 组装器
│   ├── ai-agent/                 # 面向大模型的紧凑室内场景摘要
│   └── project-store/            # 工程目录持久化读写
├── assets/materials/             # 默认室内材质与语义配色词典
├── scripts/install-bob-macos.sh  # Apple Silicon 一键编译安装原生 bob-metal
└── .github/workflows/ci.yml      # GitHub Actions 自动化构建与测试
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
- **可选（启用 Bob 光追与 `.pipe` 建模）**：见下方 Bob 安装章节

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

# 仅打包 macOS .app（体积约 13.6 MiB，已内置 1.6 MiB 原生 bob-metal）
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
| `0` / `1` | 切换顶视绘墙 / 3D 鸟瞰视图 |
| `2` / `3` | 瞬移至预设客厅 / 主卧人视角 |
| `W` / `N` / `D` | 补画墙体 / 补画窗户 / 补画房门 |
| `X` | 删除构件模式 |
| `V` / `Esc` | 返回浏览导航模式 |
| `Cmd/Ctrl + Z` | 撤销编辑（`+ Shift` 重做） |
| `WASD`（漫游模式） | 室内第一人称前后左右移动 |

---

## 测试与构建

项目提供 **L1–L4 四层标准测试流程**（详见 [TESTING.md](TESTING.md)）：

```bash
# 快速自测（L1 静态检查 + L2 Rust/前端全量单测 + 构建）
./scripts/verify.sh --quick

# 完整回归（额外运行 L3 ego-browser 自动化 E2E 与 1024px 防重叠校验）
./scripts/verify.sh --full

# 发版验收（全套测试 + L4 桌面端 .app 打包与内置 Bob Sidecar 冒烟验证）
./scripts/verify.sh --release
```

> 注：未放置本地测试 `.dxf` 时，参考图纸集成测试会自动安全跳过，其余 22+ 项 Rust 单测与前端 Vitest 测试在任意环境均可完整运行。

---

## 安全与隐私说明

- 所有 CAD 图纸解析、3D 网格构建与 Bob 物理光追渲染均在**本地离线完成**，不上传任何用户图纸或场景数据。
- Tauri WebView 启用最小权限 CSP；导出通道图与渲染图时强制校验路径与文件名，防止路径穿越写入。
- 用户输入的 Bob `.pipe` 脚本运行于独立自动清理的临时沙箱目录，且禁止调用外部文件加载原语（`load`/`import`/`texture`/`hdri`）并受超时保护。
- 更多细节请参阅 [SECURITY.md](SECURITY.md)。

---

## 路线图

- [x] 天正 T3 DXF/DWG 多图框解析与 6 类建筑构造提取
- [x] 顶视 CAD 衬底交互修墙/开洞与事务型 Undo/Redo
- [x] 36mm 两点透视摄影机位与 4 通道 AI 参照图导出
- [x] 集成 Bob 物理路径追踪（含 Apple Silicon Metal）与 `.pipe` → GLB 实时置入
- [ ] 参数化全屋家具替换（将 CAD 识别到的沙发/床/餐桌一键升级为高精 Bob GLB）
- [ ] 接入 `crates/ai-agent` 实现自然语言对话建模与自动拓扑纠错闭环
- [ ] 一键导出标准 `.glb` / `.obj` 完整室内场景工程

---

## 致谢与许可

- 本项目基于 [MIT License](LICENSE) 开源。
- 物理路径追踪与 `.pipe` 参数化建模能力由开源项目 **[Bndrwe/bob](https://github.com/Bndrwe/bob)**（MIT License）驱动，特此致谢。
