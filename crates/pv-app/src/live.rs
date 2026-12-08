//! Live mode: play a MIDI keyboard (or the computer keyboard, or the mouse)
//! and the visuals respond. See docs/07-live-mode.md.
//!
//! Sound and picture take separate paths. MIDI input goes from the device
//! thread straight to the audio callback, never waiting for a UI frame;
//! the picture gets its own queue, drained each frame, and is drawn late by
//! the output latency so light and sound arrive together.

use pv_audio::LiveSender;
use pv_core::{Control, ControlKind, Note, NoteTable, Score, TrackInfo, flags, is_black_key};
use std::sync::atomic::{AtomicU8, AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Seconds of past notes kept on screen when not recording.
const KEEP: f32 = 30.0;
const SUSTAIN_PEDAL: u8 = 64;
/// How often to look for devices plugged in or pulled out.
const HOTPLUG_EVERY: Duration = Duration::from_secs(2);

/// How key velocity maps to loudness, for keyboards whose action is too
/// light or too heavy for the player.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum VelocityCurve {
    #[default]
    Linear,
    /// Light touch plays louder: for stiff keyboards.
    Soft,
    /// It takes more force to play loud: for light keyboards.
    Hard,
    /// Every note at one loudness.
    Fixed,
}

impl VelocityCurve {
    pub const ALL: [(VelocityCurve, &'static str); 4] = [
        (VelocityCurve::Linear, "As played"),
        (VelocityCurve::Soft, "Soft"),
        (VelocityCurve::Hard, "Hard"),
        (VelocityCurve::Fixed, "Fixed"),
    ];

    pub fn apply(self, v: u8) -> u8 {
        if v == 0 {
            return 0;
        }
        let x = v.min(127) as f32 / 127.0;
        let y = match self {
            VelocityCurve::Linear => return v,
            VelocityCurve::Soft => x.powf(0.6),
            VelocityCurve::Hard => x.powf(1.6),
            VelocityCurve::Fixed => 100.0 / 127.0,
        };
        (y * 127.0).round().clamp(1.0, 127.0) as u8
    }

    fn from_u8(v: u8) -> Self {
        Self::ALL.get(v as usize).map_or(Self::Linear, |c| c.0)
    }
}

/// What every device callback shares. The MIDI threads lock these briefly;
/// the audio thread never does: it only drains the queue on the far side.
struct Shared {
    audio: Mutex<Option<LiveSender>>,
    visual: Mutex<rtrb::Producer<(Instant, [u8; 3])>>,
    curve: AtomicU8,
    /// Bit n set: channel n + 1 is heard.
    channels: AtomicU16,
}

pub struct Live {
    pub active: bool,
    connections: Vec<(String, midir::MidiInputConnection<()>)>,
    pub ports: Vec<String>,
    /// Devices the player chose: reconnected whenever they reappear.
    wanted: Vec<String>,
    pub status: String,
    rx: rtrb::Consumer<(Instant, [u8; 3])>,
    shared: Arc<Shared>,
    last_poll: Instant,
    pub rec: Recorder,
    /// Octave of the computer keyboard's A key, as a MIDI C.
    pub octave: u8,
    pub velocity: u8,
    /// Keys the computer keyboard or mouse is holding, so they can be released.
    pub typed: [bool; 128],
    /// Extra delay for the picture, in seconds, from the calibration screen:
    /// covers display latency, which can't be measured from here.
    pub visual_offset: f32,
    /// Keep the loaded piece falling while you play along.
    pub play_along: bool,
}

impl Live {
    pub fn new() -> Self {
        let (tx, rx) = rtrb::RingBuffer::new(4096);
        let mut l = Self {
            active: false,
            connections: Vec::new(),
            ports: Vec::new(),
            wanted: Vec::new(),
            status: String::new(),
            rx,
            shared: Arc::new(Shared {
                audio: Mutex::new(None),
                visual: Mutex::new(tx),
                curve: AtomicU8::new(0),
                channels: AtomicU16::new(u16::MAX),
            }),
            last_poll: Instant::now(),
            rec: Recorder::new(),
            octave: 60,
            velocity: 96,
            typed: [false; 128],
            visual_offset: 0.0,
            play_along: false,
        };
        l.refresh_ports();
        l
    }

    pub fn curve(&self) -> VelocityCurve {
        VelocityCurve::from_u8(self.shared.curve.load(Ordering::Relaxed))
    }

    pub fn set_curve(&mut self, c: VelocityCurve) {
        let i = VelocityCurve::ALL.iter().position(|x| x.0 == c).unwrap_or(0);
        self.shared.curve.store(i as u8, Ordering::Relaxed);
    }

    /// Bit n set: MIDI channel n + 1 is heard.
    pub fn channels(&self) -> u16 {
        self.shared.channels.load(Ordering::Relaxed)
    }

    pub fn set_channels(&mut self, mask: u16) {
        self.shared.channels.store(mask, Ordering::Relaxed);
    }

    /// Where device input is sent to be heard: the engine's live queue,
    /// which changes whenever the audio device is reopened.
    pub fn set_audio(&mut self, audio: Option<LiveSender>) {
        if let Ok(mut a) = self.shared.audio.lock() {
            *a = audio;
        }
    }

    pub fn is_connected(&self, name: &str) -> bool {
        self.connections.iter().any(|(n, _)| n == name)
    }

    pub fn connected(&self) -> impl Iterator<Item = &str> {
        self.connections.iter().map(|(n, _)| n.as_str())
    }

    pub fn refresh_ports(&mut self) {
        self.last_poll = Instant::now();
        match midir::MidiInput::new("piano-viz") {
            Ok(mi) => {
                self.ports = mi.ports().iter().filter_map(|p| mi.port_name(p).ok()).collect();
                if self.connections.is_empty() && self.wanted.is_empty() {
                    self.status = match self.ports.len() {
                        0 => "No MIDI devices found".into(),
                        1 => "1 MIDI device".into(),
                        n => format!("{n} MIDI devices"),
                    };
                }
            }
            Err(e) => {
                self.ports.clear();
                self.status = format!("MIDI input unavailable: {e}");
            }
        }
    }

    /// Whether the app should wake up to look for devices.
    pub fn next_poll(&self) -> Option<Instant> {
        (!self.wanted.is_empty()).then(|| self.last_poll + HOTPLUG_EVERY)
    }

    /// Notice devices pulled out or plugged back in. Cheap enough to call
    /// every frame: it only looks every couple of seconds.
    pub fn poll_hotplug(&mut self) {
        if self.wanted.is_empty() || self.last_poll.elapsed() < HOTPLUG_EVERY {
            return;
        }
        self.refresh_ports();
        let gone: Vec<String> = self
            .connections
            .iter()
            .filter(|(n, _)| !self.ports.contains(n))
            .map(|(n, _)| n.clone())
            .collect();
        for name in &gone {
            if let Some(i) = self.connections.iter().position(|(n, _)| n == name) {
                let (_, c) = self.connections.remove(i);
                c.close();
            }
            self.status = format!("{name} was unplugged. It reconnects when it's back");
        }
        let back: Vec<String> = self
            .wanted
            .iter()
            .filter(|n| self.ports.contains(n) && !self.is_connected(n))
            .cloned()
            .collect();
        for name in back {
            self.open(&name);
        }
    }

    /// Devices to connect to whenever they're present, without entering
    /// live mode: how the last run's choice is put back.
    pub fn remember(&mut self, names: &[String]) {
        self.wanted = names.to_vec();
        self.last_poll = Instant::now() - HOTPLUG_EVERY;
    }

    pub fn wanted(&self) -> &[String] {
        &self.wanted
    }

    /// Connect to a device, alongside any already connected.
    pub fn connect(&mut self, name: &str) {
        if !self.wanted.iter().any(|n| n == name) {
            self.wanted.push(name.to_owned());
        }
        if !self.is_connected(name) && self.open(name) {
            self.active = true;
        }
    }

    fn open(&mut self, name: &str) -> bool {
        let shared = self.shared.clone();
        let result = (|| -> Result<_, String> {
            let mut mi = midir::MidiInput::new("piano-viz").map_err(|e| e.to_string())?;
            mi.ignore(midir::Ignore::All);
            let port = mi
                .ports()
                .into_iter()
                .find(|p| mi.port_name(p).is_ok_and(|n| n == name))
                .ok_or("the device is gone")?;
            mi.connect(
                &port,
                "piano-viz-in",
                move |_, msg, _| {
                    // Channel voice messages only; everything else is ignored.
                    if msg.len() < 2 || !matches!(msg[0] & 0xF0, 0x80 | 0x90 | 0xB0) {
                        return;
                    }
                    if shared.channels.load(Ordering::Relaxed) & (1 << (msg[0] & 0x0F)) == 0 {
                        return;
                    }
                    let mut m = [msg[0], msg[1], msg.get(2).copied().unwrap_or(0)];
                    if m[0] & 0xF0 == 0x90 {
                        m[2] = VelocityCurve::from_u8(shared.curve.load(Ordering::Relaxed))
                            .apply(m[2]);
                    }
                    let at = Instant::now();
                    if let Ok(mut a) = shared.audio.lock()
                        && let Some(a) = a.as_mut()
                    {
                        a.send(m);
                    }
                    if let Ok(mut v) = shared.visual.lock() {
                        let _ = v.push((at, m));
                    }
                },
                (),
            )
            .map_err(|e| e.to_string())
        })();
        match result {
            Ok(conn) => {
                self.connections.push((name.to_owned(), conn));
                self.status = format!("Connected to {name}");
                true
            }
            Err(e) => {
                self.status = format!("Couldn't connect to {name}: {e}");
                false
            }
        }
    }

    /// Disconnect one device and stop reconnecting it.
    pub fn disconnect(&mut self, name: &str) {
        self.wanted.retain(|n| n != name);
        if let Some(i) = self.connections.iter().position(|(n, _)| n == name) {
            let (_, c) = self.connections.remove(i);
            c.close();
            self.status = format!("Disconnected from {name}");
        }
    }

    /// Pull this frame's device input into the recorder.
    pub fn drain(&mut self) {
        while let Ok((at, m)) = self.rx.pop() {
            self.rec.midi(self.rec.at(at), m);
        }
    }

    /// Computer-keyboard key for a semitone offset from the current octave:
    /// the "musical typing" layout, white keys on the home row.
    pub fn typing_offset(key: egui::Key) -> Option<u8> {
        use egui::Key::*;
        Some(match key {
            A => 0,
            W => 1,
            S => 2,
            E => 3,
            D => 4,
            F => 5,
            T => 6,
            G => 7,
            Y => 8,
            H => 9,
            U => 10,
            J => 11,
            K => 12,
            O => 13,
            L => 14,
            P => 15,
            Semicolon => 16,
            _ => return None,
        })
    }
}

/// Turns key events into notes: held notes grow each frame, the sustain
/// pedal keeps released notes ringing, and a recording becomes an ordinary
/// score.
pub struct Recorder {
    origin: Instant,
    held: [Option<(f32, u8)>; 128],
    pedal_down: bool,
    /// Notes released under the pedal and still ringing, by index.
    ringing: Vec<usize>,
    done: Vec<Note>,
    controls: Vec<Control>,
    /// Recording start, when recording.
    pub recording: Option<f32>,
}

impl Recorder {
    fn new() -> Self {
        Self {
            origin: Instant::now(),
            held: [None; 128],
            pedal_down: false,
            ringing: Vec::new(),
            done: Vec::new(),
            controls: Vec::new(),
            recording: None,
        }
    }

    pub fn at(&self, i: Instant) -> f32 {
        i.saturating_duration_since(self.origin).as_secs_f32()
    }

    pub fn now(&self) -> f32 {
        self.at(Instant::now())
    }

    pub fn midi(&mut self, t: f32, [status, d1, d2]: [u8; 3]) {
        match status & 0xF0 {
            0x90 if d2 > 0 => self.note_on(t, d1, d2),
            0x80 | 0x90 => self.note_off(t, d1),
            0xB0 if d1 == SUSTAIN_PEDAL => self.pedal(t, d2 >= 64),
            _ => {}
        }
    }

    pub fn note_on(&mut self, t: f32, key: u8, velocity: u8) {
        let k = key as usize & 127;
        if self.held[k].is_some() {
            self.note_off(t, key);
        }
        // A re-strike ends that key's pedal ring.
        self.ringing.retain(|&i| {
            let n = &mut self.done[i];
            if n.pitch == key {
                n.sustain = (t - n.end()).max(0.0);
                false
            } else {
                true
            }
        });
        self.held[k] = Some((t, velocity.max(1)));
    }

    pub fn note_off(&mut self, t: f32, key: u8) {
        let Some((start, velocity)) = self.held[key as usize & 127].take() else { return };
        let mut f = 0;
        if is_black_key(key) {
            f |= flags::BLACK;
        }
        self.done.push(Note {
            start,
            duration: (t - start).max(0.001),
            sustain: 0.0,
            pitch: key,
            velocity,
            track: 0,
            flags: f,
        });
        if self.pedal_down {
            self.ringing.push(self.done.len() - 1);
            self.done.last_mut().unwrap().flags |= flags::PEDAL;
        }
    }

    pub fn pedal(&mut self, t: f32, down: bool) {
        if self.recording.is_some() {
            let kind = ControlKind::Controller {
                number: SUSTAIN_PEDAL,
                value: if down { 127 } else { 0 },
            };
            self.controls.push(Control { time: t as f64, channel: 0, kind });
        }
        if self.pedal_down && !down {
            for i in self.ringing.drain(..) {
                let n = &mut self.done[i];
                n.sustain = (t - n.end()).max(0.0);
            }
        }
        self.pedal_down = down;
    }

    /// Release everything (live mode off, focus lost).
    pub fn release_all(&mut self, t: f32) {
        for k in 0..128u8 {
            self.note_off(t, k);
        }
        self.pedal(t, false);
    }

    /// The notes to draw at `t`: finished ones still on screen, plus held
    /// and ringing ones extended up to `t`.
    pub fn frame(&mut self, t: f32) -> Arc<Score> {
        if self.recording.is_none() {
            // Forget what has scrolled away.
            let cutoff = t - KEEP;
            if self.done.first().is_some_and(|n| n.end() + n.sustain < cutoff)
                && self.ringing.is_empty()
            {
                self.done.retain(|n| n.end() + n.sustain >= cutoff);
            }
        }
        let mut notes: Vec<Note> = self.done.clone();
        for &i in &self.ringing {
            if let Some(n) = notes.get_mut(i) {
                n.sustain = (t - n.end()).max(0.0);
            }
        }
        for (k, h) in self.held.iter().enumerate() {
            if let Some((start, velocity)) = *h {
                notes.push(Note {
                    start,
                    duration: (t - start).max(0.001),
                    sustain: 0.0,
                    pitch: k as u8,
                    velocity,
                    track: 0,
                    flags: if is_black_key(k as u8) { flags::BLACK } else { 0 },
                });
            }
        }
        // Live input changes under the inference every frame, which would
        // make notes flicker between hands; a fixed split stays put.
        for n in &mut notes {
            if n.pitch < 60 {
                n.flags |= flags::LEFT_HAND;
            }
        }
        let count = notes.len() as u32;
        Arc::new(Score {
            notes: NoteTable::new(notes),
            tracks: vec![TrackInfo {
                name: "Live".into(),
                channel: Some(0),
                note_count: count,
                ..Default::default()
            }],
            duration: t as f64,
            ..Default::default()
        })
    }

    /// The picture offset in words: "In sync", "20 ms earlier".
    pub fn offset_text(offset: f32) -> String {
        let ms = (offset * 1000.0).round() as i32;
        match ms {
            0 => "In sync".into(),
            m if m > 0 => format!("{m} ms earlier"),
            m => format!("{} ms later", -m),
        }
    }

    /// Play-along: the loaded piece around `song_t`, falling as usual, with
    /// what the player is doing at `live_t` laid over it on a track of its
    /// own. Only a window of the piece is copied, so this stays small.
    pub fn along(&mut self, piece: &Score, song_t: f64, live_t: f32, ahead: f32) -> Arc<Score> {
        let t = song_t as f32;
        let window = piece.notes.overlapping(t - 2.0, t + ahead);
        let mut notes: Vec<Note> = piece.notes.as_slice()[window].to_vec();
        let you = piece.tracks.len().min(255) as u8;
        let shift = t - live_t;
        let mine = self.frame(live_t);
        notes.extend(mine.notes.as_slice().iter().map(|n| Note {
            start: n.start + shift,
            track: you,
            ..*n
        }));
        let mut tracks = piece.tracks.clone();
        tracks.push(TrackInfo {
            name: "You".into(),
            channel: Some(0),
            note_count: mine.notes.len() as u32,
            ..Default::default()
        });
        Arc::new(Score {
            notes: NoteTable::new(notes),
            tracks,
            tempo: piece.tempo.clone(),
            duration: piece.duration,
            ..Default::default()
        })
    }

    pub fn start_recording(&mut self) {
        let t = self.now();
        self.done.clear();
        self.ringing.clear();
        self.controls.clear();
        self.recording = Some(t);
    }

    /// Stop recording and return it as a score starting at zero.
    pub fn stop_recording(&mut self) -> Option<Score> {
        let t0 = self.recording.take()?;
        let t = self.now();
        self.release_all(t);
        let notes: Vec<Note> = self
            .done
            .iter()
            .filter(|n| n.start >= t0)
            .map(|n| Note { start: n.start - t0, ..*n })
            .collect();
        if notes.is_empty() {
            return None;
        }
        let mut controls: Vec<Control> = self
            .controls
            .iter()
            .map(|c| Control { time: (c.time - t0 as f64).max(0.0), ..*c })
            .collect();
        controls.sort_by(|a, b| a.time.total_cmp(&b.time));
        let count = notes.len() as u32;
        let end = notes.iter().map(|n| n.end() + n.sustain).fold(0.0, f32::max);
        let range =
            notes.iter().fold((127u8, 0u8), |(lo, hi), n| (lo.min(n.pitch), hi.max(n.pitch)));
        let mut score = Score {
            notes: NoteTable::new(notes),
            controls,
            tracks: vec![TrackInfo {
                name: "Live recording".into(),
                channel: Some(0),
                note_count: count,
                pitch_range: Some(range),
                instrument: Some("Acoustic Grand Piano".into()),
                ..Default::default()
            }],
            duration: end as f64 + 0.5,
            title: Some("Live recording".into()),
            ..Default::default()
        };
        score.assign_hands();
        Some(score)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_note_grows_until_released() {
        let mut r = Recorder::new();
        r.note_on(1.0, 60, 100);
        let s = r.frame(1.5);
        assert_eq!(s.notes.len(), 1);
        assert!((s.notes.as_slice()[0].duration - 0.5).abs() < 1e-6);
        r.note_off(2.0, 60);
        let s = r.frame(3.0);
        assert!((s.notes.as_slice()[0].duration - 1.0).abs() < 1e-6);
    }

    #[test]
    fn pedal_rings_until_lifted_or_restruck() {
        let mut r = Recorder::new();
        r.pedal(0.0, true);
        r.note_on(0.0, 60, 100);
        r.note_off(0.5, 60);
        let s = r.frame(1.5);
        assert!(
            (s.notes.as_slice()[0].sustain - 1.0).abs() < 1e-6,
            "rings while the pedal is down"
        );
        r.pedal(2.0, false);
        let s = r.frame(5.0);
        assert!((s.notes.as_slice()[0].sustain - 1.5).abs() < 1e-6, "frozen at pedal up");
        r.pedal(6.0, true);
        r.note_on(6.0, 62, 90);
        r.note_off(6.2, 62);
        r.note_on(7.0, 62, 90);
        let ringing =
            r.frame(7.5).notes.as_slice().iter().find(|n| n.start == 6.0).unwrap().sustain;
        assert!((ringing - 0.8).abs() < 1e-5, "re-strike cuts the ring: {ringing}");
    }

    #[test]
    fn velocity_zero_note_on_is_a_release() {
        let mut r = Recorder::new();
        r.midi(0.0, [0x90, 60, 100]);
        r.midi(0.4, [0x90, 60, 0]);
        let n = r.frame(1.0).notes.as_slice()[0];
        assert!((n.duration - 0.4).abs() < 1e-6);
    }

    #[test]
    fn recording_becomes_a_score_from_zero_that_round_trips_to_midi() {
        let mut r = Recorder::new();
        r.recording = Some(10.0);
        r.note_on(10.5, 64, 80);
        r.note_off(11.0, 64);
        r.note_on(11.0, 67, 90);
        r.note_off(11.5, 67);
        let s = r.stop_recording().unwrap();
        assert_eq!(s.notes.len(), 2);
        assert!((s.notes.as_slice()[0].start - 0.5).abs() < 1e-6);
        let back = pv_midi::parse(&pv_midi::write::score_to_smf(&s)).unwrap();
        assert_eq!(back.notes.len(), 2);
        assert_eq!(back.notes.as_slice()[1].pitch, 67);
    }

    #[test]
    fn velocity_curves_keep_order_and_range() {
        for (c, _) in VelocityCurve::ALL {
            let out: Vec<u8> = (1..=127u8).map(|v| c.apply(v)).collect();
            assert!(out.iter().all(|&v| (1..=127).contains(&v)), "{c:?}");
            assert!(out.windows(2).all(|w| w[0] <= w[1]), "{c:?} not monotonic");
            assert_eq!(c.apply(0), 0, "{c:?}: zero stays a release");
        }
        assert!(VelocityCurve::Soft.apply(40) > 40 && VelocityCurve::Hard.apply(40) < 40);
        assert_eq!(VelocityCurve::Linear.apply(73), 73);
    }

    #[test]
    fn play_along_lays_your_notes_over_the_piece_in_song_time() {
        let piece = pv_midi::parse(&pv_midi::demo::prelude()).unwrap();
        let mut r = Recorder::new();
        r.note_on(100.0, 72, 90);
        let s = r.along(&piece, 10.0, 100.5, 4.0);
        let you = piece.tracks.len() as u8;
        let mine: Vec<_> = s.notes.as_slice().iter().filter(|n| n.track == you).collect();
        assert_eq!(mine.len(), 1);
        assert!((mine[0].start - 9.5).abs() < 1e-4, "shifted into song time: {}", mine[0].start);
        assert!(s.notes.as_slice().iter().any(|n| n.track != you), "the piece is there too");
        assert!(s.notes.len() < piece.notes.len(), "only a window of the piece");
        assert_eq!(s.tracks.last().unwrap().name, "You");
    }

    #[test]
    fn empty_recording_is_none() {
        let mut r = Recorder::new();
        r.start_recording();
        assert!(r.stop_recording().is_none());
    }
}
