//! The pedals' effect on how long notes are drawn: a note released while
//! the sustain (or sostenuto) pedal holds it keeps sounding, so its tail is
//! drawn, until the pedal lifts, the key is struck again, or the string
//! would have died away by itself.

use crate::{Control, ControlKind, Note, flags};

const SUSTAIN_PEDAL: u8 = 64;
const SOSTENUTO_PEDAL: u8 = 66;

/// Extends notes released while the sustain pedal is down, up to the pedal
/// release or the next strike of the same key, whichever is first.
///
/// Without this, heavily pedaled music looks staccato while sounding legato,
/// and the picture disagrees with the sound.
pub fn apply(notes: &mut [Note], controls: &[Control], song_end: f64) {
    let intervals = pedal_intervals(controls, SUSTAIN_PEDAL, song_end);
    let sostenuto = pedal_intervals(controls, SOSTENUTO_PEDAL, song_end);
    if intervals.iter().chain(&sostenuto).all(Vec::is_empty) {
        return;
    }

    // Sort (channel, pitch, start) so the next strike of a key is adjacent.
    let mut order: Vec<usize> = (0..notes.len()).collect();
    order.sort_unstable_by(|&a, &b| {
        let (x, y) = (&notes[a], &notes[b]);
        (x.channel(), x.pitch).cmp(&(y.channel(), y.pitch)).then(x.start.total_cmp(&y.start))
    });

    for w in 0..order.len() {
        let i = order[w];
        let n = notes[i];
        if n.has(flags::PERCUSSION) {
            continue;
        }
        let iv = &intervals[n.channel() as usize];
        let release = n.end() as f64;
        // The last sustain interval that began at or before release.
        let k = iv.partition_point(|&(d, _)| d <= release);
        let sustain_up = k.checked_sub(1).and_then(|k| iv.get(k)).map_or(0.0, |&(_, up)| up);
        // Sostenuto holds a note only if its key was down when the pedal went down.
        let sost_up = sostenuto[n.channel() as usize]
            .iter()
            .filter(|&&(d, _)| d >= n.start as f64 && d < release)
            .map(|&(_, up)| up)
            .fold(0.0f64, f64::max);
        let up = sustain_up.max(sost_up);
        if up <= release {
            continue;
        }
        let next_strike = order
            .get(w + 1)
            .map(|&j| &notes[j])
            .filter(|m| m.channel() == n.channel() && m.pitch == n.pitch)
            .map_or(f64::INFINITY, |m| m.start as f64);
        // However long the pedal stays down, the string fades on its own:
        // the tail ends when a grand's string would have died away.
        let ring_left = (crate::ring_seconds(n.pitch) - n.duration).max(0.0);
        let sustain = ((up.min(next_strike) - release) as f32).min(ring_left);
        if sustain > 0.0 {
            notes[i].sustain = sustain;
            notes[i].flags |= flags::PEDAL;
        }
    }
}

/// Pedal-down intervals per channel for one pedal controller.
fn pedal_intervals(controls: &[Control], number: u8, song_end: f64) -> [Vec<(f64, f64)>; 16] {
    let mut intervals: [Vec<(f64, f64)>; 16] = Default::default();
    let mut down_at: [Option<f64>; 16] = [None; 16];
    for c in controls {
        if let ControlKind::Controller { number: num, value } = c.kind
            && num == number
        {
            let ch = c.channel as usize & 15;
            match (value >= 64, down_at[ch]) {
                (true, None) => down_at[ch] = Some(c.time),
                (false, Some(d)) => {
                    intervals[ch].push((d, c.time));
                    down_at[ch] = None;
                }
                _ => {}
            }
        }
    }
    for (ch, d) in down_at.iter().enumerate() {
        if let Some(d) = d {
            intervals[ch].push((*d, song_end));
        }
    }
    intervals
}
