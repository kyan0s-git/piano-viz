//! The last stage before the speakers: a concert hall around the piano and
//! a limiter that keeps the loudest chords from distorting.
//!
//! Both are meant not to be noticed. The hall is what a good seat sounds
//! like, not an effect: a short pre-delay, a few early reflections, and a
//! tail that lasts longer in the bass than in the treble, mixed well below
//! the direct sound. The limiter is a peak limiter with lookahead: it acts
//! only on the few milliseconds where a fortissimo chord would pass the
//! ceiling, turning them down smoothly in advance instead of clipping
//! them, and does nothing at all the rest of the time.
//!
//! Everything here is deterministic, so offline renders stay bit-identical.

/// The room around the piano.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Room {
    /// The piano alone, for mixing elsewhere.
    Dry,
    /// A recital room: short and close.
    Studio,
    /// A concert hall from a good seat.
    #[default]
    Hall,
    /// A large reverberant space.
    Cathedral,
}

impl Room {
    pub const ALL: [(Room, &'static str); 4] = [
        (Room::Dry, "Dry"),
        (Room::Studio, "Recital room"),
        (Room::Hall, "Concert hall"),
        (Room::Cathedral, "Cathedral"),
    ];

    /// (reverb time in the bass, in the treble, seconds; pre-delay ms; wet dB; size)
    fn params(self) -> Option<(f32, f32, f32, f32, f32)> {
        match self {
            Room::Dry => None,
            Room::Studio => Some((1.0, 0.6, 8.0, -19.0, 0.55)),
            Room::Hall => Some((2.1, 1.3, 18.0, -15.5, 1.0)),
            Room::Cathedral => Some((4.5, 2.6, 32.0, -13.0, 1.6)),
        }
    }
}

/// Ceiling for peaks: -1 dBFS leaves room for lossy encoding and the
/// small overshoots between samples.
const CEILING: f32 = 0.891;
/// Lookahead, and so the limiter's attack: long enough to turn a peak down
/// without a click, short enough not to matter when playing live.
const LOOKAHEAD_MS: f32 = 2.0;
const RELEASE_MS: f32 = 140.0;

pub struct Master {
    sample_rate: f32,
    room: Room,
    hall: Option<Hall>,
    limiter: Limiter,
}

impl Master {
    pub fn new(sample_rate: u32, room: Room) -> Self {
        let sr = sample_rate as f32;
        Self { sample_rate: sr, room, hall: Hall::new(sr, room), limiter: Limiter::new(sr) }
    }

    pub fn room(&self) -> Room {
        self.room
    }

    pub fn set_room(&mut self, room: Room) {
        if room != self.room {
            self.room = room;
            self.hall = Hall::new(self.sample_rate, room);
        }
    }

    /// Samples of delay the limiter adds.
    pub fn latency(&self) -> usize {
        self.limiter.delay
    }

    /// Process a block in place: hall, then limiting to the ceiling.
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        if let Some(h) = &mut self.hall {
            h.process(l, r);
        }
        self.limiter.process(l, r);
    }

    /// The limiter's current gain reduction in dB (0 when idle), for meters.
    pub fn reduction_db(&self) -> f32 {
        -20.0 * self.limiter.gain.max(1e-6).log10()
    }
}

// ── Hall: an eight-line feedback delay network ──────────────────────────

/// Delay lengths in ms, mutually prime-ish so the echoes never line up.
const LINES_MS: [f32; 8] = [29.7, 37.1, 41.1, 43.7, 53.3, 59.9, 67.7, 73.1];
/// Early reflections: (ms, gain, side), the first walls and the stage.
const EARLY: [(f32, f32, bool); 6] = [
    (7.0, 0.42, false),
    (11.0, 0.38, true),
    (17.0, 0.30, false),
    (23.0, 0.27, true),
    (31.0, 0.20, false),
    (37.0, 0.18, true),
];

struct Delay {
    buf: Vec<f32>,
    at: usize,
}

impl Delay {
    fn new(len: usize) -> Self {
        Self { buf: vec![0.0; len.max(1)], at: 0 }
    }
    #[inline]
    fn read(&self) -> f32 {
        self.buf[self.at]
    }
    #[inline]
    fn tap(&self, back: usize) -> f32 {
        let n = self.buf.len();
        self.buf[(self.at + n - back.min(n - 1)) % n]
    }
    #[inline]
    fn write(&mut self, v: f32) {
        self.buf[self.at] = v;
        self.at = (self.at + 1) % self.buf.len();
    }
}

struct Hall {
    lines: [Delay; 8],
    /// Per line: feedback gain at low frequencies, and the one-pole
    /// coefficient that makes the highs die faster.
    gain: [f32; 8],
    damp: [f32; 8],
    lp: [f32; 8],
    pre: Delay,
    early: Delay,
    early_taps: Vec<(usize, f32, bool)>,
    /// High-pass on the hall's input, so the bass stays clear.
    hp: [f32; 2],
    hp_coef: f32,
    wet: f32,
}

impl Hall {
    fn new(sr: f32, room: Room) -> Option<Self> {
        let (rt_low, rt_high, pre_ms, wet_db, size) = room.params()?;
        let ms = |m: f32| (m * sr / 1000.0).round() as usize;
        let mut gain = [0.0; 8];
        let mut damp = [0.0; 8];
        let lines: [Delay; 8] = std::array::from_fn(|i| {
            let len = LINES_MS[i] * size;
            // Feedback for a 60 dB fall in rt seconds over this line's length.
            let g = |rt: f32| 10f32.powf(-3.0 * len / 1000.0 / rt);
            gain[i] = g(rt_low);
            // A one-pole lowpass in the loop whose high-frequency gain,
            // times the low gain, gives the treble reverb time.
            let ratio = g(rt_high) / g(rt_low);
            damp[i] = (1.0 - ratio).clamp(0.0, 0.95);
            Delay::new(ms(len))
        });
        let longest = EARLY.iter().fold(0.0f32, |m, e| m.max(e.0)) * size;
        Some(Self {
            lines,
            gain,
            damp,
            lp: [0.0; 8],
            pre: Delay::new(ms(pre_ms).max(1)),
            early: Delay::new(ms(longest) + 2),
            early_taps: EARLY.iter().map(|&(t, g, side)| (ms(t * size), g, side)).collect(),
            hp: [0.0; 2],
            hp_coef: (-2.0 * std::f32::consts::PI * 140.0 / sr).exp(),
            wet: 10f32.powf(wet_db / 20.0),
        })
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        for (xl, xr) in l.iter_mut().zip(r.iter_mut()) {
            // Mono into the room, minus the low bass, after the pre-delay.
            let x = 0.5 * (*xl + *xr);
            let lp = self.hp_coef * self.hp[0] + (1.0 - self.hp_coef) * x;
            self.hp[0] = lp;
            let input = x - lp;
            let delayed = self.pre.read();
            self.pre.write(input);
            self.early.write(delayed);
            let (mut el, mut er) = (0.0, 0.0);
            for &(back, g, right) in &self.early_taps {
                let v = self.early.tap(back) * g;
                if right { er += v } else { el += v }
            }

            // The network: read, damp, mix through a Householder matrix
            // (energy-preserving: every line feeds every other), write.
            let mut y = [0f32; 8];
            for (i, out) in y.iter_mut().enumerate() {
                let v = self.lines[i].read();
                self.lp[i] = v * (1.0 - self.damp[i]) + self.lp[i] * self.damp[i];
                *out = self.lp[i] * self.gain[i];
            }
            let sum: f32 = y.iter().sum::<f32>() * (2.0 / 8.0);
            for (line, v) in self.lines.iter_mut().zip(y) {
                line.write(v - sum + delayed * 0.35);
            }
            let tl = y[0] - y[2] + y[4] - y[6] + y[1] * 0.5;
            let tr = y[1] - y[3] + y[5] - y[7] + y[0] * 0.5;
            *xl += self.wet * (el + 0.5 * tl);
            *xr += self.wet * (er + 0.5 * tr);
        }
    }
}

// ── Limiter ─────────────────────────────────────────────────────────────

struct Limiter {
    delay: usize,
    bl: Vec<f32>,
    br: Vec<f32>,
    /// Peak of the last `delay` samples' required gains, as a running min
    /// over a ring (small, so a plain scan is cheap and exact).
    need: Vec<f32>,
    at: usize,
    gain: f32,
    attack: f32,
    release: f32,
}

impl Limiter {
    fn new(sr: f32) -> Self {
        let delay = ((LOOKAHEAD_MS / 1000.0 * sr).round() as usize).max(1);
        Self {
            delay,
            bl: vec![0.0; delay],
            br: vec![0.0; delay],
            need: vec![1.0; delay],
            at: 0,
            gain: 1.0,
            // Reach the needed gain within the lookahead.
            attack: 1.0 - (-4.6 / delay as f32).exp(),
            release: 1.0 - (-1.0 / (RELEASE_MS / 1000.0 * sr)).exp(),
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        for (xl, xr) in l.iter_mut().zip(r.iter_mut()) {
            // The gain this incoming sample will need when it comes out.
            let peak = xl.abs().max(xr.abs());
            let need = if peak > CEILING { CEILING / peak } else { 1.0 };
            self.need[self.at] = need;
            let target = self.need.iter().fold(1.0f32, |m, &v| m.min(v));
            let coef = if target < self.gain { self.attack } else { self.release };
            self.gain += (target - self.gain) * coef;

            let (ol, or) = (self.bl[self.at], self.br[self.at]);
            self.bl[self.at] = *xl;
            self.br[self.at] = *xr;
            self.at = (self.at + 1) % self.delay;
            // A last, hard guarantee against the rare sample the smooth gain
            // hasn't fully caught.
            *xl = (ol * self.gain).clamp(-CEILING, CEILING);
            *xr = (or * self.gain).clamp(-CEILING, CEILING);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(sr: f32, f: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n).map(|i| amp * (std::f32::consts::TAU * f * i as f32 / sr).sin()).collect()
    }

    #[test]
    fn quiet_signal_passes_untouched_apart_from_the_delay() {
        let mut m = Master::new(48_000, Room::Dry);
        let x = sine(48_000.0, 440.0, 0.5, 4800);
        let (mut l, mut r) = (x.clone(), x.clone());
        m.process(&mut l, &mut r);
        let d = m.latency();
        for i in d..4800 {
            assert!((l[i] - x[i - d]).abs() < 1e-6, "sample {i} changed");
        }
    }

    #[test]
    fn loud_peaks_never_pass_the_ceiling() {
        let mut m = Master::new(48_000, Room::Hall);
        let mut x = sine(48_000.0, 220.0, 0.6, 48_000);
        // A fortissimo chord: four times over full scale for 50 ms.
        for v in &mut x[20_000..22_400] {
            *v *= 4.0;
        }
        let (mut l, mut r) = (x.clone(), x.clone());
        m.process(&mut l, &mut r);
        let peak = l.iter().chain(&r).fold(0f32, |m, v| m.max(v.abs()));
        assert!(peak <= CEILING + 1e-6, "peak {peak}");
    }

    #[test]
    fn the_limiter_does_not_distort_a_peak_it_turns_down() {
        // Turned down smoothly in advance: the waveform keeps its shape, so
        // nearly all energy stays at the fundamental.
        let sr = 48_000.0;
        let mut m = Master::new(48_000, Room::Dry);
        let x = sine(sr, 1000.0, 2.0, 9600);
        let (mut l, mut r) = (x.clone(), x.clone());
        m.process(&mut l, &mut r);
        let seg = &l[4800..9600];
        let (mut re, mut im) = (0f64, 0f64);
        for (i, v) in seg.iter().enumerate() {
            let ph = std::f64::consts::TAU * 1000.0 * i as f64 / sr as f64;
            re += *v as f64 * ph.cos();
            im += *v as f64 * ph.sin();
        }
        let fund = 2.0 * (re * re + im * im).sqrt() / seg.len() as f64;
        let rms = (seg.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / seg.len() as f64).sqrt();
        let thd = ((rms * rms * 2.0 - fund * fund).max(0.0)).sqrt() / fund;
        assert!(thd < 0.01, "distortion {:.2}%", thd * 100.0);
    }

    #[test]
    fn the_hall_rings_on_and_decays() {
        let sr = 48_000;
        let mut m = Master::new(sr, Room::Hall);
        let mut l = vec![0f32; sr as usize * 4];
        l[0] = 1.0;
        let mut r = l.clone();
        m.process(&mut l, &mut r);
        let energy = |a: usize, b: usize| l[a..b].iter().map(|v| v * v).sum::<f32>();
        let early = energy(sr as usize / 10, sr as usize / 2);
        let late = energy(sr as usize * 2, sr as usize * 3);
        assert!(early > 0.0 && late > 0.0, "the room should ring");
        assert!(late < early * 0.05, "and die away: {late} vs {early}");
        assert!(l.iter().all(|v| v.is_finite()));
    }
}
