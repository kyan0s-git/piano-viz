//! The built-in concert grand: the Salamander Grand Piano (a Yamaha C5
//! recorded by Alexander Holm, CC-BY 3.0), six velocity layers of thirty
//! notes, each sampled in stereo.
//!
//! `tools/build_grand.py` keeps each note's attack and early decay, where
//! its character is, then a short seamless loop of the tail; the volume
//! envelope carries the decay on from there at the rate measured from that
//! very string. This file turns the result (`assets/grand.pvgrand`, Vorbis
//! inside) into a SoundFont, adding what a sample library leaves to the
//! instrument: dampers that stop bass strings slower than treble ones, top
//! strings with no dampers at all, and one string per key, so a re-struck
//! note replaces itself instead of piling up.

use crate::sf2::{self, Sample, Zone, generator as g};
use std::path::{Path, PathBuf};

const MAGIC: &[u8; 8] = b"PVGRAND2";
/// A note's left and right channels, or why it couldn't be decoded.
type Decoded = Result<(Vec<i16>, Vec<i16>), String>;
/// key, lokey, hikey, lovel, hivel, frames, loop start, loop end, hold,
/// decay, tuning, length.
const HEADER: usize = 33;
/// Keys from here up have no dampers on a grand: they ring on after the
/// key is let go, as on the real instrument.
pub const FIRST_UNDAMPED: u8 = 90;

/// Where the grand's samples can be: beside the program, in an installed
/// package's data folder, in a macOS bundle's resources, or, for builds
/// from source, the repository's `assets/`.
pub fn find() -> Option<PathBuf> {
    const NAME: &str = "grand.pvgrand";
    let mut places: Vec<PathBuf> = Vec::new();
    if let Some(p) = std::env::var_os("PIANO_VIZ_GRAND") {
        places.push(PathBuf::from(p));
    }
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf))
    {
        places.push(dir.join(NAME));
        places.push(dir.join("../share/piano-viz").join(NAME));
        places.push(dir.join("../Resources").join(NAME));
        places.push(dir.join("../lib/piano-viz").join(NAME));
    }
    places.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets").join(NAME));
    places.into_iter().find(|p| p.is_file())
}

struct Entry<'a> {
    key: u8,
    lokey: u8,
    hikey: u8,
    lovel: u8,
    frames: u32,
    loop_start: u32,
    loop_end: u32,
    hold: f32,
    /// dB per second, negative.
    decay: f32,
    /// Cents to tune this sample onto a concert stretch tuning.
    tune: f32,
    ogg: &'a [u8],
}

fn parse(bytes: &[u8]) -> Result<(u32, Vec<Entry<'_>>), String> {
    let bad = || "not a piano-viz grand file".to_owned();
    if bytes.len() < 16 || &bytes[..8] != MAGIC {
        return Err(bad());
    }
    let u32_at = |i: usize| -> Result<u32, String> {
        bytes.get(i..i + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).ok_or_else(bad)
    };
    let rate = u32_at(8)?;
    let count = u16::from_le_bytes([bytes[12], bytes[13]]) as usize;
    let note = u16::from_le_bytes([bytes[14], bytes[15]]) as usize;
    let mut at = 16 + note;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let h = bytes.get(at..at + HEADER).ok_or_else(bad)?;
        let f = |i: usize| f32::from_le_bytes(h[i..i + 4].try_into().unwrap());
        let u = |i: usize| u32::from_le_bytes(h[i..i + 4].try_into().unwrap());
        let len = u(29) as usize;
        let ogg = bytes.get(at + HEADER..at + HEADER + len).ok_or_else(bad)?;
        out.push(Entry {
            key: h[0],
            lokey: h[1],
            hikey: h[2],
            lovel: h[3],
            frames: u(5),
            loop_start: u(9),
            loop_end: u(13),
            hold: f(17),
            decay: f(21),
            tune: f(25),
            ogg,
        });
        at += HEADER + len;
    }
    Ok((rate, out))
}

/// Stereo Vorbis to separate left and right channels, exactly `frames` long.
fn decode(ogg: &[u8], frames: usize) -> Decoded {
    let mut r = lewton::inside_ogg::OggStreamReader::new(std::io::Cursor::new(ogg))
        .map_err(|e| format!("{e:?}"))?;
    let channels = r.ident_hdr.audio_channels as usize;
    let (mut l, mut rt) = (Vec::with_capacity(frames), Vec::with_capacity(frames));
    while let Some(pkt) = r.read_dec_packet_itl().map_err(|e| format!("{e:?}"))? {
        for f in pkt.chunks_exact(channels) {
            l.push(f[0]);
            rt.push(f[channels.min(2) - 1]);
        }
    }
    l.resize(frames, 0);
    rt.resize(frames, 0);
    Ok((l, rt))
}

/// The velocity actually sent to the synth for each played velocity.
///
/// The synth scales loudness by (v / 127)^2, but these samples already
/// carry the loudness of the stroke that made them. Salamander is voiced
/// for 73% velocity tracking on top of its layers, so the target is
/// 0.27 + 0.73 (v / 127)^2; sending sqrt of that gets it exactly.
pub fn velocity_table() -> [u8; 128] {
    let mut t = [0u8; 128];
    for (v, out) in t.iter_mut().enumerate().skip(1) {
        let x = v as f32 / 127.0;
        *out = (127.0 * (0.27 + 0.73 * x * x).sqrt()).round().clamp(1.0, 127.0) as u8;
    }
    t
}

/// How long a released key takes to fall silent (80 dB) once its damper
/// lands: heavy bass strings take longest.
fn damper_seconds(key: u8) -> f32 {
    let t = (key.saturating_sub(21)) as f32 / (FIRST_UNDAMPED - 21) as f32;
    1.6 * (0.3f32 / 1.6).powf(t)
}

/// Build the grand as SoundFont bytes from a `.pvgrand` file's contents.
/// Decoding is spread over every core; a second or two in all.
pub fn soundfont(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let (rate, entries) = parse(bytes)?;
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).min(8);
    let mut decoded: Vec<Decoded> = (0..entries.len()).map(|_| Err(String::new())).collect();
    let per = entries.len().div_ceil(threads);
    std::thread::scope(|s| {
        for (es, out) in entries.chunks(per).zip(decoded.chunks_mut(per)) {
            s.spawn(move || {
                for (e, o) in es.iter().zip(out) {
                    *o = decode(e.ogg, e.frames as usize);
                }
            });
        }
    });

    let table = velocity_table();
    // Layers in sent-velocity space: each layer from its own first velocity
    // to just below the next one's.
    let mut layer_starts: Vec<u8> = entries.iter().map(|e| e.lovel).collect();
    layer_starts.sort_unstable();
    layer_starts.dedup();
    let sent_range = |lovel: u8| {
        let i = layer_starts.iter().position(|&v| v == lovel).unwrap_or(0);
        let lo = if i == 0 { 1 } else { table[lovel as usize] };
        let hi = layer_starts.get(i + 1).map_or(127, |&next| table[next as usize] - 1);
        (lo, hi.max(lo))
    };

    let mut samples = Vec::with_capacity(entries.len() * 2);
    let mut zones = Vec::new();
    for (e, d) in entries.iter().zip(decoded) {
        let (l, r) = d.map_err(|err| format!("note {}: {err}", e.key))?;
        let first = samples.len();
        for (side, data) in [("L", l), ("R", r)] {
            samples.push(Sample {
                name: format!("{}{}{}", e.key, side, e.lovel),
                data,
                rate,
                root: e.key,
                loop_points: Some((e.loop_start, e.loop_end)),
            });
        }
        let ring = 80.0 / e.decay.abs().max(1.0);
        let cents = e.tune.round() as i16;
        let (coarse, fine) = (cents.div_euclid(100), cents.rem_euclid(100));
        let (coarse, fine) = if fine > 50 { (coarse + 1, fine - 100) } else { (coarse, fine) };
        let vel = sent_range(e.lovel);
        // One zone per key, so each key can be its own exclusive class:
        // striking a ringing key restarts its string.
        for key in e.lokey..=e.hikey {
            let release = if key >= FIRST_UNDAMPED { ring } else { damper_seconds(key) };
            for (side, pan) in [(0usize, -500i16), (1, 500)] {
                zones.push(Zone {
                    keys: (key, key),
                    velocities: vel,
                    sample: first + side,
                    generators: vec![
                        (g::PAN, pan),
                        (g::ATTACK_VOL_ENV, sf2::timecents(0.001)),
                        (g::HOLD_VOL_ENV, sf2::timecents(e.hold.max(0.001))),
                        (g::DECAY_VOL_ENV, sf2::timecents(ring)),
                        (g::SUSTAIN_VOL_ENV, 1440),
                        (g::RELEASE_VOL_ENV, sf2::timecents(release)),
                        (g::SAMPLE_MODES, 1),
                        (g::COARSE_TUNE, coarse),
                        (g::FINE_TUNE, fine),
                        (g::EXCLUSIVE_CLASS, (key as i16) * 2 + side as i16 + 1),
                    ],
                });
            }
        }
    }
    // The hall reverb comes from the mastering chain, not the synth.
    Ok(sf2::build(
        "piano-viz Concert Grand",
        &samples,
        &zones,
        &[(g::REVERB_SEND, 0), (g::CHORUS_SEND, 0)],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn velocity_table_is_monotonic_and_spans_the_layers() {
        let t = velocity_table();
        assert!(t.windows(2).skip(1).all(|w| w[0] <= w[1]));
        assert_eq!(t[127], 127);
        assert!(t[1] > 60 && t[1] < 70, "softest still sounds: {}", t[1]);
    }

    #[test]
    fn dampers_are_slower_in_the_bass() {
        assert!(damper_seconds(21) > damper_seconds(60));
        assert!(damper_seconds(60) > damper_seconds(89));
        assert!(damper_seconds(89) >= 0.29);
    }

    #[test]
    fn the_shipped_grand_loads_and_plays() {
        let Some(path) = find() else { return };
        let bytes = std::fs::read(path).unwrap();
        let sf = soundfont(&bytes).unwrap();
        let font = rustysynth::SoundFont::new(&mut std::io::Cursor::new(sf)).unwrap();
        let mut synth = rustysynth::Synthesizer::new(
            &std::sync::Arc::new(font),
            &rustysynth::SynthesizerSettings::new(48_000),
        )
        .unwrap();
        synth.note_on(0, 60, 100);
        let (mut l, mut r) = (vec![0f32; 4800], vec![0f32; 4800]);
        synth.render(&mut l, &mut r);
        let peak = l.iter().chain(&r).fold(0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.01, "middle C is silent: {peak}");
    }
}
