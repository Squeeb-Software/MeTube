//! Download queue around yt-dlp: one job at a time, progress, plain-words errors and smart retries.
//!
//! yt-dlp breaks often (YouTube changes things weekly), so every failure is
//!   1. classified (bot check, outdated yt-dlp, rate limit, network, disk, ...),
//!   2. retried automatically when that can help, with a different strategy
//!      (skip subtitles, simpler format, pull the JS challenge solver, wait),
//!   3. shown with the raw log so nothing is hidden.

use crate::library::Library;
use crate::store::JsonStore;
use crate::util::*;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex};

pub const BROWSERS: &[&str] = &["firefox", "chrome", "chromium", "brave", "edge", "opera", "vivaldi", "librewolf"];
pub const QUALITIES: &[(&str, &str, &str)] = &[
    ("best", "Best available", "bv*+ba/b"),
    ("2160", "4K (2160p)", "bv*[height<=2160]+ba/b[height<=2160]/b"),
    ("1080", "1080p", "bv*[height<=1080]+ba/b[height<=1080]/b"),
    ("720", "720p", "bv*[height<=720]+ba/b[height<=720]/b"),
    ("480", "480p (small files)", "bv*[height<=480]+ba/b[height<=480]/b"),
];
const MAX_AUTO_RETRIES: u32 = 3;
const LOG_LINES: usize = 400;

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct DlError {
    pub code: String,
    pub title: String,
    #[serde(default)]
    pub hint: String,
    #[serde(default)]
    pub retryable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct ItemError {
    pub id: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub permanent: bool,
}

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct Job {
    pub id: String,
    pub url: String,
    pub mode: String,
    pub folder: String,
    pub subfolder: bool,
    pub quality: String,
    pub subs: bool,
    pub sidecars: bool,
    pub cookies: Option<String>,
    pub status: String,
    pub created: f64,
    pub title: Option<String>,
    pub current: Option<String>,
    pub percent: f64,
    pub speed: Option<String>,
    pub eta: Option<String>,
    pub item: Option<u32>,
    pub items: Option<u32>,
    pub attempt: u32,
    pub strategy: Vec<String>,
    pub files: Vec<String>,
    pub item_errors: Vec<ItemError>,
    pub error: Option<DlError>,
    pub warning: Option<String>,
    pub log: Vec<String>,
    pub started: Option<f64>,
    pub ended: Option<f64>,
    pub wait_until: Option<f64>,
}

impl Job {
    pub fn is_active(&self) -> bool {
        matches!(self.status.as_str(), "running" | "queued" | "waiting")
    }
    fn log(&mut self, line: impl Into<String>) {
        self.log.push(line.into());
        if self.log.len() > LOG_LINES {
            let n = self.log.len() - LOG_LINES;
            self.log.drain(..n);
        }
    }
}

#[derive(Serialize, Deserialize, Default)]
pub struct JobsFile {
    #[serde(default)]
    pub jobs: Vec<Job>,
}

pub struct NewJob {
    pub url: String,
    pub mode: String, // video | playlist | channel
    pub folder: String,
    pub subfolder: bool,
    pub quality: String,
    pub subs: bool,
    pub sidecars: bool,
    pub cookies: Option<String>,
}

// ---- understanding yt-dlp's errors -----------------------------------------------------

struct Rule {
    re: Regex,
    code: &'static str,
    title: &'static str,
    hint: &'static str,
    retry: bool,
}

static RULES: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    let r = |p: &str, code, title, hint, retry| Rule { re: Regex::new(&format!("(?i){p}")).unwrap(), code, title, hint, retry };
    vec![
        r(r"not a bot|confirm you.re not|sign in to confirm", "bot_check", "YouTube wants to check you're not a bot",
          "YouTube is blocking anonymous downloads from your connection for now. Pick your browser under “If downloads fail” so yt-dlp can use your YouTube login cookies, wait a while, or update yt-dlp.", true),
        r(r"confirm your age|age.restricted|inappropriate for some users", "age", "This video is age-restricted",
          "Age-restricted videos need a signed-in account. Pick your browser under “If downloads fail” (you must be logged in to YouTube there) and retry.", false),
        r(r"subtitles?.*(HTTP Error|429|Unable|failed)|Unable to download .*subtitles?", "subs", "Downloading subtitles failed",
          "MeTube retries without subtitles.", true),
        r(r"HTTP Error 429|Too Many Requests", "rate_limit", "YouTube is rate-limiting you (too many requests)",
          "MeTube will wait and try again. If it keeps happening, wait an hour or use browser cookies.", true),
        r(r"nsig extraction failed|Signature extraction failed|n challenge solving failed|Unable to extract|Some formats may be missing|jsc|challenge", "outdated",
          "yt-dlp couldn't decode YouTube's page",
          "This almost always means yt-dlp is out of date — YouTube changed something. Click “Update yt-dlp”, then Retry.", true),
        r(r"HTTP Error 403|Forbidden", "forbidden", "YouTube refused the download (HTTP 403)",
          "Often temporary. MeTube retries automatically; if it keeps failing, update yt-dlp or use browser cookies.", true),
        r(r"Requested format is not available|No video formats found", "format", "The chosen quality isn't available",
          "MeTube retries with whatever format is available.", true),
        r(r"Private video|Video unavailable|This video is unavailable|has been removed|account .* terminated|no longer available|copyright|not available in your country|blocked it in your country", "unavailable",
          "The video is unavailable", "It's private, deleted, blocked in your country or taken down. Nothing to retry.", false),
        r(r"members.only|Join this channel", "members", "Members-only video",
          "Only channel members can watch this. Browser cookies from a member account would be needed.", false),
        r(r"Premieres in|This live event will begin|is upcoming|live event", "live", "This is a live stream or premiere that hasn't finished",
          "Try again after the stream or premiere has ended.", false),
        r(r"Unsupported URL|is not a valid URL|no suitable extractor", "bad_url", "That link isn't something yt-dlp can download",
          "Check the link — copy it from the browser's address bar or the Share button.", false),
        r(r"No space left on device", "disk_full", "The drive is full",
          "Free up space on the library drive (Tidy up can find duplicates), then Retry.", false),
        r(r"Permission denied|Read-only file system", "permission", "Can't write to that folder",
          "The folder isn't writable — is the drive mounted read-only?", false),
        r(r"ffmpeg|ffprobe|Postprocessing|Conversion failed", "ffmpeg", "Combining video and audio (ffmpeg) failed",
          "MeTube retries with a single-file format that doesn't need merging.", true),
        r(r"HTTP Error (404|410|400|401)|Not Found", "not_found", "That page doesn't exist (the link is broken or was removed)",
          "Check the link. Retrying won't help.", false),
        r(r"getaddrinfo|Name or service not known|Temporary failure in name resolution|Network is unreachable|timed out|Connection reset|Connection refused|Unable to download webpage|IncompleteRead|Remote end closed|SSL", "network",
          "Network problem", "Check your internet connection. MeTube retries automatically.", true),
        r(r"could not find .* cookies|failed to decrypt|cookie", "cookies", "Couldn't read cookies from that browser",
          "Make sure the browser is installed and you've opened YouTube in it. Close the browser and retry, or pick a different browser (or none).", false),
    ]
});

/// "Sign in to confirm your age" is the age rule, not a bot check.
fn bot_check_applies(text: &str) -> bool {
    let t = text.to_lowercase();
    if t.contains("not a bot") || Regex::new(r"confirm you.re not").unwrap().is_match(&t) {
        return true;
    }
    t.match_indices("sign in to confirm").any(|(i, m)| !t[i + m.len()..].starts_with(" your age"))
}

pub fn classify(text: &str) -> DlError {
    for r in RULES.iter() {
        if r.re.is_match(text) && (r.code != "bot_check" || bot_check_applies(text)) {
            return DlError { code: r.code.into(), title: r.title.into(), hint: r.hint.into(), retryable: r.retry, detail: None };
        }
    }
    DlError {
        code: "unknown".into(),
        title: "yt-dlp failed".into(),
        hint: "See the log for details. Updating yt-dlp fixes most problems.".into(),
        retryable: true,
        detail: None,
    }
}

// ---- yt-dlp itself -----------------------------------------------------------------------

pub fn find_ytdlp() -> Option<PathBuf> {
    which("yt-dlp")
}

fn js_runtime_args() -> Vec<String> {
    for name in ["deno", "node", "bun"] {
        if let Some(p) = which(name) {
            return vec!["--js-runtimes".into(), format!("{name}:{}", p.display())];
        }
    }
    vec![]
}

#[derive(Clone, Debug, Default)]
pub struct YtdlpInfo {
    pub installed: bool,
    pub path: Option<PathBuf>,
    pub version: Option<String>,
    pub age_days: Option<i64>,
    pub update_method: String,
}

pub fn ytdlp_info() -> YtdlpInfo {
    let Some(exe) = find_ytdlp() else { return YtdlpInfo::default() };
    let version = Command::new(&exe)
        .arg("--version")
        .env("PATH", child_path())
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty());
    let real = std::fs::canonicalize(&exe).unwrap_or(exe.clone()).to_string_lossy().into_owned();
    let method = if real.contains("/pipx/") && which("pipx").is_some() {
        "pipx"
    } else if real.contains("site-packages") || real.contains("/venvs/") {
        "pip"
    } else if real.starts_with("/usr/bin") {
        "apt"
    } else {
        "self"
    };
    let age_days = version.as_deref().and_then(|v| {
        let p: Vec<&str> = v.split('.').collect();
        let d = chrono::NaiveDate::from_ymd_opt(p.first()?.parse().ok()?, p.get(1)?.parse().ok()?, p.get(2)?.parse().ok()?)?;
        Some((chrono::Local::now().date_naive() - d).num_days())
    });
    YtdlpInfo { installed: true, path: Some(exe), version, age_days, update_method: method.into() }
}

/// Returns (ok, output to show).
pub fn update_ytdlp() -> (bool, String) {
    let info = ytdlp_info();
    if !info.installed {
        return (false, "yt-dlp is not installed. Install it with:  pipx install \"yt-dlp[default]\"".into());
    }
    let cmd: Vec<String> = match info.update_method.as_str() {
        "pipx" => vec!["pipx".into(), "upgrade".into(), "yt-dlp".into()],
        "pip" => {
            return (false, "yt-dlp was installed with pip. Update it in a terminal with:\n  python3 -m pip install -U \"yt-dlp[default]\"\n(or switch to pipx:  pipx install \"yt-dlp[default]\")".into())
        }
        "apt" => {
            return (false, "yt-dlp came from Debian's package, which is usually too old for YouTube. Install the current one with:\n  sudo apt install pipx && pipx install \"yt-dlp[default]\"".into())
        }
        _ => vec![info.path.unwrap().to_string_lossy().into_owned(), "-U".into()],
    };
    let out = Command::new(&cmd[0]).args(&cmd[1..]).env("PATH", child_path()).output();
    let (ok, text) = match out {
        Ok(o) => (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))),
        Err(e) => (false, e.to_string()),
    };
    let after = ytdlp_info().version.unwrap_or_default();
    (ok, format!("$ {}\n{}\n\nVersion now: {after}", cmd.join(" "), text.trim()))
}

// ---- links ------------------------------------------------------------------------------

/// "video", "playlist", "channel", or "video_in_playlist" (a watch link that also has &list=).
pub fn detect_kind(u: &str) -> &'static str {
    let Ok(p) = url::Url::parse(u.trim()) else { return "video" };
    let host = p.host_str().unwrap_or("").to_lowercase();
    let list = p.query_pairs().find(|(k, _)| k == "list").map(|(_, v)| v.into_owned());
    let has_v = p.query_pairs().any(|(k, _)| k == "v");
    if host.contains("youtube.com") || host.contains("youtu.be") {
        static CH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^/(@[^/]+|channel/|c/|user/)").unwrap());
        if p.path().starts_with("/playlist") && list.is_some() {
            return "playlist";
        }
        if CH.is_match(p.path()) {
            return "channel";
        }
        if let Some(l) = list {
            if has_v || host.contains("youtu.be") {
                // Radio/mix lists (RD...) are endless auto-generated queues: treat as a single video.
                return if l.starts_with("RD") { "video" } else { "video_in_playlist" };
            }
        }
    }
    "video"
}

pub fn valid_url(u: &str) -> bool {
    url::Url::parse(u).map(|p| matches!(p.scheme(), "http" | "https") && p.host_str().is_some()).unwrap_or(false) && !u.starts_with('-')
}

// ---- the queue -----------------------------------------------------------------------------

pub struct Downloads {
    lib: Arc<Library>,
    pub store: JsonStore<JobsFile>,
    child_pid: Mutex<Option<u32>>,
    cancel_ids: Mutex<HashSet<String>>,
    wake: (Mutex<bool>, Condvar),
    tmp_dir: PathBuf,
    pub generation: AtomicU64,
}

impl Downloads {
    pub fn new(data_dir: &Path, lib: Arc<Library>) -> Arc<Downloads> {
        let tmp_dir = data_dir.join("dl_tmp");
        let _ = std::fs::create_dir_all(&tmp_dir);
        let d = Arc::new(Downloads {
            lib,
            store: JsonStore::load(data_dir.join("downloads.json")),
            child_pid: Mutex::new(None),
            cancel_ids: Mutex::new(HashSet::new()),
            wake: (Mutex::new(false), Condvar::new()),
            tmp_dir,
            generation: AtomicU64::new(0),
        });
        // Anything that was running when MeTube closed is "interrupted", not lost.
        d.store.update(|s| {
            for j in s.jobs.iter_mut().filter(|j| j.is_active()) {
                j.status = "interrupted".into();
                j.error = Some(DlError {
                    code: "interrupted".into(),
                    title: "MeTube was closed during this download".into(),
                    hint: "Press Retry — yt-dlp continues partial files where it left off.".into(),
                    retryable: true,
                    detail: None,
                });
            }
        });
        let me = d.clone();
        std::thread::spawn(move || me.worker());
        d
    }

    fn bump(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
    }

    fn notify(&self) {
        *self.wake.0.lock().unwrap() = true;
        self.wake.1.notify_all();
    }

    pub fn jobs(&self) -> Vec<Job> {
        self.store.read(|s| s.jobs.clone())
    }

    pub fn active_count(&self) -> (usize, Option<f64>) {
        self.store.read(|s| {
            let active = s.jobs.iter().filter(|j| j.is_active()).count();
            let pct = s.jobs.iter().find(|j| j.status == "running").map(|j| j.percent);
            (active, pct)
        })
    }

    fn with_job<R>(&self, id: &str, f: impl FnOnce(&mut Job) -> R) -> Option<R> {
        let mut g = self.store.lock();
        g.jobs.iter_mut().find(|j| j.id == id).map(f)
    }

    fn save(&self) {
        {
            let mut g = self.store.lock();
            let n = g.jobs.len();
            if n > 60 {
                // keep a short history, but never drop active jobs
                let mut drop = n - 60;
                g.jobs.retain(|j| {
                    if drop > 0 && !j.is_active() {
                        drop -= 1;
                        false
                    } else {
                        true
                    }
                });
            }
        }
        self.store.save();
        self.bump();
    }

    pub fn add(&self, n: NewJob) -> Result<Job, String> {
        let url = n.url.trim().to_string();
        if !valid_url(&url) {
            return Err("That doesn't look like a link. Paste a full URL starting with https://".into());
        }
        let mode = if n.mode == "video_in_playlist" { "video".to_string() } else { n.mode.clone() };
        if !matches!(mode.as_str(), "video" | "playlist" | "channel") {
            return Err("Unknown download type".into());
        }
        let dest = self.lib.folder_path(&n.folder).ok_or("Pick a folder to save into")?;
        if !dest.is_dir() {
            return Err(format!("The folder {} doesn't exist (drive unplugged?)", dest.display()));
        }
        let quality = if QUALITIES.iter().any(|q| q.0 == n.quality) { n.quality } else { "best".into() };
        let job = Job {
            id: format!("{:x}", (now() * 1000.0) as u64),
            url,
            mode,
            folder: n.folder,
            subfolder: n.subfolder,
            quality,
            subs: n.subs,
            sidecars: n.sidecars,
            cookies: n.cookies.filter(|c| BROWSERS.contains(&c.as_str())),
            status: "queued".into(),
            created: now(),
            ..Default::default()
        };
        self.store.lock().jobs.push(job.clone());
        self.save();
        self.notify();
        Ok(job)
    }

    pub fn retry(&self, id: &str, only_failed: bool) -> Result<(), String> {
        let Some(j) = self.with_job(id, |j| j.clone()) else { return Err("Job not found".into()) };
        if j.is_active() {
            return Err("It's already running".into());
        }
        if only_failed && !j.item_errors.is_empty() {
            let folder = self.folder_of(&j);
            let ids: Vec<String> = j.item_errors.iter().filter(|e| !e.permanent).map(|e| e.id.clone()).collect();
            if ids.is_empty() {
                return Err("None of the failed items can be retried".into());
            }
            for i in ids {
                self.add(NewJob {
                    url: format!("https://www.youtube.com/watch?v={i}"),
                    mode: "video".into(),
                    folder: folder.clone(),
                    subfolder: false,
                    quality: j.quality.clone(),
                    subs: j.subs,
                    sidecars: j.sidecars,
                    cookies: j.cookies.clone(),
                })?;
            }
            return Ok(());
        }
        self.with_job(id, |j| {
            j.status = "queued".into();
            j.error = None;
            j.attempt = 0;
            j.strategy.clear();
            j.percent = 0.0;
            j.item_errors.clear();
        });
        self.save();
        self.notify();
        Ok(())
    }

    /// For a playlist job, the sub-folder it created (so retried items land next to the others).
    pub fn folder_of(&self, j: &Job) -> String {
        if let Some(first) = j.files.first() {
            let parent = Path::new(first).parent().map(|p| p.to_path_buf());
            let d = self.lib.read();
            if let Some(f) = d.folders.values().find(|f| Some(&f.path) == parent.as_ref()) {
                return f.key.clone();
            }
        }
        j.folder.clone()
    }

    pub fn cancel(&self, id: &str) {
        let status = self.with_job(id, |j| j.status.clone()).unwrap_or_default();
        match status.as_str() {
            "queued" | "waiting" => {
                self.with_job(id, |j| {
                    j.status = "cancelled".into();
                    j.ended = Some(now());
                });
            }
            "running" => {
                self.cancel_ids.lock().unwrap().insert(id.to_string());
                if let Some(pid) = *self.child_pid.lock().unwrap() {
                    unsafe {
                        libc::kill(-(pid as i32), libc::SIGTERM);
                    }
                }
            }
            _ => {}
        }
        self.save();
        self.notify();
    }

    pub fn remove(&self, id: &str) {
        self.store.lock().jobs.retain(|j| j.id != id || j.status == "running");
        self.save();
    }

    pub fn clear_finished(&self) {
        self.store.lock().jobs.retain(|j| j.is_active() || matches!(j.status.as_str(), "failed" | "interrupted"));
        self.save();
    }

    // ---- running ----

    fn next_job(&self) -> Option<String> {
        let mut g = self.store.lock();
        let t = now();
        let j = g.jobs.iter_mut().find(|j| j.status == "queued" || (j.status == "waiting" && j.wait_until.unwrap_or(0.0) <= t))?;
        j.status = "running".into();
        Some(j.id.clone())
    }

    fn worker(self: Arc<Self>) {
        loop {
            let Some(id) = self.next_job() else {
                let g = self.wake.0.lock().unwrap();
                let (mut g, _) = self.wake.1.wait_timeout(g, std::time::Duration::from_secs(5)).unwrap();
                *g = false;
                continue;
            };
            self.bump();
            self.run(&id);
            self.save();
            let st = self.with_job(&id, |j| j.status.clone()).unwrap_or_default();
            if st == "done" || st == "partial" {
                self.lib.scan();
                self.bump();
            }
        }
    }

    fn command(&self, j: &mut Job, exe: &Path, outfile: &Path) -> Vec<String> {
        let dest = self.lib.folder_path(&j.folder).unwrap_or_default();
        let sub = if j.subfolder {
            match j.mode.as_str() {
                "playlist" => "%(playlist_title)s/",
                "channel" => "%(channel)s/",
                _ => "",
            }
        } else {
            ""
        };
        let fmt = if j.strategy.iter().any(|s| s == "simple_format") {
            "b".to_string()
        } else {
            QUALITIES.iter().find(|q| q.0 == j.quality).map(|q| q.2).unwrap_or("bv*+ba/b").to_string()
        };
        let mut c: Vec<String> = vec![
            exe.to_string_lossy().into_owned(),
            "--newline".into(), "--no-colors".into(), "--continue".into(), "--no-overwrites".into(), "--ignore-errors".into(),
            "--retries".into(), "10".into(), "--fragment-retries".into(), "10".into(), "--extractor-retries".into(), "3".into(),
            "--retry-sleep".into(), "http:exp=1:30".into(), "--retry-sleep".into(), "fragment:exp=1:20".into(),
            "--socket-timeout".into(), "30".into(),
            "-f".into(), fmt,
            "-P".into(), dest.to_string_lossy().into_owned(),
            "-o".into(), format!("{sub}%(title)s [%(id)s].%(ext)s"),
            "--progress-template".into(),
            "download:[ts] %(progress._percent_str)s|%(progress._speed_str)s|%(progress._eta_str)s|%(info.title)s".into(),
            "--print-to-file".into(), "after_move:filepath".into(), outfile.to_string_lossy().into_owned(),
        ];
        c.extend(js_runtime_args());
        if j.strategy.iter().any(|s| s == "remote_ejs") {
            c.extend(["--remote-components".into(), "ejs:github".into()]);
        }
        c.push(if j.mode == "video" { "--no-playlist" } else { "--yes-playlist" }.into());
        if j.sidecars {
            c.extend(["--write-info-json", "--write-thumbnail", "--convert-thumbnails", "jpg"].map(String::from));
        }
        if j.subs && !j.strategy.iter().any(|s| s == "no_subs") {
            c.extend(["--write-subs", "--write-auto-subs", "--sub-langs", "en,en-orig,en-US,en-GB", "--convert-subs", "vtt"].map(String::from));
        }
        if let Some(b) = &j.cookies {
            c.extend(["--cookies-from-browser".into(), b.clone()]);
        }
        if j.mode == "channel" {
            let u = j.url.trim_end_matches('/');
            if !(u.ends_with("/videos") || u.ends_with("/shorts") || u.ends_with("/streams")) {
                j.url = format!("{u}/videos"); // just the uploads, not the channel's other tabs
            }
        }
        c.extend(["--".into(), j.url.clone()]);
        c
    }

    fn run(&self, id: &str) {
        static ITEMS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"Downloading (?:item|video) (\d+) of (\d+)").unwrap());
        static PLAYLIST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"Downloading playlist: (.+)$").unwrap());
        static ITEM_ERR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^ERROR: \[[\w:]+\] ([\w-]+): (.*)$").unwrap());

        let Some(exe) = find_ytdlp() else {
            self.with_job(id, |j| {
                j.status = "failed".into();
                j.ended = Some(now());
                j.error = Some(DlError {
                    code: "missing".into(),
                    title: "yt-dlp isn't installed".into(),
                    hint: "Install it in a terminal with:  pipx install \"yt-dlp[default]\"".into(),
                    retryable: false,
                    detail: None,
                });
            });
            return;
        };
        let outfile = self.tmp_dir.join(format!("{id}.files"));
        let _ = std::fs::remove_file(&outfile);
        let have_ffmpeg = which("ffmpeg").is_some();
        let cmd = self
            .with_job(id, |j| {
                if !have_ffmpeg && !j.strategy.iter().any(|s| s == "simple_format") {
                    j.strategy.push("simple_format".into()); // can't merge video+audio without ffmpeg
                }
                j.attempt += 1;
                j.started.get_or_insert(now());
                j.percent = 0.0;
                j.speed = None;
                j.eta = None;
                j.error = None;
                let c = self.command(j, &exe, &outfile);
                let shown: Vec<String> = c.iter().map(|a| if a.contains(' ') { format!("'{a}'") } else { a.clone() }).collect();
                j.log(format!("── attempt {}: {}", j.attempt, shown.join(" ")));
                c
            })
            .unwrap_or_default();
        self.save();

        let child = Command::new(&cmd[0])
            .args(&cmd[1..])
            .env("PATH", child_path())
            .env("PYTHONUNBUFFERED", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn();
        let mut child = match child {
            Ok(c) => c,
            Err(e) => {
                self.with_job(id, |j| {
                    j.status = "failed".into();
                    j.ended = Some(now());
                    let mut err = classify(&e.to_string());
                    err.detail = Some(e.to_string());
                    j.error = Some(err);
                });
                return;
            }
        };
        *self.child_pid.lock().unwrap() = Some(child.id());
        // stderr and stdout merged through a channel
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        let out = child.stdout.take().unwrap();
        let err = child.stderr.take().unwrap();
        let tx2 = tx.clone();
        std::thread::spawn(move || {
            for l in BufReader::new(out).lines().map_while(Result::ok) {
                let _ = tx.send(l);
            }
        });
        std::thread::spawn(move || {
            for l in BufReader::new(err).lines().map_while(Result::ok) {
                let _ = tx2.send(l);
            }
        });
        let mut errors: Vec<String> = vec![];
        let mut last_save = std::time::Instant::now();
        for line in rx {
            self.with_job(id, |j| {
                if let Some(rest) = line.strip_prefix("[ts] ") {
                    let mut p = rest.splitn(4, '|');
                    let (pct, speed, eta, title) = (p.next().unwrap_or(""), p.next().unwrap_or(""), p.next().unwrap_or(""), p.next().unwrap_or(""));
                    if let Ok(v) = pct.trim().trim_end_matches('%').parse::<f64>() {
                        j.percent = v;
                    }
                    let clean = |s: &str| if s.contains("NA") || s.contains("Unknown") || s.trim().is_empty() { None } else { Some(s.trim().to_string()) };
                    j.speed = clean(speed);
                    j.eta = clean(eta);
                    if !title.is_empty() && title != "NA" {
                        j.current = Some(title.to_string());
                        if j.mode == "video" {
                            j.title = Some(title.to_string());
                        }
                    }
                } else {
                    j.log(line.clone());
                    if let Some(m) = ITEMS.captures(&line) {
                        j.item = m[1].parse().ok();
                        j.items = m[2].parse().ok();
                    }
                    if let Some(m) = PLAYLIST.captures(&line) {
                        if j.mode != "video" {
                            j.title = Some(m[1].trim().to_string());
                        }
                    }
                    if line.starts_with("ERROR") {
                        errors.push(line.clone());
                        if let Some(m) = ITEM_ERR.captures(&line) {
                            if j.mode != "video" {
                                let c = classify(&m[2]);
                                j.item_errors.push(ItemError {
                                    id: m[1].to_string(),
                                    message: m[2].chars().take(300).collect(),
                                    title: c.title,
                                    permanent: !c.retryable,
                                });
                            }
                        }
                    }
                }
            });
            if last_save.elapsed().as_secs_f64() > 1.0 {
                self.save();
                last_save = std::time::Instant::now();
            }
        }
        let ok = child.wait().map(|s| s.success()).unwrap_or(false);
        *self.child_pid.lock().unwrap() = None;

        let new_files: Vec<String> = std::fs::read_to_string(&outfile)
            .map(|t| t.lines().filter(|l| !l.trim().is_empty()).map(String::from).collect())
            .unwrap_or_default();
        let _ = std::fs::remove_file(&outfile);
        let cancelled = self.cancel_ids.lock().unwrap().remove(id);

        self.with_job(id, |j| {
            for f in new_files {
                if !j.files.contains(&f) {
                    j.files.push(f);
                }
            }
            if cancelled {
                j.status = "cancelled".into();
                j.ended = Some(now());
                j.log("── cancelled (partial .part files are left in place; Tidy up can clear them)");
                return;
            }
            let tail = if errors.is_empty() {
                j.log[j.log.len().saturating_sub(8)..].join("\n")
            } else {
                errors[errors.len().saturating_sub(5)..].join("\n")
            };
            if ok && errors.is_empty() {
                j.status = "done".into();
                j.percent = 100.0;
                j.ended = Some(now());
                return;
            }
            if j.mode != "video" && !j.files.is_empty() && !j.item_errors.is_empty() {
                // Playlist where most worked: don't redo everything, just report the broken entries.
                j.status = "partial".into();
                j.percent = 100.0;
                j.ended = Some(now());
                j.error = Some(DlError {
                    code: "partial".into(),
                    title: format!("{} of the videos couldn't be downloaded", j.item_errors.len()),
                    hint: "The rest are saved. “Retry failed items” tries just those again.".into(),
                    retryable: true,
                    detail: None,
                });
                return;
            }
            if ok && !j.files.is_empty() {
                // Finished but complained (a thumbnail or subtitle failed) — the video itself is there.
                j.status = "done".into();
                j.percent = 100.0;
                j.ended = Some(now());
                j.warning = Some(classify(&tail).title);
                return;
            }
            let mut err = classify(&tail);
            let tail_chars: Vec<char> = tail.chars().collect();
            err.detail = Some(tail_chars[tail_chars.len().saturating_sub(1500)..].iter().collect());
            j.error = Some(err.clone());
            if !err.retryable || j.attempt > MAX_AUTO_RETRIES {
                j.status = "failed".into();
                j.ended = Some(now());
                return;
            }
            // Change something before trying again, depending on what went wrong.
            let mut wait = 5.0;
            match err.code.as_str() {
                "subs" => j.strategy.push("no_subs".into()),
                "format" | "ffmpeg" => j.strategy.push("simple_format".into()),
                "outdated" if !j.strategy.iter().any(|s| s == "remote_ejs") => j.strategy.push("remote_ejs".into()),
                "outdated" => {
                    j.status = "failed".into(); // needs an update; retrying won't help
                    j.ended = Some(now());
                    return;
                }
                "rate_limit" => wait = 120.0 * j.attempt as f64,
                "bot_check" => {
                    if j.attempt > 1 {
                        j.status = "failed".into();
                        j.ended = Some(now());
                        return;
                    }
                    wait = 60.0;
                }
                "network" | "forbidden" | "unknown" => wait = 15.0 * j.attempt as f64,
                _ => {}
            }
            let strat = if j.strategy.is_empty() { String::new() } else { format!(" with: {}", j.strategy.join(", ")) };
            j.log(format!("── {}. Retrying in {wait:.0}s ({}/{MAX_AUTO_RETRIES}){strat}", err.title, j.attempt));
            j.status = "waiting".into();
            j.wait_until = Some(now() + wait);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn kinds() {
        assert_eq!(detect_kind("https://www.youtube.com/watch?v=jNQXAC9IVRw"), "video");
        assert_eq!(detect_kind("https://www.youtube.com/playlist?list=PL123"), "playlist");
        assert_eq!(detect_kind("https://www.youtube.com/@jawed"), "channel");
        assert_eq!(detect_kind("https://www.youtube.com/watch?v=jNQXAC9IVRw&list=PL1"), "video_in_playlist");
        assert_eq!(detect_kind("https://www.youtube.com/watch?v=jNQXAC9IVRw&list=RDxyz"), "video");
    }
    /// Real download of a 19-second public video. Run with:  cargo test -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_download() {
        let dir = std::env::temp_dir().join(format!("metube-dltest-{}", std::process::id()));
        let lib_dir = dir.join("lib");
        std::fs::create_dir_all(lib_dir.join("tests")).unwrap();
        let libs = vec![crate::store::LibConf { id: "t".into(), name: "T".into(), path: lib_dir.to_string_lossy().into() }];
        let lib = Library::new(libs, &dir);
        lib.scan();
        let d = Downloads::new(&dir, lib.clone());
        let job = d
            .add(NewJob {
                url: "https://www.youtube.com/watch?v=jNQXAC9IVRw".into(),
                mode: "video".into(),
                folder: "t/tests".into(),
                subfolder: false,
                quality: "480".into(),
                subs: false,
                sidecars: true,
                cookies: None,
            })
            .unwrap();
        let t0 = std::time::Instant::now();
        loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
            let j = d.jobs().into_iter().find(|x| x.id == job.id).unwrap();
            if !j.is_active() && j.status != "running" {
                println!("status={} files={:?} error={:?}", j.status, j.files, j.error);
                println!("{}", j.log.join("\n"));
                assert_eq!(j.status, "done");
                break;
            }
            assert!(t0.elapsed().as_secs() < 240, "timed out");
        }
        std::thread::sleep(std::time::Duration::from_secs(2)); // worker rescans after done
        let v = lib.read().videos.values().find(|v| v.yt_id.as_deref() == Some("jNQXAC9IVRw")).cloned().expect("in library after scan");
        assert_eq!(v.title, "Me at the zoo");
        assert_eq!(v.folder, "t/tests");
        assert_eq!(v.meta, crate::library::MetaSource::Info);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn errors() {
        assert_eq!(classify("ERROR: Sign in to confirm you're not a bot").code, "bot_check");
        assert_eq!(classify("ERROR: Sign in to confirm your age").code, "age");
        assert_eq!(classify("ERROR: HTTP Error 429: Too Many Requests").code, "rate_limit");
        assert_eq!(classify("Unable to download video subtitles for 'en': HTTP Error 429").code, "subs");
        assert_eq!(classify("ERROR: HTTP Error 404: Not Found").code, "not_found");
        assert_eq!(classify("ERROR: [youtube] x: Video unavailable").code, "unavailable");
    }
}
