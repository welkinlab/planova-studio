# Changelog

All notable changes to **Planova Studio** are documented in this file.

## [Unreleased]

### Added
- **4-Layer Standard Testing Workflow** (`TESTING.md`, `scripts/verify.sh`, `scripts/e2e-ego.sh`):
  - Full Rust unit test coverage across `interior-model`, `project-store`, `image-gen`, `ai-agent`, `cad-import`, `mesh-gen`, `bob-bridge`, and `planova-app` (22 tests).
  - Frontend Vitest + React Testing Library test suite (`pnpm typecheck`, `pnpm test`).
  - Automated `ego-browser` E2E & `1024×680` zero-HUD-overlap regression check.
  - GitHub Actions CI running frontend typecheck/tests/build, verified Linux Bob sidecar download, and Rust workspace tests.
- **Direct-Manipulation Studio UI & UX Redesign**:
  - Clean full-canvas start state with built-in sample apartment (`load_sample_apartment`), zero modal clutter.
  - 3D click selection, glowing floor ring, 5cm magnetic floor dragging (`Shift` for free move), floating action bar (`R` rotate / duplicate / focus / `Del` delete), and 6 illustrated Bob furniture presets.
  - Built-in 3D ruler measurement tool (`M`) with live floating distance readout.
  - 1-click visual display presets (`白模效果` / `透视看图` / `结构核查`), `⌘K` Command Palette, `Tab` Zen fullscreen mode, `F` auto-frame, and context-sensitive bottom status bar.
  - Unified Render Panel combining local Bob path-tracing (with session history thumbnails & 1-click PNG download) and AI 4-pass reference export.
- **Bob Engine Integration & Tauri Sidecar Packaging** (`crates/bob-bridge`, `scripts/prepare-bob-sidecar.sh`):
  - Native Apple Silicon Metal GPU path-tracing (`bob-metal`) and Linux static binary bundled directly via Tauri `externalBin` for zero-install double-click `.app` execution (~13.7 MiB).
  - Sandboxed `.pipe` evaluation, Z-up OBJ scene export synchronized with Planova camera FOV & sun direction, and `app_data_dir()/exports` writable fallback in packaged mode.
- **Security Hardening**:
  - Strict path-traversal validation on export commands (`save_passes`, `bob_render_scene`).
  - Enabled minimal-privilege Tauri WebView CSP.
  - Canonicalized `dwg2dxf` invocation with isolated temporary directory and extension validation on `import_dxf`.
