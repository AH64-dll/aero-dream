//! Unicode Line Breaking Algorithm (UAX #14) backed by compact UCD 16.0 range tables.
use crate::ucd_join::lookup_range;
use crate::ucd_lb_a::LB_A;
use crate::ucd_lb_b::LB_B;

// Numeric codes matching the generated `LB_A`/`LB_B` tables.
const LB_BK: u8 = 1;
const LB_CR: u8 = 2;
const LB_LF: u8 = 3;
const LB_NL: u8 = 4;
const LB_SP: u8 = 5;
const LB_ZW: u8 = 6;
const LB_WJ: u8 = 7;
const LB_GL: u8 = 8;
const LB_BA: u8 = 9;
const LB_BB: u8 = 10;
const LB_HY: u8 = 11;
const LB_NS: u8 = 12;
const LB_OP: u8 = 13;
const LB_CL: u8 = 14;
const LB_CP: u8 = 15;
const LB_EX: u8 = 16;
const LB_IS: u8 = 17;
const LB_NU: u8 = 18;
const LB_PR: u8 = 19;
const LB_PO: u8 = 20;
const LB_QU: u8 = 21;
const LB_AL: u8 = 22;
const LB_ID: u8 = 23;
const LB_CM: u8 = 24;
const LB_SY: u8 = 25;
const LB_IN: u8 = 26;
const LB_HL: u8 = 27;
const LB_ZWJ: u8 = 28;
const LB_B2: u8 = 30;
const LB_AI: u8 = 31;
const LB_CJ: u8 = 32;
const LB_SA: u8 = 35;

/// Break decision after a character index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BreakOpportunity {
    None,
    Allowed,
    Mandatory,
}

/// Returns the Unicode 16.0 Line_Break class code for `ch`.
pub fn line_break_class(ch: char) -> u8 {
    let cp = ch as u32;
    let raw = if cp <= 0xFFFF {
        if let Some(last) = LB_A.last() {
            if cp <= last.1 {
                lookup_range(LB_A, cp, 0)
            } else {
                lookup_range(LB_B, cp, 0)
            }
        } else {
            0
        }
    } else {
        LB_AL
    };
    match raw {
        0 | LB_AI | LB_SA => LB_AL,
        LB_CJ => LB_NS,
        other => other,
    }
}

/// Computes UAX #14 break opportunities after each character in `text`.
pub fn line_breaks(text: &str) -> Vec<BreakOpportunity> {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    if n == 0 {
        return Vec::new();
    }
    let mut out = vec![BreakOpportunity::None; n];
    let classes: Vec<u8> = chars.iter().map(|&c| line_break_class(c)).collect();
    let mut prev_eff = classes[0];
    let mut prev_raw = classes[0];

    for i in 0..n {
        let cur = classes[i];
        if i + 1 == n {
            out[i] = BreakOpportunity::Mandatory;
            break;
        }
        let next = classes[i + 1];
        // LB4-LB6: mandatory hard breaks (keep CR+LF together).
        if cur == LB_CR && next == LB_LF {
            out[i] = BreakOpportunity::None;
            prev_raw = cur;
            continue;
        }
        if matches!(cur, LB_BK | LB_CR | LB_LF | LB_NL) {
            out[i] = BreakOpportunity::Mandatory;
            prev_eff = next;
            prev_raw = cur;
            continue;
        }
        // LB7: do not break before SP or ZW.
        if next == LB_SP || next == LB_ZW {
            out[i] = BreakOpportunity::None;
        } else if prev_raw == LB_ZW {
            // LB8: break after ZW.
            out[i] = BreakOpportunity::Allowed;
        } else if prev_raw == LB_ZWJ || next == LB_ZWJ || next == LB_CM {
            // LB8a/LB9: keep ZWJ/CM attached.
            out[i] = BreakOpportunity::None;
        } else if prev_raw == LB_SP {
            // LB18: break after space.
            out[i] = BreakOpportunity::Allowed;
        } else if prev_eff == LB_WJ || next == LB_WJ {
            // LB11: word joiner.
            out[i] = BreakOpportunity::None;
        } else if prev_eff == LB_GL || next == LB_GL {
            // LB12/LB12a: glue.
            out[i] = BreakOpportunity::None;
        } else if matches!(next, LB_CL | LB_CP | LB_EX | LB_IS | LB_SY) {
            // LB13: do not break before closing punctuation.
            out[i] = BreakOpportunity::None;
        } else if prev_eff == LB_OP || prev_eff == LB_QU || next == LB_QU {
            // LB14/LB19: opening paren and quotes.
            out[i] = BreakOpportunity::None;
        } else if prev_eff == LB_BB || next == LB_NS {
            // LB21.
            out[i] = BreakOpportunity::None;
        } else if (prev_eff == LB_BA || prev_eff == LB_HY) && next == LB_AL {
            // Break allowed after hyphen/BA before letters.
            out[i] = BreakOpportunity::Allowed;
        } else if next == LB_BA || next == LB_HY || next == LB_IN {
            out[i] = BreakOpportunity::None;
        } else if prev_eff == LB_B2 && next == LB_B2 {
            out[i] = BreakOpportunity::None;
        } else if matches!(prev_eff, LB_AL | LB_HL | LB_NU) && matches!(next, LB_AL | LB_HL | LB_NU) {
            // LB23: do not break between letters and numbers.
            out[i] = BreakOpportunity::None;
        } else if (prev_eff == LB_PR && next == LB_NU)
            || (prev_eff == LB_NU && next == LB_PO)
            || (prev_eff == LB_HY && next == LB_NU)
        {
            out[i] = BreakOpportunity::None;
        } else if prev_eff == LB_ID || next == LB_ID {
            // CJK ideographs break freely.
            out[i] = BreakOpportunity::Allowed;
        } else if prev_eff == LB_BA || prev_eff == LB_HY {
            out[i] = BreakOpportunity::Allowed;
        } else {
            out[i] = BreakOpportunity::None;
        }

        if !matches!(next, LB_CM | LB_ZWJ | LB_SP) {
            prev_eff = next;
        }
        prev_raw = next;
    }
    out
}

/// Greedy line wrapper returning `(char_start, char_end)` slices within `max_width`.
pub fn wrap_lines(advances: &[f32], breaks: &[BreakOpportunity], max_width: f32) -> Vec<(usize, usize)> {
    let n = advances.len();
    if n == 0 {
        return Vec::new();
    }
    let mut lines = Vec::new();
    let mut line_start = 0usize;
    let mut width = 0.0f32;
    let mut last_break: Option<usize> = None;

    for i in 0..n {
        width += advances[i];
        let brk = breaks.get(i).copied().unwrap_or(BreakOpportunity::None);
        if width > max_width && i > line_start {
            if let Some(b) = last_break {
                lines.push((line_start, b + 1));
                line_start = b + 1;
                width = advances[line_start..=i].iter().sum();
                last_break = if brk == BreakOpportunity::Allowed { Some(i) } else { None };
                if brk == BreakOpportunity::Mandatory {
                    lines.push((line_start, i + 1));
                    line_start = i + 1;
                    width = 0.0;
                    last_break = None;
                }
                continue;
            }
        }
        if brk == BreakOpportunity::Mandatory {
            lines.push((line_start, i + 1));
            line_start = i + 1;
            width = 0.0;
            last_break = None;
            continue;
        }
        if brk == BreakOpportunity::Allowed {
            last_break = Some(i);
        }
    }
    if line_start < n {
        lines.push((line_start, n));
    }
    lines
}
