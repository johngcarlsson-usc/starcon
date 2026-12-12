#!/usr/bin/env bash
# Build the wasm bundle into a local dist/ folder for the netplay harness
# (and for plain local play: serve dist/ and open it in a browser).
#
#   tools/netharness/build.sh            # dev profile (fast to build)
#   tools/netharness/build.sh --release  # same flags as the Pages deploy
#
# Needs: rustup target wasm32-unknown-unknown, wasm-bindgen-cli matching
# Cargo.lock's wasm-bindgen (0.2.121 at time of writing).
set -euo pipefail
cd "$(dirname "$0")/../.."
PROFILE_DIR=debug
CARGO_FLAGS=()
if [[ "${1:-}" == "--release" ]]; then
  PROFILE_DIR=release
  CARGO_FLAGS+=(--release)
fi
DIST="${DIST:-target/netharness-dist}"

cargo build "${CARGO_FLAGS[@]}" --bin starcon --target wasm32-unknown-unknown
mkdir -p "$DIST"
wasm-bindgen --no-typescript --target web --out-dir "$DIST" --out-name starcon \
  "target/wasm32-unknown-unknown/$PROFILE_DIR/starcon.wasm"
SHA=$(git rev-parse --short HEAD 2>/dev/null || echo local)
sed "s|__BUILD_SHA__|${SHA}|g" web/index.html > "$DIST/index.html"
sed "s|__BUILD_SHA__|${SHA}|g" web/manifest.json > "$DIST/manifest.json"
# Link (not copy) assets — fast, and edits show up without a rebuild.
ln -sfn "$(pwd)/assets" "$DIST/assets"
echo "built $DIST ($(du -sh "$DIST/starcon_bg.wasm" | cut -f1) wasm)"
