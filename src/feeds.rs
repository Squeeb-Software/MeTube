//! RSS / Atom feeds: YouTube channel & playlist feeds, Invidious feeds (including private
//! subscription feeds with a token), or any video feed. Items are cached so they stay visible offline.

use crate::http::{self, FetchError};
use crate::store::JsonStore;
use crate::util::*;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

const ITEMS_PER_FEED: usize = 150;
const REFRESH_EVERY: f64 = 30.0 * 60.0;

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct FeedItem {
    pub key: String,
    #[serde(default)]
    pub video_id: Option<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub author_url: String,
    #[serde(default)]
    pub link: String,
    #[serde(default)]
    pub youtube_url: Option<String>,
    #[serde(default)]
    pub thumb: Option<String>,
    #[serde(default)]
    pub published: Option<f64>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub views: Option<u64>,
    #[serde(default)]
    pub short: bool,
}

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct FeedErr {
    pub title: String,
    #[serde(default)]
    pub hint: String,
    #[serde(default)]
    pub at: f64,
}

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct Feed {
    pub id: String,
    pub url: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub added: f64,
    #[serde(default)]
    pub last_fetch: Option<f64>,
    #[serde(default)]
    pub error: Option<FeedErr>,
    #[serde(default)]
    pub items: Vec<FeedItem>,
}

impl Feed {
    pub fn display_name(&self) -> String {
        self.name.clone().or_else(|| self.title.clone()).unwrap_or_else(|| mask_secrets(&self.url))
    }
}

#[derive(Serialize, Deserialize, Default)]
pub struct FeedsFile {
    #[serde(default)]
    pub feeds: Vec<Feed>,
}

pub struct Feeds {
    pub store: JsonStore<FeedsFile>,
    pub thumb_dir: PathBuf,
    pub refreshing: Mutex<HashSet<String>>,
    pub generation: AtomicU64,
}

impl Feeds {
    pub fn new(data_dir: &std::path::Path) -> Arc<Feeds> {
        let thumb_dir = data_dir.join("feed_thumbs");
        let _ = std::fs::create_dir_all(&thumb_dir);
        let f = Arc::new(Feeds {
            store: JsonStore::load(data_dir.join("feeds.json")),
            thumb_dir,
            refreshing: Mutex::new(HashSet::new()),
            generation: AtomicU64::new(0),
        });
        let me = f.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(15));
            loop {
                let stale: Vec<String> = me.store.read(|s| {
                    s.feeds.iter().filter(|f| now() - f.last_fetch.unwrap_or(0.0) > REFRESH_EVERY).map(|f| f.id.clone()).collect()
                });
                if !stale.is_empty() {
                    me.refresh_many(stale);
                }
                std::thread::sleep(std::time::Duration::from_secs(300));
            }
        });
        f
    }

    fn bump(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
    }

    pub fn is_refreshing(&self, id: Option<&str>) -> bool {
        let r = self.refreshing.lock().unwrap();
        match id {
            Some(i) => r.contains(i),
            None => !r.is_empty(),
        }
    }

    /// Network call: run off the UI thread.
    pub fn add(&self, url: &str, name: &str) -> Result<Feed, FetchError> {
        let url = url.trim();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err(FetchError::new("Paste a full link starting with https://", ""));
        }
        let (feed_url, data) = resolve(url)?;
        if self.store.read(|s| s.feeds.iter().any(|f| f.url == feed_url)) {
            return Err(FetchError::new("You've already added that feed", ""));
        }
        let (title, mut items) = parse(&data, &feed_url)?;
        items.sort_by(|a, b| b.published.unwrap_or(0.0).total_cmp(&a.published.unwrap_or(0.0)));
        items.truncate(ITEMS_PER_FEED);
        let name = name.trim();
        let f = Feed {
            id: sha1_hex(&feed_url)[..10].to_string(),
            url: feed_url,
            name: if name.is_empty() { None } else { Some(name.chars().take(120).collect()) },
            title: Some(title),
            added: now(),
            last_fetch: Some(now()),
            error: None,
            items,
        };
        self.store.update(|s| s.feeds.push(f.clone()));
        self.bump();
        Ok(f)
    }

    pub fn rename(&self, id: &str, name: &str) {
        self.store.update(|s| {
            if let Some(f) = s.feeds.iter_mut().find(|f| f.id == id) {
                let n = name.trim();
                f.name = if n.is_empty() { None } else { Some(n.chars().take(120).collect()) };
            }
        });
        self.bump();
    }

    pub fn remove(&self, id: &str) {
        self.store.update(|s| s.feeds.retain(|f| f.id != id));
        self.bump();
    }

    pub fn refresh_in_background(self: &Arc<Self>, id: Option<String>) {
        let ids: Vec<String> = self.store.read(|s| s.feeds.iter().filter(|f| id.as_ref().map(|i| *i == f.id).unwrap_or(true)).map(|f| f.id.clone()).collect());
        {
            let mut r = self.refreshing.lock().unwrap();
            r.extend(ids.iter().cloned());
        }
        self.bump();
        let me = self.clone();
        std::thread::spawn(move || {
            me.refreshing.lock().unwrap().retain(|i| !ids.contains(i));
            me.refresh_many(ids)
        });
    }

    fn refresh_many(&self, ids: Vec<String>) {
        let queue = Mutex::new(ids.into_iter());
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| loop {
                    let next = queue.lock().unwrap().next();
                    let Some(id) = next else { break };
                    self.refresh_one(&id);
                });
            }
        });
    }

    fn refresh_one(&self, id: &str) {
        {
            let mut r = self.refreshing.lock().unwrap();
            if r.contains(id) {
                return;
            }
            r.insert(id.to_string());
        }
        self.bump();
        let url = self.store.read(|s| s.feeds.iter().find(|f| f.id == id).map(|f| f.url.clone()));
        if let Some(url) = url {
            let res = http::get(&url, 25).and_then(|r| {
                if !looks_like_feed(&r.body) {
                    let head = String::from_utf8_lossy(&r.body[..r.body.len().min(3000)]).to_lowercase();
                    return Err(FetchError::new(
                        "The site returned a web page instead of the feed",
                        if head.contains("<html") { "Invidious instances sometimes show a bot check. Try again later or switch instance." } else { "" },
                    ));
                }
                parse(&r.body, &url)
            });
            self.store.update(|s| {
                let Some(f) = s.feeds.iter_mut().find(|f| f.id == id) else { return };
                match res {
                    Ok((title, items)) => {
                        let mut all: HashMap<String, FeedItem> = f.items.drain(..).map(|i| (i.key.clone(), i)).collect();
                        for i in items {
                            all.insert(i.key.clone(), i); // keep items that dropped off the feed
                        }
                        let mut v: Vec<FeedItem> = all.into_values().collect();
                        v.sort_by(|a, b| b.published.unwrap_or(0.0).total_cmp(&a.published.unwrap_or(0.0)));
                        v.truncate(ITEMS_PER_FEED);
                        f.items = v;
                        if !title.is_empty() {
                            f.title = Some(title);
                        }
                        f.last_fetch = Some(now());
                        f.error = None;
                    }
                    Err(e) => f.error = Some(FeedErr { title: e.title, hint: e.hint, at: now() }),
                }
            });
        }
        self.refreshing.lock().unwrap().remove(id);
        self.bump();
    }

    /// Cached thumbnail file for a feed item (fetches it once; same cache layout as MeTube 1).
    pub fn thumb_file(&self, url: &str) -> Option<PathBuf> {
        let path = self.thumb_dir.join(sha1_hex(url));
        if path.exists() {
            return Some(path);
        }
        let r = http::get(url, 20).ok()?;
        if !r.content_type.starts_with("image/") {
            return None;
        }
        std::fs::write(&path, &r.body).ok()?;
        let _ = std::fs::write(path.with_extension("type"), r.content_type.split(';').next().unwrap_or("image/jpeg"));
        Some(path)
    }
}

// ---- fetching / discovery ---------------------------------------------------------

fn find_feed_link(page: &str, base: &str) -> Option<String> {
    static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<link\b[^>]*>").unwrap());
    static ALT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)rel=["']?alternate"#).unwrap());
    static TYPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)type=["']?application/(rss|atom)\+xml"#).unwrap());
    static HREF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)href=["']([^"']+)"#).unwrap());
    for m in LINK.find_iter(page) {
        let tag = m.as_str();
        if ALT.is_match(tag) && TYPE.is_match(tag) {
            if let Some(h) = HREF.captures(tag) {
                return join_url(base, &html_unescape(&h[1]));
            }
        }
    }
    None
}

fn join_url(base: &str, rel: &str) -> Option<String> {
    url::Url::parse(base).ok()?.join(rel).ok().map(|u| u.to_string())
}

fn youtube_feed_url(u: &str) -> Option<String> {
    let p = url::Url::parse(u).ok()?;
    let host = p.host_str()?.to_lowercase();
    if !(host == "youtube.com" || host.ends_with(".youtube.com")) {
        return None;
    }
    if p.path().starts_with("/feeds/videos.xml") {
        return Some(u.to_string());
    }
    if let Some((_, list)) = p.query_pairs().find(|(k, _)| k == "list") {
        return Some(format!("https://www.youtube.com/feeds/videos.xml?playlist_id={list}"));
    }
    static CH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^/channel/(UC[\w-]{22})").unwrap());
    CH.captures(p.path()).map(|c| format!("https://www.youtube.com/feeds/videos.xml?channel_id={}", &c[1]))
}

fn is_youtube(u: &str) -> bool {
    url::Url::parse(u).ok().and_then(|p| p.host_str().map(|h| h == "youtube.com" || h.ends_with(".youtube.com"))).unwrap_or(false)
}

fn channel_id_via_ytdlp(u: &str) -> Option<String> {
    let exe = which("yt-dlp")?;
    let out = std::process::Command::new(exe)
        .args(["--flat-playlist", "-I", "1", "--print", "%(channel_id)s", "--no-warnings", "--", u])
        .env("PATH", child_path())
        .output()
        .ok()?;
    static CID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^UC[\w-]{22}$").unwrap());
    String::from_utf8_lossy(&out.stdout).lines().find(|l| CID.is_match(l)).map(String::from)
}

/// Accept a feed URL or a normal channel/playlist page and return (feed url, feed bytes).
fn resolve(u: &str) -> Result<(String, Vec<u8>), FetchError> {
    let url = youtube_feed_url(u).unwrap_or_else(|| u.to_string());
    let r = http::get(&url, 25)?;
    if looks_like_feed(&r.body) {
        return Ok((url, r.body));
    }
    let text = String::from_utf8_lossy(&r.body).into_owned();
    if let Some(link) = find_feed_link(&text, &r.final_url) {
        if link != url {
            let r2 = http::get(&link, 25)?;
            if looks_like_feed(&r2.body) {
                return Ok((link, r2.body));
            }
        }
    }
    if is_youtube(&url) {
        if let Some(cid) = channel_id_via_ytdlp(&url) {
            let feed = format!("https://www.youtube.com/feeds/videos.xml?channel_id={cid}");
            let b = http::get(&feed, 25)?.body;
            return Ok((feed, b));
        }
    }
    if text[..text.len().min(3000)].to_lowercase().contains("<html") {
        return Err(FetchError::new(
            "That's a web page, not a feed",
            "If it's an Invidious instance, it may be showing a bot check or “please enable JavaScript” page instead of the feed. Try another instance, or paste the YouTube channel link instead.",
        ));
    }
    Err(FetchError::new("That doesn't look like an RSS or Atom feed", ""))
}

pub fn looks_like_feed(data: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&data[..data.len().min(5000)]).to_lowercase();
    let t = head.trim_start().trim_start_matches('\u{feff}');
    (t.starts_with("<?xml") && (head.contains("<feed") || head.contains("<rss"))) || t.starts_with("<feed") || t.starts_with("<rss")
}

// ---- parsing (Atom and RSS 2.0, namespace-agnostic) --------------------------------------

type Node<'a, 'i> = roxmltree::Node<'a, 'i>;

fn child<'a, 'i>(el: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    el.children().find(|c| c.is_element() && c.tag_name().name() == name)
}

fn find<'a, 'i>(el: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    el.descendants().find(|c| c.is_element() && c.tag_name().name() == name)
}

fn text(el: Option<Node>) -> String {
    el.map(|e| e.descendants().filter(|n| n.is_text()).map(|n| n.text().unwrap_or("")).collect::<String>().trim().to_string())
        .unwrap_or_default()
}

fn parse_date(s: &str) -> Option<f64> {
    if s.is_empty() {
        return None;
    }
    chrono::DateTime::parse_from_rfc3339(s)
        .or_else(|_| chrono::DateTime::parse_from_rfc2822(s))
        .ok()
        .map(|d| d.timestamp() as f64)
}

pub fn video_id_from(link: &str) -> Option<String> {
    if link.is_empty() {
        return None;
    }
    if let Ok(u) = url::Url::parse(link) {
        if let Some((_, v)) = u.query_pairs().find(|(k, _)| k == "v") {
            if YT_ID_RE.is_match(&v) {
                return Some(v.into_owned());
            }
        }
    }
    static R: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:youtu\.be/|/shorts/|/embed/|/live/|/watch/)([A-Za-z0-9_-]{11})").unwrap());
    R.captures(link).map(|c| c[1].to_string())
}

pub fn parse(data: &[u8], feed_url: &str) -> Result<(String, Vec<FeedItem>), FetchError> {
    let s = String::from_utf8_lossy(data);
    let s = s.trim_start_matches('\u{feff}');
    let opts = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(s, opts)
        .map_err(|e| FetchError::new("The feed is broken (not valid XML)", e.to_string()))?;
    let root = doc.root_element();
    let (meta, entries): (Node, Vec<Node>) = match root.tag_name().name() {
        "feed" => (root, root.children().filter(|c| c.is_element() && c.tag_name().name() == "entry").collect()),
        "rss" => {
            let ch = child(root, "channel").ok_or_else(|| FetchError::new("The feed is empty", ""))?;
            (ch, ch.children().filter(|c| c.is_element() && c.tag_name().name() == "item").collect())
        }
        _ => return Err(FetchError::new("That doesn't look like an RSS or Atom feed", "")),
    };
    static YTV: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"yt:video:([A-Za-z0-9_-]{11})").unwrap());
    static IMG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)<img[^>]+src=["']([^"']+)"#).unwrap());

    let feed_title = strip_html(&text(child(meta, "title")));
    let feed_author = child(meta, "author").map(|a| text(find(a, "name"))).unwrap_or_default();
    let mut items = vec![];
    for e in entries {
        let mut link = String::new();
        for c in e.children().filter(|c| c.is_element() && c.tag_name().name() == "link") {
            if let Some(h) = c.attribute("href") {
                if c.attribute("rel").unwrap_or("alternate") == "alternate" {
                    link = h.to_string();
                    break;
                }
            } else {
                let t = text(Some(c));
                if !t.is_empty() {
                    link = t;
                    break;
                }
            }
        }
        let mut vid = Some(text(find(e, "videoId"))).filter(|s| !s.is_empty()).or_else(|| video_id_from(&link));
        if vid.is_none() {
            let idt = { let a = text(child(e, "id")); if a.is_empty() { text(child(e, "guid")) } else { a } };
            vid = YTV.captures(&idt).map(|c| c[1].to_string());
        }
        let author_el = child(e, "author");
        let has_kids = author_el.map(|a| a.children().any(|c| c.is_element())).unwrap_or(false);
        let mut author = if has_kids { text(author_el.and_then(|a| child(a, "name"))) } else { text(author_el) };
        if author.is_empty() {
            author = text(find(e, "creator"));
        }
        if author.is_empty() {
            author = if feed_author.is_empty() { feed_title.clone() } else { feed_author.clone() };
        }
        let author_url = if has_kids { text(author_el.and_then(|a| child(a, "uri"))) } else { String::new() };
        let body_html: String = e
            .children()
            .filter(|c| c.is_element() && matches!(c.tag_name().name(), "content" | "summary" | "description"))
            .map(|c| text(Some(c)))
            .collect::<Vec<_>>()
            .join(" ");

        let mut thumb = find(e, "thumbnail").and_then(|t| t.attribute("url")).map(String::from);
        if thumb.is_none() {
            thumb = e
                .descendants()
                .find(|c| {
                    c.is_element()
                        && matches!(c.tag_name().name(), "content" | "enclosure")
                        && (c.attribute("medium") == Some("image") || c.attribute("type").unwrap_or("").starts_with("image/"))
                        && c.attribute("url").is_some()
                })
                .and_then(|c| c.attribute("url"))
                .map(String::from);
        }
        if thumb.is_none() {
            thumb = IMG.captures(&html_unescape(&body_html)).map(|c| c[1].to_string());
        }
        if thumb.is_none() {
            if let Some(v) = &vid {
                thumb = Some(format!("https://i.ytimg.com/vi/{v}/mqdefault.jpg"));
            }
        }
        let thumb = thumb.and_then(|t| join_url(feed_url, &t));
        let mut desc = if find(e, "group").is_some() { text(find(e, "description")) } else { String::new() };
        if desc.is_empty() {
            desc = strip_html(&body_html);
        }
        let views = find(e, "statistics").and_then(|s| s.attribute("views")).and_then(|v| v.parse().ok());
        let mut title = strip_html(&text(child(e, "title")));
        if title.is_empty() {
            title = "(untitled)".into();
        }
        let date = [text(child(e, "published")), text(child(e, "pubDate")), text(child(e, "updated")), text(find(e, "date"))]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or_default();
        let full_link = if !link.is_empty() {
            join_url(feed_url, &link).unwrap_or(link.clone())
        } else {
            vid.as_ref().map(|v| format!("https://www.youtube.com/watch?v={v}")).unwrap_or_default()
        };
        items.push(FeedItem {
            key: vid.clone().unwrap_or_else(|| sha1_hex(if link.is_empty() { &title } else { &link })[..16].to_string()),
            youtube_url: vid.as_ref().map(|v| format!("https://www.youtube.com/watch?v={v}")),
            video_id: vid,
            title,
            author,
            author_url,
            short: link.contains("/shorts/"),
            link: full_link,
            thumb,
            published: parse_date(&date),
            description: desc.chars().take(600).collect(),
            views,
        });
    }
    Ok((feed_title, items))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn atom_youtube() {
        let xml = r#"<?xml version="1.0"?><feed xmlns:yt="http://www.youtube.com/xml/schemas/2015" xmlns:media="http://search.yahoo.com/mrss/" xmlns="http://www.w3.org/2005/Atom">
<title>Chan</title><author><name>Chan</name></author>
<entry><id>yt:video:jNQXAC9IVRw</id><yt:videoId>jNQXAC9IVRw</yt:videoId><title>Me at the zoo</title>
<link rel="alternate" href="https://www.youtube.com/watch?v=jNQXAC9IVRw"/><author><name>jawed</name><uri>https://www.youtube.com/channel/UC4QobU6STFB0P71PMvOGN5A</uri></author>
<published>2005-04-24T03:31:52+00:00</published><media:group><media:thumbnail url="https://i1.ytimg.com/vi/jNQXAC9IVRw/hqdefault.jpg" width="480" height="360"/><media:description>zoo</media:description><media:community><media:statistics views="300"/></media:community></media:group></entry></feed>"#;
        let (t, items) = parse(xml.as_bytes(), "https://www.youtube.com/feeds/videos.xml?channel_id=x").unwrap();
        assert_eq!(t, "Chan");
        assert_eq!(items[0].video_id.as_deref(), Some("jNQXAC9IVRw"));
        assert_eq!(items[0].author, "jawed");
        assert_eq!(items[0].views, Some(300));
        assert_eq!(items[0].description, "zoo");
        assert!(items[0].published.unwrap() > 1.1e9);
    }
    #[test]
    fn rss_invidious() {
        let xml = r#"<rss version="2.0"><channel><title>Invidious Private Feed</title>
<item><title>A &amp; B</title><link>https://inv.example/watch?v=dQw4w9WgXcQ</link><author>Rick</author>
<pubDate>Tue, 02 Dec 2025 10:00:00 +0000</pubDate><description><![CDATA[<a href="x"><img src="/vi/dQw4w9WgXcQ/mqdefault.jpg"></a>]]></description></item></channel></rss>"#;
        let (_, items) = parse(xml.as_bytes(), "https://inv.example/feed/private?token=x").unwrap();
        assert_eq!(items[0].title, "A & B");
        assert_eq!(items[0].video_id.as_deref(), Some("dQw4w9WgXcQ"));
        assert_eq!(items[0].thumb.as_deref(), Some("https://inv.example/vi/dQw4w9WgXcQ/mqdefault.jpg"));
        assert_eq!(items[0].author, "Rick");
    }
}
