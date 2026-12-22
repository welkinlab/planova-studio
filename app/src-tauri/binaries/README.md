# Bob Sidecar Binaries

此目录用于存放 Tauri `bundle.externalBin` 打包所需的 `bob` 平台二进制文件（已通过 `.gitignore` 忽略，不提交到 Git 仓库）。

运行以下命令即可为当前主机平台自动准备对应架构的二进制：

```bash
./scripts/prepare-bob-sidecar.sh
```

命名遵循 Tauri Sidecar 目标三元组规范：
- Apple Silicon macOS: `bob-aarch64-apple-darwin`
- Linux x86_64: `bob-x86_64-unknown-linux-gnu`
