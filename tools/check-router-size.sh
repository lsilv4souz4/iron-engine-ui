#!/usr/bin/env sh
# Size budget of iron-router in a browser build (release-wasm).
#
# Builds the three size examples of crates/iron-router/examples for
# wasm32-unknown-unknown with the release-wasm profile and measures, raw and
# with `gzip -9`:
#   core = wasm_size.wasm  - wasm_baseline.wasm   (no features: URL, state,
#          navigator, routes!, link aliases, hand-off)
#   web  = wasm_size_web.wasm - wasm_size.wasm    (both built with
#          --features web: WebUrls and BrowserSync over BrowserHistory)
# Fails when a part goes over its budget (bytes):
#   core: 98304 raw (96 KiB), 32768 gzip (32 KiB)
#   web:  24576 raw (24 KiB),  8192 gzip ( 8 KiB)
# Needs only cargo, the wasm32-unknown-unknown target, gzip and wc.
# Usage: sh tools/check-router-size.sh   (from anywhere in the repository)
set -eu

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

CORE_RAW_MAX=98304
CORE_GZ_MAX=32768
WEB_RAW_MAX=24576
WEB_GZ_MAX=8192

TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
OUT="$TARGET_DIR/wasm32-unknown-unknown/release-wasm/examples"
LOCKED="${LOCKED---locked}"
# Measure without the wasm "name" section (function names, ~30% of the
# file). wasm-bindgen drops it from what ships, so it is not part of the cost.
STRIP="--config profile.release-wasm.strip=\"symbols\""

raw() { wc -c < "$1" | tr -d ' '; }
gz() { gzip -9 -c "$1" | wc -c | tr -d ' '; }

cargo build $LOCKED $STRIP --profile release-wasm --target wasm32-unknown-unknown \
    -p iron-router --example wasm_baseline --example wasm_size
base_raw=$(raw "$OUT/wasm_baseline.wasm")
base_gz=$(gz "$OUT/wasm_baseline.wasm")
core_raw_total=$(raw "$OUT/wasm_size.wasm")
core_gz_total=$(gz "$OUT/wasm_size.wasm")

cargo build $LOCKED $STRIP --profile release-wasm --target wasm32-unknown-unknown \
    -p iron-router --features web --example wasm_size --example wasm_size_web
webcore_raw=$(raw "$OUT/wasm_size.wasm")
webcore_gz=$(gz "$OUT/wasm_size.wasm")
web_raw_total=$(raw "$OUT/wasm_size_web.wasm")
web_gz_total=$(gz "$OUT/wasm_size_web.wasm")

core_raw=$((core_raw_total - base_raw))
core_gz=$((core_gz_total - base_gz))
web_raw=$((web_raw_total - webcore_raw))
web_gz=$((web_gz_total - webcore_gz))

echo "| Part | Bytes | Budget | gzip -9 | Budget |"
echo "|---|---|---|---|---|"
echo "| baseline (wasm_baseline) | $base_raw | - | $base_gz | - |"
echo "| core (wasm_size - baseline) | $core_raw | $CORE_RAW_MAX | $core_gz | $CORE_GZ_MAX |"
echo "| web (wasm_size_web - wasm_size, --features web) | $web_raw | $WEB_RAW_MAX | $web_gz | $WEB_GZ_MAX |"

status=0
check() {
    if [ "$2" -gt "$3" ]; then
        echo "over budget: $1 is $2 bytes, the budget is $3" >&2
        status=1
    else
        echo "ok: $1 $2 <= $3 (room: $(($3 - $2)) bytes)"
    fi
}
check "core" "$core_raw" "$CORE_RAW_MAX"
check "core gzip" "$core_gz" "$CORE_GZ_MAX"
check "web" "$web_raw" "$WEB_RAW_MAX"
check "web gzip" "$web_gz" "$WEB_GZ_MAX"
exit $status
