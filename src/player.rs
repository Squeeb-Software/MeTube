//! Video playback through mpv, embedded into the MeTube window (X11 `--wid`), controlled over
//! mpv's JSON IPC socket. mpv plays every codec (HEVC, AV1, VP9…) with hardware decoding.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default, Debug, Clone)]
pub struct PlayerState {
    pub time_pos: Option<f64>,
    pub duration: Option<f64>,
    pub eof: bool,
    pub fullscreen: Option<bool>,
    pub paused: bool,
    pub connected: bool,
    pub exited: bool,
}

pub struct Player {
    child: Child,
    sock_path: PathBuf,
    writer: Arc<Mutex<Option<UnixStream>>>,
    pub state: Arc<Mutex<PlayerState>>,
}

/// Remove control sockets left behind by MeTube processes that are gone (crash, kill).
pub fn clean_stale_sockets() {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let Ok(rd) = std::fs::read_dir(&runtime) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(rest) = name.strip_prefix("metube-mpv-") else { continue };
        let pid = rest.split('-').next().unwrap_or("");
        if !pid.is_empty() && !Path::new(&format!("/proc/{pid}")).exists() {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

pub fn mpv_available() -> bool {
    crate::util::which("mpv").is_some()
}

impl Player {
    pub fn start(file: &Path, wid: Option<u64>, start: f64, title: &str) -> Result<Player, String> {
        let mpv = crate::util::which("mpv").ok_or("mpv isn't installed. Install it with:  sudo apt install mpv")?;
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let sock_path = runtime.join(format!("metube-mpv-{}-{}.sock", std::process::id(), crate::util::new_id(6)));
        let mut cmd = Command::new(mpv);
        cmd.arg(format!("--input-ipc-server={}", sock_path.display()))
            .arg("--keep-open=yes")
            .arg("--idle=no")
            .arg("--force-window=yes")
            .arg("--hwdec=auto-safe")
            .arg("--sub-auto=fuzzy")
            .arg("--osc=yes")
            .arg("--input-default-bindings=yes")
            .arg("--save-position-on-quit=no")
            .arg("--msg-level=all=warn")
            .arg(format!("--title={title}"))
            .arg("--cursor-autohide=1000");
        if let Some(w) = wid {
            cmd.arg(format!("--wid={w}"));
        }
        // extra mpv options, e.g. METUBE_MPV_ARGS="--mute=yes --volume=50"
        if let Ok(extra) = std::env::var("METUBE_MPV_ARGS") {
            cmd.args(extra.split_whitespace());
        }
        if start > 1.0 {
            cmd.arg(format!("--start={start:.1}"));
        }
        cmd.arg("--").arg(file).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let child = cmd.spawn().map_err(|e| format!("Couldn't start mpv: {e}"))?;

        let writer: Arc<Mutex<Option<UnixStream>>> = Arc::new(Mutex::new(None));
        let state = Arc::new(Mutex::new(PlayerState::default()));
        {
            let (writer, state, sock_path) = (writer.clone(), state.clone(), sock_path.clone());
            std::thread::spawn(move || {
                let t0 = Instant::now();
                let stream = loop {
                    match UnixStream::connect(&sock_path) {
                        Ok(s) => break Some(s),
                        Err(_) if t0.elapsed() < Duration::from_secs(10) => std::thread::sleep(Duration::from_millis(60)),
                        Err(_) => break None,
                    }
                };
                let Some(stream) = stream else {
                    state.lock().unwrap().exited = true;
                    return;
                };
                let Ok(mut w) = stream.try_clone() else { return };
                for (i, p) in ["time-pos", "duration", "eof-reached", "fullscreen", "pause"].iter().enumerate() {
                    let _ = writeln!(w, "{}", json!({"command": ["observe_property", i + 1, p]}));
                }
                *writer.lock().unwrap() = Some(w);
                state.lock().unwrap().connected = true;
                for line in BufReader::new(stream).lines().map_while(Result::ok) {
                    let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                    let ev = v.get("event").and_then(|e| e.as_str()).unwrap_or("");
                    let mut st = state.lock().unwrap();
                    match ev {
                        "property-change" => {
                            let data = v.get("data");
                            match v.get("name").and_then(|n| n.as_str()).unwrap_or("") {
                                "time-pos" => st.time_pos = data.and_then(|d| d.as_f64()).or(st.time_pos),
                                "duration" => st.duration = data.and_then(|d| d.as_f64()).or(st.duration),
                                "eof-reached" => st.eof = data.and_then(|d| d.as_bool()).unwrap_or(false),
                                "fullscreen" => st.fullscreen = data.and_then(|d| d.as_bool()),
                                "pause" => st.paused = data.and_then(|d| d.as_bool()).unwrap_or(false),
                                _ => {}
                            }
                        }
                        "shutdown" => st.exited = true,
                        _ => {}
                    }
                }
                state.lock().unwrap().exited = true;
            });
        }
        Ok(Player { child, sock_path, writer, state })
    }

    pub fn command(&self, args: Value) {
        if let Some(w) = self.writer.lock().unwrap().as_mut() {
            let _ = writeln!(w, "{}", json!({ "command": args }));
        }
    }

    pub fn keypress(&self, key: &str) {
        self.command(json!(["keypress", key]));
    }

    pub fn set_fullscreen(&self, on: bool) {
        self.command(json!(["set_property", "fullscreen", on]));
    }

    pub fn snapshot(&self) -> PlayerState {
        self.state.lock().unwrap().clone()
    }

    /// Stop playback. Returns the last known position.
    pub fn stop(mut self) -> PlayerState {
        let st = self.snapshot();
        self.command(json!(["quit"]));
        let t0 = Instant::now();
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => break,
                _ if t0.elapsed() > Duration::from_millis(800) => {
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    break;
                }
                _ => std::thread::sleep(Duration::from_millis(20)),
            }
        }
        let _ = std::fs::remove_file(&self.sock_path);
        st
    }
}

/// GDK key name -> mpv key name, for keys pressed while the MeTube window has focus.
pub fn mpv_key(name: &str, unicode: Option<char>) -> Option<String> {
    let k = match name {
        "space" => "SPACE",
        "Left" => "LEFT",
        "Right" => "RIGHT",
        "Up" => "UP",
        "Down" => "DOWN",
        "Return" | "KP_Enter" => "ENTER",
        "Page_Up" => "PGUP",
        "Page_Down" => "PGDWN",
        "Home" => "HOME",
        "End" => "END",
        "BackSpace" => "BS",
        "Tab" => "TAB",
        "KP_Add" => "+",
        "KP_Subtract" => "-",
        "numbersign" => "SHARP",
        _ => {
            let c = unicode.filter(|c| !c.is_control() && *c != ' ')?;
            return Some(c.to_string());
        }
    };
    Some(k.to_string())
}
