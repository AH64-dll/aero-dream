//! SFNT / TTC table reader: `head`, `hhea`, `maxp`, `hmtx`, `cmap` (4, 6, 12), `kern` (0, 2).
use crate::cff::CffFont;
use crate::glyf::outline_glyf;
use crate::types::*;
use crate::var::{parse_avar, parse_fvar, parse_gvar, AvarTable, GvarTable};

/// Parsed TrueType or OpenType font face backed by owned font bytes.
pub struct Font {
    pub(crate) data: Vec<u8>,
    pub(crate) tables: Vec<(Tag, usize, usize)>,
    pub units_per_em: u16,
    pub ascender: i16,
    pub descender: i16,
    pub line_gap: i16,
    pub num_glyphs: u16,
    pub index_to_loc_format: i16,
    pub(crate) num_hmetrics: u16,
    pub(crate) axes: Vec<VariationAxis>,
    pub(crate) avar: Option<AvarTable>,
    pub(crate) gvar: Option<GvarTable>,
    pub(crate) cff: Option<CffFont>,
    pub(crate) cmap_off: Option<(usize, u16)>,
}

impl Font {
    /// Parses a `.ttf`, `.otf`, or `.ttc` face at `face_index`.
    pub fn parse(bytes: Vec<u8>, face_index: u32) -> Result<Self> {
        let dir_off = if bytes.get(0..4) == Some(b"ttcf") {
            let count = u32_be(&bytes, 8)?;
            if face_index >= count {
                return Err(FontError::new("TTC face index out of range"));
            }
            u32_be(&bytes, 12 + face_index as usize * 4)? as usize
        } else {
            if face_index != 0 {
                return Err(FontError::new("not a font collection"));
            }
            0
        };
        let sfnt = u32_be(&bytes, dir_off)?;
        if !matches!(sfnt, 0x0001_0000 | 0x4F54_544F | 0x7472_7565) {
            return Err(FontError::new("unsupported SFNT signature"));
        }
        let num_tables = u16_be(&bytes, dir_off + 4)? as usize;
        let mut tables = Vec::with_capacity(num_tables);
        for i in 0..num_tables {
            let o = dir_off + 12 + i * 16;
            let tag = tag_at(&bytes, o)?;
            let off = u32_be(&bytes, o + 8)? as usize;
            let len = u32_be(&bytes, o + 12)? as usize;
            if off.checked_add(len).is_none_or(|e| e > bytes.len()) {
                return Err(FontError::new("SFNT table exceeds file bounds"));
            }
            tables.push((tag, off, len));
        }

        let head = find_table(&tables, &bytes, *b"head")
            .ok_or_else(|| FontError::new("missing head table"))?;
        let units_per_em = u16_be(head, 18)?;
        if units_per_em == 0 {
            return Err(FontError::new("head unitsPerEm is zero"));
        }
        let index_to_loc_format = i16_be(head, 50)?;

        let hhea = find_table(&tables, &bytes, *b"hhea")
            .ok_or_else(|| FontError::new("missing hhea table"))?;
        let ascender = i16_be(hhea, 4)?;
        let descender = i16_be(hhea, 6)?;
        let line_gap = i16_be(hhea, 8)?;
        let num_hmetrics = u16_be(hhea, 34)?;

        let maxp = find_table(&tables, &bytes, *b"maxp")
            .ok_or_else(|| FontError::new("missing maxp table"))?;
        let num_glyphs = u16_be(maxp, 4)?;

        let cmap_off = select_cmap(&tables, &bytes);
        let axes = find_table(&tables, &bytes, *b"fvar").and_then(|t| parse_fvar(t).ok()).unwrap_or_default();
        let avar = find_table(&tables, &bytes, *b"avar").and_then(|t| parse_avar(t, axes.len()).ok());
        let gvar = find_table(&tables, &bytes, *b"gvar")
            .and_then(|t| parse_gvar(t, num_glyphs as usize, axes.len()).ok());
        let cff = if let Some(c2) = find_table(&tables, &bytes, *b"CFF2") {
            Some(CffFont::parse_cff2(c2)?)
        } else if let Some(c1) = find_table(&tables, &bytes, *b"CFF ") {
            Some(CffFont::parse_cff1(c1)?)
        } else {
            None
        };

        Ok(Self {
            data: bytes, tables, units_per_em, ascender, descender, line_gap, num_glyphs,
            index_to_loc_format, num_hmetrics, axes, avar, gvar, cff, cmap_off,
        })
    }

    pub fn table(&self, tag: Tag) -> Option<&[u8]> {
        find_table(&self.tables, &self.data, tag)
    }

    pub fn axes(&self) -> &[VariationAxis] {
        &self.axes
    }

    /// Maps user-space variation coordinates (`axis.min..=axis.max`) to normalized `[-1, 1]`.
    pub fn normalize_coords(&self, user_coords: &[(Tag, f32)]) -> Vec<f32> {
        let mut out = Vec::with_capacity(self.axes.len());
        for (i, ax) in self.axes.iter().enumerate() {
            let v = user_coords
                .iter()
                .find(|&&(t, _)| t == ax.tag)
                .map(|&(_, val)| val)
                .unwrap_or(ax.default);
            let vc = v.clamp(ax.min, ax.max);
            let mut norm = if vc < ax.default && ax.default > ax.min {
                (vc - ax.default) / (ax.default - ax.min)
            } else if vc > ax.default && ax.max > ax.default {
                (vc - ax.default) / (ax.max - ax.default)
            } else {
                0.0
            };
            if let Some(avar) = &self.avar {
                norm = avar.map(i, norm);
            }
            out.push(norm.clamp(-1.0, 1.0));
        }
        out
    }

    /// Maps a Unicode code point to a glyph ID via `cmap` formats 12, 4, or 6.
    pub fn glyph_id(&self, ch: char) -> u16 {
        let Some((off, fmt)) = self.cmap_off else { return 0 };
        let cp = ch as u32;
        match fmt {
            4 => cmap_format4(&self.data, off, cp).unwrap_or(0),
            6 => cmap_format6(&self.data, off, cp).unwrap_or(0),
            12 => cmap_format12(&self.data, off, cp).unwrap_or(0),
            _ => 0,
        }
    }

    /// Returns horizontal advance and left side bearing for `glyph_id` from `hmtx`.
    pub fn glyph_metrics(&self, glyph_id: u16) -> GlyphMetrics {
        let Some(hmtx) = self.table(*b"hmtx") else { return GlyphMetrics::default() };
        let nh = self.num_hmetrics as usize;
        if nh == 0 {
            return GlyphMetrics::default();
        }
        let gid = glyph_id as usize;
        if gid < nh {
            let advance = u16_be(hmtx, gid * 4).unwrap_or(0);
            let lsb = i16_be(hmtx, gid * 4 + 2).unwrap_or(0);
            GlyphMetrics { advance, lsb }
        } else {
            let advance = u16_be(hmtx, (nh - 1) * 4).unwrap_or(0);
            let extra = gid - nh;
            let lsb = i16_be(hmtx, nh * 4 + extra * 2).unwrap_or(0);
            GlyphMetrics { advance, lsb }
        }
    }

    /// Returns horizontal kerning adjustment from legacy `kern` table (formats 0 and 2).
    pub fn kern_pair(&self, left: u16, right: u16) -> i16 {
        let Some(kern) = self.table(*b"kern") else { return 0 };
        let Ok(ntables) = u16_be(kern, 2) else { return 0 };
        let mut pos = 4usize;
        let mut total = 0i32;
        for _ in 0..ntables {
            let Ok(len) = u16_be(kern, pos + 2) else { break };
            let Ok(cov) = u16_be(kern, pos + 4) else { break };
            let fmt = cov >> 8;
            let horiz = (cov & 1) != 0;
            let cross = (cov & 4) != 0;
            if horiz && !cross && len >= 6 && pos + len as usize <= kern.len() {
                let sub = &kern[pos + 6..pos + len as usize];
                if fmt == 0 {
                    total += kern_format0(sub, left, right) as i32;
                } else if fmt == 2 {
                    total += kern_format2(kern, pos, sub, left, right) as i32;
                }
            }
            pos = pos.saturating_add(len as usize);
        }
        total.clamp(i16::MIN as i32, i16::MAX as i32) as i16
    }

    /// Extracts a glyph outline in design units at normalized variation coords `coords`.
    pub fn outline(&self, glyph_id: u16, coords: &[f32]) -> Result<Outline> {
        if glyph_id >= self.num_glyphs {
            return Err(FontError::new("glyph ID out of range"));
        }
        let mut out = if let Some(cff) = &self.cff {
            cff.outline(glyph_id, coords)?
        } else {
            outline_glyf(self, glyph_id, coords, 0)?
        };
        out.compute_bounds();
        Ok(out)
    }
}

fn find_table<'a>(tables: &[(Tag, usize, usize)], data: &'a [u8], want: Tag) -> Option<&'a [u8]> {
    for &(tag, off, len) in tables {
        if tag == want {
            return data.get(off..off + len);
        }
    }
    None
}

fn select_cmap(tables: &[(Tag, usize, usize)], data: &[u8]) -> Option<(usize, u16)> {
    let (_, base, len) = tables.iter().copied().find(|&(t, _, _)| t == *b"cmap")?;
    let cmap = data.get(base..base + len)?;
    let num = u16_be(cmap, 2).ok()? as usize;
    let mut best: Option<(u8, usize, u16)> = None;
    for i in 0..num {
        let o = 4 + i * 8;
        let plat = u16_be(cmap, o).ok()?;
        let enc = u16_be(cmap, o + 2).ok()?;
        let sub_off = u32_be(cmap, o + 4).ok()? as usize;
        let fmt = u16_be(cmap, sub_off).ok()?;
        let score = match (plat, enc, fmt) {
            (3, 10, 12) | (0, 4, 12) | (0, 6, 12) => 5,
            (3, 1, 4) | (0, 3, 4) | (0, 4, 4) => 4,
            (_, _, 12) => 3,
            (_, _, 4) => 2,
            (_, _, 6) => 1,
            _ => 0,
        };
        if score > 0 && best.is_none_or(|(bs, _, _)| score > bs) {
            best = Some((score, base + sub_off, fmt));
        }
    }
    best.map(|(_, o, f)| (o, f))
}

fn cmap_format4(data: &[u8], off: usize, cp: u32) -> Option<u16> {
    if cp > 0xFFFF {
        return None;
    }
    let c = cp as u16;
    let seg_count = (u16_be(data, off + 6).ok()? / 2) as usize;
    let end_base = off + 14;
    let start_base = end_base + seg_count * 2 + 2;
    let delta_base = start_base + seg_count * 2;
    let range_base = delta_base + seg_count * 2;
    let (mut lo, mut hi) = (0usize, seg_count);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let end_c = u16_be(data, end_base + mid * 2).ok()?;
        if c > end_c {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    if lo >= seg_count {
        return None;
    }
    let start_c = u16_be(data, start_base + lo * 2).ok()?;
    if c < start_c {
        return None;
    }
    let id_delta = i16_be(data, delta_base + lo * 2).ok()?;
    let id_range_off = u16_be(data, range_base + lo * 2).ok()?;
    if id_range_off == 0 {
        Some((c as i32 + id_delta as i32) as u16)
    } else {
        let glyph_off = range_base + lo * 2 + id_range_off as usize + (c - start_c) as usize * 2;
        let g = u16_be(data, glyph_off).ok()?;
        if g == 0 { Some(0) } else { Some((g as i32 + id_delta as i32) as u16) }
    }
}

fn cmap_format6(data: &[u8], off: usize, cp: u32) -> Option<u16> {
    let first = u16_be(data, off + 6).ok()? as u32;
    let count = u16_be(data, off + 8).ok()? as u32;
    if cp < first || cp >= first + count {
        return None;
    }
    u16_be(data, off + 10 + (cp - first) as usize * 2).ok()
}

fn cmap_format12(data: &[u8], off: usize, cp: u32) -> Option<u16> {
    let ngroups = u32_be(data, off + 12).ok()? as usize;
    let base = off + 16;
    let (mut lo, mut hi) = (0usize, ngroups);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let g_off = base + mid * 12;
        let start = u32_be(data, g_off).ok()?;
        let end = u32_be(data, g_off + 4).ok()?;
        if cp < start {
            hi = mid;
        } else if cp > end {
            lo = mid + 1;
        } else {
            let gid = u32_be(data, g_off + 8).ok()?;
            return Some((gid + (cp - start)) as u16);
        }
    }
    None
}

fn kern_format0(sub: &[u8], left: u16, right: u16) -> i16 {
    let Ok(npairs) = u16_be(sub, 0) else { return 0 };
    let key = ((left as u32) << 16) | right as u32;
    let (mut lo, mut hi) = (0usize, npairs as usize);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let o = 8 + mid * 6;
        let Ok(l) = u16_be(sub, o) else { return 0 };
        let Ok(r) = u16_be(sub, o + 2) else { return 0 };
        let cur = ((l as u32) << 16) | r as u32;
        if key < cur {
            hi = mid;
        } else if key > cur {
            lo = mid + 1;
        } else {
            return i16_be(sub, o + 4).unwrap_or(0);
        }
    }
    0
}

fn kern_format2(kern: &[u8], tbl_pos: usize, sub: &[u8], left: u16, right: u16) -> i16 {
    let Ok(row_width) = u16_be(sub, 0) else { return 0 };
    let Ok(lo_off) = u16_be(sub, 2) else { return 0 };
    let Ok(ro_off) = u16_be(sub, 4) else { return 0 };
    let Ok(arr_off) = u16_be(sub, 6) else { return 0 };
    let l_first = u16_be(kern, tbl_pos + lo_off as usize).unwrap_or(0);
    let l_n = u16_be(kern, tbl_pos + lo_off as usize + 2).unwrap_or(0);
    let r_first = u16_be(kern, tbl_pos + ro_off as usize).unwrap_or(0);
    let r_n = u16_be(kern, tbl_pos + ro_off as usize + 2).unwrap_or(0);
    if left < l_first || left >= l_first.saturating_add(l_n)
        || right < r_first || right >= r_first.saturating_add(r_n)
    {
        return 0;
    }
    let lc = u16_be(kern, tbl_pos + lo_off as usize + 4 + (left - l_first) as usize * 2).unwrap_or(0);
    let rc = u16_be(kern, tbl_pos + ro_off as usize + 4 + (right - r_first) as usize * 2).unwrap_or(0);
    let cell = tbl_pos + arr_off as usize + lc as usize + rc as usize;
    let _ = row_width;
    i16_be(kern, cell).unwrap_or(0)
}
