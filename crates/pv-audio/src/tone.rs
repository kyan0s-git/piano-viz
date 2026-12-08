//! Voicing for the built-in piano, calibrated against real recordings.
//!
//! tools/compare_recording.py renders MAESTRO performances (real concert
//! pianists on a Yamaha Disklavier, recorded with the MIDI of the same
//! performance) and compares them with the recordings. Across five pieces
//! the generated piano came out boomy below 60 Hz, hollow from 125 Hz to
//! 1.6 kHz, and too bright above 5 kHz, with dynamics about 1.3x too
//! narrow. These corrections remove that measured difference: a three-band
//! filter fitted to it (0.9 dB RMS residual) and a velocity curve.
//!
//! Applied to the built-in piano only. A loaded SoundFont is played as its
//! author voiced it.

/// (kind, frequency Hz, gain dB, Q). Fitted in tools/compare_recording.py's
/// sense: correction = real minus generated, averaged over the pieces.
const BANDS: [(Kind, f64, f64, f64); 3] = [
    (Kind::LowShelf, 53.0, -7.7, 0.7),
    (Kind::Peak, 537.0, 7.9, 0.33),
    (Kind::HighShelf, 5127.0, -14.4, 0.7),
];

/// Output trim, dB. The mid lift adds energy; without this, loud passages
/// sat in the limiter and lost the dynamics the velocity curve restores.
pub const TRIM_DB: f64 = -6.0;

/// Velocity exponent: rustysynth's gain is 40*log10(v/127) dB, so raising
/// velocity to the power k scales the whole dynamic range by k.
pub const VELOCITY_EXPONENT: f32 = 1.3;

#[derive(Clone, Copy)]
enum Kind {
    LowShelf,
    Peak,
    HighShelf,
}

/// One RBJ-cookbook biquad, transposed direct form II, f64 for stability at
/// low frequencies.
#[derive(Clone, Copy, Debug, Default)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    s: [[f64; 2]; 2], // state per channel
}

impl Biquad {
    fn new(kind: Kind, f0: f64, gain_db: f64, q: f64, sr: f64) -> Self {
        let a = 10f64.powf(gain_db / 40.0);
        let w0 = std::f64::consts::TAU * f0 / sr;
        let (sn, cs) = w0.sin_cos();
        let al = sn / (2.0 * q);
        let sa = 2.0 * a.sqrt() * al;
        let (b, a2) = match kind {
            Kind::Peak => {
                ([1.0 + al * a, -2.0 * cs, 1.0 - al * a], [1.0 + al / a, -2.0 * cs, 1.0 - al / a])
            }
            Kind::LowShelf => (
                [
                    a * ((a + 1.0) - (a - 1.0) * cs + sa),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cs),
                    a * ((a + 1.0) - (a - 1.0) * cs - sa),
                ],
                [
                    (a + 1.0) + (a - 1.0) * cs + sa,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cs),
                    (a + 1.0) + (a - 1.0) * cs - sa,
                ],
            ),
            Kind::HighShelf => (
                [
                    a * ((a + 1.0) + (a - 1.0) * cs + sa),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cs),
                    a * ((a + 1.0) + (a - 1.0) * cs - sa),
                ],
                [
                    (a + 1.0) - (a - 1.0) * cs + sa,
                    2.0 * ((a - 1.0) - (a + 1.0) * cs),
                    (a + 1.0) - (a - 1.0) * cs - sa,
                ],
            ),
        };
        let n = a2[0];
        Self { b: [b[0] / n, b[1] / n, b[2] / n], a: [a2[1] / n, a2[2] / n], s: [[0.0; 2]; 2] }
    }

    #[inline]
    fn run(&mut self, ch: usize, x: f64) -> f64 {
        let s = &mut self.s[ch];
        let y = self.b[0] * x + s[0];
        s[0] = self.b[1] * x - self.a[0] * y + s[1];
        s[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// The calibrated voicing filter, stereo. No allocation; deterministic.
#[derive(Clone, Debug)]
pub struct Tone {
    bands: [Biquad; 3],
}

impl Tone {
    pub fn new(sample_rate: u32) -> Self {
        let sr = sample_rate as f64;
        Self { bands: BANDS.map(|(k, f, g, q)| Biquad::new(k, f.min(sr * 0.45), g, q, sr)) }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let trim = 10f64.powf(TRIM_DB / 20.0);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let (mut a, mut b) = (*l as f64 * trim, *r as f64 * trim);
            for band in &mut self.bands {
                a = band.run(0, a);
                b = band.run(1, b);
            }
            *l = a as f32;
            *r = b as f32;
        }
    }

    /// Response at `freq` Hz, in dB, for tests.
    pub fn response_db(&self, freq: f64, sample_rate: u32) -> f64 {
        let w = std::f64::consts::TAU * freq / sample_rate as f64;
        let (c1, s1, c2, s2) = (w.cos(), -w.sin(), (2.0 * w).cos(), -(2.0 * w).sin());
        let mut db = 0.0;
        for q in &self.bands {
            let num = (q.b[0] + q.b[1] * c1 + q.b[2] * c2, q.b[1] * s1 + q.b[2] * s2);
            let den = (1.0 + q.a[0] * c1 + q.a[1] * c2, q.a[0] * s1 + q.a[1] * s2);
            db +=
                10.0 * ((num.0 * num.0 + num.1 * num.1) / (den.0 * den.0 + den.1 * den.1)).log10();
        }
        db
    }
}

/// Velocity remapping table for the built-in piano.
pub fn velocity_table(exponent: f32) -> [u8; 128] {
    let mut t = [0u8; 128];
    for (v, out) in t.iter_mut().enumerate().skip(1) {
        *out = (127.0 * (v as f32 / 127.0).powf(exponent)).round().clamp(1.0, 127.0) as u8;
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn response_matches_the_fitted_targets() {
        let t = Tone::new(48_000);
        // Spot checks against the measured correction (within the fit's error).
        for (f, want) in [(39.0, -6.1), (500.0, 7.7), (8000.0, -12.3)] {
            let got = t.response_db(f, 48_000);
            assert!((got - want).abs() < 2.5, "{f} Hz: {got:.1} dB, wanted about {want}");
        }
    }

    #[test]
    fn velocity_curve_widens_dynamics_and_keeps_the_ends() {
        let t = velocity_table(VELOCITY_EXPONENT);
        assert_eq!((t[0], t[1], t[127]), (0, 1, 127));
        assert!(t[64] < 64 && t.windows(2).skip(1).all(|w| w[0] <= w[1]));
    }

    #[test]
    fn filter_is_stable_and_silent_in_silence() {
        let mut t = Tone::new(44_100);
        let (mut l, mut r) = (vec![0.0f32; 4096], vec![0.0f32; 4096]);
        l[0] = 1.0;
        t.process(&mut l, &mut r);
        assert!(l.iter().all(|v| v.is_finite()) && l[4000].abs() < 1e-4);
        assert!(r.iter().all(|&v| v == 0.0));
    }
}
