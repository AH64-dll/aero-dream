//! Decoder for glTF `EXT_meshopt_compression` (ATTRIBUTES, INDICES, TRIANGLES, and filters).
use crate::types::{ModelError, Result};

const CODEC_VERTEX_V0: u8 = 0xA0;
const CODEC_VERTEX_V1: u8 = 0xA1;
const CODEC_INDEX_SEQ: u8 = 0xD1;
const CODEC_INDEX_TRI: u8 = 0xE1;
const MAX_DECODE_BYTES: usize = 256 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MeshoptMode {
    Attributes,
    Triangles,
    Indices,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MeshoptFilter {
    None,
    Octahedral,
    Quaternion,
    Exponential,
}

impl MeshoptMode {
    pub(crate) fn parse(s: &str) -> Result<Self> {
        match s {
            "ATTRIBUTES" => Ok(Self::Attributes),
            "TRIANGLES" => Ok(Self::Triangles),
            "INDICES" => Ok(Self::Indices),
            other => Err(ModelError::new(format!(
                "EXT_meshopt_compression: unsupported mode '{other}'"
            ))),
        }
    }
}

impl MeshoptFilter {
    pub(crate) fn parse(s: Option<&str>) -> Result<Self> {
        match s {
            None | Some("NONE") => Ok(Self::None),
            Some("OCTAHEDRAL") => Ok(Self::Octahedral),
            Some("QUATERNION") => Ok(Self::Quaternion),
            Some("EXPONENTIAL") => Ok(Self::Exponential),
            Some(other) => Err(ModelError::new(format!(
                "EXT_meshopt_compression: unsupported filter '{other}'"
            ))),
        }
    }
}

pub(crate) fn decode_meshopt(
    src: &[u8],
    count: usize,
    stride: usize,
    mode: MeshoptMode,
    filter: MeshoptFilter,
) -> Result<Vec<u8>> {
    if stride == 0 || stride > 256 || count > MAX_DECODE_BYTES / stride.max(1) {
        return Err(ModelError::new("EXT_meshopt_compression: invalid count or stride"));
    }
    let total = count
        .checked_mul(stride)
        .ok_or_else(|| ModelError::new("EXT_meshopt_compression: output size overflow"))?;
    if total > MAX_DECODE_BYTES {
        return Err(ModelError::new("EXT_meshopt_compression: decoded buffer exceeds 256 MiB"));
    }
    let mut dst = vec![0u8; total];
    match mode {
        MeshoptMode::Attributes => decode_vertex_buffer(&mut dst, count, stride, src)?,
        MeshoptMode::Indices => decode_index_sequence(&mut dst, count, stride, src)?,
        MeshoptMode::Triangles => decode_index_buffer(&mut dst, count, stride, src)?,
    }
    apply_filter(&mut dst, count, stride, filter)?;
    Ok(dst)
}

#[inline]
fn unzigzag8(v: u8) -> u8 {
    (v >> 1) ^ (0u8.wrapping_sub(v & 1))
}

#[inline]
fn unzigzag32(v: u32) -> i32 {
    ((v >> 1) as i32) ^ (-((v & 1) as i32))
}

fn decode_vertex_buffer(dst: &mut [u8], count: usize, stride: usize, src: &[u8]) -> Result<()> {
    if src.len() < 1 + stride || stride % 4 != 0 {
        return Err(ModelError::new(
            "EXT_meshopt_compression: truncated vertex stream or stride not multiple of 4",
        ));
    }
    let header = src[0];
    if header != CODEC_VERTEX_V0 && header != CODEC_VERTEX_V1 {
        return Err(ModelError::new(format!(
            "EXT_meshopt_compression: unsupported vertex codec header 0x{header:02x}"
        )));
    }
    let data_end = src.len() - stride;
    let mut pos = 1usize;
    let mut prev = src[data_end..].to_vec();
    let block_verts = 16usize;
    let mut off = 0usize;

    while off < count {
        let group_n = (count - off).min(block_verts);
        let group_bytes = group_n * stride;
        let mut group_buf = vec![0u8; block_verts * stride];
        let quads = (group_n + 3) / 4;
        for k in 0..stride {
            let hdr_bytes = (quads + 3) / 4;
            let hdr_end = pos
                .checked_add(hdr_bytes)
                .ok_or_else(|| ModelError::new("EXT_meshopt_compression: vertex header overflow"))?;
            let hdr = src.get(pos..hdr_end).ok_or_else(|| {
                ModelError::new("EXT_meshopt_compression: truncated vertex group header")
            })?;
            pos = hdr_end;
            let mut last = prev[k];
            for q in 0..quads {
                let bits = (hdr[q / 4] >> ((q & 3) * 2)) & 3;
                let mut deltas = [0u8; 4];
                match bits {
                    0 => {}
                    1 => {
                        let b = *src.get(pos).ok_or_else(|| {
                            ModelError::new("EXT_meshopt_compression: truncated 2-bit vertex data")
                        })?;
                        pos += 1;
                        for j in 0..4 {
                            deltas[j] = (b >> (6 - j * 2)) & 3;
                        }
                    }
                    2 => {
                        let s = src.get(pos..pos + 2).ok_or_else(|| {
                            ModelError::new("EXT_meshopt_compression: truncated 4-bit vertex data")
                        })?;
                        pos += 2;
                        deltas[0] = s[0] >> 4;
                        deltas[1] = s[0] & 15;
                        deltas[2] = s[1] >> 4;
                        deltas[3] = s[1] & 15;
                    }
                    _ => {
                        let s = src.get(pos..pos + 4).ok_or_else(|| {
                            ModelError::new("EXT_meshopt_compression: truncated 8-bit vertex data")
                        })?;
                        pos += 4;
                        deltas.copy_from_slice(s);
                    }
                }
                for j in 0..4 {
                    let vi = q * 4 + j;
                    if vi >= group_n {
                        break;
                    }
                    last = last.wrapping_add(unzigzag8(deltas[j]));
                    group_buf[vi * stride + k] = last;
                }
            }
            prev[k] = last;
        }
        let dst_start = off * stride;
        dst[dst_start..dst_start + group_bytes].copy_from_slice(&group_buf[..group_bytes]);
        off += group_n;
    }
    Ok(())
}

fn read_vbyte(src: &[u8], pos: &mut usize) -> Result<u32> {
    let mut lead = *src
        .get(*pos)
        .ok_or_else(|| ModelError::new("EXT_meshopt_compression: truncated varint"))? as u32;
    *pos += 1;
    if lead < 128 {
        return Ok(lead);
    }
    let mut res = lead & 127;
    let mut shift = 7u32;
    for _ in 0..4 {
        lead = *src
            .get(*pos)
            .ok_or_else(|| ModelError::new("EXT_meshopt_compression: truncated varint continuation"))?
            as u32;
        *pos += 1;
        res |= (lead & 127) << shift;
        if lead < 128 {
            return Ok(res);
        }
        shift += 7;
    }
    Err(ModelError::new("EXT_meshopt_compression: varint exceeds 32 bits"))
}

fn write_index(dst: &mut [u8], at: usize, stride: usize, val: u32) -> Result<()> {
    let off = at * stride;
    match stride {
        2 => {
            if val > u16::MAX as u32 {
                return Err(ModelError::new("EXT_meshopt_compression: 16-bit index overflow"));
            }
            dst[off..off + 2].copy_from_slice(&(val as u16).to_le_bytes());
        }
        4 => dst[off..off + 4].copy_from_slice(&val.to_le_bytes()),
        _ => return Err(ModelError::new("EXT_meshopt_compression: index stride must be 2 or 4")),
    }
    Ok(())
}

fn decode_index_sequence(dst: &mut [u8], count: usize, stride: usize, src: &[u8]) -> Result<()> {
    if src.is_empty() || src[0] != CODEC_INDEX_SEQ {
        return Err(ModelError::new("EXT_meshopt_compression: bad INDICES header byte"));
    }
    if stride != 2 && stride != 4 {
        return Err(ModelError::new("EXT_meshopt_compression: INDICES stride must be 2 or 4"));
    }
    let mut pos = 1usize;
    let mut last = [0u32; 2];
    let mut cur = 0usize;
    for i in 0..count {
        let v = read_vbyte(src, &mut pos)?;
        let d = unzigzag32(v >> 1);
        let idx = last[cur].wrapping_add(d as u32);
        last[cur] = idx;
        cur ^= (v & 1) as usize;
        write_index(dst, i, stride, idx)?;
    }
    Ok(())
}

fn decode_index_buffer(dst: &mut [u8], count: usize, stride: usize, src: &[u8]) -> Result<()> {
    if count % 3 != 0 || (stride != 2 && stride != 4) {
        return Err(ModelError::new(
            "EXT_meshopt_compression: TRIANGLES requires count % 3 == 0 and stride 2 or 4",
        ));
    }
    if src.len() < 17 || src[0] != CODEC_INDEX_TRI {
        return Err(ModelError::new("EXT_meshopt_compression: bad or truncated TRIANGLES header"));
    }
    let code_end = src.len() - 16;
    let codeaux = &src[code_end..];
    let mut pos = 1usize;
    let mut edge_fifo = [(0u32, 0u32); 16];
    let mut edge_pos = 0usize;
    let mut vert_fifo = [0u32; 16];
    let mut vert_pos = 0usize;
    let mut next_v = 0u32;
    let mut last_v = 0u32;

    let push_edge = |ef: &mut [(u32, u32); 16], ep: &mut usize, a: u32, b: u32| {
        ef[*ep] = (a, b);
        *ep = (*ep + 1) & 15;
    };
    let push_vert = |vf: &mut [u32; 16], vp: &mut usize, v: u32| {
        vf[*vp] = v;
        *vp = (*vp + 1) & 15;
    };

    for t in (0..count).step_by(3) {
        let code = *src
            .get(pos)
            .ok_or_else(|| ModelError::new("EXT_meshopt_compression: truncated triangle code"))?;
        pos += 1;
        let (a, b, c) = if code < 0xF0 {
            let fe = (code >> 4) as usize;
            let (ea, eb) = edge_fifo[edge_pos.wrapping_sub(1 + fe) & 15];
            let fec = code & 15;
            if fec == 0 {
                let nv = next_v;
                next_v = next_v.wrapping_add(1);
                push_edge(&mut edge_fifo, &mut edge_pos, nv, eb);
                push_edge(&mut edge_fifo, &mut edge_pos, ea, nv);
                push_vert(&mut vert_fifo, &mut vert_pos, nv);
                (ea, eb, nv)
            } else if fec < 15 {
                let fv = codeaux[fec as usize - 1] as usize;
                let cv = vert_fifo[vert_pos.wrapping_sub(1 + fv) & 15];
                push_edge(&mut edge_fifo, &mut edge_pos, cv, eb);
                push_edge(&mut edge_fifo, &mut edge_pos, ea, cv);
                (ea, eb, cv)
            } else {
                let d = unzigzag32(read_vbyte(src, &mut pos)?);
                let cv = last_v.wrapping_add(d as u32);
                last_v = cv;
                push_edge(&mut edge_fifo, &mut edge_pos, cv, eb);
                push_edge(&mut edge_fifo, &mut edge_pos, ea, cv);
                push_vert(&mut vert_fifo, &mut vert_pos, cv);
                (ea, eb, cv)
            }
        } else {
            let lo = code & 15;
            if lo < 14 {
                let aux = codeaux[lo as usize];
                let mut v = [0u32; 3];
                for i in 0..3 {
                    let kind = match i {
                        0 => (aux >> 4) & 3,
                        1 => (aux >> 2) & 3,
                        _ => aux & 3,
                    };
                    v[i] = match kind {
                        0 => {
                            let x = next_v;
                            next_v = next_v.wrapping_add(1);
                            x
                        }
                        _ => {
                            let d = unzigzag32(read_vbyte(src, &mut pos)?);
                            let x = last_v.wrapping_add(d as u32);
                            last_v = x;
                            x
                        }
                    };
                    push_vert(&mut vert_fifo, &mut vert_pos, v[i]);
                }
                push_edge(&mut edge_fifo, &mut edge_pos, v[1], v[0]);
                push_edge(&mut edge_fifo, &mut edge_pos, v[2], v[1]);
                push_edge(&mut edge_fifo, &mut edge_pos, v[0], v[2]);
                (v[0], v[1], v[2])
            } else {
                let mut v = [0u32; 3];
                for i in 0..3 {
                    let d = unzigzag32(read_vbyte(src, &mut pos)?);
                    last_v = last_v.wrapping_add(d as u32);
                    v[i] = last_v;
                    push_vert(&mut vert_fifo, &mut vert_pos, v[i]);
                }
                push_edge(&mut edge_fifo, &mut edge_pos, v[1], v[0]);
                push_edge(&mut edge_fifo, &mut edge_pos, v[2], v[1]);
                push_edge(&mut edge_fifo, &mut edge_pos, v[0], v[2]);
                (v[0], v[1], v[2])
            }
        };
        write_index(dst, t, stride, a)?;
        write_index(dst, t + 1, stride, b)?;
        write_index(dst, t + 2, stride, c)?;
    }
    Ok(())
}

fn apply_filter(dst: &mut [u8], count: usize, stride: usize, filter: MeshoptFilter) -> Result<()> {
    match filter {
        MeshoptFilter::None => Ok(()),
        MeshoptFilter::Octahedral => {
            if stride == 4 {
                for i in 0..count {
                    let o = i * 4;
                    let (x, y) = (dst[o] as i8 as f32, dst[o + 1] as i8 as f32);
                    let f = (dst[o + 2] as i8 as f32).max(1.0);
                    let (u, v) = (x / f, y / f);
                    let z = 1.0 - u.abs() - v.abs();
                    let t = (-z).max(0.0);
                    let nx = u + if u >= 0.0 { -t } else { t };
                    let ny = v + if v >= 0.0 { -t } else { t };
                    let len = (nx * nx + ny * ny + z * z).sqrt().max(1e-12);
                    dst[o] = ((nx / len).clamp(-1.0, 1.0) * 127.0).round() as i8 as u8;
                    dst[o + 1] = ((ny / len).clamp(-1.0, 1.0) * 127.0).round() as i8 as u8;
                    dst[o + 2] = ((z / len).clamp(-1.0, 1.0) * 127.0).round() as i8 as u8;
                }
                Ok(())
            } else if stride == 8 {
                for i in 0..count {
                    let o = i * 8;
                    let x = i16::from_le_bytes([dst[o], dst[o + 1]]) as f32;
                    let y = i16::from_le_bytes([dst[o + 2], dst[o + 3]]) as f32;
                    let f = (i16::from_le_bytes([dst[o + 4], dst[o + 5]]) as f32).max(1.0);
                    let (u, v) = (x / f, y / f);
                    let z = 1.0 - u.abs() - v.abs();
                    let t = (-z).max(0.0);
                    let nx = u + if u >= 0.0 { -t } else { t };
                    let ny = v + if v >= 0.0 { -t } else { t };
                    let len = (nx * nx + ny * ny + z * z).sqrt().max(1e-12);
                    let px = ((nx / len).clamp(-1.0, 1.0) * 32767.0).round() as i16;
                    let py = ((ny / len).clamp(-1.0, 1.0) * 32767.0).round() as i16;
                    let pz = ((z / len).clamp(-1.0, 1.0) * 32767.0).round() as i16;
                    dst[o..o + 2].copy_from_slice(&px.to_le_bytes());
                    dst[o + 2..o + 4].copy_from_slice(&py.to_le_bytes());
                    dst[o + 4..o + 6].copy_from_slice(&pz.to_le_bytes());
                }
                Ok(())
            } else {
                Err(ModelError::new("EXT_meshopt_compression: OCTAHEDRAL stride must be 4 or 8"))
            }
        }
        MeshoptFilter::Quaternion => {
            if stride != 8 {
                return Err(ModelError::new("EXT_meshopt_compression: QUATERNION stride must be 8"));
            }
            for i in 0..count {
                let o = i * 8;
                let a = i16::from_le_bytes([dst[o], dst[o + 1]]) as f32;
                let b = i16::from_le_bytes([dst[o + 2], dst[o + 3]]) as f32;
                let c = i16::from_le_bytes([dst[o + 4], dst[o + 5]]) as f32;
                let raw_w = i16::from_le_bytes([dst[o + 6], dst[o + 7]]);
                let qc = (raw_w & 3) as usize;
                let s = std::f32::consts::FRAC_1_SQRT_2 / (raw_w | 3).max(1) as f32;
                let (x, y, z) = (a * s, b * s, c * s);
                let w = (1.0 - x * x - y * y - z * z).max(0.0).sqrt();
                let mut q = [0.0f32; 4];
                q[(qc + 1) & 3] = x;
                q[(qc + 2) & 3] = y;
                q[(qc + 3) & 3] = z;
                q[qc] = w;
                for k in 0..4 {
                    let v = (q[k].clamp(-1.0, 1.0) * 32767.0).round() as i16;
                    dst[o + k * 2..o + k * 2 + 2].copy_from_slice(&v.to_le_bytes());
                }
            }
            Ok(())
        }
        MeshoptFilter::Exponential => {
            if stride % 4 != 0 {
                return Err(ModelError::new("EXT_meshopt_compression: EXPONENTIAL stride % 4 != 0"));
            }
            for chunk in dst.chunks_exact_mut(4) {
                let v = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                let exp = (v >> 24) as i8 as i32;
                let mant = ((v << 8) as i32) >> 8;
                let f = mant as f32 * aero_math::powf(2.0, exp as f32);
                chunk.copy_from_slice(&f.to_le_bytes());
            }
            Ok(())
        }
    }
}
