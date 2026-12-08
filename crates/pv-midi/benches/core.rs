//! Baselines for the work that scales with the score: loading, hand
//! inference, and the per-frame window query. `cargo bench -p pv-midi`;
//! numbers on record are in docs/11-performance.md.

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use pv_midi::write::{Ending, Event, note_off, note_on, smf, tempo};
use std::hint::black_box;

/// `tracks` tracks of steady counterpoint, `per` notes each.
fn piece(tracks: u64, per: u64, format: u16) -> Vec<u8> {
    let mut all: Vec<Vec<Event>> = (0..tracks)
        .map(|tr| {
            let mut t: Vec<Event> = Vec::with_capacity(per as usize * 2);
            for i in 0..per {
                let p = 21 + ((i * 7 + tr * 5) % 88) as u8;
                t.push((if i == 0 { tr } else { 4 }, note_on(0, p, 80)));
                t.push((20, note_off(0, p)));
            }
            t
        })
        .collect();
    all[0].insert(0, (0, tempo(500_000)));
    smf(format, 480, &all, Ending::EndOfTrack)
}

fn load(c: &mut Criterion) {
    let mut g = c.benchmark_group("load");
    g.sample_size(10);
    let multi = piece(16, 31_250, 1);
    g.throughput(Throughput::Elements(500_000));
    g.bench_function("500k notes, 16 tracks", |b| {
        b.iter(|| pv_midi::parse(black_box(&multi)).unwrap())
    });
    // One track: both hands together, so hand inference runs too.
    let single = piece(1, 200_000, 0);
    g.throughput(Throughput::Elements(200_000));
    g.bench_function("200k notes, one track", |b| {
        b.iter(|| pv_midi::parse(black_box(&single)).unwrap())
    });
    g.finish();
}

fn frame_queries(c: &mut Criterion) {
    let score = pv_midi::parse(&piece(16, 31_250, 1)).unwrap();
    let dur = score.duration as f32;
    let mut g = c.benchmark_group("per frame");
    g.bench_function("visible window, 500k notes", |b| {
        let mut t = 0.0f32;
        b.iter(|| {
            t = (t + 0.016) % dur;
            black_box(score.notes.overlapping(t - 0.05, t + 3.0))
        })
    });
    g.bench_function("tempo map lookup", |b| {
        let mut tick = 0u64;
        b.iter(|| {
            tick = (tick + 977) % 2_000_000;
            black_box(score.tempo.seconds(tick))
        })
    });
    g.finish();
}

criterion_group!(benches, load, frame_queries);
criterion_main!(benches);
