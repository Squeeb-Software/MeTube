# MeTube

A native Linux desktop app (GTK3, written in Rust) for the YouTube videos you've downloaded with yt-dlp. It works offline and has no server or browser involved: it shows your folders as a YouTube-style library, plays videos inside the window with mpv, downloads new videos, and follows YouTube and Invidious feeds.

## Install

On Debian 13 (amd64), add the MeTube APT repository so updates arrive with `apt upgrade`:

```sh
sudo curl -fsSLo /usr/share/keyrings/metube-archive-keyring.gpg https://squeeb-software.github.io/MeTube/metube-archive-keyring.gpg
echo "deb [signed-by=/usr/share/keyrings/metube-archive-keyring.gpg] https://squeeb-software.github.io/MeTube stable main" | sudo tee /etc/apt/sources.list.d/metube.list
sudo apt update && sudo apt install metube
```

Or download the `.deb` from [Releases](https://github.com/Squeeb-Software/MeTube/releases) and run `sudo apt install ./metube_*_amd64.deb`.

Either way, this pulls in `mpv` (the player) and `ffmpeg` (thumbnails and merging). For downloads, install a current yt-dlp. Debian's own yt-dlp package is usually too old for YouTube:

```sh
sudo apt install pipx && pipx install "yt-dlp[default]"
```

Start MeTube from your applications menu, or run `metube`.

### Coming from MeTube 1 (the web version)

Your watch progress, playlists, folder names and feeds can come with you. Use **Libraries → Import from MeTube 1…** and pick the old `data/` folder, or run:

```sh
metube --import-v1 ~/path/to/old/MeTube/data
```

## What it does

- **Library:** home page with Continue watching and Recently added, all videos (with sorting and a "hide watched" filter), folders, channels, playlists and search. Thumbnails come from yt-dlp's sidecar images, or are generated with ffmpeg.
- **Player:** mpv runs inside the window, so every codec works (HEVC, AV1, VP9, MKV and so on). Playback resumes where you left off and you can autoplay the next video. Double-click or press **F** for fullscreen. Subtitles next to the video are loaded automatically.
- **Multiple libraries:** add as many folders or drives as you like. A library whose drive is unplugged just shows as missing.
- **Organising:** give folders friendly names and descriptions (the folders on disk keep their names). Move videos between folders together with their `.info.json`, thumbnail and subtitles. Use multi-select for bulk moves, playlist adds, or marking videos watched.
- **Playlists:** your own playlists never move files. Playlists downloaded into `playlist_dl/` folders show up too.
- **Download:** paste a video, playlist or channel link (**Ctrl+V** anywhere opens the dialog) and pick a folder. Failures are explained in plain words (bot check, outdated yt-dlp, rate limit, full drive and so on) and retried automatically with a different strategy. You can also download with your browser's cookies, or update yt-dlp with one click.
- **Feeds:** YouTube channel, playlist and RSS links, plus Invidious feeds, including your private subscriptions feed. Tokens are hidden on screen. Each video can be downloaded, opened online, or watched if you already have it.
- **Tidy up:** finds unfinished downloads, duplicates and empty folders, and can fetch missing titles and descriptions for videos that only have a filename. Archiving moves files into `archived/` and never deletes anything.

## Keys

| Key | Action |
| --- | --- |
| Ctrl+F | Search |
| Ctrl+V | Download the link on the clipboard |
| Alt+← / Backspace / mouse back button | Back |
| F5 | Rescan |
| Space | Pause (in the player) |
| ← / → | Seek 5 seconds (in the player) |
| ↑ / ↓ | Seek 1 minute (in the player) |
| F | Fullscreen (in the player) |
| Esc | Leave fullscreen, or go back (in the player) |
| Shift+N | Next video (in the player) |

All other mpv keys work in the player too: `9`/`0` volume, `m` mute, `j` subtitles, `[` `]` speed.

## Data

MeTube keeps its own data in `~/.local/share/metube/`:

- watch progress
- playlists
- folder names
- libraries
- feeds
- download history
- caches

The files use the same format as MeTube 1. Your video folders are only changed when you move or archive something, or download into them.

Options: `--library DIR` adds a library, `--data DIR` uses another data folder, and `--system-theme` uses your GTK theme instead of MeTube's dark theme.

## Building

You need Rust, `libgtk-3-dev` and `dpkg-dev`.

```sh
cargo build --release          # target/release/metube
./packaging/build-deb.sh       # target/metube_<version>_amd64.deb
cargo test                     # unit tests
cargo test -- --ignored        # also a real yt-dlp download (needs internet)
```

Releases are built by GitHub Actions: bump `version` in `Cargo.toml`, add a CHANGELOG entry, then push a tag:

```sh
git tag -a v2.1.0 -m "MeTube v2.1.0" && git push origin main v2.1.0
```

The workflow builds the `.deb` on Debian 13, attaches it to the GitHub release and publishes it to the APT repository (the `gh-pages` branch, signed with the `APT_SIGNING_KEY` secret).

Embedding mpv in the window needs an X11 session (XFCE, MATE, Cinnamon and others). On Wayland, videos play in a separate mpv window.

## Licence

MeTube is free software, released under the [GNU General Public License v3.0 or later](LICENSE).
