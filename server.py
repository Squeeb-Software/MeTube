#!/usr/bin/env python3
"""
MeTube — an offline media server and organiser for videos downloaded with
yt-dlp / youtube-dl.

Zero dependencies beyond the Python 3.9+ standard library.
Optional: ffmpeg/ffprobe on PATH (thumbnails, durations, codec checks) and
yt-dlp on PATH (one-time metadata fetch for files that have none).

Usage:
    python3 server.py --library /path/to/videos [--port 8096] [--host 127.0.0.1]
"""

import argparse
import difflib
import hashlib
import json
import mimetypes
import os
import re
import secrets
import shutil
import subprocess
import sys
import threading
import time
import unicodedata
import urllib.parse
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from http import HTTPStatus
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import downloader  # noqa: E402  (download queue around yt-dlp)
import feeds as feedlib  # noqa: E402  (RSS / Atom feeds)

__version__ = "1.0.0"

APP_DIR = Path(__file__).resolve().parent
STATIC_DIR = APP_DIR / "static"

VIDEO_EXTS = {".mp4", ".webm", ".mkv", ".m4v", ".mov", ".ogv"}
THUMB_EXTS = [".jpg", ".jpeg", ".webp", ".png"]
SUB_EXTS = {".vtt", ".srt"}
VIDEO_MIME = {
    ".mp4": "video/mp4", ".m4v": "video/mp4", ".mov": "video/mp4",
    ".mkv": "video/x-matroska", ".webm": "video/webm", ".ogv": "video/ogg",
}
# IDs yt-dlp puts at the end of filenames: YouTube (11 chars), X/Twitter (numeric), hex hashes.
ID_RE = re.compile(r"\[([A-Za-z0-9_-]{11}|\d{12,22}|[0-9a-f]{32,40})\]")
YT_ID_RE = re.compile(r"^[A-Za-z0-9_-]{11}$")
SAFE_ID_RE = re.compile(r"^[A-Za-z0-9_-]{1,64}$")
# Leftovers from interrupted downloads / syncs.
JUNK_RE = re.compile(r"(\.part|\.ytdl|\.temp(\.\w+)?|\.f\d+\.\w+)$", re.I)
RSYNC_TMP_RE = re.compile(r"^\..+\.[A-Za-z0-9]{6}$")
# yt-dlp swaps characters that filesystems dislike for full-width lookalikes.
FULLWIDTH = str.maketrans({"：": ":", "？": "?", "｜": "|", "⧸": "/", "⧹": "\\", "＂": '"',
                           "＊": "*", "＜": "<", "＞": ">"})
PLAYABLE_V = {"h264", "vp8", "vp9", "av1", "theora"}
PLAYABLE_A = {"aac", "opus", "vorbis", "mp3", "flac"}
CHANNEL_DIRS = {"channel_dl", "channels", "channel"}
PLAYLIST_DIRS = {"playlist_dl", "playlists", "playlist", "platlist_dl"}
ARCHIVE_DIR = "archived"
LANG_NAMES = {
    "en": "English", "es": "Spanish", "fr": "French", "de": "German", "it": "Italian",
    "pt": "Portuguese", "ru": "Russian", "ja": "Japanese", "ko": "Korean", "zh": "Chinese",
    "nl": "Dutch", "pl": "Polish", "sv": "Swedish", "ar": "Arabic", "hi": "Hindi",
    "tr": "Turkish", "uk": "Ukrainian", "id": "Indonesian", "vi": "Vietnamese",
}
META_KEYS = ["id", "title", "channel", "channel_id", "channel_url", "uploader", "uploader_id",
             "uploader_url", "upload_date", "duration", "view_count", "like_count", "description",
             "tags", "categories", "chapters", "webpage_url", "channel_follower_count"]
CHUNK = 256 * 1024

HAVE_FFMPEG = shutil.which("ffmpeg") is not None
HAVE_FFPROBE = shutil.which("ffprobe") is not None
YTDLP = shutil.which("yt-dlp")


# --------------------------------------------------------------------------- #
# Helpers
# --------------------------------------------------------------------------- #

class JsonStore:
    def __init__(self, path: Path, default):
        self.path = path
        self.lock = threading.RLock()
        try:
            self.data = json.loads(path.read_text("utf-8"))
        except (OSError, ValueError):
            self.data = default

    def save(self):
        with self.lock:
            tmp = self.path.with_suffix(".tmp")
            tmp.write_text(json.dumps(self.data, ensure_ascii=False), "utf-8")
            os.replace(tmp, self.path)


def lang_label(code: str) -> str:
    base = code.split("-")[0].lower()
    name = LANG_NAMES.get(base, code)
    return f"{name} ({code})" if code.lower() != base else name


def clean_title(stem: str) -> str:
    t = ID_RE.sub("", stem).translate(FULLWIDTH)
    t = re.sub(r"^\d{8}\s*-\s*", "", t)  # leading "YYYYMMDD - "
    t = re.sub(r"\s{2,}", " ", t).strip(" -_")
    return t or stem


def norm_title(s: str) -> str:
    s = unicodedata.normalize("NFKD", clean_title(s)).lower()
    return re.sub(r"[^a-z0-9]+", "", s)


def norm_name(s: str) -> str:
    return re.sub(r"[^a-z0-9]+", "", s.lower())


def ffprobe(path: Path):
    if not HAVE_FFPROBE:
        return {}
    try:
        out = subprocess.run(
            ["ffprobe", "-v", "error", "-print_format", "json", "-show_entries",
             "format=duration:stream=codec_type,codec_name,width,height", str(path)],
            capture_output=True, text=True, timeout=60,
        ).stdout
        j = json.loads(out or "{}")
    except (OSError, ValueError, subprocess.SubprocessError):
        return {}
    r = {}
    try:
        r["d"] = float(j.get("format", {}).get("duration"))
    except (TypeError, ValueError):
        pass
    for s in j.get("streams", []):
        if s.get("codec_type") == "video" and "v" not in r and s.get("codec_name") not in ("mjpeg", "png"):
            r["v"], r["w"], r["h"] = s.get("codec_name"), s.get("width"), s.get("height")
        elif s.get("codec_type") == "audio" and "a" not in r:
            r["a"] = s.get("codec_name")
    return r


def is_within(path: Path, root: Path) -> bool:
    try:
        path.resolve().relative_to(root.resolve())
        return True
    except ValueError:
        return False


def sidecars(video: Path):
    """The video plus every file next to it named '<stem>.<something>'."""
    prefix = video.stem + "."
    out = [video]
    try:
        for n in os.listdir(video.parent):
            if n != video.name and n.startswith(prefix) and not JUNK_RE.search(n):
                out.append(video.parent / n)
    except OSError:
        pass
    return out


def move_files(files, dest_dir: Path):
    """Move files into dest_dir without overwriting anything. Returns list of errors."""
    for f in files:
        if (dest_dir / f.name).exists():
            return [f"'{f.name}' already exists in the destination"]
    dest_dir.mkdir(parents=True, exist_ok=True)
    errors = []
    for f in files:
        try:
            shutil.move(str(f), str(dest_dir / f.name))
        except OSError as e:
            errors.append(f"{f.name}: {e}")
    return errors


def unique_lib_id(name, libs):
    base = re.sub(r"[^a-z0-9]+", "-", unicodedata.normalize("NFKD", name).lower()).strip("-")[:24] or "library"
    taken = {l["id"] for l in libs}
    k, i = base, 2
    while k in taken:
        k, i = f"{base}-{i}", i + 1
    return k


def browse_dirs(raw):
    """List sub-folders (names only, never files) for the 'Add library' folder picker."""
    home = Path.home()
    p = Path(raw).expanduser() if raw else home
    try:
        p = p.resolve()
        names = sorted((e.name for e in os.scandir(p) if e.is_dir() and not e.name.startswith(".")),
                       key=str.lower)
        err = None
    except OSError as e:
        names, err = [], str(e.strerror or e)
    shortcuts = [str(x) for x in (home, home / "Videos", Path("/media"), Path(f"/media/{home.name}"),
                                  Path("/mnt"), Path(f"/run/media/{home.name}")) if x.is_dir()]
    return {"path": str(p), "parent": str(p.parent) if p.parent != p else None,
            "dirs": names[:2000], "error": err, "shortcuts": shortcuts}


# --------------------------------------------------------------------------- #
# Library
# --------------------------------------------------------------------------- #

class Library:
    def __init__(self, libs, data_dir: Path):
        self._set_libs(libs)
        self.data_dir = data_dir
        self.thumb_cache = data_dir / "thumbs"
        self.meta_dir = data_dir / "meta"
        self.thumb_cache.mkdir(parents=True, exist_ok=True)
        self.meta_dir.mkdir(parents=True, exist_ok=True)
        self.probe = JsonStore(data_dir / "probe_cache.json", {})
        self.meta_failed = JsonStore(self.meta_dir / "_failed.json", {})
        self.thumb_sem = threading.BoundedSemaphore(3)
        self.videos = {}
        self.folders = {}      # key -> {"key","name","parent","path"(abs),"root"}
        self.tidy = {}
        self.tidy_paths = {}   # token -> (abs path, root idx, is_video)
        self.scan_lock = threading.Lock()
        self.last_scan = 0.0
        self.scanning = False
        self.scan_progress = ""

    # -- libraries --------------------------------------------------------- #

    def _set_libs(self, libs):
        # Each library: {"id", "name", "path"}. Folder keys are "<id>/<sub/path>",
        # so they stay stable when libraries are added or removed.
        self.libs = [dict(l) for l in libs]
        self.roots = [Path(l["path"]) for l in self.libs]
        self.root_keys = [l["id"] for l in self.libs]

    def set_libraries(self, libs):
        """Swap the library list and rescan in the background."""
        def run():
            with self.scan_lock:
                self._set_libs(libs)
            self.scan()
        self.scanning = True
        self.scan_progress = "Updating libraries…"
        threading.Thread(target=run, daemon=True).start()

    def library_stats(self):
        stats = {l["id"]: {"videos": 0, "size": 0} for l in self.libs}
        for v in self.videos.values():
            lid = self.root_keys[v["_root"]] if v["_root"] < len(self.root_keys) else None
            if lid in stats:
                stats[lid]["videos"] += 1
                stats[lid]["size"] += v["size"]
        return [{**l, "exists": Path(l["path"]).is_dir(), **stats[l["id"]]} for l in self.libs]

    # -- keys -------------------------------------------------------------- #

    def folder_key(self, ri: int, rel: Path) -> str:
        parts = [self.root_keys[ri]] + list(rel.parts)
        return "/".join(p for p in parts if p)

    def folder_path(self, key: str):
        f = self.folders.get(key)
        return Path(f["path"]) if f else None

    # -- descriptions from info.txt ---------------------------------------- #

    def read_descriptions(self, ri: int, root: Path, top_names):
        out = {}
        for fn in ("info.txt", "README.txt", "folders.txt"):
            try:
                text = (root / fn).read_text("utf-8", errors="replace")
            except OSError:
                continue
            for line in text.splitlines():
                m = re.match(r"\s*([^()]+?)\s*\((.+)\)\s*$", line)
                if not m:
                    continue
                label, desc = norm_name(m.group(1)), m.group(2).strip()
                best, score = None, 0.0
                for name in top_names:
                    s = 1.0 if norm_name(name) == label else difflib.SequenceMatcher(None, norm_name(name), label).ratio()
                    if s > score:
                        best, score = name, s
                if best and score >= 0.85:
                    out[self.folder_key(ri, Path(best))] = desc
        return out

    # -- scanning ---------------------------------------------------------- #

    def scan(self):
        with self.scan_lock:
            self.scanning = True
            try:
                self._scan()
            finally:
                self.scanning = False
                self.scan_progress = ""

    def _scan(self):
        t0 = time.time()
        found, folders, junk, empty_dirs = {}, {}, [], []
        pending = []  # (record, path, size, mtime) for probing
        descriptions = {}
        for ri, root in enumerate(self.roots):
            if not root.is_dir():
                print(f"[scan] library folder not found: {root}", file=sys.stderr)
                continue
            rk = self.folder_key(ri, Path())
            folders[rk] = {"key": rk, "name": self.libs[ri]["name"], "parent": None, "path": str(root),
                           "root": ri, "library": True}
            try:
                tops = [d for d in os.listdir(root) if (root / d).is_dir() and not d.startswith(".")]
            except OSError:
                tops = []
            descriptions.update(self.read_descriptions(ri, root, tops))
            for dirpath, dirnames, filenames in os.walk(root, followlinks=True):
                dirnames[:] = sorted(d for d in dirnames if not d.startswith("."))
                d = Path(dirpath)
                rel = d.relative_to(root)
                key = self.folder_key(ri, rel)
                if rel.parts:
                    folders[key] = {"key": key, "name": rel.parts[-1],
                                    "parent": self.folder_key(ri, rel.parent), "path": str(d), "root": ri}
                if not dirnames and not filenames:
                    empty_dirs.append(key)
                names = set(filenames)
                for fn in filenames:
                    p = d / fn
                    if JUNK_RE.search(fn) or RSYNC_TMP_RE.match(fn):
                        try:
                            junk.append((p, ri, key, p.stat().st_size,
                                         bool(rel.parts) and rel.parts[0].lower() == ARCHIVE_DIR))
                        except OSError:
                            pass
                        continue
                    if p.suffix.lower() not in VIDEO_EXTS or fn.startswith("."):
                        continue
                    try:
                        rec, probe_key = self._build_record(ri, rel, key, d, p, names)
                    except OSError:
                        continue
                    vid = rec["id"]
                    if vid in found:  # same video id in two places
                        vid = vid + "-" + hashlib.sha1(fn.encode()).hexdigest()[:6]
                        rec["id"] = vid
                    found[vid] = rec
                    if probe_key not in self.probe.data:
                        pending.append((rec, p, probe_key))
                    else:
                        self._apply_probe(rec, self.probe.data[probe_key])

        if pending and HAVE_FFPROBE:
            done = 0
            with ThreadPoolExecutor(max_workers=6) as pool:
                for (rec, p, k), res in zip(pending, pool.map(lambda t: ffprobe(t[1]), pending)):
                    self.probe.data[k] = res
                    self._apply_probe(rec, res)
                    done += 1
                    if done % 25 == 0:
                        self.scan_progress = f"Reading {done}/{len(pending)} new files"
            self.probe.save()

        for k, desc in descriptions.items():
            if k in folders:
                folders[k]["desc"] = desc
        self.videos = found
        self.folders = folders
        self._build_tidy(junk, empty_dirs)
        self.last_scan = time.time()
        print(f"[scan] {len(found)} videos, {len(folders)} folders in {time.time() - t0:.1f}s")

    def _apply_probe(self, rec, pr):
        if not isinstance(pr, dict):  # old cache format (duration only)
            pr = {"d": pr}
        if pr.get("d"):  # the file's real length beats what the website reported
            rec["duration"] = pr["d"]
        rec["vcodec"] = pr.get("v") or rec["vcodec"]
        rec["acodec"] = pr.get("a") or rec["acodec"]
        if pr.get("h"):
            rec["width"], rec["height"] = pr.get("w"), pr["h"]
            rec["resolution"] = f"{pr['h']}p"
        v, a = rec["vcodec"], rec["acodec"]
        rec["playable"] = (not v or v.split(".")[0] in PLAYABLE_V or v.startswith(("avc", "vp0", "av01"))) and \
                          (not a or a in ("none",) or a.split(".")[0] in PLAYABLE_A or a.startswith("mp4a"))

    def load_meta(self, yt_id):
        if not yt_id:
            return {}
        try:
            return json.loads((self.meta_dir / f"{yt_id}.json").read_text("utf-8"))
        except (OSError, ValueError):
            return {}

    def _build_record(self, ri, rel: Path, folder_key, d: Path, p: Path, names: set):
        stem = p.stem
        st = p.stat()
        info, source = {}, "file"
        if f"{stem}.info.json" in names:
            try:
                info, source = json.loads((d / f"{stem}.info.json").read_text("utf-8")), "info"
            except (OSError, ValueError):
                info = {}
        m = ID_RE.search(stem)
        file_id = m.group(1) if m else None
        yt_id = info.get("id") if info.get("extractor_key", "Youtube") == "Youtube" and info.get("id") else file_id
        if yt_id and not YT_ID_RE.match(yt_id):
            yt_id = None
        if not info and yt_id:
            info = self.load_meta(yt_id)
            if info:
                source = "fetched"

        thumb = next((d / f"{stem}{e}" for e in THUMB_EXTS if f"{stem}{e}" in names), None)

        subs = []
        prefix = stem + "."
        for n in sorted(names):
            if n.startswith(prefix) and Path(n).suffix.lower() in SUB_EXTS:
                lang = n[len(prefix):].rsplit(".", 1)[0] or "und"
                if lang != "live_chat":
                    subs.append({"lang": lang, "label": lang_label(lang), "_path": str(d / n)})

        description = info.get("description")
        if not description and f"{stem}.description" in names:
            try:
                description = (d / f"{stem}.description").read_text("utf-8", errors="replace")
            except OSError:
                pass

        # Channel / playlist: metadata first, then folder conventions like channel_dl/<Name>/.
        parts = list(rel.parts)
        lower = [x.lower() for x in parts]
        folder_channel = folder_playlist = None
        for i, x in enumerate(lower[:-1]):
            if x in CHANNEL_DIRS:
                folder_channel = parts[i + 1]
            if x in PLAYLIST_DIRS:
                folder_playlist = parts[i + 1]
        channel = info.get("channel") or info.get("uploader") or folder_channel
        channel_id = info.get("channel_id") or info.get("uploader_id") or (norm_name(channel) if channel else None)

        vid = (info.get("id") if source == "info" else None) or file_id
        if not vid or not SAFE_ID_RE.match(vid):
            # Stable across moves: based on the name and size, not the location.
            vid = "h" + hashlib.sha1(f"{p.name}|{st.st_size}".encode()).hexdigest()[:11]

        rec = {
            "id": vid,
            "yt_id": yt_id,
            "title": info.get("title") or clean_title(stem),
            "channel": channel,
            "channel_key": ("c_" + hashlib.sha1(str(channel_id).encode()).hexdigest()[:10]) if channel else None,
            "channel_url": info.get("channel_url") or info.get("uploader_url"),
            "channel_followers": info.get("channel_follower_count"),
            "upload_date": info.get("upload_date"),
            "added": st.st_mtime,
            "duration": info.get("duration"),
            "view_count": info.get("view_count"),
            "like_count": info.get("like_count"),
            "description": description or "",
            "tags": info.get("tags") or [],
            "chapters": [
                {"start": c.get("start_time", 0), "end": c.get("end_time"), "title": c.get("title", "")}
                for c in (info.get("chapters") or [])
            ],
            "playlist": info.get("playlist_title") or folder_playlist,
            "playlist_index": info.get("playlist_index"),
            "webpage_url": info.get("webpage_url") or (f"https://www.youtube.com/watch?v={yt_id}" if yt_id else None),
            "resolution": None, "width": None, "height": None,
            "fps": info.get("fps") if source == "info" else None,
            "vcodec": info.get("vcodec") if source == "info" else None,
            "acodec": info.get("acodec") if source == "info" else None,
            "playable": True,
            "size": st.st_size,
            "ext": p.suffix.lower().lstrip("."),
            "filename": p.name,
            "folder": folder_key,
            "archived": bool(parts) and parts[0].lower() == ARCHIVE_DIR,
            "meta": source,
            "subtitles": subs,
            "_path": str(p),
            "_root": ri,
            "_thumb": str(thumb) if thumb else None,
        }
        if source == "info" and info.get("height"):
            rec["width"], rec["height"] = info.get("width"), info["height"]
            rec["resolution"] = f"{info['height']}p"
        probe_key = f"{p.name}|{st.st_size}|{int(st.st_mtime)}"
        return rec, probe_key

    # -- tidy-up report ---------------------------------------------------- #

    def _token(self, path, ri, is_video):
        t = hashlib.sha1(str(path).encode()).hexdigest()[:16]
        self.tidy_paths[t] = (str(path), ri, is_video)
        return t

    def _build_tidy(self, junk, empty_dirs):
        self.tidy_paths = {}
        active = [v for v in self.videos.values() if not v["archived"]]

        leftovers = [{
            "token": self._token(p, ri, False), "name": p.name, "folder": key, "size": size,
        } for p, ri, key, size, in_archive in junk if not in_archive]

        def item(v, keep):
            return {"token": self._token(v["_path"], v["_root"], True), "id": v["id"], "name": v["filename"],
                    "folder": v["folder"], "size": v["size"], "duration": v["duration"],
                    "resolution": v["resolution"], "has_id": bool(v["yt_id"]), "keep": keep}

        def rank(v):  # what to keep: has an id, highest resolution, playable, filed in a folder, biggest
            return (bool(v["yt_id"]), v["height"] or 0, v["playable"], v["folder"] != self.root_keys[v["_root"]], v["size"])

        groups, used = [], set()
        by_id, by_title = {}, {}
        for v in active:
            if v["yt_id"]:
                by_id.setdefault(v["yt_id"], []).append(v)
            by_title.setdefault(norm_title(v["title"]), []).append(v)
        for reason, table in (("Same video ID", by_id), ("Same title", by_title)):
            for k, vs in table.items():
                vs = [v for v in vs if v["id"] not in used]
                if len(vs) < 2 or not k:
                    continue
                # Same title but clearly different lengths -> probably different videos.
                ds = [v["duration"] for v in vs if v["duration"]]
                if reason == "Same title" and len(ds) == len(vs) and max(ds) - min(ds) > max(5, 0.02 * max(ds)):
                    continue
                vs.sort(key=rank, reverse=True)
                used.update(v["id"] for v in vs)
                groups.append({"reason": reason, "title": vs[0]["title"],
                               "items": [item(v, i == 0) for i, v in enumerate(vs)]})

        unplayable = [{"id": v["id"], "title": v["title"], "folder": v["folder"],
                       "codecs": "/".join(x for x in (v["vcodec"], v["acodec"]) if x)}
                      for v in active if not v["playable"]]

        missing = [v for v in self.videos.values() if v["yt_id"] and v["meta"] == "file"]
        failed = sum(1 for v in missing if v["yt_id"] in self.meta_failed.data)
        self.tidy = {
            "leftovers": leftovers,
            "duplicates": groups,
            "unplayable": unplayable,
            "empty_folders": [k for k in empty_dirs if k],
            "meta_missing": len(missing) - failed,
            "meta_failed": failed,
            "no_id": sum(1 for v in self.videos.values() if not v["yt_id"] and v["meta"] == "file"),
        }

    # -- organising -------------------------------------------------------- #

    def move_videos(self, ids, folder_key):
        dest = self.folder_path(folder_key)
        if dest is None:
            return 0, ["Destination folder not found"]
        moved, errors = 0, []
        for vid in ids:
            rec = self.videos.get(vid)
            if not rec:
                errors.append(f"{vid}: not in library")
                continue
            src = Path(rec["_path"])
            if src.parent == dest:
                continue
            if not any(is_within(dest, r) for r in self.roots):
                errors.append("Destination is outside the library")
                continue
            errs = move_files(sidecars(src), dest)
            if errs:
                errors += [f"{rec['filename']}: {e}" for e in errs]
            else:
                moved += 1
        return moved, errors

    def make_folder(self, parent_key, name):
        parent = self.folder_path(parent_key)
        name = (name or "").strip()
        if parent is None:
            return None, "Parent folder not found"
        if not name or name in (".", "..") or "/" in name or "\\" in name or name.startswith(".") or "\0" in name:
            return None, "Invalid folder name"
        new = parent / name
        if new.exists():
            return None, "A folder with that name already exists"
        new.mkdir()
        ri = self.folders[parent_key]["root"]
        key = self.folder_key(ri, new.relative_to(self.roots[ri]))
        self.folders = {**self.folders, key: {"key": key, "name": name, "parent": parent_key, "path": str(new), "root": ri}}
        return key, None

    def archive(self, tokens):
        """Move files into <root>/archived/<original sub-path>/ — reversible, never deletes."""
        moved, errors = 0, []
        for t in tokens:
            entry = self.tidy_paths.get(t)
            if not entry:
                errors.append("Item no longer exists (rescan and try again)")
                continue
            path, ri, is_video = Path(entry[0]), entry[1], entry[2]
            root = self.roots[ri]
            if not path.exists() or not is_within(path, root):
                errors.append(f"{path.name}: not found")
                continue
            rel_parent = path.parent.relative_to(root)
            if rel_parent.parts and rel_parent.parts[0].lower() == ARCHIVE_DIR:
                continue
            dest = root / ARCHIVE_DIR / rel_parent
            errs = move_files(sidecars(path) if is_video else [path], dest)
            if errs:
                errors += [f"{path.name}: {e}" for e in errs]
            else:
                moved += 1
        return moved, errors

    # -- thumbnails -------------------------------------------------------- #

    def thumbnail_path(self, vid: str):
        rec = self.videos.get(vid)
        if not rec:
            return None
        if rec["_thumb"] and os.path.exists(rec["_thumb"]):
            return Path(rec["_thumb"])
        if rec["yt_id"]:
            for e in THUMB_EXTS:
                p = self.meta_dir / f"{rec['yt_id']}{e}"
                if p.exists():
                    return p
        cached = self.thumb_cache / f"{vid}.jpg"
        if cached.exists():
            return cached
        if not HAVE_FFMPEG:
            return None
        with self.thumb_sem:  # don't launch dozens of ffmpegs while a grid loads
            if cached.exists():
                return cached
            at = max(1.0, (rec["duration"] or 10) * 0.15)
            tmp = cached.with_suffix(f".{threading.get_ident()}.jpg")
            try:
                subprocess.run(
                    ["ffmpeg", "-y", "-v", "error", "-ss", f"{at:.2f}", "-i", rec["_path"],
                     "-frames:v", "1", "-vf", "scale=480:-2", "-q:v", "4", str(tmp)],
                    capture_output=True, timeout=90,
                )
                if tmp.exists() and tmp.stat().st_size > 0:
                    os.replace(tmp, cached)
                    return cached
            except (OSError, subprocess.SubprocessError):
                pass
            finally:
                tmp.unlink(missing_ok=True)
        return None


# --------------------------------------------------------------------------- #
# One-time metadata fetch (needs internet + yt-dlp). Stored in data/meta/.
# --------------------------------------------------------------------------- #

PERMANENT_ERR = re.compile(r"unavailable|private video|been removed|terminated|copyright|members|confirm your age|does not exist", re.I)


class MetaFetcher:
    def __init__(self, lib: Library):
        self.lib = lib
        self.lock = threading.Lock()
        self.state = {"running": False, "done": 0, "total": 0, "ok": 0, "failed": 0, "error": None}
        self.stop_flag = False

    def start(self, retry_failed=False):
        with self.lock:
            if self.state["running"]:
                return False
            if not YTDLP:
                self.state["error"] = "yt-dlp is not installed or not on PATH"
                return False
            if retry_failed:
                self.lib.meta_failed.data = {}
                self.lib.meta_failed.save()
            ids = sorted({v["yt_id"] for v in self.lib.videos.values()
                          if v["yt_id"] and v["meta"] == "file" and v["yt_id"] not in self.lib.meta_failed.data})
            self.state = {"running": True, "done": 0, "total": len(ids), "ok": 0, "failed": 0, "error": None}
            self.stop_flag = False
        threading.Thread(target=self._run, args=(ids,), daemon=True).start()
        return True

    def stop(self):
        self.stop_flag = True

    def _run(self, ids):
        batch_size = 10
        try:
            for bi in range(0, len(ids), batch_size):
                if self.stop_flag:
                    self.state["error"] = "Stopped — press Fetch again to continue where it left off"
                    break
                batch = ids[bi:bi + batch_size]
                ok, perm, transient = self._fetch_batch(batch)
                self.state["ok"] += ok
                self.state["failed"] += perm
                self.state["done"] += len(batch)
                if ok == 0 and transient:
                    self.state["error"] = transient
                    break
                if (bi // batch_size) % 5 == 4:
                    self.lib.scan()
                time.sleep(1)
        finally:
            self.lib.meta_failed.save()
            self.lib.scan()
            self.state["running"] = False

    def _fetch_batch(self, batch):
        try:
            proc = subprocess.run(
                [YTDLP, "--skip-download", "--dump-json", "--no-warnings", "--ignore-errors",
                 "--no-playlist", "--"] + batch,
                capture_output=True, text=True, timeout=600,
            )
        except (OSError, subprocess.SubprocessError) as e:
            return 0, 0, f"yt-dlp failed to run: {e}"
        got = set()
        for line in proc.stdout.splitlines():
            try:
                info = json.loads(line)
            except ValueError:
                continue
            yid = info.get("id")
            if yid not in batch:
                continue
            slim = {k: info[k] for k in META_KEYS if info.get(k) is not None}
            (self.lib.meta_dir / f"{yid}.json").write_text(json.dumps(slim, ensure_ascii=False), "utf-8")
            self._fetch_thumb(yid, info)
            got.add(yid)
        perm, transient = 0, None
        for line in proc.stderr.splitlines():
            m = re.search(r"\[youtube\] ([A-Za-z0-9_-]{11}): (.*)", line)
            if m and m.group(1) not in got:
                if PERMANENT_ERR.search(m.group(2)) and "not a bot" not in m.group(2):
                    self.lib.meta_failed.data[m.group(1)] = m.group(2)[:200]
                    perm += 1
                else:
                    transient = m.group(2)[:200]
            elif "ERROR" in line and not m:
                transient = line[:200]
        return len(got), perm, transient

    def _fetch_thumb(self, yid, info):
        urls = [info.get("thumbnail"), f"https://i.ytimg.com/vi/{yid}/hqdefault.jpg"]
        for url in filter(None, urls):
            try:
                with urllib.request.urlopen(url, timeout=20) as r:
                    data = r.read(5_000_000)
                ext = Path(urllib.parse.urlsplit(url).path).suffix.lower()
                ext = ext if ext in THUMB_EXTS else ".jpg"
                (self.lib.meta_dir / f"{yid}{ext}").write_bytes(data)
                return
            except (OSError, ValueError):
                continue


# --------------------------------------------------------------------------- #
# HTTP
# --------------------------------------------------------------------------- #

PLACEHOLDER_SVG = b"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 9"><rect width="16" height="9" fill="#1c2230"/><path d="M6.5 2.8v3.4L9.6 4.5z" fill="#3a4560"/></svg>"""


def public(rec: dict, full: bool) -> dict:
    out = {k: v for k, v in rec.items() if not k.startswith("_")}
    out["subtitles"] = [{"lang": s["lang"], "label": s["label"]} for s in rec["subtitles"]]
    if not full:
        for k in ("description", "tags", "chapters", "subtitles", "vcodec", "acodec", "channel_url",
                  "webpage_url", "like_count", "fps", "width", "height"):
            out.pop(k, None)
    return out


def srt_to_vtt(text: str) -> str:
    text = text.replace("\r\n", "\n").lstrip("﻿")
    return "WEBVTT\n\n" + re.sub(r"(\d{2}:\d{2}:\d{2}),(\d{3})", r"\1.\2", text)


class Handler(SimpleHTTPRequestHandler):
    server_version = f"MeTube/{__version__}"
    library: Library = None
    state: JsonStore = None
    fetcher: MetaFetcher = None
    playlists: JsonStore = None     # your own playlists (lists of video ids)
    folder_meta: JsonStore = None   # display names / descriptions for folders
    libconfig: JsonStore = None     # the list of library folders
    downloads = None                # downloader.Downloads
    feeds = None                    # feeds.Feeds
    _ytdlp_cache = (0.0, None)

    def __init__(self, *a, **kw):
        super().__init__(*a, directory=str(STATIC_DIR), **kw)

    def log_message(self, fmt, *args):
        if os.environ.get("METUBE_DEBUG"):
            super().log_message(fmt, *args)

    def send_json(self, obj, status=200):
        body = json.dumps(obj, ensure_ascii=False).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(body)

    def send_bytes(self, body: bytes, ctype: str, cache="no-cache"):
        self.send_response(200)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", cache)
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(body)

    def read_json_body(self):
        n = int(self.headers.get("Content-Length") or 0)
        if n <= 0 or n > 5_000_000:
            return {}
        try:
            body = json.loads(self.rfile.read(n))
            return body if isinstance(body, dict) else {}
        except ValueError:
            return {}

    def same_origin(self):
        """Block other websites from driving the organising endpoints via the browser."""
        origin = self.headers.get("Origin")
        if not origin:
            return True
        return urllib.parse.urlsplit(origin).netloc == self.headers.get("Host")

    def send_file_ranged(self, path: Path, ctype: str, cache="no-cache"):
        try:
            f = open(path, "rb")
        except OSError:
            return self.send_error(HTTPStatus.NOT_FOUND)
        with f:
            size = os.fstat(f.fileno()).st_size
            start, end, status = 0, size - 1, 200
            rng = self.headers.get("Range")
            if rng:
                m = re.match(r"bytes=(\d*)-(\d*)$", rng.strip())
                ok = bool(m and (m.group(1) or m.group(2)))
                if ok:
                    if m.group(1):
                        start = int(m.group(1))
                        end = int(m.group(2)) if m.group(2) else size - 1
                    else:
                        start = max(0, size - int(m.group(2)))
                    end = min(end, size - 1)
                    ok = start <= end < size
                if not ok:
                    self.send_response(HTTPStatus.REQUESTED_RANGE_NOT_SATISFIABLE)
                    self.send_header("Content-Range", f"bytes */{size}")
                    self.end_headers()
                    return
                status = 206
            length = end - start + 1
            self.send_response(status)
            self.send_header("Content-Type", ctype)
            self.send_header("Accept-Ranges", "bytes")
            self.send_header("Content-Length", str(length))
            self.send_header("Cache-Control", cache)
            if status == 206:
                self.send_header("Content-Range", f"bytes {start}-{end}/{size}")
            self.end_headers()
            if self.command == "HEAD":
                return
            f.seek(start)
            remaining = length
            try:
                while remaining > 0:
                    buf = f.read(min(CHUNK, remaining))
                    if not buf:
                        break
                    self.wfile.write(buf)
                    remaining -= len(buf)
            except (BrokenPipeError, ConnectionResetError):
                pass

    def status_obj(self):
        lib = self.library
        t = lib.tidy
        return {
            "scanning": lib.scanning,
            "scan_progress": lib.scan_progress,
            "last_scan": lib.last_scan,
            "fetch": self.fetcher.state,
            "have_ytdlp": bool(YTDLP),
            "tidy_count": len(t.get("leftovers", [])) + len(t.get("duplicates", [])),
            "downloads": self.downloads.summary(),
        }

    def do_HEAD(self):
        self.do_GET()

    def do_GET(self):
        url = urllib.parse.urlsplit(self.path)
        parts = [urllib.parse.unquote(p) for p in url.path.split("/") if p]
        lib = self.library

        if parts[:1] == ["api"]:
            if parts == ["api", "library"]:
                folders = [{k: v for k, v in f.items() if k != "path"} for f in lib.folders.values()]
                return self.send_json({
                    "videos": [public(v, False) for v in lib.videos.values()],
                    "folders": folders,
                    "progress": self.state.data.get("progress", {}),
                    "roots": lib.library_stats(),
                    "user_playlists": self.playlists.data.get("playlists", []),
                    "folder_meta": self.folder_meta.data,
                    **self.status_obj(),
                })
            if parts == ["api", "downloads"]:
                return self.send_json({"jobs": self.downloads.public(), "ytdlp": self.ytdlp_info()})
            if parts == ["api", "feeds"]:
                return self.send_json(self.feeds.public())
            if len(parts) == 4 and parts[:2] == ["api", "downloads"] and parts[3] == "log":
                j = self.downloads.get(parts[2])
                if not j:
                    return self.send_json({"error": "not found"}, 404)
                return self.send_bytes("\n".join(j.get("log", [])).encode("utf-8"), "text/plain; charset=utf-8")
            if parts == ["api", "libraries"]:
                return self.send_json({"libraries": lib.library_stats()})
            if parts == ["api", "browse"]:
                return self.send_json(browse_dirs(urllib.parse.parse_qs(url.query).get("path", [""])[0]))
            if parts == ["api", "status"]:
                return self.send_json(self.status_obj())
            if parts == ["api", "tidy"]:
                return self.send_json({**lib.tidy, **self.status_obj()})
            if len(parts) == 3 and parts[1] == "video":
                rec = lib.videos.get(parts[2])
                if not rec:
                    return self.send_json({"error": "not found"}, 404)
                out = public(rec, True)
                out["progress"] = self.state.data.get("progress", {}).get(rec["id"])
                return self.send_json(out)
            return self.send_json({"error": "not found"}, 404)

        if parts == ["feedthumb"]:
            u = urllib.parse.parse_qs(url.query).get("u", [""])[0]
            data, ctype = self.feeds.thumb(u)
            if not data:
                return self.send_bytes(PLACEHOLDER_SVG, "image/svg+xml", "max-age=60")
            return self.send_bytes(data, ctype, "max-age=604800")

        if len(parts) == 2 and parts[0] == "media":
            rec = lib.videos.get(parts[1])
            if not rec:
                return self.send_error(HTTPStatus.NOT_FOUND)
            p = Path(rec["_path"])
            return self.send_file_ranged(p, VIDEO_MIME.get(p.suffix.lower(), "application/octet-stream"))

        if len(parts) == 2 and parts[0] == "thumb":
            p = lib.thumbnail_path(parts[1])
            if not p:
                return self.send_bytes(PLACEHOLDER_SVG, "image/svg+xml", "max-age=60")
            return self.send_file_ranged(p, mimetypes.guess_type(p.name)[0] or "image/jpeg", "max-age=86400")

        if len(parts) == 3 and parts[0] == "subs":
            rec = lib.videos.get(parts[1])
            sub = next((s for s in (rec or {}).get("subtitles", []) if s["lang"] == parts[2]), None)
            if not sub:
                return self.send_error(HTTPStatus.NOT_FOUND)
            try:
                text = Path(sub["_path"]).read_text("utf-8", errors="replace")
            except OSError:
                return self.send_error(HTTPStatus.NOT_FOUND)
            if sub["_path"].lower().endswith(".srt"):
                text = srt_to_vtt(text)
            return self.send_bytes(text.encode("utf-8"), "text/vtt; charset=utf-8")

        if not (STATIC_DIR / url.path.lstrip("/")).is_file():
            self.path = "/index.html"
        self._static = True
        return super().do_GET()

    def end_headers(self):
        # App files: always revalidate, so an updated MeTube never runs with stale CSS/JS.
        if getattr(self, "_static", False):
            self.send_header("Cache-Control", "no-cache")
        super().end_headers()

    def ytdlp_info(self):
        t, info = Handler._ytdlp_cache
        if not info or time.time() - t > 600:
            info = downloader.ytdlp_info()
            Handler._ytdlp_cache = (time.time(), info)
        return info

    def library_action(self, rest):
        body = self.read_json_body()
        store, lib = self.libconfig, self.library
        with store.lock:
            libs = store.data.setdefault("libraries", [])
            if not rest:  # add
                raw = str(body.get("path") or "").strip()
                if not raw:
                    return self.send_json({"error": "Choose a folder"}, 400)
                p = Path(raw).expanduser()
                if not p.is_absolute():
                    return self.send_json({"error": "Use a full path, e.g. /media/drive/YouTube"}, 400)
                p = p.resolve()
                if not p.is_dir():
                    return self.send_json({"error": f"{p} is not a folder (is the drive mounted?)"}, 400)
                for l in libs:
                    other = Path(l["path"])
                    if p == other:
                        return self.send_json({"error": f"That folder is already the library “{l['name']}”"}, 400)
                    if is_within(p, other) or is_within(other, p):
                        return self.send_json({"error": f"That folder overlaps the library “{l['name']}” ({other}); "
                                                        "nested libraries would show videos twice"}, 400)
                name = str(body.get("name") or "").strip()[:100] or p.name or str(p)
                entry = {"id": unique_lib_id(name, libs), "name": name, "path": str(p)}
                libs.append(entry)
            else:
                entry = next((l for l in libs if l["id"] == rest[0]), None)
                if not entry:
                    return self.send_json({"error": "library not found"}, 404)
                action = rest[1] if len(rest) > 1 else "update"
                if action == "remove":
                    libs.remove(entry)
                elif action == "update":
                    name = str(body.get("name") or "").strip()[:100]
                    if not name:
                        return self.send_json({"error": "Give the library a name"}, 400)
                    entry["name"] = name
                else:
                    return self.send_json({"error": "unknown action"}, 404)
            store.save()
            lib.set_libraries(libs)
        return self.send_json({"ok": True, "library": entry})

    def playlist_action(self, rest):
        body = self.read_json_body()
        lib = self.library

        def clean_ids(xs, must_exist):
            out, seen = [], set()
            for x in xs if isinstance(xs, list) else []:
                if isinstance(x, str) and SAFE_ID_RE.match(x) and x not in seen and (not must_exist or x in lib.videos):
                    seen.add(x)
                    out.append(x)
            return out

        store = self.playlists
        with store.lock:
            pls = store.data.setdefault("playlists", [])
            now = time.time()
            if not rest:  # create
                name = str(body.get("name") or "").strip()[:200]
                if not name:
                    return self.send_json({"error": "Give the playlist a name"}, 400)
                pl = {"id": secrets.token_hex(5), "name": name,
                      "description": str(body.get("description") or "").strip()[:5000],
                      "items": clean_ids(body.get("ids"), True), "created": now, "updated": now}
                pls.append(pl)
            else:
                pl = next((p for p in pls if p["id"] == rest[0]), None)
                if not pl:
                    return self.send_json({"error": "playlist not found"}, 404)
                action = rest[1] if len(rest) > 1 else "update"
                if action == "add":
                    pl["items"] += [i for i in clean_ids(body.get("ids"), True) if i not in pl["items"]]
                elif action == "remove":
                    drop = set(clean_ids(body.get("ids"), False))
                    pl["items"] = [i for i in pl["items"] if i not in drop]
                elif action == "delete":
                    pls.remove(pl)
                elif action == "update":
                    if "name" in body:
                        name = str(body.get("name") or "").strip()[:200]
                        if not name:
                            return self.send_json({"error": "Give the playlist a name"}, 400)
                        pl["name"] = name
                    if "description" in body:
                        pl["description"] = str(body.get("description") or "").strip()[:5000]
                    if "items" in body:  # reorder; keeps ids of videos that are currently missing
                        pl["items"] = clean_ids(body.get("items"), False)
                else:
                    return self.send_json({"error": "unknown action"}, 404)
                pl["updated"] = now
            store.save()
        return self.send_json(pl)

    def do_POST(self):
        parts = [p for p in urllib.parse.urlsplit(self.path).path.split("/") if p]
        lib = self.library
        if not self.same_origin():
            return self.send_json({"error": "cross-origin request refused"}, 403)

        if parts == ["api", "rescan"]:
            if not lib.scanning:
                threading.Thread(target=lib.scan, daemon=True).start()
            return self.send_json({"ok": True})

        if len(parts) == 3 and parts[:2] == ["api", "progress"]:
            vid = parts[2]
            if vid not in lib.videos:
                return self.send_json({"error": "not found"}, 404)
            body = self.read_json_body()
            with self.state.lock:
                prog = self.state.data.setdefault("progress", {})
                entry = prog.get(vid, {"position": 0, "watched": False})
                for k in ("position", "duration"):
                    if k in body:
                        try:
                            entry[k] = max(0.0, float(body[k]))
                        except (TypeError, ValueError):
                            pass
                if "watched" in body:
                    entry["watched"] = bool(body["watched"])
                    if entry["watched"]:
                        entry["position"] = 0
                entry["updated"] = time.time()
                prog[vid] = entry
            self.state.save()
            return self.send_json(entry)

        # ---- organising ---- #
        if parts == ["api", "move"]:
            body = self.read_json_body()
            ids = [i for i in body.get("ids", []) if isinstance(i, str)]
            with lib.scan_lock:
                moved, errors = lib.move_videos(ids, str(body.get("folder", "")))
            lib.scan()
            return self.send_json({"moved": moved, "errors": errors})

        if parts == ["api", "mkdir"]:
            body = self.read_json_body()
            with lib.scan_lock:
                key, err = lib.make_folder(str(body.get("parent", "")), str(body.get("name", "")))
            if err:
                return self.send_json({"error": err}, 400)
            return self.send_json({"key": key})

        if parts == ["api", "tidy", "archive"]:
            body = self.read_json_body()
            tokens = [t for t in body.get("tokens", []) if isinstance(t, str)]
            with lib.scan_lock:
                moved, errors = lib.archive(tokens)
            lib.scan()
            return self.send_json({"moved": moved, "errors": errors})

        if parts == ["api", "meta", "fetch"]:
            body = self.read_json_body()
            started = self.fetcher.start(retry_failed=bool(body.get("retry_failed")))
            return self.send_json({"started": started, **self.status_obj()})

        # ---- downloads ---- #
        if parts == ["api", "downloads"]:
            body = self.read_json_body()
            urls = body.get("urls") or [body.get("url")]
            urls = [u.strip() for u in urls if isinstance(u, str) and u.strip()][:50]
            if not urls:
                return self.send_json({"error": "Paste a link first"}, 400)
            added, errors = [], []
            for u in urls:
                try:
                    added.append(self.downloads.add({**body, "url": u}))
                except ValueError as e:
                    errors.append(f"{u[:80]}: {e}")
            if not added:
                return self.send_json({"error": errors[0] if errors else "Nothing to download"}, 400)
            return self.send_json({"added": len(added), "errors": errors})
        if parts == ["api", "downloads", "clear"]:
            self.downloads.clear_finished()
            return self.send_json({"ok": True})
        if len(parts) == 4 and parts[:2] == ["api", "downloads"]:
            jid, action = parts[2], parts[3]
            dl = self.downloads
            ok = {"cancel": lambda: dl.cancel(jid), "retry": lambda: dl.retry(jid),
                  "retry-failed": lambda: dl.retry(jid, only_failed=True),
                  "remove": lambda: dl.remove(jid)}.get(action, lambda: None)()
            return self.send_json({"ok": bool(ok)}, 200 if ok else 400)
        if parts == ["api", "ytdlp", "update"]:
            res = downloader.update_ytdlp()
            Handler._ytdlp_cache = (0.0, None)
            return self.send_json(res)

        # ---- feeds ---- #
        if parts == ["api", "feeds"]:
            body = self.read_json_body()
            try:
                f = self.feeds.add(str(body.get("url") or ""), body.get("name"))
            except feedlib.FeedError as e:
                return self.send_json({"error": e.title, "hint": e.hint}, 400)
            return self.send_json({"id": f["id"], "items": len(f["items"])})
        if parts == ["api", "feeds", "refresh"]:
            self.feeds.refresh(wait=bool(self.read_json_body().get("wait")))
            return self.send_json({"ok": True})
        if len(parts) == 4 and parts[:2] == ["api", "feeds"]:
            fid, action = parts[2], parts[3]
            body = self.read_json_body()
            if action == "refresh":
                self.feeds.refresh(fid, wait=bool(body.get("wait")))
                ok = True
            elif action == "rename":
                ok = self.feeds.update(fid, body.get("name"))
            elif action == "remove":
                ok = self.feeds.remove(fid)
            else:
                ok = False
            return self.send_json({"ok": ok}, 200 if ok else 404)

        # ---- libraries ---- #
        if parts[:2] == ["api", "libraries"] and len(parts) in (2, 3, 4):
            return self.library_action(parts[2:])

        # ---- your playlists (stored in data/, never touch the files) ---- #
        if parts[:2] == ["api", "playlists"] and len(parts) in (2, 3, 4):
            return self.playlist_action(parts[2:])

        if parts == ["api", "folder-meta"]:
            body = self.read_json_body()
            key = str(body.get("key", ""))
            if key not in lib.folders:
                return self.send_json({"error": "folder not found"}, 404)
            entry = {k: str(body.get(k) or "").strip()[:2000] for k in ("name", "desc")}
            entry = {k: v for k, v in entry.items() if v}
            with self.folder_meta.lock:
                if entry:
                    self.folder_meta.data[key] = entry
                else:
                    self.folder_meta.data.pop(key, None)
                self.folder_meta.save()
            return self.send_json({"key": key, **entry})

        if parts == ["api", "meta", "stop"]:
            self.fetcher.stop()
            return self.send_json({"ok": True})

        return self.send_json({"error": "not found"}, 404)


def main():
    ap = argparse.ArgumentParser(description="Offline media server and organiser for yt-dlp downloads")
    ap.add_argument("--version", action="version", version=f"MeTube {__version__}")
    ap.add_argument("--library", "-l", action="append",
                    help="Folder of downloaded videos (repeatable). Default: ./library")
    ap.add_argument("--host", default="127.0.0.1",
                    help="Bind address. Use 0.0.0.0 to allow other devices on your network.")
    ap.add_argument("--port", "-p", type=int, default=8096)
    ap.add_argument("--data", default=str(APP_DIR / "data"),
                    help="Where watch progress, fetched metadata and caches are stored")
    args = ap.parse_args()

    data_dir = Path(args.data).expanduser().resolve()
    data_dir.mkdir(parents=True, exist_ok=True)

    # Libraries live in data/libraries.json (managed from the Libraries page).
    # Any --library given on the command line is added to that list if it's new.
    libconfig = JsonStore(data_dir / "libraries.json", {"libraries": []})
    libs = libconfig.data.setdefault("libraries", [])
    known = {str(Path(l["path"])) for l in libs}
    for r in args.library or []:
        p = Path(r).expanduser().resolve()
        if str(p) not in known:
            p.mkdir(parents=True, exist_ok=True)
            libs.append({"id": unique_lib_id(p.name or "library", libs), "name": p.name or str(p), "path": str(p)})
            known.add(str(p))
    if not libs:
        p = APP_DIR / "library"
        p.mkdir(exist_ok=True)
        libs.append({"id": "library", "name": "library", "path": str(p)})

    folder_meta = JsonStore(data_dir / "folder_names.json", {})
    if libconfig.data.get("key_version", 1) < 2:
        # Older versions keyed a single library's folders without a prefix ("tech");
        # now every key starts with its library id ("youtube/tech").
        first = libs[0]["id"]
        ids = {l["id"] for l in libs}
        folder_meta.data = {(k if k.split("/")[0] in ids and k else (f"{first}/{k}" if k else first)): v
                            for k, v in folder_meta.data.items()}
        folder_meta.save()
        libconfig.data["key_version"] = 2
    libconfig.save()

    lib = Library(libs, data_dir)
    Handler.library = lib
    Handler.state = JsonStore(data_dir / "state.json", {"progress": {}})
    Handler.fetcher = MetaFetcher(lib)
    Handler.playlists = JsonStore(data_dir / "playlists.json", {"playlists": []})
    Handler.folder_meta = folder_meta
    Handler.libconfig = libconfig
    Handler.downloads = downloader.Downloads(data_dir, lib, JsonStore)
    Handler.feeds = feedlib.Feeds(data_dir, JsonStore)

    if not HAVE_FFMPEG:
        print("[warn] ffmpeg not found: videos without a thumbnail file will show a placeholder")
    # Serve right away; the first scan of a big drive can take a while.
    threading.Thread(target=lib.scan, daemon=True).start()

    try:
        httpd = ThreadingHTTPServer((args.host, args.port), Handler)
    except OSError as e:
        if e.errno == 98:  # EADDRINUSE
            print(f"\nPort {args.port} is already in use — MeTube is probably already running.\n"
                  f"  • Just open http://localhost:{args.port}\n"
                  f"  • Or stop the other one (Ctrl+C in its terminal) and start this again\n"
                  f"  • Or run a second copy on another port:  python3 server.py --port {args.port + 1}\n",
                  file=sys.stderr)
            sys.exit(1)
        raise
    httpd.daemon_threads = True
    shown = "localhost" if args.host in ("127.0.0.1", "0.0.0.0") else args.host
    print(f"MeTube {__version__} running at http://{shown}:{args.port}")
    for l in lib.libs:
        print(f"  library “{l['name']}”: {l['path']}" + ("" if Path(l["path"]).is_dir() else "  (not found — drive unplugged?)"))
    try:
        httpd.serve_forever()
    except KeyboardInterrupt:
        print("\nbye")


if __name__ == "__main__":
    main()
