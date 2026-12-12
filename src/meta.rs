//! One-time metadata fetch (title, channel, description, thumbnail) for videos that only have a filename.
//! Needs internet + yt-dlp. Stored in <data>/meta/.

use crate::library::{Library, MetaSource};
use crate::util::which;
use regex::Regex;
use serde_json::Value;
use std::collections::BTreeSet;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

const META_KEYS: &[&str] = &[
    "id", "title", "channel", "channel_id", "channel_url", "uploader", "uploader_id", "uploader_url", "upload_date",
    "duration", "view_count", "like_count", "description", "tags", "categories", "chapters", "webpage_url",
    "channel_follower_count",
];

#[derive(Clone, Default, Debug)]
pub struct FetchState {
    pub running: bool,
    pub done: usize,
    pub total: usize,
    pub ok: usize,
    pub failed: usize,
    pub error: Option<String>,
}

pub struct MetaFetcher {
    pub state: Mutex<FetchState>,
    stop: AtomicBool,
}

impl MetaFetcher {
    pub fn new() -> Arc<Self> {
        Arc::new(MetaFetcher { state: Mutex::new(FetchState::default()), stop: AtomicBool::new(false) })
    }

    pub fn state(&self) -> FetchState {
        self.state.lock().unwrap().clone()
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    pub fn start(self: &Arc<Self>, lib: Arc<Library>, retry_failed: bool) -> Result<(), String> {
        let mut st = self.state.lock().unwrap();
        if st.running {
            return Err("Already running".into());
        }
        let Some(exe) = which("yt-dlp") else {
            st.error = Some("yt-dlp is not installed".into());
            return Err("yt-dlp is not installed".into());
        };
        if retry_failed {
            lib.meta_failed.update(|f| f.clear());
        }
        let failed = lib.meta_failed.read(|f| f.clone());
        let ids: Vec<String> = lib
            .read()
            .videos
            .values()
            .filter(|v| v.meta == MetaSource::File)
            .filter_map(|v| v.yt_id.clone())
            .filter(|y| !failed.contains_key(y))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        *st = FetchState { running: true, total: ids.len(), ..Default::default() };
        self.stop.store(false, Ordering::SeqCst);
        drop(st);
        let me = self.clone();
        std::thread::spawn(move || me.run(lib, exe, ids));
        Ok(())
    }

    fn run(&self, lib: Arc<Library>, exe: std::path::PathBuf, ids: Vec<String>) {
        for (bi, batch) in ids.chunks(10).enumerate() {
            if self.stop.load(Ordering::SeqCst) {
                self.state.lock().unwrap().error = Some("Stopped — press Fetch again to continue where it left off".into());
                break;
            }
            let (ok, perm, transient) = fetch_batch(&lib, &exe, batch);
            {
                let mut st = self.state.lock().unwrap();
                st.ok += ok;
                st.failed += perm;
                st.done += batch.len();
            }
            lib.generation.fetch_add(1, Ordering::Relaxed);
            if ok == 0 {
                if let Some(t) = transient {
                    self.state.lock().unwrap().error = Some(t);
                    break;
                }
            }
            if bi % 5 == 4 {
                lib.scan();
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        lib.scan();
        self.state.lock().unwrap().running = false;
        lib.generation.fetch_add(1, Ordering::Relaxed);
    }
}

fn fetch_batch(lib: &Library, exe: &std::path::Path, batch: &[String]) -> (usize, usize, Option<String>) {
    static ITEM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[youtube\] ([A-Za-z0-9_-]{11}): (.*)").unwrap());
    static PERMANENT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)unavailable|private video|been removed|terminated|copyright|members|confirm your age|does not exist").unwrap()
    });
    let out = Command::new(exe)
        .args(["--skip-download", "--dump-json", "--no-warnings", "--ignore-errors", "--no-playlist", "--"])
        .args(batch)
        .env("PATH", crate::util::child_path())
        .stdin(Stdio::null())
        .output();
    let out = match out {
        Ok(o) => o,
        Err(e) => return (0, 0, Some(format!("yt-dlp failed to run: {e}"))),
    };
    let mut got = BTreeSet::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let Ok(info) = serde_json::from_str::<Value>(line) else { continue };
        let Some(yid) = info.get("id").and_then(|v| v.as_str()).map(String::from) else { continue };
        if !batch.contains(&yid) {
            continue;
        }
        let mut slim = serde_json::Map::new();
        for k in META_KEYS {
            if let Some(v) = info.get(*k).filter(|v| !v.is_null()) {
                slim.insert((*k).into(), v.clone());
            }
        }
        let _ = std::fs::write(lib.meta_dir.join(format!("{yid}.json")), serde_json::to_vec(&Value::Object(slim)).unwrap_or_default());
        fetch_thumb(lib, &yid, &info);
        got.insert(yid);
    }
    let mut perm = 0;
    let mut transient = None;
    for line in String::from_utf8_lossy(&out.stderr).lines() {
        if let Some(m) = ITEM.captures(line) {
            if got.contains(&m[1]) {
                continue;
            }
            let msg: String = m[2].chars().take(200).collect();
            if PERMANENT.is_match(&msg) && !msg.contains("not a bot") {
                lib.meta_failed.update(|f| {
                    f.insert(m[1].to_string(), msg.clone());
                });
                perm += 1;
            } else {
                transient = Some(msg);
            }
        } else if line.contains("ERROR") {
            transient = Some(line.chars().take(200).collect());
        }
    }
    (got.len(), perm, transient)
}

fn fetch_thumb(lib: &Library, yid: &str, info: &Value) {
    let first = info.get("thumbnail").and_then(|v| v.as_str()).map(String::from);
    for url in first.into_iter().chain([format!("https://i.ytimg.com/vi/{yid}/hqdefault.jpg")]) {
        if let Ok(r) = crate::http::get(&url, 20) {
            let path = url.split('?').next().unwrap_or("");
            let ext = path.rsplit('.').next().unwrap_or("jpg").to_lowercase();
            let ext = if crate::library::THUMB_EXTS.contains(&ext.as_str()) { ext } else { "jpg".into() };
            let _ = std::fs::write(lib.meta_dir.join(format!("{yid}.{ext}")), r.body);
            return;
        }
    }
}
