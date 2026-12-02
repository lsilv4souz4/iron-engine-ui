#!/usr/bin/env sh
# Builds the `iron-web` package (mountScreen) for the browser into
# bindings/js/pkg-web. Equivalent of build-iron-web.ps1.
#   tools/build-iron-web.sh [--no-opt]
# Requires wasm-bindgen-cli 0.2.129 (the Cargo.lock version):
#   cargo install wasm-bindgen-cli --version =0.2.129 --locked
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PKG="$ROOT/bindings/js/pkg-web"
PINNED=0.2.129
OPT=1
for arg in "$@"; do
  case "$arg" in
    --no-opt) OPT=0 ;;
    *) echo "unknown argument: $arg" >&2; exit 2 ;;
  esac
done
cd "$ROOT"
case "$(wasm-bindgen --version 2>/dev/null || true)" in
  *"$PINNED"*) ;;
  *) echo "wasm-bindgen-cli $PINNED is required: cargo install wasm-bindgen-cli --version =$PINNED --locked" >&2; exit 1 ;;
esac
cargo build -p iron-web --lib --target wasm32-unknown-unknown --profile release-wasm --locked
rm -rf "$PKG"
TARGET="${CARGO_TARGET_DIR:-$ROOT/target}"
wasm-bindgen "$TARGET/wasm32-unknown-unknown/release-wasm/iron_web.wasm" --out-name iron_web \
  --out-dir "$PKG" --target web --no-typescript --remove-name-section --remove-producers-section
WASM="$PKG/iron_web_bg.wasm"
if [ "$OPT" = 1 ] && command -v wasm-opt >/dev/null 2>&1; then
  wasm-opt -Oz --enable-bulk-memory --enable-reference-types --enable-sign-ext \
    --enable-mutable-globals --enable-nontrapping-float-to-int --enable-multivalue \
    -o "$WASM.opt" "$WASM" && mv "$WASM.opt" "$WASM"
fi
echo "iron-web: $PKG ($(wc -c < "$WASM") bytes of .wasm)"
