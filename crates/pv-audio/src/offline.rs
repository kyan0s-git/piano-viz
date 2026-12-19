//! Faster-than-real-time rendering for export: the same sequencer and synth
//! as playback, so the exported audio is what was auditioned.

use crate::master::{Master, Room};
use crate::sequencer::{Player, Sequence, SequenceOptions, TrackMask};
use crate::{AudioError, Voicing, new_synth};
use pv_core::Score;
use rustysynth::SoundFont;
use std::sync::Arc;

pub struct OfflineOptions {
    pub sample_rate: u32,
    pub sequence: SequenceOptions,
    pub muted: TrackMask,
    pub volume: f32,
    pub room: Room,
}

impl Default for OfflineOptions {
    fn default() -> Self {
        Self {
            sample_rate: 48_000,
            sequence: SequenceOptions::default(),
            muted: TrackMask::default(),
            volume: 1.0,
            room: Room::default(),
        }
    }
}

/// Render `start..end` seconds of `score` to interleaved stereo f32.
/// `progress` receives 0..=1 as rendering proceeds. Deterministic: the same
/// inputs always produce the same samples.
pub fn render(
    score: &Score,
    font: &Arc<SoundFont>,
    opts: &OfflineOptions,
    start: f64,
    end: f64,
    progress: impl FnMut(f32),
) -> Result<Vec<f32>, AudioError> {
    let mut out = Vec::with_capacity(frames(opts, start, end) as usize * 2);
    render_blocks(score, font, opts, start, end, progress, |b| {
        out.extend_from_slice(b);
        Ok(())
    })?;
    Ok(out)
}

/// Render straight into a WAV file, a block at a time: memory stays flat
/// however long the piece.
pub fn render_wav<W: std::io::Write>(
    score: &Score,
    font: &Arc<SoundFont>,
    opts: &OfflineOptions,
    start: f64,
    end: f64,
    progress: impl FnMut(f32),
    mut w: W,
) -> Result<(), AudioError> {
    let io = |e: std::io::Error| AudioError::Io(e.to_string());
    crate::wav::write_header(&mut w, frames(opts, start, end), 2, opts.sample_rate).map_err(io)?;
    render_blocks(score, font, opts, start, end, progress, |b| {
        crate::wav::write_samples(&mut w, b)
    })?;
    w.flush().map_err(io)
}

fn frames(opts: &OfflineOptions, start: f64, end: f64) -> u64 {
    ((end - start).max(0.0) * opts.sample_rate as f64).round() as u64
}

enum BlockError {
    Audio(AudioError),
    Io(std::io::Error),
}

impl From<BlockError> for AudioError {
    fn from(e: BlockError) -> Self {
        match e {
            BlockError::Audio(a) => a,
            BlockError::Io(e) => AudioError::Io(e.to_string()),
        }
    }
}

fn render_blocks(
    score: &Score,
    font: &Arc<SoundFont>,
    opts: &OfflineOptions,
    start: f64,
    end: f64,
    mut progress: impl FnMut(f32),
    mut sink: impl FnMut(&[f32]) -> std::io::Result<()>,
) -> Result<(), BlockError> {
    let sr = opts.sample_rate;
    let mut synth = new_synth(font, sr).map_err(BlockError::Audio)?;
    let mut voicing = Voicing::for_font(font, sr);
    let mut master = Master::new(sr, opts.room);
    let seq = Sequence::new(score, sr, opts.sequence);
    let mut player = Player::default();
    player.muted = opts.muted;
    player.velocity = voicing.velocity;
    let from = (start.max(0.0) * sr as f64).round() as u64;
    player.seek(&seq, &mut synth, from, &seq.chase(from));

    let total = frames(opts, start, end) as usize;
    const BLOCK: usize = 4096;
    let (mut l, mut r) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let mut out = Vec::with_capacity(BLOCK * 2);
    let mut done = 0;
    while done < total {
        let n = BLOCK.min(total - done);
        player.render(&seq, &mut synth, &mut l[..n], &mut r[..n]);
        voicing.process(&mut l[..n], &mut r[..n]);
        for (a, b) in l[..n].iter_mut().zip(r[..n].iter_mut()) {
            *a *= opts.volume;
            *b *= opts.volume;
        }
        master.process(&mut l[..n], &mut r[..n]);
        out.clear();
        for i in 0..n {
            out.push(l[i]);
            out.push(r[i]);
        }
        sink(&out).map_err(BlockError::Io)?;
        done += n;
        progress(done as f32 / total.max(1) as f32);
    }
    Ok(())
}
