//! Colours, fonts and the egui style for the app.

use eframe::egui::{
    self, Color32, ColorImage, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextureHandle,
    TextureOptions,
};
use std::sync::Arc;

// ---- surfaces --------------------------------------------------------------------------------
pub const BG: Color32 = Color32::from_rgb(0xF6, 0xF7, 0xFB);
pub const PANEL: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
pub const CARD: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
pub const CARD_HOVER: Color32 = Color32::from_rgb(0xF4, 0xF6, 0xFB);
pub const CARD_ACTIVE: Color32 = Color32::from_rgb(0xEC, 0xF0, 0xFF);
pub const FIELD: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
pub const SUBTLE: Color32 = Color32::from_rgb(0xF4, 0xF6, 0xFA);
pub const BORDER: Color32 = Color32::from_rgb(0xE5, 0xE9, 0xF1);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(0xD0, 0xD7, 0xE4);
pub const TRACK: Color32 = Color32::from_rgb(0xE6, 0xEA, 0xF2);

// ---- text ------------------------------------------------------------------------------------
pub const TEXT: Color32 = Color32::from_rgb(0x16, 0x1D, 0x2E);
pub const TEXT_DIM: Color32 = Color32::from_rgb(0x5A, 0x64, 0x78);
pub const TEXT_FAINT: Color32 = Color32::from_rgb(0x97, 0xA0, 0xB2);
/// Text and icons that sit on a pastel button.
pub const INK: Color32 = Color32::from_rgb(0x2F, 0x3A, 0x9E);

// ---- accents (deep enough to read on white) --------------------------------------------------
pub const CYAN: Color32 = Color32::from_rgb(0x08, 0x91, 0xB2);
pub const BLUE: Color32 = Color32::from_rgb(0x25, 0x63, 0xEB);
pub const INDIGO: Color32 = Color32::from_rgb(0x4F, 0x46, 0xE5);
pub const VIOLET: Color32 = Color32::from_rgb(0x7C, 0x3A, 0xED);
pub const GREEN: Color32 = Color32::from_rgb(0x05, 0x96, 0x69);
pub const AMBER: Color32 = Color32::from_rgb(0xD9, 0x77, 0x06);
pub const ROSE: Color32 = Color32::from_rgb(0xE1, 0x1D, 0x48);
pub const PINK: Color32 = Color32::from_rgb(0xDB, 0x27, 0x77);
pub const SLATE: Color32 = Color32::from_rgb(0x64, 0x74, 0x8B);

// ---- gradients -------------------------------------------------------------------------------
/// Progress bars, switches, the selection marker.
const VIVID: [Color32; 3] =
    [Color32::from_rgb(0x38, 0xBD, 0xF8), Color32::from_rgb(0x60, 0x8C, 0xF8), Color32::from_rgb(0xA7, 0x8B, 0xFA)];
/// Buttons and icon tiles.
const PASTEL: [Color32; 3] =
    [Color32::from_rgb(0xD6, 0xF1, 0xFB), Color32::from_rgb(0xDD, 0xE5, 0xFF), Color32::from_rgb(0xEA, 0xDE, 0xFF)];

/// Soft tint a download row takes on from its state: (resting, hovered).
pub fn tint(color: Color32) -> (Color32, Color32) {
    (mix(Color32::WHITE, color, 0.045), mix(Color32::WHITE, color, 0.09))
}

pub fn alpha(c: Color32, a: f32) -> Color32 {
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(r, g, b, (a.clamp(0.0, 1.0) * 255.0) as u8)
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

// ---- fonts -----------------------------------------------------------------------------------
const F_MEDIUM: &str = "inter-medium";
const F_SEMIBOLD: &str = "inter-semibold";
const F_BOLD: &str = "inter-bold";
const F_ICON: &str = "icons";
const F_ICON_FILL: &str = "phosphor-fill";

pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(F_MEDIUM.into()))
}
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(F_SEMIBOLD.into()))
}
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(F_BOLD.into()))
}
/// Outline icons. They get their own family with the icon font *first*: Inter keeps a few
/// alternate letter shapes in the same private-use code points and would otherwise win.
pub fn icon(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(F_ICON.into()))
}
/// Filled icons.
pub fn icon_fill(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(F_ICON_FILL.into()))
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let mut add = |name: &str, bytes: &'static [u8]| {
        fonts.font_data.insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    };
    add("inter-regular", include_bytes!("../../assets/fonts/Inter-Regular.ttf"));
    add(F_MEDIUM, include_bytes!("../../assets/fonts/Inter-Medium.ttf"));
    add(F_SEMIBOLD, include_bytes!("../../assets/fonts/Inter-SemiBold.ttf"));
    add(F_BOLD, include_bytes!("../../assets/fonts/Inter-Bold.ttf"));

    // Inter first, then egui's built-in fonts as fallback for symbols and emoji.
    fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "inter-regular".to_owned());
    // Outline icons become a fallback of every text font.
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);

    let fallbacks: Vec<String> = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|n| n != "inter-regular")
        .collect();
    for weight in [F_MEDIUM, F_SEMIBOLD, F_BOLD] {
        let mut chain = vec![weight.to_owned()];
        chain.extend(fallbacks.iter().cloned());
        fonts.families.insert(FontFamily::Name(weight.into()), chain);
    }

    let mut icon_chain = vec!["phosphor".to_owned(), "inter-regular".to_owned()];
    icon_chain.extend(fallbacks.iter().filter(|n| n.as_str() != "phosphor").cloned());
    fonts.families.insert(FontFamily::Name(F_ICON.into()), icon_chain);

    // Filled icons live in their own family so they can be picked explicitly.
    fonts.font_data.insert(
        F_ICON_FILL.to_owned(),
        Arc::new(FontData::from_static(egui_phosphor::Variant::Fill.font_bytes()).tweak(egui::FontTweak {
            y_offset_factor: 0.1,
            ..Default::default()
        })),
    );
    let mut fill_chain = vec![F_ICON_FILL.to_owned(), "inter-regular".to_owned()];
    fill_chain.extend(fallbacks.iter().filter(|n| n.as_str() != "phosphor").cloned());
    fonts.families.insert(FontFamily::Name(F_ICON_FILL.into()), fill_chain);

    ctx.set_fonts(fonts);
}

// ---- textures --------------------------------------------------------------------------------

/// Horizontal gradients (vivid for bars, pastel for buttons) and the logo.
pub struct Textures {
    pub accent: TextureHandle,
    pub soft: TextureHandle,
    pub logo: TextureHandle,
}

fn gradient(ctx: &egui::Context, name: &str, stops: &[Color32]) -> TextureHandle {
    const W: usize = 256;
    let pixels: Vec<Color32> = (0..W)
        .map(|x| {
            let t = x as f32 / (W - 1) as f32 * (stops.len() - 1) as f32;
            let i = (t.floor() as usize).min(stops.len() - 2);
            mix(stops[i], stops[i + 1], t - i as f32)
        })
        .collect();
    ctx.load_texture(name, ColorImage::new([W, 1], pixels), TextureOptions::LINEAR)
}

pub const ICON_PNG: &[u8] = include_bytes!("../../assets/icon.png");

pub fn install(ctx: &egui::Context) -> Textures {
    install_fonts(ctx);

    ctx.set_theme(egui::Theme::Light);
    ctx.all_styles_mut(|style| {
        let v = &mut style.visuals;
        *v = egui::Visuals::light();
        v.panel_fill = BG;
        v.window_fill = CARD;
        v.window_stroke = Stroke::new(1.0, BORDER);
        v.window_corner_radius = CornerRadius::same(16);
        v.menu_corner_radius = CornerRadius::same(12);
        v.extreme_bg_color = FIELD;
        v.text_edit_bg_color = Some(FIELD);
        v.faint_bg_color = SUBTLE;
        v.override_text_color = Some(TEXT);
        v.hyperlink_color = BLUE;
        v.selection.bg_fill = Color32::from_rgb(0xC7, 0xD2, 0xFE);
        v.selection.stroke = Stroke::new(1.0, INDIGO);
        v.slider_trailing_fill = true;
        let shade = Color32::from_rgba_unmultiplied(0x1E, 0x29, 0x4B, 40);
        v.window_shadow = egui::Shadow { offset: [0, 16], blur: 44, spread: 0, color: shade };
        v.popup_shadow = egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: shade };

        let radius = CornerRadius::same(8);
        v.widgets.noninteractive.bg_fill = CARD;
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_DIM);
        v.widgets.noninteractive.corner_radius = radius;

        v.widgets.inactive.bg_fill = Color32::from_rgb(0xE2, 0xE7, 0xF0);
        v.widgets.inactive.weak_bg_fill = SUBTLE;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
        v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
        v.widgets.inactive.corner_radius = radius;

        v.widgets.hovered.bg_fill = Color32::from_rgb(0xD5, 0xDC, 0xEA);
        v.widgets.hovered.weak_bg_fill = CARD_ACTIVE;
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0xB4, 0xBE, 0xD2));
        v.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT);
        v.widgets.hovered.corner_radius = radius;

        v.widgets.active.bg_fill = Color32::from_rgb(0xA5, 0xB4, 0xFC);
        v.widgets.active.weak_bg_fill = CARD_ACTIVE;
        v.widgets.active.bg_stroke = Stroke::new(1.0, INDIGO);
        v.widgets.active.fg_stroke = Stroke::new(1.0, TEXT);
        v.widgets.active.corner_radius = radius;

        v.widgets.open = v.widgets.hovered;

        style.spacing.item_spacing = egui::vec2(10.0, 10.0);
        style.spacing.button_padding = egui::vec2(12.0, 7.0);
        style.spacing.slider_width = 220.0;
        style.spacing.slider_rail_height = 6.0;
        style.spacing.interact_size = egui::vec2(40.0, 30.0);
        style.spacing.scroll = egui::style::ScrollStyle::floating();
        style.interaction.selectable_labels = false;
        style.animation_time = 0.12;

        use egui::TextStyle::*;
        style.text_styles = [
            (Heading, bold(20.0)),
            (Body, regular(14.0)),
            (Button, medium(14.0)),
            (Small, regular(12.0)),
            (Monospace, FontId::new(13.0, FontFamily::Monospace)),
        ]
        .into();
    });

    let logo = match eframe::icon_data::from_png_bytes(ICON_PNG) {
        Ok(icon) => ColorImage::from_rgba_unmultiplied([icon.width as usize, icon.height as usize], &icon.rgba),
        Err(_) => ColorImage::filled([2, 2], BLUE),
    };

    Textures {
        accent: gradient(ctx, "grad-accent", &VIVID),
        soft: gradient(ctx, "grad-soft", &PASTEL),
        logo: ctx.load_texture("logo", logo, TextureOptions::LINEAR),
    }
}
