//! OpenType `GPOS` lookup executor (single, pair, cursive, mark-to-base, mark-to-lig, mark-to-mark).
use crate::otl_common::*;
use crate::types::*;

/// Applies a list of `(lookup_index, feature_mask)` GPOS lookups in lookup order.
pub fn apply_gpos(gpos: &[u8], buf: &mut [BufferGlyph], lookups: &[(u16, u32)]) {
    for &(li, mask) in lookups {
        apply_gpos_lookup(gpos, buf, li, mask, 0);
    }
    // Resolve mark and cursive attachment chains into absolute offsets relative to pen.
    for i in 0..buf.len() {
        if let Some(base) = buf[i].attach_to {
            if base < i {
                buf[i].x_offset += buf[base].x_offset;
                buf[i].y_offset += buf[base].y_offset;
            }
        }
        if let Some((parent, dy)) = buf[i].cursive_parent {
            if parent < buf.len() {
                buf[i].y_offset += buf[parent].y_offset + dy;
            }
        }
    }
}

fn value_record_len(fmt: u16) -> usize {
    (fmt & 0x00FF).count_ones() as usize * 2
}

fn read_value_record(t: &[u8], off: usize, fmt: u16) -> (i32, i32, i32, i32) {
    let mut p = off;
    let mut take = |bit: u16| -> i32 {
        if (fmt & bit) != 0 {
            let v = i16_be(t, p).unwrap_or(0) as i32;
            p += 2;
            v
        } else {
            0
        }
    };
    let xp = take(0x0001);
    let yp = take(0x0002);
    let xa = take(0x0004);
    let ya = take(0x0008);
    (xp, yp, xa, ya)
}

fn apply_val(g: &mut BufferGlyph, v: (i32, i32, i32, i32)) {
    g.x_offset += v.0;
    g.y_offset += v.1;
    g.x_advance += v.2;
    g.y_advance += v.3;
}

fn read_anchor(t: &[u8], off: usize) -> Option<(i32, i32)> {
    if off == 0 {
        return None;
    }
    let _fmt = u16_be(t, off).ok()?;
    let x = i16_be(t, off + 2).ok()? as i32;
    let y = i16_be(t, off + 4).ok()? as i32;
    Some((x, y))
}

fn apply_gpos_lookup(t: &[u8], buf: &mut [BufferGlyph], li: u16, mask: u32, depth: u32) {
    if depth > 8 {
        return;
    }
    let Some((lo, ltype, lflag, scount)) = lookup_header(t, li) else { return };
    for i in 0..buf.len() {
        if (buf[i].mask & mask) == 0 || skip_glyph(&buf[i], lflag) {
            continue;
        }
        for s in 0..scount {
            let Ok(rel) = u16_be(t, lo + 6 + s * 2) else { continue };
            let mut so = lo + rel as usize;
            let mut st = ltype;
            if st == 9 {
                let Ok(et) = u16_be(t, so + 2) else { continue };
                let Ok(eo) = u32_be(t, so + 4) else { continue };
                st = et;
                so += eo as usize;
            }
            let hit = match st {
                1 => gpos_single(t, so, buf, i),
                2 => gpos_pair(t, so, lflag, buf, i),
                3 => gpos_cursive(t, so, lflag, buf, i),
                4 => gpos_mark_base(t, so, lflag, buf, i),
                5 => gpos_mark_lig(t, so, lflag, buf, i),
                6 => gpos_mark_mark(t, so, lflag, buf, i),
                8 => gpos_chain_context(t, so, lflag, buf, i, mask, depth + 1),
                _ => false,
            };
            if hit {
                break;
            }
        }
    }
}

fn gpos_single(t: &[u8], so: usize, buf: &mut [BufferGlyph], i: usize) -> bool {
    let Ok(fmt) = u16_be(t, so) else { return false };
    let Ok(cov) = u16_be(t, so + 2) else { return false };
    let Some(ci) = coverage_index(t, so + cov as usize, buf[i].gid) else { return false };
    let Ok(vf) = u16_be(t, so + 4) else { return false };
    let off = if fmt == 1 {
        so + 6
    } else if fmt == 2 {
        so + 8 + ci * value_record_len(vf)
    } else {
        return false;
    };
    apply_val(&mut buf[i], read_value_record(t, off, vf));
    true
}

fn gpos_pair(t: &[u8], so: usize, flag: u16, buf: &mut [BufferGlyph], i: usize) -> bool {
    let Some(j) = next_non_skip(buf, i, flag) else { return false };
    let Ok(fmt) = u16_be(t, so) else { return false };
    let Ok(cov) = u16_be(t, so + 2) else { return false };
    let Some(ci) = coverage_index(t, so + cov as usize, buf[i].gid) else { return false };
    let Ok(vf1) = u16_be(t, so + 4) else { return false };
    let Ok(vf2) = u16_be(t, so + 6) else { return false };
    let l1 = value_record_len(vf1);
    let l2 = value_record_len(vf2);
    if fmt == 1 {
        let Ok(ps_rel) = u16_be(t, so + 10 + ci * 2) else { return false };
        let ps = so + ps_rel as usize;
        let Ok(cnt) = u16_be(t, ps) else { return false };
        let stride = 2 + l1 + l2;
        for k in 0..cnt as usize {
            let po = ps + 2 + k * stride;
            if u16_be(t, po).ok() == Some(buf[j].gid) {
                apply_val(&mut buf[i], read_value_record(t, po + 2, vf1));
                apply_val(&mut buf[j], read_value_record(t, po + 2 + l1, vf2));
                return true;
            }
        }
        false
    } else if fmt == 2 {
        let Ok(cd1) = u16_be(t, so + 8) else { return false };
        let Ok(cd2) = u16_be(t, so + 10) else { return false };
        let Ok(nc2) = u16_be(t, so + 14) else { return false };
        let c1 = class_def(t, so + cd1 as usize, buf[i].gid) as usize;
        let c2 = class_def(t, so + cd2 as usize, buf[j].gid) as usize;
        if c2 >= nc2 as usize {
            return false;
        }
        let rec = so + 16 + (c1 * nc2 as usize + c2) * (l1 + l2);
        apply_val(&mut buf[i], read_value_record(t, rec, vf1));
        apply_val(&mut buf[j], read_value_record(t, rec + l1, vf2));
        true
    } else {
        false
    }
}

fn gpos_cursive(t: &[u8], so: usize, flag: u16, buf: &mut [BufferGlyph], i: usize) -> bool {
    let Some(j) = next_non_skip(buf, i, flag) else { return false };
    let Ok(cov) = u16_be(t, so + 2) else { return false };
    let Some(ci) = coverage_index(t, so + cov as usize, buf[i].gid) else { return false };
    let Some(cj) = coverage_index(t, so + cov as usize, buf[j].gid) else { return false };
    let Ok(exit_rel) = u16_be(t, so + 6 + ci * 4 + 2) else { return false };
    let Ok(entry_rel) = u16_be(t, so + 6 + cj * 4) else { return false };
    let Some((_, ey1)) = (exit_rel != 0).then(|| read_anchor(t, so + exit_rel as usize)).flatten() else {
        return false;
    };
    let Some((_, ey2)) = (entry_rel != 0).then(|| read_anchor(t, so + entry_rel as usize)).flatten() else {
        return false;
    };
    buf[j].cursive_parent = Some((i, ey1 - ey2));
    true
}

fn gpos_mark_base(t: &[u8], so: usize, flag: u16, buf: &mut [BufferGlyph], i: usize) -> bool {
    let Ok(mcov) = u16_be(t, so + 2) else { return false };
    let Some(mi) = coverage_index(t, so + mcov as usize, buf[i].gid) else { return false };
    // Find preceding base glyph (skip marks).
    let mut bi = i;
    loop {
        let Some(prev) = prev_non_skip(buf, bi, flag | LOOKUP_IGNORE_MARKS) else { return false };
        if buf[prev].glyph_class != 3 {
            bi = prev;
            break;
        }
        bi = prev;
    }
    let Ok(bcov) = u16_be(t, so + 4) else { return false };
    let Some(bidx) = coverage_index(t, so + bcov as usize, buf[bi].gid) else { return false };
    let Ok(mclass_cnt) = u16_be(t, so + 6) else { return false };
    let Ok(ma_off) = u16_be(t, so + 8) else { return false };
    let Ok(ba_off) = u16_be(t, so + 10) else { return false };
    let ma = so + ma_off as usize;
    let ba = so + ba_off as usize;
    let Ok(mclass) = u16_be(t, ma + 2 + mi * 4) else { return false };
    let Ok(ma_rel) = u16_be(t, ma + 4 + mi * 4) else { return false };
    if mclass >= mclass_cnt || ma_rel == 0 {
        return false;
    }
    let Ok(ba_rel) = u16_be(t, ba + 2 + (bidx * mclass_cnt as usize + mclass as usize) * 2) else {
        return false;
    };
    if ba_rel == 0 {
        return false;
    }
    let Some((mx, my)) = read_anchor(t, ma + ma_rel as usize) else { return false };
    let Some((bx, by)) = read_anchor(t, ba + ba_rel as usize) else { return false };
    // Offset mark relative to preceding base origin (pen sum between bi and i).
    let mut adv_between = 0i32;
    for k in bi..i {
        adv_between += buf[k].x_advance;
    }
    buf[i].x_offset = bx - mx - adv_between;
    buf[i].y_offset = by - my;
    buf[i].attach_to = Some(bi);
    true
}

fn gpos_mark_lig(t: &[u8], so: usize, flag: u16, buf: &mut [BufferGlyph], i: usize) -> bool {
    let Ok(mcov) = u16_be(t, so + 2) else { return false };
    let Some(mi) = coverage_index(t, so + mcov as usize, buf[i].gid) else { return false };
    let Some(li) = prev_non_skip(buf, i, flag | LOOKUP_IGNORE_MARKS) else { return false };
    let Ok(lcov) = u16_be(t, so + 4) else { return false };
    let Some(lidx) = coverage_index(t, so + lcov as usize, buf[li].gid) else { return false };
    let Ok(mclass_cnt) = u16_be(t, so + 6) else { return false };
    let Ok(ma_off) = u16_be(t, so + 8) else { return false };
    let Ok(la_off) = u16_be(t, so + 10) else { return false };
    let ma = so + ma_off as usize;
    let la = so + la_off as usize;
    let Ok(mclass) = u16_be(t, ma + 2 + mi * 4) else { return false };
    let Ok(ma_rel) = u16_be(t, ma + 4 + mi * 4) else { return false };
    if mclass >= mclass_cnt || ma_rel == 0 {
        return false;
    }
    let Ok(la_rel) = u16_be(t, la + 2 + lidx * 2) else { return false };
    if la_rel == 0 {
        return false;
    }
    let lat = la + la_rel as usize;
    let Ok(comps) = u16_be(t, lat) else { return false };
    if comps == 0 {
        return false;
    }
    let Ok(anc_rel) = u16_be(t, lat + 2 + (mclass as usize) * 2) else { return false };
    if anc_rel == 0 {
        return false;
    }
    let Some((mx, my)) = read_anchor(t, ma + ma_rel as usize) else { return false };
    let Some((lx, ly)) = read_anchor(t, lat + anc_rel as usize) else { return false };
    let mut adv_between = 0i32;
    for k in li..i {
        adv_between += buf[k].x_advance;
    }
    buf[i].x_offset = lx - mx - adv_between;
    buf[i].y_offset = ly - my;
    buf[i].attach_to = Some(li);
    true
}

fn gpos_mark_mark(t: &[u8], so: usize, flag: u16, buf: &mut [BufferGlyph], i: usize) -> bool {
    let Ok(m1cov) = u16_be(t, so + 2) else { return false };
    let Some(m1i) = coverage_index(t, so + m1cov as usize, buf[i].gid) else { return false };
    let Some(prev) = prev_non_skip(buf, i, flag) else { return false };
    let Ok(m2cov) = u16_be(t, so + 4) else { return false };
    let Some(m2i) = coverage_index(t, so + m2cov as usize, buf[prev].gid) else { return false };
    let Ok(mclass_cnt) = u16_be(t, so + 6) else { return false };
    let Ok(m1a_off) = u16_be(t, so + 8) else { return false };
    let Ok(m2a_off) = u16_be(t, so + 10) else { return false };
    let m1a = so + m1a_off as usize;
    let m2a = so + m2a_off as usize;
    let Ok(mclass) = u16_be(t, m1a + 2 + m1i * 4) else { return false };
    let Ok(m1_rel) = u16_be(t, m1a + 4 + m1i * 4) else { return false };
    if mclass >= mclass_cnt || m1_rel == 0 {
        return false;
    }
    let Ok(m2_rel) = u16_be(t, m2a + 2 + (m2i * mclass_cnt as usize + mclass as usize) * 2) else {
        return false;
    };
    if m2_rel == 0 {
        return false;
    }
    let Some((x1, y1)) = read_anchor(t, m1a + m1_rel as usize) else { return false };
    let Some((x2, y2)) = read_anchor(t, m2a + m2_rel as usize) else { return false };
    buf[i].x_offset = x2 - x1;
    buf[i].y_offset = y2 - y1;
    buf[i].attach_to = Some(prev);
    true
}

fn gpos_chain_context(
    t: &[u8],
    so: usize,
    flag: u16,
    buf: &mut [BufferGlyph],
    i: usize,
    mask: u32,
    depth: u32,
) -> bool {
    if u16_be(t, so).ok() != Some(3) {
        return false;
    }
    let mut p = so + 2;
    let Ok(bcnt) = u16_be(t, p) else { return false };
    p += 2;
    let back_p = p;
    p += bcnt as usize * 2;
    let Ok(icnt) = u16_be(t, p) else { return false };
    p += 2;
    if icnt == 0 {
        return false;
    }
    let in_p = p;
    p += icnt as usize * 2;
    let Ok(lcnt) = u16_be(t, p) else { return false };
    p += 2;
    let la_p = p;
    p += lcnt as usize * 2;
    let Ok(scnt) = u16_be(t, p) else { return false };
    let rec_base = p + 2;
    let Ok(c0) = u16_be(t, in_p) else { return false };
    if coverage_index(t, so + c0 as usize, buf[i].gid).is_none() {
        return false;
    }
    if !match_backtrack(buf, i, flag, bcnt as usize, |k, gid| {
        u16_be(t, back_p + k * 2).ok().and_then(|co| coverage_index(t, so + co as usize, gid)).is_some()
    }) {
        return false;
    }
    let Some(matched) = match_input_seq(t, buf, i, flag, icnt as usize - 1, |k, gid| {
        u16_be(t, in_p + (k + 1) * 2).ok().and_then(|co| coverage_index(t, so + co as usize, gid)).is_some()
    }) else {
        return false;
    };
    let last = *matched.last().unwrap();
    if !match_lookahead(buf, last, flag, lcnt as usize, |k, gid| {
        u16_be(t, la_p + k * 2).ok().and_then(|co| coverage_index(t, so + co as usize, gid)).is_some()
    }) {
        return false;
    }
    for s in 0..scnt as usize {
        let Ok(seq_i) = u16_be(t, rec_base + s * 4) else { break };
        let Ok(li) = u16_be(t, rec_base + s * 4 + 2) else { break };
        if let Some(&target) = matched.get(seq_i as usize) {
            if let Some((lo, lt, lf, sc)) = lookup_header(t, li) {
                for sub in 0..sc {
                    let Ok(rel) = u16_be(t, lo + 6 + sub * 2) else { continue };
                    let mut sub_o = lo + rel as usize;
                    let mut st = lt;
                    if st == 9 {
                        let Ok(et) = u16_be(t, sub_o + 2) else { continue };
                        let Ok(eo) = u32_be(t, sub_o + 4) else { continue };
                        st = et;
                        sub_o += eo as usize;
                    }
                    let hit = match st {
                        1 => gpos_single(t, sub_o, buf, target),
                        2 => gpos_pair(t, sub_o, lf, buf, target),
                        3 => gpos_cursive(t, sub_o, lf, buf, target),
                        4 => gpos_mark_base(t, sub_o, lf, buf, target),
                        5 => gpos_mark_lig(t, sub_o, lf, buf, target),
                        6 => gpos_mark_mark(t, sub_o, lf, buf, target),
                        8 => gpos_chain_context(t, sub_o, lf, buf, target, mask, depth + 1),
                        _ => false,
                    };
                    if hit {
                        break;
                    }
                }
            }
        }
    }
    true
}
