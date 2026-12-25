#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT_DIR"

export PATH="/opt/homebrew/bin:/usr/local/bin:$PATH"
export CEF_PATH="${CEF_PATH:-$HOME/.local/share/cef-webmcp}"

BUILD_ONLY=0
RELEASE=0
PASSTHROUGH_ARGS=()

for arg in "$@"; do
  case "$arg" in
    --build-only)
      BUILD_ONLY=1
      ;;
    --release)
      RELEASE=1
      ;;
    *)
      PASSTHROUGH_ARGS+=("$arg")
      ;;
  esac
done

PROFILE_FLAG=""
PROFILE_DIR="debug"
if [[ "$RELEASE" -eq 1 ]]; then
  PROFILE_FLAG="--release"
  PROFILE_DIR="release"
fi

echo "[1/4] Building Vue 3 + Element Plus frontend (web-src -> web)..."
if [[ -d "$ROOT_DIR/web-src" ]] && command -v pnpm >/dev/null 2>&1; then
  if [[ ! -d "$ROOT_DIR/web-src/node_modules" ]]; then
    (cd "$ROOT_DIR/web-src" && CI=1 pnpm install)
  fi
  (cd "$ROOT_DIR/web-src" && CI=1 pnpm build)
fi

echo "[2/4] Compiling webmcp-browser & webmcp-browser-helper ($PROFILE_DIR)..."
cargo build $PROFILE_FLAG -p webmcp-browser -p webmcp-browser-helper

echo "[3/4] Assembling macOS .app bundle with CEF Framework & Helper apps..."
BUNDLER_ARGS=(--output "$ROOT_DIR/target/bundle" --web-dir "$ROOT_DIR/web")
if [[ "$RELEASE" -eq 1 ]]; then
  BUNDLER_ARGS+=(--release)
fi
cargo run -p webmcp-bundler -- "${BUNDLER_ARGS[@]}"

APP_BIN="$ROOT_DIR/target/bundle/webmcp-browser.app/Contents/MacOS/webmcp-browser"
echo "[4/4] Bundle ready: $ROOT_DIR/target/bundle/webmcp-browser.app"

if [[ "$BUILD_ONLY" -eq 1 ]]; then
  exit 0
fi

echo "Launching WebMCP Browser..."
exec "$APP_BIN" "${PASSTHROUGH_ARGS[@]}"
