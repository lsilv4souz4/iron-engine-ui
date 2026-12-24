#!/usr/bin/env sh
# Checks the iron-ffi C example and the Python bindings on Linux/macOS.
# Equivalent of tools/check-bindings.ps1 (Windows).
#   tools/check-bindings.sh [--release] [--target-dir <dir>]
set -eu

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PROFILE=debug
PROFILE_FLAG=""
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
while [ $# -gt 0 ]; do
  case "$1" in
    --release) PROFILE=release; PROFILE_FLAG="--release" ;;
    --target-dir) shift; TARGET_DIR="$1" ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
  shift
done

case "$(uname -s)" in
  Darwin) LIB=libiron_ffi.dylib; LIBPATH_VAR=DYLD_LIBRARY_PATH ;;
  *) LIB=libiron_ffi.so; LIBPATH_VAR=LD_LIBRARY_PATH ;;
esac

cd "$ROOT"
CARGO_TARGET_DIR="$TARGET_DIR" cargo build -p iron-ffi $PROFILE_FLAG

LIBDIR="$TARGET_DIR/$PROFILE"
if [ ! -f "$LIBDIR/$LIB" ]; then
  echo "FAIL: missing $LIBDIR/$LIB" >&2
  exit 1
fi

TMP="${TMPDIR:-/tmp}/iron-check-bindings"
rm -rf "$TMP"
mkdir -p "$TMP"
cc -std=c99 -Wall -Werror -I "$ROOT/crates/iron-ffi/include" \
  "$ROOT/crates/iron-ffi/examples/hello.c" -o "$TMP/hello" -L"$LIBDIR" -liron_ffi

if [ "$LIBPATH_VAR" = DYLD_LIBRARY_PATH ]; then
  DYLD_LIBRARY_PATH="$LIBDIR" "$TMP/hello" --check
else
  LD_LIBRARY_PATH="$LIBDIR" "$TMP/hello" --check
fi
echo "PASS: hello --check"

if command -v python3 >/dev/null 2>&1; then
  cd "$ROOT/bindings/python"
  export IRON_FFI_DLL="$LIBDIR/$LIB"
  python3 examples/headless_check.py
  python3 -m unittest discover -s tests -v
  echo "PASS: python bindings"
else
  echo "SKIP: python3 not found"
fi

# The browser .d.ts against what the wasm packages export (needs only
# node; uses bindings/js/pkg-web too when it has been built).
if command -v node >/dev/null 2>&1; then
  (cd "$ROOT/bindings/js" && node --test)
  echo "PASS: browser d.ts"
else
  echo "SKIP: node not found (browser d.ts)"
fi

# Node, through the iron-js .wasm (bindings/node).
if command -v node >/dev/null 2>&1 && command -v wasm-bindgen >/dev/null 2>&1; then
  cd "$ROOT/bindings/node"
  CARGO_TARGET_DIR="$TARGET_DIR" node build.mjs
  node --test
  echo "PASS: node bindings"
else
  echo "SKIP: node or wasm-bindgen not found"
fi
# What was built there is of use only to look into a failure.
rm -rf "$TMP"
