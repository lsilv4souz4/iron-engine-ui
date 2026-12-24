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
#   sh tools/battery.sh --only a,b       only the steps with these log names
#                                        (test-debug, wasm-node...; --list shows them)
#   sh tools/battery.sh --list           the log name of every step
#
# Steps: clippy (Windows, all targets), clippy for wasm32 with --tests, clippy
# for aarch64-linux-android, tests in debug and in release, the time budgets
# (release, one test at a time), the gallery scripts of
# examples/iron-gallery/scripts on the desktop (release), the feature variants, the documentation
# without warnings, the check on the minimum Rust (1.90), a type check of the
# code for Linux, macOS and iOS (which this script cannot run), the C and Python
# bindings, the wasm suite in Node and in headless Chrome,
# the gallery on Android (package built by tools/package-gallery-android.sh,
# installed, and the scripts of examples/iron-gallery/scripts run on it) when
# a device or emulator is attached, and a check that the tests left nothing
# behind in the temp folder or in a crate's own target/ folder. Every step runs
# even if an earlier one failed.
#
# Exit code: 0 when every step asked for ran and passed, 1 when one failed, 3
# when none failed and one was skipped: a skipped step proves nothing. A test
# that skipped itself, because the machine lacks what it needs, prints a line
# that starts with `SKIPPED (`; the summary counts and names them. A run that is
# interrupted, or whose sources changed on the way, says so and fails.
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
# The steps that link nothing, or little (CHECKING), use half of the cores.
ASKED_JOBS="${CARGO_BUILD_JOBS:-${IRON_BATTERY_JOBS:-}}"
export CARGO_BUILD_JOBS="${ASKED_JOBS:-4}"
CORES=$(nproc 2>/dev/null || echo 8)
CHECKING=" clippy clippy-wasm clippy-wasm-gallery clippy-android feat-all docs msrv platforms wasm-node wasm-chrome "
cd "$(dirname "$0")/.." || exit 1

BUILDS="" SKIP_RELEASE="" SKIP_CHROME="" START_EMULATOR="" ONLY="" LIST="" NEXT=""
for arg in "$@"; do
  if [ -n "$NEXT" ]; then ONLY=",$arg,"; NEXT=""; continue; fi
  case "$arg" in
    --only) NEXT=1 ;;
    --only=*) ONLY=",${arg#--only=}," ;;
    --list) LIST=1 ;;
    --builds) BUILDS=1 ;;
    --skip-release) SKIP_RELEASE=1 ;;
    --skip-chrome) SKIP_CHROME=1 ;;
    --android) START_EMULATOR=1 ;;
    *) echo "unknown option: $arg (see the header of tools/battery.sh)" >&2; exit 2 ;;
  esac
done
if [ -n "$NEXT" ]; then echo "--only needs the log names of the steps" >&2; exit 2; fi
if [ -n "$LIST" ]; then
  sed -n 's/^ *step "\([^"]*\)" \([a-z0-9-]*\) .*/\2\t\1/p' tools/battery.sh
  exit 0
fi
# A name that is no step, or none at all, would run nothing and pass.
if [ -n "$ONLY" ] && [ -z "$(echo "$ONLY" | tr -d ', ')" ]; then echo "--only needs the log names of the steps (--list)" >&2; exit 2; fi
for name in $(echo "$ONLY" | tr ',' ' '); do
  grep -qE "^ *step \"[^\"]*\" $name " tools/battery.sh || { echo "no step $name (--list)" >&2; exit 2; }
done
# wanted <log name>: whether this run includes the step.
wanted() { case "$ONLY" in "") return 0 ;; *",$1,"*) return 0 ;; *) return 1 ;; esac; }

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
SKIPPED=0
# Where cargo puts what it builds.
BUILT="${CARGO_TARGET_DIR:-target}"
# The sources, to notice a change while the run goes on: the commit, the
# changes over it, and the names and the content of the files git does not know
# yet.
sources() {
  { git rev-parse HEAD; git diff HEAD; git ls-files --others --exclude-standard -- crates examples tools; git ls-files --others --exclude-standard -z -- crates examples tools | xargs -0 -r git hash-object; } 2>/dev/null | git hash-object --stdin
}
# IRON_BATTERY_WATCH_SOURCES=0 leaves the watch to who called (iron-checks).
WATCH="${IRON_BATTERY_WATCH_SOURCES:-1}"
[ "$WATCH" = 0 ] || SOURCES=$(sources)
trap 'echo "| (stopped) | **INCOMPLETE**: the run was interrupted here | — | — | — | — |" >> "$SUMMARY"; exit 1' INT TERM HUP
START_ALL=$(date +%s)

WASM_CRATES="iron-engine-runtime iron-semantics iron-engine-core iron-layout iron-text iron-controls iron-components iron-components-data iron-components-document md3-design md3-charts md3-icons iron-scene3d iron-platform iron-platform-web iron-platform-detect iron-security iron-gpu-cache iron-gpu-wgpu iron-webview-core iron-webview-web iron-webview iron-js md3-fonts iron-router iron-mcp iron-host-web iron-web iron-host-winit iron-engine-ui"
ANDROID_CRATES="iron-platform-android iron-platform-detect iron-video iron-host-winit iron-engine-ui"

{
  echo "# Test battery $(date '+%Y-%m-%d %H:%M')"
  echo
  echo "Commit \`$(git rev-parse --short HEAD)\`$([ -z "$(git status --porcelain -- crates examples tools Cargo.toml Cargo.lock 2>/dev/null)" ] || echo ' with uncommitted changes')."
  [ -z "$ONLY" ] || { echo; echo "Only the steps: $(echo "$ONLY" | sed 's/^,//; s/,$//; s/,/, /g')."; }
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
# hangs must not hold the battery for hours. The wasm suites, the slowest, take
# up to 46 minutes; IRON_BATTERY_STEP_LIMIT changes the limit.
STEP_LIMIT=${IRON_BATTERY_STEP_LIMIT:-4500}
# A step that writes nothing for this many seconds is taken for hung before
# that: the stacks of what was running are kept and it is stopped.
QUIET_LIMIT=${IRON_BATTERY_QUIET_LIMIT:-1200}

# watched <log> <command...>: runs the command with both limits. 125: quiet.
watched() {
  out=$1; shift
  : > "$out"
  timeout --kill-after=30 "$STEP_LIMIT" "$@" >> "$out" 2>&1 &
  runs=$!
  while kill -0 "$runs" 2>/dev/null; do
    sleep 2
    [ $(( $(date +%s) - $(stat -c %Y "$out") )) -ge "$QUIET_LIMIT" ] || continue
    case "$(uname -s)" in MINGW* | MSYS* | CYGWIN*)
      powershell -NoProfile -ExecutionPolicy Bypass -File tools/dump-hung.ps1 -Folder "$(cygpath -w "${out%.log}.hung")" >> "$out" 2>&1 ;;
    esac
    kill "$runs" 2>/dev/null
    wait "$runs"
    return 125
  done
  wait "$runs"
}

# The names of what failed in a log, one a line: tests of cargo and of the wasm
# runner, programs that ended by themselves, gallery scripts, and the first
# errors of a compiler or of rustdoc.
failures() {
  sed -nE \
    -e 's/^test (.*) \.\.\. FAIL(ED)?$/\1/p' \
    -e 's/^FAIL +(.*)$/\1/p' \
    -e 's/^over budget: (.*)$/over budget: \1/p' \
    -e 's/^\[FAIL\] (.*)$/\1/p' "$1"
  # A test program that ended by itself: cargo gives its path and the exit code.
  # 101 is a test that failed, named above.
  sed -nE "s/^ *process didn't exit successfully: .*[\\/]([A-Za-z0-9_]+)-[0-9a-f]+(\.exe)?.*\((.*)\)$/the program \1 ended by itself (\3)/p" "$1" | grep -v 'exit code: 101'
  # What did not compile. Tests print errors too, on purpose.
  grep -qE '^error: could not (compile|document)' "$1" && grep -E '^error(\[E[0-9]+\])?: ' "$1" | grep -vE '^error: (test failed|could not (compile|document)|[0-9]+ targets? failed|aborting|process didn)' | sort -u | head -20
}

step() {
  wanted "$2" || return 0
  name=$1; id=$2; log="$OUT/$2.log"; shift 2
  echo "== $name"
  t0=$(date +%s)
  if [ -z "$ASKED_JOBS" ]; then
    case "$CHECKING" in
      *" $id "*) CARGO_BUILD_JOBS=$(( CORES > 8 ? CORES / 2 : 4 )) ;;
      *) CARGO_BUILD_JOBS=4 ;;
    esac
  fi
  watched "$log" "$@"
  code=$?
  secs=$(( $(date +%s) - t0 ))
  set -- $(counts "$log")
  passed=$1 failed=$2 ignored=$3
  # A test step where nothing ran (a module renamed, a filter that is old)
  # ends well and proves nothing.
  tests=""
  case "$id" in
    test-* | time-budgets | time-budgets-crates | wasm-* | feat-facade | feat-components | feat-host | feat-gpu-contracts | feat-icons-* | feat-thread-store) tests=1 ;;
  esac
  if [ "$code" -eq 0 ] && [ -n "$tests" ] && [ "$passed" -eq 0 ]; then code=1; result="**FAILED** (no test ran)"; FAILED=1
  elif [ "$code" -eq 0 ]; then result=ok
  elif [ "$code" -eq 124 ] || [ "$code" -eq 137 ]; then
    result="**FAILED** (stopped after $STEP_LIMIT s; a test is named when it ends, so look at the one after the last)"; FAILED=1
  elif [ "$code" -eq 125 ]; then
    result="**FAILED** (hung: nothing written for $QUIET_LIMIT s; the stacks are in $id.hung)"; FAILED=1
  else result="**FAILED** (exit $code)"; FAILED=1; fi
  if [ "$passed" -eq 0 ] && [ "$failed" -eq 0 ]; then passed="—" failed="—" ignored="—"; fi
  # Tests that skipped themselves: they count as passed for cargo.
  sed -nE 's/^(.*[^A-Za-z])?(SKIPPED \(.*)$/\2/p' "$log" | sort | uniq -c | sed -E "s|^ *([0-9]+) |$name: \1 × |" >> "$OUT/skipped.txt"
  echo "| $name | $result | $passed | $failed | $ignored | ${secs} s |" >> "$SUMMARY"
  echo "   $result ($secs s)"
  # The names of what failed, for the list at the end.
  [ "$code" -eq 0 ] || failures "$log" | cut -c1-240 | awk -v name="$name" '{print name ": " $0}' >> "$OUT/failures.txt"
}

# skip <name> <log> <reason>
skip() {
  wanted "$2" || return 0
  SKIPPED=1
  set -- "$1" "$3"
  echo "| $1 | skipped: $2 | — | — | — | — |" >> "$SUMMARY"
  echo "== $1: skipped ($2)"
}

P=""; for c in $WASM_CRATES; do P="$P -p $c"; done
A=""; for c in $ANDROID_CRATES; do A="$A -p $c"; done
: > "$OUT/failures.txt"
: > "$OUT/skipped.txt"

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
step "clippy (wasm32, gallery)" clippy-wasm-gallery cargo clippy -p iron-gallery --lib --target wasm32-unknown-unknown -- -D warnings
# missing_const_for_thread_local is a clippy false positive on targets without
# native thread-local storage: it flags declarations that already use
# `const { ... }` (iron-engine-runtime's conductor). Only that lint is turned off.
# shellcheck disable=SC2086
step "clippy (Android)" clippy-android cargo clippy --target aarch64-linux-android $A --all-targets -- -D warnings -A clippy::missing_const_for_thread_local
step "tests (debug)" test-debug cargo test --workspace --locked --no-fail-fast -- --show-output
if [ -n "$SKIP_RELEASE" ]; then
  skip "tests (release)" test-release "--skip-release"
  skip "time budgets (release, serial)" time-budgets "--skip-release"
  skip "time budgets, other crates (release, serial)" time-budgets-crates "--skip-release"
  skip "time budgets, gallery scripts" time-budgets-scripts "--skip-release"
  skip "desktop (gallery scripts)" desktop "--skip-release"
  skip "desktop (scripts of the subfolders)" desktop-more "--skip-release"
else
  step "tests (release)" test-release cargo test --workspace --locked --release --no-fail-fast -- --show-output
  # The wall-clock budgets, alone and one at a time: no other test competes.
  step "time budgets (release, serial)" time-budgets env IRON_TIME_BUDGETS=1 cargo test --release --no-fail-fast -p iron-engine-ui --features charts,declarative --lib --test charts --test docking --test grid --test perf --test text --test gpu -- --test-threads=1 --show-output
  # The same budgets in the tests of the other crates (the engine's own
  # are in the step above).
  step "time budgets, other crates (release, serial)" time-budgets-crates env IRON_TIME_BUDGETS=1 cargo test --release --no-fail-fast -p iron-components-document -p iron-controls -p iron-engine-core -p iron-layout -p iron-mcp -p iron-router -p iron-engine-runtime -p iron-scene3d -p md3-design -p iron-gallery -- --test-threads=1 --show-output
  # The gallery scripts that have limits of time. The steps with every script
  # run next to other work and do not judge them (--no-time-limits).
  step "time budgets, gallery scripts" time-budgets-scripts sh -c 'cargo build -q --release -p iron-gallery && cargo run -q --release -p iron-engine-cli -- test $(grep -rlE "\"max_([a-z_]+_ms_|jank)" examples/iron-gallery/scripts) --launch "$2/release/iron-gallery.exe" --platform desktop --report "$1/times"' _ "$OUT" "$BUILT"
  # The gallery scripts on the desktop, in release, with a data folder
  # of the run (`iron test` gives the launched app its own; the user's saved
  # profile, capture protection on, refused the captures). Only Android ran
  # them before, and an MCP wait that hung on the desktop went unseen.
  # Every page passes the accessibility, fault and cleanup checks
  # (24-every-page) and looks as its baseline (25-visual-baselines), kept in
  # examples/iron-gallery/baselines from run to run (outside target/).
  step "desktop (gallery scripts)" desktop env IRON_MCP_BASELINES="$PWD/examples/iron-gallery/baselines" sh -c 'cargo build -q --release -p iron-gallery && cargo run -q --release -p iron-engine-cli -- test examples/iron-gallery/scripts --no-time-limits --launch "$2/release/iron-gallery.exe" --platform desktop --report "$1"' _ "$OUT" "$BUILT"
  # The scripts of the subfolders: partial paint against the full frame, the
  # visitor's tasks, round trips and the rest (functions/ is for tools/function-map.sh).
  step "desktop (scripts of the subfolders)" desktop-more sh -c 'cargo build -q --release -p iron-gallery && cargo run -q --release -p iron-engine-cli -- test $(ls -d examples/iron-gallery/scripts/*/ | grep -v /functions/) --no-time-limits --launch "$2/release/iron-gallery.exe" --platform desktop --report "$1/more"' _ "$OUT" "$BUILT"
fi
# The checks of the old GitHub workflow.
step "features: facade without defaults" feat-facade cargo test -p iron-engine-ui --no-default-features -- --show-output
step "features: components without defaults" feat-components cargo test -p iron-components --no-default-features -- --show-output
step "features: host without defaults (Direct3D 11 alone)" feat-host cargo test -p iron-host-winit --no-default-features -- --show-output
step "features: facade with Direct3D 11 alone" feat-facade-d3d11 cargo clippy -p iron-engine-ui --lib --no-default-features --features window-host,native-accessibility,font-geist,font-roboto,image-png,docking,components-data,components-media,inspector,mcp -- -D warnings
step "features: renderer contracts without wgpu" feat-gpu-contracts cargo test -p iron-gpu-wgpu --lib --no-default-features -- --show-output
step "features: icons, every font" feat-icons-all cargo test -p md3-icons --all-features
step "features: per-thread values in the one table (as on Android)" feat-thread-store cargo test -p iron-thread-store --features single-key
step "features: icons, no font" feat-icons-none cargo test -p md3-icons --no-default-features
step "features: every feature of every crate" feat-all bash tools/check-features.sh
step "docs (no warnings)" docs env RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked --keep-going
if rustup toolchain list 2>/dev/null | grep -q '^1\.90'; then
  step "MSRV 1.90 (check)" msrv cargo +1.90.0 check --workspace --all-targets --locked
else
  skip "MSRV 1.90 (check)" msrv "toolchain 1.90.0 not installed"
fi
step "types: Linux, macOS and iOS" platforms sh tools/check-platforms.sh
step "size budget: router (wasm)" size-router sh tools/check-router-size.sh
step "size budget: reactive graph (wasm)" size-graph sh tools/check-graph-size.sh
step "bindings (C and Python)" bindings powershell -NoProfile -File tools/check-bindings.ps1 -RequirePython -RequireNode
step "wasm (Node)" wasm-node sh tools/test-wasm.sh
CHROMEDRIVER=${CHROMEDRIVER:-$HOME/.cache/chromedriver-158/chromedriver-win64/chromedriver.exe}
if [ -n "$SKIP_CHROME" ]; then skip "wasm (Chrome)" wasm-chrome "--skip-chrome"
elif [ ! -x "$CHROMEDRIVER" ] && ! command -v chromedriver >/dev/null 2>&1; then skip "wasm (Chrome)" wasm-chrome "no chromedriver"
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
if ! wanted android && ! wanted android-package; then START_EMULATOR=""; fi
if ! has_device && [ -n "$START_EMULATOR" ] && [ -x "$SDK/emulator/emulator.exe" ]; then
  AVD=${IRON_ANDROID_AVD:-$("$SDK/emulator/emulator.exe" -list-avds 2>/dev/null | head -1)}
  if [ -n "$AVD" ]; then
    echo "== starting the emulator $AVD"
    "$SDK/emulator/emulator.exe" -avd "$AVD" -no-snapshot-save > "$OUT/emulator.log" 2>&1 &
    EMULATOR=$!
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
  skip "Android (gallery package)" android-package "no device or emulator attached"
  skip "Android (gallery scripts)" android "no device or emulator attached (--android starts the emulator)"
elif [ -n "${IRON_ANDROID_PACKAGE:-}" ]; then
  # Another app, already open on the device.
  step "Android scripts (${IRON_ANDROID_PACKAGE})" android cargo run -q --release -p iron-engine-cli -- test     "${IRON_ANDROID_SCRIPTS:-examples/iron-gallery/scripts}"     --no-time-limits --android --package "$IRON_ANDROID_PACKAGE" --platform android --report "$OUT/android"
else
  step "Android (gallery package)" android-package sh tools/package-gallery-android.sh --install
  step "Android (gallery scripts)" android cargo run -q --release -p iron-engine-cli -- test     "${IRON_ANDROID_SCRIPTS:-examples/iron-gallery/scripts}"     --no-time-limits --android --package com.ironengine.gallery --platform android --report "$OUT/android"
fi
if [ -n "$STARTED_EMULATOR" ]; then
  "$ADB" emu kill > /dev/null 2>&1
  # It writes its disk while it closes: who called may end what is left.
  i=0
  while [ $i -lt 60 ] && kill -0 "$EMULATOR" 2>/dev/null; do i=$((i + 1)); sleep 1; done
fi

if [ -n "$BUILDS" ] || [ -n "$ONLY" ]; then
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

if [ "$WATCH" != 0 ] && [ "$(sources)" != "$SOURCES" ]; then
  FAILED=1
  echo "| sources | **FAILED**: they changed while the battery ran, so the steps tested different code | — | — | — | — |" >> "$SUMMARY"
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
  if [ -s "$OUT/skipped.txt" ]; then
    echo
    echo "## Tests that skipped themselves (counted as passed)"
    echo
    sed 's/^/- /' "$OUT/skipped.txt"
  fi
} >> "$SUMMARY"

echo
cat "$SUMMARY"
[ "$FAILED" -eq 0 ] || exit 1
[ "$SKIPPED" -eq 0 ] || exit 3
exit 0
