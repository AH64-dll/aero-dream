//! TrueType `loca`/`glyf` outline decoder supporting simple & composite glyphs and `gvar`.
use crate::sfnt::Font;
use crate::types::*;
use crate::var::apply_gvar;
use aero_math::Vec2;

const MAX_COMPOSITE_DEPTH: u32 = 16;

/// Decodes a `glyf` outline (simple or composite) with optional `gvar` variation coordinates.
pub(crate) fn outline_glyf(font: &Font, glyph_id: u16, coords: &[f32], depth: u32) -> Result<Outline> {
    if depth > MAX_COMPOSITE_DEPTH {
        return Err(FontError::new("composite glyph nesting too deep"));
    }
    let Some(loca) = font.table(*b"loca") else { return Ok(Outline::default()) };
    let Some(glyf) = font.table(*b"glyf") else { return Ok(Outline::default()) };
    let gid = glyph_id as usize;
    let (start, end) = if font.index_to_loc_format == 0 {
        (u16_be(loca, gid * 2)? as usize * 2, u16_be(loca, gid * 2 + 2)? as usize * 2)
    } else {
        (u32_be(loca, gid * 4)? as usize, u32_be(loca, gid * 4 + 4)? as usize)
    };
    if end <= start {
        return Ok(Outline::default());
    }
    let g = glyf.get(start..end).ok_or_else(|| FontError::new("glyf slice out of bounds"))?;
    let n_contours = i16_be(g, 0)?;
    if n_contours >= 0 {
        decode_simple(font, glyph_id, g, n_contours as usize, coords)
    } else {
        decode_composite(font, glyph_id, g, coords, depth)
    }
}

fn decode_simple(font: &Font, gid: u16, g: &[u8], n_contours: usize, coords: &[f32]) -> Result<Outline> {
    if n_contours == 0 {
        return Ok(Outline::default());
    }
    let mut end_pts = Vec::with_capacity(n_contours);
    for i in 0..n_contours {
        end_pts.push(u16_be(g, 10 + i * 2)? as usize);
    }
    let n_pts = end_pts.last().copied().unwrap_or(0) + 1;
    let instr_off = 10 + n_contours * 2;
    let instr_len = u16_be(g, instr_off)? as usize;
    let mut pos = instr_off + 2 + instr_len;
    let mut flags = Vec::with_capacity(n_pts);
    while flags.len() < n_pts {
        let f = *g.get(pos).ok_or_else(|| FontError::new("truncated glyf flags"))?;
        pos += 1;
        flags.push(f);
        if f & 0x08 != 0 {
            let rep = *g.get(pos).ok_or_else(|| FontError::new("truncated glyf repeat"))? as usize;
            pos += 1;
            for _ in 0..rep {
                if flags.len() >= n_pts {
                    break;
                }
                flags.push(f);
            }
        }
    }
    let mut xs = vec![0i32; n_pts];
    let mut cur_x = 0i32;
    for i in 0..n_pts {
        let f = flags[i];
        let dx = if f & 0x02 != 0 {
            let b = *g.get(pos).ok_or_else(|| FontError::new("truncated glyf x"))? as i32;
            pos += 1;
            if f & 0x10 != 0 { b } else { -b }
        } else if f & 0x10 != 0 {
            0
        } else {
            let v = i16_be(g, pos)? as i32;
            pos += 2;
            v
        };
        cur_x += dx;
        xs[i] = cur_x;
    }
    let mut ys = vec![0i32; n_pts];
    let mut cur_y = 0i32;
    for i in 0..n_pts {
        let f = flags[i];
        let dy = if f & 0x04 != 0 {
            let b = *g.get(pos).ok_or_else(|| FontError::new("truncated glyf y"))? as i32;
            pos += 1;
            if f & 0x20 != 0 { b } else { -b }
        } else if f & 0x20 != 0 {
            0
        } else {
            let v = i16_be(g, pos)? as i32;
            pos += 2;
            v
        };
        cur_y += dy;
        ys[i] = cur_y;
    }
    let mut pts: Vec<(f32, f32)> = xs.into_iter().zip(ys).map(|(x, y)| (x as f32, y as f32)).collect();
    if let Some(gvar) = &font.gvar {
        let m = font.glyph_metrics(gid);
        let x_min = i16_be(g, 2)? as f32;
        pts.push((x_min - m.lsb as f32, 0.0));
        pts.push((x_min - m.lsb as f32 + m.advance as f32, 0.0));
        pts.push((0.0, font.ascender as f32));
        pts.push((0.0, font.descender as f32));
        let _ = apply_gvar(gvar, gid as usize, coords, &end_pts, &mut pts);
        pts.truncate(n_pts);
    }

    let mut cmds = Vec::new();
    let mut start = 0usize;
    for end in end_pts {
        if end >= pts.len() || end < start {
            break;
        }
        emit_contour(&pts[start..=end], &flags[start..=end], &mut cmds);
        start = end + 1;
    }
    Ok(Outline { cmds, min: Vec2::ZERO, max: Vec2::ZERO })
}

fn emit_contour(pts: &[(f32, f32)], flags: &[u8], out: &mut Vec<PathCmd>) {
    let n = pts.len();
    if n == 0 {
        return;
    }
    let pt = |i: usize| Vec2::new(pts[i].0, pts[i].1);
    let on = |i: usize| (flags[i] & 1) != 0;
    let first_on = on(0);
    let last_on = on(n - 1);
    let start_pos = if first_on {
        pt(0)
    } else if last_on {
        pt(n - 1)
    } else {
        (pt(n - 1) + pt(0)) * 0.5
    };
    out.push(PathCmd::MoveTo(start_pos));
    let mut i = if first_on { 1 } else { 0 };
    while i < n {
        if on(i) {
            out.push(PathCmd::LineTo(pt(i)));
            i += 1;
        } else {
            let ctrl = pt(i);
            let next = (i + 1) % n;
            if on(next) {
                out.push(PathCmd::QuadTo(ctrl, pt(next)));
                if next == 0 {
                    break;
                }
                i += 2;
            } else {
                let mid = (ctrl + pt(next)) * 0.5;
                out.push(PathCmd::QuadTo(ctrl, mid));
                i += 1;
            }
        }
    }
    if !first_on && !last_on {
        out.push(PathCmd::QuadTo(pt(n - 1), start_pos));
    } else {
        out.push(PathCmd::LineTo(start_pos));
    }
    out.push(PathCmd::Close);
}

fn decode_composite(
    font: &Font,
    _gid: u16,
    g: &[u8],
    coords: &[f32],
    depth: u32,
) -> Result<Outline> {
    let mut pos = 10usize;
    let mut cmds = Vec::new();
    loop {
        let flags = u16_be(g, pos)?;
        let sub_gid = u16_be(g, pos + 2)?;
        pos += 4;
        let words = (flags & 0x0001) != 0;
        let xy_vals = (flags & 0x0002) != 0;
        let (dx, dy) = if xy_vals {
            if words {
                let x = i16_be(g, pos)? as f32;
                let y = i16_be(g, pos + 2)? as f32;
                pos += 4;
                (x, y)
            } else {
                let x = *g.get(pos).ok_or_else(|| FontError::new("trunc comp dx"))? as i8 as f32;
                let y = *g.get(pos + 1).ok_or_else(|| FontError::new("trunc comp dy"))? as i8 as f32;
                pos += 2;
                (x, y)
            }
        } else {
            pos += if words { 4 } else { 2 };
            (0.0, 0.0)
        };
        let (mut m00, mut m01, mut m10, mut m11) = (1.0f32, 0.0f32, 0.0f32, 1.0f32);
        if (flags & 0x0008) != 0 {
            let s = i16_be(g, pos)? as f32 / 16_384.0;
            pos += 2;
            m00 = s;
            m11 = s;
        } else if (flags & 0x0040) != 0 {
            m00 = i16_be(g, pos)? as f32 / 16_384.0;
            m11 = i16_be(g, pos + 2)? as f32 / 16_384.0;
            pos += 4;
        } else if (flags & 0x0080) != 0 {
            m00 = i16_be(g, pos)? as f32 / 16_384.0;
            m01 = i16_be(g, pos + 2)? as f32 / 16_384.0;
            m10 = i16_be(g, pos + 4)? as f32 / 16_384.0;
            m11 = i16_be(g, pos + 6)? as f32 / 16_384.0;
            pos += 8;
        }
        let xform = |p: Vec2| Vec2::new(p.x * m00 + p.y * m10 + dx, p.x * m01 + p.y * m11 + dy);
        if let Ok(sub) = outline_glyf(font, sub_gid, coords, depth + 1) {
            for c in sub.cmds {
                cmds.push(match c {
                    PathCmd::MoveTo(p) => PathCmd::MoveTo(xform(p)),
                    PathCmd::LineTo(p) => PathCmd::LineTo(xform(p)),
                    PathCmd::QuadTo(a, b) => PathCmd::QuadTo(xform(a), xform(b)),
                    PathCmd::CubicTo(a, b, c) => PathCmd::CubicTo(xform(a), xform(b), xform(c)),
                    PathCmd::Close => PathCmd::Close,
                });
            }
        }
        if (flags & 0x0020) == 0 {
            break;
        }
    }
    Ok(Outline { cmds, min: Vec2::ZERO, max: Vec2::ZERO })
}
