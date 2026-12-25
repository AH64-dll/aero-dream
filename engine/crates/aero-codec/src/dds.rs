//! DDS texture container decoder (DX9 FOURCC and DX10 headers) for BC1/3/4/5/7 and RGBA8.
use crate::bc::BcFormat;
use crate::error::{CodecError, Result};

const DDS_MAGIC: &[u8; 4] = b"DDS ";
const DDS_HEADER_LEN: usize = 124;
const DX10_HEADER_LEN: usize = 20;
const DDSD_MIPMAPCOUNT: u32 = 0x20000;
const DDPF_FOURCC: u32 = 0x4;
const DDPF_RGB: u32 = 0x40;

/// Decoded compressed (or RGBA8) texture with full mip chain ordered finest (0) to coarsest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompressedTexture {
    pub width: u32,
    pub height: u32,
    /// `None` means uncompressed RGBA8.
    pub format: Option<BcFormat>,
    pub srgb: bool,
    pub mips: Vec<Vec<u8>>,
}

/// Decodes a `.dds` file buffer (DX9 or DX10 header) into a mip chain, enforcing `max_bytes`.
pub fn decode_dds(input: &[u8], max_bytes: usize) -> Result<CompressedTexture> {
    if input.len() < 4 + DDS_HEADER_LEN || &input[0..4] != DDS_MAGIC {
        return Err(CodecError::invalid("bad DDS magic or truncated header").at(0));
    }
    let hdr = &input[4..4 + DDS_HEADER_LEN];
    let hdr_size = ru32(hdr, 0)?;
    if hdr_size != DDS_HEADER_LEN as u32 {
        return Err(CodecError::invalid(format!("DDS dwSize {hdr_size} != 124")).at(4));
    }
    let flags = ru32(hdr, 4)?;
    let height = ru32(hdr, 8)?;
    let width = ru32(hdr, 12)?;
    let raw_mips = if (flags & DDSD_MIPMAPCOUNT) != 0 { ru32(hdr, 24)? } else { 1 };
    let mip_count = raw_mips.max(1) as usize;
    if width == 0 || height == 0 || width > 16_384 || height > 16_384 || mip_count > 16 {
        return Err(CodecError::invalid(format!(
            "DDS dimensions {width}x{height} ({mip_count} mips) out of range"
        ))
        .at(12));
    }
    let pf_size = ru32(hdr, 72)?;
    if pf_size != 32 {
        return Err(CodecError::invalid(format!("DDS pixelformat size {pf_size} != 32")).at(76));
    }
    let pf_flags = ru32(hdr, 76)?;
    let fourcc = &hdr[80..84];
    let mut data_off = 4 + DDS_HEADER_LEN;

    let (format, srgb) = if (pf_flags & DDPF_FOURCC) != 0 {
        match fourcc {
            b"DXT1" => (Some(BcFormat::Bc1), false),
            b"DXT5" => (Some(BcFormat::Bc3), false),
            b"ATI1" | b"BC4U" => (Some(BcFormat::Bc4), false),
            b"ATI2" | b"BC5U" => (Some(BcFormat::Bc5), false),
            b"DX10" => {
                let d10 = input
                    .get(data_off..data_off + DX10_HEADER_LEN)
                    .ok_or_else(|| CodecError::eof("truncated DDS DX10 header").at(data_off))?;
                let dxgi = ru32(d10, 0)?;
                let dim = ru32(d10, 4)?;
                if dim != 3 {
                    return Err(CodecError::unsupported(format!(
                        "unsupported DDS resourceDimension {dim} (only 2D textures supported)"
                    ))
                    .at(data_off + 4));
                }
                let arr = ru32(d10, 12)?;
                if arr > 1 {
                    return Err(CodecError::unsupported(format!(
                        "DDS texture arrays (arraySize={arr}) are not supported"
                    ))
                    .at(data_off + 12));
                }
                data_off += DX10_HEADER_LEN;
                dxgi_to_format(dxgi, data_off - DX10_HEADER_LEN)?
            }
            other => {
                let name = std::str::from_utf8(other).unwrap_or("????");
                return Err(CodecError::unsupported(format!(
                    "unsupported DDS FOURCC '{name}' (use DXT1/DXT5/BC4U/BC5U/DX10 BC7)"
                ))
                .at(84));
            }
        }
    } else if (pf_flags & DDPF_RGB) != 0 && ru32(hdr, 84)? == 32 {
        (None, false)
    } else {
        return Err(CodecError::unsupported("unsupported DDS pixel format").at(76));
    };

    let (mut cw, mut ch) = (width, height);
    let mut total = 0usize;
    let mut mips = Vec::with_capacity(mip_count);
    for m in 0..mip_count {
        let len = mip_byte_size(format, cw, ch)?;
        total = total.checked_add(len).ok_or_else(|| CodecError::limit("DDS size overflow"))?;
        if total > max_bytes {
            return Err(CodecError::limit("DDS decoded bytes exceed limit").at(data_off));
        }
        let end = data_off
            .checked_add(len)
            .ok_or_else(|| CodecError::invalid("DDS offset overflow").at(data_off))?;
        let slice = input.get(data_off..end).ok_or_else(|| {
            CodecError::eof(format!("DDS mip {m} ({cw}x{ch}) truncated at byte {data_off}"))
                .at(data_off)
        })?;
        mips.push(slice.to_vec());
        data_off = end;
        cw = (cw / 2).max(1);
        ch = (ch / 2).max(1);
    }
    Ok(CompressedTexture { width, height, format, srgb, mips })
}

fn dxgi_to_format(dxgi: u32, at: usize) -> Result<(Option<BcFormat>, bool)> {
    match dxgi {
        28 => Ok((None, false)),
        29 => Ok((None, true)),
        70 | 71 => Ok((Some(BcFormat::Bc1), false)),
        72 => Ok((Some(BcFormat::Bc1), true)),
        76 | 77 => Ok((Some(BcFormat::Bc3), false)),
        78 => Ok((Some(BcFormat::Bc3), true)),
        79 | 80 => Ok((Some(BcFormat::Bc4), false)),
        82 | 83 => Ok((Some(BcFormat::Bc5), false)),
        97 | 98 => Ok((Some(BcFormat::Bc7), false)),
        99 => Ok((Some(BcFormat::Bc7), true)),
        other => Err(CodecError::unsupported(format!("unsupported DXGI format {other}")).at(at)),
    }
}

pub(crate) fn mip_byte_size(format: Option<BcFormat>, w: u32, h: u32) -> Result<usize> {
    match format {
        Some(bc) => bc.encoded_size(w, h),
        None => (w as usize)
            .checked_mul(h as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| CodecError::limit("RGBA8 mip size overflow")),
    }
}

fn ru32(b: &[u8], off: usize) -> Result<u32> {
    let s = b.get(off..off + 4).ok_or_else(|| CodecError::eof("truncated DDS u32").at(off))?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}
