//! Changes a player asks for after loading: another key, another tempo.
//! Both rewrite the score itself, so the picture, the sound and any export
//! all get the same music.

use crate::{NoteTable, Score, flags, is_black_key};

/// Move every note `semitones` up (or down). Notes pushed past the MIDI
/// range are dropped; drums stay where they are.
pub fn transpose(score: &mut Score, semitones: i8) {
    if semitones == 0 {
        return;
    }
    let notes: Vec<_> = score
        .notes
        .as_slice()
        .iter()
        .filter_map(|n| {
            if n.has(flags::PERCUSSION) {
                return Some(*n);
            }
            let p = n.pitch as i16 + semitones as i16;
            (0..=127).contains(&p).then(|| {
                let mut m = *n;
                m.pitch = p as u8;
                m.flags &= !flags::BLACK;
                if is_black_key(m.pitch) {
                    m.flags |= flags::BLACK;
                }
                m
            })
        })
        .collect();
    for t in &mut score.tracks {
        t.pitch_range = t.pitch_range.map(|(lo, hi)| {
            let f = |p: u8| (p as i16 + semitones as i16).clamp(0, 127) as u8;
            (f(lo), f(hi))
        });
    }
    score.notes = NoteTable::new(notes);
}

/// Play `ratio` times as fast (0.5: half speed). Pitch is untouched: the
/// same notes simply come at new times.
pub fn retime(score: &mut Score, ratio: f64) {
    let r = ratio.clamp(0.1, 10.0);
    if (r - 1.0).abs() < 1e-9 {
        return;
    }
    let k = (1.0 / r) as f32;
    let mut notes = score.notes.as_slice().to_vec();
    for n in &mut notes {
        n.start *= k;
        n.duration *= k;
        n.sustain = 0.0;
        n.flags &= !flags::PEDAL;
    }
    for c in &mut score.controls {
        c.time /= r;
    }
    score.duration /= r;
    score.tempo = score.tempo.scaled(r);
    // A string decays in seconds, not beats: re-derive the pedal tails.
    crate::pedal::apply(&mut notes, &score.controls, score.duration);
    score.notes = NoteTable::new(notes);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Control, ControlKind, Note, TempoMap};

    fn score() -> Score {
        let n = |s, p| Note {
            start: s,
            duration: 0.5,
            sustain: 0.0,
            pitch: p,
            velocity: 80,
            track: 0,
            flags: 0,
        };
        Score {
            notes: NoteTable::new(vec![n(0.0, 60), n(1.0, 64), n(2.0, 127)]),
            controls: vec![Control {
                time: 1.0,
                channel: 0,
                kind: ControlKind::Controller { number: 64, value: 127 },
            }],
            tempo: TempoMap::metrical(480, vec![(0, 500_000)]),
            duration: 2.5,
            ..Default::default()
        }
    }

    #[test]
    fn transposing_moves_notes_and_their_key_colour() {
        let mut s = score();
        transpose(&mut s, 1);
        let p: Vec<u8> = s.notes.as_slice().iter().map(|n| n.pitch).collect();
        assert_eq!(p, vec![61, 65], "127 + 1 leaves the range");
        assert!(s.notes.as_slice()[0].has(flags::BLACK));
    }

    #[test]
    fn half_speed_doubles_every_time_and_the_beat() {
        let mut s = score();
        retime(&mut s, 0.5);
        let starts: Vec<f32> = s.notes.as_slice().iter().map(|n| n.start).collect();
        assert_eq!(starts, vec![0.0, 2.0, 4.0]);
        assert_eq!(s.controls[0].time, 2.0);
        assert_eq!(s.duration, 5.0);
        assert!((s.tempo.bpm_at(0.0) - 60.0).abs() < 1e-6);
        assert!((s.tempo.beats(2.0) - 2.0).abs() < 1e-9, "a beat lasts 1 s now");
    }
}
