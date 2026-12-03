"""
RSS / Atom feeds for MeTube: YouTube channel & playlist feeds, Invidious feeds
(channel, playlist and private subscription feeds), or any podcast-style video feed.

Feeds are fetched by the server (no browser CORS problems), parsed into a simple
item list and cached in data/feeds.json, so the last fetched items stay visible
offline. Thumbnails are cached in data/feed_thumbs/.
"""

import email.utils
import hashlib
import html
import json
import re
import shutil
import subprocess
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
import xml.etree.ElementTree as ET
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone
from pathlib import Path

UA = "Mozilla/5.0 (X11; Linux x86_64; rv:128.0) Gecko/20100101 Firefox/128.0 MeTube/1"
MAX_BYTES = 8_000_000
ITEMS_PER_FEED = 150
REFRESH_EVERY = 30 * 60
YT_ID = r"[A-Za-z0-9_-]{11}"


class FeedError(Exception):
    def __init__(self, title, hint=""):
        super().__init__(title)
        self.title, self.hint = title, hint


# --------------------------------------------------------------------------- #
# Fetching
# --------------------------------------------------------------------------- #

def http_get(url, timeout=25):
    req = urllib.request.Request(url, headers={"User-Agent": UA, "Accept": "application/atom+xml, application/rss+xml, application/xml;q=0.9, text/html;q=0.5, */*;q=0.1"})
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            return r.read(MAX_BYTES), r.headers.get("Content-Type", ""), r.geturl()
    except urllib.error.HTTPError as e:
        if e.code in (401, 403):
            raise FeedError(f"Access denied (HTTP {e.code})",
                            "For a private Invidious feed, check the token in the link is still valid "
                            "(Invidious → Preferences → “Subscriptions RSS”). Some instances also block automated requests.")
        if e.code == 404:
            raise FeedError("Feed not found (HTTP 404)", "The link may be wrong, or the channel/playlist was deleted.")
        if e.code == 429:
            raise FeedError("Rate-limited (HTTP 429)", "The site is getting too many requests. MeTube will try again later.")
        if e.code >= 500:
            raise FeedError(f"The site is having problems (HTTP {e.code})", "Invidious instances go down often — try again later or use another instance.")
        raise FeedError(f"HTTP error {e.code}", str(e.reason))
    except (urllib.error.URLError, TimeoutError, OSError) as e:
        reason = getattr(e, "reason", e)
        raise FeedError("Couldn't reach the site", f"Check your internet connection. ({reason})")


def find_feed_link(page_html, base):
    """<link rel="alternate" type="application/rss+xml" href="..."> discovery (YouTube & Invidious channel pages have it)."""
    for m in re.finditer(r"<link\b[^>]*>", page_html, re.I):
        tag = m.group(0)
        if re.search(r"rel=[\"']?alternate", tag, re.I) and re.search(r"type=[\"']?application/(rss|atom)\+xml", tag, re.I):
            h = re.search(r"href=[\"']([^\"']+)", tag, re.I)
            if h:
                return urllib.parse.urljoin(base, html.unescape(h.group(1)))
    return None


def youtube_feed_url(url):
    """Turn common YouTube links into their RSS feed without any network access, if possible."""
    u = urllib.parse.urlsplit(url)
    if not re.search(r"(^|\.)youtube\.com$", u.netloc.lower()):
        return None
    q = urllib.parse.parse_qs(u.query)
    if u.path.startswith("/feeds/videos.xml"):
        return url
    if "list" in q:
        return f"https://www.youtube.com/feeds/videos.xml?playlist_id={q['list'][0]}"
    m = re.match(r"^/channel/(UC[\w-]{22})", u.path)
    if m:
        return f"https://www.youtube.com/feeds/videos.xml?channel_id={m.group(1)}"
    return None


def channel_id_via_ytdlp(url):
    exe = shutil.which("yt-dlp")
    if not exe:
        return None
    try:
        out = subprocess.run([exe, "--flat-playlist", "-I", "1", "--print", "%(channel_id)s", "--no-warnings", "--", url],
                             capture_output=True, text=True, timeout=90).stdout.strip().splitlines()
    except (OSError, subprocess.SubprocessError):
        return None
    return next((l for l in out if re.match(r"^UC[\w-]{22}$", l)), None)


def resolve(url):
    """Accept a feed URL or a normal channel/playlist page and return (feed_url, raw_bytes)."""
    direct = youtube_feed_url(url)
    if direct:
        url = direct
    data, ctype, final = http_get(url)
    if looks_like_feed(data):
        return url, data
    text = data.decode("utf-8", "replace")
    link = find_feed_link(text, final)
    if link and link != url:
        data2, _, _ = http_get(link)
        if looks_like_feed(data2):
            return link, data2
    if re.search(r"(^|\.)youtube\.com$", urllib.parse.urlsplit(url).netloc.lower()):
        cid = channel_id_via_ytdlp(url)
        if cid:
            feed = f"https://www.youtube.com/feeds/videos.xml?channel_id={cid}"
            return feed, http_get(feed)[0]
    if re.search(r"<html", text[:3000], re.I):
        raise FeedError("That's a web page, not a feed",
                        "If it's an Invidious instance, it may be showing a bot check or “please enable JavaScript” page "
                        "instead of the feed. Try another instance, or paste the YouTube channel link instead.")
    raise FeedError("That doesn't look like an RSS or Atom feed")


def looks_like_feed(data):
    head = data[:2000].lstrip().lower()
    return head.startswith(b"<?xml") and (b"<feed" in data[:5000].lower() or b"<rss" in data[:5000].lower()) \
        or head.startswith(b"<feed") or head.startswith(b"<rss")


# --------------------------------------------------------------------------- #
# Parsing (Atom and RSS 2.0, namespace-agnostic)
# --------------------------------------------------------------------------- #

def _local(tag):
    return tag.rsplit("}", 1)[-1] if isinstance(tag, str) else ""


def _child(el, name):
    return next((c for c in el if _local(c.tag) == name), None)


def _find(el, name):
    return next((c for c in el.iter() if _local(c.tag) == name), None)


def _text(el):
    return (el.text or "").strip() if el is not None else ""


def _parse_date(s):
    if not s:
        return None
    try:
        return datetime.fromisoformat(s.replace("Z", "+00:00")).timestamp()
    except ValueError:
        pass
    try:
        return email.utils.parsedate_to_datetime(s).timestamp()
    except (TypeError, ValueError):
        return None


def _strip_html(s):
    s = re.sub(r"<br\s*/?>|</p>", "\n", s or "", flags=re.I)
    return html.unescape(re.sub(r"<[^>]+>", "", s)).strip()


def video_id_from(link):
    if not link:
        return None
    u = urllib.parse.urlsplit(link)
    v = urllib.parse.parse_qs(u.query).get("v", [None])[0]
    if v and re.fullmatch(YT_ID, v):
        return v
    m = re.search(rf"(?:youtu\.be/|/shorts/|/embed/|/live/|/watch/)({YT_ID})", link)
    return m.group(1) if m else None


def parse(data, feed_url):
    try:
        root = ET.fromstring(data)
    except ET.ParseError as e:
        raise FeedError("The feed is broken (not valid XML)", str(e))
    kind = _local(root.tag)
    if kind == "feed":
        meta, entries = root, [c for c in root if _local(c.tag) == "entry"]
    elif kind == "rss":
        meta = _child(root, "channel")
        if meta is None:
            raise FeedError("The feed is empty")
        entries = [c for c in meta if _local(c.tag) == "item"]
    else:
        raise FeedError("That doesn't look like an RSS or Atom feed")

    feed_title = _strip_html(_text(_child(meta, "title")))
    feed_author = _text(_find(_child(meta, "author"), "name")) if _child(meta, "author") is not None else ""
    items = []
    for e in entries:
        # link: Atom <link rel="alternate" href>, RSS <link>text</link>
        link = ""
        for c in e:
            if _local(c.tag) == "link":
                if c.get("href") and c.get("rel", "alternate") == "alternate":
                    link = c.get("href")
                    break
                if not c.get("href") and _text(c):
                    link = _text(c)
                    break
        vid = _text(_find(e, "videoId")) or video_id_from(link)
        if not vid:
            m = re.search(rf"yt:video:({YT_ID})", _text(_child(e, "id")) or _text(_child(e, "guid")))
            vid = m.group(1) if m else None

        author_el = _child(e, "author")
        author = _text(_child(author_el, "name")) if author_el is not None and len(author_el) else _text(author_el)
        author = author or _text(_find(e, "creator")) or feed_author or feed_title
        author_url = _text(_child(author_el, "uri")) if author_el is not None and len(author_el) else ""

        body_html = " ".join(_text(c) or ET.tostring(c, encoding="unicode") for c in e
                             if _local(c.tag) in ("content", "summary", "description"))
        thumb = None
        t = _find(e, "thumbnail")
        if t is not None:
            thumb = t.get("url")
        if not thumb:
            for c in e.iter():
                if _local(c.tag) in ("content", "enclosure") and (c.get("medium") == "image" or (c.get("type") or "").startswith("image/")) and c.get("url"):
                    thumb = c.get("url")
                    break
        if not thumb:
            m = re.search(r"<img[^>]+src=[\"']([^\"']+)", html.unescape(body_html), re.I)
            thumb = m.group(1) if m else None
        if not thumb and vid:
            thumb = f"https://i.ytimg.com/vi/{vid}/mqdefault.jpg"
        if thumb:
            thumb = urllib.parse.urljoin(feed_url, thumb)

        desc = _text(_find(e, "description")) if _find(e, "group") is not None else ""
        desc = desc or _strip_html(body_html)
        views = _find(e, "statistics")
        title = _strip_html(_text(_child(e, "title"))) or "(untitled)"
        items.append({
            "key": vid or hashlib.sha1((link or title).encode()).hexdigest()[:16],
            "video_id": vid,
            "title": title,
            "author": author,
            "author_url": author_url,
            "link": urllib.parse.urljoin(feed_url, link) if link else (f"https://www.youtube.com/watch?v={vid}" if vid else ""),
            "youtube_url": f"https://www.youtube.com/watch?v={vid}" if vid else None,
            "thumb": thumb,
            "published": _parse_date(_text(_child(e, "published")) or _text(_child(e, "pubDate")) or _text(_child(e, "updated")) or _text(_find(e, "date"))),
            "description": desc[:600],
            "views": int(views.get("views")) if views is not None and (views.get("views") or "").isdigit() else None,
            "short": "/shorts/" in (link or ""),
        })
    return feed_title, items


def mask(url):
    """Hide secrets (tokens/keys) in a feed URL before showing it on screen."""
    return re.sub(r"([?&][^=&]*(?:token|key|auth|secret|sig)[^=&]*=)([^&]{0,3})[^&]*", r"\1\2…", url, flags=re.I)


# --------------------------------------------------------------------------- #
# Store + background refresh
# --------------------------------------------------------------------------- #

class Feeds:
    def __init__(self, data_dir: Path, store_cls):
        self.store = store_cls(data_dir / "feeds.json", {"feeds": []})
        self.thumb_dir = data_dir / "feed_thumbs"
        self.thumb_dir.mkdir(parents=True, exist_ok=True)
        self.lock = threading.RLock()
        self.refreshing = set()
        self.thumb_sem = threading.BoundedSemaphore(6)
        threading.Thread(target=self._loop, daemon=True).start()

    @property
    def feeds(self):
        return self.store.data.setdefault("feeds", [])

    def get(self, fid):
        return next((f for f in self.feeds if f["id"] == fid), None)

    def public(self):
        with self.lock:
            feeds, items = [], []
            for f in self.feeds:
                feeds.append({"id": f["id"], "name": f.get("name") or f.get("title") or mask(f["url"]),
                              "title": f.get("title"), "url": mask(f["url"]), "error": f.get("error"),
                              "last_fetch": f.get("last_fetch"), "count": len(f.get("items", [])),
                              "refreshing": f["id"] in self.refreshing})
                items += [{**it, "feed": f["id"]} for it in f.get("items", [])]
            return {"feeds": feeds, "items": items, "refreshing": bool(self.refreshing)}

    def add(self, url, name=None):
        url = url.strip()
        if not re.match(r"^https?://", url, re.I):
            raise FeedError("Paste a full link starting with https://")
        feed_url, data = resolve(url)
        with self.lock:
            if any(f["url"] == feed_url for f in self.feeds):
                raise FeedError("You've already added that feed")
        title, items = parse(data, feed_url)
        f = {"id": hashlib.sha1(feed_url.encode()).hexdigest()[:10], "url": feed_url, "name": (name or "").strip()[:120] or None,
             "title": title, "added": time.time(), "last_fetch": time.time(), "error": None,
             "items": sorted(items, key=lambda i: i["published"] or 0, reverse=True)[:ITEMS_PER_FEED]}
        with self.lock:
            self.feeds.append(f)
            self.store.save()
        return f

    def update(self, fid, name):
        with self.lock:
            f = self.get(fid)
            if not f:
                return False
            f["name"] = (name or "").strip()[:120] or None
            self.store.save()
            return True

    def remove(self, fid):
        with self.lock:
            f = self.get(fid)
            if not f:
                return False
            self.feeds.remove(f)
            self.store.save()
            return True

    def refresh(self, fid=None, wait=False):
        targets = [f["id"] for f in self.feeds if fid in (None, f["id"])]
        t = threading.Thread(target=self._refresh_many, args=(targets,), daemon=True)
        t.start()
        if wait:
            t.join(timeout=60)

    def _refresh_many(self, ids):
        with ThreadPoolExecutor(max_workers=4) as pool:
            list(pool.map(self._refresh_one, ids))

    def _refresh_one(self, fid):
        with self.lock:
            if fid in self.refreshing or not self.get(fid):
                return
            self.refreshing.add(fid)
            url = self.get(fid)["url"]
        try:
            data, _, _ = http_get(url)
            if not looks_like_feed(data):
                text = data[:3000].decode("utf-8", "replace")
                raise FeedError("The site returned a web page instead of the feed",
                                "Invidious instances sometimes show a bot check. Try again later or switch instance."
                                if re.search(r"<html", text, re.I) else "")
            title, items = parse(data, url)
            with self.lock:
                f = self.get(fid)
                if f:
                    old = {i["key"]: i for i in f.get("items", [])}
                    old.update({i["key"]: i for i in items})   # keep items that dropped off the feed
                    f["items"] = sorted(old.values(), key=lambda i: i["published"] or 0, reverse=True)[:ITEMS_PER_FEED]
                    f.update(title=title or f.get("title"), last_fetch=time.time(), error=None)
        except FeedError as e:
            with self.lock:
                f = self.get(fid)
                if f:
                    f["error"] = {"title": e.title, "hint": e.hint, "at": time.time()}
        finally:
            with self.lock:
                self.refreshing.discard(fid)
                self.store.save()

    def _loop(self):
        time.sleep(20)
        while True:
            stale = [f["id"] for f in self.feeds if time.time() - (f.get("last_fetch") or 0) > REFRESH_EVERY]
            if stale:
                self._refresh_many(stale)
            time.sleep(300)

    # -- thumbnails (cached so they still show offline) --------------------- #

    def thumb(self, url):
        """Only fetch thumbnails that actually appear in a feed (no open proxy)."""
        with self.lock:
            known = any(i.get("thumb") == url for f in self.feeds for i in f.get("items", []))
        if not known:
            return None, None
        h = hashlib.sha1(url.encode()).hexdigest()
        path = self.thumb_dir / h
        if path.exists():
            return path.read_bytes(), (path.with_suffix(".type").read_text() if path.with_suffix(".type").exists() else "image/jpeg")
        with self.thumb_sem:
            try:
                data, ctype, _ = http_get(url, timeout=20)
            except FeedError:
                return None, None
        if not ctype.startswith("image/"):
            return None, None
        path.write_bytes(data)
        path.with_suffix(".type").write_text(ctype.split(";")[0])
        return data, ctype.split(";")[0]
