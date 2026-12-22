#!/usr/bin/env bash
set -euo pipefail

# Standard Verification Pipeline for Planova Studio
#
# Usage:
#   ./scripts/verify.sh --quick    # L1 Static Checks + L2 Rust & Frontend Unit Tests + Build
#   ./scripts/verify.sh --full     # L1 + L2 + L3 ego-browser E2E & 1024px Layout Regression
#   ./scripts/verify.sh --release  # L1 + L2 + L3 + L4 Tauri .app Bundle + Sidecar Smoke Check

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
MODE="${1:---quick}"

cd "$REPO_ROOT"

run_l1_l2() {
  echo "=========================================="
  echo "[L1/L2] Preparing Bob Sidecar (if needed)"
  echo "=========================================="
  ./scripts/prepare-bob-sidecar.sh

  echo "=========================================="
  echo "[L1] Frontend TypeCheck (tsc --noEmit)"
  echo "=========================================="
  (cd app && pnpm typecheck)

  echo "=========================================="
  echo "[L2] Frontend Unit & Component Tests (Vitest)"
  echo "=========================================="
  (cd app && pnpm test)

  echo "=========================================="
  echo "[L1] Frontend Production Build (Vite)"
  echo "=========================================="
  (cd app && pnpm build)

  echo "=========================================="
  echo "[L1] Rust Static Check"
  echo "=========================================="
  if cargo clippy --version >/dev/null 2>&1; then
    cargo clippy --workspace --all-targets
  else
    echo "Info: cargo-clippy not installed; running cargo check --workspace --all-targets"
    cargo check --workspace --all-targets
  fi

  echo "=========================================="
  echo "[L2] Rust Workspace Unit & Integration Tests"
  echo "=========================================="
  cargo test --workspace
}

run_l3_e2e() {
  echo "=========================================="
  echo "[L3] Automated E2E & Layout Regression (ego-browser)"
  echo "=========================================="
  ./scripts/e2e-ego.sh
}

run_l4_release_smoke() {
  echo "=========================================="
  echo "[L4] Release Bundle Build & Sidecar Smoke Check"
  echo "=========================================="
  (cd app && pnpm tauri:build:app)

  if [[ "$(uname -s)" == "Darwin" ]]; then
    local app_bob="$REPO_ROOT/target/release/bundle/macos/Planova Studio.app/Contents/MacOS/bob"
    if [[ ! -x "$app_bob" ]]; then
      echo "Error: bundled bob sidecar missing at $app_bob" >&2
      exit 1
    fi
    echo "==> Verifying bundled sidecar inside Planova Studio.app:"
    "$app_bob" --version
    "$app_bob" devices
  fi
}

case "$MODE" in
  --quick)
    run_l1_l2
    ;;
  --full)
    run_l1_l2
    run_l3_e2e
    ;;
  --release)
    run_l1_l2
    run_l3_e2e
    run_l4_release_smoke
    ;;
  *)
    echo "Usage: $0 [--quick | --full | --release]" >&2
    exit 1
    ;;
esac

echo ""
echo "✅ Planova Studio verification ($MODE) passed!"
