# Planova Studio 标准测试流程

本项目采用 **四层质量门禁（L1–L4）**，兼顾日常开发秒级反馈与发版前的全链路可靠性验证。

## 一键运行命令

| 档位 | 命令 | 覆盖层级 | 适用场景 |
| :--- | :--- | :--- | :--- |
| **快速自测** | `./scripts/verify.sh --quick` | L1 静态检查 + L2 全量单测 + 构建 | 每次提交前（推荐默认） |
| **完整回归** | `./scripts/verify.sh --full` | L1 + L2 + L3 自动化 E2E 与布局防重叠 | UI 布局、交互或核心链路改动后 |
| **发版验收** | `./scripts/verify.sh --release` | L1 + L2 + L3 + L4 桌面打包与内置 Bob 冒烟 | 打包 `.app` / 发版前 |

---

## 四层测试明细

### L1 — 静态检查与构建门禁
- **前端类型检查**：`cd app && pnpm typecheck`（`tsc --noEmit` 严格模式）
- **前端生产打包**：`cd app && pnpm build`
- **Rust 编译/Lint**：优先执行 `cargo clippy --workspace --all-targets`，未安装 clippy 时回退 `cargo check --workspace --all-targets`

### L2 — 单元测试与集成测试
- **Rust Workspace（`cargo test --workspace`）**：覆盖所有核心 Crate：
  - `cad-import`：DXF 负法向 OCS、飘窗类型、多图框发现与 ROI 块剪枝、R-Tree 性能、参考图纸结构不变量
  - `interior-model`：墙体/门窗增删校验、层高按构造角色联动、事务原子性、Undo/Redo 栈
  - `mesh-gen`：多边形地板/顶板拉伸网格合法性
  - `bob-bridge`：`.pipe` 沙箱文件访问拦截、相机 FOV/太阳向量换算、OBJ 序列化、6 套家具预设编译 GLB、场景+摆件端到端光追成图
  - `project-store`：工程目录保存/读取往返与缺失目录报错
  - `image-gen` / `ai-agent`：摄影 Prompt 组装与紧凑场景摘要
  - `planova-app`（Tauri 宿主）：路径穿越防护（`tag` / `filename`）、内置样板房网格完整性
- **前端单测（`cd app && pnpm test`，Vitest + React Testing Library）**：
  - `src/api/backend.test.ts`：浏览器预览适配层、增删改撤销重做与 Bob 预设接口
  - `src/components/CommandPalette.test.tsx`：中英文模糊搜索、键盘上下选择与 `Esc` 关闭
  - `src/components/BobPanel.test.tsx`：默认隐藏 `.pipe` 代码（渐进式展开）、按当前视角落点放入家具
  - `src/components/RenderPanel.test.tsx`：氛围/画质切换、光追触发与 AI 通道切换

### L3 — 自动化 E2E 与响应式布局回归（`./scripts/e2e-ego.sh`）
基于 `ego-browser` 启动临时 Vite 服务，自动验证真实浏览器渲染与用户交互：
1. 空画布纯净启动态（双侧栏自动收起，呈现 2 张入口卡片）
2. 加载样板房后主工作台展开、右侧三栏标签严格单行（无错行）
3. Bob 家具库 6 套预设卡片加载、一键放入并弹出 3D 选中操作条
4. 3D 尺子测距工具（`M`）真实点击两点并校验浮动米制读数
5. `⌘K` 命令面板打开/关闭、`Tab` 全屏禅模式收放双侧栏
6. 在 Tauri 最小窗口尺寸 **`1024×680`** 下（含选中条 + 小地图同时展开）做像素包围盒碰撞检测，强制断言 **零 HUD 元素重叠**

### L4 — 桌面端打包与 Sidecar 冒烟验证
- 执行 `cd app && pnpm tauri:build:app` 构建 Release 版 `Planova Studio.app`
- 校验 `Planova Studio.app/Contents/MacOS/bob` 存在可执行且能正常输出版本号与 Metal/CPU 设备列表

---

## CI 自动化集成

[.github/workflows/ci.yml](.github/workflows/ci.yml) 在每次 `push` 和 `pull_request` 时自动执行：
1. 前端 `pnpm typecheck`、`pnpm test`、`pnpm build`
2. 自动下载并校验 Linux `bob-x86_64-unknown-linux-gnu` Sidecar（`SHA256SUMS`）
3. 执行 `cargo test --workspace`（含真实的 Bob GLB 编译与路径追踪集成测试）
