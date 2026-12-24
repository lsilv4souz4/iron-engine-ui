#!/bin/sh
# Runs one wasm test file; called by tools/test-wasm.sh through Cargo.
# IRON_WASM_TEST_LIMIT is the time limit of a file, in seconds. A file that
# reaches it is run once more: only a second time is a failure.
LIMIT="${IRON_WASM_TEST_LIMIT:-900}"
timeout "$LIMIT" wasm-bindgen-test-runner "$@"
CODE=$?
[ "$CODE" -ne 124 ] && exit "$CODE"
echo "wasm-runner: no end after $LIMIT s, running the file once more: $1" >&2
timeout "$LIMIT" wasm-bindgen-test-runner "$@"
