//! Scanning library folders, the video records, tidy-up report and file moves.

use crate::store::{JsonStore, LibConf};
use crate::util::*;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

pub const VIDEO_EXTS: &[&str] = &["mp4", "webm", "mkv", "m4v", "mov", "ogv", "avi", "flv"];
pub const THUMB_EXTS: &[&str] = &["jpg", "jpeg", "webp", "png"];
const CHANNEL_DIRS: &[&str] = &["channel_dl", "channels", "channel"];
const PLAYLIST_DIRS: &[&str] = &["playlist_dl", "playlists", "playlist", "platlist_dl"];
pub const ARCHIVE_DIR: &str = "archived";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum MetaSource {
    Info,    // <stem>.info.json next to the video
    Fetched, // fetched later into data/meta/
    File,    // only the filename
}

#[derive(Clone, Debug)]
pub struct Video {
    pub id: String,
    pub yt_id: Option<String>,
    pub title: String,
    pub channel: Option<String>,
    pub channel_key: Option<String>,
    pub channel_url: Option<String>,
    pub upload_date: Option<String>,
    pub added: f64,
    pub duration: Option<f64>,
    pub view_count: Option<u64>,
    pub like_count: Option<u64>,
    pub description: String,
    pub tags: Vec<String>,
    pub playlist: Option<String>,
    pub playlist_index: Option<i64>,
    pub webpage_url: Option<String>,
    pub width: Option<u64>,
    pub height: Option<u64>,
    pub vcodec: Option<String>,
    pub acodec: Option<String>,
    pub size: u64,
    pub filename: String,
    pub folder: String,
    pub archived: bool,
    pub meta: MetaSource,
    pub path: PathBuf,
    pub root: usize,
    pub thumb: Option<PathBuf>,
}

#[derive(Clone, Debug)]
pub struct Folder {
    pub key: String,
    pub name: String,
    pub parent: Option<String>,
    pub path: PathBuf,
    pub root: usize,
    pub is_library: bool,
    pub desc: Option<String>,
}

#[derive(Clone, Debug)]
pub struct TidyFile {
    pub path: PathBuf,
    pub root: usize,
    pub is_video: bool,
    pub name: String,
    pub folder: String,
    pub size: u64,
    pub video_id: Option<String>,
    pub duration: Option<f64>,
    pub height: Option<u64>,
    pub has_id: bool,
    pub keep: bool,
}

#[derive(Clone, Debug)]
pub struct DupGroup {
    pub reason: &'static str,
    pub title: String,
    pub items: Vec<TidyFile>,
}

#[derive(Clone, Debug, Default)]
pub struct Tidy {
    pub leftovers: Vec<TidyFile>,
    pub duplicates: Vec<DupGroup>,
    pub empty_folders: Vec<String>,
    pub meta_missing: usize,
    pub meta_failed: usize,
    pub no_id: usize,
}

#[derive(Default)]
pub struct LibData {
    pub libs: Vec<LibConf>,
    pub videos: HashMap<String, Arc<Video>>,
    pub folders: BTreeMap<String, Folder>,
    pub tidy: Tidy,
    pub last_scan: f64,
}

impl LibData {
    pub fn folder_key(&self, ri: usize, rel: &[String]) -> String {
        let mut parts = vec![self.libs.get(ri).map(|l| l.id.clone()).unwrap_or_default()];
        parts.extend(rel.iter().cloned());
        parts.retain(|p| !p.is_empty());
        parts.join("/")
    }

    /// Videos under a folder key (directly in it, or anywhere below it when `deep`).
    pub fn videos_in(&self, key: &str, deep: bool) -> Vec<Arc<Video>> {
        let prefix = format!("{key}/");
        self.videos
            .values()
            .filter(|v| v.folder == key || (deep && (key.is_empty() || v.folder.starts_with(&prefix))))
            .cloned()
            .collect()
    }

    pub fn children(&self, key: &str) -> Vec<&Folder> {
        let mut v: Vec<&Folder> = self.folders.values().filter(|f| f.parent.as_deref() == Some(key)).collect();
        v.sort_by_key(|f| (f.name.to_lowercase() == ARCHIVE_DIR, f.name.to_lowercase()));
        v
    }

    pub fn libraries(&self) -> Vec<&Folder> {
        self.folders.values().filter(|f| f.is_library).collect()
    }
}

pub struct Library {
    pub data_dir: PathBuf,
    pub thumb_cache: PathBuf,
    pub meta_dir: PathBuf,
    pub inner: RwLock<LibData>,
    probe: JsonStore<HashMap<String, Value>>,
    pub meta_failed: JsonStore<HashMap<String, String>>,
    scan_lock: Mutex<()>,
    pub scanning: AtomicBool,
    pub progress: Mutex<String>,
    pub generation: AtomicU64,
    pub have_ffmpeg: bool,
    pub have_ffprobe: bool,
}

impl Library {
    pub fn new(libs: Vec<LibConf>, data_dir: &Path) -> Arc<Library> {
        let thumb_cache = data_dir.join("thumbs");
        let meta_dir = data_dir.join("meta");
        let _ = std::fs::create_dir_all(&thumb_cache);
        let _ = std::fs::create_dir_all(&meta_dir);
        Arc::new(Library {
            data_dir: data_dir.to_path_buf(),
            probe: JsonStore::load(data_dir.join("probe_cache.json")),
            meta_failed: JsonStore::load(meta_dir.join("_failed.json")),
            thumb_cache,
            meta_dir,
            inner: RwLock::new(LibData { libs, ..Default::default() }),
            scan_lock: Mutex::new(()),
            scanning: AtomicBool::new(false),
            progress: Mutex::new(String::new()),
            generation: AtomicU64::new(0),
            have_ffmpeg: which("ffmpeg").is_some(),
            have_ffprobe: which("ffprobe").is_some(),
        })
    }

    pub fn read(&self) -> std::sync::RwLockReadGuard<'_, LibData> {
        self.inner.read().unwrap_or_else(|e| e.into_inner())
    }

    fn set_progress(&self, s: &str) {
        *self.progress.lock().unwrap() = s.to_string();
        self.generation.fetch_add(1, Ordering::Relaxed);
    }

    pub fn scan_in_background(self: &Arc<Self>) {
        if self.scanning.swap(true, Ordering::SeqCst) {
            return;
        }
        self.set_progress("Scanning…");
        let me = self.clone();
        std::thread::spawn(move || me.scan());
    }

    pub fn set_libraries(self: &Arc<Self>, libs: Vec<LibConf>) {
        let me = self.clone();
        self.scanning.store(true, Ordering::SeqCst);
        self.set_progress("Updating libraries…");
        std::thread::spawn(move || {
            {
                let _g = me.scan_lock.lock().unwrap();
                me.inner.write().unwrap().libs = libs;
            }
            me.scan();
        });
    }

    pub fn scan(&self) {
        let _g = self.scan_lock.lock().unwrap_or_else(|e| e.into_inner());
        self.scanning.store(true, Ordering::SeqCst);
        let t0 = std::time::Instant::now();
        let libs = self.read().libs.clone();
        let res = self.do_scan(&libs);
        let n = res.videos.len();
        let nf = res.folders.len();
        *self.inner.write().unwrap() = res;
        self.scanning.store(false, Ordering::SeqCst);
        self.set_progress("");
        eprintln!("[scan] {n} videos, {nf} folders in {:.1}s", t0.elapsed().as_secs_f64());
    }

    fn do_scan(&self, libs: &[LibConf]) -> LibData {
        let mut data = LibData { libs: libs.to_vec(), ..Default::default() };
        let mut found: HashMap<String, Video> = HashMap::new();
        let mut junk: Vec<(PathBuf, usize, String, u64, bool)> = vec![];
        let mut empty_dirs = vec![];
        let mut pending: Vec<(String, PathBuf, String)> = vec![]; // (video id, path, probe key)
        let mut descriptions: HashMap<String, String> = HashMap::new();

        for (ri, lib) in libs.iter().enumerate() {
            let root = PathBuf::from(&lib.path);
            if !root.is_dir() {
                eprintln!("[scan] library folder not found: {}", root.display());
                continue;
            }
            let rk = data.folder_key(ri, &[]);
            data.folders.insert(
                rk.clone(),
                Folder { key: rk.clone(), name: lib.name.clone(), parent: None, path: root.clone(), root: ri, is_library: true, desc: None },
            );
            let tops: Vec<String> = std::fs::read_dir(&root)
                .map(|rd| {
                    rd.flatten()
                        .filter(|e| e.path().is_dir())
                        .map(|e| e.file_name().to_string_lossy().into_owned())
                        .filter(|n| !n.starts_with('.'))
                        .collect()
                })
                .unwrap_or_default();
            descriptions.extend(self.read_descriptions(&data, ri, &root, &tops));

            let mut visited = HashSet::new();
            let mut stack = vec![(root.clone(), Vec::<String>::new())];
            while let Some((dir, rel)) = stack.pop() {
                if let Ok(c) = dir.canonicalize() {
                    if !visited.insert(c) {
                        continue; // symlink loop
                    }
                }
                let key = data.folder_key(ri, &rel);
                if !rel.is_empty() {
                    data.folders.insert(
                        key.clone(),
                        Folder {
                            key: key.clone(),
                            name: rel.last().unwrap().clone(),
                            parent: Some(data.folder_key(ri, &rel[..rel.len() - 1])),
                            path: dir.clone(),
                            root: ri,
                            is_library: false,
                            desc: None,
                        },
                    );
                }
                let Ok(rd) = std::fs::read_dir(&dir) else { continue };
                let mut subdirs = vec![];
                let mut files = vec![];
                for e in rd.flatten() {
                    let name = e.file_name().to_string_lossy().into_owned();
                    let p = e.path();
                    if p.is_dir() {
                        if !name.starts_with('.') {
                            subdirs.push(name);
                        }
                    } else {
                        files.push(name);
                    }
                }
                subdirs.sort();
                if subdirs.is_empty() && files.is_empty() {
                    empty_dirs.push(key.clone());
                }
                let in_archive = rel.first().map(|r| r.to_lowercase() == ARCHIVE_DIR).unwrap_or(false);
                let names: HashSet<String> = files.iter().cloned().collect();
                for f in &files {
                    let p = dir.join(f);
                    if JUNK_RE.is_match(f) || RSYNC_TMP_RE.is_match(f) {
                        if let Ok(m) = p.metadata() {
                            junk.push((p, ri, key.clone(), m.len(), in_archive));
                        }
                        continue;
                    }
                    let ext = Path::new(f).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                    if f.starts_with('.') || !VIDEO_EXTS.contains(&ext.as_str()) {
                        continue;
                    }
                    let Some((mut rec, probe_key)) = self.build_record(ri, &rel, &key, &dir, &p, &names) else { continue };
                    if found.contains_key(&rec.id) {
                        rec.id = format!("{}-{}", rec.id, &sha1_hex(f)[..6]);
                    }
                    let cached = self.probe.read(|c| c.get(&probe_key).cloned());
                    match cached {
                        Some(pr) => apply_probe(&mut rec, &pr),
                        None => pending.push((rec.id.clone(), p.clone(), probe_key)),
                    }
                    found.insert(rec.id.clone(), rec);
                }
                for d in subdirs.into_iter().rev() {
                    let mut r = rel.clone();
                    r.push(d.clone());
                    stack.push((dir.join(d), r));
                }
            }
        }

        if !pending.is_empty() && self.have_ffprobe {
            let total = pending.len();
            let done = std::sync::atomic::AtomicUsize::new(0);
            let queue = Mutex::new(pending.into_iter());
            let results = Mutex::new(vec![]);
            std::thread::scope(|s| {
                for _ in 0..6 {
                    s.spawn(|| loop {
                        let next = queue.lock().unwrap().next();
                        let Some((id, path, key)) = next else { break };
                        let r = ffprobe(&path);
                        results.lock().unwrap().push((id, key, r));
                        let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                        if n % 25 == 0 {
                            self.set_progress(&format!("Reading {n}/{total} new files"));
                        }
                    });
                }
            });
            let results = results.into_inner().unwrap();
            self.probe.update(|c| {
                for (id, key, r) in &results {
                    c.insert(key.clone(), r.clone());
                    if let Some(rec) = found.get_mut(id) {
                        apply_probe(rec, r);
                    }
                }
            });
        }

        for (k, d) in descriptions {
            if let Some(f) = data.folders.get_mut(&k) {
                f.desc = Some(d);
            }
        }
        data.videos = found.into_iter().map(|(k, v)| (k, Arc::new(v))).collect();
        data.tidy = self.build_tidy(&data, junk, empty_dirs);
        data.last_scan = now();
        data
    }

    /// "tech (Programming and Linux videos)" lines in info.txt become folder descriptions.
    fn read_descriptions(&self, data: &LibData, ri: usize, root: &Path, tops: &[String]) -> HashMap<String, String> {
        static LINE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^\s*([^()]+?)\s*\((.+)\)\s*$").unwrap());
        use std::sync::LazyLock;
        let mut out = HashMap::new();
        for fname in ["info.txt", "README.txt", "folders.txt"] {
            let Ok(bytes) = std::fs::read(root.join(fname)) else { continue };
            let text = String::from_utf8_lossy(&bytes);
            for line in text.lines() {
                let Some(m) = LINE.captures(line) else { continue };
                let label = norm_name(&m[1]);
                let desc = m[2].trim().to_string();
                let mut best: Option<&String> = None;
                let mut score = 0.0;
                for name in tops {
                    let n = norm_name(name);
                    let s = if n == label { 1.0 } else { similarity(&n, &label) };
                    if s > score {
                        best = Some(name);
                        score = s;
                    }
                }
                if let Some(b) = best {
                    if score >= 0.85 {
                        out.insert(data.folder_key(ri, &[b.clone()]), desc);
                    }
                }
            }
        }
        out
    }

    pub fn load_meta(&self, yt_id: &str) -> Option<Value> {
        let b = std::fs::read(self.meta_dir.join(format!("{yt_id}.json"))).ok()?;
        serde_json::from_slice(&b).ok()
    }

    fn build_record(&self, ri: usize, rel: &[String], folder_key: &str, d: &Path, p: &Path, names: &HashSet<String>) -> Option<(Video, String)> {
        let fname = p.file_name()?.to_string_lossy().into_owned();
        let stem = p.file_stem()?.to_string_lossy().into_owned();
        let md = p.metadata().ok()?;
        let mtime = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs_f64()).unwrap_or(0.0);
        let size = md.len();

        let mut info = Value::Null;
        let mut source = MetaSource::File;
        if names.contains(&format!("{stem}.info.json")) {
            if let Some(v) = std::fs::read(d.join(format!("{stem}.info.json"))).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) {
                info = v;
                source = MetaSource::Info;
            }
        }
        let s = |k: &str| info.get(k).and_then(|v| v.as_str()).map(|s| s.to_string()).filter(|s| !s.is_empty());
        let file_id = ID_RE.captures(&stem).map(|c| c[1].to_string());
        let extractor = s("extractor_key").unwrap_or_else(|| "Youtube".into());
        let mut yt_id = if extractor == "Youtube" && s("id").is_some() { s("id") } else { file_id.clone() };
        if yt_id.as_deref().map(|y| !YT_ID_RE.is_match(y)).unwrap_or(false) {
            yt_id = None;
        }
        if info.is_null() {
            if let Some(y) = &yt_id {
                if let Some(m) = self.load_meta(y) {
                    info = m;
                    source = MetaSource::Fetched;
                }
            }
        }
        let s = |k: &str| info.get(k).and_then(|v| v.as_str()).map(|s| s.to_string()).filter(|s| !s.is_empty());
        let n = |k: &str| info.get(k).and_then(|v| v.as_f64());
        let u = |k: &str| info.get(k).and_then(|v| v.as_u64());

        let thumb = THUMB_EXTS.iter().map(|e| format!("{stem}.{e}")).find(|n| names.contains(n)).map(|n| d.join(n));
        let mut description = s("description");
        if description.is_none() && names.contains(&format!("{stem}.description")) {
            description = std::fs::read(d.join(format!("{stem}.description"))).ok().map(|b| String::from_utf8_lossy(&b).into_owned());
        }

        let lower: Vec<String> = rel.iter().map(|x| x.to_lowercase()).collect();
        let (mut folder_channel, mut folder_playlist) = (None, None);
        for i in 0..lower.len().saturating_sub(1) {
            if CHANNEL_DIRS.contains(&lower[i].as_str()) {
                folder_channel = Some(rel[i + 1].clone());
            }
            if PLAYLIST_DIRS.contains(&lower[i].as_str()) {
                folder_playlist = Some(rel[i + 1].clone());
            }
        }
        let channel = s("channel").or_else(|| s("uploader")).or(folder_channel);
        let channel_id = s("channel_id").or_else(|| s("uploader_id")).or_else(|| channel.as_deref().map(norm_name));

        let mut id = if source == MetaSource::Info { s("id") } else { None }.or(file_id);
        if id.as_deref().map(|i| !SAFE_ID_RE.is_match(i)).unwrap_or(true) {
            id = Some(format!("h{}", &sha1_hex(&format!("{fname}|{size}"))[..11]));
        }
        let webpage_url = s("webpage_url").or_else(|| yt_id.as_ref().map(|y| format!("https://www.youtube.com/watch?v={y}")));
        let mut v = Video {
            id: id.unwrap(),
            title: s("title").unwrap_or_else(|| clean_title(&stem)),
            channel_key: channel.as_ref().map(|_| format!("c_{}", &sha1_hex(channel_id.as_deref().unwrap_or(""))[..10])),
            channel,
            channel_url: s("channel_url").or_else(|| s("uploader_url")),
            upload_date: s("upload_date"),
            added: mtime,
            duration: n("duration"),
            view_count: u("view_count"),
            like_count: u("like_count"),
            description: description.unwrap_or_default(),
            tags: info.get("tags").and_then(|t| t.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default(),
            playlist: s("playlist_title").or(folder_playlist),
            playlist_index: info.get("playlist_index").and_then(|x| x.as_i64()),
            webpage_url,
            width: None,
            height: None,
            vcodec: if source == MetaSource::Info { s("vcodec") } else { None },
            acodec: if source == MetaSource::Info { s("acodec") } else { None },
            size,
            filename: fname.clone(),
            folder: folder_key.to_string(),
            archived: lower.first().map(|x| x == ARCHIVE_DIR).unwrap_or(false),
            meta: source,
            path: p.to_path_buf(),
            root: ri,
            thumb,
            yt_id,
        };
        if source == MetaSource::Info {
            if let Some(h) = u("height") {
                v.height = Some(h);
                v.width = u("width");
            }
        }
        Some((v, format!("{fname}|{size}|{}", mtime as i64)))
    }

    fn build_tidy(&self, data: &LibData, junk: Vec<(PathBuf, usize, String, u64, bool)>, empty_dirs: Vec<String>) -> Tidy {
        let active: Vec<&Arc<Video>> = data.videos.values().filter(|v| !v.archived).collect();
        let leftovers = junk
            .into_iter()
            .filter(|j| !j.4)
            .map(|(p, ri, key, size, _)| TidyFile {
                name: p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                path: p,
                root: ri,
                is_video: false,
                folder: key,
                size,
                video_id: None,
                duration: None,
                height: None,
                has_id: false,
                keep: false,
            })
            .collect();
        let item = |v: &Video, keep: bool| TidyFile {
            path: v.path.clone(),
            root: v.root,
            is_video: true,
            name: v.filename.clone(),
            folder: v.folder.clone(),
            size: v.size,
            video_id: Some(v.id.clone()),
            duration: v.duration,
            height: v.height,
            has_id: v.yt_id.is_some(),
            keep,
        };
        let root_keys: Vec<String> = data.libs.iter().map(|l| l.id.clone()).collect();
        let rank = |v: &Video| {
            (
                v.yt_id.is_some(),
                v.height.unwrap_or(0),
                root_keys.get(v.root).map(|k| *k != v.folder).unwrap_or(false),
                v.size,
            )
        };
        let mut groups = vec![];
        let mut used: HashSet<String> = HashSet::new();
        let mut by_id: BTreeMap<String, Vec<&Arc<Video>>> = BTreeMap::new();
        let mut by_title: BTreeMap<String, Vec<&Arc<Video>>> = BTreeMap::new();
        for v in &active {
            if let Some(y) = &v.yt_id {
                by_id.entry(y.clone()).or_default().push(v);
            }
            by_title.entry(norm_title(&v.title)).or_default().push(v);
        }
        for (reason, table) in [("Same video ID", &by_id), ("Same title", &by_title)] {
            for (k, vs) in table {
                let mut vs: Vec<&Arc<Video>> = vs.iter().filter(|v| !used.contains(&v.id)).cloned().collect();
                if vs.len() < 2 || k.is_empty() {
                    continue;
                }
                let ds: Vec<f64> = vs.iter().filter_map(|v| v.duration).collect();
                if reason == "Same title" && ds.len() == vs.len() {
                    let mx = ds.iter().cloned().fold(f64::MIN, f64::max);
                    let mn = ds.iter().cloned().fold(f64::MAX, f64::min);
                    if mx - mn > 5f64.max(0.02 * mx) {
                        continue; // same title but different lengths: different videos
                    }
                }
                vs.sort_by(|a, b| rank(b).cmp(&rank(a)));
                for v in &vs {
                    used.insert(v.id.clone());
                }
                groups.push(DupGroup {
                    reason,
                    title: vs[0].title.clone(),
                    items: vs.iter().enumerate().map(|(i, v)| item(v, i == 0)).collect(),
                });
            }
        }
        let failed_ids = self.meta_failed.read(|f| f.keys().cloned().collect::<HashSet<_>>());
        let missing: Vec<&Arc<Video>> = data.videos.values().filter(|v| v.yt_id.is_some() && v.meta == MetaSource::File).collect();
        let failed = missing.iter().filter(|v| failed_ids.contains(v.yt_id.as_ref().unwrap())).count();
        Tidy {
            leftovers,
            duplicates: groups,
            empty_folders: empty_dirs.into_iter().filter(|k| !k.is_empty()).collect(),
            meta_missing: missing.len() - failed,
            meta_failed: failed,
            no_id: data.videos.values().filter(|v| v.yt_id.is_none() && v.meta == MetaSource::File).count(),
        }
    }

    // ---- organising ------------------------------------------------------------

    pub fn folder_path(&self, key: &str) -> Option<PathBuf> {
        self.read().folders.get(key).map(|f| f.path.clone())
    }

    /// Move videos (with their .info.json, thumbnail, subtitles…) into a folder. Returns (moved, errors).
    pub fn move_videos(&self, ids: &[String], dest_key: &str) -> (usize, Vec<String>) {
        let (dest, roots, recs) = {
            let d = self.read();
            let Some(dest) = d.folders.get(dest_key).map(|f| f.path.clone()) else {
                return (0, vec!["Destination folder not found".into()]);
            };
            let roots: Vec<PathBuf> = d.libs.iter().map(|l| PathBuf::from(&l.path)).collect();
            let recs: Vec<Option<Arc<Video>>> = ids.iter().map(|i| d.videos.get(i).cloned()).collect();
            (dest, roots, recs)
        };
        if !roots.iter().any(|r| is_within(&dest, r)) {
            return (0, vec!["Destination is outside the libraries".into()]);
        }
        let mut moved = 0;
        let mut errors = vec![];
        for (rec, id) in recs.into_iter().zip(ids) {
            let Some(rec) = rec else {
                errors.push(format!("{id}: not in the library"));
                continue;
            };
            if rec.path.parent() == Some(dest.as_path()) {
                continue;
            }
            match move_files(&sidecars(&rec.path), &dest) {
                Ok(()) => moved += 1,
                Err(e) => errors.push(format!("{}: {e}", rec.filename)),
            }
        }
        (moved, errors)
    }

    pub fn make_folder(&self, parent_key: &str, name: &str) -> Result<String, String> {
        let name = name.trim();
        let parent = self.folder_path(parent_key).ok_or("Parent folder not found")?;
        if name.is_empty() || name == "." || name == ".." || name.contains('/') || name.starts_with('.') || name.contains('\0') {
            return Err("That isn't a valid folder name".into());
        }
        let new = parent.join(name);
        if new.exists() {
            return Err("A folder with that name already exists".into());
        }
        std::fs::create_dir(&new).map_err(|e| e.to_string())?;
        let mut d = self.inner.write().unwrap();
        let key = format!("{parent_key}/{name}");
        let root = d.folders.get(parent_key).map(|f| f.root).unwrap_or(0);
        d.folders.insert(
            key.clone(),
            Folder { key: key.clone(), name: name.into(), parent: Some(parent_key.into()), path: new, root, is_library: false, desc: None },
        );
        drop(d);
        self.generation.fetch_add(1, Ordering::Relaxed);
        Ok(key)
    }

    /// Move files into <library>/archived/<original sub-path>/ — reversible, never deletes.
    pub fn archive(&self, files: &[TidyFile]) -> (usize, Vec<String>) {
        let roots: Vec<PathBuf> = self.read().libs.iter().map(|l| PathBuf::from(&l.path)).collect();
        let mut moved = 0;
        let mut errors = vec![];
        for f in files {
            let Some(root) = roots.get(f.root) else { continue };
            if !f.path.exists() || !is_within(&f.path, root) {
                errors.push(format!("{}: not found", f.name));
                continue;
            }
            let Ok(rel_parent) = f.path.parent().unwrap_or(root).strip_prefix(root).map(|p| p.to_path_buf()) else { continue };
            if rel_parent.components().next().map(|c| c.as_os_str().to_string_lossy().to_lowercase() == ARCHIVE_DIR).unwrap_or(false) {
                continue;
            }
            let dest = root.join(ARCHIVE_DIR).join(rel_parent);
            let list = if f.is_video { sidecars(&f.path) } else { vec![f.path.clone()] };
            match move_files(&list, &dest) {
                Ok(()) => moved += 1,
                Err(e) => errors.push(format!("{}: {e}", f.name)),
            }
        }
        (moved, errors)
    }

    // ---- thumbnails --------------------------------------------------------------

    /// The best thumbnail file for a video, generating one with ffmpeg if needed (slow: call off the UI thread).
    pub fn thumbnail_path(&self, v: &Video) -> Option<PathBuf> {
        if let Some(t) = &v.thumb {
            if t.exists() {
                return Some(t.clone());
            }
        }
        if let Some(y) = &v.yt_id {
            for e in THUMB_EXTS {
                let p = self.meta_dir.join(format!("{y}.{e}"));
                if p.exists() {
                    return Some(p);
                }
            }
        }
        let cached = self.thumb_cache.join(format!("{}.jpg", v.id));
        if cached.exists() {
            return Some(cached);
        }
        if !self.have_ffmpeg {
            return None;
        }
        let at = (v.duration.unwrap_or(10.0) * 0.15).max(1.0);
        let tmp = self.thumb_cache.join(format!("{}.{:?}.tmp.jpg", v.id, std::thread::current().id()).replace(['(', ')'], ""));
        let ok = Command::new("ffmpeg")
            .args(["-y", "-v", "error", "-ss", &format!("{at:.2}"), "-i"])
            .arg(&v.path)
            .args(["-frames:v", "1", "-vf", "scale=480:-2", "-q:v", "4"])
            .arg(&tmp)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok && tmp.metadata().map(|m| m.len() > 0).unwrap_or(false) && std::fs::rename(&tmp, &cached).is_ok() {
            return Some(cached);
        }
        let _ = std::fs::remove_file(&tmp);
        None
    }
}

fn apply_probe(rec: &mut Video, pr: &Value) {
    let (d, v, a, w, h) = if let Some(x) = pr.as_f64() {
        (Some(x), None, None, None, None) // old cache format: duration only
    } else {
        (
            pr.get("d").and_then(|x| x.as_f64()),
            pr.get("v").and_then(|x| x.as_str()).map(String::from),
            pr.get("a").and_then(|x| x.as_str()).map(String::from),
            pr.get("w").and_then(|x| x.as_u64()),
            pr.get("h").and_then(|x| x.as_u64()),
        )
    };
    if let Some(d) = d.filter(|d| *d > 0.0) {
        rec.duration = Some(d); // the file's real length beats what the website reported
    }
    if v.is_some() {
        rec.vcodec = v;
    }
    if a.is_some() {
        rec.acodec = a;
    }
    if let Some(h) = h {
        rec.height = Some(h);
        rec.width = w;
    }
}

fn ffprobe(path: &Path) -> Value {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-print_format", "json", "-show_entries", "format=duration:stream=codec_type,codec_name,width,height"])
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    let Ok(out) = out else { return Value::Object(Default::default()) };
    let j: Value = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
    let mut r = serde_json::Map::new();
    if let Some(d) = j.pointer("/format/duration").and_then(|d| d.as_str()).and_then(|d| d.parse::<f64>().ok()) {
        r.insert("d".into(), d.into());
    }
    for s in j.get("streams").and_then(|s| s.as_array()).into_iter().flatten() {
        let ct = s.get("codec_type").and_then(|x| x.as_str()).unwrap_or("");
        let cn = s.get("codec_name").cloned().unwrap_or(Value::Null);
        if ct == "video" && !r.contains_key("v") && !matches!(cn.as_str(), Some("mjpeg") | Some("png")) {
            r.insert("v".into(), cn);
            r.insert("w".into(), s.get("width").cloned().unwrap_or(Value::Null));
            r.insert("h".into(), s.get("height").cloned().unwrap_or(Value::Null));
        } else if ct == "audio" && !r.contains_key("a") {
            r.insert("a".into(), cn);
        }
    }
    Value::Object(r)
}

/// The video plus every file next to it named "<stem>.<something>".
pub fn sidecars(video: &Path) -> Vec<PathBuf> {
    let mut out = vec![video.to_path_buf()];
    let (Some(parent), Some(stem), Some(name)) = (video.parent(), video.file_stem(), video.file_name()) else { return out };
    let prefix = format!("{}.", stem.to_string_lossy());
    if let Ok(rd) = std::fs::read_dir(parent) {
        for e in rd.flatten() {
            let n = e.file_name();
            let ns = n.to_string_lossy();
            if n != name && ns.starts_with(&prefix) && !JUNK_RE.is_match(&ns) {
                out.push(e.path());
            }
        }
    }
    out
}

fn move_files(files: &[PathBuf], dest_dir: &Path) -> Result<(), String> {
    for f in files {
        if let Some(n) = f.file_name() {
            if dest_dir.join(n).exists() {
                return Err(format!("'{}' already exists in the destination", n.to_string_lossy()));
            }
        }
    }
    std::fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;
    let mut errs = vec![];
    for f in files {
        if let Some(n) = f.file_name() {
            if let Err(e) = move_file(f, &dest_dir.join(n)) {
                errs.push(format!("{}: {e}", n.to_string_lossy()));
            }
        }
    }
    if errs.is_empty() { Ok(()) } else { Err(errs.join("; ")) }
}
