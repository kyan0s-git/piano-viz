//! Mutation fuzzing: corrupted versions of real files must load or fail
//! cleanly, never panic, hang, or allocate without bound.
//!
//! The default run is quick; `PV_FUZZ_ITERS=1000000 cargo test --release -p
//! pv-midi --test fuzz` runs a long one.

use pv_midi::write::{Ending, Event, controller, note_off, note_on, smf, tempo};

/// xorshift: deterministic, so a failure reproduces from its iteration number.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn seeds() -> Vec<Vec<u8>> {
    let mut piece: Vec<Event> = vec![(0, tempo(400_000)), (0, controller(0, 64, 127))];
    for i in 0..40u64 {
        piece.push((if i == 0 { 0 } else { 60 }, note_on((i % 3) as u8, 40 + (i % 30) as u8, 90)));
        piece.push((30, note_off((i % 3) as u8, 40 + (i % 30) as u8)));
    }
    vec![
        pv_midi::demo::prelude(),
        smf(0, 480, &[piece.clone()], Ending::EndOfTrack),
        smf(1, 96, &[vec![(0, tempo(600_000))], piece.clone()], Ending::EndOfTrack),
        smf(2, 480, &[piece.clone(), piece], Ending::None),
    ]
}

fn mutate(rng: &mut Rng, src: &[u8]) -> Vec<u8> {
    let mut v = src.to_vec();
    for _ in 0..1 + rng.below(8) {
        if v.is_empty() {
            break;
        }
        let at = rng.below(v.len());
        match rng.below(6) {
            0 => v[at] = rng.next() as u8,
            1 => v[at] ^= 1 << rng.below(8),
            // Values that tend to break length and delta fields.
            2 => v[at] = [0x00, 0x7F, 0x80, 0xFF, 0xF0, 0xF7][rng.below(6)],
            3 => v.truncate(at),
            4 => {
                let n = rng.below(16).min(v.len() - at);
                v.drain(at..at + n);
            }
            _ => {
                let from = rng.below(v.len());
                let n = rng.below(32).min(v.len() - from);
                let chunk: Vec<u8> = v[from..from + n].to_vec();
                v.splice(at..at, chunk);
            }
        }
    }
    v
}

#[test]
fn corrupted_files_never_panic() {
    let iters: usize =
        std::env::var("PV_FUZZ_ITERS").ok().and_then(|s| s.parse().ok()).unwrap_or(3000);
    let seeds = seeds();
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for i in 0..iters {
        let bytes = mutate(&mut rng, &seeds[i % seeds.len()]);
        let r = std::panic::catch_unwind(|| pv_midi::parse(&bytes));
        assert!(r.is_ok(), "iteration {i} panicked on {} bytes", bytes.len());
        if let Ok(Ok(score)) = r {
            // Whatever loaded must be usable downstream.
            let all = score.notes.as_slice();
            assert!(all.windows(2).all(|w| w[0].start <= w[1].start), "iteration {i}: unsorted");
            assert!(all.iter().all(|n| n.start.is_finite() && n.duration > 0.0), "iteration {i}");
            assert!(score.duration.is_finite(), "iteration {i}: duration");
        }
    }
}

#[test]
fn zero_and_extreme_divisions_load_with_finite_times() {
    let piece: Vec<Event> = vec![(0, note_on(0, 60, 90)), (480, note_off(0, 60))];
    for division in [0u16, 1, 0x7FFF, 0xE700, 0xE701, 0x8000] {
        let bytes = smf(1, division, std::slice::from_ref(&piece), Ending::EndOfTrack);
        if let Ok(s) = pv_midi::parse(&bytes) {
            for n in s.notes.as_slice() {
                assert!(
                    n.start.is_finite() && n.duration.is_finite(),
                    "division {division:#x}: {n:?}"
                );
            }
            assert!(s.duration.is_finite(), "division {division:#x}");
        }
    }
}
