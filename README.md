# MeTube

An offline, Jellyfin-style media server for videos you've downloaded with yt-dlp.
It runs on plain Python 3 with no packages to install, and works without internet.

## Quick start

```bash
./download.sh "https://www.youtube.com/watch?v=..."     # optional helper, saves into ./library
python3 server.py                                       # then open http://localhost:8096
```

Point it at an existing folder:

```bash
python3 server.py --library ~/Videos/YouTube
```

**Several libraries:** open the **Libraries** page to add more folders, for example a second drive. A folder picker helps you find them.
You can also rename or remove libraries there. Removing one only makes MeTube forget it, and the files stay put.
The list is saved in `data/libraries.json`, so you only need `--library` once (or never).
If a drive is unplugged, its library is shown as "not found" and its videos come back when it's mounted again.
Libraries can't be nested inside each other, since every video would then show up twice.

To watch from your phone or TV on the same network, add `--host 0.0.0.0`.
There is no login, so only do this on a network you trust. Anyone who can reach the page can also add library folders and move files.

## Features

- **Home page:** Continue watching, recently added, channels, playlists, and a row of random unwatched videos.
- **Browse:** every video, by channel, or by playlist. Sort by date added, upload date, title, length or views. Filter by unwatched, in progress or watched.
- **Player:** resumes where you stopped, marks a video watched at 92%, plays the next one automatically, has theater mode and remembers your speed and caption choices.
- **Metadata:** title, channel, upload date, views, likes, description (timestamps in it are clickable), tags, chapters and subtitles, read from yt-dlp's sidecar files. `.srt` files are converted to WebVTT on the fly.
- **Files with no metadata still work:** the title comes from the filename (yt-dlp's `：` `？` `｜` swaps are turned back into normal characters), and ffmpeg makes a thumbnail and reads the duration (if it's installed).
- **Search** (press `/`) across titles, channels, playlists and tags.
- **Keyboard:** `k`/space to play or pause, `j`/`l` for ±10s, arrows for ±5s, `f` fullscreen, `t` theater, `m` mute, `c` cycle captions, `<`/`>` speed, `n` next, `0`–`9` to jump.

## Downloading

Click **Download** (top right), or paste a link anywhere on the page.
You can paste a video, playlist or channel link, or several links one per line.
- **Where it goes:** pick a folder for a video. Playlists and channels default to your `playlist_dl/` or `channel_dl/` folder, inside a sub-folder named after the playlist or channel.
- **Video links that are part of a playlist** ask whether you want just the video or the whole playlist.
- **Options:** quality, English subtitles, and the info and thumbnail files (for proper titles, chapters and descriptions).
- **Queue:** downloads run one at a time (YouTube is less likely to block you that way) and show live progress. The list survives restarts. Anything interrupted can be retried, and yt-dlp resumes partial files.
- **Live progress:** the Download button shows the current percentage, or a red ! if something failed recently.

**When yt-dlp fails** (it often does: YouTube changes things weekly), the error is explained in plain words, and the full log is one click away. MeTube also tries again by itself when that can help, changing its approach each time:
- **subtitle or rate-limit errors** → retry without subtitles, or wait and retry
- **"format not available" or ffmpeg errors** → retry with a simpler single-file format
- **challenge or decoding errors** → retry with yt-dlp's latest challenge solver; if that still fails, it asks you to update
- **network or 403 errors** → retry with increasing waits
- **"confirm you're not a bot" or age-restricted** → points you to **If downloads fail… → use cookies from your browser**
- **deleted, private or broken links** → no retry, just an explanation

**Update yt-dlp** in the Download window updates yt-dlp the right way for how it was installed (`pipx upgrade yt-dlp` on this machine).
For playlists, the videos that worked are kept, and **Retry failed items** re-downloads only the broken ones.

## Feeds

The **Feeds** page follows channels without needing a YouTube account. You can paste:
- a YouTube channel or playlist link (`youtube.com/@name`; MeTube finds its RSS feed for you)
- a YouTube RSS link (`youtube.com/feeds/videos.xml?channel_id=…`)
- an Invidious feed: a channel, a playlist, or your private subscriptions feed (`…/feed/private?token=…`)

Each video shows its thumbnail, title, creator and date.
**Download** opens the Download window with the link filled in, and the other buttons open the video on the site it came from, or on YouTube.
Videos you already have show **Watch** instead.
You can filter by text, hide videos you already have, and hide Shorts.

Feeds are checked every 30 minutes while the server runs, and when you open the page.
Each feed's last fetched videos and thumbnails are cached in `data/`, so they still show offline.
Feed errors (an expired token, an Invidious instance that's down or showing a bot check, rate limits) are explained per feed, and the last good list stays visible.
Tokens are stored only in `data/feeds.json` and are hidden on screen.

## Organising

Your folders are the main way to organise. MeTube shows them as a browsable tree (in the sidebar and under **Folders**), and adds a few things on top:

- **Folder descriptions** come from an `info.txt` at the top of the library, one folder per line, written as `name (description)`.
  Names are matched loosely, so `spook slop` finds `spookslop`.
- **`channel_dl/<Name>/`** folders become channels and **`playlist_dl/<Name>/`** folders become playlists.
- **Moving videos:** click **Select**, tick some videos, then **Move to…**. You can also use **Move** on a video's page. You can create a folder from the same dialog.
  Each video moves together with its sidecar files (anything named `<video name>.*`), and nothing gets overwritten.
- **Tidy up** finds partial downloads (`.part`, `.ytdl`, unmerged `.f###` streams, rsync temp files), duplicate copies (same video ID, or same title and length), files browsers can't decode (e.g. HEVC), and empty folders.
  "Archive" moves things to `archived/<original path>`. **Nothing is ever deleted.**
- **Fetch video info** (on the Tidy up page) looks up every file that has a YouTube ID in its name, using yt-dlp.
  This adds the real title, channel, date, description, chapters and thumbnail. It needs internet once, and the results are saved in `data/meta/`, not next to your videos.
  Deleted or private videos are remembered, so they aren't retried.

- **Folder names:** raw folder names are shown in a friendlier form (`truth_nukes` → "Truth nukes", `channel_dl` → "Channel downloads").
  Use **Rename / describe** on a folder page to choose your own name and description. These are stored in `data/folder_names.json`.
  Folders on disk and `info.txt` are never renamed.
- **Your playlists:** add any videos to a playlist without moving them, using **Save** on a video, the ＋ button on a thumbnail, or **Select → Add to playlist**.
  On a playlist's page you can play it in order or shuffled, drag or use ↑ ↓ to reorder, remove videos (with undo), rename it or delete it.
  Deleting a playlist only deletes the list, never the videos. Playlists are stored in `data/playlists.json`.
  The playlists that come from `playlist_dl/` folders still appear alongside them under **From your downloads**.

Watch progress and playlists are tied to video IDs, so they survive moves.

## How files are matched

For a video `NAME.mp4`, MeTube looks in the same folder for:

| File | Used for |
|---|---|
| `NAME.info.json` | all metadata (`--write-info-json`) |
| `NAME.jpg` / `.webp` / `.png` | thumbnail (`--write-thumbnail`) |
| `NAME.<lang>.vtt` / `.srt` | subtitle tracks (`--write-subs`) |
| `NAME.description` | description, if there's no info.json |

Supported video files: `.mp4 .webm .mkv .m4v .mov .ogv`. MP4 (H.264/AAC) plays in every browser.
MKV/WebM with VP9 or AV1 plays in Chrome and Firefox, but Safari has trouble with them.
`download.sh` saves MP4 for that reason.

New downloads appear after you click **Rescan**.

## Data

Watch progress is stored in `data/state.json`. Fetched video info, generated thumbnails and file probes are also kept in `data/`.
Deleting the folder resets all of that. MeTube only changes your library when you move, archive or create folders.
