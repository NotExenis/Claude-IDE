#!/bin/sh
# Packs a release binary as a plain tarball, the source for the Arch (AUR / pacman) package and the
# Flatpak:
#
#   packaging/linux/build-tarball.sh <binary> <version> [out-dir]
#
# Layout (a usr-style prefix, so packagers can copy it as is):
#   claude-ide-<version>/bin/claude-ide
#   claude-ide-<version>/share/applications/claude-ide.desktop
#   claude-ide-<version>/share/icons/hicolor/<size>/apps/claude-ide.png (+ scalable svg)
#   claude-ide-<version>/share/metainfo/io.github.NotExenis.Sennit.metainfo.xml
#   claude-ide-<version>/share/doc/claude-ide/{LICENSE-MIT,LICENSE-APACHE,NOTICE,THIRD_PARTY_LICENSES.txt}
set -eu
bin="${1:?usage: build-tarball.sh <binary> <version> [out-dir]}"
version="${2:?usage: build-tarball.sh <binary> <version> [out-dir]}"
out="${3:-dist}"
here="$(cd "$(dirname "$0")/../.." && pwd)"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
root="$work/claude-ide-$version"

install -Dm755 "$bin" "$root/bin/claude-ide"
install -Dm644 "$here/packaging/linux/claude-ide.desktop" "$root/share/applications/claude-ide.desktop"
for s in 16 24 32 48 64 128 256 512; do
  install -Dm644 "$here/packaging/icons/icon-$s.png" "$root/share/icons/hicolor/${s}x${s}/apps/claude-ide.png"
done
install -Dm644 "$here/packaging/icons/icon.svg" "$root/share/icons/hicolor/scalable/apps/claude-ide.svg"
install -Dm644 "$here/packaging/flatpak/io.github.NotExenis.Sennit.metainfo.xml" \
  "$root/share/metainfo/io.github.NotExenis.Sennit.metainfo.xml"
for f in LICENSE-MIT LICENSE-APACHE NOTICE THIRD_PARTY_LICENSES.txt; do
  [ -f "$here/$f" ] && install -Dm644 "$here/$f" "$root/share/doc/claude-ide/$f"
done

mkdir -p "$out"
file="$out/claude-ide-$version-linux-x86_64.tar.gz"
tar -C "$work" --owner=0 --group=0 --numeric-owner -czf "$file" "claude-ide-$version"
echo "built $file"
