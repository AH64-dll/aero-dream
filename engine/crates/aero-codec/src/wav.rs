//! RIFF/WAVE reader and writer supporting 8, 16, 24, 32-bit PCM and 32-bit IEEE float.
use crate::error::{CodecError, Result};
use crate::image::AudioBuffer;

/// Sample encoding used when writing WAV files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WavFormat {
    Pcm8,
    Pcm16,
    Pcm24,
    Pcm32,
    Float32,
}

const GUID_PCM: [u8; 16] = [
    0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71,
];
const GUID_FLOAT: [u8; 16] = [
    0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71,
];

/// Decodes a WAV byte slice into interleaved normalized f32 samples, enforcing `max_bytes`.
pub fn decode_wav(input: &[u8], max_bytes: usize) -> Result<AudioBuffer> {
    if input.len() < 12 || &input[0..4] != b"RIFF" || &input[8..12] != b"WAVE" {
        return Err(CodecError::invalid("bad RIFF/WAVE header"));
    }
    let riff_size = u32::from_le_bytes([input[4], input[5], input[6], input[7]]) as usize;
    let riff_end = input.len().min(riff_size.saturating_add(8));
    let mut pos = 12usize;
    let mut fmt: Option<(u16, u16, u32, u16)> = None;
    let mut data_slice: Option<&[u8]> = None;

    while pos + 8 <= riff_end {
        let id = &input[pos..pos + 4];
        let sz = u32::from_le_bytes([input[pos + 4], input[pos + 5], input[pos + 6], input[pos + 7]])
            as usize;
        let start = pos + 8;
        let end = start.checked_add(sz).ok_or_else(|| CodecError::invalid("WAV chunk overflow"))?;
        if end > input.len() {
            return Err(CodecError::eof("WAV chunk truncated").at(pos));
        }
        let body = &input[start..end];
        if id == b"fmt " {
            if body.len() < 16 {
                return Err(CodecError::invalid("WAV fmt chunk too short"));
            }
            let mut tag = u16::from_le_bytes([body[0], body[1]]);
            let channels = u16::from_le_bytes([body[2], body[3]]);
            let sample_rate = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
            let bits = u16::from_le_bytes([body[14], body[15]]);
            if tag == 0xFFFE {
                if body.len() < 40 {
                    return Err(CodecError::invalid("WAV extensible fmt too short"));
                }
                let guid = &body[24..40];
                tag = if guid == GUID_PCM {
                    1
                } else if guid == GUID_FLOAT {
                    3
                } else {
                    return Err(CodecError::unsupported("unsupported WAV extensible subformat"));
                };
            }
            fmt = Some((tag, channels, sample_rate, bits));
        } else if id == b"data" {
            data_slice = Some(body);
        }
        pos = end.saturating_add(sz & 1);
    }

    let (tag, channels, sample_rate, bits) = fmt.ok_or_else(|| CodecError::invalid("missing WAV fmt"))?;
    let raw = data_slice.ok_or_else(|| CodecError::invalid("missing WAV data"))?;
    if channels == 0 || sample_rate == 0 {
        return Err(CodecError::invalid("WAV zero channels or sample rate"));
    }
    let bps = match (tag, bits) {
        (1, 8) => 1usize,
        (1, 16) => 2,
        (1, 24) => 3,
        (1, 32) | (3, 32) => 4,
        _ => return Err(CodecError::unsupported(format!("unsupported WAV format tag={tag} bits={bits}"))),
    };
    let sample_count = raw.len() / bps;
    let out_bytes = sample_count.checked_mul(4).ok_or_else(|| CodecError::limit("WAV output overflow"))?;
    if out_bytes > max_bytes {
        return Err(CodecError::limit("WAV decoded audio exceeds limit"));
    }
    let usable = (sample_count / channels as usize) * channels as usize;
    let mut samples = Vec::with_capacity(usable);
    for i in 0..usable {
        let o = i * bps;
        let s = match (tag, bits) {
            (1, 8) => (raw[o] as f32 - 128.0) / 128.0,
            (1, 16) => i16::from_le_bytes([raw[o], raw[o + 1]]) as f32 / 32_768.0,
            (1, 24) => {
                let v = ((raw[o] as i32) | ((raw[o + 1] as i32) << 8) | ((raw[o + 2] as i32) << 16))
                    << 8
                    >> 8;
                v as f32 / 8_388_608.0
            }
            (1, 32) => {
                i32::from_le_bytes([raw[o], raw[o + 1], raw[o + 2], raw[o + 3]]) as f32 / 2_147_483_648.0
            }
            _ => f32::from_le_bytes([raw[o], raw[o + 1], raw[o + 2], raw[o + 3]]),
        };
        samples.push(s);
    }
    Ok(AudioBuffer { sample_rate, channels, samples })
}

/// Encodes an `AudioBuffer` into canonical RIFF/WAVE bytes using `format`.
pub fn encode_wav(audio: &AudioBuffer, format: WavFormat) -> Result<Vec<u8>> {
    if audio.channels == 0 || audio.sample_rate == 0 {
        return Err(CodecError::invalid("WAV zero channels or sample rate"));
    }
    if audio.samples.len() % audio.channels as usize != 0 {
        return Err(CodecError::invalid("WAV samples not divisible by channel count"));
    }
    let (tag, bits, bps): (u16, u16, usize) = match format {
        WavFormat::Pcm8 => (1, 8, 1),
        WavFormat::Pcm16 => (1, 16, 2),
        WavFormat::Pcm24 => (1, 24, 3),
        WavFormat::Pcm32 => (1, 32, 4),
        WavFormat::Float32 => (3, 32, 4),
    };
    let data_bytes = audio.samples.len().checked_mul(bps).ok_or_else(|| CodecError::limit("WAV too large"))?;
    if data_bytes > u32::MAX as usize - 36 {
        return Err(CodecError::limit("WAV exceeds 4 GiB RIFF limit"));
    }
    let block_align = audio.channels * bits / 8;
    let byte_rate = audio.sample_rate * block_align as u32;
    let mut out = Vec::with_capacity(44 + data_bytes);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36u32 + data_bytes as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&tag.to_le_bytes());
    out.extend_from_slice(&audio.channels.to_le_bytes());
    out.extend_from_slice(&audio.sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data_bytes as u32).to_le_bytes());

    for &s in &audio.samples {
        let c = if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
        match format {
            WavFormat::Pcm8 => out.push(((c * 127.0).round() as i32 + 128).clamp(0, 255) as u8),
            WavFormat::Pcm16 => out.extend_from_slice(&((c * 32_767.0).round() as i16).to_le_bytes()),
            WavFormat::Pcm24 => {
                let v = (c * 8_388_607.0).round() as i32;
                let b = v.to_le_bytes();
                out.extend_from_slice(&b[..3]);
            }
            WavFormat::Pcm32 => {
                let v = (c as f64 * 2_147_483_647.0).round() as i32;
                out.extend_from_slice(&v.to_le_bytes());
            }
            WavFormat::Float32 => out.extend_from_slice(&s.to_le_bytes()),
        }
    }
    Ok(out)
}
