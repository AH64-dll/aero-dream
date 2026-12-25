//! Type 2 charstring virtual machine for CFF1 and variable CFF2 outlines.
use crate::cff::{VarData, VarRegion};
use crate::types::*;
use aero_math::Vec2;

pub(crate) struct CsVm<'a> {
    pub(crate) is_cff2: bool,
    pub(crate) global: &'a [Vec<u8>],
    pub(crate) local: &'a [Vec<u8>],
    pub(crate) regions: &'a [VarRegion],
    pub(crate) var_data: &'a [VarData],
    pub(crate) coords: &'a [f32],
    pub(crate) vsindex: usize,
    pub(crate) stack: Vec<f32>,
    pub(crate) cmds: Vec<PathCmd>,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) have_width: bool,
    pub(crate) hints: usize,
    pub(crate) in_path: bool,
}

impl<'a> CsVm<'a> {
    fn bias(n: usize) -> i32 {
        if n < 1240 { 107 } else if n < 33900 { 1131 } else { 32768 }
    }
    fn pop_width_if_odd(&mut self, expected_even: bool) {
        if !self.have_width {
            let odd = (self.stack.len() & 1) == 1;
            if odd == expected_even && !self.stack.is_empty() {
                self.stack.remove(0);
            }
            self.have_width = true;
        }
    }
    fn move_to(&mut self, dx: f32, dy: f32) {
        if self.in_path {
            self.cmds.push(PathCmd::Close);
        }
        self.x += dx;
        self.y += dy;
        self.cmds.push(PathCmd::MoveTo(Vec2::new(self.x, self.y)));
        self.in_path = true;
    }
    fn line_to(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
        self.cmds.push(PathCmd::LineTo(Vec2::new(self.x, self.y)));
    }
    fn curve_to(&mut self, dx1: f32, dy1: f32, dx2: f32, dy2: f32, dx3: f32, dy3: f32) {
        let p1 = Vec2::new(self.x + dx1, self.y + dy1);
        let p2 = Vec2::new(p1.x + dx2, p1.y + dy2);
        let p3 = Vec2::new(p2.x + dx3, p2.y + dy3);
        self.x = p3.x;
        self.y = p3.y;
        self.cmds.push(PathCmd::CubicTo(p1, p2, p3));
    }
    pub(crate) fn exec(&mut self, code: &[u8], depth: u32) -> Result<()> {
        if depth > 16 {
            return Err(FontError::new("CFF subr recursion too deep"));
        }
        let mut i = 0usize;
        while i < code.len() {
            let b0 = code[i];
            i += 1;
            match b0 {
                1 | 3 | 18 | 23 => {
                    self.pop_width_if_odd(true);
                    self.hints += self.stack.len() / 2;
                    self.stack.clear();
                }
                19 | 20 => {
                    self.pop_width_if_odd(true);
                    self.hints += self.stack.len() / 2;
                    self.stack.clear();
                    i = i.saturating_add((self.hints + 7) / 8);
                }
                4 => {
                    self.pop_width_if_odd(true);
                    if let Some(&dy) = self.stack.last() { self.move_to(0.0, dy); }
                    self.stack.clear();
                }
                22 => {
                    self.pop_width_if_odd(true);
                    if let Some(&dx) = self.stack.last() { self.move_to(dx, 0.0); }
                    self.stack.clear();
                }
                21 => {
                    self.pop_width_if_odd(false);
                    if self.stack.len() >= 2 {
                        let (dx, dy) = (self.stack[self.stack.len() - 2], self.stack[self.stack.len() - 1]);
                        self.move_to(dx, dy);
                    }
                    self.stack.clear();
                }
                5 => {
                    let s = self.stack.clone();
                    self.stack.clear();
                    for p in s.chunks_exact(2) { self.line_to(p[0], p[1]); }
                }
                6 | 7 => {
                    let mut horiz = b0 == 6;
                    let s = self.stack.clone();
                    self.stack.clear();
                    for v in s {
                        if horiz { self.line_to(v, 0.0); } else { self.line_to(0.0, v); }
                        horiz = !horiz;
                    }
                }
                8 => {
                    let s = self.stack.clone();
                    self.stack.clear();
                    for c in s.chunks_exact(6) { self.curve_to(c[0], c[1], c[2], c[3], c[4], c[5]); }
                }
                24 => {
                    let n = self.stack.len();
                    if n >= 8 {
                        let s = self.stack.clone();
                        self.stack.clear();
                        let mut k = 0;
                        while k + 6 <= n - 2 {
                            self.curve_to(s[k], s[k+1], s[k+2], s[k+3], s[k+4], s[k+5]);
                            k += 6;
                        }
                        self.line_to(s[k], s[k+1]);
                    } else { self.stack.clear(); }
                }
                25 => {
                    let n = self.stack.len();
                    if n >= 8 {
                        let s = self.stack.clone();
                        self.stack.clear();
                        let mut k = 0;
                        while k + 2 <= n - 6 { self.line_to(s[k], s[k+1]); k += 2; }
                        self.curve_to(s[k], s[k+1], s[k+2], s[k+3], s[k+4], s[k+5]);
                    } else { self.stack.clear(); }
                }
                26 => {
                    let s = self.stack.clone();
                    self.stack.clear();
                    let mut k = 0;
                    let dx1 = if s.len() & 1 == 1 { k = 1; s[0] } else { 0.0 };
                    let mut first = true;
                    while k + 4 <= s.len() {
                        let d = if first { first = false; dx1 } else { 0.0 };
                        self.curve_to(d, s[k], s[k+1], s[k+2], 0.0, s[k+3]);
                        k += 4;
                    }
                }
                27 => {
                    let s = self.stack.clone();
                    self.stack.clear();
                    let mut k = 0;
                    let dy1 = if s.len() & 1 == 1 { k = 1; s[0] } else { 0.0 };
                    let mut first = true;
                    while k + 4 <= s.len() {
                        let d = if first { first = false; dy1 } else { 0.0 };
                        self.curve_to(s[k], d, s[k+1], s[k+2], s[k+3], 0.0);
                        k += 4;
                    }
                }
                30 | 31 => {
                    let mut horiz = b0 == 31;
                    let s = self.stack.clone();
                    self.stack.clear();
                    let mut k = 0;
                    while k + 4 <= s.len() {
                        let extra = if k + 5 == s.len() { s[k + 4] } else { 0.0 };
                        if horiz {
                            self.curve_to(s[k], 0.0, s[k+1], s[k+2], extra, s[k+3]);
                        } else {
                            self.curve_to(0.0, s[k], s[k+1], s[k+2], s[k+3], extra);
                        }
                        horiz = !horiz;
                        k += 4;
                    }
                }
                10 => {
                    if let Some(n) = self.stack.pop() {
                        let idx = n as i32 + Self::bias(self.local.len());
                        if idx >= 0 && (idx as usize) < self.local.len() {
                            self.exec(&self.local[idx as usize], depth + 1)?;
                        }
                    }
                }
                29 => {
                    if let Some(n) = self.stack.pop() {
                        let idx = n as i32 + Self::bias(self.global.len());
                        if idx >= 0 && (idx as usize) < self.global.len() {
                            self.exec(&self.global[idx as usize], depth + 1)?;
                        }
                    }
                }
                11 => return Ok(()),
                14 => {
                    if self.in_path { self.cmds.push(PathCmd::Close); self.in_path = false; }
                    return Ok(());
                }
                15 if self.is_cff2 => {
                    if let Some(v) = self.stack.pop() { self.vsindex = v as usize; }
                }
                16 if self.is_cff2 => {
                    self.apply_blend();
                }
                12 if i < code.len() => {
                    let op2 = code[i];
                    i += 1;
                    let s = std::mem::take(&mut self.stack);
                    match op2 {
                        34 if s.len() >= 7 => {
                            self.curve_to(s[0], 0.0, s[1], s[2], s[3], 0.0);
                            self.curve_to(s[4], 0.0, s[5], -s[2], s[6], 0.0);
                        }
                        35 if s.len() >= 12 => {
                            self.curve_to(s[0], s[1], s[2], s[3], s[4], s[5]);
                            self.curve_to(s[6], s[7], s[8], s[9], s[10], s[11]);
                        }
                        36 if s.len() >= 9 => {
                            self.curve_to(s[0], s[1], s[2], s[3], s[4], 0.0);
                            self.curve_to(s[5], 0.0, s[6], s[7], s[8], -(s[1] + s[3] + s[7]));
                        }
                        37 if s.len() >= 11 => {
                            let sx = s[0] + s[2] + s[4] + s[6] + s[8];
                            let sy = s[1] + s[3] + s[5] + s[7] + s[9];
                            self.curve_to(s[0], s[1], s[2], s[3], s[4], s[5]);
                            if sx.abs() > sy.abs() {
                                self.curve_to(s[6], s[7], s[8], s[9], s[10], -sy);
                            } else {
                                self.curve_to(s[6], s[7], s[8], s[9], -sx, s[10]);
                            }
                        }
                        _ => {}
                    }
                }
                28 if i + 1 < code.len() => {
                    self.stack.push(i16::from_be_bytes([code[i], code[i + 1]]) as f32);
                    i += 2;
                }
                32..=246 => self.stack.push(b0 as i32 as f32 - 139.0),
                247..=250 if i < code.len() => {
                    self.stack.push(((b0 as i32 - 247) * 256 + code[i] as i32 + 108) as f32);
                    i += 1;
                }
                251..=254 if i < code.len() => {
                    self.stack.push(-((b0 as i32 - 251) * 256 + code[i] as i32 + 108) as f32);
                    i += 1;
                }
                255 if i + 3 < code.len() => {
                    let raw = i32::from_be_bytes([code[i], code[i+1], code[i+2], code[i+3]]);
                    self.stack.push(raw as f32 / 65_536.0);
                    i += 4;
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn apply_blend(&mut self) {
        let Some(n_f) = self.stack.pop() else { return };
        let n = n_f as usize;
        let k = self.var_data.get(self.vsindex).map(|v| v.regions.len()).unwrap_or(0);
        let need = n * (k + 1);
        if self.stack.len() < need {
            self.stack.clear();
            return;
        }
        let base = self.stack.len() - need;
        let mut scalars = vec![0.0f32; k];
        if let Some(vd) = self.var_data.get(self.vsindex) {
            for (r, &ri) in vd.regions.iter().enumerate() {
                if let Some(reg) = self.regions.get(ri) {
                    let mut sc = 1.0f32;
                    for (ai, &(start, peak, end)) in reg.axes.iter().enumerate() {
                        let c = self.coords.get(ai).copied().unwrap_or(0.0);
                        if peak == 0.0 || c == peak { continue; }
                        if c <= start || c >= end { sc = 0.0; break; }
                        sc *= if c < peak { (c - start) / (peak - start) } else { (end - c) / (end - peak) };
                    }
                    scalars[r] = sc;
                }
            }
        }
        for i in 0..n {
            let mut val = self.stack[base + i];
            for r in 0..k {
                val += self.stack[base + n + i * k + r] * scalars[r];
            }
            self.stack[base + i] = val;
        }
        self.stack.truncate(base + n);
    }
}
