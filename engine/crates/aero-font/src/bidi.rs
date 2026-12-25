//! Unicode Bidirectional Algorithm (UAX #9) backed by compact UCD 16.0 range tables.
use crate::ucd_bidi_a::BIDI_A;
use crate::ucd_bidi_b::BIDI_B;
use crate::ucd_join::{lookup_mirror, lookup_range};

/// BiDi class numeric codes matching the generated `BIDI_A`/`BIDI_B` tables.
pub const BC_L: u8 = 0;
pub const BC_R: u8 = 1;
pub const BC_AL: u8 = 2;
pub const BC_EN: u8 = 3;
pub const BC_ES: u8 = 4;
pub const BC_ET: u8 = 5;
pub const BC_AN: u8 = 6;
pub const BC_CS: u8 = 7;
pub const BC_NSM: u8 = 8;
pub const BC_BN: u8 = 9;
pub const BC_B: u8 = 10;
pub const BC_S: u8 = 11;
pub const BC_WS: u8 = 12;
pub const BC_ON: u8 = 13;
pub const BC_LRE: u8 = 14;
pub const BC_LRO: u8 = 15;
pub const BC_RLE: u8 = 16;
pub const BC_RLO: u8 = 17;
pub const BC_PDF: u8 = 18;
pub const BC_LRI: u8 = 19;
pub const BC_RLI: u8 = 20;
pub const BC_FSI: u8 = 21;
pub const BC_PDI: u8 = 22;

/// Returns the Unicode 16.0 BiDi class code for `ch`.
pub fn bidi_class(ch: char) -> u8 {
    let cp = ch as u32;
    if let Some(last) = BIDI_A.last() {
        if cp <= last.1 {
            return lookup_range(BIDI_A, cp, BC_L);
        }
    }
    lookup_range(BIDI_B, cp, BC_L)
}

/// Returns the mirrored counterpart of `ch` for RTL runs, if defined by Unicode.
pub fn bidi_mirror(ch: char) -> char {
    lookup_mirror(ch as u32).and_then(char::from_u32).unwrap_or(ch)
}

/// Result of BiDi resolution for one paragraph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BidiResult {
    pub base_level: u8,
    pub levels: Vec<u8>,
}

/// A contiguous run of characters sharing the same embedding level in visual order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BidiRun {
    pub start: usize,
    pub end: usize,
    pub level: u8,
}

impl BidiRun {
    pub fn is_rtl(self) -> bool {
        (self.level & 1) == 1
    }
}

/// Resolves BiDi embedding levels for `chars`. If `base_dir` is `None`, auto-detects per P2/P3.
pub fn resolve_bidi(chars: &[char], base_dir: Option<u8>) -> BidiResult {
    let n = chars.len();
    if n == 0 {
        return BidiResult { base_level: base_dir.unwrap_or(0), levels: Vec::new() };
    }
    let orig: Vec<u8> = chars.iter().map(|&c| bidi_class(c)).collect();
    let base_level = base_dir.unwrap_or_else(|| detect_base_level(&orig));
    let mut classes = orig.clone();
    let mut levels = vec![base_level; n];

    // X1-X8: explicit embeddings, overrides, and isolates (max depth 125).
    const MAX_DEPTH: u8 = 125;
    let mut stack: Vec<(u8, u8, bool)> = vec![(base_level, 0, false)]; // (level, override, isolate)
    let mut ov_iso = 0usize;
    let mut ov_emb = 0usize;
    let mut valid_iso = 0usize;
    for i in 0..n {
        let cls = orig[i];
        let (cur_lvl, cur_ov, _) = *stack.last().unwrap();
        match cls {
            BC_RLE | BC_LRE | BC_RLO | BC_LRO => {
                let rtl = matches!(cls, BC_RLE | BC_RLO);
                let next = if rtl { (cur_lvl + 1) | 1 } else { (cur_lvl + 2) & !1 };
                let ov = match cls {
                    BC_LRO => 1,
                    BC_RLO => 2,
                    _ => 0,
                };
                if next <= MAX_DEPTH && ov_iso == 0 && ov_emb == 0 {
                    stack.push((next, ov, false));
                } else if ov_iso == 0 {
                    ov_emb += 1;
                }
                classes[i] = BC_BN;
                levels[i] = cur_lvl;
            }
            BC_RLI | BC_LRI | BC_FSI => {
                let rtl = match cls {
                    BC_RLI => true,
                    BC_LRI => false,
                    _ => detect_isolate_rtl(&orig[i + 1..]),
                };
                levels[i] = cur_lvl;
                classes[i] = if cur_ov == 1 { BC_L } else if cur_ov == 2 { BC_R } else { cls };
                let next = if rtl { (cur_lvl + 1) | 1 } else { (cur_lvl + 2) & !1 };
                if next <= MAX_DEPTH && ov_iso == 0 && ov_emb == 0 {
                    valid_iso += 1;
                    stack.push((next, 0, true));
                } else {
                    ov_iso += 1;
                }
            }
            BC_PDI => {
                if ov_iso > 0 {
                    ov_iso -= 1;
                } else if valid_iso > 0 {
                    ov_emb = 0;
                    while let Some(&(_, _, iso)) = stack.last() {
                        stack.pop();
                        if iso {
                            break;
                        }
                    }
                    valid_iso -= 1;
                }
                let (nl, nov, _) = *stack.last().unwrap();
                levels[i] = nl;
                classes[i] = if nov == 1 { BC_L } else if nov == 2 { BC_R } else { BC_ON };
            }
            BC_PDF => {
                if ov_iso == 0 {
                    if ov_emb > 0 {
                        ov_emb -= 1;
                    } else if stack.len() > 1 && !stack.last().unwrap().2 {
                        stack.pop();
                    }
                }
                classes[i] = BC_BN;
                levels[i] = cur_lvl;
            }
            BC_B => {
                levels[i] = base_level;
            }
            _ => {
                levels[i] = cur_lvl;
                if cur_ov == 1 && cls != BC_BN {
                    classes[i] = BC_L;
                } else if cur_ov == 2 && cls != BC_BN {
                    classes[i] = BC_R;
                }
            }
        }
    }

    // Resolve weak types across each level run (W1-W7).
    let sos = if (base_level & 1) == 1 { BC_R } else { BC_L };
    let mut prev_strong = sos;
    let mut last_non_bn = sos;
    for i in 0..n {
        if classes[i] == BC_BN {
            continue;
        }
        // W1: NSM takes previous non-BN type.
        if classes[i] == BC_NSM {
            classes[i] = if matches!(last_non_bn, BC_LRI | BC_RLI | BC_FSI | BC_PDI) {
                BC_ON
            } else {
                last_non_bn
            };
        }
        // W2: EN -> AN when preceded by AL.
        if classes[i] == BC_EN && prev_strong == BC_AL {
            classes[i] = BC_AN;
        }
        // W3: AL -> R.
        if matches!(classes[i], BC_L | BC_R | BC_AL) {
            prev_strong = classes[i];
        }
        if classes[i] == BC_AL {
            classes[i] = BC_R;
        }
        last_non_bn = classes[i];
    }
    // W4: single ES/CS between matching numbers.
    for i in 1..n.saturating_sub(1) {
        let p = classes[i - 1];
        let nx = classes[i + 1];
        if classes[i] == BC_ES && p == BC_EN && nx == BC_EN {
            classes[i] = BC_EN;
        } else if classes[i] == BC_CS && p == nx && matches!(p, BC_EN | BC_AN) {
            classes[i] = p;
        }
    }
    // W5: sequences of ET adjacent to EN -> EN.
    let mut i = 0usize;
    while i < n {
        if classes[i] == BC_ET {
            let start = i;
            while i < n && classes[i] == BC_ET {
                i += 1;
            }
            let left_en = start > 0 && classes[start - 1] == BC_EN;
            let right_en = i < n && classes[i] == BC_EN;
            if left_en || right_en {
                for slot in &mut classes[start..i] {
                    *slot = BC_EN;
                }
            }
        } else {
            i += 1;
        }
    }
    // W6: remaining separators/terminators -> ON.
    for c in &mut classes {
        if matches!(*c, BC_ES | BC_ET | BC_CS | BC_BN) {
            *c = BC_ON;
        }
    }
    // W7: EN -> L when last strong type is L.
    let mut strong = sos;
    for c in &mut classes {
        if *c == BC_EN && strong == BC_L {
            *c = BC_L;
        } else if *c == BC_L || *c == BC_R {
            strong = *c;
        }
    }

    // N1-N2: resolve neutrals (WS, S, B, ON, isolates).
    let is_neutral = |c: u8| matches!(c, BC_ON | BC_WS | BC_S | BC_B | BC_LRI | BC_RLI | BC_FSI | BC_PDI);
    let to_strong = |c: u8| match c {
        BC_L => BC_L,
        BC_R | BC_EN | BC_AN => BC_R,
        _ => BC_ON,
    };
    let mut j = 0usize;
    while j < n {
        if is_neutral(classes[j]) {
            let start = j;
            let emb = if (levels[j] & 1) == 1 { BC_R } else { BC_L };
            while j < n && is_neutral(classes[j]) {
                j += 1;
            }
            let left = if start > 0 { to_strong(classes[start - 1]) } else { emb };
            let right = if j < n { to_strong(classes[j]) } else { emb };
            let resolved = if left == right && (left == BC_L || left == BC_R) { left } else { emb };
            for slot in &mut classes[start..j] {
                *slot = resolved;
            }
        } else {
            j += 1;
        }
    }

    // I1-I2: implicit levels.
    for k in 0..n {
        if (levels[k] & 1) == 0 {
            if classes[k] == BC_R {
                levels[k] += 1;
            } else if matches!(classes[k], BC_AN | BC_EN) {
                levels[k] += 2;
            }
        } else if matches!(classes[k], BC_L | BC_EN | BC_AN) {
            levels[k] += 1;
        }
    }

    // L1: trailing whitespace / segment / paragraph separators reset to base_level.
    for k in (0..n).rev() {
        if matches!(orig[k], BC_WS | BC_S | BC_B | BC_LRE | BC_RLE | BC_LRO | BC_RLO | BC_PDF | BC_BN) {
            levels[k] = base_level;
        } else {
            break;
        }
    }
    BidiResult { base_level, levels }
}

/// Returns level runs reordered visually according to UAX #9 rule L2.
pub fn visual_runs(res: &BidiResult) -> Vec<BidiRun> {
    let n = res.levels.len();
    if n == 0 {
        return Vec::new();
    }
    let mut runs = Vec::new();
    let mut start = 0usize;
    let mut max_lvl = res.levels[0];
    let mut min_odd = u8::MAX;
    for i in 1..n {
        let l = res.levels[i];
        max_lvl = max_lvl.max(l);
        if (l & 1) == 1 {
            min_odd = min_odd.min(l);
        }
        if l != res.levels[start] {
            runs.push(BidiRun { start, end: i, level: res.levels[start] });
            start = i;
        }
    }
    if (res.levels[0] & 1) == 1 {
        min_odd = min_odd.min(res.levels[0]);
    }
    runs.push(BidiRun { start, end: n, level: res.levels[start] });

    if min_odd == u8::MAX {
        return runs;
    }
    let mut lvl = max_lvl;
    while lvl >= min_odd {
        let mut i = 0usize;
        while i < runs.len() {
            if runs[i].level >= lvl {
                let s = i;
                while i < runs.len() && runs[i].level >= lvl {
                    i += 1;
                }
                runs[s..i].reverse();
            } else {
                i += 1;
            }
        }
        if lvl == 0 {
            break;
        }
        lvl -= 1;
    }
    runs
}

fn detect_base_level(classes: &[u8]) -> u8 {
    let mut depth = 0usize;
    for &c in classes {
        match c {
            BC_LRI | BC_RLI | BC_FSI => depth += 1,
            BC_PDI => depth = depth.saturating_sub(1),
            BC_L if depth == 0 => return 0,
            BC_R | BC_AL if depth == 0 => return 1,
            _ => {}
        }
    }
    0
}

fn detect_isolate_rtl(rest: &[u8]) -> bool {
    let mut depth = 0usize;
    for &c in rest {
        match c {
            BC_LRI | BC_RLI | BC_FSI => depth += 1,
            BC_PDI => {
                if depth == 0 {
                    return false;
                }
                depth -= 1;
            }
            BC_L if depth == 0 => return false,
            BC_R | BC_AL if depth == 0 => return true,
            _ => {}
        }
    }
    false
}
