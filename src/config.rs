//! User settings, persisted as JSON in the per-user config directory.

use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;

pub const APP_NAME: &str = "Downdraft";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const DEFAULT_PORT: u16 = 47615;

/// ID of the bundled Chrome extension. It is fixed by the `key` in `extension/manifest.json`,
/// so it stays the same no matter where the unpacked extension is loaded from.
pub const BUNDLED_EXTENSION_ID: &str = include_str!("../extension/EXTENSION_ID");

pub const MAX_CONNECTIONS: usize = 32;
pub const MAX_CONCURRENT: usize = 10;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Where finished files go.
    pub download_dir: PathBuf,
    /// Parallel connections per download.
    pub connections: usize,
    /// How many downloads run at the same time; the rest wait in the queue.
    pub max_concurrent: usize,
    /// Global speed cap in KB/s. 0 = unlimited.
    pub speed_limit_kbps: u64,
    /// Continue unfinished downloads when the app starts.
    pub resume_on_launch: bool,
    /// Port of the local bridge the browser extension talks to (127.0.0.1 only).
    pub bridge_port: u16,
    /// Extension IDs allowed to hand downloads to the app.
    pub allowed_extension_ids: Vec<String>,
    /// Accept any browser extension (not recommended).
    pub allow_any_extension: bool,
    /// Bring the window to the front when the browser sends a download.
    pub focus_on_capture: bool,
    /// Sent when the browser did not provide a User-Agent.
    pub user_agent: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            download_dir: dirs::download_dir()
                .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))
                .unwrap_or_else(|| PathBuf::from(".")),
            connections: 8,
            max_concurrent: 3,
            speed_limit_kbps: 0,
            resume_on_launch: true,
            bridge_port: DEFAULT_PORT,
            allowed_extension_ids: vec![BUNDLED_EXTENSION_ID.trim().to_string()],
            allow_any_extension: false,
            focus_on_capture: true,
            user_agent: String::new(),
        }
    }
}

impl Settings {
    pub fn sanitized(mut self) -> Self {
        self.connections = self.connections.clamp(1, MAX_CONNECTIONS);
        self.max_concurrent = self.max_concurrent.clamp(1, MAX_CONCURRENT);
        if self.bridge_port < 1024 {
            self.bridge_port = DEFAULT_PORT;
        }
        self.allowed_extension_ids = self
            .allowed_extension_ids
            .iter()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        self
    }

    pub fn effective_user_agent(&self) -> String {
        if self.user_agent.trim().is_empty() {
            DEFAULT_USER_AGENT.to_string()
        } else {
            self.user_agent.trim().to_string()
        }
    }
}

/// A mainstream browser UA: some file hosts refuse clients they do not recognise.
pub const DEFAULT_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

pub type SharedSettings = Arc<RwLock<Settings>>;

pub fn data_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("DOWNDRAFT_DATA_DIR") {
        if !custom.is_empty() {
            return PathBuf::from(custom);
        }
    }
    dirs::config_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(APP_NAME)
}

/// Until 1.1 the app was called Slipstream and kept its data in a folder of that name.
const LEGACY_NAME: &str = "Slipstream";

/// The previous name's data folder, if this computer has one.
pub fn legacy_data_dir() -> Option<PathBuf> {
    if std::env::var_os("DOWNDRAFT_DATA_DIR").is_some_and(|v| !v.is_empty()) {
        return None; // an explicit data folder is used as it is
    }
    let dir = dirs::config_dir().or_else(dirs::home_dir)?.join(LEGACY_NAME);
    dir.is_dir().then_some(dir)
}

/// Brings settings and the download list over from the Slipstream folder, once.
/// A browser extension exported there is left alone: Chrome keeps loading it from that path.
/// Returns what was moved, for the log.
pub fn migrate_legacy_data() -> Option<String> {
    let old = legacy_data_dir()?;
    let new = data_dir();
    std::fs::create_dir_all(&new).ok()?;
    let mut moved = Vec::new();
    for name in ["settings.json", "downloads.json", "renderer.txt"] {
        let (from, to) = (old.join(name), new.join(name));
        if !from.is_file() || to.exists() {
            continue;
        }
        let done =
            std::fs::rename(&from, &to).is_ok() || (std::fs::copy(&from, &to).is_ok() && std::fs::remove_file(&from).is_ok());
        if done {
            moved.push(name);
        }
    }
    // Files that only made sense under the old name.
    for name in ["slipstream.log", "last-error.txt", "window-starting", "settings.tmp", "downloads.tmp"] {
        let _ = std::fs::remove_file(old.join(name));
    }
    let _ = std::fs::remove_dir(&old); // succeeds only if nothing (no exported extension) is left
    (!moved.is_empty()).then(|| format!("{} from {}", moved.join(", "), old.display()))
}

fn settings_path() -> PathBuf {
    data_dir().join("settings.json")
}

pub fn load() -> Settings {
    std::fs::read(settings_path())
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Settings>(&bytes).ok())
        .unwrap_or_default()
        .sanitized()
}

pub fn save(settings: &Settings) -> std::io::Result<()> {
    let dir = data_dir();
    std::fs::create_dir_all(&dir)?;
    write_atomic(&settings_path(), &serde_json::to_vec_pretty(settings).unwrap_or_default())
}

/// Write to a temp file first so a crash never leaves a half-written JSON file behind.
pub fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(_) => {
            // Windows refuses to rename over a file that another handle has open; fall back to a plain write.
            let res = std::fs::write(path, bytes);
            let _ = std::fs::remove_file(&tmp);
            res
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Start with the operating system (Windows only for now)
// ---------------------------------------------------------------------------------------------

#[cfg(windows)]
mod autostart_impl {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    const VALUE: &str = "Downdraft";
    /// The entry the app made while it was still called Slipstream.
    const LEGACY_VALUE: &str = "Slipstream";
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    fn reg() -> Command {
        let mut c = Command::new("reg");
        c.creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        c
    }

    pub fn is_enabled() -> bool {
        reg()
            .args(["query", RUN_KEY, "/v", VALUE])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    /// If "start with Windows" was switched on under the old name, point it at this program.
    pub fn migrate_legacy() -> bool {
        let had = reg().args(["query", RUN_KEY, "/v", LEGACY_VALUE]).status().map(|s| s.success()).unwrap_or(false);
        if had {
            let _ = reg().args(["delete", RUN_KEY, "/v", LEGACY_VALUE, "/f"]).status();
            return set(true);
        }
        false
    }

    pub fn set(enabled: bool) -> bool {
        if enabled {
            let Ok(exe) = std::env::current_exe() else { return false };
            let command = format!("\"{}\" --minimized", exe.display());
            reg()
                .args(["add", RUN_KEY, "/v", VALUE, "/t", "REG_SZ", "/d", command.as_str(), "/f"])
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        } else {
            reg()
                .args(["delete", RUN_KEY, "/v", VALUE, "/f"])
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        }
    }
}

#[cfg(not(windows))]
mod autostart_impl {
    pub fn is_enabled() -> bool {
        false
    }
    pub fn set(_enabled: bool) -> bool {
        false
    }
    pub fn migrate_legacy() -> bool {
        false
    }
}

pub const AUTOSTART_SUPPORTED: bool = cfg!(windows);

pub fn autostart_enabled() -> bool {
    autostart_impl::is_enabled()
}

pub fn set_autostart(enabled: bool) -> bool {
    autostart_impl::set(enabled)
}

/// Carries a "start with Windows" choice made under the old name over to this program.
pub fn migrate_legacy_autostart() -> bool {
    autostart_impl::migrate_legacy()
}
