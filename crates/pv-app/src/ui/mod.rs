//! The interface: menu, track panel, Design inspector, transport and
//! timeline around a letterboxed preview. See docs/10-ui-ux.md.

mod export;
mod home;
mod icons;
mod inspector;
pub mod theme;
mod widgets;

pub use export::ExportForm;

use crate::exporter::ExportRun;
use crate::live;
use crate::session::{DesignSource, Session};
use crate::transport::Transport;
use egui::{Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use icons::Icon;
use pv_render::Renderer;
use std::path::PathBuf;
use theme::*;
use widgets::clock;

/// Things the UI asks for that need more than a field write.
pub enum Action {
    OpenMidi,
    OpenDesign,
    SaveDesign,
    OpenSoundFont,
    BuiltinPiano,
    Builtin(&'static str),
    Seek(f64),
    StartExport(Box<pv_export::Job>),
    Presentation,
    ExitPresentation,
    Quit,
    Live(bool),
    /// Connect a MIDI device, or disconnect it if it is connected.
    LiveDevice(String),
    PlayAlong(bool),
    OpenPath(PathBuf),
    ReduceMotion(bool),
    NoteOn(u8),
    NoteOff(u8),
    Pedal(bool),
    Record(bool),
    SaveMidi,
    LowLatency(bool),
    /// Load the built-in demo piece, paused.
    Demo,
    /// Back to the start screen.
    Home,
}

pub struct UiState {
    pub panels: bool,
    pub hud: bool,
    pub export_open: bool,
    pub hint_dismissed: bool,
    pub repaint_now: bool,
    /// When egui wants the next frame, if it asked for one.
    pub repaint_at: Option<std::time::Instant>,
    pub search: String,
    pub export: ExportForm,
    pub midi_path: Option<PathBuf>,
    thumb: Option<egui::TextureHandle>,
    /// Key held down by the mouse on the preview's keyboard, in live mode.
    mouse_key: Option<u8>,
    pub calibrate: bool,
    pub reduce_motion: bool,
    last_beat: Option<i64>,
    click_on: Option<u8>,
    /// The start screen, shown until a piece is opened.
    pub home: bool,
    /// Every setting, rather than the essentials.
    pub advanced: bool,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            panels: true,
            hud: false,
            export_open: false,
            hint_dismissed: false,
            repaint_now: true,
            repaint_at: None,
            search: String::new(),
            export: ExportForm::default(),
            midi_path: None,
            thumb: None,
            mouse_key: None,
            calibrate: false,
            reduce_motion: false,
            last_beat: None,
            click_on: None,
            home: true,
            advanced: false,
        }
    }
}

/// What the UI can see and touch this frame.
pub struct Cx<'a> {
    pub session: &'a mut Session,
    pub transport: &'a mut Transport,
    pub renderer: &'a Renderer,
    pub export: &'a mut Option<ExportRun>,
    pub preview_tex: Option<egui::TextureId>,
    /// Out: the preview's size in physical pixels, for next frame.
    pub preview_px: &'a mut (u32, u32),
    pub frame_times: &'a [f32],
    pub gpu_name: String,
    pub presentation: bool,
    pub actions: &'a mut Vec<Action>,
    pub time: f64,
    pub live: &'a mut crate::live::Live,
    pub recent: &'a [PathBuf],
    /// A MIDI file is being opened.
    pub opening: bool,
}

pub fn style(ctx: &egui::Context) {
    theme::apply(ctx);
}

/// No sliding or fading in the interface, for people who find motion
/// uncomfortable. The preview's camera shake and drift go too.
pub fn set_reduce_motion(ctx: &egui::Context, on: bool) {
    ctx.all_styles_mut(|s| s.animation_time = if on { 0.0 } else { 1.0 / 12.0 });
}

/// Keyboard shortcuts (docs/10-ui-ux.md). Read through egui so Ctrl-letter
/// combinations behave the same on every platform, and so typing in a text
/// field never triggers one.
fn shortcuts(ctx: &egui::Context, st: &mut UiState, cx: &mut Cx) {
    use egui::{Key, Modifiers};
    if ctx.egui_wants_keyboard_input() {
        return;
    }
    if cx.live.active {
        live_keys(ctx, st, cx);
        return;
    }
    if st.home {
        // Nothing is loaded to play or seek: only the ways out.
        ctx.input_mut(|i| {
            if i.consume_key(Modifiers::COMMAND, Key::O) {
                cx.actions.push(Action::OpenMidi);
            }
            if i.consume_key(Modifiers::COMMAND, Key::Q) {
                cx.actions.push(Action::Quit);
            }
        });
        return;
    }
    // With a control focused (Tab moves focus), Space, Enter and the arrows
    // belong to it.
    let focused = ctx.memory(|m| m.focused().is_some());
    let t = cx.time;
    let beat = 60.0 / cx.session.score.tempo.bpm_at(t);
    let dur = cx.session.score.duration;
    ctx.input_mut(|i| {
        let cmd = Modifiers::COMMAND;
        let cmd_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        if i.consume_key(cmd_shift, Key::Z) || i.consume_key(cmd, Key::Y) {
            cx.session.redo();
        }
        if i.consume_key(cmd, Key::Z) {
            cx.session.undo();
        }
        if i.consume_key(cmd, Key::Q) {
            cx.actions.push(Action::Quit);
        }
        if i.consume_key(cmd, Key::O) {
            cx.actions.push(Action::OpenMidi);
        }
        if i.consume_key(cmd, Key::R) {
            st.export_open = true;
        }
        if i.consume_key(cmd, Key::L) {
            cx.session.looping = !cx.session.looping;
        }
        let none = Modifiers::NONE;
        if i.consume_key(none, Key::F3) {
            st.hud = !st.hud;
        }
        if i.consume_key(none, Key::F11) {
            cx.actions.push(Action::Presentation);
        }
        if i.consume_key(none, Key::Escape) {
            cx.actions.push(Action::ExitPresentation);
            st.export_open = false;
        }
        if i.consume_key(none, Key::Backslash) {
            st.panels = !st.panels;
        }
        if focused {
            return;
        }
        if i.consume_key(none, Key::Space) {
            cx.transport.toggle();
            st.hint_dismissed = true;
        }
        if i.consume_key(Modifiers::SHIFT, Key::ArrowLeft) {
            cx.actions.push(Action::Seek(t - beat * 4.0));
        }
        if i.consume_key(Modifiers::SHIFT, Key::ArrowRight) {
            cx.actions.push(Action::Seek(t + beat * 4.0));
        }
        if i.consume_key(none, Key::ArrowLeft) {
            cx.actions.push(Action::Seek(t - beat));
        }
        if i.consume_key(none, Key::ArrowRight) {
            cx.actions.push(Action::Seek(t + beat));
        }
        if i.consume_key(none, Key::Home) {
            cx.actions.push(Action::Seek(0.0));
        }
        if i.consume_key(none, Key::End) {
            cx.actions.push(Action::Seek(dur));
        }
        if i.consume_key(none, Key::J) {
            cx.actions.push(Action::Seek(t - 5.0));
        }
        if i.consume_key(none, Key::K) {
            cx.transport.pause();
        }
        if i.consume_key(none, Key::L) {
            cx.transport.play();
        }
        if i.consume_key(none, Key::OpenBracket) {
            let end = cx.session.loop_range.map_or(dur, |r| r.1).max(t + 0.5);
            cx.session.loop_range = Some((t, end));
            cx.session.looping = true;
        }
        if i.consume_key(none, Key::CloseBracket) {
            let start = cx.session.loop_range.map_or(0.0, |r| r.0).min(t - 0.5).max(0.0);
            cx.session.loop_range = Some((start, t));
            cx.session.looping = true;
        }
        let digits = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
        ];
        for (n, k) in digits.into_iter().enumerate() {
            if i.consume_key(none, k) {
                let track = cx.session.score.visible_tracks().nth(n).map(|(i, _)| i);
                cx.session.solo = if cx.session.solo == track { None } else { track };
                cx.session.tracks_dirty = true;
            }
        }
    });
}

/// Live mode: the computer keyboard is a piano. Home row white keys, the
/// row above black keys, Z/X shift the octave, Space is the sustain pedal.
fn live_keys(ctx: &egui::Context, st: &mut UiState, cx: &mut Cx) {
    use egui::{Event, Key};
    let focused = ctx.input(|i| i.focused);
    if !focused {
        // Releases never arrive for keys held while the window loses focus.
        for k in 0..128u8 {
            if std::mem::take(&mut cx.live.typed[k as usize]) {
                cx.actions.push(Action::NoteOff(k));
            }
        }
        return;
    }
    ctx.input_mut(|i| {
        i.events.retain(|e| {
            let Event::Key { key, pressed, repeat, modifiers, .. } = *e else { return true };
            if modifiers.command || modifiers.alt {
                return true;
            }
            if repeat {
                return false;
            }
            match key {
                Key::Escape if pressed => cx.actions.push(Action::Live(false)),
                Key::F3 if pressed => st.hud = !st.hud,
                Key::F11 if pressed => cx.actions.push(Action::Presentation),
                Key::Z if pressed => cx.live.octave = cx.live.octave.saturating_sub(12).max(12),
                Key::X if pressed => cx.live.octave = (cx.live.octave + 12).min(96),
                Key::Space => cx.actions.push(Action::Pedal(pressed)),
                _ => {
                    let Some(off) = crate::live::Live::typing_offset(key) else { return true };
                    let k = (cx.live.octave + off).min(127);
                    let held = &mut cx.live.typed[k as usize];
                    if pressed && !*held {
                        *held = true;
                        cx.actions.push(Action::NoteOn(k));
                    } else if !pressed && *held {
                        *held = false;
                        cx.actions.push(Action::NoteOff(k));
                    }
                }
            }
            false
        });
    });
}

pub fn draw(root: &mut Ui, st: &mut UiState, cx: &mut Cx) {
    shortcuts(&root.ctx().clone(), st, cx);
    // Finish an edit when the pointer is released: one drag, one undo step.
    if !root.ctx().input(|i| i.pointer.any_down()) {
        cx.session.commit();
    }
    st.export.frame_sync(cx.session);

    if st.home && !cx.live.active {
        egui::CentralPanel::no_frame().show(root, |ui| home::screen(ui, st, cx));
        return;
    }
    let chrome = st.panels && !cx.presentation;
    if chrome {
        let edge = Stroke::new(1.0, HAIRLINE);
        egui::Panel::top("menu")
            .exact_size(40.0)
            .frame(
                egui::Frame::new()
                    .fill(DEEP)
                    .stroke(edge)
                    .inner_margin(egui::Margin::symmetric(12, 6)),
            )
            .show(root, |ui| menu(ui, st, cx));
        egui::Panel::bottom("transport")
            .exact_size(92.0)
            .frame(
                egui::Frame::new()
                    .fill(DEEP)
                    .stroke(edge)
                    .inner_margin(egui::Margin::symmetric(16, 12)),
            )
            .show(root, |ui| transport_bar(ui, cx));
        egui::Panel::left("tracks")
            .resizable(true)
            .default_size(SIDEBAR_W)
            .min_size(220.0)
            .frame(
                egui::Frame::new()
                    .fill(DEEP)
                    .stroke(edge)
                    .inner_margin(egui::Margin::symmetric(16, 0)),
            )
            .show(root, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| sidebar(ui, st, cx));
            });
        egui::Panel::right("design")
            .resizable(true)
            .default_size(INSPECTOR_W)
            .min_size(280.0)
            .frame(
                egui::Frame::new()
                    .fill(DEEP)
                    .stroke(edge)
                    .inner_margin(egui::Margin::symmetric(16, 0)),
            )
            .show(root, |ui| inspector::panel(ui, &mut st.search, &mut st.advanced, cx));
    }
    egui::CentralPanel::no_frame().show(root, |ui| {
        preview(ui, st, cx);
    });

    calibration(root.ctx(), st, cx);
    export::dialog(root.ctx(), st, cx);
    export::progress(root.ctx(), &mut st.thumb, cx);
}

/// A menu entry that opens a submenu. egui marks these with "⏵", which
/// the bundled fonts lack; "›" reads the same.
fn submenu(ui: &mut Ui, text: &str, content: impl FnOnce(&mut Ui)) {
    let b = egui::Button::new(text)
        .min_size(vec2(200.0, ROW))
        .right_text(RichText::new("›").color(MUTED));
    egui::containers::menu::SubMenuButton::from_button(b).ui(ui, content);
}

fn menu_item(ui: &mut Ui, text: &str, shortcut: &str) -> bool {
    let b = egui::Button::new(text).min_size(vec2(200.0, ROW));
    let b = if shortcut.is_empty() {
        b
    } else {
        b.shortcut_text(RichText::new(shortcut).font(mono(11.5)).color(MUTED))
    };
    let clicked = ui.add(b).clicked();
    if clicked {
        ui.close();
    }
    clicked
}

fn menu(ui: &mut Ui, st: &mut UiState, cx: &mut Cx) {
    egui::MenuBar::new().ui(ui, |ui| {
        ui.spacing_mut().button_padding = vec2(10.0, 4.0);
        ui.menu_button("File", |ui| {
            if menu_item(ui, "Start screen", "") {
                cx.actions.push(Action::Home);
            }
            if menu_item(ui, "Open MIDI…", "Ctrl O") {
                cx.actions.push(Action::OpenMidi);
            }
            ui.add_enabled_ui(!cx.recent.is_empty(), |ui| {
                submenu(ui, "Open recent", |ui| {
                    for p in cx.recent {
                        let name = p.file_name().map_or_else(
                            || p.display().to_string(),
                            |n| n.to_string_lossy().into_owned(),
                        );
                        if ui
                            .add(egui::Button::new(name).min_size(vec2(240.0, ROW)))
                            .on_hover_text(p.display().to_string())
                            .clicked()
                        {
                            cx.actions.push(Action::OpenPath(p.clone()));
                            ui.close();
                        }
                    }
                });
            });
            if menu_item(ui, "Save MIDI…", "") {
                cx.actions.push(Action::SaveMidi);
            }
            ui.separator();
            if menu_item(ui, "Open Design…", "") {
                cx.actions.push(Action::OpenDesign);
            }
            if menu_item(ui, "Save Design as…", "") {
                cx.actions.push(Action::SaveDesign);
            }
            ui.separator();
            if menu_item(ui, "Load SoundFont…", "") {
                cx.actions.push(Action::OpenSoundFont);
            }
            if menu_item(ui, "Use the built-in piano", "") {
                cx.actions.push(Action::BuiltinPiano);
            }
            ui.separator();
            if menu_item(ui, "Quit", "Ctrl Q") {
                cx.actions.push(Action::Quit);
            }
        });
        ui.menu_button("Edit", |ui| {
            ui.add_enabled_ui(cx.session.can_undo(), |ui| {
                if menu_item(ui, "Undo", "Ctrl Z") {
                    cx.session.undo();
                }
            });
            ui.add_enabled_ui(cx.session.can_redo(), |ui| {
                if menu_item(ui, "Redo", "Ctrl Shift Z") {
                    cx.session.redo();
                }
            });
        });
        ui.menu_button("View", |ui| {
            if menu_item(ui, if st.panels { "Hide panels" } else { "Show panels" }, "\\") {
                st.panels = !st.panels;
            }
            if menu_item(ui, if st.hud { "Hide performance" } else { "Show performance" }, "F3") {
                st.hud = !st.hud;
            }
            if menu_item(ui, "Presentation", "F11") {
                cx.actions.push(Action::Presentation);
            }
            ui.separator();
            submenu(ui, "Interface size", |ui| {
                let z = ui.ctx().zoom_factor();
                for (f, name) in [
                    (0.9, "Small"),
                    (1.0, "Default"),
                    (1.15, "Large"),
                    (1.3, "Larger"),
                    (1.5, "Largest"),
                ] {
                    if ui
                        .add(
                            egui::Button::selectable((z - f).abs() < 0.01, name)
                                .min_size(vec2(160.0, ROW)),
                        )
                        .clicked()
                    {
                        ui.ctx().set_zoom_factor(f);
                        ui.close();
                    }
                }
                ui.label(RichText::new("Ctrl + and Ctrl − step it too").size(12.0).color(MUTED));
            });
            if menu_item(ui, if st.reduce_motion { "Allow motion" } else { "Reduce motion" }, "") {
                cx.actions.push(Action::ReduceMotion(!st.reduce_motion));
            }
        });
        ui.menu_button("Render", |ui| {
            if menu_item(ui, "Export video…", "Ctrl R") {
                st.export_open = true;
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.add(primary_button("Export")).on_hover_text("Render a video (Ctrl R)").clicked() {
                st.export_open = true;
            }
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(RichText::new(&cx.session.score_name).color(TEXT_2)).truncate(),
            );
        });
    });
}

fn transport_bar(ui: &mut Ui, cx: &mut Cx) {
    let end = cx.session.end();
    let t = cx.time;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let playing = cx.transport.is_playing();
        // Play is the one bright control here: a little wider, the icon lit.
        let (rect, resp) = ui.allocate_exact_size(vec2(40.0, ROW), Sense::click());
        let fill = if resp.is_pointer_button_down_on() {
            PRESSED
        } else if resp.hovered() {
            HOVER
        } else {
            RAISED
        };
        ui.painter().rect_filled(rect, CornerRadius::same(R_CONTROL), fill);
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(R_CONTROL),
            Stroke::new(1.0, HAIRLINE_STRONG),
            egui::StrokeKind::Inside,
        );
        icons::paint(
            ui.painter(),
            Rect::from_center_size(rect.center(), vec2(16.0, 16.0)),
            if playing { Icon::Pause } else { Icon::Play },
            TEXT,
        );
        if resp.on_hover_text(if playing { "Pause (Space)" } else { "Play (Space)" }).clicked() {
            cx.transport.toggle();
        }
        if icons::button(ui, Icon::ToStart, false, "To the start (Home)").clicked() {
            cx.transport.seek(0.0);
        }
        ui.add_space(12.0);
        ui.label(RichText::new(clock(t)).font(mono(13.0)).color(TEXT));
        ui.label(
            RichText::new(format!("/ {}", clock(cx.session.score.duration)))
                .font(mono(13.0))
                .color(MUTED),
        );
        ui.add_space(16.0);
        let looping = cx.session.looping;
        if icons::button(
            ui,
            Icon::Loop,
            looping,
            "Loop the marked region (Ctrl L). Mark it with [ and ], or shift-drag the timeline",
        )
        .clicked()
        {
            cx.session.looping = !looping;
            if !looping && cx.session.loop_range.is_none() {
                cx.session.loop_range = Some((t, (t + 8.0).min(cx.session.score.duration)));
            }
        }
        ui.add_space(4.0);
        tempo_control(ui, cx);
        ui.add_space(12.0);
        key_control(ui, cx);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let mut vol = cx.transport.volume();
            ui.spacing_mut().slider_width = 96.0;
            if ui
                .add(egui::Slider::new(&mut vol, 0.0..=1.5).show_value(false))
                .on_hover_text("Volume")
                .changed()
            {
                cx.transport.set_volume(vol);
            }
            let muted = vol <= 0.0;
            if icons::button(
                ui,
                if muted { Icon::VolumeOff } else { Icon::Volume },
                false,
                if muted { "Unmute" } else { "Mute" },
            )
            .clicked()
            {
                cx.transport.set_volume(if muted { 1.0 } else { 0.0 });
            }
            ui.add_space(12.0);
            let status = &cx.transport.audio_status;
            let (short, detail) = match status.strip_prefix("no sound: ") {
                Some(why) => ("No sound device, playing silently", Some(why)),
                None => (status.as_str(), None),
            };
            let l =
                ui.add(egui::Label::new(RichText::new(short).size(12.0).color(MUTED)).truncate());
            if let Some(d) = detail {
                l.on_hover_text(d);
            }
        });
    });
    ui.add_space(8.0);
    timeline(ui, cx, end);
}

/// Tempo as a percentage of the written one; precise values in a popup:
/// any percentage, or a target BPM.
fn tempo_control(ui: &mut Ui, cx: &mut Cx) {
    let s = &mut *cx.session;
    let pct = (s.tempo * 100.0).round() as i32;
    let r = ui
        .add(
            egui::Button::new(RichText::new(format!("{pct}%")).font(mono(12.5)))
                .min_size(vec2(64.0, ROW)),
        )
        .on_hover_text("Tempo, against the written one. Pitch stays put; exports follow");
    egui::Popup::from_toggle_button_response(&r)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(260.0);
            let written = s.written_bpm();
            let mut pct = s.tempo * 100.0;
            ui.label(RichText::new("Tempo").font(medium(13.5)));
            ui.add_space(4.0);
            ui.spacing_mut().slider_width = 236.0;
            let slider = egui::Slider::new(&mut pct, 25.0..=200.0)
                .logarithmic(true)
                .show_value(false)
                .step_by(1.0);
            if ui.add(slider).changed() {
                s.set_tempo(pct / 100.0);
            }
            ui.horizontal(|ui| {
                let mut p = s.tempo * 100.0;
                if ui
                    .add(
                        egui::DragValue::new(&mut p)
                            .range(25.0..=400.0)
                            .speed(0.5)
                            .max_decimals(1)
                            .suffix(" %"),
                    )
                    .changed()
                {
                    s.set_tempo(p / 100.0);
                }
                ui.label(RichText::new("or").color(MUTED));
                let mut bpm = written * s.tempo;
                if ui
                    .add(
                        egui::DragValue::new(&mut bpm)
                            .range(written * 0.25..=written * 4.0)
                            .speed(0.5)
                            .max_decimals(1)
                            .suffix(" BPM"),
                    )
                    .on_hover_text(format!("Written at {written:.0} BPM"))
                    .changed()
                {
                    s.set_tempo(bpm / written.max(1.0));
                }
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for p in [50, 75, 90, 100, 110, 125, 150] {
                    let on = (s.tempo * 100.0 - p as f64).abs() < 0.05;
                    if ui
                        .selectable_label(on, RichText::new(format!("{p}")).font(mono(12.0)))
                        .clicked()
                    {
                        s.set_tempo(p as f64 / 100.0);
                    }
                }
            });
        });
}

/// Transpose in semitones, from an octave and a half down to up.
fn key_control(ui: &mut Ui, cx: &mut Cx) {
    let s = &mut *cx.session;
    ui.spacing_mut().item_spacing.x = 2.0;
    if icons::sized(ui, Icon::Minus, false, "A semitone lower", 24.0).clicked() {
        s.set_transpose(s.transpose - 1);
    }
    let text = match s.transpose {
        0 => "Key".to_owned(),
        k => format!("Key {k:+}"),
    };
    // Fixed width, so the + button stays put under the pointer.
    let r = ui.add_sized(
        vec2(52.0, 24.0),
        egui::Label::new(RichText::new(text).font(mono(12.5)).color(if s.transpose == 0 {
            TEXT_2
        } else {
            TEXT
        }))
        .sense(Sense::click()),
    );
    if r.on_hover_text("Transpose, in semitones. Click to reset").clicked() {
        s.set_transpose(0);
    }
    if icons::sized(ui, Icon::Plus, false, "A semitone higher", 24.0).clicked() {
        s.set_transpose(s.transpose + 1);
    }
}

/// The piece's shape: note density as a mirrored silhouette, lit up to the
/// playhead. Bar ticks, the loop, the playhead. Drag to scrub; shift-drag
/// to mark a loop.
fn timeline(ui: &mut Ui, cx: &mut Cx, end: f64) {
    let (rect, resp) =
        ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click_and_drag());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(6), STAGE);
    let x_of = |t: f64| rect.left() + (t / end.max(1e-3)) as f32 * rect.width();
    let t_of = |x: f32| (((x - rect.left()) / rect.width()) as f64 * end).clamp(0.0, end);
    let now_x = x_of(cx.time);

    let dur = cx.session.score.duration.max(1e-3);
    let n = cx.session.density.len().max(1);
    let bw = (x_of(dur) - rect.left()) / n as f32;
    let mid = rect.center().y;
    let half = rect.height() / 2.0 - 5.0;
    let played = ACCENT.gamma_multiply(0.75);
    let ahead = Color32::from_rgb(0x4a, 0x47, 0x42);
    for (i, &d) in cx.session.density.iter().enumerate() {
        if d <= 0.0 {
            continue;
        }
        let x = rect.left() + i as f32 * bw;
        let h = (half * d.sqrt()).max(1.0);
        let color = if x + bw * 0.5 <= now_x { played } else { ahead };
        p.rect_filled(
            Rect::from_min_max(pos2(x, mid - h), pos2(x + (bw - 0.5).max(1.0), mid + h)),
            0.0,
            color,
        );
    }
    // Bar ticks, thinned so they never turn into a solid fill.
    let bars = &cx.session.bars;
    let step = (bars.len() as f32 * 8.0 / rect.width()).ceil().max(1.0) as usize;
    for &b in bars.iter().step_by(step) {
        let x = x_of(b).round() + 0.5;
        p.line_segment(
            [pos2(x, rect.top()), pos2(x, rect.top() + 4.0)],
            Stroke::new(1.0, HAIRLINE_STRONG),
        );
    }
    if let Some((a, b)) = cx.session.loop_range {
        let r = Rect::from_min_max(pos2(x_of(a), rect.top()), pos2(x_of(b), rect.bottom()));
        let on = cx.session.looping;
        p.rect_filled(r, CornerRadius::same(4), Color32::from_white_alpha(if on { 14 } else { 6 }));
        p.rect_stroke(
            r,
            CornerRadius::same(4),
            Stroke::new(1.0, if on { TEXT_2 } else { HAIRLINE_STRONG }),
            egui::StrokeKind::Inside,
        );
    }
    p.line_segment([pos2(now_x, rect.top()), pos2(now_x, rect.bottom())], Stroke::new(2.0, ACCENT));

    let shift = ui.input(|i| i.modifiers.shift);
    if let Some(pos) = resp.interact_pointer_pos() {
        if shift {
            let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
            let (a, b) = (t_of(origin.x), t_of(pos.x));
            if (a - b).abs() > 0.2 {
                cx.session.loop_range = Some((a.min(b), a.max(b)));
                cx.session.looping = true;
            }
        } else if resp.dragged() || resp.clicked() {
            cx.actions.push(Action::Seek(t_of(pos.x)));
        }
    }
    if let Some(h) = resp.hover_pos() {
        let x = h.x.clamp(rect.left(), rect.right());
        p.line_segment(
            [pos2(x, rect.top()), pos2(x, rect.bottom())],
            Stroke::new(1.0, Color32::from_white_alpha(40)),
        );
        resp.on_hover_text_at_pointer(RichText::new(clock(t_of(h.x))).font(mono(12.0)));
    }
}

fn sidebar(ui: &mut Ui, st: &mut UiState, cx: &mut Cx) {
    tracks(ui, cx);
    live_panel(ui, st, cx);
    // The essentials view picks its style on the right.
    if st.advanced {
        design_picker(ui, cx);
    }
    sound(ui, st.advanced, cx);
    ui.add_space(PAD);
}

fn tracks(ui: &mut Ui, cx: &mut Cx) {
    let s = &mut *cx.session;
    // In live mode the loaded piece isn't what's on screen.
    let rows: Vec<(usize, String, u32)> = if cx.live.active {
        Vec::new()
    } else {
        s.track_order
            .iter()
            .filter_map(|&i| s.score.tracks.get(i).map(|t| (i, t.label(i), t.note_count)))
            .collect()
    };
    ui.add_space(SECTION_ABOVE - SECTION_BELOW - GAP);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Tracks").font(medium(12.0)).color(MUTED));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.menu_button(RichText::new("Colors").size(12.0).color(TEXT_2), |ui| {
                let item = |ui: &mut Ui, text: &str, hint: &str| {
                    ui.add(egui::Button::new(text).min_size(vec2(220.0, ROW)))
                        .on_hover_text(hint)
                        .clicked()
                };
                if item(ui, "From the Design's palette", "Clear every track's own color") {
                    s.track_colors.iter_mut().for_each(|c| *c = None);
                    s.tracks_dirty = true;
                    ui.close();
                }
                if item(ui, "All in one color", "Every track in the palette's first color") {
                    let first = s
                        .design
                        .notes
                        .color
                        .palette
                        .first()
                        .copied()
                        .unwrap_or(pv_design::Color::WHITE);
                    s.track_colors.iter_mut().for_each(|c| *c = Some(first));
                    s.tracks_dirty = true;
                    ui.close();
                }
                if item(ui, "Reverse the order", "Swap who gets which palette color") {
                    s.track_order.reverse();
                    s.tracks_dirty = true;
                    ui.close();
                }
            });
            if s.solo.is_some() {
                let r = ui.add(
                    egui::Label::new(RichText::new("Clear solo").size(12.0).color(TEXT_2))
                        .sense(Sense::click()),
                );
                if r.clicked() {
                    s.solo = None;
                    s.tracks_dirty = true;
                }
            }
        });
    });
    ui.add_space(SECTION_BELOW - GAP);
    if cx.live.active {
        ui.label(RichText::new("Showing what you play").color(TEXT_2));
        return;
    }
    if rows.is_empty() {
        ui.label(RichText::new("No notes in this file").color(TEXT_2));
    }
    ui.spacing_mut().item_spacing.y = 4.0;
    for (n, (i, label, count)) in rows.into_iter().enumerate() {
        ui.horizontal(|ui| {
            ui.set_height(ROW);
            ui.spacing_mut().item_spacing.x = 4.0;
            let mut c = cx.renderer.track_color(i);
            let mut c32 = Color32::from_rgba_unmultiplied(c.0[0], c.0[1], c.0[2], c.0[3]);
            if widgets::key_swatch(ui, &mut c32, "Track color. Right-click the name to reset")
                .changed()
            {
                c.0 = c32.to_srgba_unmultiplied();
                s.track_colors[i] = Some(c);
                s.tracks_dirty = true;
            }
            ui.add_space(6.0);
            let shown = s.visible[i];
            let audible = !s.muted[i];
            let soloed = s.solo == Some(i);
            let dim = s.solo.is_some_and(|x| x != i) || (!shown && !audible);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icons::sized(
                    ui,
                    if audible { Icon::Volume } else { Icon::VolumeOff },
                    false,
                    if audible { "Mute this track" } else { "Play this track" },
                    24.0,
                )
                .clicked()
                {
                    s.muted[i] = audible;
                    s.tracks_dirty = true;
                }
                if icons::sized(
                    ui,
                    if shown { Icon::Eye } else { Icon::EyeOff },
                    false,
                    if shown { "Hide this track's notes" } else { "Show this track's notes" },
                    24.0,
                )
                .clicked()
                {
                    s.visible[i] = !shown;
                    s.tracks_dirty = true;
                }
                ui.add_space(4.0);
                ui.label(RichText::new(count.to_string()).font(mono(11.5)).color(MUTED));
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let color = if soloed {
                        TEXT
                    } else if dim {
                        MUTED
                    } else {
                        TEXT
                    };
                    let name = if soloed {
                        RichText::new(&label).font(medium(13.5))
                    } else {
                        RichText::new(&label)
                    };
                    let r = ui
                        .add(egui::Label::new(name.color(color)).sense(Sense::click()).truncate())
                        .on_hover_text(format!(
                            "{label}\n{count} notes. Click to solo ({}). Right-click to move it or reset its color",
                            n + 1
                        ));
                    if r.clicked() {
                        s.solo = if soloed { None } else { Some(i) };
                        s.tracks_dirty = true;
                    }
                    r.context_menu(|ui| {
                        if ui.button("Move up").clicked() {
                            s.move_track(i, -1);
                            ui.close();
                        }
                        if ui.button("Move down").clicked() {
                            s.move_track(i, 1);
                            ui.close();
                        }
                        ui.separator();
                        if ui.button("Reset color").clicked() {
                            s.track_colors[i] = None;
                            s.tracks_dirty = true;
                            ui.close();
                        }
                    });
                });
            });
        });
    }
    ui.spacing_mut().item_spacing.y = GAP;
}

fn live_panel(ui: &mut Ui, st: &mut UiState, cx: &mut Cx) {
    let live = &mut *cx.live;
    section_label(ui, "Live");
    ui.horizontal(|ui| {
        let text = if live.active { "Stop playing" } else { "Play live" };
        if widgets::icon_text(ui, Icon::Keys, text, live.active)
            .on_hover_text("Play a MIDI keyboard, your computer keyboard or the keys on screen, and the visuals follow. Esc leaves")
            .clicked()
        {
            cx.actions.push(Action::Live(!live.active));
        }
        if live.active {
            let rec = live.rec.recording.is_some();
            let (icon, text) = if rec {
                let secs = live.rec.now() - live.rec.recording.unwrap_or(0.0);
                (Icon::Stop, format!("{}:{:02}", (secs / 60.0) as u32, secs as u32 % 60))
            } else {
                (Icon::Record, "Record".to_owned())
            };
            if widgets::icon_text_colored(ui, icon, &text, rec, Some(NEGATIVE))
                .on_hover_text("Record what you play. It becomes the loaded piece")
                .clicked()
            {
                cx.actions.push(Action::Record(!rec));
            }
        }
    });
    ui.horizontal(|ui| {
        let connected: Vec<String> = live.connected().map(str::to_owned).collect();
        let current = match connected.as_slice() {
            [] => "No MIDI device".to_owned(),
            [one] => one.clone(),
            many => format!("{} devices", many.len()),
        };
        egui::ComboBox::from_id_salt("midi-port")
            .width(ui.available_width() - 28.0 - GAP)
            .selected_text(RichText::new(current).color(if connected.is_empty() {
                TEXT_2
            } else {
                TEXT
            }))
            .show_ui(ui, |ui| {
                if live.ports.is_empty() {
                    ui.label(RichText::new("No devices found").color(TEXT_2));
                }
                for p in &live.ports {
                    let on = live.is_connected(p);
                    if ui
                        .selectable_label(on, p)
                        .on_hover_text(if on {
                            "Click to disconnect"
                        } else {
                            "Click to connect. Several can play at once"
                        })
                        .clicked()
                    {
                        cx.actions.push(Action::LiveDevice(p.clone()));
                    }
                }
            });
        if icons::button(ui, Icon::Refresh, false, "Look for devices again").clicked() {
            live.refresh_ports();
        }
    });
    if !live.status.is_empty() {
        ui.label(RichText::new(&live.status).size(12.0).color(MUTED));
    }
    if live.active && !live.play_along {
        ui.label(
            RichText::new(format!(
                "Keys A to K play from C{}, the row above plays the black keys. Z and X change octave, Space is the pedal",
                live.octave as i32 / 12 - 1
            ))
            .size(12.0)
            .color(TEXT_2),
        );
    }
    if !st.advanced {
        return;
    }
    let mut along = live.play_along;
    if widgets::switch_row(ui, &mut along, "Play along with the piece")
        .on_hover_text("The loaded piece falls and plays while you play over it. Your keys light in a color of their own")
        .changed()
    {
        cx.actions.push(Action::PlayAlong(along));
    }
    egui::Grid::new("live-settings").num_columns(2).spacing([12.0, 4.0]).min_row_height(ROW).show(ui, |ui| {
        ui.label(RichText::new("Touch").color(TEXT_2))
            .on_hover_text("How hard you play maps to how loud it sounds. Soft suits a stiff keyboard, Hard a light one");
        let curve = live.curve();
        let name = live::VelocityCurve::ALL.iter().find(|c| c.0 == curve).map_or("", |c| c.1);
        egui::ComboBox::from_id_salt("touch").width(120.0).selected_text(name).show_ui(ui, |ui| {
            for (c, n) in live::VelocityCurve::ALL {
                if ui.selectable_label(c == curve, n).clicked() {
                    live.set_curve(c);
                }
            }
        });
        ui.end_row();
        ui.label(RichText::new("Channel").color(TEXT_2))
            .on_hover_text("For keyboards that send each zone on its own channel");
        let mask = live.channels();
        let name = if mask == u16::MAX {
            "All".to_owned()
        } else {
            format!("{}", mask.trailing_zeros() + 1)
        };
        egui::ComboBox::from_id_salt("channel").width(120.0).selected_text(name).show_ui(ui, |ui| {
            if ui.selectable_label(mask == u16::MAX, "All").clicked() {
                live.set_channels(u16::MAX);
            }
            for c in 0..16u16 {
                if ui.selectable_label(mask == 1 << c, format!("{}", c + 1)).clicked() {
                    live.set_channels(1 << c);
                }
            }
        });
        ui.end_row();
        ui.label(RichText::new("Picture").color(TEXT_2))
            .on_hover_text("Shifts the picture against the sound, for screens that lag");
        ui.horizontal(|ui| {
            ui.label(RichText::new(live::Recorder::offset_text(live.visual_offset)).font(mono(12.5)));
            if ui.button("Calibrate").clicked() {
                st.calibrate = true;
            }
        });
        ui.end_row();
    });
    let mut low = cx.transport.low_latency();
    if widgets::switch_row(ui, &mut low, "Low latency")
        .on_hover_text("A 256-sample audio buffer: about 5 ms instead of 11, with more risk of clicks on a busy machine")
        .changed()
    {
        cx.actions.push(Action::LowLatency(low));
    }
}

/// Sync picture and sound: a click every beat and a flash drawn the way
/// live notes are. The player slides until they land together.
fn calibration(ctx: &egui::Context, st: &mut UiState, cx: &mut Cx) {
    if !st.calibrate {
        if let Some(k) = st.click_on.take()
            && let Some(e) = cx.transport.engine()
        {
            e.note_off(0, k);
        }
        return;
    }
    const BEAT: f32 = 60.0 / 90.0;
    const CLICK: u8 = 96;
    let live = &mut *cx.live;
    let now = live.rec.now();
    let beat = (now / BEAT).floor() as i64;
    if st.last_beat != Some(beat) {
        st.last_beat = Some(beat);
        if let Some(e) = cx.transport.engine() {
            e.note_off(0, CLICK);
            e.note_on(0, CLICK, 110);
            st.click_on = Some(CLICK);
        }
    }
    // The flash as live notes are drawn: late by the output latency,
    // shifted by the offset being tuned.
    let lat = cx.transport.latency().unwrap_or(0.0) as f32;
    let pt = now - lat + live.visual_offset;
    let since = pt - (pt / BEAT).floor() * BEAT;
    let glow = (-since * 14.0).exp();
    let mut open = true;
    egui::Window::new("Sync picture and sound")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(400.0);
            ui.label(RichText::new("A click plays on every beat and the key below flashes. Move the slider until the flash and the click land together").color(TEXT_2));
            ui.add_space(16.0);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 96.0), Sense::hover());
            let p = ui.painter();
            p.rect_filled(r, CornerRadius::same(R_CARD), STAGE);
            let key = Rect::from_center_size(r.center(), vec2(44.0, 72.0));
            let lit = Color32::from_rgb(0xff, 0xb0, 0x70);
            let fill = Color32::from_rgb(0x2a, 0x28, 0x25).lerp_to_gamma(lit, glow);
            p.rect_filled(key, CornerRadius { nw: 2, ne: 2, sw: 6, se: 6 }, fill);
            ui.add_space(16.0);
            let mut ms = live.visual_offset * 1000.0;
            ui.horizontal(|ui| {
                ui.label(RichText::new("Later").size(12.0).color(MUTED));
                ui.spacing_mut().slider_width = 260.0;
                if ui.add(egui::Slider::new(&mut ms, -150.0..=150.0).show_value(false).step_by(1.0)).changed() {
                    live.visual_offset = ms / 1000.0;
                }
                ui.label(RichText::new("Earlier").size(12.0).color(MUTED));
            });
            ui.label(RichText::new(format!("Picture {}", live::Recorder::offset_text(live.visual_offset).to_lowercase())).font(mono(12.5)).color(TEXT));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.add(primary_button("Done")).clicked() {
                    st.calibrate = false;
                }
                if ui.button("Reset").clicked() {
                    live.visual_offset = 0.0;
                }
            });
        });
    if !open {
        st.calibrate = false;
    }
    ctx.request_repaint();
}

fn design_picker(ui: &mut Ui, cx: &mut Cx) {
    let s = &mut *cx.session;
    section_label(ui, "Design");
    let current = match &s.design_source {
        DesignSource::Builtin(id) => inspector::builtins()
            .iter()
            .find(|b| b.0 == *id)
            .map_or_else(|| (*id).to_owned(), |b| b.1.clone()),
        DesignSource::File(p) => {
            p.file_name().map_or("file".into(), |n| n.to_string_lossy().into_owned())
        }
        DesignSource::Unsaved => format!("{}, edited", s.design.meta.name),
    };
    egui::ComboBox::from_id_salt("design-pick")
        .width(ui.available_width())
        .selected_text(current)
        .show_ui(ui, |ui| {
            for (id, src) in pv_design::BUILTIN {
                let l = pv_design::from_toml(src).ok();
                let name =
                    l.as_ref().map_or_else(|| id.to_string(), |l| l.design.meta.name.clone());
                let r = ui.selectable_label(s.design_source == DesignSource::Builtin(id), name);
                let r = match l
                    .as_ref()
                    .map(|l| l.design.meta.description.clone())
                    .filter(|d| !d.is_empty())
                {
                    Some(d) => r.on_hover_text(d),
                    None => r,
                };
                if r.clicked() {
                    cx.actions.push(Action::Builtin(id));
                }
            }
        });
    ui.horizontal(|ui| {
        if widgets::icon_text(ui, Icon::Folder, "Open", false)
            .on_hover_text("Open a Design file or folder")
            .clicked()
        {
            cx.actions.push(Action::OpenDesign);
        }
        if widgets::icon_text(ui, Icon::Save, "Save as", false)
            .on_hover_text("Save this look as a Design file")
            .clicked()
        {
            cx.actions.push(Action::SaveDesign);
        }
    });
    if let DesignSource::File(p) = &s.design_source {
        ui.label(
            RichText::new("Edits to the file show up here as you save them")
                .size(12.0)
                .color(MUTED),
        )
        .on_hover_text(p.display().to_string());
    }
}

/// Width for a combo box filling the rest of a row. The box draws its
/// arrow and padding outside the width it is given, so asking for all of
/// the available width makes the panel grow a little every frame.
fn fill(ui: &Ui) -> f32 {
    (ui.available_width() - 2.0 * ui.spacing().button_padding.x - ui.spacing().icon_width - 4.0)
        .max(80.0)
}

fn sound(ui: &mut Ui, advanced: bool, cx: &mut Cx) {
    section_label(ui, "Sound");
    let font = match cx.transport.font().map(pv_audio::is_builtin) {
        Some(None) => "SoundFont",
        Some(Some(pv_audio::Builtin::Generated)) => "Synthesized piano",
        _ => "Concert grand",
    };
    ui.horizontal(|ui| {
        ui.label(RichText::new(font).color(TEXT));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if font == "SoundFont"
                && ui
                    .add(
                        egui::Label::new(RichText::new("Use built-in").size(12.0).color(TEXT_2))
                            .sense(Sense::click()),
                    )
                    .clicked()
            {
                cx.actions.push(Action::BuiltinPiano);
            }
        });
    });
    if widgets::icon_text(ui, Icon::Folder, "Load SoundFont", false)
        .on_hover_text("Any .sf2 file. Dropping one on the window works too")
        .clicked()
    {
        cx.actions.push(Action::OpenSoundFont);
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new("Playing").color(TEXT_2)).on_hover_text(
            "How the file is played. Recordings of a pianist play as recorded; notation files, with every note on the grid at one loudness, can be played with a pianist's touch",
        );
        use pv_core::perform::Mode;
        let modes = [
            (Mode::Auto, "Like a pianist", "Notation files get voicing, phrasing, timing and pedal; recordings play as recorded. Mistakes are cleaned either way"),
            (Mode::Expressive, "Always expressive", "Add expression even to recordings"),
            (Mode::Clean, "As written, cleaned", "Only fix doubled, grazed and stuck notes"),
            (Mode::Off, "Exactly the file", "Nothing changed"),
        ];
        let cur = cx.session.performance;
        let name = modes.iter().find(|m| m.0 == cur).map_or("", |m| m.1);
        let mut pick = None;
        egui::ComboBox::from_id_salt("perform").width(fill(ui)).selected_text(name).show_ui(ui, |ui| {
            for (m, n, h) in modes {
                if ui.selectable_label(m == cur, n).on_hover_text(h).clicked() {
                    pick = Some(m);
                }
            }
        });
        if let Some(m) = pick {
            let k = cx.session.expression;
            cx.session.set_performance(m, k);
        }
    });
    if advanced
        && matches!(
            cx.session.performance,
            pv_core::perform::Mode::Auto | pv_core::perform::Mode::Expressive
        )
    {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Expression").color(TEXT_2))
                .on_hover_text("How much: 100% is natural, more is more romantic");
            let mut k = cx.session.expression * 100.0;
            ui.spacing_mut().slider_width = (ui.available_width() - 88.0).max(60.0);
            let r = ui.add(egui::Slider::new(&mut k, 0.0..=150.0).step_by(5.0).suffix("%"));
            // Re-perform when the drag ends, not on every step of it.
            if r.drag_stopped() || (r.changed() && !r.dragged()) {
                let m = cx.session.performance;
                cx.session.set_performance(m, k / 100.0);
            }
        });
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new("Room").color(TEXT_2))
            .on_hover_text("The space around the piano. Exports use the same");
        let room = cx.transport.room();
        let name = pv_audio::master::Room::ALL.iter().find(|r| r.0 == room).map_or("", |r| r.1);
        egui::ComboBox::from_id_salt("room").width(fill(ui)).selected_text(name).show_ui(
            ui,
            |ui| {
                for (r, n) in pv_audio::master::Room::ALL {
                    if ui.selectable_label(r == room, n).clicked() {
                        cx.transport.set_room(r);
                    }
                }
            },
        );
    });
    if !advanced {
        return;
    }
    let mut opts = cx.transport.options();
    if widgets::switch_row(ui, &mut opts.force_piano, "Every track on piano")
        .on_hover_text("Ignore the instruments named in the file")
        .changed()
    {
        cx.transport.set_options(opts, &cx.session.score);
    }
}

/// Which key of the preview's keyboard is under `p`, if any. Black keys
/// are tested first: they sit on top.
fn key_at(p: Pos2, rect: Rect, cx: &Cx) -> Option<u8> {
    let d = cx.renderer.design();
    let kb_h = d.keyboard.height;
    let kb_y0 = if d.background.reflection.enabled { kb_h * 0.6 } else { 0.0 };
    let y = (rect.bottom() - p.y) / rect.height();
    let x = (p.x - rect.left()) / rect.width();
    if !(kb_y0..=kb_y0 + kb_h).contains(&y) {
        return None;
    }
    let keys = &cx.renderer.key_layout().keys;
    let in_black_zone = y > kb_y0 + kb_h * (1.0 - d.keyboard.black_length_ratio);
    let hit = |black: bool| {
        keys.iter()
            .position(|k| k.visible && k.black == black && (k.x0..=k.x1).contains(&x))
            .map(|i| i as u8)
    };
    if in_black_zone && let Some(k) = hit(true) {
        return Some(k);
    }
    hit(false)
}

fn preview(ui: &mut Ui, st: &mut UiState, cx: &mut Cx) {
    let full = ui.available_rect_before_wrap();
    ui.painter().rect_filled(full, 0.0, STAGE);
    // Letterbox to the export frame's shape: what's on screen is framed
    // exactly as the video will be.
    let (fw, fh) = cx.session.frame_size;
    let aspect = fw as f32 / fh.max(1) as f32;
    let margin = if cx.presentation || !st.panels { 0.0 } else { PAD };
    let avail = full.shrink(margin);
    let size = if avail.width() / avail.height().max(1.0) > aspect {
        vec2(avail.height() * aspect, avail.height())
    } else {
        vec2(avail.width(), avail.width() / aspect)
    };
    let rect = Rect::from_center_size(avail.center(), size);
    let ppp = ui.ctx().pixels_per_point();
    *cx.preview_px =
        ((size.x * ppp).round().max(1.0) as u32, (size.y * ppp).round().max(1.0) as u32);

    let resp = ui.allocate_rect(full, Sense::click_and_drag());
    if let Some(id) = cx.preview_tex {
        ui.painter().image(
            id,
            rect,
            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }
    if margin > 0.0 {
        // The frame's edge, so a black Design still shows where the video ends.
        ui.painter().rect_stroke(
            rect.expand(0.5),
            CornerRadius::ZERO,
            Stroke::new(1.0, HAIRLINE),
            egui::StrokeKind::Outside,
        );
    }
    if cx.live.active {
        // Play the keyboard with the mouse: press, slide across keys, release.
        let down = ui.input(|i| i.pointer.primary_down());
        let key =
            if down { resp.interact_pointer_pos().and_then(|p| key_at(p, rect, cx)) } else { None };
        if key != st.mouse_key {
            if let Some(k) = st.mouse_key.take() {
                cx.actions.push(Action::NoteOff(k));
            }
            if let Some(k) = key {
                cx.actions.push(Action::NoteOn(k));
            }
            st.mouse_key = key;
        }
    } else if resp.clicked() && rect.contains(resp.interact_pointer_pos().unwrap_or_default()) {
        cx.transport.toggle();
        st.hint_dismissed = true;
    }
    if resp.double_clicked() {
        cx.actions.push(Action::Presentation);
    }

    let p = ui.painter_at(full);
    if !st.hint_dismissed && !cx.presentation {
        hint(&p, rect);
    }
    toasts(&p, rect, cx);
    if st.hud {
        hud(&p, rect, cx);
    }
}

/// First run: what to do, with the keys that do it.
fn hint(p: &egui::Painter, rect: Rect) {
    let before = p.layout_no_wrap(
        "Drop a MIDI file here, or press".into(),
        FontId::proportional(13.5),
        TEXT,
    );
    let after = p.layout_no_wrap("to open one".into(), FontId::proportional(13.5), TEXT);
    let caps = ["Ctrl", "O"];
    let caps_w: f32 =
        caps.iter().map(|c| (c.len() as f32 * 7.0 + 10.0).max(20.0)).sum::<f32>() + 4.0;
    let w = 16.0 + before.size().x + 8.0 + caps_w + 8.0 + after.size().x + 16.0;
    let bg = Rect::from_center_size(pos2(rect.center().x, rect.top() + 40.0), vec2(w, 40.0));
    p.rect_filled(bg, CornerRadius::same(R_CARD), CARD.gamma_multiply(0.94));
    p.rect_stroke(
        bg,
        CornerRadius::same(R_CARD),
        Stroke::new(1.0, HAIRLINE_STRONG),
        egui::StrokeKind::Inside,
    );
    let y = bg.center().y;
    let mut x = bg.left() + 16.0;
    let bs = before.size();
    p.galley(pos2(x, y - bs.y / 2.0), before, TEXT);
    x += bs.x + 8.0;
    for c in caps {
        x += widgets::keycap(p, pos2(x, y), c) + 4.0;
    }
    x += 4.0;
    let a = after.size();
    p.galley(pos2(x, y - a.y / 2.0), after, TEXT);
}

/// Messages, newest at the bottom, on the frame's lower left.
pub(super) fn toasts(p: &egui::Painter, rect: Rect, cx: &Cx) {
    let mut y = rect.bottom() - PAD;
    for m in cx.session.messages.iter().rev().take(4) {
        let wrap = (rect.width() - 2.0 * PAD - 40.0).clamp(120.0, 520.0);
        let galley = p.layout(m.text.clone(), FontId::proportional(13.0), TEXT, wrap);
        let lead = if m.error { 16.0 } else { 0.0 };
        let r = Rect::from_min_size(
            pos2(rect.left() + PAD, y - galley.size().y - 16.0),
            galley.size() + vec2(24.0 + lead, 16.0),
        );
        p.rect_filled(r, CornerRadius::same(10), CARD.gamma_multiply(0.96));
        p.rect_stroke(
            r,
            CornerRadius::same(10),
            Stroke::new(1.0, HAIRLINE_STRONG),
            egui::StrokeKind::Inside,
        );
        if m.error {
            p.circle_filled(pos2(r.left() + 16.0, r.top() + 8.0 + 9.0), 3.5, NEGATIVE);
        }
        p.galley(r.min + vec2(12.0 + lead, 8.0), galley, TEXT);
        y = r.top() - GAP;
    }
}

fn hud(p: &egui::Painter, rect: Rect, cx: &Cx) {
    let n = cx.frame_times.len().max(1) as f32;
    let avg = cx.frame_times.iter().sum::<f32>() / n;
    let worst = cx.frame_times.iter().fold(0f32, |m, &v| m.max(v));
    let s = cx.renderer.stats();
    let lat = cx.transport.latency().map_or("none".into(), |l| format!("{:.1} ms", l * 1000.0));
    let text = format!(
        "{:>5.0} fps    {:>5.1} ms avg    {:>5.1} ms worst\n{:>5} notes  {:>5} sparking   {:>7} particles\naudio latency {lat}\n{}",
        1.0 / avg.max(1e-4),
        avg * 1000.0,
        worst * 1000.0,
        s.visible_notes,
        s.particle_notes,
        s.particle_instances,
        cx.gpu_name
    );
    let galley = p.layout_no_wrap(text, mono(11.5), TEXT_2);
    let r = Rect::from_min_size(rect.min + vec2(12.0, 12.0), galley.size() + vec2(24.0, 16.0));
    p.rect_filled(r, CornerRadius::same(R_CONTROL), CARD.gamma_multiply(0.92));
    p.rect_stroke(
        r,
        CornerRadius::same(R_CONTROL),
        Stroke::new(1.0, HAIRLINE),
        egui::StrokeKind::Inside,
    );
    p.galley(r.min + vec2(12.0, 8.0), galley, TEXT_2);
}
