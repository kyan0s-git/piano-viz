//! Small pieces the panels share.

use super::icons::{self, Icon};
use super::theme::*;
use egui::{Color32, CornerRadius, Painter, Rect, Response, Sense, Stroke, Ui, pos2, vec2};

/// A note color as a little piano key: square shoulders, rounded tip.
/// Click to pick a color. The signature of this app: wherever a note's
/// color is chosen, it looks like the key it will land on.
pub fn key_swatch(ui: &mut Ui, color: &mut Color32, hint: &str) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(14.0, 22.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let shape = CornerRadius { nw: 1, ne: 1, sw: 4, se: 4 };
        p.rect_filled(rect, shape, *color);
        let edge = if resp.hovered() { TEXT_2 } else { HAIRLINE_STRONG };
        p.rect_stroke(rect, shape, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
        // The key's top edge, where it meets the keybed.
        p.line_segment(
            [rect.left_top() + vec2(1.0, 2.5), rect.right_top() + vec2(-1.0, 2.5)],
            Stroke::new(1.0, Color32::from_black_alpha(50)),
        );
    }
    let mut changed = false;
    egui::Popup::from_toggle_button_response(&resp)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            changed = egui::color_picker::color_picker_color32(
                ui,
                color,
                egui::color_picker::Alpha::OnlyBlend,
            );
        });
    if changed {
        resp.mark_changed();
    }
    resp.on_hover_text(hint)
}

/// Same, editing a Design color.
pub fn key_swatch_design(ui: &mut Ui, c: &mut pv_design::Color, hint: &str) -> Response {
    let mut c32 = Color32::from_rgba_unmultiplied(c.0[0], c.0[1], c.0[2], c.0[3]);
    let r = key_swatch(ui, &mut c32, hint);
    if r.changed() {
        c.0 = c32.to_srgba_unmultiplied();
    }
    r
}

/// A keyboard key, for shortcuts in hints and menus.
pub fn keycap(p: &Painter, left_center: egui::Pos2, text: &str) -> f32 {
    let galley = p.layout_no_wrap(text.to_owned(), mono(11.0), TEXT_2);
    let w = (galley.size().x + 10.0).max(20.0);
    let r = Rect::from_min_size(pos2(left_center.x, left_center.y - 10.0), vec2(w, 20.0));
    p.rect_filled(r, CornerRadius::same(4), RAISED);
    p.rect_stroke(
        r,
        CornerRadius::same(4),
        Stroke::new(1.0, HAIRLINE_STRONG),
        egui::StrokeKind::Inside,
    );
    // A key has a lip at the bottom.
    p.line_segment(
        [pos2(r.left() + 3.0, r.bottom() - 1.0), pos2(r.right() - 3.0, r.bottom() - 1.0)],
        Stroke::new(1.0, Color32::from_black_alpha(80)),
    );
    let gs = galley.size();
    p.galley(pos2(r.center().x - gs.x / 2.0, r.center().y - gs.y / 2.0), galley, TEXT_2);
    w
}

/// A button with an icon and a label. `on` marks a toggled state.
pub fn icon_text(ui: &mut Ui, icon: Icon, text: &str, on: bool) -> Response {
    icon_text_colored(ui, icon, text, on, None)
}

pub fn icon_text_colored(
    ui: &mut Ui,
    icon: Icon,
    text: &str,
    on: bool,
    icon_color: Option<Color32>,
) -> Response {
    let galley =
        ui.painter().layout_no_wrap(text.to_owned(), egui::FontId::proportional(13.5), TEXT);
    let w = 10.0 + 16.0 + 8.0 + galley.size().x + 12.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, ROW), Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let fill = if resp.is_pointer_button_down_on() {
            PRESSED
        } else if resp.hovered() {
            HOVER
        } else {
            RAISED
        };
        p.rect_filled(rect, CornerRadius::same(R_CONTROL), fill);
        let edge = if on { TEXT_2 } else { HAIRLINE };
        p.rect_stroke(
            rect,
            CornerRadius::same(R_CONTROL),
            Stroke::new(1.0, edge),
            egui::StrokeKind::Inside,
        );
        let ir =
            Rect::from_min_size(pos2(rect.left() + 10.0, rect.center().y - 8.0), vec2(16.0, 16.0));
        icons::paint(p, ir, icon, icon_color.unwrap_or(if on { TEXT } else { TEXT_2 }));
        let gs = galley.size();
        p.galley(pos2(ir.right() + 8.0, rect.center().y - gs.y / 2.0), galley, TEXT);
        if resp.has_focus() {
            p.rect_stroke(
                rect,
                CornerRadius::same(R_CONTROL),
                Stroke::new(1.5, TEXT),
                egui::StrokeKind::Inside,
            );
        }
    }
    resp
}

/// A time as m:ss.t in the figure face.
pub fn clock(t: f64) -> String {
    let t = t.max(0.0);
    format!("{}:{:04.1}", (t / 60.0) as u32, t % 60.0)
}

/// An on/off switch: a 32 x 18 track with a sliding knob. Reads as a
/// setting, where a round checkbox would read as a choice among several.
pub fn switch(ui: &mut Ui, on: &mut bool) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(32.0, 18.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.12);
        let p = ui.painter();
        let off = if resp.hovered() {
            Color32::from_rgb(0x3a, 0x38, 0x34)
        } else {
            Color32::from_rgb(0x31, 0x2f, 0x2c)
        };
        let track = lerp_color(off, TEXT_2, t);
        p.rect_filled(rect, CornerRadius::same(9), track);
        let x = egui::lerp(rect.left() + 9.0..=rect.right() - 9.0, t);
        p.circle_filled(pos2(x, rect.center().y), 7.0, lerp_color(TEXT_2, DEEP, t));
        if resp.has_focus() {
            p.rect_stroke(
                rect.expand(2.0),
                CornerRadius::same(11),
                Stroke::new(1.5, TEXT),
                egui::StrokeKind::Outside,
            );
        }
    }
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), *on, "")
    });
    resp
}

/// A switch with its label, the whole row clickable.
pub fn switch_row(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    ui.horizontal(|ui| {
        let mut r = switch(ui, on);
        let l =
            ui.add(egui::Label::new(egui::RichText::new(label).color(TEXT)).sense(Sense::click()));
        if l.clicked() {
            *on = !*on;
            r.mark_changed();
        }
        r | l
    })
    .inner
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}
