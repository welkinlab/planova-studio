#!/usr/bin/env bash
set -euo pipefail

# Build and install native Apple Silicon Metal Bob binary (https://github.com/Bndrwe/bob)
# Installs to ~/.local/bin/bob by default (override with INSTALL_DIR=/path/to/dir).

INSTALL_DIR="${INSTALL_DIR:-$HOME/.local/bin}"
WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/planova-bob-build.XXXXXX")"
trap 'rm -rf "$WORK_DIR"' EXIT

if [[ "$(uname -s)" != "Darwin" || "$(uname -m)" != "arm64" ]]; then
  echo "This script builds the native Apple Silicon Metal binary on macOS arm64."
  echo "On Linux/Windows, install Bob from https://github.com/Bndrwe/bob/releases/latest"
  exit 1
fi

echo "==> Cloning Bndrwe/bob (MIT)..."
git clone --depth 1 https://github.com/Bndrwe/bob.git "$WORK_DIR/bob"

echo "==> Building native bob-metal (Rust + Metal ray tracing)..."
(cd "$WORK_DIR/bob" && python3 tools/metal/build.py)

mkdir -p "$INSTALL_DIR"
cp "$WORK_DIR/bob/target/bob-metal" "$INSTALL_DIR/bob"
chmod +x "$INSTALL_DIR/bob"

echo "==> Installed to $INSTALL_DIR/bob"
"$INSTALL_DIR/bob" --version
"$INSTALL_DIR/bob" devices
