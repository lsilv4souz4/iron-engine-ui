#!/usr/bin/env sh
# Assembles the web gallery for GitHub Pages in target/pages.
#   tools/build-pages.sh [base]      (default base: /iron-engine-ui)
# Run tools/build-web.sh first. The copy declares its base path in
# <meta name="iron-router-base">, so routes work under the subfolder, and
# 404.html is the same page, so a direct link to a route opens the gallery.
# It also declares the build (`iron-build`, a hash of the script and the module,
# added to both addresses so a cached script never meets another build's module)
# and the size of the module (`iron-wasm-bytes`, for the progress bar: the
# server only tells the compressed size).
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BASE="${1:-/iron-engine-ui}"
WEB="$ROOT/examples/iron-gallery/web"
OUT="$ROOT/target/pages"
[ -f "$WEB/pkg/iron_gallery_bg.wasm" ] || { echo "run tools/build-web.sh first" >&2; exit 1; }
rm -rf "$OUT"
mkdir -p "$OUT/pkg"
cp "$WEB/pkg/iron_gallery.js" "$WEB/pkg/iron_gallery_bg.wasm" "$OUT/pkg/"
BUILD="$(cat "$OUT/pkg/iron_gallery.js" "$OUT/pkg/iron_gallery_bg.wasm" | sha256sum | cut -c1-12)"
BYTES="$(wc -c < "$OUT/pkg/iron_gallery_bg.wasm" | tr -d ' ')"
META="  <meta name=\"iron-router-base\" content=\"$BASE\">\n  <meta name=\"iron-build\" content=\"$BUILD\">\n  <meta name=\"iron-wasm-bytes\" content=\"$BYTES\">"
sed "s#<head>#<head>\n$META#" "$WEB/index.html" > "$OUT/index.html"
grep -q 'iron-router-base' "$OUT/index.html" || { echo "no <head> in index.html" >&2; exit 1; }
cp "$OUT/index.html" "$OUT/404.html"
# GitHub Pages must not run Jekyll over the files.
: > "$OUT/.nojekyll"
for f in "$WEB"/*; do
  case "$(basename "$f")" in index.html|pkg) ;; *) cp -R "$f" "$OUT/" ;; esac
done
echo "Done: $OUT (base $BASE)"
