#!/bin/sh
# Checks the types of the code of the systems this machine cannot run: Linux,
# macOS and iOS. It proves that the code compiles, not that it works.
#
#   sh tools/check-platforms.sh [target]...
#
# Needs the targets (rustup target add <target>). On Windows,
# tools/pkg-config-types.cmd answers for the system libraries of Linux.
set -u
cd "$(dirname "$0")/.." || exit 1
case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*)
    PKG_CONFIG="$(pwd -W)/tools/pkg-config-types.cmd"
    export PKG_CONFIG PKG_CONFIG_ALLOW_CROSS=1 ;;
esac
FAILED=""
for target in ${*:-x86_64-unknown-linux-gnu aarch64-apple-darwin aarch64-apple-ios}; do
  echo "== $target"
  cargo check --keep-going --locked --workspace --exclude iron-bench --exclude resident-probe --target "$target" || FAILED="$FAILED $target"
done
[ -z "$FAILED" ] || { echo "does not compile for:$FAILED" >&2; exit 1; }
echo "every target compiles"
