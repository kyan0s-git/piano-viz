//! Sound for piano-viz: SoundFont synthesis, real-time playback that owns
//! the master clock, and offline rendering for export. See docs/06-audio.md.

mod engine;
mod font;
pub mod grand;
pub mod master;
pub mod offline;
pub mod piano;
pub mod sequencer;
pub mod sf2;
pub mod tone;
pub mod wav;

pub use engine::{Engine, EngineClock, LiveSender};
pub use font::{Builtin, builtin_font, builtin_kind, has_drums, is_builtin, load_font};
pub use master::Room;
pub use rustysynth::SoundFont;
pub use sequencer::{SequenceOptions, TrackMask};

#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    #[error("audio device: {0}")]
    Device(String),
    #[error("SoundFont: {0}")]
    SoundFont(String),
    #[error("writing audio: {0}")]
    Io(String),
}

/// Gain staging, measured on MAESTRO performances: the loudest virtuoso
/// piece (Balakirev's Islamey) lands at -15.6 LUFS with the limiter
/// touching 0.001% of samples; Chopin's first Ballade at -18.5, Debussy at
/// -25. As on a classical recording, quiet music stays quiet: nothing here
/// evens out dynamics, and the limiter is a safety net, not a sound.
const MASTER_GAIN: f32 = 1.2;

/// Per-font output processing: the built-in piano gets its calibrated
/// voicing (see [`tone`]); any other SoundFont is left as authored.
pub(crate) struct Voicing {
    pub tone: Option<tone::Tone>,
    pub velocity: [u8; 128],
}

impl Voicing {
    pub fn for_font(font: &std::sync::Arc<SoundFont>, sample_rate: u32) -> Self {
        match font::is_builtin(font) {
            // Calibrated against recordings (docs/14-accuracy.md).
            Some(font::Builtin::Generated) => Self {
                tone: Some(tone::Tone::new(sample_rate)),
                velocity: tone::velocity_table(tone::VELOCITY_EXPONENT),
            },
            // Real recordings already carry the instrument's tone.
            Some(font::Builtin::Grand) => Self { tone: None, velocity: grand::velocity_table() },
            None => Self { tone: None, velocity: tone::velocity_table(1.0) },
        }
    }

    #[inline]
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        if let Some(t) = &mut self.tone {
            t.process(l, r);
        }
    }
}

pub(crate) fn new_synth(
    font: &std::sync::Arc<SoundFont>,
    sample_rate: u32,
) -> Result<rustysynth::Synthesizer, AudioError> {
    let mut s = rustysynth::SynthesizerSettings::new(sample_rate as i32);
    // The room comes from the master chain (see [`master`]), the same for
    // every SoundFont, so the synth's own reverb would only double it.
    s.enable_reverb_and_chorus = false;
    // A pedalled passage on a stereo piano easily holds a hundred voices;
    // running out means cutting one off mid-ring.
    s.maximum_polyphony = 256;
    let mut synth = rustysynth::Synthesizer::new(font, &s)
        .map_err(|e| AudioError::SoundFont(format!("{e:?}")))?;
    synth.set_master_volume(MASTER_GAIN);
    Ok(synth)
}
