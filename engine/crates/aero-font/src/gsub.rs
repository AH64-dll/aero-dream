//! OpenType `GSUB` lookup executor (types 1..=8: single, multi, alt, lig, context, chain, ext, rev).
use crate::otl_common::*;
use crate::types::*;

/// Applies a list of `(lookup_index, feature_mask)` GSUB lookups in lookup order.
pub fn apply_gsub(
    gsub: &[u8],
    gdef: Option<&[u8]>,
    buf: &mut Vec<BufferGlyph>,
    lookups: &[(u16, u32)],
) {
    for &(li, mask) in lookups {
        apply_gsub_lookup(gsub, gdef, buf, li, mask, 0);
    }
}

fn apply_gsub_lookup(
    t: &[u8],
    gdef: Option<&[u8]>,
    buf: &mut Vec<BufferGlyph>,
    lookup_idx: u16,
    mask: u32,
    depth: u32,
) {
    if depth > 8 {
        return;
    }
    let Some((lo, ltype, lflag, scount)) = lookup_header(t, lookup_idx) else { return };
    if ltype == 8 {
        // Reverse chaining single substitution (walks right to left).
        let mut i = buf.len();
        while i > 0 {
            i -= 1;
            if (buf[i].mask & mask) == 0 || skip_glyph(&buf[i], lflag) {
                continue;
            }
            for s in 0..scount {
                let Ok(rel) = u16_be(t, lo + 6 + s * 2) else { continue };
                if gsub_rev_chain(t, lo + rel as usize, lflag, buf, i) {
                    break;
                }
            }
        }
        return;
    }
    let mut i = 0usize;
    while i < buf.len() {
        if (buf[i].mask & mask) == 0 || skip_glyph(&buf[i], lflag) {
            i += 1;
            continue;
        }
        let mut adv = None;
        for s in 0..scount {
            let Ok(rel) = u16_be(t, lo + 6 + s * 2) else { continue };
            let mut so = lo + rel as usize;
            let mut st = ltype;
            if st == 7 {
                // Extension substitution (32-bit offset).
                let Ok(ext_t) = u16_be(t, so + 2) else { continue };
                let Ok(ext_o) = u32_be(t, so + 4) else { continue };
                st = ext_t;
                so += ext_o as usize;
            }
            let res = match st {
                1 => gsub_single(t, so, gdef, buf, i),
                2 => gsub_multiple(t, so, gdef, buf, i),
                3 => gsub_alternate(t, so, gdef, buf, i),
                4 => gsub_ligature(t, so, lflag, gdef, buf, i),
                5 => gsub_context(t, so, lflag, gdef, buf, i, mask, depth + 1),
                6 => gsub_chain_context(t, so, lflag, gdef, buf, i, mask, depth + 1),
                _ => None,
            };
            if res.is_some() {
                adv = res;
                break;
            }
        }
        i += adv.unwrap_or(1);
    }
}

fn gsub_single(t: &[u8], so: usize, gdef: Option<&[u8]>, buf: &mut [BufferGlyph], i: usize) -> Option<usize> {
    let fmt = u16_be(t, so).ok()?;
    let cov = u16_be(t, so + 2).ok()? as usize;
    let ci = coverage_index(t, so + cov, buf[i].gid)?;
    let new_gid = if fmt == 1 {
        let delta = i16_be(t, so + 4).ok()? as i32;
        (buf[i].gid as i32 + delta) as u16
    } else if fmt == 2 {
        u16_be(t, so + 6 + ci * 2).ok()?
    } else {
        return None;
    };
    buf[i].gid = new_gid;
    buf[i].glyph_class = gdef_class(gdef, new_gid);
    buf[i].mark_attach = gdef_mark_attach(gdef, new_gid);
    Some(1)
}

fn gsub_multiple(
    t: &[u8], so: usize, gdef: Option<&[u8]>, buf: &mut Vec<BufferGlyph>, i: usize,
) -> Option<usize> {
    let cov = u16_be(t, so + 2).ok()? as usize;
    let ci = coverage_index(t, so + cov, buf[i].gid)?;
    let seq_o = so + u16_be(t, so + 6 + ci * 2).ok()? as usize;
    let cnt = u16_be(t, seq_o).ok()? as usize;
    if cnt == 0 {
        buf.remove(i);
        return Some(0);
    }
    let proto = buf[i].clone();
    let mut repl = Vec::with_capacity(cnt);
    for k in 0..cnt {
        let gid = u16_be(t, seq_o + 2 + k * 2).ok()?;
        let mut g = proto.clone();
        g.gid = gid;
        g.glyph_class = gdef_class(gdef, gid);
        g.mark_attach = gdef_mark_attach(gdef, gid);
        repl.push(g);
    }
    buf.splice(i..=i, repl);
    Some(cnt)
}

fn gsub_alternate(
    t: &[u8], so: usize, gdef: Option<&[u8]>, buf: &mut [BufferGlyph], i: usize,
) -> Option<usize> {
    let cov = u16_be(t, so + 2).ok()? as usize;
    let ci = coverage_index(t, so + cov, buf[i].gid)?;
    let set_o = so + u16_be(t, so + 6 + ci * 2).ok()? as usize;
    let cnt = u16_be(t, set_o).ok()? as usize;
    if cnt == 0 {
        return None;
    }
    let gid = u16_be(t, set_o + 2).ok()?;
    buf[i].gid = gid;
    buf[i].glyph_class = gdef_class(gdef, gid);
    buf[i].mark_attach = gdef_mark_attach(gdef, gid);
    Some(1)
}

fn gsub_ligature(
    t: &[u8],
    so: usize,
    flag: u16,
    gdef: Option<&[u8]>,
    buf: &mut Vec<BufferGlyph>,
    i: usize,
) -> Option<usize> {
    let cov = u16_be(t, so + 2).ok()? as usize;
    let ci = coverage_index(t, so + cov, buf[i].gid)?;
    let set_o = so + u16_be(t, so + 6 + ci * 2).ok()? as usize;
    let lcount = u16_be(t, set_o).ok()? as usize;
    for l in 0..lcount {
        let lo = set_o + u16_be(t, set_o + 2 + l * 2).ok()? as usize;
        let lig_gid = u16_be(t, lo).ok()?;
        let comp_count = u16_be(t, lo + 2).ok()? as usize;
        if comp_count == 0 {
            continue;
        }
        let mut matched = Vec::with_capacity(comp_count);
        matched.push(i);
        let mut cur = i;
        let mut ok = true;
        for c in 0..(comp_count - 1) {
            let Some(nx) = next_non_skip(buf, cur, flag) else { ok = false; break };
            let want = u16_be(t, lo + 4 + c * 2).ok()?;
            if buf[nx].gid != want {
                ok = false;
                break;
            }
            matched.push(nx);
            cur = nx;
        }
        if ok {
            buf[i].gid = lig_gid;
            buf[i].glyph_class = gdef_class(gdef, lig_gid);
            buf[i].mark_attach = gdef_mark_attach(gdef, lig_gid);
            for &rm in matched[1..].iter().rev() {
                buf.remove(rm);
            }
            return Some(1);
        }
    }
    None
}

fn gsub_context(
    t: &[u8],
    so: usize,
    flag: u16,
    gdef: Option<&[u8]>,
    buf: &mut Vec<BufferGlyph>,
    i: usize,
    mask: u32,
    depth: u32,
) -> Option<usize> {
    let fmt = u16_be(t, so).ok()?;
    if fmt == 3 {
        let gcnt = u16_be(t, so + 2).ok()? as usize;
        let scnt = u16_be(t, so + 4).ok()? as usize;
        if gcnt == 0 {
            return None;
        }
        let c0 = u16_be(t, so + 6).ok()? as usize;
        coverage_index(t, so + c0, buf[i].gid)?;
        let matched = match_input_seq(t, buf, i, flag, gcnt - 1, |k, gid| {
            u16_be(t, so + 8 + k * 2).ok().and_then(|co| coverage_index(t, so + co as usize, gid)).is_some()
        })?;
        let rec_base = so + 6 + gcnt * 2;
        apply_nested_records(t, gdef, buf, &matched, rec_base, scnt, mask, depth);
        return Some(1);
    }
    None
}

fn gsub_chain_context(
    t: &[u8],
    so: usize,
    flag: u16,
    gdef: Option<&[u8]>,
    buf: &mut Vec<BufferGlyph>,
    i: usize,
    mask: u32,
    depth: u32,
) -> Option<usize> {
    let fmt = u16_be(t, so).ok()?;
    if fmt == 1 || fmt == 2 {
        let cov = u16_be(t, so + 2).ok()? as usize;
        let idx = if fmt == 1 {
            coverage_index(t, so + cov, buf[i].gid)?
        } else {
            coverage_index(t, so + cov, buf[i].gid)?;
            let icd = u16_be(t, so + 6).ok()? as usize;
            class_def(t, so + icd, buf[i].gid) as usize
        };
        let set_table_off = if fmt == 1 { so + 6 } else { so + 12 };
        let set_rel = u16_be(t, set_table_off + idx * 2).ok()? as usize;
        if set_rel == 0 {
            return None;
        }
        let set_o = so + set_rel;
        let rcnt = u16_be(t, set_o).ok()? as usize;
        for r in 0..rcnt {
            let ro = set_o + u16_be(t, set_o + 2 + r * 2).ok()? as usize;
            if let Some((matched, rec_base, scnt)) = match_chain_rule(t, so, ro, fmt, flag, buf, i) {
                apply_nested_records(t, gdef, buf, &matched, rec_base, scnt, mask, depth);
                return Some(1);
            }
        }
        return None;
    }
    if fmt == 3 {
        let mut p = so + 2;
        let bcnt = u16_be(t, p).ok()? as usize;
        p += 2;
        let back_base = p;
        p += bcnt * 2;
        let icnt = u16_be(t, p).ok()? as usize;
        p += 2;
        if icnt == 0 {
            return None;
        }
        let in_base = p;
        p += icnt * 2;
        let lcnt = u16_be(t, p).ok()? as usize;
        p += 2;
        let la_base = p;
        p += lcnt * 2;
        let scnt = u16_be(t, p).ok()? as usize;
        let rec_base = p + 2;

        let c0 = u16_be(t, in_base).ok()? as usize;
        coverage_index(t, so + c0, buf[i].gid)?;
        if !match_backtrack(buf, i, flag, bcnt, |k, gid| {
            u16_be(t, back_base + k * 2)
                .ok()
                .and_then(|co| coverage_index(t, so + co as usize, gid))
                .is_some()
        }) {
            return None;
        }
        let matched = match_input_seq(t, buf, i, flag, icnt - 1, |k, gid| {
            u16_be(t, in_base + (k + 1) * 2)
                .ok()
                .and_then(|co| coverage_index(t, so + co as usize, gid))
                .is_some()
        })?;
        let last = *matched.last()?;
        if !match_lookahead(buf, last, flag, lcnt, |k, gid| {
            u16_be(t, la_base + k * 2).ok().and_then(|co| coverage_index(t, so + co as usize, gid)).is_some()
        }) {
            return None;
        }
        apply_nested_records(t, gdef, buf, &matched, rec_base, scnt, mask, depth);
        return Some(1);
    }
    None
}

fn match_chain_rule(
    t: &[u8],
    so: usize,
    ro: usize,
    fmt: u16,
    flag: u16,
    buf: &[BufferGlyph],
    i: usize,
) -> Option<(Vec<usize>, usize, usize)> {
    let mut p = ro;
    let bcnt = u16_be(t, p).ok()? as usize;
    p += 2;
    let back_p = p;
    p += bcnt * 2;
    let icnt = u16_be(t, p).ok()? as usize;
    p += 2;
    if icnt == 0 {
        return None;
    }
    let in_p = p;
    p += (icnt - 1) * 2;
    let lcnt = u16_be(t, p).ok()? as usize;
    p += 2;
    let la_p = p;
    p += lcnt * 2;
    let scnt = u16_be(t, p).ok()? as usize;
    let rec_base = p + 2;

    let cd_b = if fmt == 2 { u16_be(t, so + 4).ok()? as usize } else { 0 };
    let cd_i = if fmt == 2 { u16_be(t, so + 6).ok()? as usize } else { 0 };
    let cd_l = if fmt == 2 { u16_be(t, so + 8).ok()? as usize } else { 0 };

    let ok_b = match_backtrack(buf, i, flag, bcnt, |k, gid| {
        let Ok(want) = u16_be(t, back_p + k * 2) else { return false };
        if fmt == 1 { gid == want } else { class_def(t, so + cd_b, gid) == want }
    });
    if !ok_b {
        return None;
    }
    let matched = match_input_seq(t, buf, i, flag, icnt - 1, |k, gid| {
        let Ok(want) = u16_be(t, in_p + k * 2) else { return false };
        if fmt == 1 { gid == want } else { class_def(t, so + cd_i, gid) == want }
    })?;
    let last = *matched.last()?;
    let ok_l = match_lookahead(buf, last, flag, lcnt, |k, gid| {
        let Ok(want) = u16_be(t, la_p + k * 2) else { return false };
        if fmt == 1 { gid == want } else { class_def(t, so + cd_l, gid) == want }
    });
    if !ok_l {
        return None;
    }
    Some((matched, rec_base, scnt))
}

fn gsub_rev_chain(t: &[u8], so: usize, flag: u16, buf: &mut [BufferGlyph], i: usize) -> bool {
    let Ok(cov) = u16_be(t, so + 2) else { return false };
    let Some(ci) = coverage_index(t, so + cov as usize, buf[i].gid) else { return false };
    let mut p = so + 4;
    let Ok(bcnt) = u16_be(t, p) else { return false };
    let back_p = p + 2;
    p = back_p + bcnt as usize * 2;
    let Ok(lcnt) = u16_be(t, p) else { return false };
    let la_p = p + 2;
    p = la_p + lcnt as usize * 2;
    let Ok(sub_cnt) = u16_be(t, p) else { return false };
    if ci >= sub_cnt as usize {
        return false;
    }
    if !match_backtrack(buf, i, flag, bcnt as usize, |k, gid| {
        u16_be(t, back_p + k * 2).ok().and_then(|co| coverage_index(t, so + co as usize, gid)).is_some()
    }) {
        return false;
    }
    if !match_lookahead(buf, i, flag, lcnt as usize, |k, gid| {
        u16_be(t, la_p + k * 2).ok().and_then(|co| coverage_index(t, so + co as usize, gid)).is_some()
    }) {
        return false;
    }
    if let Ok(ng) = u16_be(t, p + 2 + ci * 2) {
        buf[i].gid = ng;
        return true;
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn apply_nested_records(
    t: &[u8],
    gdef: Option<&[u8]>,
    buf: &mut Vec<BufferGlyph>,
    matched: &[usize],
    rec_base: usize,
    scnt: usize,
    mask: u32,
    depth: u32,
) {
    for s in 0..scnt {
        let Ok(seq_i) = u16_be(t, rec_base + s * 4) else { break };
        let Ok(li) = u16_be(t, rec_base + s * 4 + 2) else { break };
        let Some(&target) = matched.get(seq_i as usize) else { continue };
        if target >= buf.len() {
            continue;
        }
        let mut sub_slice = vec![buf[target].clone()];
        // Fast path for nested single/ligature substitutions at the matched position.
        let before_len = buf.len();
        apply_gsub_at(t, gdef, buf, target, li, mask, depth);
        let _ = (before_len, &mut sub_slice);
    }
}

fn apply_gsub_at(
    t: &[u8],
    gdef: Option<&[u8]>,
    buf: &mut Vec<BufferGlyph>,
    i: usize,
    lookup_idx: u16,
    mask: u32,
    depth: u32,
) {
    if depth > 8 || i >= buf.len() {
        return;
    }
    let Some((lo, ltype, lflag, scount)) = lookup_header(t, lookup_idx) else { return };
    for s in 0..scount {
        let Ok(rel) = u16_be(t, lo + 6 + s * 2) else { continue };
        let mut so = lo + rel as usize;
        let mut st = ltype;
        if st == 7 {
            let Ok(et) = u16_be(t, so + 2) else { continue };
            let Ok(eo) = u32_be(t, so + 4) else { continue };
            st = et;
            so += eo as usize;
        }
        let res = match st {
            1 => gsub_single(t, so, gdef, buf, i),
            2 => gsub_multiple(t, so, gdef, buf, i),
            3 => gsub_alternate(t, so, gdef, buf, i),
            4 => gsub_ligature(t, so, lflag, gdef, buf, i),
            5 => gsub_context(t, so, lflag, gdef, buf, i, mask, depth + 1),
            6 => gsub_chain_context(t, so, lflag, gdef, buf, i, mask, depth + 1),
            _ => None,
        };
        if res.is_some() {
            break;
        }
    }
}
