#!/usr/bin/env bash
# Emulates `cargo hack --each-feature` without installing extra tools.
# For every workspace member (listed in the root Cargo.toml [workspace] members):
#   1. cargo check -p <pkg> --locked --no-default-features
#   2. cargo check -p <pkg> --locked --no-default-features --features <f>   (one per feature, "default" skipped)
#   3. cargo check -p <pkg> --locked --all-features
# Library checks only (no --all-targets). Prints OK/FAIL per combo; exit 1 if any failed.
# Usage: tools/check-features.sh [pkg-filter]
set -u

ROOT="$(cd "$(dirname "$0")/.." && pwd)" || exit 1
cd "$ROOT" || exit 1

LOGDIR="$(mktemp -d 2>/dev/null || echo "${TMPDIR:-/tmp}/check-features-$$")"
mkdir -p "$LOGDIR" || exit 1

FILTER="${1:-}"

members=$(awk '/^members *= *\[/{p=1;next} p && /\]/{p=0} p' Cargo.toml \
    | sed -e 's/[",]//g' -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//' \
    | grep -v '^$')

total=0
failed=0
fails=()
combo_no=0

run_combo() {
    local pkg="$1"
    shift
    total=$((total + 1))
    combo_no=$((combo_no + 1))
    local label="$pkg $*"
    local log="$LOGDIR/combo-$combo_no.log"
    if cargo check -p "$pkg" --locked "$@" >"$log" 2>&1; then
        echo "OK   $label"
    else
        echo "FAIL $label   (log: $log)"
        failed=$((failed + 1))
        fails+=("$label")
    fi
}

while IFS= read -r member; do
    [ -z "$member" ] && continue
    manifest="$ROOT/$member/Cargo.toml"
    [ -f "$manifest" ] || { echo "SKIP $member (no Cargo.toml)"; continue; }

    pkg=$(awk '/^\[package\]/{p=1;next} /^\[/{p=0} p && /^name *=/{print; exit}' "$manifest" \
        | sed -e 's/^name *= *"//' -e 's/".*$//')
    [ -n "$pkg" ] || { echo "SKIP $member (no package name)"; continue; }

    if [ -n "$FILTER" ] && [ "$pkg" != "$FILTER" ]; then
        continue
    fi

    features=$(awk '/^\[features\]/{p=1;next} /^\[/{p=0} p' "$manifest" \
        | grep -E '^[A-Za-z0-9_-]+ *=' \
        | sed -e 's/ *=.*$//' \
        | grep -vx 'default' || true)

    run_combo "$pkg" --no-default-features
    while IFS= read -r feat; do
        [ -z "$feat" ] && continue
        run_combo "$pkg" --no-default-features --features "$feat"
    done <<< "$features"
    run_combo "$pkg" --all-features
done <<< "$members"

echo
echo "Combos checked: $total"
echo "Failed:         $failed"
if [ "$failed" -gt 0 ]; then
    echo "Failing combos:"
    for f in ${fails[@]+"${fails[@]}"}; do
        echo "  - $f"
    done
    echo "Logs: $LOGDIR"
    exit 1
fi
rm -rf "$LOGDIR"
exit 0
