//! The desktop window.

mod dialogs;
mod extension_bundle;
mod theme;
mod widgets;

use crate::config;
use crate::engine::{Event, Id as DownloadId, Manager, Snapshot, Status};
use crate::util::{self, Category};
use dialogs::{AddDialog, ConfirmRemove, SettingsDialog, SettingsTab};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CursorIcon, Id, Key, Modifiers, Order, Rect, Sense, Stroke, Ui,
};
use egui_phosphor::regular as ph;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use theme::Textures;
use widgets::{Tone, UV_FULL};

const SIDE_W: f32 = 228.0;
const TOP_H: f32 = 74.0;
/// After this many painted frames the start counts as successful.
const WINDOW_UP_FRAME: u32 = 3;
/// Width of the Play / Open button on a finished download.
const OPEN_BUTTON_W: f32 = 84.0;

/// How the window is drawn. Either one looks the same; they differ in which graphics driver
/// path they exercise, so one can work on a machine where the other does not.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Renderer {
    /// wgpu: Direct3D 12 on Windows, Vulkan or Metal elsewhere.
    Wgpu,
    /// glow: OpenGL.
    Glow,
}

impl Renderer {
    fn name(self) -> &'static str {
        match self {
            Renderer::Wgpu => "wgpu",
            Renderer::Glow => "glow",
        }
    }

    fn other(self) -> Self {
        match self {
            Renderer::Wgpu => Renderer::Glow,
            Renderer::Glow => Renderer::Wgpu,
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "wgpu" => Some(Renderer::Wgpu),
            "glow" | "opengl" | "gl" => Some(Renderer::Glow),
            _ => None,
        }
    }
}

/// Exists only while a window is being brought up. If a start finds it, the previous start
/// died before its window appeared (typically inside a graphics driver).
fn starting_marker() -> PathBuf {
    config::data_dir().join("window-starting")
}

/// The renderer that is known to work on this machine, once we had to find out.
fn renderer_choice() -> PathBuf {
    config::data_dir().join("renderer.txt")
}

fn read_renderer(path: &std::path::Path) -> Option<Renderer> {
    std::fs::read_to_string(path).ok().and_then(|text| Renderer::parse(&text))
}

fn remember_renderer(renderer: Renderer) {
    let _ = std::fs::create_dir_all(config::data_dir());
    let _ = std::fs::write(renderer_choice(), renderer.name());
}

/// Which renderer to try first, and whether the choice should be written down.
fn pick_renderer(forced: Option<Renderer>, saved: Option<Renderer>, died_with: Option<Renderer>) -> (Renderer, bool) {
    if let Some(forced) = forced {
        return (forced, false);
    }
    let preferred = saved.unwrap_or(Renderer::Wgpu);
    match died_with {
        Some(failed) if failed == preferred => (preferred.other(), true),
        _ => (preferred, false),
    }
}

fn native_options(renderer: Renderer) -> eframe::NativeOptions {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(config::APP_NAME)
        .with_app_id("downdraft")
        .with_inner_size([1140.0, 740.0])
        .with_min_inner_size([900.0, 560.0]);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(theme::ICON_PNG) {
        viewport = viewport.with_icon(Arc::new(icon));
    }
    let mut options = eframe::NativeOptions { viewport, centered: true, ..Default::default() };
    match renderer {
        Renderer::Glow => options.renderer = eframe::Renderer::Glow,
        Renderer::Wgpu => {
            options.renderer = eframe::Renderer::Wgpu;
            if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
                // A flat 2D window: the integrated GPU is plenty, and on laptops it avoids
                // waking the discrete one.
                if std::env::var_os("WGPU_POWER_PREF").is_none() {
                    setup.power_preference = eframe::wgpu::PowerPreference::LowPower;
                }
                // On Windows stay on Direct3D 12. Probing Vulkan and OpenGL as well loads every
                // driver and overlay hook on the machine, and a broken one takes the app down
                // before its window exists.
                #[cfg(windows)]
                if std::env::var_os("WGPU_BACKEND").is_none() {
                    setup.instance_descriptor.backends = eframe::wgpu::Backends::DX12;
                }
            }
        }
    }
    options
}

/// See [`extension_bundle::refresh_exported`].
pub fn refresh_exported_extension() -> Vec<PathBuf> {
    extension_bundle::refresh_exported()
}

pub fn run(mgr: Arc<Manager>, minimized: bool) {
    // DOWNDRAFT_RENDERER=wgpu|glow overrides the automatic choice.
    let forced = std::env::var("DOWNDRAFT_RENDERER").ok().and_then(|v| Renderer::parse(&v));
    let died_with = read_renderer(&starting_marker());
    let (first, changed) = pick_renderer(forced, read_renderer(&renderer_choice()), died_with);
    if changed {
        crate::applog::line(format!(
            "the last start never got its window up with {}; using {} from now on",
            first.other().name(),
            first.name()
        ));
        remember_renderer(first);
    }

    let mut problems = Vec::new();
    for (attempt, renderer) in [first, first.other()].into_iter().enumerate() {
        crate::applog::line(format!("opening the window with {}", renderer.name()));
        let _ = std::fs::create_dir_all(config::data_dir());
        let _ = std::fs::write(starting_marker(), renderer.name());
        let app_mgr = mgr.clone();
        let startup = Startup { renderer, remember: attempt > 0 };
        let result = eframe::run_native(
            config::APP_NAME,
            native_options(renderer),
            Box::new(move |cc| Ok(Box::new(App::new(cc, app_mgr, minimized, startup)))),
        );
        let _ = std::fs::remove_file(starting_marker());
        match result {
            Ok(()) => return,
            Err(error) => {
                crate::applog::line(format!("the window could not open with {}: {error}", renderer.name()));
                problems.push(format!("{}: {error}", renderer.name()));
            }
        }
    }

    let message = format!(
        "Downdraft could not open its window.\n\n{}\n\nDetails were saved to:\n{}",
        problems.join("\n"),
        crate::applog::path().display()
    );
    let _ = std::fs::write(config::data_dir().join("last-error.txt"), &message);
    eprintln!("{message}");
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title(config::APP_NAME)
        .set_description(message)
        .show();
}

/// What `run` tells the window about how it was started.
#[derive(Clone, Copy)]
struct Startup {
    renderer: Renderer,
    /// This renderer is the fallback after the preferred one failed: keep it if it works.
    remember: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Filter {
    All,
    Active,
    Paused,
    Completed,
    Failed,
    Type(Category),
}

impl Filter {
    fn matches(self, s: &Snapshot) -> bool {
        match self {
            Filter::All => true,
            Filter::Active => matches!(s.status, Status::Queued | Status::Connecting | Status::Downloading),
            Filter::Paused => s.status == Status::Paused,
            Filter::Completed => s.status == Status::Completed,
            Filter::Failed => s.status == Status::Failed,
            Filter::Type(c) => s.category == c,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Filter::All => "All downloads",
            Filter::Active => "Downloading",
            Filter::Paused => "Paused",
            Filter::Completed => "Finished",
            Filter::Failed => "Failed",
            Filter::Type(c) => c.label(),
        }
    }
}

enum Action {
    Select(DownloadId),
    Pause(DownloadId),
    Resume(DownloadId),
    Restart(DownloadId),
    AskRemove(DownloadId),
    Open(PathBuf),
    Reveal(PathBuf, PathBuf),
    Copy(String),
}

#[derive(Clone, Copy, PartialEq)]
pub enum ToastKind {
    Good,
    Bad,
    Info,
}

pub struct Toast {
    kind: ToastKind,
    text: String,
    born: Option<f64>,
}

#[derive(Default)]
pub struct Toasts(Vec<Toast>);

impl Toasts {
    pub fn push(&mut self, kind: ToastKind, text: impl Into<String>) {
        self.0.push(Toast { kind, text: text.into(), born: None });
        if self.0.len() > 4 {
            self.0.remove(0);
        }
    }
}

struct App {
    mgr: Arc<Manager>,
    tex: Textures,
    filter: Filter,
    search: String,
    selected: Option<DownloadId>,
    add: Option<AddDialog>,
    settings: Option<SettingsDialog>,
    confirm: Option<ConfirmRemove>,
    toasts: Toasts,
    frames: u32,
    start_minimized: bool,
    startup: Startup,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, mgr: Arc<Manager>, minimized: bool, startup: Startup) -> Self {
        crate::applog::line("graphics ready, building the interface");
        let tex = theme::install(&cc.egui_ctx);
        let ctx = cc.egui_ctx.clone();
        mgr.set_repaint(move || ctx.request_repaint());

        let mut app = Self {
            mgr,
            tex,
            filter: Filter::All,
            search: String::new(),
            selected: None,
            add: None,
            settings: None,
            confirm: None,
            toasts: Toasts::default(),
            frames: 0,
            start_minimized: minimized,
            startup,
        };
        // Developer aid for screenshots: DOWNDRAFT_UI_OPEN=add|settings|browser|select
        match std::env::var("DOWNDRAFT_UI_OPEN").unwrap_or_default().as_str() {
            "add" => app.add = Some(AddDialog::new(&app.mgr, Some("https://example.com/files/ubuntu-26.04-desktop-amd64.iso".into()))),
            "settings" => app.settings = Some(SettingsDialog::new(&app.mgr, SettingsTab::Downloads)),
            "browser" => app.settings = Some(SettingsDialog::new(&app.mgr, SettingsTab::Browser)),
            "select" => app.selected = app.mgr.snapshots().iter().find(|s| s.status.is_active()).map(|s| s.id),
            _ => {}
        }
        app
    }

    /// Called once a few frames have made it to the screen.
    fn window_is_up(&mut self, frame: &eframe::Frame) {
        let _ = std::fs::remove_file(starting_marker());
        if self.startup.remember {
            remember_renderer(self.startup.renderer);
        }
        crate::applog::line(format!(
            "window is up ({}{})",
            graphics_description(frame),
            if self.startup.remember { ", kept as the renderer for this machine" } else { "" }
        ));
    }

    fn open_add(&mut self, prefill: Option<String>) {
        if self.add.is_none() {
            let prefill = prefill.or_else(clipboard_url);
            self.add = Some(AddDialog::new(&self.mgr, prefill));
        }
    }

    fn any_dialog(&self) -> bool {
        self.add.is_some() || self.settings.is_some() || self.confirm.is_some()
    }

    fn pump_events(&mut self) {
        for event in self.mgr.drain_events() {
            match event {
                Event::Completed { name } => self.toasts.push(ToastKind::Good, format!("Finished  {name}")),
                Event::Failed { name, error } => self.toasts.push(ToastKind::Bad, format!("{name} — {error}")),
                Event::Captured { name } => self.toasts.push(ToastKind::Info, format!("Caught from Chrome  {name}")),
            }
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context, snaps: &[Snapshot]) {
        if self.any_dialog() {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::N)) {
            self.open_add(None);
            return;
        }
        if ctx.text_edit_focused() {
            return;
        }
        // Ctrl+V anywhere in the window with a link on the clipboard starts a new download.
        let pasted = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Paste(text) if util::looks_like_url(text.trim()) => Some(text.trim().to_string()),
                _ => None,
            })
        });
        if let Some(url) = pasted {
            self.open_add(Some(url));
            return;
        }
        if let Some(sel) = self.selected.and_then(|id| snaps.iter().find(|s| s.id == id)) {
            if ctx.input(|i| i.key_pressed(Key::Delete)) {
                self.confirm = Some(ConfirmRemove::new(sel));
            } else if ctx.input(|i| i.key_pressed(Key::Space)) {
                match sel.status {
                    Status::Paused | Status::Failed => self.mgr.resume(sel.id),
                    Status::Queued | Status::Connecting | Status::Downloading => self.mgr.pause(sel.id),
                    Status::Completed => {}
                }
            }
        }
    }

    // ------------------------------------------------------------------------------ top bar

    fn top_bar(&mut self, ui: &mut Ui, snaps: &[Snapshot]) {
        let rect = ui.max_rect();
        ui.allocate_rect(rect, Sense::hover());
        let painter = ui.painter().clone();
        painter.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, theme::BORDER));

        // Brand
        let logo = Rect::from_center_size(pos2(rect.left() + 40.0, rect.center().y), vec2(40.0, 40.0));
        painter.image(self.tex.logo.id(), logo, UV_FULL, Color32::WHITE);
        painter.text(
            pos2(logo.right() + 12.0, rect.center().y - 9.0),
            Align2::LEFT_CENTER,
            config::APP_NAME,
            theme::bold(18.5),
            theme::TEXT,
        );
        painter.text(
            pos2(logo.right() + 12.5, rect.center().y + 12.0),
            Align2::LEFT_CENTER,
            "Download accelerator",
            theme::regular(11.5),
            theme::TEXT_FAINT,
        );

        // Buttons on the right
        let cy = rect.center().y;
        let mut x = rect.right() - 18.0;
        let square = |x: &mut f32| {
            let r = Rect::from_min_size(pos2(*x - 38.0, cy - 19.0), vec2(38.0, 38.0));
            *x -= 42.0;
            r
        };
        let r_settings = square(&mut x);
        let r_pause = square(&mut x);
        let r_resume = square(&mut x);
        if widgets::icon_button(ui, r_settings, Id::unique("top-settings"), ph::GEAR_SIX, "Settings", theme::TEXT).clicked() {
            self.settings = Some(SettingsDialog::new(&self.mgr, SettingsTab::Downloads));
        }
        if widgets::icon_button(ui, r_pause, Id::unique("top-pause"), ph::PAUSE, "Pause all", theme::AMBER).clicked() {
            self.mgr.pause_all();
        }
        if widgets::icon_button(ui, r_resume, Id::unique("top-resume"), ph::PLAY, "Resume all", theme::GREEN).clicked() {
            self.mgr.resume_all();
        }
        x -= 8.0;
        let add_rect = Rect::from_min_size(pos2(x - 164.0, cy - 20.0), vec2(164.0, 40.0));
        if widgets::primary_button_at(ui, add_rect, Id::unique("top-add"), &self.tex, Some(ph::PLUS), "Add download")
            .on_hover_text("Ctrl+N — or just press Ctrl+V with a link copied")
            .clicked()
        {
            self.open_add(None);
        }

        // Live speed
        let left = rect.left() + SIDE_W + 24.0;
        let right = add_rect.left() - 24.0;
        let width = (right - left).min(430.0);
        if width > 190.0 {
            let pill = Rect::from_min_size(pos2(left, cy - 24.0), vec2(width, 48.0));
            widgets::card(&painter, pill, 14.0, theme::SUBTLE, theme::BORDER);
            let speed = self.mgr.total_speed();
            let active = snaps.iter().filter(|s| s.status.is_active()).count();
            let queued = snaps.iter().filter(|s| s.status == Status::Queued).count();

            let bolt = Rect::from_center_size(pos2(pill.left() + 26.0, cy), vec2(30.0, 30.0));
            let lit = active > 0;
            if lit {
                widgets::glow(&painter, bolt, 15.0, theme::alpha(theme::BLUE, 0.22), 12.0);
                widgets::gradient_rect(&painter, bolt, 15.0, &self.tex.soft, 0.0, 1.0);
            } else {
                painter.rect_filled(bolt, 15, theme::TRACK);
            }
            painter.text(
                bolt.center(),
                Align2::CENTER_CENTER,
                ph::LIGHTNING,
                theme::icon_fill(16.0),
                if lit { theme::INK } else { theme::TEXT_FAINT },
            );
            let tx = bolt.right() + 11.0;
            painter.text(
                pos2(tx, cy - 8.0),
                Align2::LEFT_CENTER,
                if lit { util::fmt_speed(speed) } else { "Idle".to_string() },
                theme::semibold(16.0),
                theme::TEXT,
            );
            let sub = match (active, queued) {
                (0, 0) => "Nothing downloading".to_string(),
                (a, 0) => format!("{a} active"),
                (a, q) => format!("{a} active · {q} waiting"),
            };
            painter.text(pos2(tx, cy + 11.0), Align2::LEFT_CENTER, sub, theme::regular(11.5), theme::TEXT_DIM);

            let chart = Rect::from_min_max(pos2(tx + 128.0, pill.top() + 8.0), pos2(pill.right() - 12.0, pill.bottom() - 8.0));
            if chart.width() > 40.0 {
                let hist = self.mgr.speed_history();
                let color = if lit { theme::BLUE } else { theme::TEXT_FAINT };
                widgets::sparkline(&painter.with_clip_rect(chart.expand(2.0)), chart, &hist, color, 64.0 * 1024.0);
            }
        }
    }

    // ------------------------------------------------------------------------------ sidebar

    fn sidebar(&mut self, ui: &mut Ui, snaps: &[Snapshot]) {
        let rect = ui.max_rect();
        ui.allocate_rect(rect, Sense::hover());
        let painter = ui.painter().clone();
        painter.vline(rect.right() - 0.5, rect.y_range(), Stroke::new(1.0, theme::BORDER));

        let count = |f: Filter| snaps.iter().filter(|s| f.matches(s)).count();
        let mut y = rect.top() + 18.0;
        let section = |y: &mut f32, text: &str| {
            painter.text(pos2(rect.left() + 24.0, *y + 8.0), Align2::LEFT_CENTER, text, theme::semibold(10.5), theme::TEXT_FAINT);
            *y += 26.0;
        };

        section(&mut y, "DOWNLOADS");
        let main = [
            (Filter::All, ph::SQUARES_FOUR, theme::TEXT),
            (Filter::Active, ph::DOWNLOAD_SIMPLE, theme::BLUE),
            (Filter::Paused, ph::PAUSE_CIRCLE, theme::AMBER),
            (Filter::Completed, ph::CHECK_CIRCLE, theme::GREEN),
            (Filter::Failed, ph::WARNING_CIRCLE, theme::ROSE),
        ];
        for (filter, icon, tint) in main {
            self.nav_item(ui, rect, &mut y, filter, icon, tint, count(filter));
        }

        y += 14.0;
        section(&mut y, "FILE TYPES");
        for cat in Category::ALL {
            let n = count(Filter::Type(cat));
            if n == 0 && self.filter != Filter::Type(cat) && cat == Category::Other {
                continue;
            }
            let (icon, tint) = category_style(cat);
            self.nav_item(ui, rect, &mut y, Filter::Type(cat), icon, tint, n);
        }

        // Browser link status, pinned to the bottom.
        let card = Rect::from_min_max(pos2(rect.left() + 14.0, rect.bottom() - 82.0), pos2(rect.right() - 14.0, rect.bottom() - 14.0));
        if card.top() > y + 8.0 {
            let id = Id::unique("side-browser");
            let resp = ui.interact(card, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let bridge = self.mgr.bridge.lock().clone();
            let (dot, title, sub) = if let Some(err) = &bridge.error {
                (theme::ROSE, "Browser link is off", err.clone())
            } else if !bridge.listening {
                (theme::AMBER, "Browser link starting", "One moment…".to_string())
            } else if let Some(seen) = bridge.last_seen {
                // The extension checks in about once a minute while the browser is open.
                if seen.elapsed() < Duration::from_secs(150) {
                    (theme::GREEN, "Chrome is connected", "Downloads are caught automatically".to_string())
                } else {
                    (theme::SLATE, "Chrome is closed", "It reconnects by itself when it opens".to_string())
                }
            } else {
                (theme::AMBER, "Connect Chrome", "Click to set up the extension".to_string())
            };
            widgets::card(&painter, card, 14.0, if resp.hovered() { theme::CARD_ACTIVE } else { theme::SUBTLE }, theme::BORDER);
            let c = pos2(card.left() + 20.0, card.top() + 23.0);
            widgets::glow(&painter, Rect::from_center_size(c, vec2(10.0, 10.0)), 5.0, theme::alpha(dot, 0.35), 8.0);
            painter.circle_filled(c, 4.5, dot);
            painter.text(pos2(c.x + 14.0, c.y), Align2::LEFT_CENTER, title, theme::semibold(13.0), theme::TEXT);
            let g = widgets::elided(&painter, &sub, theme::regular(11.5), theme::TEXT_DIM, card.width() - 28.0);
            painter.galley(pos2(card.left() + 14.0, card.top() + 39.0), g, theme::TEXT_DIM);
            if resp.clicked() {
                self.settings = Some(SettingsDialog::new(&self.mgr, SettingsTab::Browser));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn nav_item(&mut self, ui: &Ui, side: Rect, y: &mut f32, filter: Filter, icon: &str, tint: Color32, count: usize) {
        let rect = Rect::from_min_size(pos2(side.left() + 12.0, *y), vec2(side.width() - 24.0, 36.0));
        *y += 39.0;
        let id = Id::unique(("nav", filter.title()));
        let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let selected = self.filter == filter;
        let t = ui.ctx().animate_bool_with_time(id.with("sel"), selected, 0.12);
        let painter = ui.painter();
        if selected || resp.hovered() {
            painter.rect_filled(rect, 10, if selected { theme::CARD_ACTIVE } else { theme::CARD_HOVER });
        }
        if t > 0.0 {
            let bar = Rect::from_min_size(pos2(rect.left(), rect.center().y - 8.0 * t), vec2(3.0, 16.0 * t));
            widgets::gradient_rect(painter, bar, 1.5, &self.tex.accent, 0.0, 1.0);
        }
        let icon_color = if selected { tint } else { theme::mix(theme::TEXT_FAINT, tint, 0.55) };
        painter.text(pos2(rect.left() + 22.0, rect.center().y), Align2::CENTER_CENTER, icon, theme::icon(18.0), icon_color);
        let (font, color) = if selected { (theme::semibold(13.5), theme::TEXT) } else { (theme::regular(13.5), theme::TEXT_DIM) };
        painter.text(pos2(rect.left() + 42.0, rect.center().y), Align2::LEFT_CENTER, filter.title(), font, color);
        if count > 0 {
            painter.text(
                pos2(rect.right() - 12.0, rect.center().y),
                Align2::RIGHT_CENTER,
                count.to_string(),
                theme::medium(12.0),
                if selected { theme::TEXT_DIM } else { theme::TEXT_FAINT },
            );
        }
        if resp.clicked() {
            self.filter = filter;
        }
    }

    // ------------------------------------------------------------------------------ list

    fn content(&mut self, ui: &mut Ui, snaps: &[Snapshot], actions: &mut Vec<Action>) {
        let full = ui.max_rect();
        let rect = full.shrink2(vec2(24.0, 0.0));
        let painter = ui.painter().clone();

        // Header
        let header = Rect::from_min_size(pos2(rect.left(), rect.top() + 18.0), vec2(rect.width(), 38.0));
        let title = painter.text(header.left_center(), Align2::LEFT_CENTER, self.filter.title(), theme::bold(21.0), theme::TEXT);
        let needle = self.search.trim().to_lowercase();
        let visible: Vec<&Snapshot> = snaps
            .iter()
            .filter(|s| self.filter.matches(s))
            .filter(|s| needle.is_empty() || s.file_name.to_lowercase().contains(&needle) || s.url.to_lowercase().contains(&needle))
            .collect();
        painter.text(
            pos2(title.right() + 12.0, header.center().y + 2.0),
            Align2::LEFT_CENTER,
            visible.len().to_string(),
            theme::medium(14.0),
            theme::TEXT_FAINT,
        );

        let mut right = header.right();
        let search_rect = Rect::from_min_size(pos2(right - 240.0, header.top() + 1.0), vec2(240.0, 36.0));
        right = search_rect.left() - 10.0;
        widgets::search_field(ui, search_rect, &mut self.search, "Search downloads");
        if snaps.iter().any(|s| s.status == Status::Completed) {
            let r = Rect::from_min_size(pos2(right - 142.0, header.top() + 1.0), vec2(142.0, 36.0));
            if widgets::ghost_button_sized(ui, r, Id::unique("clear-finished"), Some(ph::BROOM), "Clear finished", Tone::Neutral)
                .on_hover_text("Remove finished downloads from this list. The files stay where they are.")
                .clicked()
            {
                self.mgr.clear_completed();
            }
        }

        let list_rect = Rect::from_min_max(pos2(full.left(), header.bottom() + 14.0), full.max);
        let mut list_ui = ui.new_child(egui::UiBuilder::new().max_rect(list_rect));
        if visible.is_empty() {
            self.empty_state(&mut list_ui, snaps.is_empty());
            return;
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut list_ui, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            for s in visible {
                let selected = self.selected == Some(s.id);
                self.card(ui, s, selected, actions);
            }
            ui.add_space(14.0);
        });
    }

    fn empty_state(&mut self, ui: &mut Ui, nothing_at_all: bool) {
        let rect = ui.max_rect();
        let painter = ui.painter().clone();
        let c = pos2(rect.center().x, rect.center().y - 60.0);
        let orb = Rect::from_center_size(c, vec2(84.0, 84.0));
        widgets::glow(&painter, orb.expand(6.0), 48.0, theme::alpha(theme::INDIGO, 0.16), 60.0);
        painter.image(self.tex.logo.id(), orb, UV_FULL, Color32::from_white_alpha(if nothing_at_all { 255 } else { 110 }));
        let (title, body) = if nothing_at_all {
            (
                "Ready when you are",
                "Paste a link with Ctrl+V, press Add download,\nor simply download something in Chrome.",
            )
        } else {
            ("Nothing here", "No downloads match this view.")
        };
        painter.text(pos2(c.x, c.y + 70.0), Align2::CENTER_CENTER, title, theme::semibold(18.0), theme::TEXT);
        let g = painter.layout(body.to_string(), theme::regular(13.5), theme::TEXT_DIM, 420.0);
        let mut y = c.y + 92.0;
        for line in body.lines() {
            painter.text(pos2(c.x, y), Align2::CENTER_TOP, line, theme::regular(13.5), theme::TEXT_DIM);
            y += 20.0;
        }
        let _ = g;
        if nothing_at_all {
            let r = Rect::from_center_size(pos2(c.x, y + 34.0), vec2(170.0, 40.0));
            if widgets::primary_button_at(ui, r, Id::unique("empty-add"), &self.tex, Some(ph::PLUS), "Add download").clicked() {
                self.open_add(None);
            }
        }
    }

    fn card(&self, ui: &mut Ui, s: &Snapshot, selected: bool, actions: &mut Vec<Action>) {
        let done = s.status == Status::Completed;
        let base_h = if done { 72.0 } else { 88.0 };
        let id = Id::unique(("card", s.id));
        let open_t = ui.ctx().animate_bool_with_time(id.with("open"), selected, 0.16);
        let detail_h = 156.0;
        let height = base_h + detail_h * open_t;

        let width = ui.available_width() - 48.0;
        let (outer, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let rect = Rect::from_min_size(pos2(outer.left() + 24.0, outer.top()), vec2(width, height));
        if !ui.is_rect_visible(rect) {
            return;
        }
        let resp = ui.interact(rect, id, Sense::click());
        let hover_t = ui.ctx().animate_bool_with_time(id.with("hover"), resp.hovered() || selected, 0.12);
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));

        // Rows take a soft tint from their state: blue while downloading, amber when paused, rose on failure.
        let state_color = match s.status {
            Status::Downloading | Status::Connecting => Some(theme::BLUE),
            Status::Paused => Some(theme::AMBER),
            Status::Failed => Some(theme::ROSE),
            Status::Queued | Status::Completed => None,
        };
        let (rest, hovered) = state_color.map(theme::tint).unwrap_or((theme::CARD, theme::CARD_HOVER));
        let fill = theme::mix(rest, hovered, hover_t);
        let border = match (selected, state_color) {
            (true, Some(c)) => theme::mix(theme::BORDER_STRONG, c, 0.40),
            (true, None) => theme::mix(theme::BORDER_STRONG, theme::INDIGO, 0.35),
            (false, Some(c)) => theme::mix(theme::BORDER, c, 0.16),
            (false, None) => theme::BORDER,
        };
        let shadow_clip = rect.expand2(vec2(10.0, 16.0)).intersect(ui.clip_rect());
        widgets::raised_card(&ui.painter().with_clip_rect(shadow_clip), rect, 14.0, fill, border, hover_t);

        // File-type badge
        let (cat_icon, cat_color) = category_style(s.category);
        let badge = Rect::from_min_size(pos2(rect.left() + 14.0, rect.top() + 14.0), vec2(44.0, 44.0));
        painter.rect_filled(badge, 12, theme::alpha(cat_color, 0.13));
        painter.text(badge.center(), Align2::CENTER_CENTER, cat_icon, theme::icon_fill(22.0), cat_color);
        if done {
            let c = pos2(badge.right() - 3.0, badge.bottom() - 3.0);
            painter.circle_filled(c, 9.0, fill);
            painter.text(c, Align2::CENTER_CENTER, ph::CHECK_CIRCLE, theme::icon_fill(16.0), theme::GREEN);
        }

        // Action buttons (right)
        let cy = rect.top() + 36.0;
        let mut x = rect.right() - 12.0;
        let slot = |x: &mut f32| {
            let r = Rect::from_min_size(pos2(*x - 32.0, cy - 16.0), vec2(32.0, 32.0));
            *x -= 34.0;
            r
        };
        let r_remove = slot(&mut x);
        let r_folder = slot(&mut x);
        // A finished file gets a labelled Play / Open button: it is what people come back for.
        let (open_icon, open_label) = open_action(s.category);
        let r_main = if done {
            let r = Rect::from_min_size(pos2(x - OPEN_BUTTON_W, cy - 16.0), vec2(OPEN_BUTTON_W, 32.0));
            x -= OPEN_BUTTON_W + 4.0;
            r
        } else {
            slot(&mut x)
        };
        let dir_for_reveal = s.dir.clone();
        if widgets::icon_button(ui, r_remove, id.with("rm"), ph::X, if done { "Remove from list" } else { "Cancel and remove" }, theme::ROSE)
            .clicked()
        {
            actions.push(Action::AskRemove(s.id));
        }
        if widgets::icon_button(ui, r_folder, id.with("dir"), ph::FOLDER_OPEN, "Show in folder", theme::TEXT).clicked() {
            actions.push(Action::Reveal(s.path.clone().unwrap_or_else(|| dir_for_reveal.clone()), dir_for_reveal.clone()));
        }
        match s.status {
            Status::Completed => {
                let tip = if open_label == "Play" { "Play this file" } else { "Open this file" };
                if widgets::primary_button_at(ui, r_main, id.with("open"), &self.tex, Some(open_icon), open_label)
                    .on_hover_text(tip)
                    .clicked()
                {
                    if let Some(p) = &s.path {
                        actions.push(Action::Open(p.clone()));
                    }
                }
            }
            Status::Paused => {
                if widgets::icon_button(ui, r_main, id.with("play"), ph::PLAY, "Resume", theme::GREEN).clicked() {
                    actions.push(Action::Resume(s.id));
                }
            }
            Status::Failed => {
                if widgets::icon_button(ui, r_main, id.with("retry"), ph::ARROW_CLOCKWISE, "Try again", theme::BLUE).clicked() {
                    actions.push(Action::Resume(s.id));
                }
            }
            _ => {
                if widgets::icon_button(ui, r_main, id.with("pause"), ph::PAUSE, "Pause", theme::AMBER).clicked() {
                    actions.push(Action::Pause(s.id));
                }
            }
        }

        // Status on the right of the text
        x -= 8.0;
        let status_right = pos2(x, cy);
        let status_rect = match s.status {
            Status::Downloading | Status::Paused if s.total.is_some() => {
                let pct = format!("{:.0}%", (s.progress() * 100.0).floor());
                let color = if s.status == Status::Paused { theme::AMBER } else { theme::TEXT };
                let r = painter.text(pos2(status_right.x, cy - 7.0), Align2::RIGHT_CENTER, pct, theme::semibold(16.0), color);
                let label = if s.status == Status::Paused { "paused".to_string() } else { format!("{} conn", s.conns) };
                let r2 = painter.text(pos2(status_right.x, cy + 11.0), Align2::RIGHT_CENTER, label, theme::regular(11.0), theme::TEXT_FAINT);
                r.union(r2)
            }
            Status::Paused => widgets::chip(&painter, status_right, "Paused", theme::AMBER),
            Status::Queued => widgets::chip(&painter, status_right, "Waiting", theme::SLATE),
            Status::Connecting => widgets::chip(&painter, status_right, "Connecting", theme::BLUE),
            Status::Failed => widgets::chip(&painter, status_right, "Failed", theme::ROSE),
            Status::Completed => {
                let when = s.completed_at.map(util::fmt_ago).unwrap_or_default();
                painter.text(status_right, Align2::RIGHT_CENTER, when, theme::regular(12.0), theme::TEXT_FAINT)
            }
            Status::Downloading => widgets::chip(&painter, status_right, "Downloading", theme::BLUE),
        };

        // Name and subtitle
        let tx = badge.right() + 14.0;
        let text_w = (status_rect.left() - 16.0 - tx).max(60.0);
        let name = widgets::elided(&painter, &s.file_name, theme::semibold(14.5), theme::TEXT, text_w);
        painter.galley(pos2(tx, rect.top() + 16.0), name, theme::TEXT);

        let dim = theme::TEXT_DIM;
        let f = theme::regular(12.5);
        let sep = "   ·   ";
        let size_text = match s.total {
            Some(t) if done => util::fmt_bytes(t),
            Some(t) => format!("{} of {}", util::fmt_bytes(s.downloaded), util::fmt_bytes(t)),
            None => util::fmt_bytes(s.downloaded),
        };
        let speed_text = util::fmt_speed(s.speed);
        let eta_text = s.eta_secs.map(|e| format!("{} left", util::fmt_duration(e))).unwrap_or_default();
        let err_text = s.error.clone().unwrap_or_else(|| "Something went wrong.".into());
        let host_line = format!("Connecting to {}…", if s.host.is_empty() { "server" } else { &s.host });
        let mut parts: Vec<(&str, Color32, egui::FontId)> = Vec::new();
        match s.status {
            Status::Downloading => {
                parts.push((&size_text, dim, f.clone()));
                parts.push((sep, theme::TEXT_FAINT, f.clone()));
                parts.push((&speed_text, theme::BLUE, theme::semibold(12.5)));
                if !eta_text.is_empty() {
                    parts.push((sep, theme::TEXT_FAINT, f.clone()));
                    parts.push((&eta_text, dim, f.clone()));
                }
            }
            Status::Connecting => parts.push((&host_line, dim, f.clone())),
            Status::Queued => parts.push(("Waiting for a free slot", dim, f.clone())),
            Status::Paused => {
                parts.push((&size_text, dim, f.clone()));
                if !s.resumable && s.downloaded > 0 {
                    parts.push((sep, theme::TEXT_FAINT, f.clone()));
                    parts.push(("server cannot resume — restarts from 0", theme::AMBER, f.clone()));
                }
            }
            Status::Failed => parts.push((&err_text, theme::ROSE, f.clone())),
            Status::Completed => {
                parts.push((&size_text, dim, f.clone()));
                if !s.host.is_empty() {
                    parts.push((sep, theme::TEXT_FAINT, f.clone()));
                    parts.push((&s.host, dim, f.clone()));
                }
                if s.from_browser {
                    parts.push((sep, theme::TEXT_FAINT, f.clone()));
                    parts.push(("from Chrome", dim, f.clone()));
                }
            }
        }
        let sub = widgets::rich_line(&painter, &parts, text_w);
        painter.galley(pos2(tx, rect.top() + 39.0), sub, dim);

        // Progress
        if !done {
            let bar = Rect::from_min_max(pos2(tx, rect.top() + 68.0), pos2(rect.right() - 18.0, rect.top() + 74.0));
            self.progress_bar(ui, &painter, bar, s);
        }

        // Details
        if open_t > 0.0 {
            let details = Rect::from_min_max(pos2(rect.left(), rect.top() + base_h), rect.max);
            let mut p = painter.with_clip_rect(details.intersect(ui.clip_rect()));
            p.set_opacity(open_t);
            self.card_details(ui, &p, details, s, id, actions);
        }

        if resp.double_clicked() && done {
            // Double-click a finished download to play or open it.
            if let Some(p) = &s.path {
                actions.push(Action::Open(p.clone()));
            }
        } else if resp.clicked() {
            actions.push(Action::Select(s.id));
        }
        resp.context_menu(|ui| {
            ui.set_width(204.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            if done {
                if widgets::menu_item(ui, open_icon, open_label, theme::BLUE) {
                    if let Some(p) = &s.path {
                        actions.push(Action::Open(p.clone()));
                    }
                    ui.close();
                }
            } else if matches!(s.status, Status::Paused | Status::Failed) {
                if widgets::menu_item(ui, ph::PLAY, "Resume", theme::GREEN) {
                    actions.push(Action::Resume(s.id));
                    ui.close();
                }
            } else if widgets::menu_item(ui, ph::PAUSE, "Pause", theme::AMBER) {
                actions.push(Action::Pause(s.id));
                ui.close();
            }
            if widgets::menu_item(ui, ph::FOLDER_OPEN, "Show in folder", theme::TEXT_DIM) {
                actions.push(Action::Reveal(s.path.clone().unwrap_or_else(|| s.dir.clone()), s.dir.clone()));
                ui.close();
            }
            if widgets::menu_item(ui, ph::LINK, "Copy link", theme::TEXT_DIM) {
                actions.push(Action::Copy(s.url.clone()));
                ui.close();
            }
            if !s.status.is_active() && widgets::menu_item(ui, ph::ARROW_COUNTER_CLOCKWISE, "Download again", theme::TEXT_DIM) {
                actions.push(Action::Restart(s.id));
                ui.close();
            }
            ui.separator();
            if widgets::menu_item(ui, ph::TRASH, "Remove", theme::ROSE) {
                actions.push(Action::AskRemove(s.id));
                ui.close();
            }
        });
    }

    /// The segment map: every connection's stretch of the file, filling in as it downloads.
    fn progress_bar(&self, ui: &Ui, painter: &egui::Painter, bar: Rect, s: &Snapshot) {
        painter.rect_filled(bar, 3, theme::mix(theme::TRACK, theme::TEXT_FAINT, 0.12));
        let w = bar.width();
        let time = ui.input(|i| i.time) as f32;
        match (s.total, s.status) {
            (Some(total), _) if total > 0 && !s.segs.is_empty() => {
                let total = total as f32;
                let live = s.status == Status::Downloading;
                for &(start, _end, upto, active) in &s.segs {
                    if upto <= start {
                        continue;
                    }
                    let x0 = bar.left() + start as f32 / total * w;
                    let x1 = (bar.left() + upto as f32 / total * w).max(x0 + 1.5).min(bar.right());
                    let seg = Rect::from_min_max(pos2(x0, bar.top()), pos2(x1, bar.bottom()));
                    match s.status {
                        Status::Failed => {
                            painter.rect_filled(seg, 3, theme::mix(Color32::WHITE, theme::ROSE, 0.55));
                        }
                        Status::Paused | Status::Queued => {
                            painter.rect_filled(seg, 3, Color32::from_rgb(0xF5, 0xB9, 0x42));
                        }
                        _ => {
                            widgets::gradient_rect(painter, seg, 3.0, &self.tex.accent, start as f32 / total, upto as f32 / total);
                            if live && active {
                                // A bright head on every working connection.
                                let pulse = 0.55 + 0.45 * (time * 5.0 + start as f32 * 0.001).sin();
                                let head = Rect::from_center_size(pos2(x1, bar.center().y), vec2(6.0, 6.0));
                                widgets::glow(painter, head.expand(3.0), 6.0, theme::alpha(theme::BLUE, 0.30 * pulse), 8.0);
                                painter.circle_filled(head.center(), 3.6, theme::BLUE);
                                painter.circle_filled(head.center(), 2.0, Color32::WHITE);
                            }
                        }
                    }
                }
            }
            (_, Status::Connecting) | (None, Status::Downloading) => {
                // Size unknown (or not known yet): a travelling highlight.
                let t = (time * 0.9).fract();
                let cx = bar.left() + (t * 1.4 - 0.2) * w;
                let chunk = Rect::from_min_max(pos2(cx - w * 0.14, bar.top()), pos2(cx + w * 0.14, bar.bottom())).intersect(bar);
                if chunk.width() > 0.0 {
                    widgets::gradient_rect(painter, chunk, 3.0, &self.tex.accent, 0.0, 1.0);
                }
            }
            _ => {}
        }
    }

    fn card_details(&self, ui: &Ui, p: &egui::Painter, area: Rect, s: &Snapshot, id: Id, actions: &mut Vec<Action>) {
        p.hline(area.left() + 14.0..=area.right() - 14.0, area.top(), Stroke::new(1.0, theme::BORDER));
        let chart_w = (area.width() * 0.32).clamp(180.0, 300.0);
        let chart = Rect::from_min_max(
            pos2(area.right() - 18.0 - chart_w, area.top() + 36.0),
            pos2(area.right() - 18.0, area.bottom() - 18.0),
        );
        let left = area.left() + 18.0;
        let label_w = 92.0;
        let value_w = chart.left() - 24.0 - left - label_w;
        let mut y = area.top() + 16.0;
        let row = |y: &mut f32, label: &str, value: &str, color: Color32| {
            p.text(pos2(left, *y + 8.0), Align2::LEFT_CENTER, label, theme::regular(12.0), theme::TEXT_FAINT);
            let g = widgets::elided(p, value, theme::regular(12.5), color, value_w);
            p.galley(pos2(left + label_w, *y), g, color);
            *y += 22.0;
        };
        row(&mut y, "Link", &s.url, theme::TEXT_DIM);
        let where_to = s.path.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| s.dir.display().to_string());
        row(&mut y, "Saved to", &where_to, theme::TEXT_DIM);
        let conn = match s.status {
            Status::Completed => format!("{} used", s.max_conns),
            _ if !s.resumable && s.total.is_some() => "1 — this server does not allow splitting".to_string(),
            _ => format!("{} of {} working", s.conns, s.max_conns),
        };
        row(&mut y, "Connections", &conn, theme::TEXT_DIM);
        let avg = if s.avg_speed > 1.0 { util::fmt_speed(s.avg_speed) } else { "—".into() };
        row(&mut y, "Average", &format!("{avg}   ·   added {}", util::fmt_ago(s.added_at)), theme::TEXT_DIM);

        // Speed chart
        p.text(pos2(chart.left(), area.top() + 22.0), Align2::LEFT_CENTER, "SPEED", theme::semibold(10.5), theme::TEXT_FAINT);
        let peak = s.speed_hist.iter().copied().fold(0.0f32, f32::max);
        if peak > 0.0 {
            p.text(
                pos2(chart.right(), area.top() + 22.0),
                Align2::RIGHT_CENTER,
                format!("peak {}", util::fmt_speed(peak as f64)),
                theme::regular(11.0),
                theme::TEXT_FAINT,
            );
        }
        p.rect(chart, 8, theme::alpha(Color32::WHITE, 0.7), Stroke::new(1.0, theme::BORDER), egui::StrokeKind::Inside);
        if s.speed_hist.len() >= 2 {
            widgets::sparkline(&p.with_clip_rect(chart.intersect(p.clip_rect())), chart.shrink(2.0), &s.speed_hist, theme::BLUE, 32.0 * 1024.0);
        } else {
            p.text(chart.center(), Align2::CENTER_CENTER, "no data yet", theme::regular(11.5), theme::TEXT_FAINT);
        }

        // Small actions under the rows
        let by = area.bottom() - 46.0;
        if p.opacity() > 0.9 {
            let mut bx = left;
            let mut small = |text: &str, icon: &str, key: &str| {
                let w = 34.0 + ui.painter().layout_no_wrap(text.to_owned(), theme::medium(13.0), Color32::WHITE).size().x + 22.0;
                let r = Rect::from_min_size(pos2(bx, by), vec2(w, 30.0));
                bx += w + 8.0;
                widgets::ghost_button_sized(ui, r, id.with(key), Some(icon), text, Tone::Neutral).clicked()
            };
            if small("Copy link", ph::LINK, "copy") {
                actions.push(Action::Copy(s.url.clone()));
            }
            if !s.status.is_active() && small("Download again", ph::ARROW_COUNTER_CLOCKWISE, "again") {
                actions.push(Action::Restart(s.id));
            }
        }
    }

    // ------------------------------------------------------------------------------ overlays

    fn paint_toasts(&mut self, ctx: &egui::Context) {
        if self.toasts.0.is_empty() {
            return;
        }
        let now = ctx.input(|i| i.time);
        const LIFE: f64 = 5.0;
        for t in &mut self.toasts.0 {
            t.born.get_or_insert(now);
        }
        self.toasts.0.retain(|t| now - t.born.unwrap_or(now) < LIFE);
        let painter = ctx.layer_painter(egui::LayerId::new(Order::Tooltip, Id::unique("toasts")));
        let screen = ctx.content_rect();
        let mut y = screen.bottom() - 22.0;
        for t in self.toasts.0.iter().rev() {
            let age = now - t.born.unwrap_or(now);
            let fade = ((age / 0.18).min(1.0) * ((LIFE - age) / 0.4).clamp(0.0, 1.0)) as f32;
            let (icon, color) = match t.kind {
                ToastKind::Good => (ph::CHECK_CIRCLE, theme::GREEN),
                ToastKind::Bad => (ph::WARNING_CIRCLE, theme::ROSE),
                ToastKind::Info => (ph::LIGHTNING, theme::BLUE),
            };
            let galley = widgets::elided(&painter, &t.text, theme::medium(13.0), theme::TEXT, 380.0);
            let size = vec2(galley.size().x + 58.0, 44.0);
            let rect = Rect::from_min_size(pos2(screen.right() - 22.0 - size.x, y - size.y + (1.0 - fade) * 10.0), size);
            let mut p = painter.clone();
            p.set_opacity(fade);
            widgets::glow(&p, rect.translate(vec2(0.0, 6.0)), 12.0, Color32::from_rgba_unmultiplied(0x1E, 0x29, 0x4B, 46), 22.0);
            widgets::card(&p, rect, 12.0, theme::CARD, theme::BORDER_STRONG);
            p.text(pos2(rect.left() + 22.0, rect.center().y), Align2::CENTER_CENTER, icon, theme::icon_fill(18.0), color);
            p.galley(pos2(rect.left() + 42.0, rect.center().y - galley.size().y / 2.0), galley, theme::TEXT);
            y -= size.y + 8.0;
        }
        ctx.request_repaint_after(Duration::from_millis(33));
    }

    fn run_actions(&mut self, ctx: &egui::Context, actions: Vec<Action>, snaps: &[Snapshot]) {
        for action in actions {
            match action {
                Action::Select(id) => self.selected = if self.selected == Some(id) { None } else { Some(id) },
                Action::Pause(id) => self.mgr.pause(id),
                Action::Resume(id) => self.mgr.resume(id),
                Action::Restart(id) => self.mgr.restart(id),
                Action::AskRemove(id) => {
                    if let Some(s) = snaps.iter().find(|s| s.id == id) {
                        self.confirm = Some(ConfirmRemove::new(s));
                    }
                }
                Action::Open(path) => {
                    if path.exists() {
                        util::open_path(&path);
                    } else {
                        self.toasts.push(ToastKind::Bad, "That file has been moved or deleted.");
                    }
                }
                Action::Reveal(path, dir) => {
                    if path.exists() {
                        util::reveal_in_folder(&path);
                    } else {
                        util::open_path(&dir);
                    }
                }
                Action::Copy(text) => {
                    ctx.copy_text(text);
                    self.toasts.push(ToastKind::Info, "Link copied");
                }
            }
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Runs even while the window is hidden, so Chrome can always bring it back.
        if self.mgr.focus_requested.swap(false, Ordering::Relaxed) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.frames = self.frames.saturating_add(1);
        if self.frames == 1 {
            crate::applog::line("first frame laid out");
            ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(egui::SystemTheme::Light));
            if self.start_minimized {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
        }
        // The first frames have been drawn and shown: the window is really up.
        if self.frames < WINDOW_UP_FRAME {
            ctx.request_repaint();
        } else if self.frames == WINDOW_UP_FRAME {
            self.window_is_up(frame);
        }
        self.pump_events();
        let snaps = self.mgr.snapshots();
        if self.selected.is_some_and(|id| !snaps.iter().any(|s| s.id == id)) {
            self.selected = None;
        }
        self.shortcuts(&ctx, &snaps);

        let bare = egui::Frame::new().fill(theme::PANEL);
        egui::Panel::top("top")
            .exact_size(TOP_H)
            .resizable(false)
            .show_separator_line(false)
            .frame(bare)
            .show(ui, |ui| self.top_bar(ui, &snaps));
        egui::Panel::left("side")
            .exact_size(SIDE_W)
            .resizable(false)
            .show_separator_line(false)
            .frame(bare)
            .show(ui, |ui| self.sidebar(ui, &snaps));
        let mut actions = Vec::new();
        egui::CentralPanel::no_frame()
            .frame(egui::Frame::new().fill(theme::BG))
            .show(ui, |ui| self.content(ui, &snaps, &mut actions));
        self.run_actions(&ctx, actions, &snaps);

        // Dialogs
        if let Some(mut dialog) = self.add.take() {
            if dialogs::show_add(&ctx, &mut dialog, &self.mgr, &self.tex, &mut self.toasts) {
                self.add = Some(dialog);
            }
        }
        if let Some(mut dialog) = self.settings.take() {
            if dialogs::show_settings(&ctx, &mut dialog, &self.mgr, &self.tex, &mut self.toasts) {
                self.settings = Some(dialog);
            }
        }
        if let Some(mut dialog) = self.confirm.take() {
            if dialogs::show_confirm(&ctx, &mut dialog, &self.mgr, &self.tex) {
                self.confirm = Some(dialog);
            }
        }
        self.paint_toasts(&ctx);

        // Keep the meters moving while something is happening; otherwise stay quiet.
        if self.mgr.has_active() {
            ctx.request_repaint_after(Duration::from_millis(50));
        } else {
            ctx.request_repaint_after(Duration::from_secs(2));
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::BG.to_normalized_gamma_f32()
    }
}

/// Which graphics adapter the window ended up on, for the log.
fn graphics_description(frame: &eframe::Frame) -> String {
    if let Some(state) = frame.wgpu_render_state() {
        let info = state.adapter.get_info();
        return format!("wgpu, {:?}, {} [{:?}], driver {} {}", info.backend, info.name, info.device_type, info.driver, info.driver_info)
            .trim_end()
            .to_string();
    }
    if let Some(gl) = frame.gl() {
        use eframe::glow::HasContext as _;
        // SAFETY: the context is current while the app paints, and these are plain string queries.
        let (renderer, version) =
            unsafe { (gl.get_parameter_string(eframe::glow::RENDERER), gl.get_parameter_string(eframe::glow::VERSION)) };
        return format!("glow, OpenGL {version}, {renderer}");
    }
    "unknown renderer".to_string()
}

/// What the button on a finished download says: films and music are played, the rest is opened.
fn open_action(c: Category) -> (&'static str, &'static str) {
    match c {
        Category::Video | Category::Audio => (ph::PLAY, "Play"),
        _ => (ph::ARROW_SQUARE_OUT, "Open"),
    }
}

fn category_style(c: Category) -> (&'static str, Color32) {
    match c {
        Category::Video => (ph::FILM_STRIP, theme::PINK),
        Category::Audio => (ph::MUSIC_NOTES, theme::VIOLET),
        Category::Archive => (ph::FILE_ARCHIVE, theme::AMBER),
        Category::Document => (ph::FILE_TEXT, theme::BLUE),
        Category::Program => (ph::PACKAGE, theme::GREEN),
        Category::Image => (ph::IMAGE, theme::CYAN),
        Category::Other => (ph::FILE, theme::TEXT_DIM),
    }
}

/// A link sitting on the clipboard, if any.
fn clipboard_url() -> Option<String> {
    let text = arboard::Clipboard::new().ok()?.get_text().ok()?;
    let text = text.trim();
    util::looks_like_url(text).then(|| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::{pick_renderer, Renderer};

    #[test]
    fn renderer_choice_recovers_from_a_start_that_died() {
        use Renderer::{Glow, Wgpu};
        // Nothing known yet: wgpu first.
        assert_eq!(pick_renderer(None, None, None), (Wgpu, false));
        // The last start died while bringing up wgpu: switch and write it down.
        assert_eq!(pick_renderer(None, None, Some(Wgpu)), (Glow, true));
        // The saved choice is used as long as it works…
        assert_eq!(pick_renderer(None, Some(Glow), None), (Glow, false));
        // …a marker from the renderer we already moved away from changes nothing…
        assert_eq!(pick_renderer(None, Some(Glow), Some(Wgpu)), (Glow, false));
        // …and if the saved one dies too, go back.
        assert_eq!(pick_renderer(None, Some(Glow), Some(Glow)), (Wgpu, true));
        // An explicit DOWNDRAFT_RENDERER always wins and is never written down.
        assert_eq!(pick_renderer(Some(Glow), Some(Wgpu), Some(Glow)), (Glow, false));
    }

    #[test]
    fn renderer_names_round_trip() {
        for r in [Renderer::Wgpu, Renderer::Glow] {
            assert_eq!(Renderer::parse(r.name()), Some(r));
        }
        assert_eq!(Renderer::parse(" GLOW\n"), Some(Renderer::Glow));
        assert_eq!(Renderer::parse("directx"), None);
    }
}
