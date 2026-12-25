//! Shared OpenType layout helpers: `GDEF` glyph classes, `Coverage`, `ClassDef`, and lookup lists.
use crate::types::*;

pub const LOOKUP_IGNORE_BASE: u16 = 0x0002;
pub const LOOKUP_IGNORE_LIG: u16 = 0x0004;
pub const LOOKUP_IGNORE_MARKS: u16 = 0x0008;
pub const LOOKUP_MARK_ATTACH_MASK: u16 = 0xFF00;

/// Glyph entry mutated in place by GSUB and GPOS.
#[derive(Clone, Debug)]
pub struct BufferGlyph {
    pub gid: u16,
    pub cluster: u32,
    pub mask: u32,
    pub glyph_class: u16,
    pub mark_attach: u16,
    pub x_advance: i32,
    pub y_advance: i32,
    pub x_offset: i32,
    pub y_offset: i32,
    pub attach_to: Option<usize>,
    pub cursive_parent: Option<(usize, i32)>,
}

/// Returns GDEF glyph class (1 base, 2 ligature, 3 mark, 4 component, 0 unknown).
pub fn gdef_class(gdef: Option<&[u8]>, gid: u16) -> u16 {
    let Some(t) = gdef else { return 0 };
    let Ok(off) = u16_be(t, 4) else { return 0 };
    if off == 0 {
        return 0;
    }
    class_def(t, off as usize, gid)
}

/// Returns GDEF MarkAttachmentClassDef value for `gid`.
pub fn gdef_mark_attach(gdef: Option<&[u8]>, gid: u16) -> u16 {
    let Some(t) = gdef else { return 0 };
    let Ok(off) = u16_be(t, 10) else { return 0 };
    if off == 0 {
        return 0;
    }
    class_def(t, off as usize, gid)
}

pub fn coverage_index(t: &[u8], off: usize, gid: u16) -> Option<usize> {
    let fmt = u16_be(t, off).ok()?;
    let count = u16_be(t, off + 2).ok()? as usize;
    if fmt == 1 {
        let (mut lo, mut hi) = (0usize, count);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let g = u16_be(t, off + 4 + mid * 2).ok()?;
            if gid < g { hi = mid; } else if gid > g { lo = mid + 1; } else { return Some(mid); }
        }
        None
    } else if fmt == 2 {
        let (mut lo, mut hi) = (0usize, count);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let o = off + 4 + mid * 6;
            let start = u16_be(t, o).ok()?;
            let end = u16_be(t, o + 2).ok()?;
            if gid < start {
                hi = mid;
            } else if gid > end {
                lo = mid + 1;
            } else {
                let base = u16_be(t, o + 4).ok()? as usize;
                return Some(base + (gid - start) as usize);
            }
        }
        None
    } else {
        None
    }
}

pub fn class_def(t: &[u8], off: usize, gid: u16) -> u16 {
    let Ok(fmt) = u16_be(t, off) else { return 0 };
    if fmt == 1 {
        let Ok(start) = u16_be(t, off + 2) else { return 0 };
        let Ok(count) = u16_be(t, off + 4) else { return 0 };
        if gid >= start && gid < start.saturating_add(count) {
            u16_be(t, off + 6 + (gid - start) as usize * 2).unwrap_or(0)
        } else {
            0
        }
    } else if fmt == 2 {
        let Ok(count) = u16_be(t, off + 2) else { return 0 };
        let (mut lo, mut hi) = (0usize, count as usize);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let o = off + 4 + mid * 6;
            let Ok(start) = u16_be(t, o) else { return 0 };
            let Ok(end) = u16_be(t, o + 2) else { return 0 };
            if gid < start {
                hi = mid;
            } else if gid > end {
                lo = mid + 1;
            } else {
                return u16_be(t, o + 4).unwrap_or(0);
            }
        }
        0
    } else {
        0
    }
}

pub fn skip_glyph(g: &BufferGlyph, flag: u16) -> bool {
    if (flag & LOOKUP_IGNORE_BASE) != 0 && g.glyph_class == 1 {
        return true;
    }
    if (flag & LOOKUP_IGNORE_LIG) != 0 && g.glyph_class == 2 {
        return true;
    }
    if (flag & LOOKUP_IGNORE_MARKS) != 0 && g.glyph_class == 3 {
        return true;
    }
    let mat = (flag & LOOKUP_MARK_ATTACH_MASK) >> 8;
    if mat != 0 && g.glyph_class == 3 && g.mark_attach != mat {
        return true;
    }
    false
}

/// Resolves active lookup indices and their feature mask for `script_tags` + `features`.
pub fn collect_lookups(table: &[u8], script_tags: &[Tag], features: &[(Tag, u32)]) -> Vec<(u16, u32)> {
    let Ok(sl_off) = u16_be(table, 4) else { return Vec::new() };
    let Ok(fl_off) = u16_be(table, 6) else { return Vec::new() };
    let sl = sl_off as usize;
    let fl = fl_off as usize;
    let Ok(scount) = u16_be(table, sl) else { return Vec::new() };

    let mut chosen_script: Option<usize> = None;
    for &want in script_tags {
        for i in 0..scount as usize {
            if tag_at(table, sl + 2 + i * 6).ok() == Some(want) {
                chosen_script = u16_be(table, sl + 6 + i * 6).ok().map(|x| sl + x as usize);
                break;
            }
        }
        if chosen_script.is_some() {
            break;
        }
    }
    let Some(scr_off) = chosen_script else { return Vec::new() };
    let Ok(lang_off_rel) = u16_be(table, scr_off) else { return Vec::new() };
    if lang_off_rel == 0 {
        return Vec::new();
    }
    let ls_off = scr_off + lang_off_rel as usize;
    let Ok(f_count) = u16_be(table, ls_off + 4) else { return Vec::new() };
    let Ok(req_f) = u16_be(table, ls_off + 2) else { return Vec::new() };

    let mut f_indices: Vec<usize> = Vec::new();
    if req_f != 0xFFFF {
        f_indices.push(req_f as usize);
    }
    for i in 0..f_count as usize {
        if let Ok(fi) = u16_be(table, ls_off + 6 + i * 2) {
            f_indices.push(fi as usize);
        }
    }

    let mut lookups: Vec<(u16, u32)> = Vec::new();
    for fi in f_indices {
        let Ok(tag) = tag_at(table, fl + 2 + fi * 6) else { continue };
        let Some(&(_, mask)) = features.iter().find(|&&(t, _)| t == tag) else { continue };
        let Ok(fo_rel) = u16_be(table, fl + 6 + fi * 6) else { continue };
        let f_off = fl + fo_rel as usize;
        let Ok(l_count) = u16_be(table, f_off + 2) else { continue };
        for j in 0..l_count as usize {
            if let Ok(li) = u16_be(table, f_off + 4 + j * 2) {
                if let Some(entry) = lookups.iter_mut().find(|e| e.0 == li) {
                    entry.1 |= mask;
                } else {
                    lookups.push((li, mask));
                }
            }
        }
    }
    lookups.sort_by_key(|&(li, _)| li);
    lookups
}

pub fn lookup_header(table: &[u8], lookup_idx: u16) -> Option<(usize, u16, u16, usize)> {
    let ll_off = u16_be(table, 8).ok()? as usize;
    let count = u16_be(table, ll_off).ok()?;
    if lookup_idx >= count {
        return None;
    }
    let lo = ll_off + u16_be(table, ll_off + 2 + lookup_idx as usize * 2).ok()? as usize;
    let ltype = u16_be(table, lo).ok()?;
    let lflag = u16_be(table, lo + 2).ok()?;
    let scount = u16_be(table, lo + 4).ok()? as usize;
    Some((lo, ltype, lflag, scount))
}

pub fn next_non_skip(buf: &[BufferGlyph], mut idx: usize, flag: u16) -> Option<usize> {
    idx += 1;
    while idx < buf.len() {
        if !skip_glyph(&buf[idx], flag) {
            return Some(idx);
        }
        idx += 1;
    }
    None
}

pub fn prev_non_skip(buf: &[BufferGlyph], idx: usize, flag: u16) -> Option<usize> {
    let mut k = idx;
    while k > 0 {
        k -= 1;
        if !skip_glyph(&buf[k], flag) {
            return Some(k);
        }
    }
    None
}

/// Checks if a sequence matches starting at `start` (skipping ignored glyphs).
pub fn match_input_seq(
    _t: &[u8],
    buf: &[BufferGlyph],
    start: usize,
    flag: u16,
    count: usize,
    test: impl Fn(usize, u16) -> bool,
) -> Option<Vec<usize>> {
    let mut matched = Vec::with_capacity(count + 1);
    matched.push(start);
    let mut cur = start;
    for k in 0..count {
        cur = next_non_skip(buf, cur, flag)?;
        if !test(k, buf[cur].gid) {
            return None;
        }
        matched.push(cur);
    }
    Some(matched)
}

pub fn match_backtrack(
    buf: &[BufferGlyph],
    start: usize,
    flag: u16,
    count: usize,
    test: impl Fn(usize, u16) -> bool,
) -> bool {
    let mut cur = start;
    for k in 0..count {
        let Some(prev) = prev_non_skip(buf, cur, flag) else { return false };
        if !test(k, buf[prev].gid) {
            return false;
        }
        cur = prev;
    }
    true
}

pub fn match_lookahead(
    buf: &[BufferGlyph],
    after: usize,
    flag: u16,
    count: usize,
    test: impl Fn(usize, u16) -> bool,
) -> bool {
    let mut cur = after;
    for k in 0..count {
        let Some(nx) = next_non_skip(buf, cur, flag) else { return false };
        if !test(k, buf[nx].gid) {
            return false;
        }
        cur = nx;
    }
    true
}
