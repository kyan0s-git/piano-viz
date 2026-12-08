//! Scores hand inference against files that keep each hand on its own track.
//!
//! `cargo run --release -p pv-midi --example hands_eval -- FILE.mid...`
//! For every file with exactly two note tracks, the lower track is taken as
//! the left hand, the tracks are hidden from the inference, and its guesses
//! are compared with a fixed split at the suggested pitch.
use pv_core::flags;

fn main() {
    let (mut total, mut ours, mut split) = (0usize, 0usize, 0usize);
    for path in std::env::args().skip(1) {
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let Ok(score) = pv_midi::parse(&bytes) else { continue };
        if score.visible_tracks().count() != 2 {
            continue;
        }
        let truth: Vec<bool> =
            score.notes.as_slice().iter().map(|n| n.has(flags::LEFT_HAND)).collect();
        let mut notes = score.notes.as_slice().to_vec();
        pv_core::hands::separate(&mut notes);
        let at = score.suggested_split();
        let a = notes.iter().zip(&truth).filter(|(n, t)| n.has(flags::LEFT_HAND) == **t).count();
        let b = notes.iter().zip(&truth).filter(|(n, t)| (n.pitch < at) == **t).count();
        let name = std::path::Path::new(&path).file_name().unwrap().to_string_lossy().into_owned();
        println!(
            "{name:<44} {:>6} notes  inferred {:5.1}%  split@{at} {:5.1}%",
            truth.len(),
            pct(a, truth.len()),
            pct(b, truth.len())
        );
        (total, ours, split) = (total + truth.len(), ours + a, split + b);
    }
    println!(
        "ALL {total} notes  inferred {:.2}%  fixed split {:.2}%",
        pct(ours, total),
        pct(split, total)
    );
}

fn pct(a: usize, n: usize) -> f64 {
    100.0 * a as f64 / n.max(1) as f64
}
