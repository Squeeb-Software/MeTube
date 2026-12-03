# Changelog

## v1.0.0 — 2026-12-02

First release.

- **Library**: browse and stream downloaded videos offline (Range requests, MKV/WebM/MP4), with resume, subtitles and descriptions from yt-dlp sidecar files.
- **Multiple libraries**: add several YouTube folders; each appears as its own top-level folder.
- **Organising**: rename folders with friendly names and descriptions, move videos between folders, and multi-select.
- **Tidy up**: finds unfinished downloads, duplicates, unplayable codecs and empty folders. Archiving moves files to `archived/` and never deletes them.
- **Playlists**: your own playlists that don't move files, alongside the folder-based playlist and channel layout.
- **Download**: paste a video, playlist or channel URL to download with yt-dlp. Includes an error explainer, automatic retries with different strategies, a cookies-from-browser option and a yt-dlp update button.
- **Feeds**: follow YouTube and Invidious RSS feeds (including private token feeds), then download or open each video from there.
- YouTube-style dark theme.
