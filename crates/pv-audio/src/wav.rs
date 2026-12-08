//! WAV output: 32-bit float, the lossless intermediate handed to the muxer.
//!
//! Past 4 GiB of samples (about three hours of 48 kHz stereo) the RIFF size
//! fields overflow, so long files are written as RF64 (EBU Tech 3306), which
//! ffmpeg and every DAW read.

use std::io::Write;

/// Writes the header for `frames` frames of `channels`-channel float audio.
/// The samples follow with [`write_samples`].
pub fn write_header<W: Write>(
    w: &mut W,
    frames: u64,
    channels: u16,
    sample_rate: u32,
) -> std::io::Result<()> {
    let block = channels * 4;
    let data_len = frames * block as u64;
    // RIFF size counts everything after its own 8 bytes: "WAVE" + fmt + data.
    let riff_len = 4 + (8 + 16) + 8 + data_len;
    let rf64 = riff_len > u32::MAX as u64;
    if rf64 {
        w.write_all(b"RF64")?;
        w.write_all(&u32::MAX.to_le_bytes())?;
        w.write_all(b"WAVE")?;
        w.write_all(b"ds64")?;
        w.write_all(&28u32.to_le_bytes())?;
        // With the ds64 chunk (36 bytes) inside, the RIFF payload grows.
        w.write_all(&(riff_len + 36).to_le_bytes())?;
        w.write_all(&data_len.to_le_bytes())?;
        w.write_all(&frames.to_le_bytes())?;
        w.write_all(&0u32.to_le_bytes())?; // no extra size table
    } else {
        w.write_all(b"RIFF")?;
        w.write_all(&(riff_len as u32).to_le_bytes())?;
        w.write_all(b"WAVE")?;
    }
    w.write_all(b"fmt ")?;
    w.write_all(&16u32.to_le_bytes())?;
    w.write_all(&3u16.to_le_bytes())?; // IEEE float
    w.write_all(&channels.to_le_bytes())?;
    w.write_all(&sample_rate.to_le_bytes())?;
    w.write_all(&(sample_rate * block as u32).to_le_bytes())?;
    w.write_all(&block.to_le_bytes())?;
    w.write_all(&32u16.to_le_bytes())?;
    w.write_all(b"data")?;
    w.write_all(&(if rf64 { u32::MAX } else { data_len as u32 }).to_le_bytes())
}

/// Appends interleaved samples after [`write_header`].
pub fn write_samples<W: Write>(w: &mut W, interleaved: &[f32]) -> std::io::Result<()> {
    let mut buf = Vec::with_capacity(interleaved.len().min(1 << 16) * 4);
    for chunk in interleaved.chunks(1 << 16) {
        buf.clear();
        for v in chunk {
            buf.extend_from_slice(&v.to_le_bytes());
        }
        w.write_all(&buf)?;
    }
    Ok(())
}

/// A whole file at once.
pub fn write_f32<W: Write>(
    mut w: W,
    interleaved: &[f32],
    channels: u16,
    sample_rate: u32,
) -> std::io::Result<()> {
    let frames = (interleaved.len() / channels.max(1) as usize) as u64;
    write_header(&mut w, frames, channels, sample_rate)?;
    write_samples(&mut w, interleaved)?;
    w.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(frames: u64) -> Vec<u8> {
        let mut v = Vec::new();
        write_header(&mut v, frames, 2, 48_000).unwrap();
        v
    }

    #[test]
    fn short_files_are_plain_riff() {
        let h = header(1000);
        assert_eq!(&h[..4], b"RIFF");
        assert_eq!(h.len(), 44);
        assert_eq!(u32::from_le_bytes(h[40..44].try_into().unwrap()), 8000);
        assert_eq!(u32::from_le_bytes(h[4..8].try_into().unwrap()), 36 + 8000);
    }

    #[test]
    fn files_over_4_gib_are_rf64() {
        let frames = 4 * 3600 * 48_000u64; // four hours
        let h = header(frames);
        assert_eq!(&h[..4], b"RF64");
        assert_eq!(&h[12..16], b"ds64");
        assert_eq!(h.len(), 44 + 36);
        let data = u64::from_le_bytes(h[28..36].try_into().unwrap());
        assert_eq!(data, frames * 8);
        let riff = u64::from_le_bytes(h[20..28].try_into().unwrap());
        assert_eq!(riff, h.len() as u64 - 8 + data);
        assert_eq!(u64::from_le_bytes(h[36..44].try_into().unwrap()), frames);
        assert_eq!(&h[h.len() - 8..h.len() - 4], b"data");
    }
}
