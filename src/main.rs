//! MeTube — an offline library, organiser and downloader for YouTube videos.
//! Native GTK3 desktop app; plays videos with mpv inside the window.

mod downloads;
mod feeds;
mod http;
mod library;
mod meta;
mod player;
mod store;
mod ui;
mod util;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use store::*;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const APP_ID: &str = "org.librelife.MeTube";

/// Everything the UI works with. Shared with background threads.
pub struct Core {
    pub data_dir: PathBuf,
    pub lib: Arc<library::Library>,
    pub state: JsonStore<StateFile>,
    pub playlists: JsonStore<PlaylistsFile>,
    pub folder_meta: JsonStore<FolderMetaFile>,
    pub libconfig: JsonStore<LibrariesFile>,
    pub downloads: Arc<downloads::Downloads>,
    pub feeds: Arc<feeds::Feeds>,
    pub fetcher: Arc<meta::MetaFetcher>,
}

impl Core {
    pub fn progress(&self, id: &str) -> Option<Progress> {
        self.state.read(|s| s.progress.get(id).cloned())
    }

    pub fn save_position(&self, id: &str, position: f64, duration: Option<f64>) {
        self.state.update(|s| {
            let e = s.progress.entry(id.to_string()).or_default();
            e.position = position.max(0.0);
            if duration.is_some() {
                e.duration = duration;
            }
            e.updated = util::now();
        });
    }

    pub fn set_watched(&self, ids: &[String], watched: bool) {
        self.state.update(|s| {
            for id in ids {
                let e = s.progress.entry(id.clone()).or_default();
                e.watched = watched;
                e.position = 0.0;
                e.updated = util::now();
            }
        });
    }

    /// The name shown for a folder: your own name, else a tidied-up version of the folder name.
    pub fn folder_label(&self, key: &str) -> String {
        if let Some(m) = self.folder_meta.read(|m| m.get(key).map(|e| e.name.clone())).filter(|n| !n.is_empty()) {
            return m;
        }
        let d = self.lib.read();
        match d.folders.get(key) {
            Some(f) if f.is_library => f.name.clone(),
            Some(f) => pretty_folder(&f.name),
            None => pretty_folder(key.rsplit('/').next().unwrap_or(key)),
        }
    }

    pub fn folder_desc(&self, key: &str) -> String {
        self.folder_meta
            .read(|m| m.get(key).map(|e| e.desc.clone()))
            .filter(|d| !d.is_empty())
            .or_else(|| self.lib.read().folders.get(key).and_then(|f| f.desc.clone()))
            .unwrap_or_default()
    }

    /// "YouTube / Tech / Linux"
    pub fn path_label(&self, key: &str) -> String {
        let mut out = vec![];
        let mut cur = Some(key.to_string());
        while let Some(k) = cur {
            let parent = self.lib.read().folders.get(&k).and_then(|f| f.parent.clone());
            out.push(self.folder_label(&k));
            cur = parent;
        }
        out.reverse();
        if self.lib.read().libs.len() == 1 && out.len() > 1 {
            out.remove(0); // with one library its name is just noise
        }
        out.join(" / ")
    }

    pub fn save_libraries(&self, libs: Vec<LibConf>) {
        self.libconfig.update(|c| {
            c.libraries = libs.clone();
            c.key_version = 2;
        });
        self.lib.set_libraries(libs);
    }
}

/// "truth_nukes" -> "Truth nukes", "channel_dl" -> "Channel downloads". Names with capitals are left alone.
pub fn pretty_folder(raw: &str) -> String {
    if raw.chars().any(|c| c.is_uppercase()) {
        return raw.to_string();
    }
    let words: Vec<String> = raw
        .split(|c: char| c == '_' || c.is_whitespace())
        .filter(|w| !w.is_empty())
        .map(|w| {
            if w == "youtube-dl" || w == "yt-dlp" {
                w.to_string()
            } else if w == "dl" {
                "downloads".to_string()
            } else {
                w.strip_suffix("-dl").map(|s| format!("{s} downloads")).unwrap_or_else(|| w.to_string()).replace('-', " ")
            }
        })
        .collect();
    let out = words.join(" ");
    let mut c = out.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => raw.to_string(),
    }
}

/// Copy a MeTube 1 data folder (from the old web version) into the new data folder.
pub fn import_v1(from: &Path, to: &Path) -> Result<usize, String> {
    if !from.join("libraries.json").exists() && !from.join("state.json").exists() {
        return Err(format!("{} doesn't look like a MeTube 1 data folder (no libraries.json or state.json)", from.display()));
    }
    let mut n = 0;
    for f in ["state.json", "playlists.json", "folder_names.json", "libraries.json", "feeds.json", "downloads.json", "probe_cache.json"] {
        if from.join(f).exists() {
            std::fs::copy(from.join(f), to.join(f)).map_err(|e| format!("{f}: {e}"))?;
            n += 1;
        }
    }
    for dir in ["meta", "thumbs", "feed_thumbs"] {
        let src = from.join(dir);
        let Ok(rd) = std::fs::read_dir(&src) else { continue };
        let dst = to.join(dir);
        let _ = std::fs::create_dir_all(&dst);
        for e in rd.flatten() {
            let target = dst.join(e.file_name());
            if e.path().is_file() && !target.exists() {
                let _ = std::fs::copy(e.path(), target);
                n += 1;
            }
        }
    }
    Ok(n)
}

fn usage() -> ! {
    println!(
        "MeTube {VERSION} — offline library, organiser and downloader for YouTube videos

Usage: metube [options]

  --library DIR     Add a folder of downloaded videos (repeatable)
  --data DIR        Where MeTube keeps its data (default: ~/.local/share/metube)
  --import-v1 DIR   Copy watch progress, playlists, feeds… from a MeTube 1 data/ folder
  --system-theme    Use your desktop's GTK theme instead of MeTube's dark theme
  --version         Show the version"
    );
    std::process::exit(0)
}

pub struct Options {
    pub system_theme: bool,
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut extra_libs = vec![];
    let mut data_dir = util::data_home().join("metube");
    let mut import = None;
    let mut opts = Options { system_theme: false };
    while let Some(a) = args.next() {
        match a.as_str() {
            "--version" | "-V" => {
                println!("MeTube {VERSION}");
                return;
            }
            "--help" | "-h" => usage(),
            "--library" | "-l" => extra_libs.extend(args.next()),
            "--data" => data_dir = args.next().map(PathBuf::from).unwrap_or(data_dir),
            "--import-v1" => import = args.next().map(PathBuf::from),
            "--system-theme" => opts.system_theme = true,
            other => {
                eprintln!("Unknown option: {other}  (try --help)");
                std::process::exit(2);
            }
        }
    }
    if let Err(e) = std::fs::create_dir_all(&data_dir) {
        eprintln!("Can't create the data folder {}: {e}", data_dir.display());
        std::process::exit(1);
    }
    if let Some(from) = import {
        match import_v1(&from, &data_dir) {
            Ok(n) => println!("Imported {n} files from {} into {}", from.display(), data_dir.display()),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
    }

    // Libraries live in libraries.json (managed from the Libraries page); --library adds to it.
    let libconfig: JsonStore<LibrariesFile> = JsonStore::load(data_dir.join("libraries.json"));
    let folder_meta: JsonStore<FolderMetaFile> = JsonStore::load(data_dir.join("folder_names.json"));
    libconfig.update(|c| {
        for l in &extra_libs {
            let p = std::fs::canonicalize(l).unwrap_or_else(|_| PathBuf::from(l));
            let ps = p.to_string_lossy().into_owned();
            if !c.libraries.iter().any(|x| x.path == ps) {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(ps.clone());
                let id = unique_lib_id(&name, &c.libraries);
                c.libraries.push(LibConf { id, name, path: ps });
            }
        }
        if c.key_version < 2 && !c.libraries.is_empty() {
            // MeTube 1.0 keyed a single library's folders without a prefix ("tech" -> "youtube/tech").
            let first = c.libraries[0].id.clone();
            let ids: Vec<String> = c.libraries.iter().map(|l| l.id.clone()).collect();
            folder_meta.update(|m| {
                *m = m
                    .drain()
                    .map(|(k, v)| {
                        let nk = if !k.is_empty() && ids.contains(&k.split('/').next().unwrap_or("").to_string()) {
                            k
                        } else if k.is_empty() {
                            first.clone()
                        } else {
                            format!("{first}/{k}")
                        };
                        (nk, v)
                    })
                    .collect()
            });
        }
        c.key_version = 2;
    });

    let libs = libconfig.read(|c| c.libraries.clone());
    let lib = library::Library::new(libs, &data_dir);
    let core = Arc::new(Core {
        state: JsonStore::load(data_dir.join("state.json")),
        playlists: JsonStore::load(data_dir.join("playlists.json")),
        folder_meta,
        libconfig,
        downloads: downloads::Downloads::new(&data_dir, lib.clone()),
        feeds: feeds::Feeds::new(&data_dir),
        fetcher: meta::MetaFetcher::new(),
        lib,
        data_dir,
    });
    core.lib.scan_in_background();
    player::clean_stale_sockets();
    ui::run(core, opts);
}

#[cfg(test)]
mod tests {
    #[test]
    fn pretty() {
        assert_eq!(super::pretty_folder("truth_nukes"), "Truth nukes");
        assert_eq!(super::pretty_folder("channel_dl"), "Channel downloads");
        assert_eq!(super::pretty_folder("old_youtube-dl"), "Old youtube-dl");
        assert_eq!(super::pretty_folder("Tech"), "Tech");
    }
}
