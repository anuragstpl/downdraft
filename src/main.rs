//! Downdraft — a fast, multi-connection download manager with a Chrome extension.

// Release builds of the desktop app have no console window on Windows.
#![cfg_attr(all(windows, feature = "gui", not(debug_assertions)), windows_subsystem = "windows")]
// The headless build leaves the UI-only helpers unused.
#![cfg_attr(not(feature = "gui"), allow(dead_code))]

mod applog;
mod bridge;
mod config;
mod engine;
#[cfg(windows)]
mod native_crash;
#[cfg(feature = "gui")]
mod ui;
mod util;

use engine::{AddRequest, Manager, Status};
use parking_lot::RwLock;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);

    if has("--help") || has("-h") {
        print_help();
        return;
    }
    if has("--version") || has("-V") {
        println!("{} {}", config::APP_NAME, config::APP_VERSION);
        return;
    }
    if let Some(pos) = args.iter().position(|a| a == "--cli") {
        std::process::exit(cli(&args[pos + 1..]));
    }

    // Before anything is written to the data folder: bring the old name's files across.
    let carried_over = config::migrate_legacy_data();
    applog::init();
    applog::line(format!(
        "---- {} {} starting ({} {}, pid {}, args {:?})",
        config::APP_NAME,
        config::APP_VERSION,
        std::env::consts::OS,
        std::env::consts::ARCH,
        std::process::id(),
        args
    ));

    if let Some(what) = carried_over {
        applog::line(format!("carried over {what}"));
        if config::migrate_legacy_autostart() {
            applog::line("start with Windows now points at this program");
        }
    }
    #[cfg(feature = "gui")]
    for folder in ui::refresh_exported_extension() {
        applog::line(format!("browser extension in {} updated to this version", folder.display()));
    }

    let settings = Arc::new(RwLock::new(config::load()));
    let rt = match tokio::runtime::Builder::new_multi_thread().enable_all().thread_name("downdraft-io").build() {
        Ok(rt) => rt,
        Err(error) => {
            applog::line(format!("could not start the async runtime: {error}"));
            applog::fatal_dialog(&format!("Downdraft could not start its network engine:\n\n{error}"));
            std::process::exit(1);
        }
    };

    // The bridge port doubles as the single-instance lock.
    let port = settings.read().bridge_port;
    let listener = match std::net::TcpListener::bind(("127.0.0.1", port)) {
        Ok(listener) => Ok(listener),
        Err(e) => {
            if bridge::poke_running_instance(port) {
                applog::line(format!("already running (port {port} answered); asked that window to come forward and left"));
                return; // already running; its window was brought to the front
            }
            Err(format!("Port {port} is in use by another program ({e})."))
        }
    };

    let mgr = Manager::new(settings, rt.handle().clone(), true);
    match listener {
        Ok(listener) => {
            applog::line(format!("browser bridge listening on 127.0.0.1:{port}"));
            rt.spawn(bridge::serve(listener, mgr.clone()));
        }
        Err(error) => {
            applog::line(format!("browser bridge NOT listening: {error}"));
            *mgr.bridge.lock() = engine::BridgeStatus { listening: false, port, error: Some(error), last_seen: None };
        }
    }
    applog::line(format!("engine ready, {} saved download(s)", mgr.snapshots().len()));

    let headless = has("--headless") || !cfg!(feature = "gui");
    if headless {
        println!(
            "{} {} running without a window. Bridge: http://127.0.0.1:{port}  (Ctrl+C to quit)",
            config::APP_NAME,
            config::APP_VERSION
        );
        rt.block_on(async {
            let _ = tokio::signal::ctrl_c().await;
        });
    } else {
        #[cfg(feature = "gui")]
        ui::run(mgr.clone(), has("--minimized"));
    }
    mgr.shutdown();
    applog::line("closed normally");
}

fn print_help() {
    println!(
        "{name} {version} — fast multi-connection download manager

USAGE:
    downdraft                      open the app
    downdraft --minimized          open minimized (used by \"start with Windows\")
    downdraft --headless           run the engine and browser bridge without a window
    downdraft --cli <URL> [opts]   download one file in the terminal and exit

CLI OPTIONS:
    -o, --dir <FOLDER>          where to save (default: current folder)
    -n, --name <FILE NAME>      save under this name
    -c, --connections <N>       parallel connections, 1-32 (default: 8)
        --limit <KB/s>          speed cap (default: unlimited)",
        name = config::APP_NAME,
        version = config::APP_VERSION
    );
}

/// `downdraft --cli <URL> …` — one download in the terminal. Returns the process exit code.
fn cli(args: &[String]) -> i32 {
    let mut url = None;
    let mut dir = PathBuf::from(".");
    let mut name = None;
    let mut connections = 8usize;
    let mut limit = 0u64;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-o" | "--dir" => dir = it.next().map(PathBuf::from).unwrap_or(dir),
            "-n" | "--name" => name = it.next().cloned(),
            "-c" | "--connections" => connections = it.next().and_then(|v| v.parse().ok()).unwrap_or(connections),
            "--limit" => limit = it.next().and_then(|v| v.parse().ok()).unwrap_or(0),
            other if !other.starts_with('-') && url.is_none() => url = Some(other.to_string()),
            other => {
                eprintln!("Unknown option: {other}");
                return 2;
            }
        }
    }
    let Some(url) = url else {
        eprintln!("Missing URL. Try: downdraft --cli https://example.com/file.zip");
        return 2;
    };
    if !util::looks_like_url(&url) {
        eprintln!("Not an http(s) link: {url}");
        return 2;
    }

    let settings = config::Settings {
        download_dir: dir,
        connections,
        speed_limit_kbps: limit,
        max_concurrent: 1,
        ..config::Settings::default()
    }
    .sanitized();
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("runtime");
    let mgr = Manager::new(Arc::new(RwLock::new(settings)), rt.handle().clone(), false);
    let id = mgr.add(AddRequest { url, file_name: name, ..Default::default() });

    let started = Instant::now();
    let mut last_line = Instant::now() - Duration::from_secs(5);
    loop {
        std::thread::sleep(Duration::from_millis(100));
        let Some(s) = mgr.snapshot(id) else { return 1 };
        match s.status {
            Status::Completed => {
                let secs = started.elapsed().as_secs_f64().max(0.001);
                println!(
                    "done  {}  {} in {:.1}s  avg {}  -> {}",
                    s.file_name,
                    util::fmt_bytes(s.downloaded),
                    secs,
                    util::fmt_speed(s.downloaded as f64 / secs),
                    s.path.map(|p| p.display().to_string()).unwrap_or_default()
                );
                return 0;
            }
            Status::Failed => {
                eprintln!("failed  {}", s.error.unwrap_or_default());
                return 1;
            }
            _ => {}
        }
        if last_line.elapsed() >= Duration::from_secs(1) {
            last_line = Instant::now();
            let total = s.total.map(util::fmt_bytes).unwrap_or_else(|| "?".into());
            println!(
                "{:>5.1}%  {} / {}  {}  {} conn  eta {}",
                s.progress() * 100.0,
                util::fmt_bytes(s.downloaded),
                total,
                util::fmt_speed(s.speed),
                s.conns,
                s.eta_secs.map(util::fmt_duration).unwrap_or_else(|| "-".into())
            );
        }
    }
}
