//! Turning a score into synth calls at the right sample.
//!
//! The event list is built once per score and sample rate. Playing it is a
//! forward cursor walk; seeking is a binary search plus a "chase" of the
//! controllers set before the seek point (pedal, program, bend), computed
//! off the audio thread and sent along with the seek.

use pv_core::{ControlKind, Score, flags};
use rustysynth::Synthesizer;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    Program { channel: u8, program: u8 },
    Controller { channel: u8, number: u8, value: u8 },
    PitchBend { channel: u8, value: i16 },
    NoteOff { channel: u8, key: u8 },
    NoteOn { channel: u8, key: u8, velocity: u8, track: u8 },
}

impl EventKind {
    /// Same-sample ordering: setup first, then releases before strikes, so
    /// a key released and re-struck on one sample re-sounds.
    fn rank(&self) -> u8 {
        match self {
            Self::Program { .. } => 0,
            Self::Controller { .. } => 1,
            Self::PitchBend { .. } => 2,
            Self::NoteOff { .. } => 3,
            Self::NoteOn { .. } => 4,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    /// Song position in samples at 1x speed.
    pub sample: u64,
    pub kind: EventKind,
}

#[derive(Clone, Copy, Debug)]
pub struct SequenceOptions {
    /// Ignore program changes so every part plays on the piano. The right
    /// default for a piano visualizer; off to hear a GM file as authored.
    pub force_piano: bool,
    /// Drop channel 10 percussion, which would otherwise play as piano notes
    /// on a font with no drum kit.
    pub skip_percussion: bool,
}

impl Default for SequenceOptions {
    fn default() -> Self {
        Self { force_piano: true, skip_percussion: true }
    }
}

pub struct Sequence {
    pub events: Vec<Event>,
    pub sample_rate: u32,
    /// Last event, in samples.
    pub end: u64,
}

impl Sequence {
    pub fn new(score: &Score, sample_rate: u32, opts: SequenceOptions) -> Self {
        let sr = sample_rate as f64;
        let at = |t: f64| (t.max(0.0) * sr).round() as u64;
        let mut events = Vec::with_capacity(score.notes.len() * 2 + score.controls.len());
        for c in &score.controls {
            let channel = c.channel & 15;
            let kind = match c.kind {
                ControlKind::Program(_) if opts.force_piano => continue,
                // Bank select would move a forced piano off bank 0.
                ControlKind::Controller { number: 0 | 32, .. } if opts.force_piano => continue,
                ControlKind::Program(program) => EventKind::Program { channel, program },
                ControlKind::Controller { number, value } => {
                    EventKind::Controller { channel, number, value }
                }
                ControlKind::PitchBend(value) => EventKind::PitchBend { channel, value },
            };
            events.push(Event { sample: at(c.time), kind });
        }
        for n in score.notes.as_slice() {
            if opts.skip_percussion && n.has(flags::PERCUSSION) {
                continue;
            }
            let channel = n.channel();
            events.push(Event {
                sample: at(n.start as f64),
                kind: EventKind::NoteOn {
                    channel,
                    key: n.pitch,
                    velocity: n.velocity.max(1),
                    track: n.track,
                },
            });
            events.push(Event {
                sample: at(n.end() as f64),
                kind: EventKind::NoteOff { channel, key: n.pitch },
            });
        }
        events.sort_by_key(|e| (e.sample, e.kind.rank()));
        let events = concert_pedals(events);
        let end = events.last().map_or(0, |e| e.sample);
        Self { events, sample_rate, end }
    }

    /// Index of the first event at or after `sample`.
    pub fn index_at(&self, sample: u64) -> usize {
        self.events.partition_point(|e| e.sample < sample)
    }

    /// Controller state in effect just before `sample`, to restore on seek.
    pub fn chase(&self, sample: u64) -> Chase {
        let mut c = Chase::default();
        for e in &self.events[..self.index_at(sample)] {
            match e.kind {
                EventKind::Program { channel, program } => {
                    c.program[channel as usize] = program as i8
                }
                EventKind::Controller { channel, number, value }
                    if (number as usize) < CHASED_CCS =>
                {
                    c.cc[channel as usize][number as usize] = value as i8
                }
                EventKind::PitchBend { channel, value } => c.bend[channel as usize] = value,
                _ => {}
            }
        }
        c
    }
}

const SOSTENUTO: u8 = 66;
const UNA_CORDA: u8 = 67;
/// The soft pedal shifts the hammers so each strikes fewer strings, with a
/// less worn part of its felt: a little quieter, a little darker. Scaling
/// the velocity does both, since softer layers are darker.
const UNA_CORDA_VELOCITY: f32 = 0.78;

/// The two pedals a concert grand has that the synth doesn't: una corda
/// (CC 67) and sostenuto (CC 66, which sustains only the keys held when it
/// went down). Both are applied here, once, to the event list.
fn concert_pedals(events: Vec<Event>) -> Vec<Event> {
    let uses = |n: u8| {
        events.iter().any(|e| matches!(e.kind, EventKind::Controller { number, .. } if number == n))
    };
    if !uses(SOSTENUTO) && !uses(UNA_CORDA) {
        return events;
    }
    let mut out = Vec::with_capacity(events.len());
    let mut soft = [false; 16];
    let mut sost = [false; 16];
    // Per channel and key: physically held, captured by the sostenuto,
    // and a release waiting for the sostenuto to lift.
    let mut held = [[false; 128]; 16];
    let mut captured = [[false; 128]; 16];
    let mut deferred = [[false; 128]; 16];
    for mut e in events {
        match &mut e.kind {
            EventKind::Controller { channel, number, value } => {
                let ch = *channel as usize & 15;
                if *number == UNA_CORDA {
                    soft[ch] = *value >= 64;
                } else if *number == SOSTENUTO {
                    let down = *value >= 64;
                    if down && !sost[ch] {
                        captured[ch] = held[ch];
                    } else if !down && sost[ch] {
                        for k in 0..128 {
                            if deferred[ch][k] && !held[ch][k] {
                                out.push(Event {
                                    sample: e.sample,
                                    kind: EventKind::NoteOff { channel: ch as u8, key: k as u8 },
                                });
                            }
                        }
                        captured[ch] = [false; 128];
                        deferred[ch] = [false; 128];
                    }
                    sost[ch] = down;
                }
            }
            EventKind::NoteOn { channel, key, velocity, .. } => {
                let ch = *channel as usize & 15;
                held[ch][*key as usize & 127] = true;
                if soft[ch] {
                    *velocity = ((*velocity as f32 * UNA_CORDA_VELOCITY).round() as u8).max(1);
                }
            }
            EventKind::NoteOff { channel, key } => {
                let (ch, k) = (*channel as usize & 15, *key as usize & 127);
                held[ch][k] = false;
                if sost[ch] && captured[ch][k] {
                    deferred[ch][k] = true;
                    continue;
                }
            }
            _ => {}
        }
        out.push(e);
    }
    out
}

/// Controllers 0-119 are state; 120+ are channel-mode commands (all notes
/// off, reset), which must not be replayed.
const CHASED_CCS: usize = 120;

/// Per-channel controller state. -1 means never set. Plain data, so it
/// travels to the audio thread by value with no allocation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chase {
    pub program: [i8; 16],
    pub cc: [[i8; CHASED_CCS]; 16],
    pub bend: [i16; 16],
}

impl Default for Chase {
    fn default() -> Self {
        Self { program: [-1; 16], cc: [[-1; CHASED_CCS]; 16], bend: [0; 16] }
    }
}

/// 256 tracks' worth of mute bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrackMask(pub [u64; 4]);

impl TrackMask {
    pub fn from_muted(muted: &[bool]) -> Self {
        let mut m = Self::default();
        for (i, _) in muted.iter().enumerate().filter(|(_, m)| **m).take(256) {
            m.0[i / 64] |= 1 << (i % 64);
        }
        m
    }

    #[inline]
    pub fn contains(&self, track: u8) -> bool {
        self.0[track as usize / 64] & (1 << (track % 64)) != 0
    }
}

/// Plays a [`Sequence`] into a synthesizer. Owned by whoever drives the
/// synth: the audio callback, or the offline renderer.
#[derive(Clone, Debug)]
pub struct Player {
    cursor: usize,
    /// Song position in samples at 1x speed, fractional so non-1x speeds
    /// don't accumulate rounding.
    position: f64,
    pub muted: TrackMask,
    pub speed: f64,
    /// Velocity remapping applied to every note-on (identity by default).
    pub velocity: [u8; 128],
}

impl Default for Player {
    fn default() -> Self {
        Self {
            cursor: 0,
            position: 0.0,
            muted: TrackMask::default(),
            speed: 1.0,
            velocity: crate::tone::velocity_table(1.0),
        }
    }
}

impl Player {
    /// A player that remaps note-on velocities through `velocity`.
    pub fn with_velocity(velocity: [u8; 128]) -> Self {
        Self { velocity, ..Self::default() }
    }

    pub fn position(&self) -> u64 {
        self.position as u64
    }

    /// Jump to `sample`: silence everything, restore controllers, resume.
    /// Notes already sounding at the seek point are not re-struck.
    pub fn seek(&mut self, seq: &Sequence, synth: &mut Synthesizer, sample: u64, chase: &Chase) {
        synth.note_off_all(true);
        synth.reset_all_controllers();
        for ch in 0..16 {
            let c = ch as i32;
            if chase.program[ch] >= 0 {
                synth.process_midi_message(c, 0xC0, chase.program[ch] as i32, 0);
            }
            for (num, &v) in chase.cc[ch].iter().enumerate() {
                if v >= 0 {
                    synth.process_midi_message(c, 0xB0, num as i32, v as i32);
                }
            }
            let b = chase.bend[ch] as i32 + 8192;
            synth.process_midi_message(c, 0xE0, b & 127, b >> 7);
        }
        self.cursor = seq.index_at(sample);
        self.position = sample as f64;
    }

    /// Render `left.len()` output samples, applying every event that falls
    /// inside them. Events land on the synth's internal block boundary
    /// (64 samples, 1.3 ms at 48 kHz) — far below what's audible.
    pub fn render(
        &mut self,
        seq: &Sequence,
        synth: &mut Synthesizer,
        left: &mut [f32],
        right: &mut [f32],
    ) {
        let n = left.len();
        let mut done = 0;
        while done < n {
            // Output samples until the next event, at the current speed.
            let next = seq.events.get(self.cursor).map_or(f64::INFINITY, |e| e.sample as f64);
            let until = ((next - self.position) / self.speed).ceil().max(0.0);
            let chunk = (until as usize).min(n - done);
            if chunk > 0 {
                synth.render(&mut left[done..done + chunk], &mut right[done..done + chunk]);
                done += chunk;
                self.position += chunk as f64 * self.speed;
            }
            while let Some(e) = seq.events.get(self.cursor) {
                if e.sample as f64 > self.position {
                    break;
                }
                self.apply(synth, e.kind);
                self.cursor += 1;
            }
        }
    }

    fn apply(&self, synth: &mut Synthesizer, kind: EventKind) {
        match kind {
            EventKind::NoteOn { channel, key, velocity, track } => {
                // Muted tracks still get their note-offs, so muting mid-note
                // never leaves a key stuck.
                if !self.muted.contains(track) {
                    synth.note_on(
                        channel as i32,
                        key as i32,
                        self.velocity[velocity as usize & 127] as i32,
                    );
                }
            }
            EventKind::NoteOff { channel, key } => synth.note_off(channel as i32, key as i32),
            EventKind::Controller { channel, number, value } => {
                synth.process_midi_message(channel as i32, 0xB0, number as i32, value as i32)
            }
            EventKind::Program { channel, program } => {
                synth.process_midi_message(channel as i32, 0xC0, program as i32, 0)
            }
            EventKind::PitchBend { channel, value } => {
                let v = value as i32 + 8192;
                synth.process_midi_message(channel as i32, 0xE0, v & 127, v >> 7)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(sample: u64, key: u8, velocity: u8) -> Event {
        Event { sample, kind: EventKind::NoteOn { channel: 0, key, velocity, track: 0 } }
    }
    fn off(sample: u64, key: u8) -> Event {
        Event { sample, kind: EventKind::NoteOff { channel: 0, key } }
    }
    fn cc(sample: u64, number: u8, value: u8) -> Event {
        Event { sample, kind: EventKind::Controller { channel: 0, number, value } }
    }
    fn off_at(events: &[Event], key: u8) -> Vec<u64> {
        events
            .iter()
            .filter(|e| matches!(e.kind, EventKind::NoteOff { key: k, .. } if k == key))
            .map(|e| e.sample)
            .collect()
    }

    #[test]
    fn sostenuto_holds_only_the_keys_down_when_it_was_pressed() {
        // C held, sostenuto down, C released, E played and released, pedal up.
        let ev = concert_pedals(vec![
            on(0, 60, 80),
            cc(10, SOSTENUTO, 127),
            off(20, 60),
            on(30, 64, 80),
            off(40, 64),
            cc(100, SOSTENUTO, 0),
        ]);
        assert_eq!(off_at(&ev, 60), vec![100], "the captured C rings until the pedal lifts");
        assert_eq!(off_at(&ev, 64), vec![40], "E, struck after, is not sustained");
    }

    #[test]
    fn a_captured_key_still_held_at_release_keeps_its_own_note_off() {
        let ev = concert_pedals(vec![
            on(0, 60, 80),
            cc(10, SOSTENUTO, 127),
            off(20, 60),
            on(25, 60, 80),
            cc(50, SOSTENUTO, 0),
            off(90, 60),
        ]);
        assert_eq!(off_at(&ev, 60), vec![90]);
    }

    #[test]
    fn una_corda_softens_notes_struck_while_down() {
        let ev = concert_pedals(vec![
            on(0, 60, 100),
            cc(5, UNA_CORDA, 127),
            on(10, 62, 100),
            cc(15, UNA_CORDA, 0),
            on(20, 64, 100),
        ]);
        let vels: Vec<u8> = ev
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::NoteOn { velocity, .. } => Some(velocity),
                _ => None,
            })
            .collect();
        assert_eq!(vels, vec![100, 78, 100]);
    }

    #[test]
    fn files_without_these_pedals_pass_through_unchanged() {
        let ev = vec![on(0, 60, 80), cc(5, 64, 127), off(10, 60), cc(20, 64, 0)];
        assert_eq!(concert_pedals(ev.clone()), ev);
    }
}
