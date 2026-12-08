//! Look of the interface: one warm-graphite ramp, one ember accent, Inter
//! for words and JetBrains Mono for figures.
//!
//! The chrome stays quiet so the preview carries the color. The accent
//! marks the primary action, the playhead and little else.

use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle, vec2,
};
use std::sync::Arc;

// ── Neutral ramp, tinted a touch warm: piano lacquer under stage light ──

/// Side panels and transport: the deepest surface.
pub const DEEP: Color32 = Color32::from_rgb(0x12, 0x12, 0x11);
/// Behind the preview.
pub const STAGE: Color32 = Color32::from_rgb(0x0c, 0x0c, 0x0b);
/// Windows, menus, popups.
pub const CARD: Color32 = Color32::from_rgb(0x1b, 0x1a, 0x19);
/// Inputs, buttons, an active row.
pub const RAISED: Color32 = Color32::from_rgb(0x24, 0x23, 0x21);
pub const HOVER: Color32 = Color32::from_rgb(0x2c, 0x2b, 0x28);
pub const PRESSED: Color32 = Color32::from_rgb(0x33, 0x32, 0x2f);

pub const TEXT: Color32 = Color32::from_rgb(0xec, 0xe9, 0xe4);
pub const TEXT_2: Color32 = Color32::from_rgb(0xa8, 0xa4, 0x9d);
pub const MUTED: Color32 = Color32::from_rgb(0x87, 0x83, 0x7c);

/// Primary text at 8%: every border and divider.
pub const HAIRLINE: Color32 = Color32::from_rgba_premultiplied(19, 19, 18, 20);
pub const HAIRLINE_STRONG: Color32 = Color32::from_rgba_premultiplied(33, 33, 32, 36);

/// Ember, from the default Design. Ink is the text that sits on it.
pub const ACCENT: Color32 = Color32::from_rgb(0xff, 0x8a, 0x3d);
pub const ACCENT_INK: Color32 = Color32::from_rgb(0x1f, 0x12, 0x07);

pub const NEGATIVE: Color32 = Color32::from_rgb(0xe5, 0x48, 0x4d);

// ── Spacing on a 4 px grid ──

pub const ROW: f32 = 28.0;
pub const GAP: f32 = 8.0;
pub const PAD: f32 = 16.0;
/// Space above a section label, and between it and its rows.
pub const SECTION_ABOVE: f32 = 24.0;
pub const SECTION_BELOW: f32 = 8.0;

pub const R_CONTROL: u8 = 8;
pub const R_CARD: u8 = 12;
pub const R_WINDOW: u8 = 14;

pub const SIDEBAR_W: f32 = 264.0;
pub const INSPECTOR_W: f32 = 328.0;
/// Inspector columns: 112 + 12 + 112 slider + 8 + its value fits 328 - 32.
pub const INSPECTOR_LABEL: f32 = 112.0;
pub const INSPECTOR_SLIDER: f32 = 112.0;

pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}

fn fonts() -> FontDefinitions {
    let mut f = FontDefinitions::empty();
    let add = |f: &mut FontDefinitions, name: &str, bytes: &'static [u8]| {
        f.font_data.insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    };
    add(&mut f, "inter", include_bytes!("../../fonts/Inter-Regular.ttf"));
    add(&mut f, "inter-medium", include_bytes!("../../fonts/Inter-Medium.ttf"));
    add(&mut f, "mono", include_bytes!("../../fonts/JetBrainsMono-Regular.ttf"));
    // Each family falls back to the others for the odd missing glyph.
    f.families.insert(FontFamily::Proportional, vec!["inter".into(), "mono".into()]);
    f.families.insert(FontFamily::Monospace, vec!["mono".into(), "inter".into()]);
    f.families
        .insert(FontFamily::Name("medium".into()), vec!["inter-medium".into(), "mono".into()]);
    f
}

pub fn apply(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.set_visuals(egui::Visuals::dark());
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Small, FontId::proportional(12.0)),
            (TextStyle::Body, FontId::proportional(13.5)),
            (TextStyle::Button, FontId::proportional(13.5)),
            (TextStyle::Heading, medium(15.0)),
            (TextStyle::Monospace, mono(12.5)),
        ]
        .into();

        let sp = &mut s.spacing;
        sp.item_spacing = vec2(GAP, GAP);
        sp.button_padding = vec2(12.0, 4.0);
        sp.interact_size = vec2(40.0, ROW);
        sp.icon_width = 16.0;
        sp.icon_width_inner = 8.0;
        sp.icon_spacing = 8.0;
        sp.indent = 16.0;
        sp.slider_width = 132.0;
        sp.slider_rail_height = 4.0;
        sp.combo_width = 132.0;
        sp.window_margin = egui::Margin::same(16);
        sp.menu_margin = egui::Margin::same(4);
        sp.menu_spacing = 4.0;
        sp.scroll = egui::style::ScrollStyle::thin();

        let v = &mut s.visuals;
        v.panel_fill = DEEP;
        v.window_fill = CARD;
        v.extreme_bg_color = Color32::from_rgb(0x17, 0x17, 0x16);
        v.faint_bg_color = CARD;
        v.code_bg_color = RAISED;
        v.window_stroke = Stroke::new(1.0, HAIRLINE_STRONG);
        v.window_corner_radius = CornerRadius::same(R_WINDOW);
        v.menu_corner_radius = CornerRadius::same(R_CARD);
        v.window_shadow = egui::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_black_alpha(90),
        };
        v.popup_shadow = egui::Shadow {
            offset: [0, 4],
            blur: 12,
            spread: 0,
            color: Color32::from_black_alpha(80),
        };
        v.hyperlink_color = ACCENT;
        v.warn_fg_color = ACCENT;
        v.error_fg_color = NEGATIVE;
        // Selection is a neutral step; the accent is kept for what matters.
        v.selection.bg_fill = Color32::from_rgb(0x4a, 0x47, 0x42);
        v.selection.stroke = Stroke::new(1.0, TEXT);
        v.slider_trailing_fill = true;
        v.handle_shape = egui::style::HandleShape::Circle;
        v.striped = false;
        v.collapsing_header_frame = false;
        v.indent_has_left_vline = false;

        let r = CornerRadius::same(R_CONTROL);
        let w = &mut v.widgets;
        w.noninteractive.bg_fill = CARD;
        w.noninteractive.weak_bg_fill = CARD;
        w.noninteractive.bg_stroke = Stroke::new(1.0, HAIRLINE);
        w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
        w.noninteractive.corner_radius = r;
        for (state, fill, stroke) in [
            (&mut w.inactive, RAISED, HAIRLINE),
            (&mut w.hovered, HOVER, HAIRLINE_STRONG),
            (&mut w.active, PRESSED, HAIRLINE_STRONG),
            (&mut w.open, HOVER, HAIRLINE_STRONG),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::new(1.0, stroke);
            state.fg_stroke = Stroke::new(1.5, TEXT);
            state.corner_radius = r;
            state.expansion = 0.0;
        }
        w.inactive.fg_stroke = Stroke::new(1.5, TEXT_2);
        // A slider's rail and an unchecked box read as part of the surface.
        w.inactive.bg_fill = Color32::from_rgb(0x2e, 0x2d, 0x2a);
    });
}

/// The one filled button on a screen.
pub fn primary_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(text.to_owned()).color(ACCENT_INK).font(medium(13.5)))
        .fill(ACCENT)
        .stroke(Stroke::NONE)
        .min_size(vec2(0.0, ROW))
}

/// Sentence-case section label, quiet, with the section's rhythm built in.
pub fn section_label(ui: &mut egui::Ui, text: &str) {
    ui.add_space(SECTION_ABOVE - GAP);
    ui.label(egui::RichText::new(text).font(medium(12.0)).color(MUTED));
    ui.add_space(SECTION_BELOW - GAP);
}
