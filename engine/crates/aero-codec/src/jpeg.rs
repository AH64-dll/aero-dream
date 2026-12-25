//! JPEG decoder: baseline (SOF0) and progressive (SOF2), all common subsampling, DRI/RST, APP14.
use crate::error::{CodecError, Result};
use crate::image::{checked_image_bytes, RgbaImage};
use crate::jpeg_huff::{idct_8x8, JpegHuff, ZIGZAG};
use crate::jpeg_scan::decode_scan;

#[derive(Clone)]
pub(crate) struct Component {
    pub(crate) id: u8,
    pub(crate) h: usize,
    pub(crate) v: usize,
    pub(crate) qt: usize,
    pub(crate) bw: usize,
    pub(crate) bh: usize,
    pub(crate) dc_pred: i32,
    pub(crate) blocks: Vec<[i16; 64]>,
    pub(crate) pixels: Vec<u8>,
}

pub(crate) struct ScanComp {
    pub(crate) ci: usize,
    pub(crate) dc_tbl: usize,
    pub(crate) ac_tbl: usize,
}

/// Decodes a baseline or progressive JPEG into top-left RGBA8, enforcing `max_bytes`.
pub fn decode_jpeg(input: &[u8], max_bytes: usize) -> Result<RgbaImage> {
    if input.len() < 4 || input[0] != 0xFF || input[1] != 0xD8 {
        return Err(CodecError::invalid("bad JPEG SOI marker"));
    }
    let mut pos = 2usize;
    let mut quant: [Option<[u16; 64]>; 4] = [None, None, None, None];
    let mut dc_huff: [Option<JpegHuff>; 4] = [None, None, None, None];
    let mut ac_huff: [Option<JpegHuff>; 4] = [None, None, None, None];
    let mut comps: Vec<Component> = Vec::new();
    let mut width = 0u32;
    let mut height = 0u32;
    let mut progressive = false;
    let mut max_h = 1usize;
    let mut max_v = 1usize;
    let mut restart_interval = 0usize;
    let mut adobe_transform: Option<u8> = None;
    let mut started = false;

    while pos < input.len() {
        while pos < input.len() && input[pos] != 0xFF {
            pos += 1;
        }
        while pos < input.len() && input[pos] == 0xFF {
            pos += 1;
        }
        if pos >= input.len() {
            break;
        }
        let marker = input[pos];
        pos += 1;
        match marker {
            0xD9 => break, // EOI
            0x01 | 0xD0..=0xD7 => continue,
            0xDB => {
                let seg = read_segment(input, &mut pos)?;
                parse_dqt(seg, &mut quant)?;
            }
            0xC4 => {
                let seg = read_segment(input, &mut pos)?;
                parse_dht(seg, &mut dc_huff, &mut ac_huff)?;
            }
            0xDD => {
                let seg = read_segment(input, &mut pos)?;
                if seg.len() != 2 {
                    return Err(CodecError::invalid("bad JPEG DRI length"));
                }
                restart_interval = u16::from_be_bytes([seg[0], seg[1]]) as usize;
            }
            0xEE => {
                let seg = read_segment(input, &mut pos)?;
                if seg.len() >= 12 && &seg[..5] == b"Adobe" {
                    adobe_transform = Some(seg[11]);
                }
            }
            0xC0 | 0xC1 | 0xC2 => {
                if started {
                    return Err(CodecError::invalid("duplicate JPEG SOF marker"));
                }
                progressive = marker == 0xC2;
                let seg = read_segment(input, &mut pos)?;
                let (w, h, mh, mv, c) = parse_sof(seg, max_bytes)?;
                width = w;
                height = h;
                max_h = mh;
                max_v = mv;
                comps = c;
                started = true;
            }
            0xDA => {
                if !started {
                    return Err(CodecError::invalid("JPEG SOS before SOF"));
                }
                let seg = read_segment(input, &mut pos)?;
                let (scan_comps, ss, se, ah, al) = parse_sos(seg, &comps)?;
                let next_pos = decode_scan(
                    input,
                    pos,
                    progressive,
                    max_h,
                    max_v,
                    width as usize,
                    height as usize,
                    restart_interval,
                    &mut comps,
                    &scan_comps,
                    &dc_huff,
                    &ac_huff,
                    ss,
                    se,
                    ah,
                    al,
                )?;
                pos = next_pos;
            }
            0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => {
                return Err(CodecError::unsupported("unsupported JPEG frame type"));
            }
            _ => {
                let _ = read_segment(input, &mut pos)?;
            }
        }
    }

    if !started || comps.is_empty() {
        return Err(CodecError::invalid("JPEG missing frame data"));
    }
    for comp in &mut comps {
        let qt = quant[comp.qt].ok_or_else(|| CodecError::invalid("missing JPEG quant table"))?;
        comp.pixels = vec![0u8; comp.bw * 8 * comp.bh * 8];
        let mut block_px = [0u8; 64];
        for by in 0..comp.bh {
            for bx in 0..comp.bw {
                idct_8x8(&comp.blocks[by * comp.bw + bx], &qt, &mut block_px);
                for y in 0..8 {
                    let row = (by * 8 + y) * (comp.bw * 8) + bx * 8;
                    comp.pixels[row..row + 8].copy_from_slice(&block_px[y * 8..y * 8 + 8]);
                }
            }
        }
    }
    compose_rgba(width, height, max_h, max_v, &comps, adobe_transform, max_bytes)
}

fn read_segment<'a>(input: &'a [u8], pos: &mut usize) -> Result<&'a [u8]> {
    if *pos + 2 > input.len() {
        return Err(CodecError::eof("JPEG segment length truncated").at(*pos));
    }
    let len = u16::from_be_bytes([input[*pos], input[*pos + 1]]) as usize;
    if len < 2 || *pos + len > input.len() {
        return Err(CodecError::eof("JPEG segment truncated").at(*pos));
    }
    let slice = &input[*pos + 2..*pos + len];
    *pos += len;
    Ok(slice)
}

fn parse_dqt(mut seg: &[u8], quant: &mut [Option<[u16; 64]>; 4]) -> Result<()> {
    while !seg.is_empty() {
        let info = seg[0];
        let prec = info >> 4;
        let id = (info & 0x0F) as usize;
        if id >= 4 || prec > 1 {
            return Err(CodecError::invalid("invalid JPEG DQT entry"));
        }
        let need = 1 + if prec == 0 { 64 } else { 128 };
        if seg.len() < need {
            return Err(CodecError::eof("JPEG DQT truncated"));
        }
        let mut table = [0u16; 64];
        for i in 0..64 {
            let v = if prec == 0 {
                seg[1 + i] as u16
            } else {
                u16::from_be_bytes([seg[1 + i * 2], seg[2 + i * 2]])
            };
            table[ZIGZAG[i]] = v;
        }
        quant[id] = Some(table);
        seg = &seg[need..];
    }
    Ok(())
}

fn parse_dht(
    mut seg: &[u8],
    dc: &mut [Option<JpegHuff>; 4],
    ac: &mut [Option<JpegHuff>; 4],
) -> Result<()> {
    while !seg.is_empty() {
        if seg.len() < 17 {
            return Err(CodecError::eof("JPEG DHT header truncated"));
        }
        let info = seg[0];
        let cls = info >> 4;
        let id = (info & 0x0F) as usize;
        if cls > 1 || id >= 4 {
            return Err(CodecError::invalid("invalid JPEG DHT class/id"));
        }
        let mut counts = [0u8; 16];
        counts.copy_from_slice(&seg[1..17]);
        let sum: usize = counts.iter().map(|&c| c as usize).sum();
        if seg.len() < 17 + sum {
            return Err(CodecError::eof("JPEG DHT values truncated"));
        }
        let tbl = JpegHuff::build(&counts, &seg[17..17 + sum])?;
        if cls == 0 {
            dc[id] = Some(tbl);
        } else {
            ac[id] = Some(tbl);
        }
        seg = &seg[17 + sum..];
    }
    Ok(())
}

fn parse_sof(seg: &[u8], max_bytes: usize) -> Result<(u32, u32, usize, usize, Vec<Component>)> {
    if seg.len() < 6 {
        return Err(CodecError::invalid("JPEG SOF too short"));
    }
    let prec = seg[0];
    if prec != 8 {
        return Err(CodecError::unsupported("only 8-bit JPEG precision supported"));
    }
    let height = u16::from_be_bytes([seg[1], seg[2]]) as u32;
    let width = u16::from_be_bytes([seg[3], seg[4]]) as u32;
    let nf = seg[5] as usize;
    if !matches!(nf, 1 | 3 | 4) || seg.len() != 6 + nf * 3 {
        return Err(CodecError::invalid("invalid JPEG component count"));
    }
    let _ = checked_image_bytes(width, height, 4, max_bytes)?;
    let mut comps = Vec::with_capacity(nf);
    let mut max_h = 1usize;
    let mut max_v = 1usize;
    for i in 0..nf {
        let o = 6 + i * 3;
        let id = seg[o];
        let hv = seg[o + 1];
        let h = (hv >> 4) as usize;
        let v = (hv & 0x0F) as usize;
        let qt = seg[o + 2] as usize;
        if !(1..=4).contains(&h) || !(1..=4).contains(&v) || qt >= 4 {
            return Err(CodecError::invalid("invalid JPEG sampling or quant selector"));
        }
        max_h = max_h.max(h);
        max_v = max_v.max(v);
        comps.push(Component {
            id, h, v, qt, bw: 0, bh: 0, dc_pred: 0, blocks: Vec::new(), pixels: Vec::new(),
        });
    }
    let mcu_w = (width as usize + max_h * 8 - 1) / (max_h * 8);
    let mcu_h = (height as usize + max_v * 8 - 1) / (max_v * 8);
    let mut total_blocks = 0usize;
    for c in &mut comps {
        c.bw = mcu_w * c.h;
        c.bh = mcu_h * c.v;
        let nblocks = c.bw.checked_mul(c.bh).ok_or_else(|| CodecError::limit("JPEG blocks overflow"))?;
        total_blocks = total_blocks
            .checked_add(nblocks)
            .ok_or_else(|| CodecError::limit("JPEG mem overflow"))?;
        if total_blocks.saturating_mul(128) > max_bytes.saturating_mul(8).saturating_add(65536) {
            return Err(CodecError::limit("JPEG coefficient buffer exceeds limit"));
        }
        c.blocks = vec![[0i16; 64]; nblocks];
    }
    Ok((width, height, max_h, max_v, comps))
}

fn parse_sos(seg: &[u8], comps: &[Component]) -> Result<(Vec<ScanComp>, usize, usize, u32, u32)> {
    if seg.is_empty() {
        return Err(CodecError::invalid("empty JPEG SOS"));
    }
    let ns = seg[0] as usize;
    if ns == 0 || ns > 4 || seg.len() != 1 + ns * 2 + 3 {
        return Err(CodecError::invalid("invalid JPEG SOS length"));
    }
    let mut list = Vec::with_capacity(ns);
    for i in 0..ns {
        let id = seg[1 + i * 2];
        let tdta = seg[2 + i * 2];
        let ci = comps.iter().position(|c| c.id == id)
            .ok_or_else(|| CodecError::invalid("JPEG SOS references unknown component"))?;
        let dc_tbl = (tdta >> 4) as usize;
        let ac_tbl = (tdta & 0x0F) as usize;
        if dc_tbl >= 4 || ac_tbl >= 4 {
            return Err(CodecError::invalid("invalid JPEG Huffman table selector"));
        }
        list.push(ScanComp { ci, dc_tbl, ac_tbl });
    }
    let ss = seg[1 + ns * 2] as usize;
    let se = seg[2 + ns * 2] as usize;
    let ahal = seg[3 + ns * 2];
    let ah = (ahal >> 4) as u32;
    let al = (ahal & 0x0F) as u32;
    if ss > se || se >= 64 || ah > 13 || al > 13 {
        return Err(CodecError::invalid("invalid JPEG spectral/approximation params"));
    }
    Ok((list, ss, se, ah, al))
}

fn sample_comp(c: &Component, x: usize, y: usize, max_h: usize, max_v: usize, w: usize, h: usize) -> f32 {
    let stride = c.bw * 8;
    if c.h == max_h && c.v == max_v {
        return c.pixels[y * stride + x] as f32;
    }
    let cw = (w * c.h + max_h - 1) / max_h;
    let ch = (h * c.v + max_v - 1) / max_v;
    // Bilinear (triangle) chroma upsampling matching libjpeg/Pillow fancy upsampling.
    let fx = (x as f32 + 0.5) * (c.h as f32 / max_h as f32) - 0.5;
    let fy = (y as f32 + 0.5) * (c.v as f32 / max_v as f32) - 0.5;
    let x0 = fx.floor().clamp(0.0, (cw - 1) as f32) as usize;
    let y0 = fy.floor().clamp(0.0, (ch - 1) as f32) as usize;
    let x1 = (x0 + 1).min(cw - 1);
    let y1 = (y0 + 1).min(ch - 1);
    let tx = (fx - x0 as f32).clamp(0.0, 1.0);
    let ty = (fy - y0 as f32).clamp(0.0, 1.0);
    let p00 = c.pixels[y0 * stride + x0] as f32;
    let p10 = c.pixels[y0 * stride + x1] as f32;
    let p01 = c.pixels[y1 * stride + x0] as f32;
    let p11 = c.pixels[y1 * stride + x1] as f32;
    let top = p00 + (p10 - p00) * tx;
    let bot = p01 + (p11 - p01) * tx;
    top + (bot - top) * ty
}

fn compose_rgba(
    width: u32,
    height: u32,
    max_h: usize,
    max_v: usize,
    comps: &[Component],
    adobe: Option<u8>,
    max_bytes: usize,
) -> Result<RgbaImage> {
    let total = checked_image_bytes(width, height, 4, max_bytes)?;
    let w = width as usize;
    let h = height as usize;
    let mut out = vec![0u8; total];
    let is_rgb = comps.len() == 3
        && (adobe == Some(0) || (comps[0].id == b'R' && comps[1].id == b'G' && comps[2].id == b'B'));
    for y in 0..h {
        for x in 0..w {
            let o = (y * w + x) * 4;
            let (r, g, b) = match comps.len() {
                1 => {
                    let v = sample_comp(&comps[0], x, y, max_h, max_v, w, h);
                    (v, v, v)
                }
                3 if is_rgb => (
                    sample_comp(&comps[0], x, y, max_h, max_v, w, h),
                    sample_comp(&comps[1], x, y, max_h, max_v, w, h),
                    sample_comp(&comps[2], x, y, max_h, max_v, w, h),
                ),
                3 => {
                    let yy = sample_comp(&comps[0], x, y, max_h, max_v, w, h);
                    let cb = sample_comp(&comps[1], x, y, max_h, max_v, w, h) - 128.0;
                    let cr = sample_comp(&comps[2], x, y, max_h, max_v, w, h) - 128.0;
                    (yy + 1.402 * cr, yy - 0.344136 * cb - 0.714136 * cr, yy + 1.772 * cb)
                }
                _ => {
                    let (c, m, yy) = if adobe == Some(2) {
                        let l = sample_comp(&comps[0], x, y, max_h, max_v, w, h);
                        let cb = sample_comp(&comps[1], x, y, max_h, max_v, w, h) - 128.0;
                        let cr = sample_comp(&comps[2], x, y, max_h, max_v, w, h) - 128.0;
                        (
                            255.0 - (l + 1.402 * cr),
                            255.0 - (l - 0.344136 * cb - 0.714136 * cr),
                            255.0 - (l + 1.772 * cb),
                        )
                    } else {
                        (
                            sample_comp(&comps[0], x, y, max_h, max_v, w, h),
                            sample_comp(&comps[1], x, y, max_h, max_v, w, h),
                            sample_comp(&comps[2], x, y, max_h, max_v, w, h),
                        )
                    };
                    let k = sample_comp(&comps[3], x, y, max_h, max_v, w, h) / 255.0;
                    (c * k, m * k, yy * k)
                }
            };
            out[o] = r.round().clamp(0.0, 255.0) as u8;
            out[o + 1] = g.round().clamp(0.0, 255.0) as u8;
            out[o + 2] = b.round().clamp(0.0, 255.0) as u8;
            out[o + 3] = 255;
        }
    }
    Ok(RgbaImage { width, height, pixels: out })
}
