#!/bin/sh
# Runs the unit and integration tests of the web-clean crates on wasm32, in
# Node.
#
# Needs: the wasm32-unknown-unknown target, Node, and wasm-bindgen-cli at the
# pinned version (it ships wasm-bindgen-test-runner):
#   cargo install wasm-bindgen-cli --version =0.2.129 --locked
#
# Each crate's ordinary #[test] functions run as they are (crates/iron-wasm-test
# maps them to wasm-bindgen-test; fixtures read from disk are embedded). Tests
# that need threads, unwinding, a blocking clock or a thread of their own are
# ignored on wasm32, each with its reason printed. The tests that draw on the
# GPU (`#[iron_wasm_test::gpu_test]`) run with --browser, on WebGPU, and are
# ignored in Node, which has none.
#
#   sh tools/test-wasm.sh              every crate, in Node
#   sh tools/test-wasm.sh iron-engine-core    one crate
#   sh tools/test-wasm.sh --browser    every crate, in headless Chrome
#
# --browser needs chromedriver at the version of the installed Chrome, on the
# PATH or named by CHROMEDRIVER (https://googlechromelabs.github.io/chrome-for-testing/).
set -eu
cd "$(dirname "$0")/.."
PINNED=0.2.129
case "$(wasm-bindgen-test-runner --version 2>/dev/null || true)" in
  *"$PINNED"*) ;;
  *) echo "wasm-bindgen-cli $PINNED is required: cargo install wasm-bindgen-cli --version =$PINNED --locked" >&2; exit 1 ;;
esac
export CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=wasm-bindgen-test-runner
# The linker gives wasm32 a 1 MB stack. Tests that build every component in one
# function need more in a debug module, and fail with "memory access out of
# bounds". 2 MB is what Rust gives the thread of a native test.
export CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS="${CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS:-} -Clink-arg=-zstack-size=2097152"
# Without the data of the debugger: wasm-bindgen reads the whole module of each
# test file, and took more than half of the time on it. A panic still names the
# line, and a stack still names the functions.
export CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-0}"
BROWSER=""
if [ "${1:-}" = --browser ]; then
  shift
  if [ -z "${CHROMEDRIVER:-}" ] && ! command -v chromedriver >/dev/null 2>&1; then
    echo "--browser needs chromedriver on the PATH or in CHROMEDRIVER" >&2; exit 1
  fi
  export WASM_BINDGEN_USE_BROWSER=1
  # One test binary runs in one page call, which the runner gives 20 s by
  # default. iron-engine-core's library tests (552, a 159 MB debug module) took
  # 16.8 s plus the load and the call timed out: give the page room.
  # An exported WASM_BINDGEN_TEST_TIMEOUT wins.
  export WASM_BINDGEN_TEST_TIMEOUT="${WASM_BINDGEN_TEST_TIMEOUT:-120}"
  # The runner asks the page for its output while the tests run, and
  # ChromeDriver gives each such call 30 s by default. One test that keeps the
  # page busy longer than that (two do in a debug module: about 43 s and 50 s)
  # made the call fail whenever it landed inside the test: every test still
  # ran, the output was lost and the runner ended in "missing field `chunk`",
  # in about half the runs. tools/webdriver.json raises that limit to 120 s.
  # An exported WASM_BINDGEN_TEST_WEBDRIVER_JSON wins.
  export WASM_BINDGEN_TEST_WEBDRIVER_JSON="${WASM_BINDGEN_TEST_WEBDRIVER_JSON:-$(pwd -W 2>/dev/null || pwd)/tools/webdriver.json}"
  BROWSER=1
fi
CRATES="${*:-iron-engine-runtime iron-semantics iron-engine-core iron-layout iron-text iron-controls iron-components iron-components-data iron-components-document md3-design md3-charts md3-icons iron-scene3d iron-platform iron-platform-web iron-platform-detect iron-security iron-gpu-cache iron-gpu-wgpu iron-webview-core iron-webview-web iron-webview iron-js iron-router iron-mcp iron-host-web iron-web iron-host-winit iron-engine-ui}"
# Node sometimes never ends after its last test (it waits inside its own exit,
# using no processor): each test file has a time limit and one more try.
# Cargo splits the runner at spaces: a folder with one goes without it.
HERE="$(pwd -W 2>/dev/null || pwd)"
case "$HERE" in
  *" "*) ;;
  *)
    if command -v timeout > /dev/null 2>&1; then
      export CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="sh $HERE/tools/wasm-runner.sh"
    fi
    ;;
esac
FAILED=""
for crate in $CRATES; do
  FEATURES=""
  [ "$crate" = iron-engine-core ] && FEATURES="--features image-png"
  # The router's real browser history tests (they return at once
  # where there is no window, as on Node).
  [ "$crate" = iron-router ] && FEATURES="--features web"
  # The browser has WebGPU: the `gpu_test` tests run there (Node ignores them).
  [ "$crate" = iron-scene3d ] && [ -n "$BROWSER" ] && FEATURES="--features iron-wasm-test/gpu"
  # The page tests (`dom_test`) need a document: the browser has one.
  case "$crate" in iron-host-web|iron-web) [ -n "$BROWSER" ] && FEATURES="--features iron-wasm-test/dom" ;; esac
  echo "== $crate"
  # shellcheck disable=SC2086
  if ! cargo test -p "$crate" --lib --tests --no-fail-fast --target wasm32-unknown-unknown --locked $FEATURES; then
    FAILED="$FAILED $crate"
  fi
done
if [ -n "$FAILED" ]; then
  echo "wasm tests FAILED in:$FAILED" >&2
  exit 1
fi
echo "wasm tests: every crate passed"
