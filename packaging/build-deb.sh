#!/bin/sh
# Build target/metube_<version>_<arch>.deb  (needs cargo, dpkg-dev)
set -eu
cd "$(dirname "$0")/.."
cargo build --release
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
ARCH=$(dpkg --print-architecture)
ROOT=target/deb/metube_${VERSION}_${ARCH}
rm -rf "$ROOT"
install -Dm755 target/release/metube "$ROOT/usr/bin/metube"
install -Dm644 packaging/metube.desktop "$ROOT/usr/share/applications/metube.desktop"
install -Dm644 packaging/metube.svg "$ROOT/usr/share/icons/hicolor/scalable/apps/metube.svg"
install -Dm644 README.md "$ROOT/usr/share/doc/metube/README.md"
cat > "$ROOT/usr/share/doc/metube/copyright" <<COPYRIGHT
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: MeTube
Source: https://github.com/Squeeb-Software/MeTube

Files: *
Copyright: 2026 ambrose
License: GPL-3.0+
 This program is free software: you can redistribute it and/or modify
 it under the terms of the GNU General Public License as published by
 the Free Software Foundation, either version 3 of the License, or
 (at your option) any later version.
 .
 On Debian systems, the full text of the GNU General Public License
 version 3 can be found in /usr/share/common-licenses/GPL-3.
COPYRIGHT
chmod 644 "$ROOT/usr/share/doc/metube/copyright"
install -Dm644 CHANGELOG.md "$ROOT/usr/share/doc/metube/CHANGELOG.md"

# shared-library dependencies, worked out from the binary
mkdir -p target/deb/debian
printf 'Source: metube\n\nPackage: metube\nArchitecture: any\n' > target/deb/debian/control
LIBS=$(cd target/deb && dpkg-shlibdeps -O "../../$ROOT/usr/bin/metube" 2>/dev/null | sed 's/^shlibs:Depends=//')

SIZE=$(du -sk "$ROOT" | cut -f1)
mkdir -p "$ROOT/DEBIAN"
cat > "$ROOT/DEBIAN/control" <<CONTROL
Package: metube
Version: $VERSION
Architecture: $ARCH
Maintainer: ambrose <364239721+librelifecode@users.noreply.github.com>
Installed-Size: $SIZE
Depends: $LIBS, mpv, ffmpeg
Recommends: pipx
Suggests: deno
Section: video
Priority: optional
Homepage: https://github.com/Squeeb-Software/MeTube
Description: offline library, organiser and downloader for YouTube videos
 MeTube shows the videos you downloaded with yt-dlp as a YouTube-style
 library: folders, channels, playlists, search, resume where you left off,
 and a player (mpv) built into the window. It can download new videos and
 playlists with yt-dlp, explain and retry failed downloads, follow YouTube
 and Invidious RSS feeds, and tidy up leftovers and duplicates.
 .
 yt-dlp itself is best installed with pipx (pipx install "yt-dlp[default]"),
 because Debian's yt-dlp package is usually too old for YouTube.
CONTROL
dpkg-deb --root-owner-group --build "$ROOT" "target/metube_${VERSION}_${ARCH}.deb"
echo "Built target/metube_${VERSION}_${ARCH}.deb"
