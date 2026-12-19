//! Line icons drawn as paths, after lucide's 24-unit grid at a 1.5 stroke.
//! No icon font: a few dozen vertices each, crisp at any scale.

use super::theme::{HAIRLINE_STRONG, HOVER, MUTED, PRESSED, R_CONTROL, RAISED, TEXT};
use egui::epaint::{CubicBezierShape, PathShape, PathStroke};
use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Response, Sense, Stroke, Ui, pos2, vec2};
use std::f32::consts::{FRAC_PI_2, PI};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Play,
    Pause,
    ToStart,
    Loop,
    Eye,
    EyeOff,
    Volume,
    VolumeOff,
    Refresh,
    Plus,
    Minus,
    Close,
    Search,
    Record,
    Stop,
    Keys,
    Folder,
    Save,
}

/// Maps lucide's 24-unit grid into `r`.
struct Grid {
    r: Rect,
    s: f32,
}

impl Grid {
    fn new(r: Rect) -> Self {
        Self { r, s: r.width().min(r.height()) / 24.0 }
    }
    fn p(&self, x: f32, y: f32) -> Pos2 {
        let c = self.r.center();
        pos2(c.x + (x - 12.0) * self.s, c.y + (y - 12.0) * self.s)
    }
    fn arc(&self, cx: f32, cy: f32, rad: f32, a0: f32, a1: f32) -> Vec<Pos2> {
        let n = ((a1 - a0).abs() * rad / 2.0).ceil().max(4.0) as usize;
        (0..=n)
            .map(|i| {
                let a = a0 + (a1 - a0) * i as f32 / n as f32;
                self.p(cx + rad * a.cos(), cy + rad * a.sin())
            })
            .collect()
    }
}

pub fn paint(p: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let g = Grid::new(rect);
    let st = Stroke::new(1.5, color);
    let line = |pts: Vec<Pos2>| {
        p.add(PathShape::line(pts, PathStroke::from(st)));
    };
    let closed = |pts: Vec<Pos2>| {
        p.add(PathShape::closed_line(pts, PathStroke::from(st)));
    };
    let fill = |pts: Vec<Pos2>| {
        p.add(PathShape::convex_polygon(pts, color, Stroke::NONE));
    };
    match icon {
        Icon::Play => fill(vec![g.p(7.0, 4.5), g.p(19.5, 12.0), g.p(7.0, 19.5)]),
        Icon::Pause => {
            for x in [6.5, 14.5] {
                p.rect_filled(Rect::from_min_max(g.p(x, 4.5), g.p(x + 3.5, 19.5)), 1.0, color);
            }
        }
        Icon::ToStart => {
            fill(vec![g.p(19.0, 5.0), g.p(19.0, 19.0), g.p(8.5, 12.0)]);
            p.rect_filled(Rect::from_min_max(g.p(5.0, 5.0), g.p(7.0, 19.0)), 0.5, color);
        }
        Icon::Loop => {
            // Two arrows chasing round a rounded rectangle.
            let mut top = g.arc(7.0, 10.0, 4.0, PI, 1.5 * PI);
            top.push(g.p(20.0, 6.0));
            line(top);
            line(vec![g.p(17.0, 3.0), g.p(20.0, 6.0), g.p(17.0, 9.0)]);
            let mut bottom = g.arc(17.0, 14.0, 4.0, 0.0, FRAC_PI_2);
            bottom.push(g.p(4.0, 18.0));
            line(bottom);
            line(vec![g.p(7.0, 15.0), g.p(4.0, 18.0), g.p(7.0, 21.0)]);
        }
        Icon::Eye | Icon::EyeOff => {
            // Almond from two curves, then the pupil.
            let (a, b) = (g.p(2.0, 12.0), g.p(22.0, 12.0));
            for c in [[g.p(6.5, 4.5), g.p(17.5, 4.5)], [g.p(6.5, 19.5), g.p(17.5, 19.5)]] {
                p.add(CubicBezierShape::from_points_stroke(
                    [a, c[0], c[1], b],
                    false,
                    Color32::TRANSPARENT,
                    st,
                ));
            }
            p.circle_stroke(g.p(12.0, 12.0), 3.0 * g.s, st);
            if icon == Icon::EyeOff {
                line(vec![g.p(3.0, 3.0), g.p(21.0, 21.0)]);
            }
        }
        Icon::Volume | Icon::VolumeOff => {
            closed(vec![
                g.p(11.0, 5.0),
                g.p(6.0, 9.0),
                g.p(2.5, 9.0),
                g.p(2.5, 15.0),
                g.p(6.0, 15.0),
                g.p(11.0, 19.0),
            ]);
            if icon == Icon::Volume {
                line(g.arc(12.0, 12.0, 4.5, -0.25 * PI, 0.25 * PI));
                line(g.arc(12.0, 12.0, 9.0, -0.3 * PI, 0.3 * PI));
            } else {
                line(vec![g.p(16.0, 9.0), g.p(22.0, 15.0)]);
                line(vec![g.p(22.0, 9.0), g.p(16.0, 15.0)]);
            }
        }
        Icon::Refresh => {
            // lucide rotate-cw: three quarters round, easing into the arrow.
            let mut a = g.arc(12.0, 12.0, 9.0, 0.0, 1.5 * PI);
            a.extend([g.p(15.0, 3.6), g.p(18.7, 5.7), g.p(21.0, 8.0)]);
            line(a);
            line(vec![g.p(21.0, 3.0), g.p(21.0, 8.0), g.p(16.0, 8.0)]);
        }
        Icon::Minus => line(vec![g.p(5.0, 12.0), g.p(19.0, 12.0)]),
        Icon::Plus => {
            line(vec![g.p(12.0, 5.0), g.p(12.0, 19.0)]);
            line(vec![g.p(5.0, 12.0), g.p(19.0, 12.0)]);
        }
        Icon::Close => {
            line(vec![g.p(6.0, 6.0), g.p(18.0, 18.0)]);
            line(vec![g.p(18.0, 6.0), g.p(6.0, 18.0)]);
        }
        Icon::Search => {
            p.circle_stroke(g.p(11.0, 11.0), 7.0 * g.s, st);
            line(vec![g.p(16.0, 16.0), g.p(21.0, 21.0)]);
        }
        Icon::Record => {
            p.circle_filled(g.p(12.0, 12.0), 6.0 * g.s, color);
        }
        Icon::Stop => {
            p.rect_filled(Rect::from_min_max(g.p(6.0, 6.0), g.p(18.0, 18.0)), 2.0, color);
        }
        Icon::Keys => {
            p.rect_stroke(
                Rect::from_min_max(g.p(3.0, 5.0), g.p(21.0, 19.0)),
                2.0 * g.s,
                st,
                egui::StrokeKind::Middle,
            );
            for x in [9.0, 15.0] {
                line(vec![g.p(x, 13.0), g.p(x, 19.0)]);
            }
            for x in [7.5, 13.5] {
                p.rect_filled(Rect::from_min_max(g.p(x, 5.0), g.p(x + 3.0, 13.0)), 0.5, color);
            }
        }
        Icon::Folder => {
            closed(vec![
                g.p(3.0, 6.0),
                g.p(4.0, 5.0),
                g.p(9.0, 5.0),
                g.p(11.0, 7.0),
                g.p(20.0, 7.0),
                g.p(21.0, 8.0),
                g.p(21.0, 18.0),
                g.p(20.0, 19.0),
                g.p(4.0, 19.0),
                g.p(3.0, 18.0),
            ]);
        }
        Icon::Save => {
            closed(vec![
                g.p(4.0, 4.0),
                g.p(17.0, 4.0),
                g.p(20.0, 7.0),
                g.p(20.0, 20.0),
                g.p(4.0, 20.0),
            ]);
            closed(vec![g.p(8.0, 20.0), g.p(8.0, 13.0), g.p(16.0, 13.0), g.p(16.0, 20.0)]);
            line(vec![g.p(8.0, 4.0), g.p(8.0, 8.0), g.p(14.0, 8.0)]);
        }
    }
}

/// A square icon button, 28 px. `on` gives it the raised surface of a
/// toggled control; the icon is muted when the button is quiet.
pub fn button(ui: &mut Ui, icon: Icon, on: bool, hint: &str) -> Response {
    sized(ui, icon, on, hint, 28.0)
}

pub fn sized(ui: &mut Ui, icon: Icon, on: bool, hint: &str, size: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let fill = if resp.is_pointer_button_down_on() {
            PRESSED
        } else if resp.hovered() {
            HOVER
        } else if on {
            RAISED
        } else {
            Color32::TRANSPARENT
        };
        p.rect_filled(rect, CornerRadius::same(R_CONTROL), fill);
        if on {
            p.rect_stroke(
                rect,
                CornerRadius::same(R_CONTROL),
                Stroke::new(1.0, HAIRLINE_STRONG),
                egui::StrokeKind::Inside,
            );
        }
        let color = if on || resp.hovered() { TEXT } else { MUTED };
        paint(p, Rect::from_center_size(rect.center(), vec2(16.0, 16.0)), icon, color);
        if resp.has_focus() {
            p.rect_stroke(
                rect,
                CornerRadius::same(R_CONTROL),
                Stroke::new(1.5, TEXT),
                egui::StrokeKind::Inside,
            );
        }
    }
    resp.on_hover_text(hint)
}
