//! Which hand plays each note, for files that don't say.
//!
//! Most piano MIDI puts each hand on its own track. Recordings from a
//! digital piano (and every file of the MAESTRO set) put both hands on one
//! track, and a fixed pitch split there gets every crossing, every left-hand
//! leap into the treble, and every right-hand dip below middle C wrong.
//!
//! This follows two hands through the piece instead. Notes struck together
//! are a chord; each chord is cut at the pitch that keeps both hands
//! playable (span and finger count, counting keys still held from before)
//! and close to where each hand just was.

use crate::{Note, flags};

/// Notes starting this close together are struck as one chord.
const CHORD_WINDOW: f32 = 0.035;
/// Widest comfortable stretch of one hand, in semitones (an octave).
const STRETCH: i32 = 12;
/// How far each hand's resting position follows its latest notes, per chord.
const FOLLOW: f32 = 0.25;
/// Weight of distance from the hand's last notes, against its resting position.
const RECENT: f32 = 0.3;
/// Semitones either side of a hand's position it covers without moving.
const REACH: f32 = 4.0;
/// A hand that played nothing for this long drifts back toward its side.
const RESET_AFTER: f32 = 1.5;
/// Minimum semitones between the two hands' positions.
const GAP: f32 = 5.0;
/// Hypotheses kept: a chord's split is judged by the chords after it too.
const BEAM: usize = 8;
const HOME: [f32; 2] = [48.0, 72.0];

#[derive(Clone)]
struct Hand {
    center: f32,
    recent: f32,
    last: f32,
    /// (pitch, release time) of keys this hand still holds down.
    held: Vec<(u8, f32)>,
}

#[derive(Clone)]
struct State {
    hands: [Hand; 2],
    cost: f32,
    /// This state's latest choice in the trail.
    trail: u32,
}

/// Chords between commits: bounds the trail's memory on huge files.
const COMMIT_EVERY: usize = 4096;

/// Sets [`flags::LEFT_HAND`] on notes the left hand plays. `notes` must be
/// sorted by start; percussion is skipped.
pub fn separate(notes: &mut [Note]) {
    // Chords as runs of indices into `notes`, each sorted by pitch.
    let mut order: Vec<usize> = Vec::with_capacity(notes.len());
    let mut bounds: Vec<usize> = vec![0];
    let mut i = 0;
    while i < notes.len() {
        let t = notes[i].start;
        let from = order.len();
        while i < notes.len() && notes[i].start - t < CHORD_WINDOW {
            if !notes[i].has(flags::PERCUSSION) {
                order.push(i);
            }
            i += 1;
        }
        if order.len() > from {
            order[from..].sort_unstable_by_key(|&j| notes[j].pitch);
            bounds.push(order.len());
        }
    }
    let chords = bounds.len() - 1;

    let root = State {
        hands: HOME.map(|c| Hand {
            center: c,
            recent: c,
            last: f32::NEG_INFINITY,
            held: Vec::new(),
        }),
        cost: 0.0,
        trail: u32::MAX,
    };
    let mut beam_states = vec![root];
    // (parent trail index, split) per surviving choice, since the last commit.
    let mut trail: Vec<(u32, u8)> = Vec::new();
    let mut committed = 0;
    let mut cands: Vec<(f32, usize, usize)> = Vec::new();
    let mut pitches: Vec<u8> = Vec::new();
    for c in 0..chords {
        let idx = &order[bounds[c]..bounds[c + 1]];
        let t = notes[idx[0]].start;
        pitches.clear();
        pitches.extend(idx.iter().map(|&j| notes[j].pitch));
        cands.clear();
        for (b, st) in beam_states.iter_mut().enumerate() {
            for (h, home) in st.hands.iter_mut().zip(HOME) {
                h.held.retain(|&(_, end)| end > t + 0.01);
                if t - h.last > RESET_AFTER && h.held.is_empty() {
                    h.center = 0.5 * (h.center + home);
                }
            }
            for k in 0..=pitches.len() {
                cands.push((st.cost + cost(&st.hands, &pitches, k), b, k));
            }
        }
        let keep = BEAM.min(cands.len());
        if cands.len() > keep {
            cands.select_nth_unstable_by(keep - 1, |a, b| a.0.total_cmp(&b.0));
            cands.truncate(keep);
        }
        let mut next = Vec::with_capacity(keep);
        for &(cost, b, k) in &cands {
            let mut st = beam_states[b].clone();
            st.cost = cost;
            for (n, &j) in idx.iter().enumerate() {
                st.hands[usize::from(n >= k)].held.push((notes[j].pitch, notes[j].end()));
            }
            for (side, part) in [(0, &pitches[..k]), (1, &pitches[k..])] {
                if !part.is_empty() {
                    let mean = part.iter().map(|&p| p as f32).sum::<f32>() / part.len() as f32;
                    let h = &mut st.hands[side];
                    h.center += FOLLOW * (mean - h.center);
                    h.recent = mean;
                    h.last = t;
                }
            }
            // Hands never trade places: keep a few semitones between centers.
            let gap = st.hands[1].center - st.hands[0].center;
            if gap < GAP {
                let push = 0.5 * (GAP - gap);
                st.hands[0].center -= push;
                st.hands[1].center += push;
            }
            trail.push((st.trail, k.min(255) as u8));
            st.trail = (trail.len() - 1) as u32;
            next.push(st);
        }
        beam_states = next;
        if c + 1 == chords || c + 1 - committed == COMMIT_EVERY {
            // Keep only the best path so far and write it out.
            let best =
                beam_states.iter().min_by(|a, b| a.cost.total_cmp(&b.cost)).cloned().unwrap();
            let mut at = best.trail;
            for cc in (committed..=c).rev() {
                let (parent, k) = trail[at as usize];
                for (n, &j) in order[bounds[cc]..bounds[cc + 1]].iter().enumerate() {
                    if n < k as usize {
                        notes[j].flags |= flags::LEFT_HAND;
                    } else {
                        notes[j].flags &= !flags::LEFT_HAND;
                    }
                }
                at = parent;
            }
            trail.clear();
            committed = c + 1;
            beam_states = vec![State { trail: u32::MAX, cost: 0.0, ..best }];
        }
    }
}

/// Cost of giving `pitches[..k]` to the left hand and the rest to the right.
fn cost(hands: &[Hand; 2], pitches: &[u8], k: usize) -> f32 {
    let mut total = 0.0;
    let mut extent = [(i32::MAX, i32::MIN); 2];
    for (side, part) in [(0, &pitches[..k]), (1, &pitches[k..])] {
        let h = &hands[side];
        let keys = h.held.iter().map(|&(p, _)| p).chain(part.iter().copied());
        let (mut lo, mut hi, mut count) = (i32::MAX, i32::MIN, 0);
        for p in keys {
            lo = lo.min(p as i32);
            hi = hi.max(p as i32);
            count += 1;
        }
        extent[side] = (lo, hi);
        if count > 0 {
            total += 6.0 * (hi - lo - STRETCH).max(0) as f32;
            total += 8.0 * (count - 5).max(0) as f32;
        }
        let d = |x: f32| (x.abs() - REACH).max(0.0);
        total += part
            .iter()
            .map(|&p| (1.0 - RECENT) * d(p as f32 - h.center) + RECENT * d(p as f32 - h.recent))
            .sum::<f32>();
    }
    // The left hand reaching above the right one is a crossing: possible, rare.
    let (l, r) = (extent[0], extent[1]);
    if l.1 != i32::MIN && r.0 != i32::MAX && l.1 > r.0 {
        total += 4.0 * (l.1 - r.0) as f32 + 6.0;
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(start: f32, pitch: u8) -> Note {
        Note { start, duration: 0.2, sustain: 0.0, pitch, velocity: 80, track: 0, flags: 0 }
    }

    fn left(notes: &[Note]) -> Vec<u8> {
        notes.iter().filter(|n| n.has(flags::LEFT_HAND)).map(|n| n.pitch).collect()
    }

    #[test]
    fn bass_and_melody_split() {
        let mut v = vec![n(0.0, 36), n(0.0, 43), n(0.0, 76), n(0.5, 79), n(1.0, 40), n(1.0, 72)];
        separate(&mut v);
        assert_eq!(left(&v), [36, 43, 40]);
    }

    #[test]
    fn left_hand_follows_into_the_treble() {
        // A left-hand line climbing past middle C while the right plays high.
        let mut v = Vec::new();
        for (i, p) in [48u8, 52, 55, 60, 64, 67].into_iter().enumerate() {
            let t = i as f32 * 0.25;
            v.push(n(t, p));
            v.push(n(t, p + 17));
        }
        v.sort_by(|a, b| (a.start, a.pitch).partial_cmp(&(b.start, b.pitch)).unwrap());
        separate(&mut v);
        assert_eq!(left(&v), [48, 52, 55, 60, 64, 67]);
    }

    #[test]
    fn wide_chord_needs_two_hands() {
        let mut v = vec![n(0.0, 60), n(0.0, 64), n(0.0, 67), n(0.0, 72), n(0.0, 76), n(0.0, 79)];
        separate(&mut v);
        let l = left(&v);
        assert!(!l.is_empty() && l.len() < 6, "{l:?}");
    }

    #[test]
    fn percussion_untouched() {
        let mut v = vec![n(0.0, 36)];
        v[0].flags = flags::PERCUSSION;
        separate(&mut v);
        assert!(!v[0].has(flags::LEFT_HAND));
    }
}
