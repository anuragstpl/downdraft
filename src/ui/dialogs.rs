//! Modal dialogs: add download, settings, confirm removal.

use super::theme::{self, Textures};
use super::widgets::{self, Tone};
use super::{extension_bundle, ToastKind, Toasts};
use crate::config::{self, Settings};
use crate::engine::{AddRequest, Id as DownloadId, Manager, Snapshot, Status};
use crate::util;
use eframe::egui::{self, vec2, Align, Align2, Color32, Id, Key, Layout, Modifiers, RichText, Sense, Stroke, Ui};
use egui_phosphor::regular as ph;
use std::path::PathBuf;
use std::sync::Arc;

fn modal(id: &str) -> egui::Modal {
    egui::Modal::new(Id::unique(id))
        .backdrop_color(Color32::from_rgba_unmultiplied(0x16, 0x1D, 0x2E, 96))
        .frame(
            egui::Frame::new()
                .fill(theme::CARD)
                .stroke(Stroke::new(1.0, theme::BORDER))
                .corner_radius(18)
                .inner_margin(egui::Margin::same(26))
                .shadow(egui::Shadow { offset: [0, 20], blur: 60, spread: 0, color: Color32::from_rgba_unmultiplied(0x1E, 0x29, 0x4B, 70) }),
        )
}

fn header(ui: &mut Ui, tex: &Textures, icon: &str, title: &str, subtitle: &str) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(42.0, 42.0), Sense::hover());
        widgets::glow(ui.painter(), rect.shrink(6.0).translate(vec2(0.0, 3.0)), 14.0, theme::alpha(theme::INDIGO, 0.18), 14.0);
        widgets::gradient_rect(ui.painter(), rect, 13.0, &tex.soft, 0.0, 1.0);
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon, theme::icon_fill(21.0), theme::INK);
        ui.add_space(4.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.add_space(1.0);
            ui.label(RichText::new(title).font(theme::bold(18.0)).color(theme::TEXT));
            ui.label(RichText::new(subtitle).font(theme::regular(12.5)).color(theme::TEXT_DIM));
        });
    });
    ui.add_space(8.0);
}

fn button_row(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), add);
    });
}

// ------------------------------------------------------------------------------------------------
// Add download
// ------------------------------------------------------------------------------------------------

pub struct AddDialog {
    urls: String,
    dir: String,
    name: String,
    conns: usize,
    error: Option<String>,
    focus: bool,
}

impl AddDialog {
    pub fn new(mgr: &Manager, prefill: Option<String>) -> Self {
        let s = mgr.settings.read();
        Self {
            urls: prefill.unwrap_or_default(),
            dir: s.download_dir.display().to_string(),
            name: String::new(),
            conns: s.connections,
            error: None,
            focus: true,
        }
    }
}

/// Returns false when the dialog should close.
pub fn show_add(ctx: &egui::Context, d: &mut AddDialog, mgr: &Arc<Manager>, tex: &Textures, toasts: &mut Toasts) -> bool {
    let mut keep = true;
    let mut submit = false;
    let response = modal("add-download").show(ctx, |ui| {
        ui.set_width(560.0);
        header(ui, tex, ph::DOWNLOAD_SIMPLE, "Add download", "Paste one link, or several — one per line.");

        let edit = ui.add(
            egui::TextEdit::multiline(&mut d.urls)
                .hint_text("https://example.com/big-file.zip")
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .margin(egui::Margin::symmetric(12, 10))
                .font(theme::regular(13.5)),
        );
        if d.focus {
            d.focus = false;
            edit.request_focus();
        }
        let links: Vec<&str> = d.urls.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        let single = links.len() <= 1;

        ui.add_space(2.0);
        widgets::field_label(ui, "Save to");
        ui.horizontal(|ui| {
            let w = ui.available_width() - 126.0;
            widgets::text_field(ui, &mut d.dir, "Folder", w);
            if widgets::ghost_button(ui, Some(ph::FOLDER_OPEN), "Browse", Tone::Neutral).clicked() {
                if let Some(folder) = rfd::FileDialog::new().set_directory(&d.dir).pick_folder() {
                    d.dir = folder.display().to_string();
                }
            }
        });

        ui.add_space(2.0);
        ui.columns(2, |cols| {
            cols[0].add_enabled_ui(single, |ui| {
                widgets::field_label(ui, "File name");
                let w = ui.available_width() - 4.0;
                widgets::text_field(ui, &mut d.name, if single { "Use the server's name" } else { "Only for a single link" }, w);
            });
            let ui = &mut cols[1];
            widgets::field_label(ui, "Connections");
            ui.add_space(3.0);
            ui.add(egui::Slider::new(&mut d.conns, 1..=config::MAX_CONNECTIONS));
        });
        widgets::hint(
            ui,
            "More connections help most when a server limits the speed of each one. 8 is a good default; go to 16–32 for large files.",
        );

        if let Some(error) = &d.error {
            widgets::error_line(ui, error);
        }

        button_row(ui, |ui| {
            let label = if links.len() > 1 { format!("Start {} downloads", links.len()) } else { "Start download".to_string() };
            if widgets::primary_button(ui, tex, Some(ph::LIGHTNING), &label).clicked() {
                submit = true;
            }
            if widgets::ghost_button(ui, None, "Cancel", Tone::Neutral).clicked() {
                keep = false;
            }
            ui.label(RichText::new("Ctrl+Enter").font(theme::regular(11.5)).color(theme::TEXT_FAINT));
        });
    });
    if response.should_close() {
        keep = false;
    }
    if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter)) {
        submit = true;
    }

    if submit {
        let links: Vec<String> = d.urls.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect();
        let bad = links.iter().find(|l| !util::looks_like_url(l));
        let dir = PathBuf::from(d.dir.trim());
        if links.is_empty() {
            d.error = Some("Paste a link first.".into());
        } else if let Some(bad) = bad {
            let short: String = bad.chars().take(60).collect();
            d.error = Some(format!("Not an http(s) link: {short}"));
        } else if d.dir.trim().is_empty() {
            d.error = Some("Choose a folder to save to.".into());
        } else if let Err(e) = std::fs::create_dir_all(&dir) {
            d.error = Some(format!("Cannot use that folder: {e}"));
        } else {
            let count = links.len();
            for url in links {
                mgr.add(AddRequest {
                    url,
                    file_name: if count == 1 { Some(d.name.trim().to_string()).filter(|n| !n.is_empty()) } else { None },
                    dir: Some(dir.clone()),
                    connections: Some(d.conns),
                    ..Default::default()
                });
            }
            if count > 1 {
                toasts.push(ToastKind::Info, format!("{count} downloads added"));
            }
            keep = false;
        }
    }
    keep
}

// ------------------------------------------------------------------------------------------------
// Confirm removal
// ------------------------------------------------------------------------------------------------

pub struct ConfirmRemove {
    id: DownloadId,
    name: String,
    completed: bool,
    delete_file: bool,
}

impl ConfirmRemove {
    pub fn new(s: &Snapshot) -> Self {
        Self { id: s.id, name: s.file_name.clone(), completed: s.status == Status::Completed, delete_file: false }
    }
}

pub fn show_confirm(ctx: &egui::Context, d: &mut ConfirmRemove, mgr: &Arc<Manager>, tex: &Textures) -> bool {
    let mut keep = true;
    let mut confirm = false;
    let response = modal("confirm-remove").show(ctx, |ui| {
        ui.set_width(440.0);
        let (title, body) = if d.completed {
            ("Remove from the list?", "The download disappears from Slipstream. The file itself stays unless you tick the box.")
        } else {
            ("Cancel this download?", "The part that was already downloaded will be deleted.")
        };
        header(ui, tex, ph::TRASH, title, &d.name);
        ui.label(RichText::new(body).font(theme::regular(13.0)).color(theme::TEXT_DIM));
        if d.completed {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                widgets::toggle(ui, &mut d.delete_file, tex);
                ui.label(RichText::new("Also delete the file from disk").font(theme::regular(13.0)).color(theme::TEXT));
            });
        }
        button_row(ui, |ui| {
            let label = if d.completed && !d.delete_file { "Remove" } else { "Delete" };
            if widgets::ghost_button(ui, Some(ph::TRASH), label, Tone::Danger).clicked() {
                confirm = true;
            }
            if widgets::ghost_button(ui, None, "Keep it", Tone::Neutral).clicked() {
                keep = false;
            }
        });
    });
    if response.should_close() {
        keep = false;
    }
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
        confirm = true;
    }
    if confirm {
        mgr.remove(d.id, d.delete_file);
        keep = false;
    }
    keep
}

// ------------------------------------------------------------------------------------------------
// Settings
// ------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
pub enum SettingsTab {
    Downloads,
    Browser,
    About,
}

pub struct SettingsDialog {
    tab: SettingsTab,
    draft: Settings,
    dir: String,
    limit: String,
    port: String,
    ids: String,
    autostart: bool,
    autostart_was: bool,
    /// Result of "Set up the Chrome extension".
    setup: Option<Result<PathBuf, String>>,
    error: Option<String>,
}

impl SettingsDialog {
    pub fn new(mgr: &Manager, tab: SettingsTab) -> Self {
        let draft = mgr.settings.read().clone();
        let autostart = config::autostart_enabled();
        Self {
            tab,
            dir: draft.download_dir.display().to_string(),
            limit: draft.speed_limit_kbps.to_string(),
            port: draft.bridge_port.to_string(),
            ids: draft.allowed_extension_ids.join("\n"),
            draft,
            autostart,
            autostart_was: autostart,
            setup: None,
            error: None,
        }
    }
}

fn setting(ui: &mut Ui, title: &str, description: &str, control: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_max_width(330.0);
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.label(RichText::new(title).font(theme::medium(13.5)).color(theme::TEXT));
            if !description.is_empty() {
                ui.label(RichText::new(description).font(theme::regular(12.0)).color(theme::TEXT_FAINT));
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), control);
    });
    ui.add_space(4.0);
}

fn tab_bar(ui: &mut Ui, tex: &Textures, current: &mut SettingsTab) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (tab, label, icon) in [
            (SettingsTab::Downloads, "Downloads", ph::DOWNLOAD_SIMPLE),
            (SettingsTab::Browser, "Browser", ph::PUZZLE_PIECE),
            (SettingsTab::About, "About", ph::INFO),
        ] {
            let selected = *current == tab;
            let galley = ui.painter().layout_no_wrap(label.to_owned(), theme::medium(13.5), Color32::WHITE);
            let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 52.0, 36.0), Sense::click());
            let painter = ui.painter();
            if selected {
                painter.rect_filled(rect, 10, theme::CARD_ACTIVE);
                let line = egui::Rect::from_min_max(
                    egui::pos2(rect.left() + 14.0, rect.bottom() - 3.0),
                    egui::pos2(rect.right() - 14.0, rect.bottom() - 1.0),
                );
                widgets::gradient_rect(painter, line, 1.0, &tex.accent, 0.0, 1.0);
            } else if resp.hovered() {
                painter.rect_filled(rect, 10, theme::CARD_HOVER);
            }
            let color = if selected { theme::TEXT } else { theme::TEXT_DIM };
            painter.text(egui::pos2(rect.left() + 22.0, rect.center().y), Align2::CENTER_CENTER, icon, theme::icon(16.0), color);
            painter.galley_with_override_text_color(
                egui::pos2(rect.left() + 36.0, rect.center().y - galley.size().y / 2.0),
                galley,
                color,
            );
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                *current = tab;
            }
        }
    });
    let y = ui.cursor().top() - 4.0;
    ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, theme::BORDER));
    ui.add_space(8.0);
}

fn digits_only(s: &mut String, max_len: usize) {
    s.retain(|c| c.is_ascii_digit());
    s.truncate(max_len);
}

pub fn show_settings(
    ctx: &egui::Context,
    d: &mut SettingsDialog,
    mgr: &Arc<Manager>,
    tex: &Textures,
    toasts: &mut Toasts,
) -> bool {
    let mut keep = true;
    let mut save = false;
    let response = modal("settings").show(ctx, |ui| {
        ui.set_width(620.0);
        header(ui, tex, ph::GEAR_SIX, "Settings", "Saved on this computer only.");
        tab_bar(ui, tex, &mut d.tab);

        ui.allocate_ui(vec2(ui.available_width(), 372.0), |ui| {
            ui.set_min_height(372.0);
            match d.tab {
                SettingsTab::Downloads => downloads_tab(ui, d, tex),
                SettingsTab::Browser => browser_tab(ui, d, mgr, tex),
                SettingsTab::About => about_tab(ui, tex),
            }
        });

        if let Some(error) = &d.error {
            widgets::error_line(ui, error);
        }
        button_row(ui, |ui| {
            if widgets::primary_button(ui, tex, Some(ph::CHECK), "Save").clicked() {
                save = true;
            }
            if widgets::ghost_button(ui, None, "Cancel", Tone::Neutral).clicked() {
                keep = false;
            }
        });
    });
    if response.should_close() {
        keep = false;
    }

    if save {
        let port: u32 = d.port.parse().unwrap_or(0);
        let dir = PathBuf::from(d.dir.trim());
        if d.dir.trim().is_empty() {
            d.error = Some("Choose a download folder.".into());
            d.tab = SettingsTab::Downloads;
        } else if let Err(e) = std::fs::create_dir_all(&dir) {
            d.error = Some(format!("Cannot use that folder: {e}"));
            d.tab = SettingsTab::Downloads;
        } else if !(1024..=65535).contains(&port) {
            d.error = Some("The port must be between 1024 and 65535.".into());
            d.tab = SettingsTab::Browser;
        } else {
            let mut next = d.draft.clone();
            next.download_dir = dir;
            next.speed_limit_kbps = d.limit.parse().unwrap_or(0);
            next.bridge_port = port as u16;
            next.allowed_extension_ids = d.ids.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
            let next = next.sanitized();
            let port_changed = next.bridge_port != mgr.settings.read().bridge_port;
            *mgr.settings.write() = next.clone();
            mgr.settings_changed();
            if let Err(e) = config::save(&next) {
                toasts.push(ToastKind::Bad, format!("Could not save settings: {e}"));
            } else if port_changed {
                toasts.push(ToastKind::Info, "Restart Slipstream to use the new port");
            } else {
                toasts.push(ToastKind::Good, "Settings saved");
            }
            if d.autostart != d.autostart_was && !config::set_autostart(d.autostart) {
                toasts.push(ToastKind::Bad, "Could not change the start-up setting");
            }
            keep = false;
        }
    }
    keep
}

fn downloads_tab(ui: &mut Ui, d: &mut SettingsDialog, tex: &Textures) {
    widgets::field_label(ui, "Download folder");
    ui.horizontal(|ui| {
        let w = ui.available_width() - 126.0;
        widgets::text_field(ui, &mut d.dir, "Folder", w);
        if widgets::ghost_button(ui, Some(ph::FOLDER_OPEN), "Browse", Tone::Neutral).clicked() {
            if let Some(folder) = rfd::FileDialog::new().set_directory(&d.dir).pick_folder() {
                d.dir = folder.display().to_string();
            }
        }
    });
    ui.add_space(6.0);

    setting(ui, "Connections per download", "How many pieces of a file are fetched at the same time.", |ui| {
        ui.add(egui::Slider::new(&mut d.draft.connections, 1..=config::MAX_CONNECTIONS));
    });
    setting(ui, "Downloads at the same time", "The rest wait in the queue and start by themselves.", |ui| {
        ui.add(egui::Slider::new(&mut d.draft.max_concurrent, 1..=config::MAX_CONCURRENT));
    });
    setting(ui, "Speed limit", "In KB/s for all downloads together. 0 means no limit.", |ui| {
        ui.label(RichText::new("KB/s").font(theme::regular(12.5)).color(theme::TEXT_DIM));
        widgets::text_field(ui, &mut d.limit, "0", 90.0);
        digits_only(&mut d.limit, 8);
    });
    setting(ui, "Continue unfinished downloads on launch", "Pick up where things stopped when the app opens.", |ui| {
        widgets::toggle(ui, &mut d.draft.resume_on_launch, tex);
    });
    if config::AUTOSTART_SUPPORTED {
        setting(ui, "Start with Windows", "Keeps Slipstream ready so Chrome can always hand downloads over.", |ui| {
            widgets::toggle(ui, &mut d.autostart, tex);
        });
    }
}

fn browser_tab(ui: &mut Ui, d: &mut SettingsDialog, mgr: &Arc<Manager>, tex: &Textures) {
    let bridge = mgr.bridge.lock().clone();
    let (color, line) = if let Some(error) = &bridge.error {
        (theme::ROSE, format!("Browser link is off. {error}"))
    } else if bridge.last_seen.is_some_and(|seen| seen.elapsed() < std::time::Duration::from_secs(150)) {
        (theme::GREEN, format!("Chrome is connected on port {}.", bridge.port))
    } else if bridge.last_seen.is_some() {
        (theme::SLATE, format!("Listening on port {} — Chrome is closed right now.", bridge.port))
    } else {
        (theme::AMBER, format!("Listening on port {} — the extension has not said hello yet.", bridge.port))
    };
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(12.0, 18.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 4.5, color);
        ui.label(RichText::new(line).font(theme::medium(13.0)).color(theme::TEXT));
    });

    // One-click extension setup
    egui::Frame::new()
        .fill(theme::SUBTLE)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(12)
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            match &d.setup {
                None => {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.set_max_width(360.0);
                            ui.spacing_mut().item_spacing.y = 3.0;
                            ui.label(RichText::new("Chrome extension").font(theme::semibold(13.5)).color(theme::TEXT));
                            ui.label(
                                RichText::new("Catches downloads in Chrome, Edge and Brave and sends them here. Takes a minute to add.")
                                    .font(theme::regular(12.0))
                                    .color(theme::TEXT_DIM),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if widgets::primary_button(ui, tex, Some(ph::PUZZLE_PIECE), "Set up").clicked() {
                                d.setup = Some(match extension_bundle::export() {
                                    Ok(dir) => {
                                        util::open_path(&dir);
                                        ui.ctx().copy_text("chrome://extensions".to_owned());
                                        Ok(dir)
                                    }
                                    Err(e) => Err(e.to_string()),
                                });
                            }
                        });
                    });
                }
                Some(Ok(dir)) => {
                    ui.spacing_mut().item_spacing.y = 5.0;
                    ui.label(RichText::new("Three steps in Chrome").font(theme::semibold(13.5)).color(theme::TEXT));
                    let step = |ui: &mut Ui, n: &str, text: &str| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(n).font(theme::bold(12.5)).color(theme::BLUE));
                            ui.label(RichText::new(text).font(theme::regular(12.5)).color(theme::TEXT_DIM));
                        });
                    };
                    step(ui, "1", "Open a tab, paste chrome://extensions (already copied) and press Enter.");
                    step(ui, "2", "Switch on Developer mode in the top-right corner.");
                    step(ui, "3", "Click Load unpacked and pick the folder that just opened:");
                    ui.label(RichText::new(dir.display().to_string()).font(theme::regular(12.0)).color(theme::TEXT));
                }
                Some(Err(error)) => {
                    ui.label(
                        RichText::new(format!("Could not write the extension files: {error}"))
                            .font(theme::regular(12.5))
                            .color(theme::ROSE),
                    );
                }
            }
        });
    ui.add_space(4.0);

    setting(ui, "Show the window when Chrome sends a download", "", |ui| {
        widgets::toggle(ui, &mut d.draft.focus_on_capture, tex);
    });
    setting(ui, "Port", "Must match the port in the extension's popup. Needs a restart.", |ui| {
        widgets::text_field(ui, &mut d.port, "47615", 90.0);
        digits_only(&mut d.port, 5);
    });
    setting(
        ui,
        "Trusted extension IDs",
        "Only these extensions may hand over downloads. One per line. The bundled extension is already listed.",
        |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut d.ids)
                    .desired_rows(2)
                    .desired_width(250.0)
                    .margin(egui::Margin::symmetric(10, 8))
                    .font(egui::FontId::monospace(11.5)),
            );
        },
    );
}

fn about_tab(ui: &mut Ui, tex: &Textures) {
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(72.0, 72.0), Sense::hover());
        ui.painter().image(tex.logo.id(), rect, widgets::UV_FULL, Color32::WHITE);
        ui.add_space(8.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.add_space(8.0);
            ui.label(RichText::new(config::APP_NAME).font(theme::bold(22.0)).color(theme::TEXT));
            ui.label(
                RichText::new(format!("Version {}  ·  bundled extension {}", config::APP_VERSION, config::BUNDLED_EXTENSION_ID.trim()))
                    .font(theme::regular(12.0))
                    .color(theme::TEXT_DIM),
            );
        });
    });
    ui.add_space(10.0);
    for line in [
        "Splits every file into parts and downloads them over many connections at once.",
        "Connections that finish early take over half of the slowest remaining part, so none sits idle.",
        "Parts are written straight into the final file — no merge step at the end.",
        "Pause, quit or lose your connection: downloads continue from where they stopped.",
    ] {
        ui.horizontal(|ui| {
            ui.label(RichText::new(ph::LIGHTNING).font(theme::icon_fill(13.0)).color(theme::BLUE));
            ui.label(RichText::new(line).font(theme::regular(13.0)).color(theme::TEXT_DIM));
        });
    }
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if widgets::ghost_button(ui, Some(ph::FOLDER_OPEN), "Open data folder", Tone::Neutral).clicked() {
            let dir = config::data_dir();
            let _ = std::fs::create_dir_all(&dir);
            util::open_path(&dir);
        }
    });
    widgets::hint(ui, "Settings and the download list are kept there. Built with Rust and egui. Inter typeface under the SIL Open Font License.");
}
