//! CFF1 and CFF2 Type 2 charstring outline decoder (including variable CFF2 `blend` + IVS).
use crate::cff_vm::CsVm;
use crate::types::*;
use aero_math::Vec2;

struct Index {
    ranges: Vec<(usize, usize)>,
    end: usize,
}

fn parse_index(data: &[u8], off: usize, is_cff2: bool) -> Result<Index> {
    let (count, pos) = if is_cff2 {
        (u32_be(data, off)? as usize, off + 4)
    } else {
        (u16_be(data, off)? as usize, off + 2)
    };
    if count == 0 {
        return Ok(Index { ranges: Vec::new(), end: pos });
    }
    let off_size = *data.get(pos).ok_or_else(|| FontError::new("trunc CFF offSize"))? as usize;
    if !(1..=4).contains(&off_size) {
        return Err(FontError::new("invalid CFF INDEX offSize"));
    }
    let arr_start = pos + 1;
    let base = arr_start + (count + 1) * off_size - 1;
    let mut offsets = Vec::with_capacity(count + 1);
    for i in 0..=count {
        let mut v = 0usize;
        for b in 0..off_size {
            v = (v << 8) | *data.get(arr_start + i * off_size + b)
                .ok_or_else(|| FontError::new("trunc CFF offset"))? as usize;
        }
        offsets.push(base + v);
    }
    let mut ranges = Vec::with_capacity(count);
    for i in 0..count {
        let s = offsets[i];
        let e = offsets[i + 1];
        if e < s || e > data.len() {
            return Err(FontError::new("CFF INDEX range out of bounds"));
        }
        ranges.push((s, e));
    }
    Ok(Index { ranges, end: *offsets.last().unwrap_or(&pos) })
}

struct DictVal {
    op: u16,
    nums: Vec<f32>,
}

fn parse_dict(slice: &[u8]) -> Vec<DictVal> {
    let mut out = Vec::new();
    let mut stack = Vec::new();
    let mut i = 0usize;
    while i < slice.len() {
        let b0 = slice[i];
        match b0 {
            0..=24 => {
                let op = if b0 == 12 && i + 1 < slice.len() {
                    i += 1;
                    0x0C00 | slice[i] as u16
                } else {
                    b0 as u16
                };
                out.push(DictVal { op, nums: std::mem::take(&mut stack) });
                i += 1;
            }
            28 if i + 2 < slice.len() => {
                stack.push(i16::from_be_bytes([slice[i + 1], slice[i + 2]]) as f32);
                i += 3;
            }
            29 if i + 4 < slice.len() => {
                let v = i32::from_be_bytes([slice[i + 1], slice[i + 2], slice[i + 3], slice[i + 4]]);
                stack.push(v as f32);
                i += 5;
            }
            30 => {
                i += 1;
                let mut s = String::new();
                while i < slice.len() {
                    let b = slice[i];
                    i += 1;
                    for nib in [b >> 4, b & 0x0F] {
                        match nib {
                            0..=9 => s.push((b'0' + nib) as char),
                            10 => s.push('.'),
                            11 => s.push('E'),
                            12 => s.push_str("E-"),
                            14 => s.push('-'),
                            15 => break,
                            _ => {}
                        }
                    }
                    if (b & 0x0F) == 15 || (b >> 4) == 15 {
                        break;
                    }
                }
                stack.push(s.parse().unwrap_or(0.0));
            }
            32..=246 => {
                stack.push(b0 as i32 as f32 - 139.0);
                i += 1;
            }
            247..=250 if i + 1 < slice.len() => {
                stack.push(((b0 as i32 - 247) * 256 + slice[i + 1] as i32 + 108) as f32);
                i += 2;
            }
            251..=254 if i + 1 < slice.len() => {
                stack.push(-((b0 as i32 - 251) * 256 + slice[i + 1] as i32 + 108) as f32);
                i += 2;
            }
            _ => i += 1,
        }
    }
    out
}

#[derive(Clone)]
pub(crate) struct VarRegion {
    pub(crate) axes: Vec<(f32, f32, f32)>,
}

#[allow(dead_code)]
#[derive(Clone)]
pub(crate) struct VarData {
    pub(crate) regions: Vec<usize>,
    pub(crate) items: Vec<Vec<f32>>,
}

#[derive(Clone)]
struct SubrSet {
    local: Vec<Vec<u8>>,
}

/// Parsed CFF1 or CFF2 outline engine.
pub(crate) struct CffFont {
    is_cff2: bool,
    global_subrs: Vec<Vec<u8>>,
    charstrings: Vec<Vec<u8>>,
    fd_select: Vec<usize>,
    subr_sets: Vec<SubrSet>,
    pub(crate) regions: Vec<VarRegion>,
    var_data: Vec<VarData>,
    default_vsindex: usize,
}

impl CffFont {
    pub fn parse_cff1(data: &[u8]) -> Result<Self> {
        let hdr_size = *data.get(2).ok_or_else(|| FontError::new("trunc CFF1 hdr"))? as usize;
        let name_idx = parse_index(data, hdr_size, false)?;
        let top_idx = parse_index(data, name_idx.end, false)?;
        let str_idx = parse_index(data, top_idx.end, false)?;
        let gsubr_idx = parse_index(data, str_idx.end, false)?;
        let global_subrs = collect_slices(data, &gsubr_idx);
        let (ts, te) = top_idx.ranges.first().copied().ok_or_else(|| FontError::new("empty CFF1 TopDICT"))?;
        let top_dict = parse_dict(&data[ts..te]);
        let cs_off = find_num(&top_dict, 17).unwrap_or(0.0) as usize;
        let cs_idx = parse_index(data, cs_off, false)?;
        let charstrings = collect_slices(data, &cs_idx);
        let ng = charstrings.len();
        let mut subr_sets = Vec::new();
        let mut fd_select = vec![0usize; ng];

        if let Some(fda_off) = find_num(&top_dict, 0x0C24).map(|x| x as usize) {
            if let Some(fds_off) = find_num(&top_dict, 0x0C25).map(|x| x as usize) {
                fd_select = parse_fd_select(data, fds_off, ng)?;
            }
            let fd_idx = parse_index(data, fda_off, false)?;
            for (fs, fe) in fd_idx.ranges {
                let fd = parse_dict(&data[fs..fe]);
                subr_sets.push(load_local_subrs(data, &fd, false));
            }
        } else {
            subr_sets.push(load_local_subrs(data, &top_dict, false));
        }
        Ok(Self {
            is_cff2: false, global_subrs, charstrings, fd_select, subr_sets,
            regions: Vec::new(), var_data: Vec::new(), default_vsindex: 0,
        })
    }

    pub fn parse_cff2(data: &[u8]) -> Result<Self> {
        let hdr_size = *data.get(2).ok_or_else(|| FontError::new("trunc CFF2 hdr"))? as usize;
        let top_len = u16_be(data, 3)? as usize;
        let top_dict = parse_dict(data.get(hdr_size..hdr_size + top_len)
            .ok_or_else(|| FontError::new("trunc CFF2 TopDICT"))?);
        let gsubr_idx = parse_index(data, hdr_size + top_len, true)?;
        let global_subrs = collect_slices(data, &gsubr_idx);
        let cs_off = find_num(&top_dict, 17).unwrap_or(0.0) as usize;
        let cs_idx = parse_index(data, cs_off, true)?;
        let charstrings = collect_slices(data, &cs_idx);
        let ng = charstrings.len();
        let mut regions = Vec::new();
        let mut var_data = Vec::new();
        if let Some(vs_off) = find_num(&top_dict, 24).map(|x| x as usize) {
            if let Ok((r, vd)) = parse_ivs(data, vs_off + 2) {
                regions = r;
                var_data = vd;
            }
        }
        let mut subr_sets = Vec::new();
        let mut fd_select = vec![0usize; ng];
        if let Some(fda_off) = find_num(&top_dict, 0x0C24).map(|x| x as usize) {
            if let Some(fds_off) = find_num(&top_dict, 0x0C25).map(|x| x as usize) {
                fd_select = parse_fd_select(data, fds_off, ng)?;
            }
            let fd_idx = parse_index(data, fda_off, true)?;
            for (fs, fe) in fd_idx.ranges {
                let fd = parse_dict(&data[fs..fe]);
                subr_sets.push(load_local_subrs(data, &fd, true));
            }
        } else {
            subr_sets.push(SubrSet { local: Vec::new() });
        }
        let default_vsindex = find_num(&top_dict, 22).unwrap_or(0.0) as usize;
        Ok(Self {
            is_cff2: true, global_subrs, charstrings, fd_select, subr_sets,
            regions, var_data, default_vsindex,
        })
    }

    pub fn outline(&self, glyph_id: u16, coords: &[f32]) -> Result<Outline> {
        let gid = glyph_id as usize;
        let cs = self.charstrings.get(gid).ok_or_else(|| FontError::new("CFF glyph out of range"))?;
        let fd = self.fd_select.get(gid).copied().unwrap_or(0);
        let local = self.subr_sets.get(fd).map(|s| s.local.as_slice()).unwrap_or(&[]);
        let mut vm = CsVm {
            is_cff2: self.is_cff2,
            global: &self.global_subrs,
            local,
            regions: &self.regions,
            var_data: &self.var_data,
            coords,
            vsindex: self.default_vsindex,
            stack: Vec::with_capacity(64),
            cmds: Vec::new(),
            x: 0.0,
            y: 0.0,
            have_width: self.is_cff2,
            hints: 0,
            in_path: false,
        };
        vm.exec(cs, 0)?;
        if vm.in_path {
            vm.cmds.push(PathCmd::Close);
        }
        Ok(Outline { cmds: vm.cmds, min: Vec2::ZERO, max: Vec2::ZERO })
    }
}

fn collect_slices(data: &[u8], idx: &Index) -> Vec<Vec<u8>> {
    idx.ranges.iter().map(|&(s, e)| data[s..e].to_vec()).collect()
}

fn find_num(dict: &[DictVal], op: u16) -> Option<f32> {
    dict.iter().find(|d| d.op == op).and_then(|d| d.nums.first().copied())
}

fn load_local_subrs(data: &[u8], dict: &[DictVal], is_cff2: bool) -> SubrSet {
    let Some(entry) = dict.iter().find(|d| d.op == 18) else { return SubrSet { local: Vec::new() } };
    if entry.nums.len() < 2 {
        return SubrSet { local: Vec::new() };
    }
    let size = entry.nums[0] as usize;
    let off = entry.nums[1] as usize;
    let Some(priv_bytes) = data.get(off..off + size) else { return SubrSet { local: Vec::new() } };
    let pd = parse_dict(priv_bytes);
    if let Some(sub_off) = find_num(&pd, 19).map(|x| x as usize) {
        if let Ok(idx) = parse_index(data, off + sub_off, is_cff2) {
            return SubrSet { local: collect_slices(data, &idx) };
        }
    }
    SubrSet { local: Vec::new() }
}

fn parse_fd_select(data: &[u8], off: usize, ng: usize) -> Result<Vec<usize>> {
    let fmt = *data.get(off).ok_or_else(|| FontError::new("trunc FDSelect"))?;
    let mut out = vec![0usize; ng];
    if fmt == 0 {
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = *data.get(off + 1 + i).unwrap_or(&0) as usize;
        }
    } else if fmt == 3 {
        let nr = u16_be(data, off + 1)? as usize;
        for r in 0..nr {
            let first = u16_be(data, off + 3 + r * 3)? as usize;
            let fd = *data.get(off + 5 + r * 3).unwrap_or(&0) as usize;
            let next = u16_be(data, off + 3 + (r + 1) * 3)? as usize;
            for g in first..next.min(ng) {
                out[g] = fd;
            }
        }
    }
    Ok(out)
}

fn parse_ivs(data: &[u8], off: usize) -> Result<(Vec<VarRegion>, Vec<VarData>)> {
    let reg_off = u32_be(data, off + 2)? as usize;
    let vd_count = u16_be(data, off + 6)? as usize;
    let axis_count = u16_be(data, off + reg_off)? as usize;
    let reg_count = u16_be(data, off + reg_off + 2)? as usize;
    let mut regions = Vec::with_capacity(reg_count);
    let mut rp = off + reg_off + 4;
    for _ in 0..reg_count {
        let mut axes = Vec::with_capacity(axis_count);
        for _ in 0..axis_count {
            let s = i16_be(data, rp)? as f32 / 16_384.0;
            let p = i16_be(data, rp + 2)? as f32 / 16_384.0;
            let e = i16_be(data, rp + 4)? as f32 / 16_384.0;
            axes.push((s, p, e));
            rp += 6;
        }
        regions.push(VarRegion { axes });
    }
    let mut var_data = Vec::with_capacity(vd_count);
    for i in 0..vd_count {
        let vo = u32_be(data, off + 8 + i * 4)? as usize;
        if vo == 0 {
            continue;
        }
        let vp = off + vo;
        let item_count = u16_be(data, vp)? as usize;
        let short_count = (u16_be(data, vp + 2)? & 0x7FFF) as usize;
        let rc = u16_be(data, vp + 4)? as usize;
        let mut reg_idxs = Vec::with_capacity(rc);
        for r in 0..rc {
            reg_idxs.push(u16_be(data, vp + 6 + r * 2)? as usize);
        }
        let mut dp = vp + 6 + rc * 2;
        let mut items = Vec::with_capacity(item_count);
        for _ in 0..item_count {
            let mut row = Vec::with_capacity(rc);
            for r in 0..rc {
                let d = if r < short_count {
                    let v = i16_be(data, dp)? as f32;
                    dp += 2;
                    v
                } else {
                    let v = *data.get(dp).unwrap_or(&0) as i8 as f32;
                    dp += 1;
                    v
                };
                row.push(d);
            }
            items.push(row);
        }
        var_data.push(VarData { regions: reg_idxs, items });
    }
    Ok((regions, var_data))
}

