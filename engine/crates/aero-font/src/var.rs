//! Variable font tables: `fvar`, `avar`, and `gvar` (with tuple scaling and IUP interpolation).
use crate::types::*;

fn fixed_16_16(b: &[u8], off: usize) -> Result<f32> {
    Ok(i32_be(b, off)? as f32 / 65_536.0)
}

fn f2dot14(b: &[u8], off: usize) -> Result<f32> {
    Ok(i16_be(b, off)? as f32 / 16_384.0)
}

pub(crate) fn parse_fvar(data: &[u8]) -> Result<Vec<VariationAxis>> {
    let axes_off = u16_be(data, 4)? as usize;
    let axis_count = u16_be(data, 8)? as usize;
    let axis_size = u16_be(data, 10)? as usize;
    let mut out = Vec::with_capacity(axis_count);
    for i in 0..axis_count {
        let o = axes_off + i * axis_size;
        let tag = tag_at(data, o)?;
        let min = fixed_16_16(data, o + 4)?;
        let default = fixed_16_16(data, o + 8)?;
        let max = fixed_16_16(data, o + 12)?;
        out.push(VariationAxis { tag, min, default, max });
    }
    Ok(out)
}

pub(crate) struct AvarTable {
    maps: Vec<Vec<(f32, f32)>>,
}

impl AvarTable {
    pub fn map(&self, axis: usize, val: f32) -> f32 {
        let Some(segs) = self.maps.get(axis) else { return val };
        if segs.len() < 2 {
            return val;
        }
        if val <= segs[0].0 {
            return segs[0].1;
        }
        for w in segs.windows(2) {
            let (f0, t0) = w[0];
            let (f1, t1) = w[1];
            if val <= f1 {
                let d = f1 - f0;
                return if d.abs() < 1e-6 { t1 } else { t0 + (t1 - t0) * ((val - f0) / d) };
            }
        }
        segs.last().unwrap().1
    }
}

pub(crate) fn parse_avar(data: &[u8], expected_axes: usize) -> Result<AvarTable> {
    let count = u16_be(data, 6)? as usize;
    let mut pos = 8usize;
    let mut maps = Vec::with_capacity(count.min(expected_axes));
    for _ in 0..count {
        let n = u16_be(data, pos)? as usize;
        pos += 2;
        let mut segs = Vec::with_capacity(n);
        for _ in 0..n {
            let from = f2dot14(data, pos)?;
            let to = f2dot14(data, pos + 2)?;
            segs.push((from, to));
            pos += 4;
        }
        maps.push(segs);
    }
    Ok(AvarTable { maps })
}

pub(crate) struct GvarTable {
    axis_count: usize,
    shared_tuples: Vec<Vec<f32>>,
    glyph_data_off: usize,
    offsets: Vec<usize>,
    raw: Vec<u8>,
}

pub(crate) fn parse_gvar(data: &[u8], num_glyphs: usize, axis_count: usize) -> Result<GvarTable> {
    let f_axes = u16_be(data, 4)? as usize;
    let shared_count = u16_be(data, 6)? as usize;
    let shared_off = u32_be(data, 8)? as usize;
    let glyph_count = u16_be(data, 12)? as usize;
    let flags = u16_be(data, 14)?;
    let glyph_data_off = u32_be(data, 16)? as usize;
    let axes = f_axes.max(axis_count);
    let mut shared_tuples = Vec::with_capacity(shared_count);
    for i in 0..shared_count {
        let mut t = Vec::with_capacity(f_axes);
        for a in 0..f_axes {
            t.push(f2dot14(data, shared_off + (i * f_axes + a) * 2)?);
        }
        shared_tuples.push(t);
    }
    let cnt = glyph_count.min(num_glyphs) + 1;
    let mut offsets = Vec::with_capacity(cnt);
    for i in 0..cnt {
        let o = if flags & 1 == 0 {
            u16_be(data, 20 + i * 2)? as usize * 2
        } else {
            u32_be(data, 20 + i * 4)? as usize
        };
        offsets.push(o);
    }
    Ok(GvarTable { axis_count: axes, shared_tuples, glyph_data_off, offsets, raw: data.to_vec() })
}

/// Applies `gvar` point deltas (including 4 phantom points + IUP) to glyph points.
pub(crate) fn apply_gvar(
    gvar: &GvarTable,
    glyph_id: usize,
    coords: &[f32],
    end_pts: &[usize],
    pts: &mut [(f32, f32)],
) -> Result<()> {
    if coords.is_empty() || coords.iter().all(|&c| c == 0.0) {
        return Ok(());
    }
    if glyph_id + 1 >= gvar.offsets.len() {
        return Ok(());
    }
    let start = gvar.glyph_data_off + gvar.offsets[glyph_id];
    let end = gvar.glyph_data_off + gvar.offsets[glyph_id + 1];
    if end <= start || end > gvar.raw.len() {
        return Ok(());
    }
    let gd = &gvar.raw[start..end];
    let tv_raw = u16_be(gd, 0)?;
    let tuple_count = (tv_raw & 0x0FFF) as usize;
    let has_shared = (tv_raw & 0x8000) != 0;
    let data_off = u16_be(gd, 2)? as usize;
    let mut hdr_pos = 4usize;
    let mut ser_pos = data_off;
    let total_pts = pts.len();
    let orig: Vec<(f32, f32)> = pts.to_vec();

    let shared_pts = if has_shared {
        let (p, used) = unpack_points(gd, ser_pos, total_pts)?;
        ser_pos += used;
        Some(p)
    } else {
        None
    };

    for _ in 0..tuple_count {
        let var_size = u16_be(gd, hdr_pos)? as usize;
        let tuple_idx = u16_be(gd, hdr_pos + 2)?;
        hdr_pos += 4;
        let peak = if (tuple_idx & 0x8000) != 0 {
            let mut p = Vec::with_capacity(gvar.axis_count);
            for _ in 0..gvar.axis_count {
                p.push(f2dot14(gd, hdr_pos)?);
                hdr_pos += 2;
            }
            p
        } else {
            let si = (tuple_idx & 0x0FFF) as usize;
            gvar.shared_tuples.get(si).cloned().unwrap_or_default()
        };
        let (inter_start, inter_end) = if (tuple_idx & 0x4000) != 0 {
            let mut s = Vec::with_capacity(gvar.axis_count);
            let mut e = Vec::with_capacity(gvar.axis_count);
            for _ in 0..gvar.axis_count {
                s.push(f2dot14(gd, hdr_pos)?);
                hdr_pos += 2;
            }
            for _ in 0..gvar.axis_count {
                e.push(f2dot14(gd, hdr_pos)?);
                hdr_pos += 2;
            }
            (Some(s), Some(e))
        } else {
            (None, None)
        };
        let scalar = tuple_scalar(coords, &peak, inter_start.as_deref(), inter_end.as_deref());
        let t_data = gd.get(ser_pos..ser_pos + var_size).unwrap_or(&[]);
        ser_pos = ser_pos.saturating_add(var_size);
        if scalar <= 1e-6 || t_data.is_empty() {
            continue;
        }
        let mut tpos = 0usize;
        let (indices, use_all) = if (tuple_idx & 0x2000) != 0 {
            let (p, used) = unpack_points(t_data, tpos, total_pts)?;
            tpos += used;
            p
        } else if let Some(sp) = &shared_pts {
            sp.clone()
        } else {
            (Vec::new(), true)
        };
        let count = if use_all { total_pts } else { indices.len() };
        let (dx, used_x) = unpack_deltas(t_data, tpos, count)?;
        tpos += used_x;
        let (dy, _) = unpack_deltas(t_data, tpos, count)?;

        if use_all {
            for i in 0..total_pts.min(count) {
                pts[i].0 += dx[i] as f32 * scalar;
                pts[i].1 += dy[i] as f32 * scalar;
            }
        } else {
            let mut touched = vec![false; total_pts];
            let mut d_buf = vec![(0.0f32, 0.0f32); total_pts];
            for (k, &pi) in indices.iter().enumerate() {
                if pi < total_pts && k < count {
                    touched[pi] = true;
                    d_buf[pi] = (dx[k] as f32, dy[k] as f32);
                }
            }
            // IUP interpolation per contour (excluding the 4 trailing phantom points).
            let mut start_pt = 0usize;
            for &end_pt in end_pts {
                if end_pt < total_pts && end_pt >= start_pt {
                    iup_contour(
                        &orig[start_pt..=end_pt],
                        &touched[start_pt..=end_pt],
                        &mut d_buf[start_pt..=end_pt],
                    );
                }
                start_pt = end_pt + 1;
            }
            for i in 0..total_pts {
                pts[i].0 += d_buf[i].0 * scalar;
                pts[i].1 += d_buf[i].1 * scalar;
            }
        }
    }
    Ok(())
}

fn tuple_scalar(coords: &[f32], peak: &[f32], start: Option<&[f32]>, end: Option<&[f32]>) -> f32 {
    let mut scalar = 1.0f32;
    for (i, &pk) in peak.iter().enumerate() {
        let c = coords.get(i).copied().unwrap_or(0.0);
        if pk == 0.0 {
            continue;
        }
        if c == pk {
            continue;
        }
        if let (Some(s), Some(e)) = (start, end) {
            let sv = s.get(i).copied().unwrap_or(0.0);
            let ev = e.get(i).copied().unwrap_or(0.0);
            if c < sv || c > ev {
                return 0.0;
            }
            if c < pk {
                scalar *= (c - sv) / (pk - sv).max(1e-6);
            } else {
                scalar *= (ev - c) / (ev - pk).max(1e-6);
            }
        } else {
            if c == 0.0 || (c < 0.0 && pk > 0.0) || (c > 0.0 && pk < 0.0) {
                return 0.0;
            }
            if c.abs() > pk.abs() {
                return 0.0;
            }
            scalar *= c / pk;
        }
    }
    scalar
}

fn unpack_points(data: &[u8], start: usize, _total: usize) -> Result<((Vec<usize>, bool), usize)> {
    let mut pos = start;
    if pos >= data.len() {
        return Ok(((Vec::new(), true), 0));
    }
    let mut count = data[pos] as usize;
    pos += 1;
    if count == 0 {
        return Ok(((Vec::new(), true), 1));
    }
    if count & 0x80 != 0 {
        if pos >= data.len() {
            return Err(FontError::new("truncated gvar point count"));
        }
        count = ((count & 0x7F) << 8) | data[pos] as usize;
        pos += 1;
    }
    let mut pts = Vec::with_capacity(count);
    let mut cur = 0usize;
    while pts.len() < count && pos < data.len() {
        let ctrl = data[pos];
        pos += 1;
        let run = (ctrl & 0x7F) as usize + 1;
        let word = (ctrl & 0x80) != 0;
        for _ in 0..run {
            if pts.len() >= count {
                break;
            }
            let d = if word {
                let v = u16_be(data, pos)? as usize;
                pos += 2;
                v
            } else {
                let v = *data.get(pos).ok_or_else(|| FontError::new("truncated gvar pt"))? as usize;
                pos += 1;
                v
            };
            cur = cur.wrapping_add(d);
            pts.push(cur);
        }
    }
    Ok(((pts, false), pos - start))
}

fn unpack_deltas(data: &[u8], start: usize, count: usize) -> Result<(Vec<i32>, usize)> {
    let mut out = Vec::with_capacity(count);
    let mut pos = start;
    while out.len() < count && pos < data.len() {
        let ctrl = data[pos];
        pos += 1;
        let run = (ctrl & 0x3F) as usize + 1;
        if (ctrl & 0x80) != 0 {
            for _ in 0..run {
                if out.len() >= count { break; }
                out.push(0);
            }
        } else if (ctrl & 0x40) != 0 {
            for _ in 0..run {
                if out.len() >= count { break; }
                out.push(i16_be(data, pos)? as i32);
                pos += 2;
            }
        } else {
            for _ in 0..run {
                if out.len() >= count { break; }
                let b = *data.get(pos).ok_or_else(|| FontError::new("truncated gvar delta"))?;
                pos += 1;
                out.push(b as i8 as i32);
            }
        }
    }
    out.resize(count, 0);
    Ok((out, pos - start))
}

fn iup_contour(orig: &[(f32, f32)], touched: &[bool], deltas: &mut [(f32, f32)]) {
    let n = orig.len();
    let t_idx: Vec<usize> = (0..n).filter(|&i| touched[i]).collect();
    if t_idx.is_empty() {
        return;
    }
    if t_idx.len() == 1 {
        let d = deltas[t_idx[0]];
        for slot in deltas.iter_mut() {
            *slot = d;
        }
        return;
    }
    for seg in 0..t_idx.len() {
        let i0 = t_idx[seg];
        let i1 = t_idx[(seg + 1) % t_idx.len()];
        let mut p = (i0 + 1) % n;
        while p != i1 {
            let (ox0, oy0) = orig[i0];
            let (ox1, oy1) = orig[i1];
            let (dx0, dy0) = deltas[i0];
            let (dx1, dy1) = deltas[i1];
            deltas[p].0 = iup_axis(orig[p].0, ox0, ox1, dx0, dx1);
            deltas[p].1 = iup_axis(orig[p].1, oy0, oy1, dy0, dy1);
            p = (p + 1) % n;
        }
    }
}

fn iup_axis(c: f32, a: f32, b: f32, da: f32, db: f32) -> f32 {
    if (a - b).abs() < 1e-6 {
        return if (da - db).abs() < 1e-6 { da } else { 0.0 };
    }
    let (lo, hi, dlo, dhi) = if a < b { (a, b, da, db) } else { (b, a, db, da) };
    if c <= lo {
        dlo
    } else if c >= hi {
        dhi
    } else {
        let t = (c - lo) / (hi - lo);
        dlo + (dhi - dlo) * t
    }
}
