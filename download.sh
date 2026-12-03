#!/usr/bin/env bash
# Download videos, playlists or whole channels into the MeTube library
# with all the sidecar files MeTube reads (metadata, thumbnail, subtitles).
#
#   ./download.sh "https://www.youtube.com/watch?v=..."
#   ./download.sh "https://www.youtube.com/@SomeChannel/videos"
#   LIBRARY=~/Videos/YouTube ./download.sh URL...
set -euo pipefail
LIBRARY="${LIBRARY:-$(dirname "$0")/library}"
[ $# -gt 0 ] || { echo "usage: $0 URL [URL...]"; exit 1; }

exec yt-dlp \
  -f "bv*[ext=mp4]+ba[ext=m4a]/b[ext=mp4]/bv*+ba/b" --merge-output-format mp4 \
  --write-info-json --write-thumbnail --convert-thumbnails jpg \
  --write-subs --write-auto-subs --sub-langs "en.*,-live_chat" --convert-subs vtt \
  --download-archive "$LIBRARY/.downloaded.txt" \
  -o "$LIBRARY/%(channel)s/%(upload_date)s - %(title)s [%(id)s].%(ext)s" \
  "$@"
