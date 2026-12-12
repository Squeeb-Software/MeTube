# Changelog

## v2.0.0 — 2026-12-12

A full rewrite as a native Linux desktop app, replacing the Python web server and browser front end.

- **Native GTK3 app in Rust:** one binary, installed from a `.deb` with a menu entry and icon. It starts instantly and scans 1,500 videos in under half a second.
- **mpv player built into the window:** every codec plays, including HEVC (which browsers couldn't play), with hardware decoding. It has mpv's on-screen controls and keys, resume, autoplay of the next video, fullscreen with F or a double-click, and automatic subtitles.
- **Everything from v1 carries over:** libraries, folders with friendly names, channels, your own playlists and folder playlists, search, multi-select, moving videos, tidy up and archive, metadata fetch, downloads with error explanations and smart retries, and YouTube and Invidious feeds.
- **Data import:** your MeTube 1 `data/` folder can be imported. Libraries → Import from MeTube 1, or `metube --import-v1 DIR`.
- **New:** an "Up next" sidebar, Ctrl+V to download a copied link, and right-click menus on videos (go to channel or folder, open the containing folder, copy the link, archive).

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
