//! Text shaping pipeline: BiDi reordering, Arabic joining analysis, GSUB/GPOS, and `kern` fallback.
use crate::bidi::{bidi_mirror, resolve_bidi, visual_runs};
use crate::gpos::apply_gpos;
use crate::gsub::apply_gsub;
use crate::otl_common::{collect_lookups, gdef_class, gdef_mark_attach, BufferGlyph};
use crate::sfnt::Font;
use crate::types::{ShapedGlyph, Tag};
use crate::ucd_join::{lookup_range, JOINING_TYPE};

// Joining types from generated table: 0=U, 1=C, 2=D, 3=R, 4=L, 5=T.
const JT_C: u8 = 1;
const JT_D: u8 = 2;
const JT_R: u8 = 3;
const JT_L: u8 = 4;
const JT_T: u8 = 5;

// Per-glyph feature masks.
const MASK_GLOBAL: u32 = 1 << 0;
const MASK_ISOL: u32 = 1 << 1;
const MASK_INIT: u32 = 1 << 2;
const MASK_MEDI: u32 = 1 << 3;
const MASK_FINA: u32 = 1 << 4;

/// Shapes a UTF-8 paragraph into visually ordered, positioned glyphs in font design units.
pub fn shape_text(font: &Font, text: &str, base_dir: Option<u8>) -> Vec<ShapedGlyph> {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return Vec::new();
    }
    let bidi = resolve_bidi(&chars, base_dir);
    let runs = visual_runs(&bidi);
    let gdef = font.table(*b"GDEF");
    let gsub = font.table(*b"GSUB");
    let gpos = font.table(*b"GPOS");
    let mut output = Vec::with_capacity(chars.len());

    for run in runs {
        let slice = &chars[run.start..run.end];
        let is_rtl = run.is_rtl();
        let is_arabic = slice.iter().any(|&c| is_arabic_char(c));
        let mut buf: Vec<BufferGlyph> = Vec::with_capacity(slice.len());

        // Arabic joining analysis in logical order.
        let join_masks = if is_arabic {
            compute_arabic_masks(slice)
        } else {
            vec![MASK_GLOBAL; slice.len()]
        };

        for (k, &orig_ch) in slice.iter().enumerate() {
            let ch = if is_rtl { bidi_mirror(orig_ch) } else { orig_ch };
            let gid = font.glyph_id(ch);
            let m = font.glyph_metrics(gid);
            buf.push(BufferGlyph {
                gid,
                cluster: (run.start + k) as u32,
                mask: join_masks[k],
                glyph_class: gdef_class(gdef, gid),
                mark_attach: gdef_mark_attach(gdef, gid),
                x_advance: m.advance as i32,
                y_advance: 0,
                x_offset: 0,
                y_offset: 0,
                attach_to: None,
                cursive_parent: None,
            });
        }

        let scripts: &[Tag] = if is_arabic {
            &[*b"arab", *b"DFLT", *b"latn"]
        } else {
            &[*b"latn", *b"DFLT"]
        };
        let gsub_stage1: &[(Tag, u32)] = &[
            (*b"ccmp", MASK_GLOBAL),
            (*b"locl", MASK_GLOBAL),
            (*b"isol", MASK_ISOL),
            (*b"init", MASK_INIT),
            (*b"medi", MASK_MEDI),
            (*b"fina", MASK_FINA),
        ];
        let gsub_stage2: &[(Tag, u32)] = &[
            (*b"rlig", MASK_GLOBAL),
            (*b"liga", MASK_GLOBAL),
            (*b"clig", MASK_GLOBAL),
            (*b"calt", MASK_GLOBAL),
        ];
        if let Some(gs) = gsub {
            if is_arabic {
                let l1 = collect_lookups(gs, scripts, gsub_stage1);
                apply_gsub(gs, gdef, &mut buf, &l1);
                let l2 = collect_lookups(gs, scripts, gsub_stage2);
                apply_gsub(gs, gdef, &mut buf, &l2);
            } else {
                let all: Vec<(Tag, u32)> = gsub_stage1.iter().chain(gsub_stage2.iter()).copied().collect();
                let lookups = collect_lookups(gs, scripts, &all);
                apply_gsub(gs, gdef, &mut buf, &lookups);
            }
        }
        // Refresh base advances from hmtx after GSUB substitutions.
        for g in &mut buf {
            g.x_advance = font.glyph_metrics(g.gid).advance as i32;
        }
        let gpos_feats: &[(Tag, u32)] = &[
            (*b"curs", MASK_GLOBAL),
            (*b"kern", MASK_GLOBAL),
            (*b"mark", MASK_GLOBAL),
            (*b"mkmk", MASK_GLOBAL),
        ];
        let mut used_gpos_kern = false;
        if let Some(gp) = gpos {
            let lookups = collect_lookups(gp, scripts, gpos_feats);
            if !lookups.is_empty() {
                used_gpos_kern = true;
                apply_gpos(gp, &mut buf, &lookups);
            }
        }
        if !used_gpos_kern {
            for i in 0..buf.len().saturating_sub(1) {
                let k = font.kern_pair(buf[i].gid, buf[i + 1].gid) as i32;
                buf[i].x_advance += k;
            }
        }
        if is_rtl {
            // Adjust mark offsets after reversing logical -> visual order by walking to root base.
            for i in 0..buf.len() {
                if buf[i].attach_to.is_some() {
                    let mut root = i;
                    let mut guard = 0usize;
                    while let Some(parent) = buf[root].attach_to {
                        if parent >= root || guard >= buf.len() {
                            break;
                        }
                        root = parent;
                        guard += 1;
                    }
                    if root < i {
                        let mut adv = 0i32;
                        for k in root..i {
                            adv += buf[k].x_advance;
                        }
                        buf[i].x_offset += adv;
                    }
                }
            }
            buf.reverse();
        }
        for g in buf {
            output.push(ShapedGlyph {
                glyph_id: g.gid,
                cluster: g.cluster,
                x_advance: g.x_advance,
                y_advance: g.y_advance,
                x_offset: g.x_offset,
                y_offset: g.y_offset,
            });
        }
    }
    output
}

fn is_arabic_char(ch: char) -> bool {
    let cp = ch as u32;
    (0x0600..=0x06FF).contains(&cp)
        || (0x0750..=0x077F).contains(&cp)
        || (0x08A0..=0x08FF).contains(&cp)
        || (0xFB50..=0xFDFF).contains(&cp)
        || (0xFE70..=0xFEFF).contains(&cp)
}

fn compute_arabic_masks(chars: &[char]) -> Vec<u32> {
    let n = chars.len();
    let jt: Vec<u8> = chars.iter().map(|&c| lookup_range(JOINING_TYPE, c as u32, 0)).collect();
    let mut masks = vec![MASK_GLOBAL; n];
    let join_right = |t: u8| matches!(t, JT_D | JT_R | JT_C);
    let join_left = |t: u8| matches!(t, JT_D | JT_L | JT_C);

    for i in 0..n {
        let cur = jt[i];
        if cur == 0 || cur == JT_T {
            continue;
        }
        // Previous non-transparent character.
        let mut p = i;
        let mut prev_jt = 0u8;
        while p > 0 {
            p -= 1;
            if jt[p] != JT_T {
                prev_jt = jt[p];
                break;
            }
        }
        // Next non-transparent character.
        let mut nx = i + 1;
        let mut next_jt = 0u8;
        while nx < n {
            if jt[nx] != JT_T {
                next_jt = jt[nx];
                break;
            }
            nx += 1;
        }
        let joins_prev = join_right(cur) && join_left(prev_jt);
        let joins_next = join_left(cur) && join_right(next_jt);
        let form = match (joins_prev, joins_next) {
            (false, false) => MASK_ISOL,
            (false, true) => MASK_INIT,
            (true, true) => MASK_MEDI,
            (true, false) => MASK_FINA,
        };
        masks[i] = MASK_GLOBAL | form;
    }
    masks
}
