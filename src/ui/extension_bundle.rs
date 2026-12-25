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
    for (name, bytes) in FILES {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, bytes)?;
    }
    Ok(dir)
}
