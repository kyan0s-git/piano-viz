//! piano-viz: the desktop app. See docs/10-ui-ux.md.

// A GUI app: no console window on Windows (release builds; debug keeps it
// for logs).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod exporter;
mod live;
mod session;
mod settings;
mod transport;
mod ui;

use anyhow::{Context, Result};
use pv_audio::SoundFont;
use pv_core::Score;
use pv_render::{FrameParams, Gpu, Renderer, wgpu};
use session::{DesignSource, Session};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use transport::Transport;
use ui::{Action, UiState};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Fullscreen, Window, WindowId};

/// Format of the preview texture: plain RGBA8. The composite shader writes
/// sRGB-encoded values itself, which is also what egui expects to sample.
const PREVIEW_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

fn main() -> Result<()> {
    let event_loop = EventLoop::new().context("could not open a window system connection")?;
    let mut app =
        App { state: None, open: std::env::args_os().nth(1).map(PathBuf::from), failed: None };
    event_loop.run_app(&mut app)?;
    if let Some(e) = app.failed {
        return Err(e);
    }
    Ok(())
}

struct App {
    state: Option<State>,
    /// A file passed on the command line.
    open: Option<PathBuf>,
    failed: Option<anyhow::Error>,
}

/// The preview: the renderer drawing into a texture that egui shows,
/// letterboxed to the export frame's shape.
struct Preview {
    renderer: Renderer,
    texture: Option<(wgpu::Texture, wgpu::TextureView)>,
    size: (u32, u32),
    tex_id: Option<egui::TextureId>,
}

pub struct State {
    window: Arc<Window>,
    gpu: Arc<Gpu>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    egui_ctx: egui::Context,
    egui_state: egui_winit::State,
    egui_renderer: egui_wgpu::Renderer,
    preview: Preview,
    session: Session,
    transport: Transport,
    ui: UiState,
    export: Option<exporter::ExportRun>,
    frame_times: Vec<f32>,
    last_frame: Instant,
    presentation: bool,
    quit: bool,
    live: live::Live,
    /// Which audio engine live input was last attached to.
    live_audio_generation: u32,
    /// What was last written to the settings file, and when.
    saved: settings::Settings,
    last_saved: Instant,
    recent: Vec<PathBuf>,
    /// A MIDI file being parsed off the UI thread: big files take seconds.
    loading: Option<(PathBuf, std::sync::mpsc::Receiver<Result<Loaded, pv_midi::MidiError>>)>,
    /// The SoundFont in use, when it isn't the built-in piano.
    soundfont: Option<PathBuf>,
    /// A SoundFont being read off the UI thread: some are hundreds of MB.
    font_loading: Option<(PathBuf, FontResult)>,
}

type FontResult = std::sync::mpsc::Receiver<Result<Arc<SoundFont>, String>>;

const DEMO_NAME: &str = "Demo — Bach, Prelude in C";

/// Whether a file's title names the piece, rather than being a sequencer's
/// placeholder ("control track", "Track 1", "Piano"...). If not, the file
/// name is the better title.
fn meaningful_title(t: &str) -> bool {
    let t = t.trim().to_lowercase();
    let generic = [
        "control track",
        "conductor track",
        "tempo track",
        "untitled",
        "piano",
        "grand piano",
        "acoustic grand piano",
        "acoustic grand",
        "midi",
        "track",
        "sequence",
        "new song",
        "song",
    ];
    let numbered = t
        .strip_prefix("track")
        .or_else(|| t.strip_prefix("untitled"))
        .is_some_and(|r| r.trim().chars().all(|c| c.is_ascii_digit()));
    t.chars().any(char::is_alphanumeric) && !generic.contains(&t.as_str()) && !numbered
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        match State::new(event_loop, self.open.take()) {
            Ok(s) => self.state = Some(s),
            Err(e) => {
                self.failed = Some(e);
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(s) = &mut self.state else { return };
        let consumed = s.egui_state.on_window_event(&s.window, &event).consumed;
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                s.config.width = size.width.max(1);
                s.config.height = size.height.max(1);
                s.surface.configure(&s.gpu.device, &s.config);
            }
            WindowEvent::DroppedFile(path) => s.open_path(&path),
            WindowEvent::RedrawRequested => {
                if let Err(e) = s.redraw() {
                    eprintln!("frame error: {e:#}");
                }
                if s.quit {
                    event_loop.exit();
                }
                // Don't request another frame from here: about_to_wait
                // decides, so a paused app goes idle.
                return;
            }
            _ => {}
        }
        let _ = consumed;
        s.window.request_redraw();
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        if let Some(s) = &mut self.state {
            s.persist(true);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(s) = &mut self.state else { return };
        s.finish_loading();
        // Redraw continuously only while something moves. Otherwise sleep
        // until input arrives or egui asked for a repaint at a set time
        // (an animation, a tooltip, a message expiring).
        let busy = s.transport.is_playing()
            || s.export.is_some()
            || !s.transport.audio_ready()
            || s.live.active;
        if busy || s.ui.repaint_now {
            s.window.request_redraw();
            event_loop.set_control_flow(ControlFlow::Poll);
            return;
        }
        let mut due = s.ui.repaint_at;
        if let Some(at) = s.live.next_poll() {
            // Look for devices plugged back in, even while idle.
            due = Some(due.map_or(at, |d| d.min(at)));
        }
        if !s.session.messages.is_empty() {
            // Messages expire on a timer egui knows nothing about.
            let soon = Instant::now() + Duration::from_millis(500);
            due = Some(due.map_or(soon, |d| d.min(soon)));
        }
        match due {
            Some(at) if Instant::now() >= at => {
                s.ui.repaint_at = None;
                s.window.request_redraw();
                event_loop.set_control_flow(ControlFlow::Poll);
            }
            Some(at) => event_loop.set_control_flow(ControlFlow::WaitUntil(at)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }
}

impl State {
    fn new(event_loop: &ActiveEventLoop, open: Option<PathBuf>) -> Result<Self> {
        let attrs = Window::default_attributes()
            .with_title("piano-viz")
            .with_inner_size(winit::dpi::LogicalSize::new(1440.0, 860.0))
            .with_min_inner_size(winit::dpi::LogicalSize::new(720.0, 480.0))
            .with_window_icon(window_icon());
        let window = Arc::new(event_loop.create_window(attrs)?);

        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle_from_env(
                Box::new(event_loop.owned_display_handle()),
            ));
        let surface = instance.create_surface(window.clone())?;
        let gpu = Arc::new(pollster::block_on(Gpu::with_instance(instance, Some(&surface)))?);
        eprintln!("GPU: {}", gpu.describe());

        let caps = surface.get_capabilities(&gpu.adapter);
        // egui wants a non-sRGB swapchain; it does its own gamma.
        let format = caps.formats.iter().copied().find(|f| !f.is_srgb()).unwrap_or(caps.formats[0]);
        let size = window.inner_size();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::AutoVsync,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            // Plain SDR: the preview is already display-encoded.
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&gpu.device, &config);

        let egui_ctx = egui::Context::default();
        ui::style(&egui_ctx);
        let egui_state = egui_winit::State::new(
            egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            Some(gpu.max_texture_size() as usize),
        );
        let egui_renderer =
            egui_wgpu::Renderer::new(&gpu.device, format, egui_wgpu::RendererOptions::default());

        // The demo stands behind the start screen so there is always a
        // score; nothing plays until asked.
        let demo = pv_midi::parse(&pv_midi::demo::prelude()).expect("demo parses");
        let session = Session::new(demo, DEMO_NAME);
        let transport = Transport::new();

        let renderer = Renderer::new(&gpu, PREVIEW_FORMAT, 16, 16, 1);
        let mut s = Self {
            window,
            gpu,
            surface,
            config,
            egui_ctx,
            egui_state,
            egui_renderer,
            preview: Preview { renderer, texture: None, size: (0, 0), tex_id: None },
            session,
            transport,
            ui: UiState::default(),
            export: None,
            frame_times: Vec::with_capacity(120),
            last_frame: Instant::now(),
            presentation: false,
            quit: false,
            live: live::Live::new(),
            loading: None,
            live_audio_generation: 0,
            saved: settings::Settings::default(),
            last_saved: Instant::now(),
            recent: Vec::new(),
            soundfont: None,
            font_loading: None,
        };
        s.restore(settings::Settings::load());
        s.preview.renderer.set_score(&s.gpu, s.session.score.clone());
        if let Some(p) = open {
            s.open_path(&p);
        }
        Ok(s)
    }

    /// Open whatever was dropped or passed in: MIDI, a Design, a SoundFont.
    fn open_path(&mut self, path: &Path) {
        let ext =
            path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        match ext.as_str() {
            "mid" | "midi" | "smf" | "kar" => {
                let (tx, rx) = std::sync::mpsc::channel();
                let p = path.to_path_buf();
                let wake = self.window.clone();
                let (mode, strength) = (self.session.performance, self.session.expression);
                std::thread::spawn(move || {
                    // Performance processing too: on a big file it takes a
                    // moment, which the UI shouldn't spend frozen.
                    let r = pv_midi::load(&p).map(|score| {
                        let (performed, report) =
                            pv_core::perform::perform(score.clone(), mode, strength);
                        Loaded { original: score, performed, report }
                    });
                    let _ = tx.send(r);
                    wake.request_redraw();
                });
                let name =
                    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.session.info(format!("Opening {name}…"));
                // A newer request replaces an older one still parsing.
                self.loading = Some((path.to_path_buf(), rx));
            }
            "toml" | "pvd" => self.session.load_design_file(path),
            "sf2" => {
                let (tx, rx) = std::sync::mpsc::channel();
                let p = path.to_path_buf();
                let wake = self.window.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(pv_audio::load_font(&p).map_err(|e| e.to_string()));
                    wake.request_redraw();
                });
                self.font_loading = Some((path.to_path_buf(), rx));
            }
            _ if path.is_dir() && path.join("design.toml").is_file() => {
                self.session.load_design_file(path)
            }
            _ => self.session.error(format!(
                "Can't open {}: expected a .mid, a Design (.pvd or .toml) or a .sf2",
                path.display()
            )),
        }
        self.ui.hint_dismissed = true;
    }

    /// Where an edited, unsaved Design is kept between runs.
    fn unsaved_design_path() -> Option<PathBuf> {
        settings::Settings::path().and_then(|p| p.parent().map(|d| d.join("design.toml")))
    }

    /// Put back what the last run left: look, sound, devices, export setup.
    fn restore(&mut self, st: settings::Settings) {
        match st.design.as_deref() {
            Some("@unsaved") => {
                if let Some(design) = Self::unsaved_design_path()
                    .and_then(|p| std::fs::read_to_string(p).ok())
                    .and_then(|t| pv_design::from_toml(&t).ok())
                {
                    self.session.set_design(design.design, DesignSource::Unsaved, None);
                }
            }
            Some(id) => match pv_design::BUILTIN.iter().find(|(b, _)| *b == id) {
                Some((b, _)) => {
                    self.session.set_design(pv_design::builtin(b), DesignSource::Builtin(b), None)
                }
                None if Path::new(id).exists() => self.session.load_design_file(Path::new(id)),
                None => {}
            },
            None => {}
        }
        // Restoring is not an edit to undo.
        self.session.commit();
        self.transport.set_volume(st.volume);
        if let Some((r, _)) = pv_audio::master::Room::ALL.get(st.room as usize) {
            self.transport.set_room(*r);
        }
        if st.low_latency {
            self.transport.set_low_latency(true, &self.session.score);
        }
        let mut opts = self.transport.options();
        opts.force_piano = st.every_track_on_piano;
        self.transport.set_options(opts, &self.session.score);
        self.session.set_performance(settings::mode_from(&st.performance), st.expression);
        self.ui.panels = st.panels;
        if !st.panels {
            self.session.info("Panels are hidden. Press \\ to show them".into());
        }
        self.ui.reduce_motion = st.reduce_motion;
        self.egui_ctx.set_zoom_factor(st.ui_scale);
        self.live.visual_offset = st.picture_offset;
        self.live.set_curve(
            live::VelocityCurve::ALL.get(st.touch as usize).map_or(Default::default(), |c| c.0),
        );
        self.live.set_channels(st.channels);
        self.live.remember(&st.devices);
        self.live.play_along = st.play_along;
        self.ui.export.apply_prefs(&st.export);
        self.ui.advanced = st.advanced;
        self.recent = st.recent.clone();
        // Last session's sound and piece, paused. Files that have gone
        // away are forgotten quietly: the start screen shows instead.
        if let Some(p) = st.soundfont.as_deref().filter(|p| p.is_file()) {
            self.open_path(p);
        }
        if let Some(p) = st.last_midi.as_deref().filter(|p| p.is_file()) {
            self.open_path(p);
        }
        self.saved = st;
        ui::set_reduce_motion(&self.egui_ctx, self.ui.reduce_motion);
    }

    fn snapshot(&self) -> settings::Settings {
        let design = match &self.session.design_source {
            DesignSource::Builtin(id) => Some((*id).to_owned()),
            DesignSource::File(p) => Some(p.display().to_string()),
            DesignSource::Unsaved => Some("@unsaved".to_owned()),
        };
        let curve = self.live.curve();
        settings::Settings {
            design,
            volume: self.transport.volume(),
            low_latency: self.transport.low_latency(),
            panels: self.ui.panels,
            reduce_motion: self.ui.reduce_motion,
            ui_scale: (self.egui_ctx.zoom_factor() * 100.0).round() / 100.0,
            picture_offset: self.live.visual_offset,
            touch: live::VelocityCurve::ALL.iter().position(|c| c.0 == curve).unwrap_or(0) as u8,
            channels: self.live.channels(),
            devices: self.live.wanted().to_vec(),
            play_along: self.live.play_along,
            every_track_on_piano: self.transport.options().force_piano,
            performance: settings::mode_name(self.session.performance).into(),
            expression: self.session.expression,
            room: pv_audio::master::Room::ALL
                .iter()
                .position(|r| r.0 == self.transport.room())
                .unwrap_or(2) as u8,
            export: self.ui.export.prefs(),
            recent: self.recent.clone(),
            last_midi: if self.ui.home {
                None
            } else {
                // While one is still opening, keep the one being opened.
                self.loading.as_ref().map(|l| l.0.clone()).or_else(|| self.ui.midi_path.clone())
            },
            soundfont: self
                .font_loading
                .as_ref()
                .map(|l| l.0.clone())
                .or_else(|| self.soundfont.clone()),
            advanced: self.ui.advanced,
        }
    }

    /// Write settings when they changed: at most every couple of seconds
    /// while running (a slider drag is one write), always on exit.
    fn persist(&mut self, now: bool) {
        let snap = self.snapshot();
        let unsaved_design = self.session.design_source == DesignSource::Unsaved;
        if snap == self.saved && !(unsaved_design && now) {
            return;
        }
        if !now && self.last_saved.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.last_saved = Instant::now();
        if unsaved_design && let Some(p) = Self::unsaved_design_path() {
            let _ = std::fs::create_dir_all(p.parent().unwrap_or(Path::new(".")));
            let _ = std::fs::write(p, pv_design::to_toml(&self.session.design));
        }
        if let Err(e) = snap.save() {
            eprintln!("could not save settings: {e}");
        }
        self.saved = snap;
    }

    /// Take a background parse's result once it is ready.
    fn finish_loading(&mut self) {
        if let Some((path, rx)) = &self.font_loading {
            match rx.try_recv() {
                Ok(Ok(font)) => {
                    let path = path.clone();
                    self.font_loading = None;
                    self.transport.set_font(font, &self.session.score);
                    let name = path.file_name().map_or_else(
                        || path.display().to_string(),
                        |n| n.to_string_lossy().into_owned(),
                    );
                    self.session.info(format!("SoundFont: {name}"));
                    self.soundfont = Some(path);
                }
                Ok(Err(e)) => {
                    self.font_loading = None;
                    self.session.error(e);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.font_loading = None,
            }
        }
        let Some((path, rx)) = &self.loading else { return };
        match rx.try_recv() {
            Ok(result) => {
                let path = path.clone();
                self.loading = None;
                self.session.messages.retain(|m| !m.text.starts_with("Opening "));
                match result {
                    Ok(loaded) => {
                        let mut st = settings::Settings {
                            recent: std::mem::take(&mut self.recent),
                            ..Default::default()
                        };
                        st.opened(&path);
                        self.recent = st.recent;
                        self.load_score(loaded, &path);
                    }
                    Err(e) => self.session.error(e.to_string()),
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.loading = None,
        }
    }

    fn load_score(&mut self, loaded: Loaded, path: &Path) {
        let Loaded { original, performed, report } = loaded;
        let name = original.title.clone().filter(|t| meaningful_title(t)).unwrap_or_else(|| {
            path.file_stem().map_or("Untitled".into(), |s| s.to_string_lossy().into_owned())
        });
        self.session.set_score(original, performed, &report, &name);
        self.preview.renderer.set_score(&self.gpu, self.session.score.clone());
        if let Some(note) = self.preview.renderer.density_note() {
            self.session.info(note);
        }
        self.transport.set_score(&self.session.score, &self.session.silenced());
        self.ui.midi_path = Some(path.to_path_buf());
        self.window.set_title(&format!("{name} — piano-viz"));
        self.ui.home = false;
    }

    /// Enter or leave live mode. Live notes rise from the keys; playback
    /// pauses; leaving restores the loaded score.
    fn set_live(&mut self, on: bool) {
        if on == self.live.active && on {
            self.session.design_dirty = true;
            return;
        }
        self.live.active = on;
        if on {
            if !self.live.play_along {
                self.transport.pause();
            }
        } else {
            let t = self.live.rec.now();
            self.live.rec.release_all(t);
            self.live.typed = [false; 128];
            if let Some(e) = self.transport.engine() {
                e.all_notes_off();
            }
            self.preview.renderer.set_score(&self.gpu, self.session.score.clone());
        }
        self.session.design_dirty = true;
    }

    fn toggle_presentation(&mut self) {
        self.presentation = !self.presentation;
        self.window.set_fullscreen(self.presentation.then_some(Fullscreen::Borderless(None)));
    }

    fn redraw(&mut self) -> Result<()> {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32();
        self.last_frame = now;
        if self.frame_times.len() == 120 {
            self.frame_times.remove(0);
        }
        self.frame_times.push(dt);

        self.transport.update(&self.session.score);
        self.session.poll_reload();
        self.session.expire_messages();
        if let Some(run) = &mut self.export {
            run.poll();
        }
        self.apply_changes();

        // Live input reaches the audio engine directly; follow it when the
        // device is reopened. Devices that come and go are picked up here.
        if self.transport.generation() != self.live_audio_generation {
            self.live_audio_generation = self.transport.generation();
            let sender = self.transport.engine().map(|e| e.live_sender());
            self.live.set_audio(sender);
        }
        self.live.poll_hotplug();

        // The picture can be shifted against the sound, from the calibration
        // screen, to make up for display latency.
        let lead = self.live.visual_offset as f64;
        let mut t = self.transport.now() + lead;
        let mut song_running = !self.live.active || self.live.play_along;
        if self.live.active {
            self.live.drain();
            // Live input is drawn late by the output latency so light and
            // sound land together; never ahead of the moment itself.
            let lat = self.transport.latency().unwrap_or(0.0) as f32;
            let now = self.live.rec.now();
            let tl = (now - lat + lead as f32).min(now);
            let score = if self.live.play_along {
                let d = &self.session.design;
                let ahead = d.layout.lookahead * 1.2 / d.camera.zoom.min(1.0) + 1.0;
                self.live.rec.along(&self.session.score, t, tl, ahead)
            } else {
                t = tl as f64;
                self.live.rec.frame(tl)
            };
            self.preview.renderer.update_score(&self.gpu, score);
        }
        song_running &= self.transport.is_playing();
        // Looping, and stopping after the end.
        if song_running {
            if let (true, Some((a, b))) = (self.session.looping, self.session.loop_range)
                && t >= b
            {
                self.transport.seek(a);
                t = a;
            } else if t >= self.session.end() {
                self.transport.pause();
                self.transport.seek(self.session.end());
                t = self.session.end();
            }
        }

        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.gpu.device, &self.config);
                return Ok(());
            }
            // Minimized or momentarily unavailable: skip this frame.
            _ => return Ok(()),
        };
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());

        // The preview renders first, into its texture; egui then shows it.
        // Paused during export, which has the GPU to itself.
        // Nothing to render behind the start screen.
        let on_home = self.ui.home && !self.live.active;
        if self.export.is_none()
            && !on_home
            && let Some((_, view)) = &self.preview.texture
        {
            self.preview.renderer.render(
                &self.gpu,
                &mut encoder,
                view,
                FrameParams { time: t, frame: 0, alpha: false },
            );
        }

        let input = self.egui_state.take_egui_input(&self.window);
        let mut actions = Vec::new();
        let mut preview_px = self.preview.size;
        let full = self.egui_ctx.clone().run_ui(input, |root| {
            let mut cx = ui::Cx {
                session: &mut self.session,
                transport: &mut self.transport,
                renderer: &self.preview.renderer,
                export: &mut self.export,
                preview_tex: self.preview.tex_id,
                preview_px: &mut preview_px,
                frame_times: &self.frame_times,
                gpu_name: self.gpu.describe(),
                presentation: self.presentation,
                actions: &mut actions,
                time: t,
                live: &mut self.live,
                recent: &self.recent,
                opening: self.loading.is_some(),
            };
            ui::draw(root, &mut self.ui, &mut cx);
        });
        self.egui_state.handle_platform_output(&self.window, full.platform_output);
        if let Some(v) = full.viewport_output.get(&egui::ViewportId::ROOT) {
            self.ui.repaint_now = v.repaint_delay.is_zero();
            self.ui.repaint_at =
                (v.repaint_delay < Duration::from_secs(3600)).then(|| now + v.repaint_delay);
        }

        let ppp = full.pixels_per_point;
        let jobs = self.egui_ctx.tessellate(full.shapes, ppp);
        for (id, deltas) in &full.textures_delta.set {
            for delta in deltas {
                self.egui_renderer.update_texture(&self.gpu.device, &self.gpu.queue, *id, delta);
            }
        }
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point: ppp,
        };
        let extra = self.egui_renderer.update_buffers(
            &self.gpu.device,
            &self.gpu.queue,
            &mut encoder,
            &jobs,
            &screen,
        );
        {
            let view = frame.texture.create_view(&Default::default());
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("egui"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.02,
                            g: 0.02,
                            b: 0.025,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            self.egui_renderer.render(&mut pass.forget_lifetime(), &jobs, &screen);
        }
        self.gpu.queue.submit(extra.into_iter().chain([encoder.finish()]));
        self.window.pre_present_notify();
        self.gpu.queue.present(frame);
        for id in &full.textures_delta.free {
            self.egui_renderer.free_texture(id);
        }

        // The preview's size follows its panel; resize for next frame.
        if preview_px != self.preview.size {
            self.resize_preview(preview_px);
        }
        if let Some(run) = &mut self.export
            && run.result.is_some()
        {
            match run.result.take().unwrap() {
                Ok(s) => self.session.info(format!(
                    "Exported {} ({:.0} s of video in {:.0} s)",
                    s.output.display(),
                    s.seconds,
                    s.elapsed.as_secs_f64()
                )),
                Err(e) if e == "export cancelled" => self.session.info("Export cancelled".into()),
                Err(e) => self.session.error(format!("Export failed: {e}")),
            }
            self.export = None;
            // This frame still showed the progress window; draw one more.
            self.ui.repaint_now = true;
        }
        for a in actions {
            self.handle(a);
        }
        self.persist(false);
        Ok(())
    }

    /// Actions from the UI, handled after the frame is drawn.
    fn handle(&mut self, action: Action) {
        match action {
            Action::OpenPath(p) => {
                if p.exists() {
                    self.open_path(&p);
                } else {
                    self.recent.retain(|r| *r != p);
                    self.session.error(format!("{} is no longer there", p.display()));
                }
            }
            Action::ReduceMotion(on) => {
                self.ui.reduce_motion = on;
                ui::set_reduce_motion(&self.egui_ctx, on);
                self.session.design_dirty = true;
            }
            Action::OpenMidi => {
                if let Some(p) =
                    rfd::FileDialog::new().add_filter("MIDI", &["mid", "midi", "kar"]).pick_file()
                {
                    self.open_path(&p);
                }
            }
            Action::OpenDesign => {
                if let Some(p) =
                    rfd::FileDialog::new().add_filter("Design", &["pvd", "toml"]).pick_file()
                {
                    self.session.load_design_file(&p);
                }
            }
            Action::SaveDesign => {
                let name = format!(
                    "{}.pvd",
                    self.session.design.meta.name.to_lowercase().replace(' ', "-")
                );
                if let Some(p) = rfd::FileDialog::new()
                    .add_filter("Design bundle, with its images", &["pvd"])
                    .add_filter("Design settings only", &["toml"])
                    .set_file_name(name)
                    .save_file()
                {
                    self.session.save_design(&p);
                }
            }
            Action::OpenSoundFont => {
                if let Some(p) =
                    rfd::FileDialog::new().add_filter("SoundFont", &["sf2"]).pick_file()
                {
                    self.open_path(&p);
                }
            }
            Action::BuiltinPiano => {
                self.font_loading = None;
                self.soundfont = None;
                self.transport.set_font(pv_audio::builtin_font(), &self.session.score);
                self.session.info("Built-in piano".into());
            }
            Action::Demo => {
                let demo = pv_midi::parse(&pv_midi::demo::prelude()).expect("demo parses");
                let (mode, k) = (self.session.performance, self.session.expression);
                self.loading = None;
                self.load_score(Loaded::new(demo, mode, k), Path::new(""));
                self.ui.midi_path = None;
                self.window.set_title("piano-viz");
            }
            Action::Home => {
                self.transport.pause();
                self.ui.home = true;
            }
            Action::Builtin(id) => {
                self.session.set_design(pv_design::builtin(id), DesignSource::Builtin(id), None);
            }
            Action::Seek(t) => self.transport.seek(t),
            Action::StartExport(job) => {
                self.transport.pause();
                self.export = Some(exporter::ExportRun::start(self.gpu.clone(), *job));
            }
            Action::Presentation => self.toggle_presentation(),
            Action::ExitPresentation => {
                if self.presentation {
                    self.toggle_presentation();
                }
            }
            Action::Quit => self.quit = true,
            Action::Live(on) => self.set_live(on),
            Action::LiveDevice(port) => {
                if self.live.is_connected(&port) {
                    self.live.disconnect(&port);
                } else {
                    if self.transport.engine().is_none() {
                        self.session.error(
                            "No sound device: the MIDI keyboard will light the keys but won't play"
                                .into(),
                        );
                    }
                    self.live.connect(&port);
                    if self.live.active {
                        self.set_live(true);
                    }
                }
            }
            Action::PlayAlong(on) => {
                self.live.play_along = on;
                if on && self.live.active {
                    self.transport.play();
                } else if self.live.active {
                    self.transport.pause();
                }
                self.session.design_dirty = true;
            }
            Action::NoteOn(key) => {
                let t = self.live.rec.now();
                self.live.rec.note_on(t, key, self.live.velocity);
                if let Some(e) = self.transport.engine() {
                    e.note_on(0, key, self.live.velocity);
                }
            }
            Action::NoteOff(key) => {
                let t = self.live.rec.now();
                self.live.rec.note_off(t, key);
                if let Some(e) = self.transport.engine() {
                    e.note_off(0, key);
                }
            }
            Action::Pedal(down) => {
                let t = self.live.rec.now();
                self.live.rec.pedal(t, down);
                if let Some(e) = self.transport.engine() {
                    e.controller(0, 64, if down { 127 } else { 0 });
                }
            }
            Action::Record(on) => {
                if on {
                    self.live.rec.start_recording();
                } else if let Some(score) = self.live.rec.stop_recording() {
                    let n = score.notes.len();
                    self.set_live(false);
                    let (mode, k) = (self.session.performance, self.session.expression);
                    let loaded = Loaded::new(score, mode, k);
                    self.load_score(loaded, Path::new("Live recording.mid"));
                    self.session.info(format!("Recorded {n} notes — scrub it, restyle it, export it, or save it from the File menu"));
                } else {
                    self.session.info("Nothing recorded".into());
                }
            }
            Action::SaveMidi => {
                let name = format!("{}.mid", self.session.score_name.replace(['/', '\\'], "-"));
                if let Some(p) = rfd::FileDialog::new()
                    .add_filter("MIDI", &["mid"])
                    .set_file_name(name)
                    .save_file()
                {
                    match std::fs::write(&p, pv_midi::write::score_to_smf(&self.session.score)) {
                        Ok(()) => self.session.info(format!("Saved {}", p.display())),
                        Err(e) => self.session.error(format!("{}: {e}", p.display())),
                    }
                }
            }
            Action::LowLatency(on) => self.transport.set_low_latency(on, &self.session.score),
        }
    }

    /// Push Design and track changes to the renderer and the audio.
    fn apply_changes(&mut self) {
        if self.session.score_dirty {
            // Same piece in a new key, tempo or performance: keep the place.
            self.session.score_dirty = false;
            let at = self.transport.now() * self.session.remap;
            let playing = self.transport.is_playing();
            self.preview.renderer.set_score(&self.gpu, self.session.score.clone());
            self.transport.set_score(&self.session.score, &self.session.silenced());
            self.transport.seek(at);
            if playing {
                self.transport.play();
            }
            self.session.remap = 1.0;
        }
        let s = &mut self.session;
        if s.design_dirty {
            s.design_dirty = false;
            // Live notes have no future to fall from: they rise from the keys.
            // Playing along, the piece falls as usual.
            let mut d = s.design.clone();
            if self.live.active && !self.live.play_along {
                d.layout.direction = pv_design::Direction::Up;
            }
            // Reduced motion: the picture holds still. Exports still follow
            // the Design, since they're made for someone else to watch.
            if self.ui.reduce_motion {
                d.camera.shake.enabled = false;
                d.camera.drift.enabled = false;
            }
            let warnings = self.preview.renderer.set_design(&self.gpu, &d, s.bundle_dir.as_deref());
            for w in warnings {
                s.error(w);
            }
            s.tracks_dirty = true;
        }
        if s.tracks_dirty {
            s.tracks_dirty = false;
            if self.live.active && self.live.play_along {
                let mut shown = s.shown();
                shown.push(true);
                self.preview.renderer.set_track_visibility(&self.gpu, &shown);
            } else if self.live.active {
                self.preview.renderer.set_track_visibility(&self.gpu, &[true]);
            } else {
                self.preview.renderer.set_track_visibility(&self.gpu, &s.shown());
            }
            if !self.live.active {
                self.preview.renderer.set_track_order(&self.gpu, &s.track_order);
            }
            self.preview.renderer.set_track_colors(&self.gpu, &s.track_colors);
            self.transport.set_muted(&s.silenced());
        }
    }

    fn resize_preview(&mut self, (w, h): (u32, u32)) {
        self.preview.size = (w, h);
        if w < 8 || h < 8 {
            self.preview.texture = None;
            return;
        }
        let texture = self.gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("preview"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: PREVIEW_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        match self.preview.tex_id {
            Some(id) => self.egui_renderer.update_egui_texture_from_wgpu_texture(
                &self.gpu.device,
                &view,
                wgpu::FilterMode::Linear,
                id,
            ),
            None => {
                self.preview.tex_id = Some(self.egui_renderer.register_native_texture(
                    &self.gpu.device,
                    &view,
                    wgpu::FilterMode::Linear,
                ))
            }
        }
        // Supersample the preview only when it's small enough to afford.
        let ss = if w * h <= 1280 * 720 { 2 } else { 1 };
        self.preview.renderer.resize(&self.gpu, w, h, ss);
        self.preview.texture = Some((texture, view));
    }
}

/// The app icon, for the title bar and task switcher.
fn window_icon() -> Option<winit::window::Icon> {
    let (w, h, rgba) =
        pv_render::decode_image(include_bytes!("../../../packaging/icons/piano-viz-64.png"))
            .ok()?;
    winit::window::Icon::from_rgba(rgba, w, h).ok()
}

/// A piece as parsed and as performed, ready to load.
struct Loaded {
    original: Score,
    performed: Score,
    report: pv_core::perform::Report,
}

impl Loaded {
    fn new(original: Score, mode: pv_core::perform::Mode, strength: f32) -> Self {
        let (performed, report) = pv_core::perform::perform(original.clone(), mode, strength);
        Self { original, performed, report }
    }
}

#[cfg(test)]
mod tests {
    use super::meaningful_title;

    #[test]
    fn placeholder_titles_give_way_to_the_file_name() {
        for t in ["control track", "Track 1", "  ", "Piano", "untitled 3", "---"] {
            assert!(!meaningful_title(t), "{t:?}");
        }
        for t in ["Clair de lune", "Prelude in C major, BWV 846", "Track and Field Rag"] {
            assert!(meaningful_title(t), "{t:?}");
        }
    }
}
