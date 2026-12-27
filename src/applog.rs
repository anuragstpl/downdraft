//! A small plain-text log next to the settings.
//!
//! The Windows build has no console, so without this a start-up failure leaves no trace at all.
//! Every start writes a few lines here, and a crash writes its reason.

use crate::config;
use parking_lot::Mutex;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_BYTES: u64 = 256 * 1024;
const KEEP_BYTES: usize = 64 * 1024;

static LOCK: Mutex<()> = Mutex::new(());
static DIALOG_SHOWN: AtomicBool = AtomicBool::new(false);

pub fn path() -> PathBuf {
    config::data_dir().join("slipstream.log")
}

/// Trim an overgrown log and make panics leave a message behind. Call once, early.
pub fn init() {
    trim();
    #[cfg(windows)]
    crate::native_crash::install(|text| line(text));
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("unnamed").to_string();
        let trace = std::backtrace::Backtrace::force_capture().to_string();
        let trace: String = trace.lines().take(48).collect::<Vec<_>>().join("\n");
        line(format!("CRASH in thread '{name}': {info}\n{trace}"));
        previous(info);
        // A crash on the main thread takes the window with it; say why instead of vanishing.
        if name == "main" && !DIALOG_SHOWN.swap(true, Ordering::SeqCst) {
            fatal_dialog(&format!(
                "Slipstream ran into a problem and has to close.\n\n{info}\n\nDetails were saved to:\n{}",
                path().display()
            ));
        }
    }));
}

/// Append one entry. Never fails loudly: logging must not be able to break the app.
pub fn line(message: impl AsRef<str>) {
    let _guard = LOCK.lock();
    let _ = std::fs::create_dir_all(config::data_dir());
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path()) {
        let _ = writeln!(file, "[{}] {}", timestamp(), message.as_ref());
    }
}

/// Tell the user about a problem that stops the app. On Windows that is a message box
/// (there is no console); elsewhere the terminal is enough.
pub fn fatal_dialog(text: &str) {
    eprintln!("{text}");
    #[cfg(all(windows, feature = "gui"))]
    {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title(config::APP_NAME)
            .set_description(text)
            .show();
    }
}

fn trim() {
    let path = path();
    let Ok(meta) = std::fs::metadata(&path) else { return };
    if meta.len() <= MAX_BYTES {
        return;
    }
    let Ok(bytes) = std::fs::read(&path) else { return };
    let tail = &bytes[bytes.len().saturating_sub(KEEP_BYTES)..];
    // Start at a line boundary so the first kept entry is whole.
    let start = tail.iter().position(|b| *b == b'\n').map_or(0, |i| i + 1);
    let _ = std::fs::write(&path, &tail[start..]);
}

/// UTC, `2026-12-27 02:15:09Z`.
fn timestamp() -> String {
    format_utc(crate::util::now_secs())
}

fn format_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}Z",
        rem / 3_600,
        rem % 3_600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::format_utc;

    #[test]
    fn utc_timestamps() {
        assert_eq!(format_utc(0), "1970-01-01 00:00:00Z");
        assert_eq!(format_utc(951_782_400), "2000-02-29 00:00:00Z");
        assert_eq!(format_utc(1_798_216_435), "2026-12-25 16:33:55Z");
        assert_eq!(format_utc(1_798_329_599), "2026-12-26 23:59:59Z");
    }

    #[test]
    fn a_crash_leaves_its_reason_in_the_log() {
        let dir = std::env::temp_dir().join(format!("slipstream-log-test-{}", std::process::id()));
        std::env::set_var("SLIPSTREAM_DATA_DIR", &dir);
        super::init();
        let worker = std::thread::Builder::new().name("worker".into()).spawn(|| panic!("boom for the log")).unwrap();
        assert!(worker.join().is_err());
        let _ = std::panic::take_hook();
        let text = std::fs::read_to_string(super::path()).unwrap();
        std::env::remove_var("SLIPSTREAM_DATA_DIR");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(text.contains("CRASH in thread 'worker'"), "{text}");
        assert!(text.contains("boom for the log"), "{text}");
    }
}
