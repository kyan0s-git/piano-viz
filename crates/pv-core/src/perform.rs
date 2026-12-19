//! Performance processing on import: tidying a file's mistakes, and giving
//! a mechanical file the touch of a pianist.
//!
//! A MIDI file is either a performance (a recording from a digital piano,
//! or a Disklavier, where timing and dynamics are already a person's) or a
//! transcription of the notation: every note of a chord at the same tick,
//! every beat exactly on the grid, the same velocity for a whole passage,
//! and no pedal. The first kind is left as played apart from cleaning. The
//! second is played the way the conventions of performance practice say a
//! good pianist would:
//!
//! - **Voicing**: the melody above the accompaniment, the bass line under
//!   it, inner voices quieter than both.
//! - **Phrasing**: each phrase rises toward its high point and relaxes at
//!   its end; higher melody notes carry a little more weight.
//! - **Metre**: downbeats a shade stronger than offbeats.
//! - **Timing**: the melody a hair ahead of its accompaniment, breath at
//!   the ends of phrases, a broadening final cadence, and the small
//!   unevenness of a hand rather than a clock.
//! - **Articulation**: melodic steps joined legato, as fingers overlap.
//! - **Pedal**: where the file has none and the texture wants it, legato
//!   pedalling changed with the harmony.
//!
//! Everything is deterministic and scaled by one strength, so a file sounds
//! the same each time and can be dialled from literal to expressive. Each
//! rule's size comes from what performance studies measure in recordings,
//! and `examples/perform_eval.rs` in pv-midi scores the result against
//! real pianists on the MAESTRO set.

use crate::{Control, ControlKind, Note, NoteTable, Score, flags};

/// What processing to apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    /// As in the file.
    Off,
    /// Remove mistakes only.
    Clean,
    /// Clean every file; play mechanical ones expressively.
    #[default]
    Auto,
    /// Clean, and play expressively even if the file is a performance.
    Expressive,
}

/// What [`perform`] found and did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// The file looked like notation rather than a performance.
    pub mechanical: bool,
    pub removed_duplicates: usize,
    pub removed_ghosts: usize,
    pub shortened_stuck: usize,
    pub expressive: bool,
    pub added_pedal: bool,
}

impl Report {
    /// One line for the user, when anything was done.
    pub fn summary(&self) -> Option<String> {
        let mut parts = Vec::new();
        if self.expressive {
            let what = if self.added_pedal {
                "voicing, phrasing, timing and pedal"
            } else {
                "voicing, phrasing and timing"
            };
            parts.push(if self.mechanical {
                format!("The file was mechanical, so it's played with expression: {what}")
            } else {
                format!("Played with added expression: {what}")
            });
        }
        let fixed = self.removed_duplicates + self.removed_ghosts + self.shortened_stuck;
        if fixed > 0 {
            let mut f = Vec::new();
            if self.removed_duplicates > 0 {
                f.push(format!("{} doubled notes", self.removed_duplicates));
            }
            if self.removed_ghosts > 0 {
                f.push(format!("{} accidental grazes", self.removed_ghosts));
            }
            if self.shortened_stuck > 0 {
                f.push(format!("{} stuck notes", self.shortened_stuck));
            }
            parts.push(format!("Fixed {}", f.join(", ")));
        }
        (!parts.is_empty()).then(|| parts.join(". "))
    }
}

/// How a file was made, from its notes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Analysis {
    /// Share of onsets exactly on a 1/48-beat grid (notation: ~1; a
    /// performance: ~0.2, which is chance).
    pub on_grid: f64,
    /// Typical velocity spread within a couple of seconds (notation: 0).
    pub local_velocity_spread: f64,
    /// Share of chords whose notes start on the same millisecond.
    pub synchronous_chords: f64,
    pub has_pedal: bool,
    pub mechanical: bool,
}

const CHORD_WINDOW: f32 = 0.03;

pub fn analyze(score: &Score) -> Analysis {
    let notes: Vec<&Note> = playable(score).collect();
    if notes.len() < 8 {
        return Analysis::default();
    }
    let on_grid = notes
        .iter()
        .filter(|n| {
            let b = score.tempo.beats(n.start as f64) * 48.0;
            (b - b.round()).abs() < 0.1
        })
        .count() as f64
        / notes.len() as f64;

    // Velocity spread in two-second windows, median across windows.
    let mut spreads = Vec::new();
    let mut i = 0;
    while i < notes.len() {
        let t0 = notes[i].start;
        let mut j = i;
        while j < notes.len() && notes[j].start < t0 + 2.0 {
            j += 1;
        }
        if j - i >= 4 {
            let v: Vec<f64> = notes[i..j].iter().map(|n| n.velocity as f64).collect();
            let m = v.iter().sum::<f64>() / v.len() as f64;
            spreads.push((v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / v.len() as f64).sqrt());
        }
        i = j.max(i + 1);
    }
    spreads.sort_by(|a, b| a.total_cmp(b));
    let local_velocity_spread = spreads.get(spreads.len() / 2).copied().unwrap_or(0.0);

    let (mut chords, mut sync) = (0usize, 0usize);
    for g in groups(&notes) {
        if g.len() >= 2 {
            chords += 1;
            let first = g[0].start;
            if g.iter().all(|n| (n.start - first).abs() < 0.001) {
                sync += 1;
            }
        }
    }
    let synchronous_chords = if chords == 0 { 0.0 } else { sync as f64 / chords as f64 };
    let has_pedal = score
        .controls
        .iter()
        .any(|c| matches!(c.kind, ControlKind::Controller { number: 64, value } if value >= 64));
    // A velocity that never varies within two seconds is no human's
    // playing, whatever the timing (ornaments and tuplets can pull notation
    // off the grid). Otherwise: on the grid, and flat or lock-step.
    let mechanical = local_velocity_spread < 1.0
        || (on_grid > 0.8 && (local_velocity_spread < 4.0 || synchronous_chords > 0.9));
    Analysis { on_grid, local_velocity_spread, synchronous_chords, has_pedal, mechanical }
}

fn playable(score: &Score) -> impl Iterator<Item = &Note> {
    score.notes.as_slice().iter().filter(|n| !n.has(flags::PERCUSSION))
}

/// Runs of notes struck together, in start order.
fn groups<'a>(notes: &'a [&'a Note]) -> Vec<&'a [&'a Note]> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < notes.len() {
        let t = notes[i].start;
        let mut j = i + 1;
        while j < notes.len() && notes[j].start - t < CHORD_WINDOW {
            j += 1;
        }
        out.push(&notes[i..j]);
        i = j;
    }
    out
}

/// Apply `mode` to a freshly loaded score. `strength` scales the expressive
/// rules, 1.0 being a natural performance.
pub fn perform(mut score: Score, mode: Mode, strength: f32) -> (Score, Report) {
    let mut report = Report::default();
    if mode == Mode::Off {
        return (score, report);
    }
    let analysis = analyze(&score);
    report.mechanical = analysis.mechanical;
    let mut notes = score.notes.as_slice().to_vec();
    clean(&mut notes, &mut report);

    // Black MIDI is mechanical by nature and not meant as a piano
    // performance: clean it, leave it be.
    let dense = notes.len() > 200_000;
    let express = !dense
        && match mode {
            Mode::Expressive => true,
            Mode::Auto => analysis.mechanical,
            _ => false,
        };
    let strength = strength.clamp(0.0, 2.0);
    if express && strength > 0.0 && notes.len() >= 8 {
        report.expressive = true;
        let roles = roles(&notes);
        let phrases = phrases(&notes, &roles, &score);
        shape_dynamics(&mut notes, &roles, &phrases, &score, strength);
        articulate(&mut notes, &roles);
        if !analysis.has_pedal && wants_pedal(&notes) {
            score.controls.extend(pedal(&notes, &score));
            report.added_pedal = true;
        }
        let warp = Warp::new(&phrases, &score, strength);
        lead_and_unevenness(&mut notes, &roles, strength);
        for n in &mut notes {
            let (s, e) = (warp.map(n.start as f64), warp.map(n.end() as f64));
            n.start = s as f32;
            n.duration = ((e - s) as f32).max(0.001);
            n.sustain = 0.0;
        }
        for c in &mut score.controls {
            c.time = warp.map(c.time);
        }
        score.controls.sort_by(|a, b| a.time.total_cmp(&b.time));
        score.duration = warp.map(score.duration);
        // The pedal moved with the music: re-derive the notes it sustains.
        crate::pedal::apply(&mut notes, &score.controls, score.duration);
    }
    score.notes = NoteTable::new(notes);
    (score, report)
}

// ── Cleaning ──────────────────────────────────────────────────────────────

fn clean(notes: &mut Vec<Note>, report: &mut Report) {
    // A key struck twice within 5 ms is one strike recorded twice: keep the
    // louder. (The first one has usually been cut to nothing by the second.)
    notes.sort_by(|a, b| {
        (a.channel(), a.pitch).cmp(&(b.channel(), b.pitch)).then(a.start.total_cmp(&b.start))
    });
    let mut keep = vec![true; notes.len()];
    for i in 1..notes.len() {
        let (a, b) = (&notes[i - 1], &notes[i]);
        if a.channel() == b.channel()
            && a.pitch == b.pitch
            && b.start - a.start < 0.005
            && keep[i - 1]
        {
            let loser = if a.velocity >= b.velocity { i } else { i - 1 };
            keep[loser] = false;
            report.removed_duplicates += 1;
        }
    }
    // A brush of a key so light and short it's no note at all: below the
    // threshold where a piano would even sound.
    for (k, n) in keep.iter_mut().zip(notes.iter()) {
        if *k && n.duration < 0.02 && n.velocity < 12 && !n.has(flags::PERCUSSION) {
            *k = false;
            report.removed_ghosts += 1;
        }
    }
    let mut i = 0;
    notes.retain(|_| {
        i += 1;
        keep[i - 1]
    });
    // A key left down for most of a minute among notes a second long was a
    // lost note-off. End it when its string would have died away.
    let mut durs: Vec<f32> = notes.iter().map(|n| n.duration).collect();
    durs.sort_by(|a, b| a.total_cmp(b));
    let typical = durs.get(durs.len() / 2).copied().unwrap_or(1.0);
    for n in notes.iter_mut() {
        if n.duration > 30.0 && n.duration > typical * 40.0 {
            n.duration = crate::ring_seconds(n.pitch).max(typical);
            report.shortened_stuck += 1;
        }
    }
    notes.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.pitch.cmp(&b.pitch)));
}

// ── Voices ────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Role {
    Melody,
    Bass,
    Inner,
}

/// Melody: the top note struck by the right hand at each moment. Bass: the
/// bottom note struck by the left. Everything else is inner voice.
fn roles(notes: &[Note]) -> Vec<Role> {
    let mut roles = vec![Role::Inner; notes.len()];
    let mut i = 0;
    while i < notes.len() {
        let t = notes[i].start;
        let mut j = i;
        while j < notes.len() && notes[j].start - t < CHORD_WINDOW {
            j += 1;
        }
        let left = |k: &usize| notes[*k].has(flags::LEFT_HAND);
        let top = (i..j).filter(|k| !left(k)).max_by_key(|&k| notes[k].pitch);
        let bottom = (i..j).filter(left).min_by_key(|&k| notes[k].pitch);
        // A single line in one hand is still that hand's voice.
        if let Some(k) = top {
            roles[k] = Role::Melody;
        }
        if let Some(k) = bottom {
            roles[k] = Role::Bass;
        }
        i = j;
    }
    roles
}

/// Phrases of the melody, as (start, end, peak time) in seconds: split at
/// rests, at long notes followed by a fresh start, and every four bars at
/// most, as phrases in common-practice music mostly fall.
fn phrases(notes: &[Note], roles: &[Role], score: &Score) -> Vec<(f64, f64, f64)> {
    let mel: Vec<&Note> =
        notes.iter().zip(roles).filter(|(_, r)| **r == Role::Melody).map(|(n, _)| n).collect();
    if mel.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut start = 0usize;
    for i in 1..=mel.len() {
        let split = if i == mel.len() {
            true
        } else {
            let (a, b) = (mel[i - 1], mel[i]);
            let beat = 60.0 / score.tempo.bpm_at(a.start as f64) as f32;
            let gap = b.start - a.end();
            let bars = (score.tempo.beats(b.start as f64)
                - score.tempo.beats(mel[start].start as f64))
                / score.tempo.bar_beats(b.start as f64);
            gap > 0.75 * beat || (a.duration > 1.9 * beat && gap > -0.01) || bars >= 4.0
        };
        if split {
            let seg = &mel[start..i];
            let s = seg[0].start as f64;
            let e = seg.last().map_or(s, |n| n.end() as f64);
            // The phrase's high point: its highest note, the later if tied.
            let peak =
                seg.iter().max_by(|a, b| a.pitch.cmp(&b.pitch).then(a.start.total_cmp(&b.start)));
            out.push((s, e, peak.map_or(s, |n| n.start as f64)));
            start = i;
        }
    }
    out
}

// ── Dynamics ──────────────────────────────────────────────────────────────

/// Deterministic noise in [-1, 1] from a note's identity.
fn hash(a: u32, b: u32) -> f32 {
    let mut h = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xFFFF) as f32 / 32767.5 - 1.0
}

fn shape_dynamics(
    notes: &mut [Note],
    roles: &[Role],
    phrases: &[(f64, f64, f64)],
    score: &Score,
    k: f32,
) {
    // Melody pitch around each phrase's mean, for the contour rule.
    let mut ph_i = 0;
    let mut ph_mean = vec![0f32; phrases.len()];
    for (pi, &(s, e, _)) in phrases.iter().enumerate() {
        let p: Vec<f32> = notes
            .iter()
            .zip(roles)
            .filter(|(n, r)| **r == Role::Melody && n.start as f64 >= s && (n.start as f64) < e)
            .map(|(n, _)| n.pitch as f32)
            .collect();
        ph_mean[pi] = if p.is_empty() { 60.0 } else { p.iter().sum::<f32>() / p.len() as f32 };
    }
    for (i, n) in notes.iter_mut().enumerate() {
        let t = n.start as f64;
        while ph_i + 1 < phrases.len() && phrases[ph_i].1 <= t {
            ph_i += 1;
        }
        // Voicing as MAESTRO's pianists play it, relative to the local
        // average: melody +2.9 velocity, inner voices +1.1, the bass line
        // -5.1 (examples/perform_eval.rs).
        let mut db = match roles[i] {
            Role::Melody => 1.2,
            Role::Bass => -1.6,
            Role::Inner => 0.0,
        };
        if let Some(&(s, e, peak)) = phrases.get(ph_i)
            && t >= s - 0.05
            && t <= e + 0.05
        {
            // Rise to the high point, relax after it.
            let x = if t <= peak {
                ((t - s) / (peak - s).max(0.2)).clamp(0.0, 1.0)
            } else {
                1.0 - ((t - peak) / (e - peak).max(0.2)).clamp(0.0, 1.0)
            };
            db += (x as f32 - 0.5) * 4.0;
            if roles[i] == Role::Melody {
                db += ((n.pitch as f32 - ph_mean[ph_i]) * 0.15).clamp(-2.0, 2.0);
            }
        }
        // Metre: downbeat, half bar, beat.
        let beats = score.tempo.beats(t);
        let bar = score.tempo.bar_beats(t);
        let pos = beats.rem_euclid(bar);
        let near = |x: f64| (pos - x).abs() < 0.06 || (pos - x - bar).abs() < 0.06;
        db += if near(0.0) {
            1.2
        } else if bar >= 4.0 && near(bar / 2.0) {
            0.6
        } else if (pos - pos.round()).abs() < 0.06 {
            0.3
        } else {
            -0.3
        };
        db += 0.6 * hash(n.pitch as u32, n.start.to_bits());
        // 40 dB per decade of velocity, as the synth's response curve goes.
        let v = n.velocity as f32 * 10f32.powf(db * k / 40.0);
        n.velocity = v.round().clamp(1.0, 127.0) as u8;
    }
}

// ── Articulation ──────────────────────────────────────────────────────────

/// Join melodic steps the way fingers do: the next key goes down a few
/// hundredths before the last comes up.
fn articulate(notes: &mut [Note], roles: &[Role]) {
    for role in [Role::Melody, Role::Bass] {
        let idx: Vec<usize> = (0..notes.len()).filter(|&i| roles[i] == role).collect();
        for w in idx.windows(2) {
            let (a, b) = (notes[w[0]], notes[w[1]]);
            let gap = b.start - a.end();
            let step = (a.pitch as i32 - b.pitch as i32).abs();
            // Already joined, or nearly: a notation file's "legato" leaves
            // these gaps. Leaps and real rests stay detached.
            if (0.0..0.08).contains(&gap) && step <= 4 && step > 0 {
                notes[w[0]].duration = b.start - a.start + 0.03;
            }
        }
    }
}

// ── Timing ────────────────────────────────────────────────────────────────

/// A tempo curve: time stretched at phrase ends and the final cadence.
struct Warp {
    step: f64,
    /// Performed time at each step of score time.
    at: Vec<f64>,
}

impl Warp {
    fn new(phrases: &[(f64, f64, f64)], score: &Score, k: f32) -> Self {
        let step = 0.01;
        let n = (score.duration / step).ceil() as usize + 2;
        let mut slow = vec![1.0f64; n];
        let beat = |t: f64| 60.0 / score.tempo.bpm_at(t);
        let mut ritard = |end: f64, len: f64, depth: f64| {
            let (a, b) =
                (((end - len) / step).max(0.0) as usize, ((end / step) as usize).min(n - 1));
            for (i, s) in slow.iter_mut().enumerate().take(b + 1).skip(a) {
                let x = (i - a) as f64 / (b - a).max(1) as f64;
                // Easing in: the breath comes at the end.
                *s = s.max(1.0 + depth * k as f64 * x * x);
            }
        };
        for &(_, e, _) in phrases {
            ritard(e, 1.5 * beat(e), 0.12);
        }
        if let Some(&(_, e, _)) = phrases.last() {
            let bar = score.tempo.bar_beats(e) * beat(e);
            ritard(e, 2.0 * bar, 0.3);
        }
        let mut at = Vec::with_capacity(n);
        let mut acc = 0.0;
        for s in slow {
            at.push(acc);
            acc += step * s;
        }
        Self { step, at }
    }

    fn map(&self, t: f64) -> f64 {
        let x = (t / self.step).max(0.0);
        let i = (x as usize).min(self.at.len() - 2);
        let f = x - i as f64;
        let base = self.at[i] + (self.at[i + 1] - self.at[i]) * f;
        // Past the curve's end the tempo is back to normal.
        base + (t - (self.at.len() - 1) as f64 * self.step).max(0.0)
    }
}

/// The melody sounds a little ahead of the notes struck with it, and no
/// two onsets are exactly together.
fn lead_and_unevenness(notes: &mut [Note], roles: &[Role], k: f32) {
    let mut i = 0;
    while i < notes.len() {
        let t = notes[i].start;
        let mut j = i;
        while j < notes.len() && notes[j].start - t < CHORD_WINDOW {
            j += 1;
        }
        let has_melody = (i..j).any(|m| roles[m] == Role::Melody);
        let drift = 0.004 * hash(t.to_bits(), 7);
        for m in i..j {
            let lag = if has_melody && roles[m] != Role::Melody { 0.012 } else { 0.0 };
            let jitter = 0.002 * hash(notes[m].pitch as u32, t.to_bits());
            let shift = (lag + drift + jitter) * k;
            notes[m].start = (notes[m].start + shift).max(0.0);
            notes[m].duration = (notes[m].duration - lag * k).max(0.02);
        }
        i = j;
    }
}

// ── Pedal ─────────────────────────────────────────────────────────────────

/// (notes per onset, notes sounding at once, share of left-hand moves that
/// are steps of one or two semitones).
fn texture(notes: &[Note]) -> (f64, f64, f64) {
    let refs: Vec<&Note> = notes.iter().collect();
    let g = groups(&refs);
    let per_onset = refs.len() as f64 / g.len().max(1) as f64;
    let held: f64 = notes.iter().map(|n| n.duration as f64).sum();
    let span = notes.last().map_or(1.0, |n| n.end() as f64) - notes[0].start as f64;
    let density = held / span.max(1e-3);
    let left: Vec<u8> = notes.iter().filter(|n| n.has(flags::LEFT_HAND)).map(|n| n.pitch).collect();
    let moves: Vec<i32> =
        left.windows(2).map(|w| (w[1] as i32 - w[0] as i32).abs()).filter(|&d| d > 0).collect();
    let steps = moves.iter().filter(|&&d| d <= 2).count() as f64 / moves.len().max(1) as f64;
    (per_onset, density, steps)
}

/// Pedal suits chords and arpeggios over a bass, not the independent lines
/// of counterpoint, where it would blur them: a left hand that moves
/// mostly by step is a line; one that leaps is accompaniment.
fn wants_pedal(notes: &[Note]) -> bool {
    let (_, _, steps) = texture(notes);
    steps < STEPWISE_LINES
}

/// Above this share of stepwise left-hand moves, the texture is lines.
const STEPWISE_LINES: f64 = 0.4;

/// Legato pedalling: up as each new harmony is struck, down again just
/// after, so the old harmony is cut off and the new one caught. Off over
/// rests and at the end.
fn pedal(notes: &[Note], score: &Score) -> Vec<Control> {
    let mut out = Vec::new();
    let mut changes: Vec<f64> = Vec::new();
    let mut last_set: u16 = 0;
    let mut last_bass: Option<u8> = None;
    let end = notes.iter().map(|n| n.end()).fold(0f32, f32::max) as f64;
    // Harmony per beat: pitch classes struck in it, and its lowest note.
    let first = score.tempo.beats(notes[0].start as f64).floor();
    let last = score.tempo.beats(end).ceil();
    let beat_time = |b: f64| -> f64 {
        // Invert beats() by bisection; music is monotone in time.
        let (mut lo, mut hi) = (0.0, end + 60.0);
        for _ in 0..40 {
            let mid = 0.5 * (lo + hi);
            if score.tempo.beats(mid) < b { lo = mid } else { hi = mid }
        }
        hi
    };
    let mut b = first;
    let mut ni = 0;
    // Latest release among notes started so far: a running answer to "is
    // anything still sounding?" without rescanning every note each beat.
    let mut held_until = f64::NEG_INFINITY;
    while b < last {
        let (t0, t1) = (beat_time(b), beat_time(b + 1.0));
        while ni < notes.len() && (notes[ni].start as f64) < t0 - 1e-6 {
            held_until = held_until.max(notes[ni].end() as f64);
            ni += 1;
        }
        let mut set = 0u16;
        let mut bass: Option<u8> = None;
        let mut onset = None;
        let mut k = ni;
        while k < notes.len() && (notes[k].start as f64) < t1 - 1e-6 {
            set |= 1 << (notes[k].pitch % 12);
            bass = Some(bass.map_or(notes[k].pitch, |x: u8| x.min(notes[k].pitch)));
            onset.get_or_insert(notes[k].start as f64);
            k += 1;
        }
        // A fast scale is played clean: no pedal under it.
        let beat_notes = &notes[ni..k];
        let moves = beat_notes.windows(2).filter(|w| w[0].pitch != w[1].pitch).count();
        let steps = beat_notes
            .windows(2)
            .filter(|w| (1..=2).contains(&(w[1].pitch as i32 - w[0].pitch as i32).abs()))
            .count();
        if beat_notes.len() >= 6 && steps * 10 >= moves * 6 {
            if let Some(on) = onset {
                out.push(Control {
                    time: on,
                    channel: 0,
                    kind: ControlKind::Controller { number: 64, value: 0 },
                });
            }
            // The next beat starts a fresh harmony, pedal and all.
            changes.push(f64::NAN);
            last_set = 0;
            last_bass = None;
            b += 1.0;
            continue;
        }
        if let Some(on) = onset {
            let common = (set & last_set).count_ones() as f64;
            let union = (set | last_set).count_ones().max(1) as f64;
            let new_bass = bass.map(|x| x % 12) != last_bass.map(|x| x % 12);
            if changes.is_empty() || new_bass || common / union < 0.5 {
                changes.push(on);
                last_set = set;
                last_bass = bass;
            } else {
                last_set |= set;
            }
        } else if !changes.is_empty() && held_until <= t0 {
            // A beat of real silence (nothing even held): lift so the rest
            // is a rest.
            out.push(Control {
                time: t0,
                channel: 0,
                kind: ControlKind::Controller { number: 64, value: 0 },
            });
            changes.push(f64::NAN);
            last_set = 0;
            last_bass = None;
        }
        b += 1.0;
    }
    for c in changes.into_iter().filter(|c| c.is_finite()) {
        out.push(Control {
            time: c + 0.01,
            channel: 0,
            kind: ControlKind::Controller { number: 64, value: 0 },
        });
        out.push(Control {
            time: c + 0.07,
            channel: 0,
            kind: ControlKind::Controller { number: 64, value: 100 },
        });
    }
    out.push(Control {
        time: end + 0.5,
        channel: 0,
        kind: ControlKind::Controller { number: 64, value: 0 },
    });
    out.sort_by(|a, b| a.time.total_cmp(&b.time));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TempoMap, TrackInfo};

    fn note(start: f32, dur: f32, pitch: u8, vel: u8, left: bool) -> Note {
        let f = if left { flags::LEFT_HAND } else { 0 };
        Note { start, duration: dur, sustain: 0.0, pitch, velocity: vel, track: 0, flags: f }
    }

    /// Four bars of a melody over broken chords, quantized, at one velocity:
    /// what a notation program exports.
    fn mechanical() -> Score {
        let mut notes = Vec::new();
        let melody = [72u8, 74, 76, 77, 79, 77, 76, 74, 72, 71, 72, 74, 76, 74, 72, 72];
        for (i, &p) in melody.iter().enumerate() {
            let t = i as f32 * 0.5;
            notes.push(note(t, 0.45, p, 80, false));
            notes.push(note(t, 0.45, 48 + (i as u8 % 3) * 4, 80, true));
            notes.push(note(t, 0.45, 60 + (i as u8 % 2) * 3, 80, true));
        }
        Score {
            notes: NoteTable::new(notes),
            tempo: TempoMap::default(),
            tracks: vec![TrackInfo { note_count: 48, ..Default::default() }],
            duration: 8.0,
            ..Default::default()
        }
    }

    #[test]
    fn notation_is_recognized_as_mechanical() {
        let a = analyze(&mechanical());
        assert!(a.mechanical, "{a:?}");
    }

    #[test]
    fn a_human_performance_is_not() {
        let mut s = mechanical();
        let mut n = s.notes.as_slice().to_vec();
        for (i, x) in n.iter_mut().enumerate() {
            x.start += 0.013 * hash(i as u32, 1).abs() + 0.002;
            x.velocity = (60 + (i * 7) % 40) as u8;
        }
        s.notes = NoteTable::new(n);
        assert!(!analyze(&s).mechanical);
    }

    #[test]
    fn expression_voices_the_melody_and_adds_pedal() {
        let (s, r) = perform(mechanical(), Mode::Auto, 1.0);
        assert!(r.expressive && r.added_pedal, "{r:?}");
        let n = s.notes.as_slice();
        let avg = |f: &dyn Fn(&Note) -> bool| {
            let v: Vec<f32> = n.iter().filter(|x| f(x)).map(|x| x.velocity as f32).collect();
            v.iter().sum::<f32>() / v.len() as f32
        };
        let melody = avg(&|x| x.pitch >= 71);
        let inner = avg(&|x| x.pitch >= 60 && x.pitch < 71);
        assert!(melody > inner + 3.0, "melody {melody} over inner {inner}");
        assert!(
            s.controls.iter().any(|c| matches!(c.kind, ControlKind::Controller { number: 64, .. }))
        );
        // The final cadence broadens: the piece takes longer than written.
        assert!(s.duration > 8.2, "{}", s.duration);
        // And it's the same every time.
        let (again, _) = perform(mechanical(), Mode::Auto, 1.0);
        assert_eq!(again.notes.as_slice(), s.notes.as_slice());
    }

    #[test]
    fn performances_are_only_cleaned() {
        let mut s = mechanical();
        let mut n = s.notes.as_slice().to_vec();
        for (i, x) in n.iter_mut().enumerate() {
            x.start += 0.013 * hash(i as u32, 1).abs() + 0.002;
            x.velocity = (60 + (i * 7) % 40) as u8;
        }
        // A doubled strike and a graze.
        let mut dup = n[0];
        dup.start += 0.001;
        dup.velocity = 10;
        n.push(dup);
        n.push(note(3.3, 0.01, 90, 5, false));
        s.notes = NoteTable::new(n.clone());
        let (out, r) = perform(s, Mode::Auto, 1.0);
        assert!(!r.expressive);
        assert_eq!((r.removed_duplicates, r.removed_ghosts), (1, 1), "{r:?}");
        assert_eq!(out.notes.len(), n.len() - 2);
    }

    #[test]
    fn off_changes_nothing() {
        let s = mechanical();
        let (out, r) = perform(s.clone(), Mode::Off, 1.0);
        assert_eq!(out.notes.as_slice(), s.notes.as_slice());
        assert_eq!(r, Report::default());
    }
}

/// Pieces of the model on their own, for measuring each against recorded
/// performances (`pv-midi/examples/perform_eval.rs`). Not a stable API.
#[doc(hidden)]
pub mod eval {
    use super::*;

    /// Velocities after the dynamics rules alone, in score order.
    pub fn dynamics(score: &Score, strength: f32) -> Vec<u8> {
        let mut notes = score.notes.as_slice().to_vec();
        let r = super::roles(&notes);
        let p = phrases(&notes, &r, score);
        shape_dynamics(&mut notes, &r, &p, score, strength);
        notes.iter().map(|n| n.velocity).collect()
    }

    /// Each note's role: 0 melody, 1 bass, 2 inner.
    pub fn roles(score: &Score) -> Vec<u8> {
        super::roles(score.notes.as_slice())
            .into_iter()
            .map(|r| match r {
                Role::Melody => 0,
                Role::Bass => 1,
                Role::Inner => 2,
            })
            .collect()
    }

    /// Texture features behind `wants_pedal`: (notes per onset, notes
    /// sounding at once, share of left-hand moves that are steps).
    pub fn texture(score: &Score) -> (f64, f64, f64) {
        super::texture(score.notes.as_slice())
    }

    /// The pedalling the model would add.
    pub fn pedal(score: &Score) -> Option<Vec<Control>> {
        let n = score.notes.as_slice();
        wants_pedal(n).then(|| super::pedal(n, score))
    }
}
