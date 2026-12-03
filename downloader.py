"""
Download queue for MeTube: runs yt-dlp one job at a time, tracks progress,
explains failures in plain words and retries the ones worth retrying.

yt-dlp breaks often (YouTube changes things weekly), so every failure is:
  1. classified (bot check, outdated yt-dlp, rate limit, network, disk, ...),
  2. retried automatically when that can help, with a different strategy
     (skip subtitles, simpler format, pull the JS challenge solver, wait),
  3. shown with the raw log so nothing is hidden.
"""

import json
import os
import re
import shutil
import signal
import subprocess
import threading
import time
import urllib.parse
from pathlib import Path

BROWSERS = {"firefox", "chrome", "chromium", "brave", "edge", "opera", "vivaldi", "librewolf", "safari"}
QUALITIES = {
    "best": "bv*+ba/b",
    "2160": "bv*[height<=2160]+ba/b[height<=2160]/b",
    "1080": "bv*[height<=1080]+ba/b[height<=1080]/b",
    "720": "bv*[height<=720]+ba/b[height<=720]/b",
    "480": "bv*[height<=480]+ba/b[height<=480]/b",
}
MAX_AUTO_RETRIES = 3
LOG_LINES = 400
ITEM_ERR_RE = re.compile(r"^ERROR: \[[\w:]+\] ([\w-]+): (.*)$")


# --------------------------------------------------------------------------- #
# Understanding yt-dlp's errors
# --------------------------------------------------------------------------- #
# (pattern, code, title, explanation, retry?)   — first match wins.
ERRORS = [
    (r"not a bot|confirm you.re not|Sign in to confirm(?! your age)", "bot_check",
     "YouTube wants to check you're not a bot",
     "YouTube is blocking anonymous downloads from your connection for now. Pick your browser under "
     "“If downloads fail” so yt-dlp can use your YouTube login cookies, wait a while, or update yt-dlp.", True),
    (r"confirm your age|age.restricted|inappropriate for some users", "age",
     "This video is age-restricted",
     "Age-restricted videos need a signed-in account. Pick your browser under “If downloads fail” "
     "(you must be logged in to YouTube there) and retry.", False),
    # Subtitle requests are what YouTube rate-limits first; checked before the generic 429 rule.
    (r"subtitles?.*(HTTP Error|429|Unable|failed)|Unable to download .*subtitles?", "subs",
     "Downloading subtitles failed",
     "MeTube retries without subtitles.", True),
    (r"HTTP Error 429|Too Many Requests", "rate_limit",
     "YouTube is rate-limiting you (too many requests)",
     "MeTube will wait and try again. If it keeps happening, wait an hour or use browser cookies.", True),
    (r"nsig extraction failed|Signature extraction failed|n challenge solving failed|"
     r"Unable to extract|Some formats may be missing|jsc|challenge", "outdated",
     "yt-dlp couldn't decode YouTube's page",
     "This almost always means yt-dlp is out of date — YouTube changed something. Click “Update yt-dlp”, then Retry.", True),
    (r"HTTP Error 403|Forbidden", "forbidden",
     "YouTube refused the download (HTTP 403)",
     "Often temporary. MeTube retries automatically; if it keeps failing, update yt-dlp or use browser cookies.", True),
    (r"Requested format is not available|No video formats found", "format",
     "The chosen quality isn't available",
     "MeTube retries with whatever format is available.", True),
    (r"Private video|Video unavailable|This video is unavailable|has been removed|account .* terminated|"
     r"no longer available|copyright|not available in your country|blocked it in your country", "unavailable",
     "The video is unavailable",
     "It's private, deleted, blocked in your country or taken down. Nothing to retry.", False),
    (r"members.only|Join this channel", "members",
     "Members-only video",
     "Only channel members can watch this. Browser cookies from a member account would be needed.", False),
    (r"Premieres in|This live event will begin|is upcoming|live event", "live",
     "This is a live stream or premiere that hasn't finished",
     "Try again after the stream or premiere has ended.", False),
    (r"Unsupported URL|is not a valid URL|no suitable extractor", "bad_url",
     "That link isn't something yt-dlp can download",
     "Check the link — copy it from the browser's address bar or the Share button.", False),
    (r"No space left on device", "disk_full",
     "The drive is full",
     "Free up space on the library drive (Tidy up can find duplicates), then Retry.", False),
    (r"Permission denied|Read-only file system", "permission",
     "Can't write to that folder",
     "The folder isn't writable — is the drive mounted read-only?", False),
    (r"ffmpeg|ffprobe|Postprocessing|Conversion failed", "ffmpeg",
     "Combining video and audio (ffmpeg) failed",
     "MeTube retries with a single-file format that doesn't need merging.", True),
    (r"HTTP Error (404|410|400|401)|Not Found", "not_found",
     "That page doesn't exist (the link is broken or was removed)",
     "Check the link. Retrying won't help.", False),
    (r"getaddrinfo|Name or service not known|Temporary failure in name resolution|Network is unreachable|"
     r"timed out|Connection reset|Connection refused|Unable to download webpage|IncompleteRead|"
     r"Remote end closed|SSL", "network",
     "Network problem",
     "Check your internet connection. MeTube retries automatically.", True),
    (r"could not find .* cookies|failed to decrypt|cookie", "cookies",
     "Couldn't read cookies from that browser",
     "Make sure the browser is installed and you've opened YouTube in it. Close the browser and retry, "
     "or pick a different browser (or none).", False),
]


def classify(text):
    for pat, code, title, hint, retry in ERRORS:
        if re.search(pat, text, re.I):
            return {"code": code, "title": title, "hint": hint, "retryable": retry}
    return {"code": "unknown", "title": "yt-dlp failed",
            "hint": "See the log below for details. Updating yt-dlp fixes most problems.", "retryable": True}


# --------------------------------------------------------------------------- #
# yt-dlp itself: where it is, its version, how to update it
# --------------------------------------------------------------------------- #

def find_ytdlp():
    return shutil.which("yt-dlp") or next(
        (str(p) for p in (Path.home() / ".local/bin/yt-dlp", Path("/usr/local/bin/yt-dlp")) if p.exists()), None)


def js_runtime_args():
    """yt-dlp needs a JS runtime for YouTube; point it at one even if PATH doesn't include it."""
    for name in ("deno", "node", "bun"):
        p = shutil.which(name) or (str(Path.home() / f".{name}/bin/{name}") if (Path.home() / f".{name}/bin/{name}").exists() else None)
        if p:
            return ["--js-runtimes", f"{name}:{p}"]
    return []


def ytdlp_info():
    exe = find_ytdlp()
    if not exe:
        return {"installed": False}
    try:
        ver = subprocess.run([exe, "--version"], capture_output=True, text=True, timeout=30).stdout.strip()
    except (OSError, subprocess.SubprocessError):
        ver = None
    real = os.path.realpath(exe)
    method = "pipx" if "/pipx/" in real and shutil.which("pipx") else "pip" if "site-packages" in real or "/venvs/" in real else "self"
    age_days = None
    m = re.match(r"(\d{4})\.(\d{2})\.(\d{2})", ver or "")
    if m:
        age_days = int((time.time() - time.mktime((int(m[1]), int(m[2]), int(m[3]), 0, 0, 0, 0, 0, -1))) / 86400)
    return {"installed": True, "path": exe, "version": ver, "age_days": age_days, "update_method": method,
            "ffmpeg": bool(shutil.which("ffmpeg")), "js_runtime": (js_runtime_args() or [None, None])[1]}


def update_ytdlp():
    info = ytdlp_info()
    if not info.get("installed"):
        return {"ok": False, "output": "yt-dlp is not installed. Install it with:  pipx install yt-dlp"}
    if info["update_method"] == "pipx":
        cmd = ["pipx", "upgrade", "yt-dlp"]
    elif info["update_method"] == "pip":
        return {"ok": False, "output": "yt-dlp was installed with pip. Update it in a terminal with:\n"
                                       "  python3 -m pip install -U \"yt-dlp[default]\"\n"
                                       "(or switch to pipx:  pipx install \"yt-dlp[default]\")"}
    else:
        cmd = [info["path"], "-U"]
    try:
        p = subprocess.run(cmd, capture_output=True, text=True, timeout=300)
        out = (p.stdout + p.stderr).strip()
        ok = p.returncode == 0
    except (OSError, subprocess.SubprocessError) as e:
        out, ok = str(e), False
    new = ytdlp_info()
    return {"ok": ok, "output": f"$ {' '.join(cmd)}\n{out}", "before": info.get("version"), "after": new.get("version")}


# --------------------------------------------------------------------------- #
# URL handling
# --------------------------------------------------------------------------- #

def detect_kind(url):
    """'video', 'playlist', 'channel', or 'video_in_playlist' (a watch link that also has &list=)."""
    u = urllib.parse.urlsplit(url)
    host = u.netloc.lower()
    q = urllib.parse.parse_qs(u.query)
    if "youtube.com" in host or "youtu.be" in host:
        if u.path.startswith("/playlist") and "list" in q:
            return "playlist"
        if re.match(r"^/(@[^/]+|channel/|c/|user/)", u.path):
            return "channel"
        if "list" in q and ("v" in q or "youtu.be" in host):
            # Radio/mix lists (RD...) are endless auto-generated queues: treat as a single video.
            return "video" if q["list"][0].startswith("RD") else "video_in_playlist"
    return "video"


def valid_url(url):
    u = urllib.parse.urlsplit(url)
    return u.scheme in ("http", "https") and bool(u.netloc) and not url.startswith("-")


# --------------------------------------------------------------------------- #
# The queue
# --------------------------------------------------------------------------- #

class Downloads:
    def __init__(self, data_dir: Path, library, store_cls):
        self.lib = library
        self.store = store_cls(data_dir / "downloads.json", {"jobs": []})
        self.lock = threading.RLock()
        self.wake = threading.Event()
        self.proc = None
        self.cancel_ids = set()
        self.tmp_dir = data_dir / "dl_tmp"
        self.tmp_dir.mkdir(parents=True, exist_ok=True)
        # Anything that was running when the server stopped is "interrupted", not lost.
        for j in self.jobs:
            if j["status"] in ("running", "queued", "waiting"):
                j["status"] = "interrupted"
                j["error"] = {"code": "interrupted", "title": "MeTube was stopped during this download",
                              "hint": "Press Retry — yt-dlp continues partial files where it left off.", "retryable": True}
        self.store.save()
        threading.Thread(target=self._worker, daemon=True).start()

    @property
    def jobs(self):
        return self.store.data.setdefault("jobs", [])

    def public(self):
        by_path = {v["_path"]: v["id"] for v in self.lib.videos.values()}
        out = []
        with self.lock:
            for j in self.jobs:
                pub = {k: v for k, v in j.items() if k not in ("log", "files")}
                pub["log_tail"] = j.get("log", [])[-12:]
                pub["file_count"] = len(j.get("files", []))
                pub["video_ids"] = [by_path[f] for f in j.get("files", []) if f in by_path][:200]
                pub["result_folder"] = self._folder_of(j) if j.get("files") else j["folder"]
                out.append(pub)
        return out

    def get(self, jid):
        return next((j for j in self.jobs if j["id"] == jid), None)

    def summary(self):
        with self.lock:
            active = [j for j in self.jobs if j["status"] in ("running", "queued", "waiting")]
            run = next((j for j in active if j["status"] == "running"), None)
            return {"active": len(active), "percent": run.get("percent") if run else None,
                    "failed_recent": sum(1 for j in self.jobs if j["status"] == "failed" and time.time() - j.get("ended", 0) < 3600)}

    def save(self):
        with self.lock:
            self.store.data["jobs"] = self.jobs[-60:]   # keep a short history
            self.store.save()

    # -- adding ------------------------------------------------------------- #

    def add(self, opts):
        url = (opts.get("url") or "").strip()
        if not valid_url(url):
            raise ValueError("That doesn't look like a link. Paste a full URL starting with https://")
        mode = opts.get("mode") or detect_kind(url)
        if mode == "video_in_playlist":
            mode = "video"
        if mode not in ("video", "playlist", "channel"):
            raise ValueError("Unknown download type")
        folder = str(opts.get("folder") or "")
        dest = self.lib.folder_path(folder)
        if dest is None:
            raise ValueError("Pick a folder to save into")
        if not dest.is_dir():
            raise ValueError(f"The folder {dest} doesn't exist (drive unplugged?)")
        quality = opts.get("quality") if opts.get("quality") in QUALITIES else "best"
        cookies = opts.get("cookies") if opts.get("cookies") in BROWSERS else None
        job = {
            "id": f"{int(time.time() * 1000):x}", "url": url, "mode": mode, "folder": folder,
            "subfolder": bool(opts.get("subfolder", mode != "video")), "quality": quality,
            "subs": bool(opts.get("subs", True)), "sidecars": bool(opts.get("sidecars", True)),
            "cookies": cookies, "status": "queued", "created": time.time(),
            "title": None, "percent": 0, "speed": None, "eta": None, "item": None, "items": None,
            "attempt": 0, "strategy": [], "files": [], "item_errors": [], "error": None, "log": [],
        }
        with self.lock:
            self.jobs.append(job)
            self.save()
        self.wake.set()
        return job

    def retry(self, jid, only_failed=False):
        with self.lock:
            j = self.get(jid)
            if not j or j["status"] in ("running", "queued", "waiting"):
                return None
            if only_failed and j["item_errors"]:
                ids = [e["id"] for e in j["item_errors"] if not e.get("permanent")]
                if not ids:
                    return None
                # Re-queue just the broken entries as single videos into the same place.
                return [self.add({**j, "url": f"https://www.youtube.com/watch?v={i}", "mode": "video",
                                  "subfolder": False, "folder": self._folder_of(j)}) for i in ids]
            j.update(status="queued", error=None, attempt=0, strategy=[], percent=0, item_errors=[], manual_retry=True)
            self.save()
        self.wake.set()
        return j

    def _folder_of(self, j):
        """For a playlist job, the sub-folder it created (so retried items land next to the others)."""
        if j.get("files"):
            parent = Path(j["files"][0]).parent
            for key, f in self.lib.folders.items():
                if Path(f["path"]) == parent:
                    return key
        return j["folder"]

    def cancel(self, jid):
        with self.lock:
            j = self.get(jid)
            if not j:
                return False
            if j["status"] in ("queued", "waiting"):
                j["status"] = "cancelled"
                j["ended"] = time.time()
            elif j["status"] == "running":
                self.cancel_ids.add(jid)
                if self.proc and self.proc.poll() is None:
                    try:
                        os.killpg(self.proc.pid, signal.SIGTERM)
                    except OSError:
                        self.proc.terminate()
            self.save()
        self.wake.set()
        return True

    def remove(self, jid):
        with self.lock:
            j = self.get(jid)
            if not j or j["status"] in ("running",):
                return False
            self.jobs.remove(j)
            self.save()
            return True

    def clear_finished(self):
        with self.lock:
            self.store.data["jobs"] = [j for j in self.jobs if j["status"] in ("running", "queued", "waiting", "failed", "interrupted")]
            self.save()

    # -- running ------------------------------------------------------------ #

    def _next(self):
        with self.lock:
            now = time.time()
            for j in self.jobs:
                if j["status"] == "queued" or (j["status"] == "waiting" and j.get("wait_until", 0) <= now):
                    j["status"] = "running"
                    return j
            return None

    def _worker(self):
        while True:
            job = self._next()
            if not job:
                self.wake.wait(timeout=5)
                self.wake.clear()
                continue
            try:
                self._run(job)
            except Exception as e:  # never let the worker die
                job.update(status="failed", error={"code": "internal", "title": "MeTube hit an internal error",
                                                    "hint": str(e), "retryable": True}, ended=time.time())
            self.save()
            if job["status"] in ("done", "partial"):
                self.lib.scan()

    def _cmd(self, job, exe, outfile):
        dest = self.lib.folder_path(job["folder"])
        sub = {"playlist": "%(playlist_title)s/", "channel": "%(channel)s/"}.get(job["mode"], "") if job["subfolder"] else ""
        fmt = "b" if "simple_format" in job["strategy"] else QUALITIES[job["quality"]]
        cmd = [exe, "--newline", "--no-colors", "--continue", "--no-overwrites", "--ignore-errors",
               "--retries", "10", "--fragment-retries", "10", "--extractor-retries", "3",
               "--retry-sleep", "http:exp=1:30", "--retry-sleep", "fragment:exp=1:20",
               "--socket-timeout", "30",
               "-f", fmt,
               "-P", str(dest), "-o", f"{sub}%(title)s [%(id)s].%(ext)s",
               "--progress-template",
               "download:[ts] %(progress._percent_str)s|%(progress._speed_str)s|%(progress._eta_str)s|%(info.title)s",
               "--print-to-file", "after_move:filepath", str(outfile)]
        cmd += js_runtime_args()
        if "remote_ejs" in job["strategy"]:
            cmd += ["--remote-components", "ejs:github"]
        cmd += ["--no-playlist"] if job["mode"] == "video" else ["--yes-playlist"]
        if job["sidecars"]:
            cmd += ["--write-info-json", "--write-thumbnail", "--convert-thumbnails", "jpg"]
        if job["subs"] and "no_subs" not in job["strategy"]:
            cmd += ["--write-subs", "--write-auto-subs", "--sub-langs", "en,en-orig,en-US,en-GB", "--convert-subs", "vtt"]
        if job["cookies"]:
            cmd += ["--cookies-from-browser", job["cookies"]]
        if job["mode"] == "channel" and not job["url"].rstrip("/").endswith(("/videos", "/shorts", "/streams")):
            job["url"] = job["url"].rstrip("/") + "/videos"   # just the uploads, not the channel's tabs
        return cmd + ["--", job["url"]]

    def _log(self, job, line):
        job["log"].append(line)
        if len(job["log"]) > LOG_LINES:
            del job["log"][: len(job["log"]) - LOG_LINES]

    def _run(self, job):
        exe = find_ytdlp()
        if not exe:
            job.update(status="failed", ended=time.time(), error={
                "code": "missing", "title": "yt-dlp isn't installed",
                "hint": "Install it in a terminal with:  pipx install \"yt-dlp[default]\"", "retryable": False})
            return
        if not shutil.which("ffmpeg") and "simple_format" not in job["strategy"]:
            job["strategy"].append("simple_format")   # can't merge separate video+audio without ffmpeg
        job["attempt"] += 1
        job["started"] = job.get("started") or time.time()
        job.update(percent=0, speed=None, eta=None, error=None)
        outfile = self.tmp_dir / f"{job['id']}.files"
        outfile.unlink(missing_ok=True)
        cmd = self._cmd(job, exe, outfile)
        self._log(job, f"── attempt {job['attempt']}: {' '.join(c if ' ' not in c else repr(c) for c in cmd)}")

        errors = []
        try:
            self.proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
                                         bufsize=1, errors="replace", start_new_session=True,
                                         env={**os.environ, "PYTHONUNBUFFERED": "1"})
        except OSError as e:
            job.update(status="failed", ended=time.time(), error={**classify(str(e)), "detail": str(e)})
            return
        last_save = 0
        for raw in self.proc.stdout:
            line = raw.rstrip("\n")
            if line.startswith("[ts] "):
                pct, speed, eta, title = (line[5:].split("|", 3) + ["", "", "", ""])[:4]
                try:
                    job["percent"] = float(pct.strip().rstrip("%"))
                except ValueError:
                    pass
                job["speed"] = None if "NA" in speed or "Unknown" in speed else speed.strip()
                job["eta"] = None if "NA" in eta or "Unknown" in eta else eta.strip()
                if title and title != "NA":
                    job["current"] = title
                    if job["mode"] == "video":
                        job["title"] = title
            else:
                self._log(job, line)
                m = re.search(r"Downloading (?:item|video) (\d+) of (\d+)", line)
                if m:
                    job["item"], job["items"] = int(m[1]), int(m[2])
                m = re.search(r"Downloading playlist: (.+)$", line)
                if m and job["mode"] != "video":
                    job["title"] = m[1].strip()
                if line.startswith("ERROR"):
                    errors.append(line)
                    im = ITEM_ERR_RE.match(line)
                    if im and job["mode"] != "video":
                        c = classify(im[2])
                        job["item_errors"].append({"id": im[1], "message": im[2][:300], "title": c["title"],
                                                   "permanent": not c["retryable"]})
            if time.time() - last_save > 2:
                self.save()
                last_save = time.time()
        rc = self.proc.wait()
        self.proc = None

        try:
            new_files = [l for l in outfile.read_text("utf-8").splitlines() if l.strip()]
            outfile.unlink(missing_ok=True)
        except OSError:
            new_files = []
        job["files"] = list(dict.fromkeys(job["files"] + new_files))

        if job["id"] in self.cancel_ids:
            self.cancel_ids.discard(job["id"])
            job.update(status="cancelled", ended=time.time(), percent=job.get("percent", 0))
            self._log(job, "── cancelled (partial .part files are left in place; Tidy up can clear them)")
            return

        tail = "\n".join(errors[-5:] or job["log"][-8:])
        if rc == 0 and not errors:
            job.update(status="done", percent=100, ended=time.time())
            return
        if job["mode"] != "video" and job["files"] and job["item_errors"]:
            # Playlist where most worked: don't redo everything, just report the broken entries.
            job.update(status="partial", percent=100, ended=time.time(),
                       error={"code": "partial", "title": f"{len(job['item_errors'])} of the videos couldn't be downloaded",
                              "hint": "The rest are saved. “Retry failed items” tries just those again.", "retryable": True})
            return
        if rc == 0 and job["files"]:
            # Finished but complained (e.g. a thumbnail or subtitle failed) — the video itself is there.
            job.update(status="done", percent=100, ended=time.time(), warning=classify(tail)["title"])
            return

        err = classify(tail)
        err["detail"] = tail[-1500:]
        job["error"] = err
        if not err["retryable"] or job["attempt"] > MAX_AUTO_RETRIES:
            job.update(status="failed", ended=time.time())
            return
        # Change something before trying again, depending on what went wrong.
        strat, wait = job["strategy"], 5
        if err["code"] == "subs":
            strat.append("no_subs")
        elif err["code"] in ("format", "ffmpeg"):
            strat.append("simple_format")
        elif err["code"] == "outdated" and "remote_ejs" not in strat:
            strat.append("remote_ejs")       # fetch the newest challenge solver from GitHub
        elif err["code"] == "outdated":
            job.update(status="failed", ended=time.time())   # needs an update; retrying won't help
            return
        elif err["code"] == "rate_limit":
            wait = 120 * job["attempt"]
        elif err["code"] in ("bot_check",):
            if job["attempt"] > 1:
                job.update(status="failed", ended=time.time())
                return
            wait = 60
        elif err["code"] in ("network", "forbidden", "unknown"):
            wait = 15 * job["attempt"]
        self._log(job, f"── {err['title']}. Retrying in {wait}s ({job['attempt']}/{MAX_AUTO_RETRIES})"
                       + (f" with: {', '.join(strat)}" if strat else ""))
        job.update(status="waiting", wait_until=time.time() + wait)
