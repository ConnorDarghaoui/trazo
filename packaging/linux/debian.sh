#!/bin/sh
set -eu

version=$1
binario=$2
salida=$3
raiz=$(mktemp -d)
trap 'rm -rf "$raiz"' EXIT

install -Dm755 "$binario" "$raiz/usr/bin/trazo"
install -Dm644 packaging/linux/trazo.desktop "$raiz/usr/share/applications/trazo.desktop"
install -Dm644 crates/trazo-desktop/assets/fonts/cantarell-ofl.txt "$raiz/usr/share/doc/trazo/cantarell-ofl.txt"
mkdir -p "$raiz/DEBIAN"
cat >"$raiz/DEBIAN/control" <<CONTROL
Package: trazo
Version: $(printf '%s' "$version" | sed 's/-/~/')
Architecture: amd64
Maintainer: ConnorDarghaoui <24283500+ConnorDarghaoui@users.noreply.github.com>
Depends: libc6 (>= 2.39), libgcc-s1, libwayland-client0, libx11-6, libxcb1, libxkbcommon0, libxkbcommon-x11-0, libvulkan1
Suggests: ffmpeg, libarchive-tools, mesa-vulkan-drivers
Section: graphics
Priority: optional
Homepage: https://github.com/ConnorDarghaoui/trazo
Description: Editor raster y de animación 2D
CONTROL
mkdir -p "$salida"
dpkg-deb --root-owner-group --build "$raiz" "$salida/trazo_${version}_amd64.deb"
