//! The download engine: a queue of downloads, each fetched over many parallel connections.

mod fsx;
mod limiter;
pub mod segments;
mod store;
mod task;

use crate::config::SharedSettings;
use crate::util;
use limiter::Limiter;
use parking_lot::Mutex;
use segments::SegTable;
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

pub type Id = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    /// Waiting for a free slot.
    Queued,
    /// Asking the server about the file.
    Connecting,
    Downloading,
    Paused,
    Completed,
    Failed,
}

impl Status {
    pub fn is_active(self) -> bool {
        matches!(self, Status::Connecting | Status::Downloading)
    }
}

/// Everything needed to start a download.
#[derive(Clone, Debug, Default)]
pub struct AddRequest {
    pub url: String,
    /// Use exactly this file name instead of what the server suggests.
    pub file_name: Option<String>,
    /// Save here instead of the default download folder.
    pub dir: Option<PathBuf>,
    pub referrer: Option<String>,
    pub cookies: Option<String>,
    pub user_agent: Option<String>,
    pub connections: Option<usize>,
    pub from_browser: bool,
}

#[derive(Clone, Debug)]
pub enum Event {
    Completed { name: String },
    Failed { name: String, error: String },
    Captured { name: String },
}

const STOP_NONE: u8 = 0;
const STOP_PAUSE: u8 = 1;
const STOP_REMOVE: u8 = 2;
/// The app is closing: stop, but keep the status so the download continues on next launch.
const STOP_SHUTDOWN: u8 = 3;

pub struct Download {
    pub id: Id,
    pub url: String,
    pub referrer: Option<String>,
    pub cookies: Option<String>,
    pub user_agent: Option<String>,
    pub from_browser: bool,
    pub added_at: u64,
    /// Bytes received so far (flushed or not). Drives the progress bar and speed meter.
    pub downloaded: AtomicU64,
    inner: Mutex<Inner>,
    cancel: Mutex<CancellationToken>,
    stop: AtomicU8,
    /// A transfer task currently owns this download's file.
    running: AtomicBool,
}

struct Inner {
    status: Status,
    error: Option<String>,
    file_name: String,
    /// The name was given by the user or the browser; never replace it with a server suggestion.
    name_locked: bool,
    dir: PathBuf,
    /// Where the bytes are being written while the download is in flight.
    part_path: Option<PathBuf>,
    /// Where the file ends up (planned while downloading, actual once completed).
    final_path: Option<PathBuf>,
    total: Option<u64>,
    /// The server supports byte ranges, so the download can be split and resumed.
    resumable: bool,
    etag: Option<String>,
    last_modified: Option<String>,
    /// Address after redirects; segment requests go straight there.
    final_url: Option<String>,
    mime: Option<String>,
    segs: SegTable,
    max_conns: usize,
    active_conns: usize,
    speed: f64,
    speed_hist: VecDeque<f32>,
    last_bytes: u64,
    last_tick: Instant,
    /// Milliseconds spent actively downloading (for the average speed).
    active_ms: u64,
    completed_at: Option<u64>,
}

/// A read-only copy of one download for the UI.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub id: Id,
    pub url: String,
    pub host: String,
    pub file_name: String,
    pub category: util::Category,
    pub status: Status,
    pub error: Option<String>,
    pub total: Option<u64>,
    pub downloaded: u64,
    pub speed: f64,
    pub eta_secs: Option<u64>,
    pub conns: usize,
    pub max_conns: usize,
    pub resumable: bool,
    /// (start, end, received_up_to, active) in bytes.
    pub segs: Vec<(u64, u64, u64, bool)>,
    pub speed_hist: Vec<f32>,
    /// The finished file, or the folder it will land in.
    pub path: Option<PathBuf>,
    pub dir: PathBuf,
    pub added_at: u64,
    pub completed_at: Option<u64>,
    pub from_browser: bool,
    pub avg_speed: f64,
}

impl Snapshot {
    pub fn progress(&self) -> f32 {
        match self.total {
            Some(0) => 1.0,
            Some(t) => (self.downloaded as f64 / t as f64).clamp(0.0, 1.0) as f32,
            None => 0.0,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct BridgeStatus {
    pub listening: bool,
    pub port: u16,
    pub error: Option<String>,
    /// Last time the browser extension talked to us.
    pub last_seen: Option<Instant>,
}

pub struct Manager {
    pub settings: SharedSettings,
    client: reqwest::Client,
    limiter: Limiter,
    list: Mutex<Vec<Arc<Download>>>,
    next_id: AtomicU64,
    rt: tokio::runtime::Handle,
    events: Mutex<Vec<Event>>,
    repaint: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    dirty: AtomicBool,
    total_speed: AtomicU64,
    speed_hist: Mutex<VecDeque<f32>>,
    persist: bool,
    /// Set by the bridge when the window should come to the front.
    pub focus_requested: AtomicBool,
    pub bridge: Mutex<BridgeStatus>,
}

pub const GLOBAL_HISTORY: usize = 150;
const DOWNLOAD_HISTORY: usize = 90;
const TICK: Duration = Duration::from_millis(400);

fn build_client(system_proxy: bool) -> reqwest::Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(45))
        .pool_max_idle_per_host(64)
        .pool_idle_timeout(Duration::from_secs(60))
        .tcp_nodelay(true)
        .tcp_keepalive(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::limited(12))
        .referer(false);
    if !system_proxy {
        builder = builder.no_proxy();
    }
    builder.build()
}

impl Manager {
    /// `persist = false` keeps everything in memory (used by the CLI mode and tests).
    pub fn new(settings: SharedSettings, rt: tokio::runtime::Handle, persist: bool) -> Arc<Self> {
        let client = build_client(true).unwrap_or_else(|error| {
            // A broken system proxy setting must not keep the app from starting.
            crate::applog::line(format!("HTTP client with the system proxy failed ({error}); retrying without a proxy"));
            build_client(false).unwrap_or_else(|error| {
                crate::applog::line(format!("HTTP client could not be created: {error}"));
                crate::applog::fatal_dialog(&format!("Slipstream could not start its network engine:\n\n{error}"));
                std::process::exit(1);
            })
        });

        let (resume, limit) = {
            let s = settings.read();
            (s.resume_on_launch, s.speed_limit_kbps)
        };
        let mgr = Arc::new(Self {
            settings,
            client,
            limiter: Limiter::new(limit * 1024),
            list: Mutex::new(Vec::new()),
            next_id: AtomicU64::new(1),
            rt: rt.clone(),
            events: Mutex::new(Vec::new()),
            repaint: Mutex::new(None),
            dirty: AtomicBool::new(false),
            total_speed: AtomicU64::new(0),
            speed_hist: Mutex::new(VecDeque::from(vec![0.0; GLOBAL_HISTORY])),
            persist,
            focus_requested: AtomicBool::new(false),
            bridge: Mutex::new(BridgeStatus::default()),
        });

        if persist {
            let (loaded, next_id) = store::load(resume);
            mgr.next_id.store(next_id, Ordering::Relaxed);
            *mgr.list.lock() = loaded;
        }

        let ticker = mgr.clone();
        rt.spawn(async move { ticker.tick_loop().await });
        mgr.pump();
        mgr
    }

    // ------------------------------------------------------------------ commands

    pub fn add(self: &Arc<Self>, req: AddRequest) -> Id {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (default_dir, default_conns) = {
            let s = self.settings.read();
            (s.download_dir.clone(), s.connections)
        };
        let explicit_name = req
            .file_name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(util::sanitize_filename);
        let display_name = explicit_name
            .clone()
            .or_else(|| util::filename_from_url(&req.url))
            .unwrap_or_else(|| {
                let host = util::host_of(&req.url);
                if host.is_empty() { "download".to_string() } else { host }
            });
        let header_ok = |v: &String| reqwest::header::HeaderValue::from_str(v).is_ok();
        let dl = Arc::new(Download {
            id,
            url: req.url.trim().to_string(),
            referrer: req.referrer.filter(header_ok),
            cookies: req.cookies.filter(|c| !c.is_empty()).filter(header_ok),
            user_agent: req.user_agent.filter(|c| !c.is_empty()).filter(header_ok),
            from_browser: req.from_browser,
            added_at: util::now_secs(),
            downloaded: AtomicU64::new(0),
            inner: Mutex::new(Inner {
                status: Status::Queued,
                error: None,
                name_locked: explicit_name.is_some(),
                file_name: display_name.clone(),
                dir: req.dir.unwrap_or(default_dir),
                part_path: None,
                final_path: None,
                total: None,
                resumable: false,
                etag: None,
                last_modified: None,
                final_url: None,
                mime: None,
                segs: SegTable::default(),
                max_conns: req.connections.unwrap_or(default_conns).clamp(1, crate::config::MAX_CONNECTIONS),
                active_conns: 0,
                speed: 0.0,
                speed_hist: VecDeque::new(),
                last_bytes: 0,
                last_tick: Instant::now(),
                active_ms: 0,
                completed_at: None,
            }),
            cancel: Mutex::new(CancellationToken::new()),
            stop: AtomicU8::new(STOP_NONE),
            running: AtomicBool::new(false),
        });
        self.list.lock().push(dl);
        if req.from_browser {
            self.events.lock().push(Event::Captured { name: display_name });
        }
        self.mark_dirty();
        self.pump();
        self.request_repaint();
        id
    }

    pub fn pause(self: &Arc<Self>, id: Id) {
        if let Some(dl) = self.get(id) {
            let mut inner = dl.inner.lock();
            if matches!(inner.status, Status::Queued | Status::Connecting | Status::Downloading) {
                inner.status = Status::Paused;
                inner.speed = 0.0;
                inner.active_conns = 0;
                drop(inner);
                dl.stop.store(STOP_PAUSE, Ordering::SeqCst);
                dl.cancel.lock().cancel();
            }
        }
        self.mark_dirty();
        self.pump();
        self.request_repaint();
    }

    /// Resume a paused download or retry a failed one. Progress on disk is kept.
    pub fn resume(self: &Arc<Self>, id: Id) {
        if let Some(dl) = self.get(id) {
            let mut inner = dl.inner.lock();
            if matches!(inner.status, Status::Paused | Status::Failed) {
                inner.status = Status::Queued;
                inner.error = None;
            }
        }
        self.mark_dirty();
        self.pump();
        self.request_repaint();
    }

    /// Throw away what was downloaded and start again from the first byte.
    pub fn restart(self: &Arc<Self>, id: Id) {
        if let Some(dl) = self.get(id) {
            if dl.running.load(Ordering::SeqCst) {
                return;
            }
            let mut inner = dl.inner.lock();
            if let Some(p) = inner.part_path.take() {
                let _ = std::fs::remove_file(p);
            }
            inner.segs = SegTable::default();
            inner.total = None;
            inner.final_path = None;
            inner.completed_at = None;
            inner.active_ms = 0;
            inner.error = None;
            inner.status = Status::Queued;
            dl.downloaded.store(0, Ordering::Relaxed);
        }
        self.mark_dirty();
        self.pump();
        self.request_repaint();
    }

    pub fn remove(self: &Arc<Self>, id: Id, delete_file: bool) {
        let dl = {
            let mut list = self.list.lock();
            list.iter().position(|d| d.id == id).map(|i| list.remove(i))
        };
        if let Some(dl) = dl {
            dl.stop.store(STOP_REMOVE, Ordering::SeqCst);
            dl.cancel.lock().cancel();
            if !dl.running.load(Ordering::SeqCst) {
                let inner = dl.inner.lock();
                if let Some(p) = &inner.part_path {
                    let _ = std::fs::remove_file(p);
                }
                if delete_file && inner.status == Status::Completed {
                    if let Some(p) = &inner.final_path {
                        let _ = std::fs::remove_file(p);
                    }
                }
            }
        }
        self.mark_dirty();
        self.pump();
        self.request_repaint();
    }

    pub fn pause_all(self: &Arc<Self>) {
        let list = self.list.lock().clone();
        for dl in list {
            let status = dl.inner.lock().status;
            if matches!(status, Status::Queued | Status::Connecting | Status::Downloading) {
                self.pause(dl.id);
            }
        }
    }

    pub fn resume_all(self: &Arc<Self>) {
        let list = self.list.lock().clone();
        for dl in list {
            let status = dl.inner.lock().status;
            if matches!(status, Status::Paused | Status::Failed) {
                self.resume(dl.id);
            }
        }
    }

    /// Drop finished entries from the list (the files stay on disk).
    pub fn clear_completed(self: &Arc<Self>) {
        self.list.lock().retain(|d| d.inner.lock().status != Status::Completed);
        self.mark_dirty();
        self.request_repaint();
    }

    /// Apply changed settings to the running engine.
    pub fn settings_changed(self: &Arc<Self>) {
        let limit = self.settings.read().speed_limit_kbps;
        self.limiter.set_rate(limit * 1024);
        self.pump();
    }

    /// Stop every transfer cleanly and write the state to disk. Called when the app closes.
    pub fn shutdown(self: &Arc<Self>) {
        let list = self.list.lock().clone();
        for dl in &list {
            if dl.running.load(Ordering::SeqCst) {
                dl.stop.store(STOP_SHUTDOWN, Ordering::SeqCst);
                dl.cancel.lock().cancel();
            }
        }
        // Give the workers a moment to flush their buffers.
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && list.iter().any(|d| d.running.load(Ordering::SeqCst)) {
            std::thread::sleep(Duration::from_millis(25));
        }
        self.save_now();
    }

    // ------------------------------------------------------------------ queries

    pub fn get(&self, id: Id) -> Option<Arc<Download>> {
        self.list.lock().iter().find(|d| d.id == id).cloned()
    }

    /// Newest first.
    pub fn snapshots(&self) -> Vec<Snapshot> {
        let list = self.list.lock().clone();
        list.iter().rev().map(|d| d.snapshot()).collect()
    }

    pub fn snapshot(&self, id: Id) -> Option<Snapshot> {
        self.get(id).map(|d| d.snapshot())
    }

    pub fn total_speed(&self) -> f64 {
        self.total_speed.load(Ordering::Relaxed) as f64
    }

    pub fn speed_history(&self) -> Vec<f32> {
        self.speed_hist.lock().iter().copied().collect()
    }

    pub fn drain_events(&self) -> Vec<Event> {
        std::mem::take(&mut *self.events.lock())
    }

    pub fn set_repaint(&self, f: impl Fn() + Send + Sync + 'static) {
        *self.repaint.lock() = Some(Box::new(f));
    }

    pub fn request_repaint(&self) {
        if let Some(f) = self.repaint.lock().as_ref() {
            f();
        }
    }

    pub fn has_active(&self) -> bool {
        self.list.lock().iter().any(|d| d.inner.lock().status.is_active())
    }

    pub fn client(&self) -> &reqwest::Client {
        &self.client
    }

    /// Before the browser cancels its own copy of a download, make sure we can really fetch it:
    /// same file, not a login page, not a link that only works inside the browser session.
    pub async fn preflight(
        &self,
        req: &AddRequest,
        expect_size: Option<u64>,
        expect_mime: Option<&str>,
    ) -> Result<(), String> {
        task::preflight(self, req, expect_size, expect_mime).await
    }

    // ------------------------------------------------------------------ internals

    fn mark_dirty(&self) {
        self.dirty.store(true, Ordering::Relaxed);
    }

    /// Paths other downloads are writing to or have planned, so two downloads never collide.
    fn reserved_paths(&self, except: Id) -> HashSet<PathBuf> {
        let list = self.list.lock().clone();
        let mut set = HashSet::new();
        for d in list.iter().filter(|d| d.id != except) {
            let inner = d.inner.lock();
            if inner.status != Status::Completed {
                if let Some(p) = &inner.final_path {
                    set.insert(p.clone());
                }
            }
        }
        set
    }

    /// Start queued downloads while there are free slots.
    pub fn pump(self: &Arc<Self>) {
        let max = self.settings.read().max_concurrent.max(1);
        let list = self.list.lock().clone();
        let mut running = list.iter().filter(|d| d.running.load(Ordering::SeqCst)).count();
        for dl in &list {
            if running >= max {
                break;
            }
            let queued = dl.inner.lock().status == Status::Queued;
            if queued && !dl.running.load(Ordering::SeqCst) {
                self.start(dl.clone());
                running += 1;
            }
        }
    }

    fn start(self: &Arc<Self>, dl: Arc<Download>) {
        if dl.running.swap(true, Ordering::SeqCst) {
            return;
        }
        let token = CancellationToken::new();
        *dl.cancel.lock() = token.clone();
        dl.stop.store(STOP_NONE, Ordering::SeqCst);
        {
            let mut inner = dl.inner.lock();
            inner.status = Status::Connecting;
            inner.error = None;
            inner.speed = 0.0;
            inner.last_bytes = dl.downloaded.load(Ordering::Relaxed);
            inner.last_tick = Instant::now();
        }
        let mgr = self.clone();
        self.rt.spawn(async move {
            let outcome = task::run(dl.clone(), mgr.clone(), token).await;
            mgr.finish(dl, outcome);
        });
    }

    fn finish(self: &Arc<Self>, dl: Arc<Download>, outcome: task::Outcome) {
        let stop = dl.stop.load(Ordering::SeqCst);
        {
            let mut inner = dl.inner.lock();
            inner.active_conns = 0;
            inner.speed = 0.0;
            match outcome {
                task::Outcome::Completed => {
                    inner.status = Status::Completed;
                    inner.completed_at = Some(util::now_secs());
                    inner.error = None;
                    self.events.lock().push(Event::Completed { name: inner.file_name.clone() });
                }
                _ if stop == STOP_REMOVE => {
                    if let Some(p) = inner.part_path.take() {
                        let _ = std::fs::remove_file(p);
                    }
                }
                _ if stop == STOP_SHUTDOWN => {}
                task::Outcome::Stopped => {
                    if inner.status.is_active() {
                        inner.status = Status::Paused;
                    }
                }
                task::Outcome::Failed(msg) => {
                    if stop == STOP_PAUSE {
                        if inner.status.is_active() {
                            inner.status = Status::Paused;
                        }
                    } else {
                        inner.status = Status::Failed;
                        inner.error = Some(msg.clone());
                        self.events.lock().push(Event::Failed { name: inner.file_name.clone(), error: msg });
                    }
                }
            }
        }
        dl.running.store(false, Ordering::SeqCst);
        self.mark_dirty();
        self.pump();
        self.request_repaint();
    }

    async fn tick_loop(self: Arc<Self>) {
        let mut interval = tokio::time::interval(TICK);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut last_save = Instant::now();
        loop {
            interval.tick().await;
            let list = self.list.lock().clone();
            let mut total = 0.0;
            let mut any_active = false;
            for dl in &list {
                let mut inner = dl.inner.lock();
                if inner.status.is_active() {
                    any_active = true;
                    let now = Instant::now();
                    let bytes = dl.downloaded.load(Ordering::Relaxed);
                    let dt = now.duration_since(inner.last_tick);
                    if dt >= Duration::from_millis(200) {
                        let inst = bytes.saturating_sub(inner.last_bytes) as f64 / dt.as_secs_f64();
                        inner.speed = if inner.speed <= 0.0 { inst } else { inner.speed * 0.6 + inst * 0.4 };
                        inner.last_bytes = bytes;
                        inner.last_tick = now;
                        if inner.status == Status::Downloading {
                            inner.active_ms += dt.as_millis() as u64;
                        }
                        let speed = inner.speed as f32;
                        inner.speed_hist.push_back(speed);
                        while inner.speed_hist.len() > DOWNLOAD_HISTORY {
                            inner.speed_hist.pop_front();
                        }
                    }
                    inner.active_conns = inner.segs.active_count();
                    total += inner.speed;
                }
            }
            self.total_speed.store(total as u64, Ordering::Relaxed);
            {
                let mut hist = self.speed_hist.lock();
                hist.push_back(total as f32);
                while hist.len() > GLOBAL_HISTORY {
                    hist.pop_front();
                }
            }
            if any_active {
                self.mark_dirty();
                self.request_repaint();
            }
            if self.dirty.load(Ordering::Relaxed) && last_save.elapsed() > Duration::from_millis(2500) {
                last_save = Instant::now();
                let me = self.clone();
                let _ = tokio::task::spawn_blocking(move || me.save_now()).await;
            }
        }
    }

    fn save_now(&self) {
        if !self.persist {
            return;
        }
        self.dirty.store(false, Ordering::Relaxed);
        let list = self.list.lock().clone();
        store::save(&list);
    }
}

impl Download {
    pub fn snapshot(&self) -> Snapshot {
        let inner = self.inner.lock();
        let downloaded = match inner.status {
            Status::Completed => inner.total.unwrap_or_else(|| self.downloaded.load(Ordering::Relaxed)),
            _ => self.downloaded.load(Ordering::Relaxed),
        };
        let eta_secs = match (inner.total, inner.status) {
            (Some(t), Status::Downloading) if inner.speed > 1.0 => {
                Some((t.saturating_sub(downloaded) as f64 / inner.speed).ceil() as u64)
            }
            _ => None,
        };
        let avg_speed = if inner.active_ms > 0 {
            downloaded as f64 / (inner.active_ms as f64 / 1000.0)
        } else {
            0.0
        };
        Snapshot {
            id: self.id,
            url: self.url.clone(),
            host: util::host_of(&self.url),
            category: util::category_of(&inner.file_name),
            file_name: inner.file_name.clone(),
            status: inner.status,
            error: inner.error.clone(),
            total: inner.total,
            downloaded,
            speed: inner.speed,
            eta_secs,
            conns: inner.active_conns,
            max_conns: inner.max_conns,
            resumable: inner.resumable,
            segs: inner.segs.segs.iter().map(|s| (s.start, s.end, s.claimed, s.active)).collect(),
            speed_hist: inner.speed_hist.iter().copied().collect(),
            path: inner.final_path.clone(),
            dir: inner.dir.clone(),
            added_at: self.added_at,
            completed_at: inner.completed_at,
            from_browser: self.from_browser,
            avg_speed,
        }
    }
}

#[cfg(test)]
mod live_tests {
    //! End-to-end tests against `tools/test_server.py`. Run with:
    //!   python3 tools/test_server.py &
    //!   cargo test --no-default-features -- --ignored --test-threads 1
    use super::*;
    use crate::config::Settings;
    use parking_lot::RwLock;

    const BASE: &str = "http://127.0.0.1:8765";

    fn manager(dir: &std::path::Path, rt: &tokio::runtime::Runtime) -> Arc<Manager> {
        let settings = Settings { download_dir: dir.to_path_buf(), connections: 8, ..Settings::default() };
        Manager::new(Arc::new(RwLock::new(settings)), rt.handle().clone(), false)
    }

    fn wait_until(mgr: &Arc<Manager>, id: Id, secs: u64, f: impl Fn(&Snapshot) -> bool) -> Snapshot {
        let deadline = Instant::now() + Duration::from_secs(secs);
        loop {
            let s = mgr.snapshot(id).expect("download vanished");
            if f(&s) {
                return s;
            }
            assert!(Instant::now() < deadline, "timed out; status {:?} error {:?}", s.status, s.error);
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("slipstream-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    #[ignore]
    fn pause_then_resume_continues_where_it_stopped() {
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let dir = temp_dir("pause");
        let mgr = manager(&dir, &rt);
        let id = mgr.add(AddRequest { url: format!("{BASE}/file.bin"), file_name: Some("paused.bin".into()), ..Default::default() });

        let s = wait_until(&mgr, id, 20, |s| s.progress() > 0.25);
        assert_eq!(s.status, Status::Downloading);
        assert!(s.conns >= 6, "expected parallel connections, got {}", s.conns);
        mgr.pause(id);
        std::thread::sleep(Duration::from_millis(700));
        let paused = mgr.snapshot(id).unwrap();
        assert_eq!(paused.status, Status::Paused);
        std::thread::sleep(Duration::from_millis(700));
        let still = mgr.snapshot(id).unwrap();
        assert_eq!(paused.downloaded, still.downloaded, "bytes moved while paused");
        assert!(dir.join("paused.bin.part").exists());

        mgr.resume(id);
        let after = wait_until(&mgr, id, 5, |s| s.status == Status::Downloading);
        assert!(after.downloaded >= paused.downloaded, "resume threw away progress");
        let done = wait_until(&mgr, id, 60, |s| s.status == Status::Completed);
        assert_eq!(done.downloaded, done.total.unwrap());
        assert!(dir.join("paused.bin").exists());
        assert!(!dir.join("paused.bin.part").exists());
        println!("RESULT {}", dir.join("paused.bin").display());
    }

    #[test]
    #[ignore]
    fn queue_respects_the_concurrency_limit_and_names_do_not_collide() {
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let dir = temp_dir("queue");
        let mgr = manager(&dir, &rt);
        mgr.settings.write().max_concurrent = 2;
        let ids: Vec<Id> =
            (0..4).map(|_| mgr.add(AddRequest { url: format!("{BASE}/fast.bin"), ..Default::default() })).collect();
        for id in &ids {
            wait_until(&mgr, *id, 60, |s| s.status == Status::Completed);
        }
        let mut names: Vec<String> = ids.iter().map(|id| mgr.snapshot(*id).unwrap().file_name).collect();
        names.sort();
        assert_eq!(names, ["fast (1).bin", "fast (2).bin", "fast (3).bin", "fast.bin"]);
        println!("RESULT {}", dir.display());
    }

    #[test]
    #[ignore]
    fn remove_while_downloading_deletes_the_partial_file() {
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let dir = temp_dir("remove");
        let mgr = manager(&dir, &rt);
        let id = mgr.add(AddRequest { url: format!("{BASE}/file.bin"), ..Default::default() });
        wait_until(&mgr, id, 20, |s| s.progress() > 0.05);
        assert!(dir.join("file.bin.part").exists());
        mgr.remove(id, true);
        std::thread::sleep(Duration::from_millis(800));
        assert!(mgr.snapshot(id).is_none());
        assert!(!dir.join("file.bin.part").exists(), "partial file left behind");
        assert!(!dir.join("file.bin").exists());
    }

    #[test]
    #[ignore]
    fn speed_limit_is_honoured() {
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let dir = temp_dir("limit");
        let mgr = manager(&dir, &rt);
        mgr.settings.write().speed_limit_kbps = 4096; // 4 MB/s
        mgr.settings_changed();
        let id = mgr.add(AddRequest { url: format!("{BASE}/fast.bin"), ..Default::default() });
        let started = Instant::now();
        wait_until(&mgr, id, 10, |s| s.downloaded >= 16 * 1024 * 1024);
        let secs = started.elapsed().as_secs_f64();
        assert!((3.2..5.5).contains(&secs), "16 MB at a 4 MB/s cap took {secs:.2}s");
        mgr.remove(id, true);
    }

    #[test]
    #[ignore]
    fn preflight_spots_pages_and_mismatches() {
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let dir = temp_dir("preflight");
        let mgr = manager(&dir, &rt);
        let req = |path: &str, cookies: Option<&str>| AddRequest {
            url: format!("{BASE}{path}"),
            cookies: cookies.map(str::to_string),
            ..Default::default()
        };
        let size = 64 * 1024 * 1024u64;
        rt.block_on(async {
            assert!(mgr.preflight(&req("/fast.bin", None), Some(size), Some("application/octet-stream")).await.is_ok());
            assert!(mgr.preflight(&req("/fast.bin", None), Some(size + 1), None).await.is_err());
            assert!(mgr.preflight(&req("/page", None), None, Some("application/zip")).await.is_err());
            assert!(mgr.preflight(&req("/cookie.bin", None), None, None).await.is_err());
            assert!(mgr.preflight(&req("/cookie.bin", Some("session=ok")), None, None).await.is_ok());
            assert!(mgr.preflight(&req("/norange.bin", None), Some(size), None).await.is_ok());
        });
    }
}
