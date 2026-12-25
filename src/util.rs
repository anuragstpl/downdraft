//! Small helpers shared by the engine, the bridge and the UI.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn fmt_bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{n} B")
    } else if v >= 100.0 {
        format!("{v:.0} {}", UNITS[u])
    } else if v >= 10.0 {
        format!("{v:.1} {}", UNITS[u])
    } else {
        format!("{v:.2} {}", UNITS[u])
    }
}

pub fn fmt_speed(bytes_per_sec: f64) -> String {
    if bytes_per_sec < 1.0 {
        return "0 KB/s".to_string();
    }
    format!("{}/s", fmt_bytes(bytes_per_sec as u64))
}

pub fn fmt_duration(secs: u64) -> String {
    if secs >= 86_400 {
        format!("{}d {}h", secs / 86_400, (secs % 86_400) / 3600)
    } else if secs >= 3600 {
        format!("{}h {:02}m", secs / 3600, (secs % 3600) / 60)
    } else if secs >= 60 {
        format!("{}m {:02}s", secs / 60, secs % 60)
    } else {
        format!("{secs}s")
    }
}

/// "just now", "5 min ago", "3 h ago", "2 d ago"
pub fn fmt_ago(then: u64) -> String {
    let d = now_secs().saturating_sub(then);
    if d < 60 {
        "just now".into()
    } else if d < 3600 {
        format!("{} min ago", d / 60)
    } else if d < 86_400 {
        format!("{} h ago", d / 3600)
    } else {
        format!("{} d ago", d / 86_400)
    }
}

pub fn host_of(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string()))
        .unwrap_or_default()
}

pub fn same_host(a: &str, b: &str) -> bool {
    match (url::Url::parse(a), url::Url::parse(b)) {
        (Ok(a), Ok(b)) => a.host_str() == b.host_str() && a.scheme() == b.scheme(),
        _ => false,
    }
}

pub fn looks_like_url(s: &str) -> bool {
    let s = s.trim();
    if s.len() > 4096 || s.contains(char::is_whitespace) {
        return false;
    }
    match url::Url::parse(s) {
        Ok(u) => matches!(u.scheme(), "http" | "https") && u.host_str().is_some(),
        Err(_) => false,
    }
}

/// Make a string safe to use as a file name on Windows, macOS and Linux.
pub fn sanitize_filename(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if (c as u32) < 0x20 || c as u32 == 0x7f => '_',
            c => c,
        })
        .collect();
    out = out.trim().trim_end_matches(['.', ' ']).to_string();
    // Windows reserved device names
    let stem = out.split('.').next().unwrap_or("").to_ascii_uppercase();
    const RESERVED: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    if RESERVED.contains(&stem.as_str()) {
        out.insert(0, '_');
    }
    // Keep well below the 255-unit limit, preserving the extension.
    if out.chars().count() > 180 {
        let (stem, ext) = split_ext(&out);
        let ext: String = ext.chars().take(16).collect();
        let keep = 180usize.saturating_sub(ext.chars().count() + 1);
        let stem: String = stem.chars().take(keep).collect();
        out = if ext.is_empty() { stem } else { format!("{stem}.{ext}") };
    }
    if out.is_empty() {
        out = "download".to_string();
    }
    out
}

/// ("archive.tar", "gz") for "archive.tar.gz"; ("README", "") when there is no extension.
pub fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() && name.len() - i <= 12 => (&name[..i], &name[i + 1..]),
        _ => (name, ""),
    }
}

pub fn filename_from_url(url: &str) -> Option<String> {
    let u = url::Url::parse(url).ok()?;
    let last = u.path_segments()?.filter(|s| !s.is_empty()).next_back()?;
    let decoded = percent_encoding::percent_decode_str(last).decode_utf8_lossy().to_string();
    let clean = sanitize_filename(&decoded);
    if clean.is_empty() || clean == "download" {
        None
    } else {
        Some(clean)
    }
}

/// Parse a Content-Disposition header, preferring the RFC 5987 `filename*=` form.
pub fn filename_from_content_disposition(value: &str) -> Option<String> {
    let mut plain: Option<String> = None;
    let mut extended: Option<String> = None;
    for part in split_params(value) {
        let Some((k, v)) = part.split_once('=') else { continue };
        let k = k.trim().to_ascii_lowercase();
        let v = v.trim();
        if k == "filename*" {
            // charset'lang'percent-encoded
            let mut it = v.splitn(3, '\'');
            let charset = it.next().unwrap_or("").to_ascii_lowercase();
            let _lang = it.next();
            if let Some(enc) = it.next() {
                let bytes: Vec<u8> = percent_encoding::percent_decode_str(enc.trim_matches('"')).collect();
                let s = if charset == "iso-8859-1" {
                    bytes.iter().map(|&b| b as char).collect()
                } else {
                    String::from_utf8_lossy(&bytes).to_string()
                };
                if !s.is_empty() {
                    extended = Some(s);
                }
            }
        } else if k == "filename" {
            let unq = v.trim_matches('"').replace("\\\"", "\"");
            // Many servers percent-encode here even though the RFC says not to.
            let s = if unq.contains('%') {
                match percent_encoding::percent_decode_str(&unq).decode_utf8() {
                    Ok(d) => d.to_string(),
                    Err(_) => unq,
                }
            } else {
                unq
            };
            if !s.is_empty() {
                plain = Some(s);
            }
        }
    }
    let name = extended.or(plain)?;
    // Strip any path the server may have included.
    let base = name.rsplit(['/', '\\']).next().unwrap_or(&name);
    let clean = sanitize_filename(base);
    if clean.is_empty() {
        None
    } else {
        Some(clean)
    }
}

/// Split on `;` while respecting double quotes.
fn split_params(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut prev = '\0';
    for c in s.chars() {
        if c == '"' && prev != '\\' {
            quoted = !quoted;
        }
        if c == ';' && !quoted {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
        prev = c;
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out
}

pub fn ext_for_mime(mime: &str) -> Option<&'static str> {
    let m = mime.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    Some(match m.as_str() {
        "application/zip" | "application/x-zip-compressed" => "zip",
        "application/pdf" => "pdf",
        "application/x-msdownload" | "application/vnd.microsoft.portable-executable" => "exe",
        "application/x-msi" => "msi",
        "application/x-7z-compressed" => "7z",
        "application/x-rar-compressed" | "application/vnd.rar" => "rar",
        "application/gzip" | "application/x-gzip" => "gz",
        "application/x-tar" => "tar",
        "application/x-iso9660-image" => "iso",
        "application/vnd.android.package-archive" => "apk",
        "application/json" => "json",
        "application/epub+zip" => "epub",
        "video/mp4" => "mp4",
        "video/x-matroska" => "mkv",
        "video/webm" => "webm",
        "video/quicktime" => "mov",
        "audio/mpeg" => "mp3",
        "audio/mp4" | "audio/x-m4a" => "m4a",
        "audio/flac" => "flac",
        "audio/wav" | "audio/x-wav" => "wav",
        "audio/ogg" => "ogg",
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        "text/plain" => "txt",
        "text/csv" => "csv",
        "text/html" => "html",
        _ => return None,
    })
}

/// Pick a path in `dir` that neither exists on disk nor is reserved by another download.
pub fn unique_path(dir: &Path, name: &str, taken: &HashSet<PathBuf>) -> PathBuf {
    let free = |p: &Path| !p.exists() && !taken.contains(p) && !part_path_for(p).exists();
    let first = dir.join(name);
    if free(&first) {
        return first;
    }
    let (stem, ext) = split_ext(name);
    for i in 1..10_000 {
        let candidate = if ext.is_empty() {
            dir.join(format!("{stem} ({i})"))
        } else {
            dir.join(format!("{stem} ({i}).{ext}"))
        };
        if free(&candidate) {
            return candidate;
        }
    }
    dir.join(format!("{}-{name}", now_secs()))
}

/// The temporary file a download is written to until it completes.
pub fn part_path_for(final_path: &Path) -> PathBuf {
    let mut s = final_path.as_os_str().to_os_string();
    s.push(".part");
    PathBuf::from(s)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Category {
    Video,
    Audio,
    Archive,
    Document,
    Program,
    Image,
    Other,
}

impl Category {
    pub const ALL: [Category; 7] = [
        Category::Video,
        Category::Audio,
        Category::Archive,
        Category::Document,
        Category::Program,
        Category::Image,
        Category::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Category::Video => "Video",
            Category::Audio => "Music",
            Category::Archive => "Archives",
            Category::Document => "Documents",
            Category::Program => "Programs",
            Category::Image => "Images",
            Category::Other => "Other",
        }
    }
}

pub fn category_of(file_name: &str) -> Category {
    let ext = split_ext(file_name).1.to_ascii_lowercase();
    match ext.as_str() {
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "wmv" | "flv" | "m4v" | "ts" | "mpg" | "mpeg" | "3gp" => Category::Video,
        "mp3" | "m4a" | "flac" | "wav" | "ogg" | "opus" | "aac" | "wma" => Category::Audio,
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "zst" | "tgz" | "iso" | "img" | "cab" => Category::Archive,
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "csv" | "epub" | "mobi" | "md" | "rtf"
        | "odt" | "json" | "xml" | "html" => Category::Document,
        "exe" | "msi" | "apk" | "aab" | "dmg" | "pkg" | "deb" | "rpm" | "appimage" | "jar" | "bat" | "sh" | "ipa"
        | "msix" => Category::Program,
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "svg" | "tiff" | "heic" | "psd" | "ico" | "avif" => {
            Category::Image
        }
        _ => Category::Other,
    }
}

pub fn open_path(path: &Path) {
    let _ = open::that_detached(path);
}

/// Reveal a file in the system file manager (selecting it where the platform allows).
pub fn reveal_in_folder(path: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Explorer wants exactly `/select,"C:\path\file"`; the standard argument quoting would
        // wrap the whole thing in quotes instead, so the argument is passed through untouched.
        let arg = format!("/select,\"{}\"", path.display());
        if std::process::Command::new("explorer.exe").raw_arg(arg).spawn().is_ok() {
            return;
        }
    }
    #[cfg(target_os = "macos")]
    {
        if std::process::Command::new("open").arg("-R").arg(path).spawn().is_ok() {
            return;
        }
    }
    let target = if path.is_dir() { path } else { path.parent().unwrap_or(path) };
    let _ = open::that_detached(target);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_disposition_forms() {
        assert_eq!(
            filename_from_content_disposition("attachment; filename=\"report 2026.pdf\"").as_deref(),
            Some("report 2026.pdf")
        );
        assert_eq!(
            filename_from_content_disposition("attachment; filename=plain.zip").as_deref(),
            Some("plain.zip")
        );
        assert_eq!(
            filename_from_content_disposition("attachment; filename=\"fallback.bin\"; filename*=UTF-8''%E0%A4%B9%E0%A4%BF%E0%A4%82%E0%A4%A6%E0%A5%80.mp4")
                .as_deref(),
            Some("हिंदी.mp4")
        );
        assert_eq!(
            filename_from_content_disposition("attachment; filename=\"a;b.txt\"").as_deref(),
            Some("a;b.txt")
        );
        assert_eq!(
            filename_from_content_disposition("attachment; filename=\"..\\..\\evil.exe\"").as_deref(),
            Some("evil.exe")
        );
        assert_eq!(filename_from_content_disposition("inline"), None);
    }

    #[test]
    fn sanitizing() {
        assert_eq!(sanitize_filename("a<b>c:d\"e/f\\g|h?i*j.txt"), "a_b_c_d_e_f_g_h_i_j.txt");
        assert_eq!(sanitize_filename("trailing. . "), "trailing");
        assert_eq!(sanitize_filename("CON.txt"), "_CON.txt");
        assert_eq!(sanitize_filename(""), "download");
        assert!(sanitize_filename(&"x".repeat(400)).chars().count() <= 180);
    }

    #[test]
    fn url_names() {
        assert_eq!(
            filename_from_url("https://example.com/files/My%20File.zip?token=1").as_deref(),
            Some("My File.zip")
        );
        assert_eq!(filename_from_url("https://example.com/"), None);
    }

    #[test]
    fn formatting() {
        assert_eq!(fmt_bytes(0), "0 B");
        assert_eq!(fmt_bytes(1536), "1.50 KB");
        assert_eq!(fmt_bytes(250 * 1024 * 1024), "250 MB");
        assert_eq!(fmt_duration(75), "1m 15s");
        assert_eq!(fmt_duration(3725), "1h 02m");
    }

    #[test]
    fn categories() {
        assert_eq!(category_of("movie.MKV"), Category::Video);
        assert_eq!(category_of("setup.exe"), Category::Program);
        assert_eq!(category_of("noext"), Category::Other);
    }
}
