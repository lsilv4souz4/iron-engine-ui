#!/usr/bin/env bash
# Gallery package for macOS.
# Usage: tools/package-gallery-macos.sh [--universal] [output-name]
#   --universal  builds arm64 and x86_64 and joins them with lipo (needs both targets
#                installed: rustup target add aarch64-apple-darwin x86_64-apple-darwin)
# Produces target/dist/<name>/Iron Gallery.app, licenses, SHA256SUMS.csv and <name>.zip.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
macos_tools="$root/tools/macos"
dist="$root/target/dist"

die() { echo "$*" >&2; exit 1; }

parse_args() {
  universal=0
  name=""
  for arg in "$@"; do
    case "$arg" in
      --universal) universal=1 ;;
      -*) die "Unknown option: $arg" ;;
      *) name="$arg" ;;
    esac
  done
  name="${name:-iron-gallery-macos-$(date +%Y%m%d-%H%M%S)}"
  [[ "$name" =~ ^[a-zA-Z0-9_-]+$ ]] || die "The output name must be a simple, safe name."
  dest="$dist/$name"
  [[ ! -e "$dest" ]] || die "The package already exists; it will not be overwritten."
}

select_targets() {
  if [[ "$universal" == 1 ]]; then
    targets=(aarch64-apple-darwin x86_64-apple-darwin)
  else
    case "$(uname -m)" in
      arm64) targets=(aarch64-apple-darwin) ;;
      x86_64) targets=(x86_64-apple-darwin) ;;
      *) die "Unsupported architecture: $(uname -m)" ;;
    esac
  fi
  local installed target
  installed="$(rustup target list --installed 2>/dev/null || true)"
  for target in "${targets[@]}"; do
    grep -qx "$target" <<<"$installed" || die "Target not installed: rustup target add $target"
  done
}

build_binary() {
  local target built=()
  for target in "${targets[@]}"; do
    cargo build --release -p iron-gallery --target "$target"
    built+=("target/$target/release/iron-gallery")
  done
  binary="$dest/iron-gallery.bin"
  mkdir -p "$dest"
  if [[ ${#built[@]} -gt 1 ]]; then
    lipo -create "${built[@]}" -output "$binary"
  else
    cp "${built[0]}" "$binary"
  fi
}

package_version() {
  cargo metadata --format-version 1 --no-deps | python3 -I -c \
    'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="iron-gallery"))'
}

make_app() {
  local app="$dest/Iron Gallery.app"
  mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
  mv "$binary" "$app/Contents/MacOS/iron-gallery"
  sed "s/@VERSION@/$(package_version)/g" "$macos_tools/Info.plist.in" > "$app/Contents/Info.plist"
  # Ad hoc signature: without it macOS on Apple Silicon refuses to run the binary.
  # It does not replace Developer ID signing or notarization for distribution.
  codesign --force --deep --sign - "$app"
}

copy_licenses() {
  local file
  for file in LICENSE LICENSE-MIT LICENSE-APACHE NOTICE.md; do cp "$file" "$dest/"; done
  cp crates/iron-engine-ui/README.md "$dest/LIBRARY_API.md"
  mkdir -p "$dest/licenses/material-symbols"
  cp crates/md3-icons/assets/material-symbols/LICENSE \
     crates/md3-icons/assets/material-symbols/provenance.json "$dest/licenses/material-symbols/"
  cargo metadata --format-version 1 --filter-platform "${targets[0]}" \
    | python3 -I "$macos_tools/license_inventory.py" "$dest"
}

write_checksums() {
  ( cd "$dest" && {
      echo "Path,SHA256"
      find . -type f ! -name SHA256SUMS.csv -print0 | sort -z | while IFS= read -r -d '' file; do
        printf '"%s","%s"\n' "${file#./}" "$(shasum -a 256 "$file" | cut -d' ' -f1)"
      done
    } > SHA256SUMS.csv )
}

main() {
  parse_args "$@"
  select_targets
  cd "$root"
  build_binary
  make_app
  copy_licenses
  write_checksums
  ( cd "$dist" && ditto -c -k --keepParent "$name" "$name.zip" )
  echo "$dist/$name.zip"
}

main "$@"
