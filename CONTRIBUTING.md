# Contributing to Planova Studio

欢迎提交 Issue、功能建议和 Pull Request！

## 开发环境准备

1. 安装 [Rust](https://rustup.rs/)（支持 Edition 2024）、Node.js 20+ 和 `pnpm` 9+。
2. 安装前端依赖：
   ```bash
   cd app && pnpm install
   ```
3. 准备当前平台的 Bob Sidecar 二进制（`tauri-build` 编译与打包所需）：
   ```bash
   ./scripts/prepare-bob-sidecar.sh
   ```

## 本地开发与验证

提交 PR 前请确保以下命令全部通过：

```bash
# Rust 全量测试（含路径校验与 Bob 桥接测试）
cargo test --workspace

# 前端 TypeScript 类型检查与 Vite 打包
cd app && pnpm build
```

## 提交规范

- 遵循 [Conventional Commits](https://www.conventionalcommits.org/)（如 `feat:`、`fix:`、`docs:`、`refactor:`、`test:`）。
- 请勿在提交中包含真实客户图纸（`.dxf` / `.dwg`）、`exports/` 导出文件、密钥或 `.env` 文件。
- 涉及 Tauri IPC 命令、文件系统读写或外部子进程调用的改动，请同步补充输入校验与单元测试。
