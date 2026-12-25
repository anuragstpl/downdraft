//! Hand-painted building blocks: gradient bars, buttons, toggles, sparklines.

use super::theme::{self, Textures};
use eframe::egui::{
    self, epaint, pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, FontId, Galley, Id, Painter, Pos2, Rect,
    Response, Sense, Shape, Stroke, StrokeKind, TextureHandle, Ui,
};
use std::sync::Arc;

pub const UV_FULL: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));

fn radius(r: f32) -> CornerRadius {
    CornerRadius::same(r.round().clamp(0.0, 255.0) as u8)
}

/// One line of text, cut off with an ellipsis when it does not fit.
pub fn elided(painter: &Painter, text: &str, font: FontId, color: Color32, max_width: f32) -> Arc<Galley> {
    let mut job = epaint::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = epaint::text::TextWrapping {
        max_width: max_width.max(8.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    painter.layout_job(job)
}

/// One line made of differently coloured parts.
pub fn rich_line(painter: &Painter, parts: &[(&str, Color32, FontId)], max_width: f32) -> Arc<Galley> {
    let mut job = epaint::text::LayoutJob::default();
    for (text, color, font) in parts {
        job.append(text, 0.0, epaint::text::TextFormat { font_id: font.clone(), color: *color, ..Default::default() });
    }
    job.break_on_newline = false;
    job.wrap = epaint::text::TextWrapping {
        max_width: max_width.max(8.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    painter.layout_job(job)
}

/// Rounded rectangle filled with the `u0..u1` slice of a horizontal gradient texture.
pub fn gradient_rect(painter: &Painter, rect: Rect, r: f32, tex: &TextureHandle, u0: f32, u1: f32) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let uv = Rect::from_min_max(pos2(u0, 0.0), pos2(u1, 1.0));
    painter.add(epaint::RectShape::filled(rect, radius(r), Color32::WHITE).with_texture(tex.id(), uv));
}

/// Soft coloured halo behind something.
pub fn glow(painter: &Painter, rect: Rect, r: f32, color: Color32, blur: f32) {
    painter.add(epaint::RectShape::filled(rect, radius(r), color).with_blur_width(blur));
}

pub fn card(painter: &Painter, rect: Rect, r: f32, fill: Color32, border: Color32) {
    painter.rect(rect, radius(r), fill, Stroke::new(1.0, border), StrokeKind::Inside);
}

/// A card that floats slightly above the page.
pub fn raised_card(painter: &Painter, rect: Rect, r: f32, fill: Color32, border: Color32, lift: f32) {
    glow(
        painter,
        rect.translate(vec2(0.0, 2.0 + 2.0 * lift)).shrink2(vec2(6.0, 2.0)),
        r,
        Color32::from_rgba_unmultiplied(0x1E, 0x29, 0x4B, (10.0 + 12.0 * lift) as u8),
        12.0 + 8.0 * lift,
    );
    card(painter, rect, r, fill, border);
}

/// Square icon button painted at a fixed place.
pub fn icon_button(ui: &Ui, rect: Rect, id: Id, icon: &str, tip: &str, tint: Color32) -> Response {
    let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let t = ui.ctx().animate_bool_with_time(id.with("hover"), resp.hovered(), 0.1);
    let painter = ui.painter();
    if t > 0.0 {
        painter.rect_filled(rect, radius(9.0), theme::alpha(theme::TEXT, 0.06 * t));
    }
    let color = if resp.is_pointer_button_down_on() {
        theme::TEXT
    } else {
        theme::mix(theme::TEXT_DIM, tint, t)
    };
    painter.text(rect.center(), Align2::CENTER_CENTER, icon, theme::icon(rect.height() * 0.56), color);
    if tip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tip)
    }
}

fn button_size(painter: &Painter, icon: Option<&str>, text: &str, font: &FontId) -> (Arc<Galley>, f32) {
    let galley = painter.layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE);
    let icon_w = if icon.is_some() { 24.0 } else { 0.0 };
    let width = galley.size().x + icon_w + 30.0;
    (galley, width)
}

fn paint_button_content(painter: &Painter, rect: Rect, icon: Option<&str>, galley: Arc<Galley>, color: Color32) {
    let icon_w = if icon.is_some() { 24.0 } else { 0.0 };
    let content_w = galley.size().x + icon_w;
    let mut x = rect.center().x - content_w / 2.0;
    if let Some(icon) = icon {
        painter.text(pos2(x + 8.0, rect.center().y), Align2::CENTER_CENTER, icon, theme::icon(17.0), color);
        x += icon_w;
    }
    painter.galley_with_override_text_color(pos2(x, rect.center().y - galley.size().y / 2.0), galley, color);
}

/// The pastel call-to-action button, painted at a fixed place.
pub fn primary_button_at(ui: &Ui, rect: Rect, id: Id, tex: &Textures, icon: Option<&str>, text: &str) -> Response {
    let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let t = ui.ctx().animate_bool_with_time(id.with("hover"), resp.hovered(), 0.12);
    let painter = ui.painter();
    let pressed = resp.is_pointer_button_down_on();
    let body = if pressed { rect.shrink(1.0) } else { rect };
    glow(
        painter,
        body.translate(vec2(0.0, 4.0)).shrink2(vec2(10.0, 3.0)),
        12.0,
        theme::alpha(theme::INDIGO, 0.10 + 0.12 * t),
        16.0,
    );
    gradient_rect(painter, body, 10.0, &tex.soft, 0.0, 1.0);
    painter.rect(
        body,
        radius(10.0),
        theme::alpha(theme::INDIGO, 0.05 * t),
        Stroke::new(1.0, theme::alpha(theme::INDIGO, 0.22 + 0.18 * t)),
        StrokeKind::Inside,
    );
    let galley = painter.layout_no_wrap(text.to_owned(), theme::semibold(14.0), theme::INK);
    paint_button_content(painter, body, icon, galley, theme::INK);
    resp
}

/// Pastel button that takes its place in the normal layout.
pub fn primary_button(ui: &mut Ui, tex: &Textures, icon: Option<&str>, text: &str) -> Response {
    let (_, width) = button_size(ui.painter(), icon, text, &theme::semibold(14.0));
    let (rect, _) = ui.allocate_exact_size(vec2(width.max(96.0), 38.0), Sense::hover());
    let id = ui.scope_id().with(("primary", text));
    primary_button_at(ui, rect, id, tex, icon, text)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Neutral,
    Danger,
}

/// Quiet outlined button in the normal layout.
pub fn ghost_button(ui: &mut Ui, icon: Option<&str>, text: &str, tone: Tone) -> Response {
    let font = theme::medium(13.5);
    let (galley, width) = button_size(ui.painter(), icon, text, &font);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 38.0), Sense::hover());
    let id = ui.scope_id().with(("ghost", text));
    ghost_button_at(ui, rect, id, icon, galley, tone)
}

pub fn ghost_button_sized(ui: &Ui, rect: Rect, id: Id, icon: Option<&str>, text: &str, tone: Tone) -> Response {
    let galley = ui.painter().layout_no_wrap(text.to_owned(), theme::medium(13.0), Color32::WHITE);
    ghost_button_at(ui, rect, id, icon, galley, tone)
}

fn ghost_button_at(ui: &Ui, rect: Rect, id: Id, icon: Option<&str>, galley: Arc<Galley>, tone: Tone) -> Response {
    let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let t = ui.ctx().animate_bool_with_time(id.with("hover"), resp.hovered(), 0.1);
    let painter = ui.painter();
    let (fill, border, text_color) = match tone {
        Tone::Neutral => (
            theme::mix(theme::CARD, theme::CARD_HOVER, t),
            theme::mix(theme::BORDER_STRONG, theme::TEXT_FAINT, 0.5 * t),
            theme::mix(theme::TEXT_DIM, theme::TEXT, 0.4 + 0.6 * t),
        ),
        Tone::Danger => (
            theme::mix(Color32::WHITE, theme::ROSE, 0.06 + 0.06 * t),
            theme::mix(Color32::WHITE, theme::ROSE, 0.35 + 0.2 * t),
            theme::ROSE,
        ),
    };
    painter.rect(rect, radius(10.0), fill, Stroke::new(1.0, border), StrokeKind::Inside);
    paint_button_content(painter, rect, icon, galley, text_color);
    resp
}

/// iOS-style switch.
pub fn toggle(ui: &mut Ui, on: &mut bool, tex: &Textures) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(42.0, 24.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.14);
    let painter = ui.painter();
    painter.rect_filled(rect, radius(12.0), Color32::from_rgb(0xC9, 0xD1, 0xDF));
    if t > 0.0 {
        let mut p = painter.clone();
        p.set_opacity(t);
        gradient_rect(&p, rect, 12.0, &tex.accent, 0.0, 1.0);
    }
    let x = egui::lerp(rect.left() + 12.0..=rect.right() - 12.0, t);
    painter.circle_filled(pos2(x, rect.center().y + 1.0), 9.5, theme::alpha(theme::TEXT, 0.12));
    painter.circle_filled(pos2(x, rect.center().y), 9.0, Color32::WHITE);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Small rounded label, e.g. "Paused".
pub fn chip(painter: &Painter, right_center: Pos2, text: &str, color: Color32) -> Rect {
    let galley = painter.layout_no_wrap(text.to_owned(), theme::medium(11.5), color);
    let size = galley.size() + vec2(16.0, 8.0);
    let rect = Rect::from_min_size(pos2(right_center.x - size.x, right_center.y - size.y / 2.0), size);
    painter.rect_filled(rect, radius(size.y / 2.0), theme::alpha(color, 0.11));
    painter.galley(rect.min + vec2(8.0, 4.0), galley, color);
    rect
}

/// Line chart with a fading fill underneath.
pub fn sparkline(painter: &Painter, rect: Rect, data: &[f32], color: Color32, floor: f32) {
    if data.len() < 2 || rect.width() < 4.0 {
        return;
    }
    let max = data.iter().copied().fold(floor.max(1.0), f32::max) * 1.12;
    let step = rect.width() / (data.len() - 1) as f32;
    let points: Vec<Pos2> = data
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let y = rect.bottom() - (v / max).clamp(0.0, 1.0) * (rect.height() - 2.0) - 1.0;
            pos2(rect.left() + i as f32 * step, y)
        })
        .collect();

    let mut mesh = epaint::Mesh::default();
    let top = theme::alpha(color, 0.22);
    let bottom = theme::alpha(color, 0.0);
    for (i, p) in points.iter().enumerate() {
        mesh.colored_vertex(*p, top);
        mesh.colored_vertex(pos2(p.x, rect.bottom()), bottom);
        if i > 0 {
            let b = (i * 2) as u32;
            mesh.add_triangle(b - 2, b - 1, b);
            mesh.add_triangle(b - 1, b, b + 1);
        }
    }
    painter.add(Shape::mesh(mesh));
    painter.add(Shape::line(points, Stroke::new(1.6, color)));
}

/// Single-line text box in the app's style.
pub fn text_field(ui: &mut Ui, value: &mut String, hint: &str, width: f32) -> Response {
    ui.add(
        egui::TextEdit::singleline(value)
            .hint_text(hint)
            .desired_width(width)
            .margin(egui::Margin::symmetric(10, 8))
            .font(theme::regular(13.5)),
    )
}

pub fn field_label(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).font(theme::medium(12.5)).color(theme::TEXT_DIM));
}

pub fn hint(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).font(theme::regular(12.0)).color(theme::TEXT_FAINT));
}

/// One row of a right-click menu: icon, then label.
pub fn menu_item(ui: &mut Ui, icon: &str, text: &str, tint: Color32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(204.0, 30.0), Sense::click());
    let painter = ui.painter();
    if resp.hovered() {
        painter.rect_filled(rect, radius(7.0), theme::alpha(theme::INDIGO, 0.08));
    }
    painter.text(pos2(rect.left() + 16.0, rect.center().y), Align2::CENTER_CENTER, icon, theme::icon(16.0), tint);
    painter.text(pos2(rect.left() + 34.0, rect.center().y), Align2::LEFT_CENTER, text, theme::regular(13.5), theme::TEXT);
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// Red line with a warning icon, for form errors.
pub fn error_line(ui: &mut Ui, text: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(egui::RichText::new(egui_phosphor::regular::WARNING_CIRCLE).font(theme::icon(15.0)).color(theme::ROSE));
        ui.label(egui::RichText::new(text).font(theme::medium(12.5)).color(theme::ROSE));
    });
}

/// Search box with a magnifier painted inside it.
pub fn search_field(ui: &mut Ui, rect: Rect, value: &mut String, hint: &str) -> Response {
    let resp = ui.put(
        rect,
        egui::TextEdit::singleline(value)
            .hint_text(hint)
            .margin(egui::Margin { left: 36, right: 12, top: 9, bottom: 9 })
            .font(theme::regular(13.5)),
    );
    ui.painter().text(
        pos2(rect.left() + 19.0, rect.center().y),
        Align2::CENTER_CENTER,
        egui_phosphor::regular::MAGNIFYING_GLASS,
        theme::icon(16.0),
        if resp.has_focus() { theme::TEXT } else { theme::TEXT_FAINT },
    );
    resp
}
