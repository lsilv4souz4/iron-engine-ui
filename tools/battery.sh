#!/bin/sh
# The full local test battery (Windows and Android), one step
# after another, with a log per step and a summary at the end.
#
#   sh tools/battery.sh                  every step
#   sh tools/battery.sh --builds         also rebuild the gallery exe and web package
#   sh tools/battery.sh --skip-release   leave out the release test run
#   sh tools/battery.sh --skip-chrome    leave out the headless Chrome wasm run
#   sh tools/battery.sh --android        start the emulator for the Android step
#                                        when no device is attached, and stop it after
#
# Steps: clippy (Windows, all targets), clippy for wasm32 with --tests, clippy
# for aarch64-linux-android, tests in debug and in release, the time budgets
# (release, one test at a time), the gallery scripts of
# examples/iron-gallery/scripts on the desktop (release), the feature variants, the documentation
# without warnings, the check on the minimum Rust (1.90), the C and Python
# bindings, the wasm suite in Node and in headless Chrome,
# the gallery on Android (package built by tools/package-gallery-android.sh,
# installed, and the scripts of examples/iron-gallery/scripts run on it) when
# a device or emulator is attached, and a check that the tests left nothing
# behind in the temp folder or in a crate's own target/ folder. Every step runs
# even if an earlier one failed; the exit code is 1 when any step failed.
#
# Logs and the summary (SUMMARY.md) go to target/battery/<date-time>/.
#
# Needs: what tools/test-wasm.sh needs; for Chrome, chromedriver in
# CHROMEDRIVER (default: the copy in ~/.cache/chromedriver-158). The Android
# step needs what tools/package-gallery-android.sh needs and a device in
# `adb devices`; without one it is reported as skipped, unless --android starts
# the emulator (IRON_ANDROID_AVD, default the first of `emulator -list-avds`).
# IRON_ANDROID_SCRIPTS and IRON_ANDROID_PACKAGE point the step at another app
# that is already open on the device instead of the gallery.
#
# Two things that used to fail with the state of the machine and not with the
# code no longer do: the real-clipboard tests skip with a message when
# another application does not hand over the clipboard in time (Win32 error
# 1460, seen with the screen locked), and the large-chart tests assert the work
# done, not the time. The time budgets (IRON_TIME_BUDGETS=1) have a step of
# their own, in release and one test at a time, after the parallel runs.
#
# The run refuses to start with less than IRON_BATTERY_MIN_FREE_GB (default
# 100) free on the disk.
#
# The builds use at most IRON_BATTERY_JOBS (default 4) jobs, unless
# CARGO_BUILD_JOBS is already set. With one job per core, the MSVC linker ran
# out of memory linking the debug test binaries ("LNK1102: out of memory"),
# with nothing else running.
set -u
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-${IRON_BATTERY_JOBS:-4}}"
cd "$(dirname "$0")/.." || exit 1

BUILDS="" SKIP_RELEASE="" SKIP_CHROME="" START_EMULATOR=""
for arg in "$@"; do
  case "$arg" in
    --builds) BUILDS=1 ;;
    --skip-release) SKIP_RELEASE=1 ;;
    --skip-chrome) SKIP_CHROME=1 ;;
    --android) START_EMULATOR=1 ;;
    *) echo "unknown option: $arg (see the header of tools/battery.sh)" >&2; exit 2 ;;
  esac
done

# A full run builds every target and profile again, and the build
# folders grow without bound (target/debug alone reached 663 GB, the disk
# filled in the middle of a run and every later step failed with "No space
# left on device"). Refuse to start without room, and say what can go.
MIN_FREE_GB="${IRON_BATTERY_MIN_FREE_GB:-100}"
FREE_GB=$(df -Pk . 2>/dev/null | awk 'NR==2{printf "%d", $4/1048576}')
if [ -n "$FREE_GB" ] && [ "$FREE_GB" -lt "$MIN_FREE_GB" ]; then
  echo "only ${FREE_GB} GB free on this disk; the battery needs ${MIN_FREE_GB} GB" >&2
  echo "(IRON_BATTERY_MIN_FREE_GB). Build output that is rebuilt on demand:" >&2
  echo "  target/debug, target/wasm32-unknown-unknown, target/wasm-tests, target/release" >&2
  exit 2
fi

OUT="target/battery/$(date +%Y-%m-%d_%H%M%S)"
mkdir -p "$OUT"
SUMMARY="$OUT/SUMMARY.md"
FAILED=0
START_ALL=$(date +%s)

WASM_CRATES="iron-engine-runtime iron-semantics iron-engine-core iron-layout iron-text iron-controls iron-components iron-components-data iron-components-document md3-design md3-charts md3-icons iron-scene3d iron-platform iron-platform-web iron-platform-detect iron-security iron-gpu-cache iron-gpu-wgpu iron-webview-core iron-webview-web iron-webview iron-js md3-fonts iron-router iron-mcp iron-host-web iron-web iron-host-winit iron-engine-ui"
ANDROID_CRATES="iron-platform-android iron-platform-detect iron-video iron-host-winit iron-engine-ui"

{
  echo "# Test battery $(date '+%Y-%m-%d %H:%M')"
  echo
  echo "Commit \`$(git rev-parse --short HEAD)\`$(git diff --quiet HEAD -- . ':!target' 2>/dev/null || echo ' with uncommitted changes')."
  echo
  echo "| Step | Result | Passed | Failed | Ignored | Time |"
  echo "|---|---|---:|---:|---:|---:|"
} > "$SUMMARY"

# Sums the `test result:` lines of a cargo test log: "passed failed ignored".
counts() {
  awk '/test result:/{for(i=1;i<=NF;i++){if($i~/^passed/)p+=$(i-1);if($i~/^failed/)f+=$(i-1);if($i~/^ignored/)g+=$(i-1)}} END{printf "%d %d %d", p, f, g}' "$1"
}

# step <name> <log> <command...>: runs the command, logs it, adds a row.
# A step that runs past this many seconds is stopped and fails: a test that
# hangs must not hold the battery for hours. The slowest step takes about
# 20 minutes; IRON_BATTERY_STEP_LIMIT changes the limit.
STEP_LIMIT=${IRON_BATTERY_STEP_LIMIT:-2400}

step() {
  name=$1; log="$OUT/$2.log"; shift 2
  echo "== $name"
  t0=$(date +%s)
  timeout --kill-after=30 "$STEP_LIMIT" "$@" > "$log" 2>&1
  code=$?
  secs=$(( $(date +%s) - t0 ))
  set -- $(counts "$log")
  passed=$1 failed=$2 ignored=$3
  if [ "$code" -eq 0 ]; then result=ok
  elif [ "$code" -eq 124 ] || [ "$code" -eq 137 ]; then
    result="**FAILED** (stopped after $STEP_LIMIT s; the last test named in the log hangs)"; FAILED=1
  else result="**FAILED** (exit $code)"; FAILED=1; fi
  if [ "$passed" -eq 0 ] && [ "$failed" -eq 0 ]; then passed="—" failed="—" ignored="—"; fi
  echo "| $name | $result | $passed | $failed | $ignored | ${secs} s |" >> "$SUMMARY"
  echo "   $result ($secs s)"
  # The names of the failed tests, for the list at the end.
  grep -E '^test .* \.\.\. FAILED$' "$log" | sed "s|^test |$name: |; s| \.\.\. FAILED$||" >> "$OUT/failures.txt"
}

skip() {
  echo "| $1 | skipped: $2 | — | — | — | — |" >> "$SUMMARY"
  echo "== $1: skipped ($2)"
}

P=""; for c in $WASM_CRATES; do P="$P -p $c"; done
A=""; for c in $ANDROID_CRATES; do A="$A -p $c"; done
: > "$OUT/failures.txt"

# What tests may leave behind: entries of the temp folder with a project name,
# and target/ folders inside crates (a test that writes to "target" relative
# to its crate). Listed before and after; anything new fails the last step.
TEMP_DIR=$(cygpath -u "${TEMP:-/tmp}" 2>/dev/null || echo "${TMPDIR:-/tmp}")
leftovers() {
  ls "$TEMP_DIR" 2>/dev/null | grep -E '^(iron-|iron_|test_iron|test_snap|revision[0-9]|md3-)' | sed 's|^|temp: |'
  ls -d crates/*/target examples/*/target tools/*/target 2>/dev/null | sed 's|^|folder: |'
}
leftovers | sort > "$OUT/leftovers-before.txt"

step "clippy (Windows)" clippy cargo clippy --workspace --all-targets -- -D warnings
# shellcheck disable=SC2086
step "clippy (wasm32, tests)" clippy-wasm cargo clippy --keep-going --target wasm32-unknown-unknown $P --tests -- -D warnings
# missing_const_for_thread_local is a clippy false positive on targets without
# native thread-local storage: it flags declarations that already use
# `const { ... }` (iron-engine-runtime's conductor). Only that lint is turned off.
# shellcheck disable=SC2086
step "clippy (Android)" clippy-android cargo clippy --target aarch64-linux-android $A --all-targets -- -D warnings -A clippy::missing_const_for_thread_local
step "tests (debug)" test-debug cargo test --workspace --no-fail-fast
if [ -n "$SKIP_RELEASE" ]; then
  skip "tests (release)" "--skip-release"
  skip "time budgets (release, serial)" "--skip-release"
  skip "time budgets, other crates (release, serial)" "--skip-release"
else
  step "tests (release)" test-release cargo test --workspace --release --no-fail-fast
  # The wall-clock budgets, alone and one at a time: no other test competes.
  step "time budgets (release, serial)" time-budgets env IRON_TIME_BUDGETS=1 cargo test --release -p iron-engine-ui --features charts,declarative --lib --test charts --test docking --test grid --test perf --test text --test gpu -- --test-threads=1
  # The same budgets in the tests of the other crates (the engine's own
  # are in the step above).
  step "time budgets, other crates (release, serial)" time-budgets-crates env IRON_TIME_BUDGETS=1 cargo test --release -p iron-components-document -p iron-controls -p iron-engine-core -p iron-layout -p iron-mcp -p iron-router -p iron-engine-runtime -p iron-scene3d -p md3-design -p iron-gallery -- --test-threads=1
  # The gallery scripts on the desktop, in release, with a data folder
  # of the run (`iron test` gives the launched app its own; the user's saved
  # profile, capture protection on, refused the captures). Only Android ran
  # them before, and an MCP wait that hung on the desktop went unseen.
  # Every page passes the accessibility, fault and cleanup checks
  # (24-every-page) and looks as its baseline (25-visual-baselines), kept in
  # examples/iron-gallery/baselines from run to run (outside target/).
  step "desktop (gallery scripts)" desktop env IRON_MCP_BASELINES="$PWD/examples/iron-gallery/baselines" sh -c 'cargo build -q --release -p iron-gallery && cargo run -q --release -p iron-engine-cli -- test examples/iron-gallery/scripts --launch target/release/iron-gallery.exe --platform desktop --report "$1"' _ "$OUT"
fi
# The checks of the old GitHub workflow.
step "features: facade without defaults" feat-facade cargo test -p iron-engine-ui --no-default-features
step "features: components without defaults" feat-components cargo test -p iron-components --no-default-features
step "features: host without defaults (Direct3D 11 alone)" feat-host cargo test -p iron-host-winit --no-default-features
step "features: facade with Direct3D 11 alone" feat-facade-d3d11 cargo clippy -p iron-engine-ui --lib --no-default-features --features window-host,native-accessibility,font-geist,font-roboto,image-png,docking,components-data,components-media,inspector,mcp -- -D warnings
step "features: renderer contracts without wgpu" feat-gpu-contracts cargo test -p iron-gpu-wgpu --lib --no-default-features
step "features: icons, every font" feat-icons-all cargo test -p md3-icons --all-features
step "features: per-thread values in the one table (as on Android)" feat-thread-store cargo test -p iron-thread-store --features single-key
step "features: icons, no font" feat-icons-none cargo test -p md3-icons --no-default-features
step "features: every feature of every crate" feat-all bash tools/check-features.sh
step "docs (no warnings)" docs env RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
if rustup toolchain list 2>/dev/null | grep -q '^1\.90'; then
  step "MSRV 1.90 (check)" msrv cargo +1.90.0 check --workspace --all-targets
else
  skip "MSRV 1.90 (check)" "toolchain 1.90.0 not installed"
fi
step "size budget: router (wasm)" size-router sh tools/check-router-size.sh
step "size budget: reactive graph (wasm)" size-graph sh tools/check-graph-size.sh
step "bindings (C and Python)" bindings powershell -NoProfile -File tools/check-bindings.ps1
step "wasm (Node)" wasm-node sh tools/test-wasm.sh
CHROMEDRIVER=${CHROMEDRIVER:-$HOME/.cache/chromedriver-158/chromedriver-win64/chromedriver.exe}
if [ -n "$SKIP_CHROME" ]; then skip "wasm (Chrome)" "--skip-chrome"
elif [ ! -x "$CHROMEDRIVER" ] && ! command -v chromedriver >/dev/null 2>&1; then skip "wasm (Chrome)" "no chromedriver"
else
  export CHROMEDRIVER
  # Which wasm tests also run in Chrome. "all" (the default: the
  # same lists as Node) or "dom-gpu": only the crates whose tests need a
  # page, the browser history or a GPU. IRON_WASM_CHROME wins over the
  # project's iron.toml ([battery] wasm_chrome).
  WASM_CHROME=${IRON_WASM_CHROME:-$(sed -n '/^\[battery\]/,/^\[/s/^wasm_chrome *= *"\([a-z-]*\)".*/\1/p' iron.toml 2>/dev/null | head -1)}
  CHROME_CRATES=""
  case "${WASM_CHROME:-all}" in
    all) ;;
    dom-gpu) CHROME_CRATES="iron-platform-web iron-webview-web iron-host-web iron-web iron-router iron-scene3d iron-gpu-wgpu" ;;
    *) echo "wasm_chrome is all or dom-gpu, not $WASM_CHROME" >&2; exit 2 ;;
  esac
  # shellcheck disable=SC2086
  step "wasm (Chrome, ${WASM_CHROME:-all})" wasm-chrome sh tools/test-wasm.sh --browser $CHROME_CRATES
fi

SDK=$(cygpath -u "${ANDROID_HOME:-${ANDROID_SDK_ROOT:-${LOCALAPPDATA:-}/Android/Sdk}}" 2>/dev/null || echo "${ANDROID_HOME:-}")
ADB=${ADB:-$SDK/platform-tools/adb.exe}
[ -x "$ADB" ] || ADB=adb
has_device() { "$ADB" devices 2>/dev/null | grep -q 'device$'; }
STARTED_EMULATOR=""
if ! has_device && [ -n "$START_EMULATOR" ] && [ -x "$SDK/emulator/emulator.exe" ]; then
  AVD=${IRON_ANDROID_AVD:-$("$SDK/emulator/emulator.exe" -list-avds 2>/dev/null | head -1)}
  if [ -n "$AVD" ]; then
    echo "== starting the emulator $AVD"
    "$SDK/emulator/emulator.exe" -avd "$AVD" -no-snapshot-save > "$OUT/emulator.log" 2>&1 &
    STARTED_EMULATOR=1
    i=0
    while [ $i -lt 90 ]; do
      # boot_completed comes before the package manager answers: an install
      # right after it failed with "Cannot access system provider 'settings'".
      [ "$("$ADB" shell getprop sys.boot_completed 2>/dev/null | tr -d '
')" = 1 ] && "$ADB" shell pm path android 2>/dev/null | grep -q '^package:' && break
      i=$((i + 1)); sleep 2
    done
  fi
fi
if ! has_device; then
  skip "Android (gallery scripts)" "no device or emulator attached (--android starts the emulator)"
elif [ -n "${IRON_ANDROID_PACKAGE:-}" ]; then
  # Another app, already open on the device.
  step "Android scripts (${IRON_ANDROID_PACKAGE})" android cargo run -q --release -p iron-engine-cli -- test     "${IRON_ANDROID_SCRIPTS:-examples/iron-gallery/scripts}"     --android --package "$IRON_ANDROID_PACKAGE" --platform android --report "$OUT/android"
else
  step "Android (gallery package)" android-package sh tools/package-gallery-android.sh --install
  step "Android (gallery scripts)" android cargo run -q --release -p iron-engine-cli -- test     "${IRON_ANDROID_SCRIPTS:-examples/iron-gallery/scripts}"     --android --package com.ironengine.gallery --platform android --report "$OUT/android"
fi
if [ -n "$STARTED_EMULATOR" ]; then
  "$ADB" emu kill > /dev/null 2>&1
fi

if [ -n "$BUILDS" ]; then
  step "gallery exe" build-exe cargo build --release -p iron-gallery
  step "gallery web" build-web sh tools/build-web.sh
fi

# Leftovers: what the steps above created outside target/ and did not remove.
leftovers | sort > "$OUT/leftovers-after.txt"
NEW=$(comm -13 "$OUT/leftovers-before.txt" "$OUT/leftovers-after.txt")
if [ -n "$NEW" ]; then
  FAILED=1
  echo "| leftovers | **FAILED**: $(echo "$NEW" | wc -l) new | — | — | — | — |" >> "$SUMMARY"
  echo "$NEW" | sed 's/^/leftover: /' >> "$OUT/failures.txt"
else
  echo "| leftovers | ok (nothing new in the temp folder or in a crate's target/) | — | — | — | — |" >> "$SUMMARY"
fi

{
  echo
  echo "Total: $(( ($(date +%s) - START_ALL) / 60 )) min. Logs in \`$OUT\`."
  if [ -s "$OUT/failures.txt" ]; then
    echo
    echo "## Failed tests and leftovers"
    echo
    sed 's/^/- /' "$OUT/failures.txt"
  fi
} >> "$SUMMARY"

echo
cat "$SUMMARY"
exit $FAILED
