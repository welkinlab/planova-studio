#!/usr/bin/env bash
set -euo pipefail

# Prepare the platform-matched Bob sidecar binary for Tauri bundling:
#   app/src-tauri/binaries/bob-<target-triple>[.exe]
#
# Usage:
#   ./scripts/prepare-bob-sidecar.sh [--force]

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
BIN_DIR="$REPO_ROOT/app/src-tauri/binaries"
FORCE=0

if [[ "${1:-}" == "--force" ]]; then
  FORCE=1
fi

TARGET_TRIPLE="${TAURI_ENV_TARGET_TRIPLE:-$(rustc -vV | awk '/^host:/ {print $2}')}"
if [[ -z "$TARGET_TRIPLE" ]]; then
  echo "Error: failed to determine Rust host target triple." >&2
  exit 1
fi

EXT=""
if [[ "$TARGET_TRIPLE" == *windows* ]]; then
  EXT=".exe"
fi

DEST="$BIN_DIR/bob-${TARGET_TRIPLE}${EXT}"
mkdir -p "$BIN_DIR"

if [[ "$FORCE" -eq 0 && -x "$DEST" ]]; then
  echo "==> Bob sidecar already ready: $DEST"
  exit 0
fi

# 1. Explicit override via PLANOVA_BOB_BIN / BOB_BIN
for ENV_KEY in PLANOVA_BOB_BIN BOB_BIN; do
  CAND="${!ENV_KEY:-}"
  if [[ -n "$CAND" && -f "$CAND" ]]; then
    cp "$CAND" "$DEST"
    chmod +x "$DEST"
    echo "==> Copied Bob sidecar from $ENV_KEY ($CAND) -> $DEST"
    exit 0
  fi
done

# 2. Platform-specific provisioning
case "$TARGET_TRIPLE" in
  aarch64-apple-darwin)
    if [[ -x "$HOME/.local/bin/bob" ]]; then
      cp "$HOME/.local/bin/bob" "$DEST"
      chmod +x "$DEST"
      echo "==> Copied native bob-metal from $HOME/.local/bin/bob -> $DEST"
    else
      echo "==> Building native Apple Silicon bob-metal..."
      INSTALL_DIR="$HOME/.local/bin" "$SCRIPT_DIR/install-bob-macos.sh"
      cp "$HOME/.local/bin/bob" "$DEST"
      chmod +x "$DEST"
      echo "==> Installed native bob-metal sidecar -> $DEST"
    fi
    ;;

  x86_64-unknown-linux-gnu)
    TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/planova-bob-dl.XXXXXX")"
    trap 'rm -rf "$TMP_DIR"' EXIT
    echo "==> Downloading official bob-linux-x86_64 release + SHA256SUMS..."
    curl -fsSL -o "$TMP_DIR/bob-linux-x86_64" \
      "https://github.com/Bndrwe/bob/releases/latest/download/bob-linux-x86_64"
    curl -fsSL -o "$TMP_DIR/SHA256SUMS" \
      "https://github.com/Bndrwe/bob/releases/latest/download/SHA256SUMS"
    (cd "$TMP_DIR" && grep "bob-linux-x86_64" SHA256SUMS | sha256sum -c -)
    cp "$TMP_DIR/bob-linux-x86_64" "$DEST"
    chmod +x "$DEST"
    echo "==> Verified & installed Linux Bob sidecar -> $DEST"
    ;;

  *)
    echo "Error: no automatic Bob sidecar build is available for target '$TARGET_TRIPLE'." >&2
    echo "Set PLANOVA_BOB_BIN=/path/to/bob and re-run this script." >&2
    exit 1
    ;;
esac

ls -lh "$DEST"
