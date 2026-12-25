//! Saves the download list so unfinished downloads survive a restart.

use super::segments::SegTable;
use super::{Download, Inner, Status, STOP_NONE};
use crate::config;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8};
use std::sync::Arc;
use std::time::Instant;
use tokio_util::sync::CancellationToken;

#[derive(Serialize, Deserialize)]
struct Record {
    id: u64,
    url: String,
    #[serde(default)]
    referrer: Option<String>,
    #[serde(default)]
    cookies: Option<String>,
    #[serde(default)]
    user_agent: Option<String>,
    #[serde(default)]
    from_browser: bool,
    added_at: u64,
    status: Status,
    #[serde(default)]
    error: Option<String>,
    file_name: String,
    #[serde(default)]
    name_locked: bool,
    dir: PathBuf,
    #[serde(default)]
    part_path: Option<PathBuf>,
    #[serde(default)]
    final_path: Option<PathBuf>,
    #[serde(default)]
    total: Option<u64>,
    #[serde(default)]
    resumable: bool,
    #[serde(default)]
    etag: Option<String>,
    #[serde(default)]
    last_modified: Option<String>,
    #[serde(default)]
    final_url: Option<String>,
    #[serde(default)]
    mime: Option<String>,
    #[serde(default)]
    segs: SegTable,
    max_conns: usize,
    #[serde(default)]
    active_ms: u64,
    #[serde(default)]
    completed_at: Option<u64>,
}

#[derive(Serialize, Deserialize, Default)]
struct StoreFile {
    version: u32,
    next_id: u64,
    downloads: Vec<Record>,
}

fn path() -> PathBuf {
    config::data_dir().join("downloads.json")
}

pub(super) fn save(list: &[Arc<Download>]) {
    let mut file = StoreFile { version: 1, next_id: 1, downloads: Vec::with_capacity(list.len()) };
    for dl in list {
        let inner = dl.inner.lock();
        let done = inner.status == Status::Completed;
        file.next_id = file.next_id.max(dl.id + 1);
        file.downloads.push(Record {
            id: dl.id,
            url: dl.url.clone(),
            referrer: dl.referrer.clone(),
            // Session cookies are only kept while they are still needed to finish the download.
            cookies: if done { None } else { dl.cookies.clone() },
            user_agent: dl.user_agent.clone(),
            from_browser: dl.from_browser,
            added_at: dl.added_at,
            status: inner.status,
            error: inner.error.clone(),
            file_name: inner.file_name.clone(),
            name_locked: inner.name_locked,
            dir: inner.dir.clone(),
            part_path: inner.part_path.clone(),
            final_path: inner.final_path.clone(),
            total: inner.total,
            resumable: inner.resumable,
            etag: inner.etag.clone(),
            last_modified: inner.last_modified.clone(),
            final_url: inner.final_url.clone(),
            mime: inner.mime.clone(),
            segs: if done { SegTable::default() } else { inner.segs.clone() },
            max_conns: inner.max_conns,
            active_ms: inner.active_ms,
            completed_at: inner.completed_at,
        });
    }
    let _ = std::fs::create_dir_all(config::data_dir());
    if let Ok(bytes) = serde_json::to_vec(&file) {
        let _ = config::write_atomic(&path(), &bytes);
    }
}

/// Returns the saved downloads and the next free id.
pub(super) fn load(resume_unfinished: bool) -> (Vec<Arc<Download>>, u64) {
    let Ok(bytes) = std::fs::read(path()) else { return (Vec::new(), 1) };
    let Ok(file) = serde_json::from_slice::<StoreFile>(&bytes) else { return (Vec::new(), 1) };
    let mut next_id = file.next_id.max(1);
    let mut out = Vec::with_capacity(file.downloads.len());
    for mut r in file.downloads {
        next_id = next_id.max(r.id + 1);
        r.segs.reset_runtime();

        // Anything that was in flight when the app closed either continues or waits as paused.
        let status = match r.status {
            Status::Connecting | Status::Downloading | Status::Queued => {
                if resume_unfinished {
                    Status::Queued
                } else {
                    Status::Paused
                }
            }
            other => other,
        };
        // If the partial file vanished there is nothing to resume from.
        let part_ok = r.part_path.as_ref().is_some_and(|p| p.exists());
        if status != Status::Completed && !part_ok {
            r.segs = SegTable::default();
            r.part_path = None;
        }
        let downloaded = if status == Status::Completed { r.total.unwrap_or(0) } else { r.segs.written_total() };

        out.push(Arc::new(Download {
            id: r.id,
            url: r.url,
            referrer: r.referrer,
            cookies: r.cookies,
            user_agent: r.user_agent,
            from_browser: r.from_browser,
            added_at: r.added_at,
            downloaded: AtomicU64::new(downloaded),
            inner: Mutex::new(Inner {
                status,
                error: r.error,
                file_name: r.file_name,
                name_locked: r.name_locked,
                dir: r.dir,
                part_path: r.part_path,
                final_path: r.final_path,
                total: r.total,
                resumable: r.resumable,
                etag: r.etag,
                last_modified: r.last_modified,
                final_url: r.final_url,
                mime: r.mime,
                segs: r.segs,
                max_conns: r.max_conns.clamp(1, config::MAX_CONNECTIONS),
                active_conns: 0,
                speed: 0.0,
                speed_hist: VecDeque::new(),
                last_bytes: downloaded,
                last_tick: Instant::now(),
                active_ms: r.active_ms,
                completed_at: r.completed_at,
            }),
            cancel: Mutex::new(CancellationToken::new()),
            stop: AtomicU8::new(STOP_NONE),
            running: AtomicBool::new(false),
        }));
    }
    (out, next_id)
}
