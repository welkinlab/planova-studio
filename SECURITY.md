# Security Policy

## Local-First Security Architecture

Planova Studio processes CAD drawings (`.dxf` / `.dwg`), 3D meshes, and Bob path-traced renders **entirely locally**:

- **Tauri WebView CSP**: Strict Content Security Policy is enabled in `app/src-tauri/tauri.conf.json`.
- **Export Path Confinement**: `save_passes` and `bob_render_scene` strictly validate tag/filename characters and verify canonicalized paths remain inside the resolved export root (`exports/` in development, or Tauri's `app_data_dir()/exports/` when packaged as a `.app`).
- **CAD Import Validation**: `import_dxf` restricts extensions to `.dxf` / `.dwg` regular files; `dwg2dxf` receives canonicalized paths and writes to an isolated per-invocation temporary directory.
- **Bob `.pipe` Script Sandbox**: User-authored `.pipe` scripts are size-capped, stripped of file-loading primitives (`load`, `import`, `texture`, `hdri`, etc.), executed in auto-cleaned temporary directories, and bounded by a subprocess timeout.
- **Sidecar Integrity**: On Linux (`scripts/prepare-bob-sidecar.sh`), the downloaded `bob-linux-x86_64` sidecar binary is verified against upstream `SHA256SUMS` before bundling.

## Reporting a Vulnerability

If you discover a security vulnerability in Planova Studio:

1. **Do not** open a public issue with exploit details.
2. Report it privately via [GitHub Security Advisories](https://github.com/welkinlab/planova-studio/security/advisories/new).
3. Include reproduction steps, affected component/file path, and potential impact.

We will acknowledge receipt and work on a fix promptly.
