#!/usr/bin/env sh
# Builds the gallery for the browser. Equivalent of build-web.ps1.
#   tools/build-web.sh [--no-opt] [--symbols]
# Requires wasm-bindgen-cli 0.2.129 (the same version as in Cargo.lock):
#   cargo install wasm-bindgen-cli --version =0.2.129 --locked
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PKG="$ROOT/examples/iron-gallery/web/pkg"
PINNED=0.2.129
OPT=1
FEATURES="--no-default-features"
for arg in "$@"; do
  case "$arg" in
    --no-opt) OPT=0 ;;
    --symbols) FEATURES="" ;;
    *) echo "unknown argument: $arg" >&2; exit 2 ;;
  esac
done
cd "$ROOT"
case "$(wasm-bindgen --version 2>/dev/null || true)" in
  *"$PINNED"*) ;;
  *) echo "wasm-bindgen-cli $PINNED is required: cargo install wasm-bindgen-cli --version =$PINNED --locked" >&2; exit 1 ;;
esac
# The web telemetry records the code revision (IRON_GIT_COMMIT).
if [ -z "${IRON_GIT_COMMIT:-}" ]; then
  IRON_GIT_COMMIT="$(git rev-parse --short=12 HEAD 2>/dev/null || true)"
fi
export IRON_GIT_COMMIT
# shellcheck disable=SC2086
cargo build -p iron-gallery --lib --target wasm32-unknown-unknown --profile release-wasm --locked $FEATURES
rm -rf "$PKG"
# The wasm sits where cargo put it: CARGO_TARGET_DIR when set, else target/.
TARGET="${CARGO_TARGET_DIR:-$ROOT/target}"
wasm-bindgen "$TARGET/wasm32-unknown-unknown/release-wasm/iron_gallery_lib.wasm" --out-name iron_gallery \
  --out-dir "$PKG" --target web --no-typescript --remove-name-section --remove-producers-section
WASM="$PKG/iron_gallery_bg.wasm"
if [ "$OPT" = 1 ] && command -v wasm-opt >/dev/null 2>&1; then
  wasm-opt -Oz --enable-bulk-memory --enable-reference-types --enable-sign-ext \
    --enable-mutable-globals --enable-nontrapping-float-to-int --enable-multivalue \
    -o "$WASM.opt" "$WASM"
  mv -f "$WASM.opt" "$WASM"
elif [ "$OPT" = 1 ]; then
  echo "wasm-opt not found: skipping (optional)."
fi
if command -v node >/dev/null 2>&1; then
  node -e "const z=require('zlib'),fs=require('fs');const f=process.argv[1];const b=fs.readFileSync(f);const gz=z.gzipSync(b,{level:9});const br=z.brotliCompressSync(b,{params:{[z.constants.BROTLI_PARAM_QUALITY]:11,[z.constants.BROTLI_PARAM_SIZE_HINT]:b.length}});fs.writeFileSync(f+'.gz',gz);fs.writeFileSync(f+'.br',br);console.log('raw '+b.length+'  gzip '+gz.length+'  brotli '+br.length);" "$WASM"
fi
echo "Done: $PKG"
