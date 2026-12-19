//! The start screen: what the app opens to when no piece is loaded. Open a
//! file, pick up a recent one, try the demo or play live. Nothing plays
//! from here until asked, and nothing animates, so it costs no CPU while
//! it waits.

use super::icons::{self, Icon};
use super::theme::*;
use super::{Action, Cx, UiState};
use egui::{Color32, CornerRadius, FontId, Mesh, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};

/// Width of the column of controls.
const COLUMN: f32 = 420.0;
/// Recent files listed.
const RECENT: usize = 5;

pub fn screen(ui: &mut Ui, st: &mut UiState, cx: &mut Cx) {
    let full = ui.available_rect_before_wrap();
    let p = ui.painter_at(full);
    p.rect_filled(full, 0.0, STAGE);
    let kb_h = (full.height() * 0.11).clamp(48.0, 96.0);
    let kb = Rect::from_min_max(pos2(full.left(), full.bottom() - kb_h), full.max);
    ember(&p, full, kb);
    keyboard(&p, kb);

    // The column, centred in the space above the keys.
    let above = Rect::from_min_max(full.min, pos2(full.right(), kb.top()));
    let h = column_height(cx);
    let top = (above.center().y - h / 2.0).max(above.top() + PAD * 2.0);
    let col = Rect::from_min_size(
        pos2(above.center().x - COLUMN / 2.0, top),
        vec2(COLUMN, above.bottom() - top - PAD),
    );
    ui.scope_builder(egui::UiBuilder::new().max_rect(col), |ui| column(ui, st, cx));
    super::toasts(&p, above, cx);
}

/// Roughly how tall the column is, so it can sit in the middle.
fn column_height(cx: &Cx) -> f32 {
    let recent = cx.recent.len().min(RECENT) as f32;
    let list = if recent > 0.0 { 40.0 + recent * 48.0 } else { 0.0 };
    250.0 + list
}

fn column(ui: &mut Ui, st: &mut UiState, cx: &mut Cx) {
    ui.spacing_mut().item_spacing = vec2(GAP, GAP);
    ui.label(RichText::new("piano-viz").font(medium(40.0)).color(TEXT));
    ui.add_space(2.0);
    ui.label(
        RichText::new(
            "Play a piano MIDI file as falling light, with the sound of a concert grand.",
        )
        .size(15.0)
        .color(TEXT_2),
    );
    ui.add_space(24.0);

    let open = egui::Button::new(
        RichText::new(if cx.opening { "Opening…" } else { "Open a MIDI file" })
            .color(ACCENT_INK)
            .font(medium(15.0)),
    )
    .fill(ACCENT)
    .stroke(Stroke::NONE)
    .corner_radius(CornerRadius::same(R_CONTROL))
    .shortcut_text(RichText::new("Ctrl O").font(mono(11.5)).color(ACCENT_INK.gamma_multiply(0.7)))
    .min_size(vec2(COLUMN, 44.0));
    if ui.add_enabled(!cx.opening, open).clicked() {
        cx.actions.push(Action::OpenMidi);
    }
    ui.horizontal(|ui| {
        let w = (COLUMN - GAP) / 2.0;
        if secondary(ui, Icon::Play, "Try the demo", w)
            .on_hover_text("Bach's Prelude in C, BWV 846. Opens paused")
            .clicked()
        {
            cx.actions.push(Action::Demo);
        }
        if secondary(ui, Icon::Keys, "Play live", w)
            .on_hover_text("Play from a MIDI keyboard, or from the computer keyboard")
            .clicked()
        {
            cx.actions.push(Action::Live(true));
        }
    });

    let recent: Vec<_> = cx.recent.iter().take(RECENT).cloned().collect();
    if !recent.is_empty() {
        ui.add_space(20.0);
        ui.label(RichText::new("Recent").font(medium(12.0)).color(MUTED));
        for path in recent {
            if recent_row(ui, &path).clicked() {
                cx.actions.push(Action::OpenPath(path));
            }
        }
    }

    ui.add_space(20.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let sound = match cx.transport.font().map(pv_audio::is_builtin) {
            Some(None) => "a SoundFont",
            Some(Some(pv_audio::Builtin::Generated)) => "a synthesized piano",
            _ => "the concert grand",
        };
        ui.label(RichText::new(format!("Playing on {sound}.")).size(12.5).color(MUTED));
        let link = ui.add(
            egui::Label::new(
                RichText::new("Load a SoundFont").size(12.5).color(TEXT_2).underline(),
            )
            .sense(Sense::click()),
        );
        if link.on_hover_text("Any .sf2 file").clicked() {
            cx.actions.push(Action::OpenSoundFont);
        }
    });
    ui.label(
        RichText::new("Drop a MIDI file, a Design or a SoundFont anywhere on the window.")
            .size(12.5)
            .color(MUTED),
    );
    let _ = st;
}

fn secondary(ui: &mut Ui, icon: Icon, text: &str, width: f32) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(width, 40.0), Sense::click());
    let fill = if r.is_pointer_button_down_on() {
        PRESSED
    } else if r.hovered() {
        HOVER
    } else {
        RAISED
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(R_CONTROL), fill);
    if r.has_focus() {
        p.rect_stroke(
            rect,
            CornerRadius::same(R_CONTROL),
            Stroke::new(1.5, TEXT),
            egui::StrokeKind::Inside,
        );
    }
    let galley = p.layout_no_wrap(text.to_owned(), FontId::proportional(14.0), TEXT);
    let w = 16.0 + 8.0 + galley.size().x;
    let x = rect.center().x - w / 2.0;
    icons::paint(
        p,
        Rect::from_center_size(pos2(x + 8.0, rect.center().y), vec2(16.0, 16.0)),
        icon,
        TEXT,
    );
    p.galley(pos2(x + 24.0, rect.center().y - galley.size().y / 2.0), galley, TEXT);
    r
}

fn recent_row(ui: &mut Ui, path: &std::path::Path) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(COLUMN, 40.0), Sense::click());
    let there = path.is_file();
    let p = ui.painter();
    if r.hovered() && there {
        p.rect_filled(rect, CornerRadius::same(R_CONTROL), RAISED);
    }
    let name = path
        .file_stem()
        .map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
    let dir = path.parent().map(|d| d.display().to_string()).unwrap_or_default();
    let (c1, c2) = if there { (TEXT, MUTED) } else { (MUTED, MUTED.gamma_multiply(0.6)) };
    let x = rect.left() + 12.0;
    let clip = |s: String, max: f32, font: FontId, c: Color32| {
        let mut job = egui::text::LayoutJob::simple_singleline(s, font, c);
        job.wrap = egui::text::TextWrapping::truncate_at_width(max);
        p.layout_job(job)
    };
    let g1 = clip(name, COLUMN - 24.0, FontId::proportional(14.0), c1);
    let g2 = clip(dir, COLUMN - 24.0, FontId::proportional(11.5), c2);
    p.galley(pos2(x, rect.top() + 4.0), g1, c1);
    p.galley(pos2(x, rect.bottom() - 17.0), g2, c2);
    let hint = if there { path.display().to_string() } else { "No longer there".into() };
    r.on_hover_text(hint)
}

/// A warm light rising from the middle of the keyboard, fading to the
/// stage. One mesh: a vertex fan from a bright centre to a clear rim.
fn ember(p: &egui::Painter, full: Rect, kb: Rect) {
    let c = pos2(full.center().x, kb.top());
    let (rx, ry) = (full.width() * 0.42, full.height() * 0.55);
    let warm = Color32::from_rgba_unmultiplied(0xff, 0x7a, 0x2e, 34);
    let mut mesh = Mesh::default();
    mesh.colored_vertex(c, warm);
    let n = 96;
    for i in 0..=n {
        // Upper half only: the light sits on the keys.
        let a = std::f32::consts::PI * (1.0 + i as f32 / n as f32);
        mesh.colored_vertex(pos2(c.x + rx * a.cos(), c.y + ry * a.sin()), Color32::TRANSPARENT);
    }
    for i in 0..n as u32 {
        mesh.add_triangle(0, i + 1, i + 2);
    }
    // A second, tighter and brighter core.
    let base = mesh.vertices.len() as u32;
    let core = Color32::from_rgba_unmultiplied(0xff, 0xa0, 0x5a, 40);
    mesh.colored_vertex(c, core);
    let (rx, ry) = (rx * 0.35, ry * 0.3);
    for i in 0..=n {
        let a = std::f32::consts::PI * (1.0 + i as f32 / n as f32);
        mesh.colored_vertex(pos2(c.x + rx * a.cos(), c.y + ry * a.sin()), Color32::TRANSPARENT);
    }
    for i in 0..n as u32 {
        mesh.add_triangle(base, base + i + 1, base + i + 2);
    }
    p.add(mesh);
}

/// 88 keys across the bottom, dim, with a C major chord in the middle lit
/// and a warm strike line: the app's picture at rest.
fn keyboard(p: &egui::Painter, kb: Rect) {
    const WHITE: usize = 52;
    let w = kb.width() / WHITE as f32;
    let lit = [23usize, 25, 27]; // white-key indices of C4, E4, G4 (A0 = 0)
    let key_fill = Color32::from_rgb(0x2a, 0x28, 0x26);
    let lit_fill = Color32::from_rgb(0xff, 0x9a, 0x4a);
    for i in 0..WHITE {
        let r = Rect::from_min_size(pos2(kb.left() + i as f32 * w, kb.top()), vec2(w, kb.height()))
            .shrink2(vec2(0.5, 0.0));
        let fill = if lit.contains(&i) { lit_fill.gamma_multiply(0.85) } else { key_fill };
        p.rect_filled(r, CornerRadius { nw: 0, ne: 0, sw: 3, se: 3 }, fill);
    }
    // Black keys sit after these white keys within each octave (from A0:
    // A# after A, then C# D#, F# G# A#, ...).
    let black_h = kb.height() * 0.62;
    for i in 0..WHITE - 1 {
        let in_oct = (i + 5) % 7; // A0 is white index 0 = "A" (5 in C-based)
        if matches!(in_oct, 0 | 1 | 3 | 4 | 5) {
            let x = kb.left() + (i + 1) as f32 * w;
            let r = Rect::from_min_size(pos2(x - w * 0.3, kb.top()), vec2(w * 0.6, black_h));
            p.rect_filled(r, CornerRadius { nw: 0, ne: 0, sw: 2, se: 2 }, STAGE);
        }
    }
    // The strike line, and the glow above the lit keys.
    p.line_segment(
        [pos2(kb.left(), kb.top()), pos2(kb.right(), kb.top())],
        Stroke::new(1.5, ACCENT.gamma_multiply(0.8)),
    );
    for &i in &lit {
        let x0 = kb.left() + i as f32 * w;
        glow_column(
            p,
            Rect::from_min_max(pos2(x0, kb.top() - kb.height() * 1.4), pos2(x0 + w, kb.top())),
        );
    }
}

/// A light rising from a key, fading upward to nothing: eased, so the
/// top has no edge.
fn glow_column(p: &egui::Painter, r: Rect) {
    const BANDS: u32 = 12;
    let mut mesh = Mesh::default();
    for b in 0..=BANDS {
        let t = b as f32 / BANDS as f32;
        let a = (1.0 - t) * (1.0 - t) * 90.0;
        let c = Color32::from_rgba_unmultiplied(0xff, 0x9a, 0x4a, a as u8);
        let y = r.bottom() - t * r.height();
        mesh.colored_vertex(pos2(r.left(), y), c);
        mesh.colored_vertex(pos2(r.right(), y), c);
    }
    for b in 0..BANDS {
        let i = b * 2;
        mesh.add_triangle(i, i + 1, i + 3);
        mesh.add_triangle(i, i + 3, i + 2);
    }
    p.add(mesh);
}

#[cfg(test)]
mod tests {
    #[test]
    fn black_keys_follow_the_piano_pattern() {
        // 36 black keys on 88: count the pattern the painter uses.
        let n = (0..51).filter(|i| matches!((i + 5) % 7, 0 | 1 | 3 | 4 | 5)).count();
        assert_eq!(n, 36);
    }
}
