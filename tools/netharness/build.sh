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
# Honour a shared CARGO_TARGET_DIR (several worktrees building at once):
# hold a lock from cargo build through wasm-bindgen so another worktree's
# build can't overwrite starcon.wasm before we've bundled it.
TARGET_DIR="${CARGO_TARGET_DIR:-target}"
mkdir -p "$TARGET_DIR" "$DIST"
(
  flock 9
  # Several worktrees share one target dir and the same output file name,
  # so cargo's mtime freshness check can wrongly reuse another worktree's
  # build. Touching our crate root inside the lock forces a rebuild of
  # *this* worktree's code (incremental, so cheap).
  touch src/main.rs
  cargo build "${CARGO_FLAGS[@]}" --bin starcon --target wasm32-unknown-unknown
  wasm-bindgen --no-typescript --target web --out-dir "$DIST" --out-name starcon \
    "$TARGET_DIR/wasm32-unknown-unknown/$PROFILE_DIR/starcon.wasm"
) 9>"$TARGET_DIR/.wasm-build.lock"
SHA=$(git rev-parse --short HEAD 2>/dev/null || echo local)
sed "s|__BUILD_SHA__|${SHA}|g; s|__WASM_SIZE__|$(stat -c %s "$DIST/starcon_bg.wasm")|" web/index.html > "$DIST/index.html"
sed "s|__BUILD_SHA__|${SHA}|g" web/manifest.json > "$DIST/manifest.json"
# Link (not copy) assets — fast, and edits show up without a rebuild.
ln -sfn "$(pwd)/assets" "$DIST/assets"
echo "built $DIST ($(du -sh "$DIST/starcon_bg.wasm" | cut -f1) wasm)"
