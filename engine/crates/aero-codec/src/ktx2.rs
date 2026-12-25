//! KTX2 2.0 container decoder for uncompressed BC1/3/4/5/7 and RGBA8 mip chains.
use crate::bc::BcFormat;
use crate::dds::{mip_byte_size, CompressedTexture};
use crate::error::{CodecError, Result};

const KTX2_MAGIC: [u8; 12] = [
    0xAB, 0x4B, 0x54, 0x58, 0x20, 0x32, 0x30, 0xBB, 0x0D, 0x0A, 0x1A, 0x0A,
];
const HEADER_LEN: usize = 80;
const LEVEL_ENTRY_LEN: usize = 24;

/// Decodes a `.ktx2` file buffer into a mip chain ordered finest (0) to coarsest.
pub fn decode_ktx2(input: &[u8], max_bytes: usize) -> Result<CompressedTexture> {
    if input.len() < HEADER_LEN || input[0..12] != KTX2_MAGIC {
        return Err(CodecError::invalid("bad KTX2 signature or truncated header").at(0));
    }
    let vk_format = ru32(input, 12)?;
    let width = ru32(input, 20)?;
    let height = ru32(input, 24)?;
    let depth = ru32(input, 28)?;
    let layer_count = ru32(input, 32)?;
    let face_count = ru32(input, 36)?;
    let level_count = ru32(input, 40)?;
    let supercomp = ru32(input, 44)?;

    if depth > 1 || layer_count > 1 || face_count != 1 {
        return Err(CodecError::unsupported(format!(
            "KTX2 only supports 2D single-face textures (got depth={depth}, layers={layer_count}, faces={face_count})"
        ))
        .at(28));
    }
    if supercomp != 0 {
        return Err(CodecError::unsupported(format!(
            "KTX2 supercompression scheme {supercomp} is unsupported (export with supercompression 0)"
        ))
        .at(44));
    }
    let levels = level_count.max(1) as usize;
    if width == 0 || height == 0 || width > 16_384 || height > 16_384 || levels > 16 {
        return Err(CodecError::invalid(format!(
            "KTX2 dimensions {width}x{height} ({levels} levels) out of range"
        ))
        .at(20));
    }
    let (format, srgb) = vk_to_format(vk_format)?;
    let idx_end = HEADER_LEN
        .checked_add(levels * LEVEL_ENTRY_LEN)
        .ok_or_else(|| CodecError::invalid("KTX2 level index overflow").at(HEADER_LEN))?;
    if idx_end > input.len() {
        return Err(CodecError::eof("truncated KTX2 level index").at(HEADER_LEN));
    }

    let mut total = 0usize;
    let mut mips = Vec::with_capacity(levels);
    for m in 0..levels {
        let eo = HEADER_LEN + m * LEVEL_ENTRY_LEN;
        let offset = ru64(input, eo)? as usize;
        let byte_len = ru64(input, eo + 8)? as usize;
        let uncomp_len = ru64(input, eo + 16)? as usize;
        let mw = (width >> m).max(1);
        let mh = (height >> m).max(1);
        let want_len = mip_byte_size(format, mw, mh)?;
        if byte_len != uncomp_len || byte_len < want_len {
            return Err(CodecError::invalid(format!(
                "KTX2 level {m} byteLength {byte_len} invalid for {mw}x{mh} (need {want_len})"
            ))
            .at(eo));
        }
        total = total.checked_add(want_len).ok_or_else(|| CodecError::limit("KTX2 size overflow"))?;
        if total > max_bytes {
            return Err(CodecError::limit("KTX2 decoded bytes exceed limit").at(eo));
        }
        let end = offset
            .checked_add(want_len)
            .ok_or_else(|| CodecError::invalid("KTX2 level offset overflow").at(eo))?;
        let slice = input.get(offset..end).ok_or_else(|| {
            CodecError::eof(format!("KTX2 level {m} data truncated at byte {offset}")).at(offset)
        })?;
        mips.push(slice.to_vec());
    }
    Ok(CompressedTexture { width, height, format, srgb, mips })
}

fn vk_to_format(vk: u32) -> Result<(Option<BcFormat>, bool)> {
    match vk {
        37 => Ok((None, false)),               // R8G8B8A8_UNORM
        43 => Ok((None, true)),                // R8G8B8A8_SRGB
        131 | 133 => Ok((Some(BcFormat::Bc1), false)), // BC1_RGB/RGBA_UNORM
        132 | 134 => Ok((Some(BcFormat::Bc1), true)),  // BC1_RGB/RGBA_SRGB
        137 => Ok((Some(BcFormat::Bc3), false)),       // BC3_UNORM
        138 => Ok((Some(BcFormat::Bc3), true)),        // BC3_SRGB
        139 => Ok((Some(BcFormat::Bc4), false)),       // BC4_UNORM
        141 => Ok((Some(BcFormat::Bc5), false)),       // BC5_UNORM
        145 => Ok((Some(BcFormat::Bc7), false)),       // BC7_UNORM
        146 => Ok((Some(BcFormat::Bc7), true)),        // BC7_SRGB
        other => Err(CodecError::unsupported(format!(
            "unsupported KTX2 vkFormat {other} (use BC1/BC3/BC4/BC5/BC7 or R8G8B8A8)"
        ))
        .at(12)),
    }
}

fn ru32(b: &[u8], off: usize) -> Result<u32> {
    let s = b.get(off..off + 4).ok_or_else(|| CodecError::eof("truncated KTX2 u32").at(off))?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}
fn ru64(b: &[u8], off: usize) -> Result<u64> {
    let s = b.get(off..off + 8).ok_or_else(|| CodecError::eof("truncated KTX2 u64").at(off))?;
    Ok(u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
}
