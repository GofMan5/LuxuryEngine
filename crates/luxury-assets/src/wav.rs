//! Pure-Rust RIFF/WAVE PCM audio importer (no external audio-codec crates).
//!
//! Supports uncompressed PCM (`u8`, `i16`, `i24`) and IEEE 32-bit float (`f32`)
//! in mono or stereo, bounded by [`MAX_WAV_BYTES`]. Outputs interleaved stereo
//! `[left, right]` frames normalized to `-1.0..=1.0`.
use std::{fmt, io::Read as _, path::Path};

/// Largest single WAV file accepted by the importer (32 MiB).
pub const MAX_WAV_BYTES: usize = 32 * 1024 * 1024;
pub const MIN_SAMPLE_RATE: u32 = 8_000;
pub const MAX_SAMPLE_RATE: u32 = 192_000;

#[derive(Debug, Clone, PartialEq)]
pub struct WavAsset {
    pub sample_rate: u32,
    pub channels: u16,
    pub frames: Vec<[f32; 2]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WavError {
    Io(String),
    Malformed(&'static str),
    Unsupported(&'static str),
    TooLarge(&'static str),
}

impl fmt::Display for WavError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(what) => write!(f, "WAV_IO {what}"),
            Self::Malformed(what) => write!(f, "WAV_MALFORMED {what}"),
            Self::Unsupported(what) => write!(f, "WAV_UNSUPPORTED {what}"),
            Self::TooLarge(what) => write!(f, "WAV_TOO_LARGE {what}"),
        }
    }
}

impl std::error::Error for WavError {}

/// Loads and decodes a bounded RIFF/WAVE file from disk.
pub fn load_wav(path: &Path) -> Result<WavAsset, WavError> {
    let file = std::fs::File::open(path).map_err(|e| WavError::Io(e.to_string()))?;
    let mut bytes = Vec::new();
    file.take(MAX_WAV_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| WavError::Io(e.to_string()))?;
    if bytes.len() > MAX_WAV_BYTES {
        return Err(WavError::TooLarge("WAV file exceeds 32 MiB"));
    }
    load_wav_from_bytes(&bytes)
}

/// Decodes a bounded RIFF/WAVE payload in memory.
pub fn load_wav_from_bytes(bytes: &[u8]) -> Result<WavAsset, WavError> {
    if bytes.len() > MAX_WAV_BYTES {
        return Err(WavError::TooLarge("WAV payload exceeds 32 MiB"));
    }
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(WavError::Malformed("missing RIFF/WAVE header"));
    }
    let riff_size = u32::from_le_bytes(bytes[4..8].try_into().expect("4 bytes")) as usize;
    let max_end = bytes.len().min(riff_size.saturating_add(8));

    let mut fmt_spec: Option<(u16, u16, u32, u16)> = None;
    let mut data_slice: Option<&[u8]> = None;
    let mut offset = 12usize;
    while offset.saturating_add(8) <= max_end {
        let tag = &bytes[offset..offset + 4];
        let size =
            u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().expect("4 bytes")) as usize;
        offset += 8;
        let Some(end) = offset.checked_add(size) else {
            return Err(WavError::Malformed("WAV chunk length overflow"));
        };
        if end > max_end {
            return Err(WavError::Malformed("WAV chunk truncated past RIFF bounds"));
        }
        let chunk = &bytes[offset..end];
        if tag == b"fmt " {
            if chunk.len() < 16 {
                return Err(WavError::Malformed("fmt chunk shorter than 16 bytes"));
            }
            let format = u16::from_le_bytes([chunk[0], chunk[1]]);
            let channels = u16::from_le_bytes([chunk[2], chunk[3]]);
            let sample_rate = u32::from_le_bytes(chunk[4..8].try_into().expect("4 bytes"));
            let bits_per_sample = u16::from_le_bytes([chunk[14], chunk[15]]);
            fmt_spec = Some((format, channels, sample_rate, bits_per_sample));
        } else if tag == b"data" {
            data_slice = Some(chunk);
        }
        // RIFF chunks are padded to even byte boundaries.
        offset = end + (size & 1);
    }

    let (format, channels, sample_rate, bits_per_sample) =
        fmt_spec.ok_or(WavError::Malformed("missing fmt chunk"))?;
    let data = data_slice.ok_or(WavError::Malformed("missing data chunk"))?;

    if !(1..=2).contains(&channels) {
        return Err(WavError::Unsupported("WAV only supports 1 or 2 channels"));
    }
    if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate) {
        return Err(WavError::Unsupported(
            "WAV sample_rate must be in 8000..=192000",
        ));
    }
    let bytes_per_sample = match (format, bits_per_sample) {
        (1, 8) => 1usize,
        (1, 16) => 2usize,
        (1, 24) => 3usize,
        (3, 32) => 4usize,
        (1 | 3, _) => return Err(WavError::Unsupported("unsupported PCM/float bit depth")),
        _ => return Err(WavError::Unsupported("only PCM (1) or IEEE float (3) WAV")),
    };
    let frame_bytes = bytes_per_sample * usize::from(channels);
    if !data.len().is_multiple_of(frame_bytes) || data.is_empty() {
        return Err(WavError::Malformed("WAV data length misaligned or empty"));
    }

    let frame_count = data.len() / frame_bytes;
    let mut frames = Vec::with_capacity(frame_count);
    for frame in data.chunks_exact(frame_bytes) {
        let left = decode_sample(&frame[..bytes_per_sample], format, bits_per_sample)?;
        let right = if channels == 2 {
            decode_sample(&frame[bytes_per_sample..], format, bits_per_sample)?
        } else {
            left
        };
        frames.push([left, right]);
    }
    Ok(WavAsset {
        sample_rate,
        channels,
        frames,
    })
}

fn decode_sample(bytes: &[u8], format: u16, bits: u16) -> Result<f32, WavError> {
    let val = match (format, bits) {
        (1, 8) => (f32::from(bytes[0]) - 128.0) / 128.0,
        (1, 16) => f32::from(i16::from_le_bytes([bytes[0], bytes[1]])) / 32768.0,
        (1, 24) => {
            let sign = if bytes[2] & 0x80 != 0 { 0xFF } else { 0x00 };
            let raw = i32::from_le_bytes([bytes[0], bytes[1], bytes[2], sign]);
            (raw as f32) / 8_388_608.0
        }
        (3, 32) => {
            let v = f32::from_le_bytes(bytes[..4].try_into().expect("4 bytes"));
            if !v.is_finite() {
                return Err(WavError::Malformed("WAV float sample is NaN or infinite"));
            }
            v.clamp(-1.0, 1.0)
        }
        _ => return Err(WavError::Unsupported("unsupported WAV sample encoding")),
    };
    Ok(val.clamp(-1.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_pcm16_wav(sample_rate: u32, channels: u16, samples: &[i16]) -> Vec<u8> {
        let data_len = (samples.len() * 2) as u32;
        let riff_len = 36 + data_len;
        let byte_rate = sample_rate * u32::from(channels) * 2;
        let block_align = channels * 2;
        let mut out = Vec::with_capacity(44 + data_len as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&riff_len.to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&sample_rate.to_le_bytes());
        out.extend_from_slice(&byte_rate.to_le_bytes());
        out.extend_from_slice(&block_align.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        for s in samples {
            out.extend_from_slice(&s.to_le_bytes());
        }
        out
    }

    #[test]
    fn decodes_mono_and_stereo_pcm16_and_rejects_corrupt_headers() {
        let mono_bytes = encode_pcm16_wav(48_000, 1, &[0, 16384, -16384, 32767]);
        let mono = load_wav_from_bytes(&mono_bytes).unwrap();
        assert_eq!(mono.sample_rate, 48_000);
        assert_eq!(mono.channels, 1);
        assert_eq!(mono.frames.len(), 4);
        assert!((mono.frames[1][0] - 0.5).abs() < 1e-4);
        assert_eq!(mono.frames[1][0], mono.frames[1][1]);

        let stereo_bytes = encode_pcm16_wav(44_100, 2, &[-32768, 32767, 0, 16384]);
        let stereo = load_wav_from_bytes(&stereo_bytes).unwrap();
        assert_eq!(stereo.frames.len(), 2);
        assert!((stereo.frames[0][0] + 1.0).abs() < 1e-4);
        assert!(stereo.frames[0][1] > 0.99);

        assert!(matches!(
            load_wav_from_bytes(b"NOT_RIFF_1234"),
            Err(WavError::Malformed(_))
        ));
    }
}
