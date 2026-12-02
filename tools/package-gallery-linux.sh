#!/usr/bin/env bash
# Gallery package for Linux (equivalent of tools/package-gallery-macos.sh).
# Usage: tools/package-gallery-linux.sh [output-name]
# Produces in target/dist/<name>/:
#   iron-gallery/            portable folder (bin/, share/applications, icon, licenses)
#   <name>.tar.gz            the portable folder, compressed
#   Iron_Gallery.AppDir/     AppImage layout (AppRun, .desktop, icon, usr/bin)
#   <name>.AppImage          only when `appimagetool` is on the PATH
#   <name>.deb               only when `dpkg-deb` is on the PATH
#   SHA256SUMS.csv
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
linux_tools="$root/tools/linux"
target_dir="${CARGO_TARGET_DIR:-$root/target}"
dist="$root/target/dist"
icon_source="$root/examples/iron-gallery/web/icon.png"

die() { echo "$*" >&2; exit 1; }

parse_args() {
  name="${1:-iron-gallery-linux-$(date +%Y%m%d-%H%M%S)}"
  [[ "$name" =~ ^[a-zA-Z0-9_-]+$ ]] || die "The output name must be a simple, safe name."
  dest="$dist/$name"
  [[ ! -e "$dest" ]] || die "The package already exists; it will not be overwritten."
}

package_version() {
  cargo metadata --format-version 1 --no-deps | python3 -I -c \
    'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="iron-gallery"))'
}

deb_arch() {
  case "$(uname -m)" in
    x86_64) echo amd64 ;;
    aarch64) echo arm64 ;;
    *) uname -m ;;
  esac
}

build_binary() {
  cargo build --release --locked -p iron-gallery
  binary="$target_dir/release/iron-gallery"
  [[ -x "$binary" ]] || die "Binary not found: $binary"
}

copy_licenses() {
  local into="$1" file
  for file in LICENSE LICENSE-MIT LICENSE-APACHE NOTICE.md; do cp "$file" "$into/"; done
  cp crates/iron-engine-ui/README.md "$into/LIBRARY_API.md"
  mkdir -p "$into/licenses/material-symbols"
  cp crates/md3-icons/assets/material-symbols/LICENSE \
     crates/md3-icons/assets/material-symbols/provenance.json "$into/licenses/material-symbols/"
  cargo metadata --format-version 1 --filter-platform "$(rustc -vV | sed -n 's/^host: //p')" \
    | python3 -I "$root/tools/macos/license_inventory.py" "$into"
}

make_portable() {
  local portable="$dest/iron-gallery"
  mkdir -p "$portable/bin" "$portable/share/applications" "$portable/share/icons/hicolor/256x256/apps"
  install -m 755 "$binary" "$portable/bin/iron-gallery"
  install -m 644 "$linux_tools/iron-gallery.desktop" "$portable/share/applications/"
  install -m 644 "$icon_source" "$portable/share/icons/hicolor/256x256/apps/iron-gallery.png"
  copy_licenses "$portable"
  tar -C "$dest" -czf "$dest/$name.tar.gz" iron-gallery
}

make_appdir() {
  local appdir="$dest/Iron_Gallery.AppDir"
  mkdir -p "$appdir/usr/bin" "$appdir/usr/share/applications" \
           "$appdir/usr/share/icons/hicolor/256x256/apps"
  install -m 755 "$linux_tools/AppRun" "$appdir/AppRun"
  install -m 755 "$binary" "$appdir/usr/bin/iron-gallery"
  install -m 644 "$linux_tools/iron-gallery.desktop" "$appdir/iron-gallery.desktop"
  install -m 644 "$linux_tools/iron-gallery.desktop" "$appdir/usr/share/applications/"
  install -m 644 "$icon_source" "$appdir/iron-gallery.png"
  install -m 644 "$icon_source" "$appdir/usr/share/icons/hicolor/256x256/apps/iron-gallery.png"
  ln -s iron-gallery.png "$appdir/.DirIcon"
  if command -v appimagetool >/dev/null 2>&1; then
    ARCH="$(uname -m)" appimagetool "$appdir" "$dest/$name.AppImage"
  else
    echo "appimagetool missing: AppDir ready at $appdir (no .AppImage)." >&2
  fi
}

make_deb() {
  command -v dpkg-deb >/dev/null 2>&1 || { echo "dpkg-deb missing: no .deb." >&2; return 0; }
  local deb="$dest/deb" doc
  doc="$deb/usr/share/doc/iron-gallery"
  mkdir -p "$deb/DEBIAN" "$deb/usr/bin" "$deb/usr/share/applications" \
           "$deb/usr/share/icons/hicolor/256x256/apps" "$doc"
  install -m 755 "$binary" "$deb/usr/bin/iron-gallery"
  install -m 644 "$linux_tools/iron-gallery.desktop" "$deb/usr/share/applications/"
  install -m 644 "$icon_source" "$deb/usr/share/icons/hicolor/256x256/apps/iron-gallery.png"
  cp -r "$dest/iron-gallery/licenses" "$dest/iron-gallery/THIRD_PARTY_NOTICES.md" "$doc/"
  install -m 644 LICENSE "$doc/copyright"
  cat > "$deb/DEBIAN/control" <<EOF
Package: iron-gallery
Version: $(package_version)
Section: devel
Priority: optional
Architecture: $(deb_arch)
Maintainer: Iron Engine UI <noreply@localhost>
Depends: libc6, libxkbcommon0, libwayland-client0, libvulkan1 | libgl1, libgtk-4-1, libwebkitgtk-6.0-4
Recommends: zenity, xdg-utils, wl-clipboard | xclip
Description: Component gallery of Iron Engine UI
 Demonstration of the Material 3 components of Iron Engine UI.
EOF
  dpkg-deb --root-owner-group --build "$deb" "$dest/$name.deb" >/dev/null
  rm -rf "$deb"
}

write_checksums() {
  ( cd "$dest" && {
      echo "Path,SHA256"
      find . -type f ! -name SHA256SUMS.csv -print0 | sort -z | while IFS= read -r -d '' file; do
        printf '"%s","%s"\n' "${file#./}" "$(sha256sum "$file" | cut -d' ' -f1)"
      done
    } > SHA256SUMS.csv )
}

main() {
  parse_args "$@"
  cd "$root"
  build_binary
  mkdir -p "$dest"
  make_portable
  make_appdir
  make_deb
  write_checksums
  ls -1 "$dest"
}

main "$@"
