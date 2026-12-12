//! JSON files in the data folder. The formats match MeTube 1, so its data/ folder can be imported as-is.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

pub struct JsonStore<T> {
    path: PathBuf,
    data: Mutex<T>,
}

impl<T: Serialize + DeserializeOwned + Default> JsonStore<T> {
    pub fn load(path: PathBuf) -> Self {
        let data = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        JsonStore { path, data: Mutex::new(data) }
    }

    pub fn lock(&self) -> MutexGuard<'_, T> {
        self.data.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Read without saving.
    pub fn read<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        f(&self.lock())
    }

    /// Change and save.
    pub fn update<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        let mut g = self.lock();
        let r = f(&mut g);
        self.write(&g);
        r
    }

    pub fn write(&self, data: &T) {
        let tmp = self.path.with_extension("tmp");
        if let Ok(s) = serde_json::to_vec(data) {
            if std::fs::write(&tmp, s).is_ok() {
                let _ = std::fs::rename(&tmp, &self.path);
            }
        }
    }

    pub fn save(&self) {
        let g = self.lock();
        self.write(&g);
    }
}

// ---- file shapes -------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct Progress {
    #[serde(default)]
    pub position: f64,
    #[serde(default)]
    pub watched: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    #[serde(default)]
    pub updated: f64,
}

#[derive(Serialize, Deserialize, Default)]
pub struct StateFile {
    #[serde(default)]
    pub progress: HashMap<String, Progress>,
}

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub items: Vec<String>,
    #[serde(default)]
    pub created: f64,
    #[serde(default)]
    pub updated: f64,
}

#[derive(Serialize, Deserialize, Default)]
pub struct PlaylistsFile {
    #[serde(default)]
    pub playlists: Vec<Playlist>,
}

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct FolderMeta {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub desc: String,
}

pub type FolderMetaFile = HashMap<String, FolderMeta>;

#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
pub struct LibConf {
    pub id: String,
    pub name: String,
    pub path: String,
}

#[derive(Serialize, Deserialize, Default)]
pub struct LibrariesFile {
    #[serde(default)]
    pub libraries: Vec<LibConf>,
    #[serde(default)]
    pub key_version: u32,
}

pub fn unique_lib_id(name: &str, libs: &[LibConf]) -> String {
    let mut base: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    while base.contains("--") {
        base = base.replace("--", "-");
    }
    let base = base.trim_matches('-').chars().take(24).collect::<String>();
    let base = if base.is_empty() { "library".to_string() } else { base };
    let mut k = base.clone();
    let mut i = 2;
    while libs.iter().any(|l| l.id == k) {
        k = format!("{base}-{i}");
        i += 1;
    }
    k
}
