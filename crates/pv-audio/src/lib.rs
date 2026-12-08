//! Sound for piano-viz: SoundFont synthesis, real-time playback that owns
//! the master clock, and offline rendering for export. See docs/06-audio.md.

mod engine;
mod font;
pub mod offline;
pub mod piano;
pub mod sequencer;
pub mod sf2;
pub mod tone;
pub mod wav;

pub use engine::{Engine, EngineClock, LiveSender};
pub use font::{builtin_font, has_drums, is_builtin, load_font};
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

/// rustysynth defaults to 0.5, which leaves typical piano music peaking
/// around -16 dBFS. This puts the demo near -6 dBFS; the limiter below
/// catches the rare dense chord that would go over.
const MASTER_GAIN: f32 = 3.0;

/// Per-font output processing: the built-in piano gets its calibrated
/// voicing (see [`tone`]); any other SoundFont is left as authored.
pub(crate) struct Voicing {
    pub tone: Option<tone::Tone>,
    pub velocity: [u8; 128],
}

impl Voicing {
    pub fn for_font(font: &std::sync::Arc<SoundFont>, sample_rate: u32) -> Self {
        if font::is_builtin(font) {
            Self {
                tone: Some(tone::Tone::new(sample_rate)),
                velocity: tone::velocity_table(tone::VELOCITY_EXPONENT),
            }
        } else {
            Self { tone: None, velocity: tone::velocity_table(1.0) }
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
    s.maximum_polyphony = 128;
    let mut synth = rustysynth::Synthesizer::new(font, &s)
        .map_err(|e| AudioError::SoundFont(format!("{e:?}")))?;
    synth.set_master_volume(MASTER_GAIN);
    Ok(synth)
}

/// Soft limiter: transparent below 0.8, then a tanh knee that approaches
/// but never reaches full scale. Stateless, so offline renders stay
/// bit-reproducible and identical to playback.
#[inline]
pub fn limit(x: f32) -> f32 {
    const KNEE: f32 = 0.8;
    let a = x.abs();
    if a <= KNEE {
        x
    } else {
        x.signum() * (KNEE + (1.0 - KNEE) * ((a - KNEE) / (1.0 - KNEE)).tanh())
    }
}
