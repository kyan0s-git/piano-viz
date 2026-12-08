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
/// Keys one hand's state remembers holding.
const MAX_HELD: usize = 16;

/// Sets [`flags::LEFT_HAND`] on notes the left hand plays. `notes` must be
/// sorted by start; percussion is skipped.
pub fn separate(notes: &mut [Note]) {
    // Chords as runs of indices into `notes`, each sorted by pitch.
    let mut order: Vec<u32> = Vec::with_capacity(notes.len());
    let mut bounds: Vec<usize> = vec![0];
    let mut i = 0;
    while i < notes.len() {
        let t = notes[i].start;
        let from = order.len();
        while i < notes.len() && notes[i].start - t < CHORD_WINDOW {
            if !notes[i].has(flags::PERCUSSION) {
                order.push(i as u32);
            }
            i += 1;
        }
        if order.len() > from {
            order[from..].sort_unstable_by_key(|&j| notes[j as usize].pitch);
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
    let mut trail: Vec<(u32, u32)> = Vec::new();
    let mut committed = 0;
    let mut cands: Vec<(f32, usize, usize)> = Vec::new();
    let mut pitches: Vec<u8> = Vec::new();
    let mut split_costs: Vec<f32> = Vec::new();
    for c in 0..chords {
        let idx = &order[bounds[c]..bounds[c + 1]];
        let t = notes[idx[0] as usize].start;
        pitches.clear();
        pitches.extend(idx.iter().map(|&j| notes[j as usize].pitch));
        cands.clear();
        for (b, st) in beam_states.iter_mut().enumerate() {
            for (h, home) in st.hands.iter_mut().zip(HOME) {
                h.held.retain(|&(_, end)| end > t + 0.01);
                if t - h.last > RESET_AFTER && h.held.is_empty() {
                    h.center = 0.5 * (h.center + home);
                }
            }
            costs(&st.hands, &pitches, &mut split_costs);
            cands.extend(split_costs.iter().enumerate().map(|(k, c)| (st.cost + c, b, k)));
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
            for (n, j) in idx.iter().map(|&j| j as usize).enumerate() {
                st.hands[usize::from(n >= k)].held.push((notes[j].pitch, notes[j].end()));
            }
            for h in &mut st.hands {
                // Ten fingers; more than this is not one person playing.
                if h.held.len() > MAX_HELD {
                    h.held.drain(..h.held.len() - MAX_HELD);
                }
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
            trail.push((st.trail, k as u32));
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
                for (n, j) in
                    order[bounds[cc]..bounds[cc + 1]].iter().map(|&j| j as usize).enumerate()
                {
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

/// Cost of giving `pitches[..k]` to the left hand and the rest to the
/// right, for every `k` in `0..=pitches.len()` (sorted ascending), into `out`.
///
/// Prefix and suffix sums make this linear in the chord: black MIDI has
/// chords of thousands of notes.
fn costs(hands: &[Hand; 2], pitches: &[u8], out: &mut Vec<f32>) {
    let n = pitches.len();
    let held = |h: &Hand| {
        h.held.iter().fold((i32::MAX, i32::MIN, 0i32), |(lo, hi, c), &(p, _)| {
            (lo.min(p as i32), hi.max(p as i32), c + 1)
        })
    };
    let [(hl_lo, hl_hi, hl_n), (hr_lo, hr_hi, hr_n)] = [held(&hands[0]), held(&hands[1])];
    let d = |h: &Hand, p: u8| {
        let r = |x: f32| (x.abs() - REACH).max(0.0);
        (1.0 - RECENT) * r(p as f32 - h.center) + RECENT * r(p as f32 - h.recent)
    };
    let shape = |lo: i32, hi: i32, count: i32| {
        if count == 0 {
            0.0
        } else {
            6.0 * (hi - lo - STRETCH).max(0) as f32 + 8.0 * (count - 5).max(0) as f32
        }
    };
    // Right hand's cost for pitches[k..], built from the top down.
    let mut right = vec![0.0f32; n + 1];
    let mut dist = 0.0;
    right[n] = shape(hr_lo, hr_hi, hr_n);
    for k in (0..n).rev() {
        dist += d(&hands[1], pitches[k]);
        let lo = hr_lo.min(pitches[k] as i32);
        let hi = hr_hi.max(pitches[n - 1] as i32);
        right[k] = dist + shape(lo, hi, hr_n + (n - k) as i32);
    }
    out.clear();
    let mut dist = 0.0;
    for k in 0..=n {
        if k > 0 {
            dist += d(&hands[0], pitches[k - 1]);
        }
        let (lo, hi) = if k > 0 {
            (hl_lo.min(pitches[0] as i32), hl_hi.max(pitches[k - 1] as i32))
        } else {
            (hl_lo, hl_hi)
        };
        let mut total = dist + shape(lo, hi, hl_n + k as i32) + right[k];
        // The left hand reaching above the right one is a crossing: possible, rare.
        let r_lo = if k < n { hr_lo.min(pitches[k] as i32) } else { hr_lo };
        if hi != i32::MIN && r_lo != i32::MAX && hi > r_lo {
            total += 4.0 * (hi - r_lo) as f32 + 6.0;
        }
        out.push(total);
    }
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
