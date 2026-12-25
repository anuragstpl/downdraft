//! One download, start to finish: probe the server, split the file, run the connections.

use super::segments::{SegTable, UNKNOWN_END};
use super::{fsx, AddRequest, Download, Manager, Status};
use crate::util;
use futures_util::StreamExt;
use parking_lot::Mutex;
use reqwest::header::{
    HeaderMap, ACCEPT, ACCEPT_ENCODING, ACCEPT_RANGES, CONTENT_DISPOSITION, CONTENT_RANGE, CONTENT_TYPE, COOKIE,
    ETAG, LAST_MODIFIED, RANGE, REFERER, USER_AGENT,
};
use reqwest::StatusCode;
use std::fs::{File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// Received data is collected up to this size before it is written out in one go.
const FLUSH_BYTES: usize = 512 * 1024;
/// A connection that delivers nothing for this long is dropped and replaced.
const STALL_TIMEOUT: Duration = Duration::from_secs(15);
/// How long to wait for response headers.
const HEADER_TIMEOUT: Duration = Duration::from_secs(40);
/// Consecutive failures a single connection tolerates before it gives up.
const MAX_NETWORK_FAILURES: u32 = 8;
/// Same, when the server actively refuses (429, 503, 403…): it usually means "too many connections".
const MAX_REFUSALS: u32 = 3;

pub(super) enum Outcome {
    Completed,
    Stopped,
    Failed(String),
}

enum Attempt {
    Done(Outcome),
    /// Start over from byte 0; `single` = do not use range requests this time.
    Restart { single: bool },
}

enum SegErr {
    /// Paused, removed, or a sibling connection hit something fatal.
    Stop,
    /// Worth trying again after a pause.
    Retry { msg: String, refused: bool },
    /// What is on disk can no longer be trusted or continued.
    Restart { single: bool, reason: String },
    /// No point in retrying (disk full, permission denied…).
    Fatal(String),
}

struct Ctx {
    dl: Arc<Download>,
    mgr: Arc<Manager>,
    cancel: CancellationToken,
    user_agent: String,
    restart: Mutex<Option<(bool, String)>>,
    fatal: Mutex<Option<String>>,
    last_error: Mutex<Option<String>>,
}

pub(super) async fn run(dl: Arc<Download>, mgr: Arc<Manager>, cancel: CancellationToken) -> Outcome {
    let mut force_single = false;
    let mut restarts = 0;
    loop {
        match attempt(&dl, &mgr, &cancel, force_single).await {
            Attempt::Done(outcome) => return outcome,
            Attempt::Restart { single } => {
                restarts += 1;
                if restarts > 2 {
                    return Outcome::Failed("The server keeps changing the file; giving up.".into());
                }
                force_single |= single;
                reset_progress(&dl);
            }
        }
    }
}

async fn attempt(dl: &Arc<Download>, mgr: &Arc<Manager>, cancel: &CancellationToken, force_single: bool) -> Attempt {
    let user_agent = dl.user_agent.clone().unwrap_or_else(|| mgr.settings.read().effective_user_agent());

    // Can we continue from what is already on disk?
    let resume = {
        let mut inner = dl.inner.lock();
        let ok = !force_single
            && inner.resumable
            && inner.total.is_some()
            && !inner.segs.is_empty()
            && inner.part_path.as_ref().is_some_and(|p| p.exists());
        if ok {
            inner.segs.reset_runtime();
            let have = inner.segs.written_total();
            dl.downloaded.store(have, Ordering::Relaxed);
            inner.last_bytes = have;
        }
        ok
    };

    let mut first: Option<reqwest::Response> = None;
    if !resume {
        reset_progress(dl);
        let probe = match probe(dl, mgr, cancel, &user_agent, force_single).await {
            Ok(p) => p,
            Err(SegErr::Stop) => return Attempt::Done(Outcome::Stopped),
            Err(SegErr::Fatal(msg)) | Err(SegErr::Retry { msg, .. }) | Err(SegErr::Restart { reason: msg, .. }) => {
                return Attempt::Done(Outcome::Failed(msg))
            }
        };
        if cancel.is_cancelled() {
            return Attempt::Done(Outcome::Stopped);
        }
        match tokio::task::block_in_place(|| prepare_file(dl, mgr, &probe)) {
            Ok(()) => first = Some(probe.resp),
            Err(msg) => return Attempt::Done(Outcome::Failed(msg)),
        }
    }

    let connections = {
        let mut inner = dl.inner.lock();
        if inner.status == Status::Connecting {
            inner.status = Status::Downloading;
        }
        if inner.resumable {
            inner.max_conns
        } else {
            1
        }
    };
    mgr.request_repaint();

    let ctx = Arc::new(Ctx {
        dl: dl.clone(),
        mgr: mgr.clone(),
        cancel: cancel.child_token(),
        user_agent,
        restart: Mutex::new(None),
        fatal: Mutex::new(None),
        last_error: Mutex::new(None),
    });

    let mut workers = tokio::task::JoinSet::new();
    let mut spawned = 0;
    // The probe response is already streaming the file from byte 0: hand it to the first worker.
    if let Some(resp) = first {
        if dl.inner.lock().segs.acquire_index(0) {
            workers.spawn(worker(ctx.clone(), Some((0, resp))));
            spawned += 1;
        }
    }
    while spawned < connections {
        workers.spawn(worker(ctx.clone(), None));
        spawned += 1;
    }
    while workers.join_next().await.is_some() {}

    if let Some((single, _reason)) = ctx.restart.lock().take() {
        if !cancel.is_cancelled() {
            return Attempt::Restart { single };
        }
    }
    if cancel.is_cancelled() {
        return Attempt::Done(Outcome::Stopped);
    }
    let complete = dl.inner.lock().segs.is_complete();
    if complete {
        return match tokio::task::block_in_place(|| finalize(dl, mgr)) {
            Ok(()) => Attempt::Done(Outcome::Completed),
            Err(msg) => Attempt::Done(Outcome::Failed(msg)),
        };
    }
    let msg = ctx
        .fatal
        .lock()
        .take()
        .or_else(|| ctx.last_error.lock().take())
        .unwrap_or_else(|| "The connection was lost.".to_string());
    Attempt::Done(Outcome::Failed(msg))
}

/// Forget everything that was downloaded so far.
fn reset_progress(dl: &Download) {
    let mut inner = dl.inner.lock();
    if let Some(p) = inner.part_path.take() {
        let _ = std::fs::remove_file(p);
    }
    inner.segs = SegTable::default();
    inner.total = None;
    inner.final_path = None;
    inner.final_url = None;
    inner.resumable = false;
    inner.etag = None;
    inner.last_modified = None;
    inner.last_bytes = 0;
    dl.downloaded.store(0, Ordering::Relaxed);
}

// ------------------------------------------------------------------------------------------------
// Probe
// ------------------------------------------------------------------------------------------------

struct Probe {
    resp: reqwest::Response,
    total: Option<u64>,
    resumable: bool,
    etag: Option<String>,
    last_modified: Option<String>,
    name: Option<String>,
    mime: Option<String>,
    final_url: String,
}

fn request(dl: &Download, client: &reqwest::Client, url: &str, user_agent: &str) -> reqwest::RequestBuilder {
    let mut rb = client
        .get(url)
        .header(ACCEPT, "*/*")
        // Byte offsets only make sense on the raw file, so never let the server compress it.
        .header(ACCEPT_ENCODING, "identity")
        .header(USER_AGENT, user_agent);
    if let Some(r) = &dl.referrer {
        rb = rb.header(REFERER, r);
    }
    if let Some(c) = &dl.cookies {
        // Cookies belong to the site the download came from; never hand them to another host.
        if util::same_host(url, &dl.url) {
            rb = rb.header(COOKIE, c);
        }
    }
    rb
}

/// The first request. It asks for the whole file as a range (`bytes=0-`), which tells us the
/// size and whether ranges work, and its body doubles as the stream for the first segment —
/// so no round trip is wasted before data starts flowing.
async fn probe(
    dl: &Arc<Download>,
    mgr: &Arc<Manager>,
    cancel: &CancellationToken,
    user_agent: &str,
    force_single: bool,
) -> Result<Probe, SegErr> {
    let mut use_range = !force_single;
    let mut tries = 0u32;
    loop {
        tries += 1;
        let mut rb = request(dl, mgr.client(), &dl.url, user_agent);
        if use_range {
            rb = rb.header(RANGE, "bytes=0-");
        }
        let sent = tokio::select! {
            _ = cancel.cancelled() => return Err(SegErr::Stop),
            r = tokio::time::timeout(HEADER_TIMEOUT, rb.send()) => r,
        };
        let resp = match sent {
            Ok(Ok(resp)) => resp,
            Ok(Err(e)) if e.is_builder() => return Err(SegErr::Fatal("This address is not a valid link.".into())),
            other => {
                let msg = match other {
                    Ok(Err(e)) => describe(&e),
                    _ => "The server did not answer in time.".to_string(),
                };
                if tries >= 4 {
                    return Err(SegErr::Fatal(msg));
                }
                pause(backoff(tries), cancel).await?;
                continue;
            }
        };

        let status = resp.status();
        if status == StatusCode::RANGE_NOT_SATISFIABLE && use_range {
            // Typical for empty files. Ask again without a range.
            use_range = false;
            continue;
        }
        if status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
            if tries >= 4 {
                return Err(SegErr::Fatal(http_error(status)));
            }
            pause(backoff(tries), cancel).await?;
            continue;
        }
        if !status.is_success() {
            return Err(SegErr::Fatal(http_error(status)));
        }

        let headers = resp.headers();
        let (total, resumable) = if status == StatusCode::PARTIAL_CONTENT {
            match content_range(headers) {
                Some((0, Some(total))) => (Some(total), true),
                Some((0, None)) => (None, false),
                _ => return Err(SegErr::Fatal("The server sent a byte range that was not asked for.".into())),
            }
        } else {
            let total = resp.content_length();
            let accepts = header_str(headers, ACCEPT_RANGES).is_some_and(|v| v.to_ascii_lowercase().contains("bytes"));
            (total, !force_single && accepts && total.is_some())
        };

        return Ok(Probe {
            total,
            resumable,
            etag: header_str(headers, ETAG),
            last_modified: header_str(headers, LAST_MODIFIED),
            name: headers
                .get(CONTENT_DISPOSITION)
                .and_then(|v| util::filename_from_content_disposition(&String::from_utf8_lossy(v.as_bytes()))),
            mime: header_str(headers, CONTENT_TYPE),
            final_url: resp.url().to_string(),
            resp,
        });
    }
}

/// Decide the file name, create the (sparse, full-size) part file and plan the segments.
fn prepare_file(dl: &Arc<Download>, mgr: &Arc<Manager>, probe: &Probe) -> Result<(), String> {
    let taken = mgr.reserved_paths(dl.id);
    let mut inner = dl.inner.lock();

    let mut name = if inner.name_locked {
        inner.file_name.clone()
    } else {
        probe
            .name
            .clone()
            .or_else(|| util::filename_from_url(&probe.final_url))
            .or_else(|| util::filename_from_url(&dl.url))
            .unwrap_or_else(|| "download".to_string())
    };
    if util::split_ext(&name).1.is_empty() {
        if let Some(ext) = probe.mime.as_deref().and_then(util::ext_for_mime) {
            name = format!("{name}.{ext}");
        }
    }

    std::fs::create_dir_all(&inner.dir)
        .map_err(|e| format!("Could not create the folder {}: {e}", inner.dir.display()))?;
    let final_path = util::unique_path(&inner.dir, &name, &taken);
    let part_path = util::part_path_for(&final_path);
    let file = File::create(&part_path).map_err(|e| format!("Could not create {}: {e}", part_path.display()))?;
    if let Some(total) = probe.total {
        fsx::mark_sparse(&file);
        file.set_len(total).map_err(|e| format!("Not enough room for the file: {e}"))?;
    }
    drop(file);

    inner.file_name = final_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or(name);
    inner.final_path = Some(final_path);
    inner.part_path = Some(part_path);
    inner.total = probe.total;
    inner.resumable = probe.resumable;
    inner.etag = probe.etag.clone();
    inner.last_modified = probe.last_modified.clone();
    inner.final_url = Some(probe.final_url.clone());
    inner.mime = probe.mime.clone();
    inner.segs = SegTable::plan(probe.total, if probe.resumable { inner.max_conns } else { 1 });
    Ok(())
}

/// Move the finished part file to its final name.
fn finalize(dl: &Arc<Download>, mgr: &Arc<Manager>) -> Result<(), String> {
    let taken = mgr.reserved_paths(dl.id);
    let (part, target) = {
        let inner = dl.inner.lock();
        let part = inner.part_path.clone().ok_or("The partial file went missing.")?;
        let planned = inner.final_path.clone().unwrap_or_else(|| inner.dir.join(&inner.file_name));
        let target = if planned.exists() { util::unique_path(&inner.dir, &inner.file_name, &taken) } else { planned };
        (part, target)
    };
    fsx::rename_patiently(&part, &target)
        .map_err(|e| format!("The download finished but could not be moved into place: {e}"))?;
    let mut inner = dl.inner.lock();
    if let Some(n) = target.file_name() {
        inner.file_name = n.to_string_lossy().to_string();
    }
    inner.final_path = Some(target);
    inner.part_path = None;
    if inner.total.is_none() {
        inner.total = Some(dl.downloaded.load(Ordering::Relaxed));
    }
    Ok(())
}

// ------------------------------------------------------------------------------------------------
// Connections
// ------------------------------------------------------------------------------------------------

/// One connection. It keeps taking segments (stealing halves of other connections' work when
/// its own is done) until nothing is left.
async fn worker(ctx: Arc<Ctx>, mut initial: Option<(usize, reqwest::Response)>) {
    let dl = &ctx.dl;
    let mut failures = 0u32;
    loop {
        if ctx.cancel.is_cancelled() {
            return;
        }
        let (idx, resp) = match initial.take() {
            Some((idx, resp)) => (idx, Some(resp)),
            None => {
                let mut inner = dl.inner.lock();
                let can_split = inner.resumable;
                match inner.segs.acquire(can_split) {
                    Some(idx) => (idx, None),
                    None => return,
                }
            }
        };
        let before = dl.inner.lock().segs.segs[idx].written;
        let result = fetch_segment(&ctx, idx, resp).await;
        let progressed = {
            let mut inner = dl.inner.lock();
            let lost = inner.segs.release(idx);
            if lost > 0 {
                dl.downloaded.fetch_sub(lost, Ordering::Relaxed);
            }
            inner.segs.segs[idx].written > before
        };
        match result {
            Ok(()) => failures = 0,
            Err(SegErr::Stop) => return,
            Err(SegErr::Restart { single, reason }) => {
                *ctx.restart.lock() = Some((single, reason));
                ctx.cancel.cancel();
                return;
            }
            Err(SegErr::Fatal(msg)) => {
                *ctx.fatal.lock() = Some(msg);
                ctx.cancel.cancel();
                return;
            }
            Err(SegErr::Retry { msg, refused }) => {
                if progressed {
                    failures = 0;
                }
                failures += 1;
                *ctx.last_error.lock() = Some(msg);
                let limit = if refused { MAX_REFUSALS } else { MAX_NETWORK_FAILURES };
                if failures > limit {
                    // This connection gives up; the others pick up its segment.
                    return;
                }
                if pause(backoff(failures), &ctx.cancel).await.is_err() {
                    return;
                }
            }
        }
    }
}

async fn fetch_segment(ctx: &Ctx, idx: usize, initial: Option<reqwest::Response>) -> Result<(), SegErr> {
    let dl = &ctx.dl;
    let (resumable, part_path) = {
        let mut inner = dl.inner.lock();
        if !inner.resumable && initial.is_none() {
            // No range support: the only way to continue is from the very beginning.
            inner.segs.rewind(idx);
            inner.last_bytes = 0;
            dl.downloaded.store(0, Ordering::Relaxed);
        }
        (inner.resumable, inner.part_path.clone())
    };
    let part_path = part_path.ok_or_else(|| SegErr::Fatal("The partial file went missing.".into()))?;
    let (start, end) = dl.inner.lock().segs.range(idx);
    if start >= end {
        return Ok(());
    }

    let resp = match initial {
        Some(resp) => resp,
        None => open_stream(ctx, start, end, resumable).await?,
    };

    // Every connection has its own handle and writes straight to its own offset of the final
    // file, so nothing has to be stitched together at the end.
    let mut file = OpenOptions::new()
        .write(true)
        .open(&part_path)
        .and_then(|mut f| f.seek(SeekFrom::Start(start)).map(|_| f))
        .map_err(|e| SegErr::Fatal(format!("Could not open the partial file: {e}")))?;

    let mut stream = resp.bytes_stream();
    let mut buf: Vec<u8> = Vec::with_capacity(FLUSH_BYTES + 128 * 1024);

    loop {
        let next = tokio::select! {
            biased;
            _ = ctx.cancel.cancelled() => {
                flush(&mut file, &mut buf, dl, idx)?;
                return Err(SegErr::Stop);
            }
            n = tokio::time::timeout(STALL_TIMEOUT, stream.next()) => n,
        };
        let chunk = match next {
            Err(_) => {
                flush(&mut file, &mut buf, dl, idx)?;
                return Err(SegErr::Retry { msg: "The connection stalled.".into(), refused: false });
            }
            Ok(None) => {
                flush(&mut file, &mut buf, dl, idx)?;
                let mut inner = dl.inner.lock();
                if inner.segs.segs[idx].end == UNKNOWN_END {
                    // Stream of unknown length: the end of the stream is the end of the file.
                    let total = inner.segs.finish_unknown(idx);
                    inner.total = Some(total);
                    return Ok(());
                }
                if inner.segs.segs[idx].done() {
                    return Ok(());
                }
                return Err(SegErr::Retry { msg: "The server closed the connection early.".into(), refused: false });
            }
            Ok(Some(Err(e))) => {
                flush(&mut file, &mut buf, dl, idx)?;
                return Err(SegErr::Retry { msg: describe(&e), refused: false });
            }
            Ok(Some(Ok(chunk))) => chunk,
        };

        let wait = ctx.mgr.limiter.reserve(chunk.len());
        if !wait.is_zero() {
            tokio::select! {
                _ = ctx.cancel.cancelled() => {
                    flush(&mut file, &mut buf, dl, idx)?;
                    return Err(SegErr::Stop);
                }
                _ = tokio::time::sleep(wait) => {}
            }
        }

        // Another connection may have taken over the tail of this segment in the meantime;
        // `claim` only hands out the bytes that are still ours.
        let (allowed, finished) = {
            let mut inner = dl.inner.lock();
            let allowed = inner.segs.claim(idx, chunk.len());
            (allowed, allowed < chunk.len() || inner.segs.segs[idx].done())
        };
        if allowed > 0 {
            buf.extend_from_slice(&chunk[..allowed]);
            dl.downloaded.fetch_add(allowed as u64, Ordering::Relaxed);
        }
        if finished || buf.len() >= FLUSH_BYTES {
            flush(&mut file, &mut buf, dl, idx)?;
        }
        if finished {
            return Ok(());
        }
    }
}

fn flush(file: &mut File, buf: &mut Vec<u8>, dl: &Download, idx: usize) -> Result<(), SegErr> {
    if buf.is_empty() {
        return Ok(());
    }
    // Disk writes can block; tell the runtime so the other connections keep receiving.
    let result = tokio::task::block_in_place(|| file.write_all(buf));
    match result {
        Ok(()) => {
            dl.inner.lock().segs.mark_written(idx, buf.len());
            buf.clear();
            Ok(())
        }
        Err(e) => {
            buf.clear();
            Err(SegErr::Fatal(format!("Could not write to disk: {e}")))
        }
    }
}

/// Open a connection for bytes `start..end`.
async fn open_stream(ctx: &Ctx, start: u64, end: u64, resumable: bool) -> Result<reqwest::Response, SegErr> {
    let dl = &ctx.dl;
    let (final_url, total, etag, last_modified) = {
        let inner = dl.inner.lock();
        (inner.final_url.clone(), inner.total, inner.etag.clone(), inner.last_modified.clone())
    };
    // Go straight to where the redirects ended; fall back to the original link if that
    // address has expired (signed CDN links often do).
    let mut urls: Vec<String> = Vec::with_capacity(2);
    if let Some(f) = final_url.filter(|f| *f != dl.url) {
        urls.push(f);
    }
    urls.push(dl.url.clone());

    let last = urls.len() - 1;
    for (i, url) in urls.iter().enumerate() {
        let mut rb = request(dl, ctx.mgr.client(), url, &ctx.user_agent);
        if resumable {
            let range = if end == UNKNOWN_END { format!("bytes={start}-") } else { format!("bytes={start}-{}", end - 1) };
            rb = rb.header(RANGE, range);
        }
        let sent = tokio::select! {
            _ = ctx.cancel.cancelled() => return Err(SegErr::Stop),
            r = tokio::time::timeout(HEADER_TIMEOUT, rb.send()) => r,
        };
        let resp = match sent {
            Ok(Ok(resp)) => resp,
            Ok(Err(e)) => return Err(SegErr::Retry { msg: describe(&e), refused: false }),
            Err(_) => return Err(SegErr::Retry { msg: "The server did not answer in time.".into(), refused: false }),
        };
        let status = resp.status();

        if !resumable {
            if status.is_success() {
                return Ok(resp);
            }
            return Err(classify(status));
        }

        match status {
            StatusCode::PARTIAL_CONTENT => {
                let headers = resp.headers();
                match content_range(headers) {
                    Some((s, _)) if s != start => {
                        return Err(SegErr::Retry {
                            msg: "The server answered with the wrong byte range.".into(),
                            refused: true,
                        })
                    }
                    Some((_, Some(t))) if total.is_some_and(|expected| expected != t) => {
                        return Err(SegErr::Restart {
                            single: false,
                            reason: "The file changed on the server.".into(),
                        })
                    }
                    _ => {}
                }
                // Both validators changed → it really is a different file now.
                let etag_changed = matches!((&etag, header_str(headers, ETAG)), (Some(a), Some(b)) if *a != b);
                let date_changed =
                    matches!((&last_modified, header_str(headers, LAST_MODIFIED)), (Some(a), Some(b)) if *a != b);
                if etag_changed && date_changed {
                    return Err(SegErr::Restart { single: false, reason: "The file changed on the server.".into() });
                }
                if i == last && urls.len() > 1 {
                    // The original link redirected somewhere new; remember it.
                    dl.inner.lock().final_url = Some(resp.url().to_string());
                }
                return Ok(resp);
            }
            StatusCode::OK => {
                // The server ignored the range. Parallel download is impossible here.
                return Err(SegErr::Restart {
                    single: true,
                    reason: "The server stopped honouring byte ranges.".into(),
                });
            }
            StatusCode::RANGE_NOT_SATISFIABLE => {
                return Err(SegErr::Restart { single: false, reason: "The file changed on the server.".into() });
            }
            s if i < last
                && matches!(
                    s,
                    StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN | StatusCode::NOT_FOUND | StatusCode::GONE
                ) =>
            {
                continue; // expired redirect target → resolve the original link again
            }
            s => return Err(classify(s)),
        }
    }
    Err(SegErr::Retry { msg: "Could not open a connection.".into(), refused: false })
}

fn classify(status: StatusCode) -> SegErr {
    SegErr::Retry { msg: http_error(status), refused: !status.is_server_error() || status.as_u16() == 503 }
}

// ------------------------------------------------------------------------------------------------
// Preflight for browser hand-over
// ------------------------------------------------------------------------------------------------

pub(super) async fn preflight(
    mgr: &Manager,
    req: &AddRequest,
    expect_size: Option<u64>,
    expect_mime: Option<&str>,
) -> Result<(), String> {
    let user_agent = req.user_agent.clone().unwrap_or_else(|| mgr.settings.read().effective_user_agent());
    let mut rb = mgr
        .client()
        .get(&req.url)
        .header(ACCEPT, "*/*")
        .header(ACCEPT_ENCODING, "identity")
        .header(USER_AGENT, user_agent)
        .header(RANGE, "bytes=0-0");
    if let Some(r) = &req.referrer {
        if reqwest::header::HeaderValue::from_str(r).is_ok() {
            rb = rb.header(REFERER, r);
        }
    }
    if let Some(c) = &req.cookies {
        if !c.is_empty() && reqwest::header::HeaderValue::from_str(c).is_ok() {
            rb = rb.header(COOKIE, c);
        }
    }
    let resp = match tokio::time::timeout(Duration::from_secs(12), rb.send()).await {
        Ok(Ok(resp)) => resp,
        Ok(Err(e)) => return Err(describe(&e)),
        Err(_) => return Err("The server did not answer in time.".into()),
    };
    let status = resp.status();
    if !status.is_success() {
        return Err(http_error(status));
    }
    let headers = resp.headers();
    let total = if status == StatusCode::PARTIAL_CONTENT {
        content_range(headers).and_then(|(_, t)| t)
    } else {
        resp.content_length()
    };
    if let (Some(expected), Some(actual)) = (expect_size.filter(|s| *s > 0), total) {
        if expected != actual {
            return Err(format!("Size differs from what the browser saw ({actual} vs {expected} bytes)."));
        }
    }
    // A web page where a file was expected almost always means "you are not logged in here".
    let got_html = header_str(headers, CONTENT_TYPE).is_some_and(|m| m.to_ascii_lowercase().starts_with("text/html"));
    let wanted_html = expect_mime.is_some_and(|m| m.to_ascii_lowercase().starts_with("text/html"))
        || req
            .file_name
            .as_deref()
            .map(|n| util::split_ext(n).1.to_ascii_lowercase())
            .is_some_and(|ext| ext == "html" || ext == "htm");
    if got_html && !wanted_html {
        return Err("The server sent a web page instead of the file.".into());
    }
    Ok(())
}

// ------------------------------------------------------------------------------------------------
// Small helpers
// ------------------------------------------------------------------------------------------------

/// Parse `Content-Range: bytes START-END/TOTAL` into (START, TOTAL).
fn content_range(headers: &HeaderMap) -> Option<(u64, Option<u64>)> {
    let v = headers.get(CONTENT_RANGE)?.to_str().ok()?;
    let v = v.trim().strip_prefix("bytes")?.trim();
    let (range, total) = v.split_once('/')?;
    let start = range.split_once('-')?.0.trim().parse().ok()?;
    Some((start, total.trim().parse().ok()))
}

fn header_str(headers: &HeaderMap, name: reqwest::header::HeaderName) -> Option<String> {
    headers.get(name).and_then(|v| v.to_str().ok()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn http_error(status: StatusCode) -> String {
    let hint = match status.as_u16() {
        401 | 403 => " — the link may have expired or needs a login",
        404 | 410 => " — the file is no longer there",
        429 => " — too many requests, try fewer connections",
        _ => "",
    };
    match status.canonical_reason() {
        Some(reason) => format!("Server answered {} {reason}{hint}.", status.as_u16()),
        None => format!("Server answered {}{hint}.", status.as_u16()),
    }
}

fn describe(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        return "The connection timed out.".into();
    }
    if e.is_connect() {
        return "Could not connect to the server.".into();
    }
    // Dig out the most specific cause without the (often very long) URL.
    let mut msg = e.to_string();
    let mut source = std::error::Error::source(e);
    while let Some(s) = source {
        msg = s.to_string();
        source = s.source();
    }
    let mut msg = msg.trim().trim_end_matches('.').to_string();
    if let Some(first) = msg.get(0..1) {
        msg = format!("{}{}", first.to_uppercase(), &msg[1..]);
    }
    format!("{msg}.")
}

fn backoff(failures: u32) -> Duration {
    Duration::from_millis((400u64 << failures.min(5)).min(10_000))
}

async fn pause(d: Duration, cancel: &CancellationToken) -> Result<(), SegErr> {
    tokio::select! {
        _ = cancel.cancelled() => Err(SegErr::Stop),
        _ = tokio::time::sleep(d) => Ok(()),
    }
}
