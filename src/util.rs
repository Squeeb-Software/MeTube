//! Small helpers shared by the whole app: regexes, text clean-up, formatting, paths.

use regex::Regex;
use sha1::{Digest, Sha1};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

/// IDs yt-dlp puts at the end of filenames: YouTube (11 chars), X/Twitter (numeric), hex hashes.
pub static ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[([A-Za-z0-9_-]{11}|\d{12,22}|[0-9a-f]{32,40})\]").unwrap());
pub static YT_ID_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_-]{11}$").unwrap());
pub static SAFE_ID_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_-]{1,64}$").unwrap());
/// Leftovers from interrupted downloads / syncs.
pub static JUNK_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(\.part|\.ytdl|\.temp(\.\w+)?|\.f\d+\.\w+)$").unwrap());
pub static RSYNC_TMP_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\..+\.[A-Za-z0-9]{6}$").unwrap());

pub fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

pub fn sha1_hex(s: &str) -> String {
    let d = Sha1::digest(s.as_bytes());
    d.iter().map(|b| format!("{b:02x}")).collect()
}

/// A short random-ish id (time + counter hashed).
pub fn new_id(len: usize) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static C: AtomicU64 = AtomicU64::new(0);
    let n = C.fetch_add(1, Ordering::Relaxed);
    sha1_hex(&format!("{}-{}-{}", now(), n, std::process::id()))[..len].to_string()
}

fn unfullwidth(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '：' => ':',
            '？' => '?',
            '｜' => '|',
            '⧸' => '/',
            '⧹' => '\\',
            '＂' => '"',
            '＊' => '*',
            '＜' => '<',
            '＞' => '>',
            c => c,
        })
        .collect()
}

/// "20240102 - Some title [dQw4w9WgXcQ]" -> "Some title"
pub fn clean_title(stem: &str) -> String {
    static LEAD_DATE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d{8}\s*-\s*").unwrap());
    static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s{2,}").unwrap());
    let t = unfullwidth(&ID_RE.replace_all(stem, ""));
    let t = LEAD_DATE.replace(&t, "");
    let t = SPACES.replace_all(&t, " ");
    let t = t.trim_matches(|c| c == ' ' || c == '-' || c == '_');
    if t.is_empty() { stem.to_string() } else { t.to_string() }
}

pub fn norm_name(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect()
}

pub fn norm_title(s: &str) -> String {
    norm_name(&clean_title(s))
}

/// Similarity 0..1 (normalised Levenshtein), used to match info.txt lines to folders.
pub fn similarity(a: &str, b: &str) -> f64 {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    1.0 - prev[b.len()] as f64 / a.len().max(b.len()) as f64
}

pub fn fmt_duration(secs: Option<f64>) -> String {
    let Some(s) = secs else { return String::new() };
    if !(s.is_finite()) || s <= 0.0 {
        return String::new();
    }
    let s = s.round() as u64;
    let (h, m, s) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

pub fn fmt_size(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1e12 {
        format!("{:.1} TB", b / 1e12)
    } else if b >= 1e9 {
        format!("{:.1} GB", b / 1e9)
    } else if b >= 1e6 {
        format!("{:.0} MB", b / 1e6)
    } else {
        format!("{:.0} KB", b / 1e3)
    }
}

pub fn fmt_count(n: u64) -> String {
    let f = n as f64;
    if f >= 1e9 {
        format!("{:.1}B", f / 1e9)
    } else if f >= 1e6 {
        format!("{:.1}M", f / 1e6)
    } else if f >= 1e4 {
        format!("{:.0}K", f / 1e3)
    } else if f >= 1e3 {
        format!("{:.1}K", f / 1e3)
    } else {
        n.to_string()
    }
}

pub fn fmt_ago(ts: f64) -> String {
    if ts <= 0.0 {
        return String::new();
    }
    let d = (now() - ts).max(0.0);
    let (n, unit) = if d < 3600.0 {
        ((d / 60.0) as u64, "minute")
    } else if d < 86400.0 {
        ((d / 3600.0) as u64, "hour")
    } else if d < 86400.0 * 30.0 {
        ((d / 86400.0) as u64, "day")
    } else if d < 86400.0 * 365.0 {
        ((d / 86400.0 / 30.0) as u64, "month")
    } else {
        ((d / 86400.0 / 365.0) as u64, "year")
    };
    if n == 0 && unit == "minute" {
        return "just now".into();
    }
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

/// yt-dlp's "20240315" -> "15 Mar 2024"
pub fn fmt_upload_date(d: &str) -> String {
    if d.len() != 8 || !d.chars().all(|c| c.is_ascii_digit()) {
        return d.to_string();
    }
    const M: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let mi: usize = d[4..6].parse().unwrap_or(1);
    format!("{} {} {}", d[6..8].trim_start_matches('0'), M[(mi.clamp(1, 12)) - 1], &d[0..4])
}

pub fn data_home() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home().join(".local/share"))
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

/// Look for a program on PATH, then in a few places desktop launchers leave off PATH.
pub fn which(name: &str) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    let h = home();
    dirs.push(h.join(".local/bin"));
    dirs.push(h.join(format!(".{name}/bin")));
    dirs.push(PathBuf::from("/usr/local/bin"));
    dirs.push(PathBuf::from("/usr/bin"));
    for d in dirs {
        let p = d.join(name);
        if let Ok(m) = std::fs::metadata(&p) {
            use std::os::unix::fs::PermissionsExt;
            if m.is_file() && m.permissions().mode() & 0o111 != 0 {
                return Some(p);
            }
        }
    }
    None
}

/// A PATH that also contains ~/.local/bin etc, for child processes (yt-dlp needs ffmpeg, deno…).
pub fn child_path() -> std::ffi::OsString {
    let h = home();
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    for extra in [h.join(".local/bin"), h.join(".deno/bin"), PathBuf::from("/usr/local/bin")] {
        if !dirs.contains(&extra) {
            dirs.push(extra);
        }
    }
    std::env::join_paths(dirs).unwrap_or_default()
}

/// Open a link or folder with the desktop's default app.
pub fn open_external(target: &str) {
    let _ = std::process::Command::new("xdg-open")
        .arg(target)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

pub fn is_within(path: &Path, root: &Path) -> bool {
    match (path.canonicalize(), root.canonicalize()) {
        (Ok(p), Ok(r)) => p.starts_with(r),
        _ => false,
    }
}

/// Move a file, falling back to copy+delete across drives. Never overwrites.
pub fn move_file(src: &Path, dest: &Path) -> std::io::Result<()> {
    if dest.exists() {
        return Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "already exists in the destination"));
    }
    match std::fs::rename(src, dest) {
        Ok(()) => Ok(()),
        Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {
            std::fs::copy(src, dest)?;
            std::fs::remove_file(src)
        }
        Err(e) => Err(e),
    }
}

/// Hide secrets (tokens/keys) in a URL before showing it on screen.
pub fn mask_secrets(url: &str) -> String {
    static R: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)([?&][^=&]*(?:token|key|auth|secret|sig)[^=&]*=)([^&]{0,3})[^&]*").unwrap()
    });
    R.replace_all(url, "${1}${2}…").into_owned()
}

pub fn html_unescape(s: &str) -> String {
    static ENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"&(#x[0-9a-fA-F]+|#\d+|[a-zA-Z]+);").unwrap());
    ENT.replace_all(s, |c: &regex::Captures| {
        let e = &c[1];
        let ch = if let Some(h) = e.strip_prefix("#x").or_else(|| e.strip_prefix("#X")) {
            u32::from_str_radix(h, 16).ok().and_then(char::from_u32)
        } else if let Some(d) = e.strip_prefix('#') {
            d.parse().ok().and_then(char::from_u32)
        } else {
            match e {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                _ => None,
            }
        };
        ch.map(|c| c.to_string()).unwrap_or_else(|| c[0].to_string())
    })
    .into_owned()
}

pub fn strip_html(s: &str) -> String {
    static BR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<br\s*/?>|</p>").unwrap());
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>").unwrap());
    let s = BR.replace_all(s, "\n");
    html_unescape(&TAG.replace_all(&s, "")).trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn titles() {
        assert_eq!(clean_title("20240102 - Hello  World [dQw4w9WgXcQ]"), "Hello World");
        assert_eq!(clean_title("What？ ｜ Thing"), "What? | Thing");
        assert_eq!(norm_title("A-b C [dQw4w9WgXcQ]"), "abc");
    }
    #[test]
    fn masking() {
        assert_eq!(mask_secrets("https://x/feed/private?token=abcdef123"), "https://x/feed/private?token=abc…");
    }
    #[test]
    fn durations() {
        assert_eq!(fmt_duration(Some(65.0)), "1:05");
        assert_eq!(fmt_duration(Some(3725.0)), "1:02:05");
    }
}
