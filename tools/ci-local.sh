#!/bin/sh
# Local CI: tests the newest commit of origin/main in a checkout of its own and
# publishes the result on the commit as a commit status (the mark beside the commit).
#
#   sh tools/ci-local.sh            test origin/main if it was not tested yet
#   sh tools/ci-local.sh --force    test it again
#   sh tools/ci-local.sh --no-status   do not publish (dry run of the tests)
#   any other option goes to tools/battery.sh (--skip-chrome, --android...)
#
# What it does: fetches origin, and when origin/main is a commit that has not
# been tested, checks it out (detached) in target/ci/src, a git worktree
# with a cargo target folder of its own (target/ci/target), runs
# tools/battery.sh of THAT commit there and keeps its summary in
# target/ci/reports/<commit>.md. The working copy and its build are not
# touched, so it can run while someone works.
#
# The commit gets a status on the server: "pending" while it runs, then
# "success", "warning" (a step was skipped) or "failure" with the counts. The server is the origin's (a
# Gitea-compatible forge that answers its API on the same address). Set
# IRON_CI_TOKEN when the server asks for a token; IRON_CI_API overrides the API
# address (default: <origin host>/api/v1).
#
# Nothing triggers this script by itself: run it by hand after a push, or from
# a scheduler or a CI runner. Only one run at a time (target/ci/lock).
#
# It tests Windows and Android; the first run builds everything from scratch
# in target/ci/target.
set -u
cd "$(dirname "$0")/.." || exit 1
ROOT=$(pwd)

FORCE="" STATUS=1 BATTERY_ARGS=""
for arg in "$@"; do
  case "$arg" in
    --force) FORCE=1 ;;
    --no-status) STATUS="" ;;
    *) BATTERY_ARGS="$BATTERY_ARGS $arg" ;;
  esac
done

CI="$ROOT/target/ci"
mkdir -p "$CI/reports"
if ! mkdir "$CI/lock" 2>/dev/null; then
  echo "another run holds $CI/lock (remove the folder if that run died)" >&2
  exit 3
fi
trap 'rmdir "$CI/lock" 2>/dev/null' EXIT INT TERM

git fetch -q origin main || { echo "could not fetch origin" >&2; exit 1; }
SHA=$(git rev-parse origin/main)
SHORT=$(git rev-parse --short origin/main)
if [ -z "$FORCE" ] && [ "$(cat "$CI/last-tested" 2>/dev/null)" = "$SHA" ]; then
  # The answer of a commit is the one it got, however many times it is asked.
  LAST=$(cat "$CI/last-result" 2>/dev/null || echo 1)
  case "$LAST" in 0) SAID="passed" ;; 3) SAID="passed, with steps skipped" ;; *) SAID="FAILED" ;; esac
  echo "origin/main ($SHORT) was already tested and $SAID: $CI/reports/$SHA.md (--force repeats it)"
  exit "$LAST"
fi

# https://host/owner/repo(.git) or ssh://git@host[:port]/owner/repo(.git)
URL=$(git remote get-url origin)
OWNER_REPO=$(echo "$URL" | sed -E 's|\.git$||; s|^.*[:/]([^/:]+/[^/]+)$|\1|')
API=${IRON_CI_API:-$(echo "$URL" | sed -E 's|^(https?://[^/]+)/.*$|\1|')/api/v1}
case "$API" in http*) ;; *) STATUS=""; echo "origin is not http: no status will be published (set IRON_CI_API)";; esac

# status <state> <description>: the mark on the commit.
status() {
  [ -n "$STATUS" ] || return 0
  body=$(printf '{"state":"%s","context":"battery (Windows)","description":"%s"}' "$1" "$2")
  if [ -n "${IRON_CI_TOKEN:-}" ]; then
    curl -s -m 20 -o /dev/null -X POST -H "Content-Type: application/json" \
      -H "Authorization: token $IRON_CI_TOKEN" -d "$body" "$API/repos/$OWNER_REPO/statuses/$SHA"
  else
    curl -s -m 20 -o /dev/null -X POST -H "Content-Type: application/json" \
      -d "$body" "$API/repos/$OWNER_REPO/statuses/$SHA"
  fi
}

echo "== testing origin/main $SHORT in $CI/src"
if [ -d "$CI/src/.git" ] || [ -f "$CI/src/.git" ]; then
  git -C "$CI/src" checkout -q --detach "$SHA" || exit 1
  git -C "$CI/src" clean -q -fd -e target
else
  git worktree add -q --detach "$CI/src" "$SHA" || exit 1
fi

# A summary of an earlier run must not pass for this one's.
STARTED="$CI/started"
: > "$STARTED"
status pending "running the battery"
(
  cd "$CI/src" || exit 1
  # shellcheck disable=SC2086
  CARGO_TARGET_DIR="$CI/target" sh tools/battery.sh $BATTERY_ARGS
) > "$CI/last-run.log" 2>&1
CODE=$?

SUMMARY=$(find "$CI/src/target/battery" -name SUMMARY.md -newer "$STARTED" 2>/dev/null | sort | tail -1)
if [ -n "$SUMMARY" ]; then
  cp "$SUMMARY" "$CI/reports/$SHA.md"
  # "8588 passed, 0 failed" over every row that has counts.
  COUNTS=$(awk -F'|' '$4 ~ /^ *[0-9]+ *$/ {p+=$4; f+=$5} END {printf "%d passed, %d failed", p, f}' "$SUMMARY")
else
  COUNTS="no summary (see target/ci/last-run.log)"
  [ "$CODE" -ne 0 ] || CODE=1
fi
echo "$CODE" > "$CI/last-result"
if [ "$CODE" -eq 0 ]; then
  status success "$COUNTS"
  echo "$SHA" > "$CI/last-tested"
  echo "ok: $SHORT — $COUNTS"
elif [ "$CODE" -eq 3 ]; then
  status warning "$COUNTS, steps skipped"
  echo "$SHA" > "$CI/last-tested"
  echo "INCOMPLETE: $SHORT — $COUNTS, steps skipped (report: $CI/reports/$SHA.md)"
else
  status failure "$COUNTS"
  # A failed commit is not tested again by itself; --force repeats it.
  echo "$SHA" > "$CI/last-tested"
  echo "FAILED: $SHORT — $COUNTS (report: $CI/reports/$SHA.md)"
fi
exit "$CODE"
