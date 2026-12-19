//! Core types shared by every piano-viz crate.
//!
//! No GPU, audio, or OS dependencies live here, so everything in this crate
//! builds and tests without a graphics device or sound card.

pub mod hands;
mod note;
pub mod pedal;
pub mod perform;
mod score;
mod tempo;
mod time;
pub mod transform;

pub mod gm;

pub use note::{Note, NoteTable, flags};
pub use score::{Control, ControlKind, Score, TrackInfo};
pub use tempo::{TempoMap, TimeSignature};
pub use time::{AudioClock, Clock, FixedClock, FrameClock, Rational};

/// Lowest and highest MIDI pitches on a standard 88-key piano.
pub const PIANO_RANGE: std::ops::RangeInclusive<u8> = 21..=108;

/// True for the five black keys in each octave.
#[inline]
pub const fn is_black_key(pitch: u8) -> bool {
    matches!(pitch % 12, 1 | 3 | 6 | 8 | 10)
}

/// How long a concert grand's string stays audible after it's struck, if
/// nothing damps it: until it has fallen 30 dB, as measured on the built-in
/// grand's recordings. Long in the bass, a fraction of a second at the top.
pub fn ring_seconds(pitch: u8) -> f32 {
    const POINTS: [(f32, f32); 7] = [
        (21.0, 10.0),
        (36.0, 7.0),
        (60.0, 3.5),
        (72.0, 2.0),
        (84.0, 0.8),
        (96.0, 0.35),
        (108.0, 0.2),
    ];
    let p = (pitch as f32).clamp(21.0, 108.0);
    let i = POINTS.iter().rposition(|&(k, _)| k <= p).unwrap_or(0).min(POINTS.len() - 2);
    let ((k0, t0), (k1, t1)) = (POINTS[i], POINTS[i + 1]);
    // Geometric between the measured points: decay is exponential in pitch.
    t0 * (t1 / t0).powf((p - k0) / (k1 - k0))
}

#[cfg(test)]
mod ring_tests {
    use super::ring_seconds;

    #[test]
    fn bass_rings_longest_and_the_curve_is_smooth() {
        assert!((ring_seconds(60) - 3.5).abs() < 1e-4);
        let all: Vec<f32> = (21..=108).map(ring_seconds).collect();
        assert!(all.windows(2).all(|w| w[0] >= w[1]));
        assert!(ring_seconds(0) == ring_seconds(21) && ring_seconds(127) == ring_seconds(108));
    }
}
