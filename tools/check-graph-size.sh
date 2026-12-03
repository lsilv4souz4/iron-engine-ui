#!/usr/bin/env sh
# Size budget of the reactive graph (iron_engine_core::core::graph) in a
# browser build (release-wasm).
#
# Builds crates/iron-engine-core/examples/graph_wasm_size.rs (signal, computed,
# effect, owner, batch) for wasm32-unknown-unknown with the release-wasm
# profile and measures the whole program, raw and with `gzip -9`. Fails over
#   64 KiB raw, 24 KiB gzip   (measured: 56 285 / 21 058)
# Needs only cargo, the wasm32-unknown-unknown target, gzip and wc.
# Usage: sh tools/check-graph-size.sh   (from anywhere in the repository)
set -eu

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

RAW_MAX=65536
GZ_MAX=24576

TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
OUT="$TARGET_DIR/wasm32-unknown-unknown/release-wasm/examples"
LOCKED="${LOCKED---locked}"
# Measure without the wasm "name" section (function names, ~30% of the
# file). wasm-bindgen drops it from what ships, so it is not part of the cost.
STRIP="--config profile.release-wasm.strip=\"symbols\""

cargo build $LOCKED $STRIP --profile release-wasm --target wasm32-unknown-unknown \
    -p iron-engine-core --example graph_wasm_size
raw=$(wc -c < "$OUT/graph_wasm_size.wasm" | tr -d ' ')
gz=$(gzip -9 -c "$OUT/graph_wasm_size.wasm" | wc -c | tr -d ' ')

echo "| Program | Bytes | Budget | gzip -9 | Budget |"
echo "|---|---|---|---|---|"
echo "| graph_wasm_size | $raw | $RAW_MAX | $gz | $GZ_MAX |"

status=0
check() {
    if [ "$2" -gt "$3" ]; then
        echo "over budget: $1 is $2 bytes, the budget is $3" >&2
        status=1
    else
        echo "ok: $1 $2 <= $3 (room: $(($3 - $2)) bytes)"
    fi
}
check "graph" "$raw" "$RAW_MAX"
check "graph gzip" "$gz" "$GZ_MAX"
exit $status
