//! The Chrome extension travels inside the executable, so a single .exe is all anyone needs.

use crate::config;
use std::path::PathBuf;

const FILES: &[(&str, &[u8])] = &[
    ("manifest.json", include_bytes!("../../extension/manifest.json")),
    ("background.js", include_bytes!("../../extension/background.js")),
    ("common.js", include_bytes!("../../extension/common.js")),
    ("popup.html", include_bytes!("../../extension/popup.html")),
    ("popup.css", include_bytes!("../../extension/popup.css")),
    ("popup.js", include_bytes!("../../extension/popup.js")),
    ("icons/16.png", include_bytes!("../../extension/icons/16.png")),
    ("icons/32.png", include_bytes!("../../extension/icons/32.png")),
    ("icons/48.png", include_bytes!("../../extension/icons/48.png")),
    ("icons/128.png", include_bytes!("../../extension/icons/128.png")),
    ("icons/16-off.png", include_bytes!("../../extension/icons/16-off.png")),
    ("icons/32-off.png", include_bytes!("../../extension/icons/32-off.png")),
];

/// Write the extension next to the app's settings and return the folder to load in Chrome.
pub fn export() -> std::io::Result<PathBuf> {
    let dir = config::data_dir().join("extension");
    write_to(&dir)?;
    Ok(dir)
}

fn write_to(dir: &std::path::Path) -> std::io::Result<()> {
    for (name, bytes) in FILES {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, bytes)?;
    }
    Ok(())
}

/// Bring extension folders that were exported earlier up to date with this version of the app.
/// Chrome loads an unpacked extension from its folder, so it picks the new files up the next
/// time the browser starts. That includes a folder exported under the app's previous name:
/// Chrome still points at it, so it is refreshed in place rather than moved.
/// Returns the folders that were updated.
pub fn refresh_exported() -> Vec<PathBuf> {
    let mut updated = Vec::new();
    let folders = [Some(config::data_dir()), config::legacy_data_dir()];
    for dir in folders.into_iter().flatten().map(|d| d.join("extension")) {
        if !dir.join("manifest.json").is_file() {
            continue; // nothing was exported here
        }
        let stale = FILES.iter().any(|(name, bytes)| std::fs::read(dir.join(name)).map_or(true, |on_disk| on_disk != *bytes));
        if stale && write_to(&dir).is_ok() {
            updated.push(dir);
        }
    }
    updated
}
