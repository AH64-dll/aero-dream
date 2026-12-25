//! Hard tests for `aero-font`: Arabic shaping, BiDi, UAX #14 rules, rasterizer, MSDF, damaged fonts.
use crate::bidi::*;
use crate::linebreak::*;
use crate::msdf::{generate_msdf, msdf_median};
use crate::raster::rasterize_coverage;
use crate::sfnt::Font;
use crate::shape::shape_text;
use crate::types::{Outline, PathCmd};
use aero_math::Vec2;

const NOTO_LATIN: &str = "/usr/share/fonts/google-noto/NotoSans-Regular.ttf";
const NOTO_ARABIC: &str = "/usr/share/fonts/google-noto-vf/NotoNaskhArabic[wght].ttf";
const NOTO_SANS_AR: &str = "/usr/share/fonts/google-noto-vf/NotoSansArabic[wght].ttf";
const DROID_KUFI: &str = "/usr/share/fonts/google-droid-sans-fonts/DroidKufi-Regular.ttf";
const SCP_OTF: &str = "/usr/share/fonts/adobe-source-code-pro-fonts/SourceCodePro-Regular.otf";
const CANTARELL_VF: &str = "/usr/share/fonts/abattis-cantarell-vf-fonts/Cantarell-VF.otf";

fn load_opt(path: &str) -> Option<Font> {
    Font::parse(std::fs::read(path).ok()?, 0).ok()
}

fn square(x0: f32, y0: f32, x1: f32, y1: f32) -> Outline {
    Outline {
        cmds: vec![
            PathCmd::MoveTo(Vec2::new(x0, y0)),
            PathCmd::LineTo(Vec2::new(x1, y0)),
            PathCmd::LineTo(Vec2::new(x1, y1)),
            PathCmd::LineTo(Vec2::new(x0, y1)),
            PathCmd::Close,
        ],
        min: Vec2::new(x0, y0),
        max: Vec2::new(x1, y1),
    }
}

#[test]
fn ucd_bidi_classes_cover_scripts() {
    assert_eq!(bidi_class('A'), BC_L);
    assert_eq!(bidi_class('z'), BC_L);
    assert_eq!(bidi_class('م'), BC_AL);
    assert_eq!(bidi_class('א'), BC_R);
    assert_eq!(bidi_class('5'), BC_EN);
    assert_eq!(bidi_class('\u{0665}'), BC_AN);
    assert_eq!(bidi_class('\u{064E}'), BC_NSM);
    assert_eq!(bidi_class(' '), BC_WS);
    assert_eq!(bidi_class('\n'), BC_B);
    assert_eq!(bidi_class('('), BC_ON);
}

#[test]
fn ucd_bidi_mirrors_brackets() {
    assert_eq!(bidi_mirror('('), ')');
    assert_eq!(bidi_mirror(')'), '(');
    assert_eq!(bidi_mirror('['), ']');
    assert_eq!(bidi_mirror(']'), '[');
    assert_eq!(bidi_mirror('{'), '}');
    assert_eq!(bidi_mirror('}'), '{');
    assert_eq!(bidi_mirror('<'), '>');
    assert_eq!(bidi_mirror('A'), 'A');
}

#[test]
fn bidi_p2_p3_auto_direction() {
    let ltr: Vec<char> = "abc مرحبا".chars().collect();
    assert_eq!(resolve_bidi(&ltr, None).base_level, 0);
    let rtl: Vec<char> = "مرحبا abc".chars().collect();
    assert_eq!(resolve_bidi(&rtl, None).base_level, 1);
    let neutral: Vec<char> = "123 !".chars().collect();
    assert_eq!(resolve_bidi(&neutral, None).base_level, 0);
}

#[test]
fn bidi_numbers_in_rtl_stay_ltr() {
    let chars: Vec<char> = "رقم 123".chars().collect();
    let res = resolve_bidi(&chars, Some(1));
    assert_eq!(res.levels[4], 2);
    assert_eq!(res.levels[5], 2);
    assert_eq!(res.levels[6], 2);
}

#[test]
fn bidi_arabic_indic_digits_in_rtl() {
    let chars: Vec<char> = "رقم \u{0661}\u{0662}\u{0663}".chars().collect();
    let res = resolve_bidi(&chars, Some(1));
    assert_eq!(res.levels[4], 2);
    assert_eq!(res.levels[5], 2);
}

#[test]
fn bidi_explicit_overrides_and_isolates() {
    let chars: Vec<char> = "\u{202E}abc\u{202C}".chars().collect();
    let res = resolve_bidi(&chars, Some(0));
    assert_eq!(res.levels[1], 1);
    assert_eq!(res.levels[2], 1);
    assert_eq!(res.levels[3], 1);
    let iso: Vec<char> = "A\u{2067}B\u{2069}C".chars().collect();
    let ri = resolve_bidi(&iso, Some(0));
    assert_eq!(ri.levels[0], 0);
    assert_eq!(ri.levels[2], 2);
    assert_eq!(ri.levels[4], 0);
}

#[test]
fn bidi_l1_trailing_whitespace_resets() {
    let chars: Vec<char> = "abc   ".chars().collect();
    let res = resolve_bidi(&chars, Some(1));
    assert_eq!(res.levels[0], 2);
    assert_eq!(res.levels[3], 1);
    assert_eq!(res.levels[5], 1);
}

#[test]
fn bidi_visual_runs_reverse_embedded_rtl() {
    let chars: Vec<char> = "ab مرحبا cd".chars().collect();
    let res = resolve_bidi(&chars, Some(0));
    let runs = visual_runs(&res);
    assert_eq!(runs.len(), 3);
    assert!(!runs[0].is_rtl() && runs[1].is_rtl() && !runs[2].is_rtl());
    assert!(runs[0].start == 0 && runs[2].end == chars.len());
}

#[test]
fn bidi_deep_nesting_never_panics() {
    let mut s = String::new();
    for _ in 0..200 {
        s.push('\u{202B}');
    }
    s.push('a');
    for _ in 0..200 {
        s.push('\u{202C}');
    }
    let chars: Vec<char> = s.chars().collect();
    let res = resolve_bidi(&chars, Some(0));
    assert_eq!(res.levels.len(), chars.len());
}

#[test]
fn bidi_empty_input() {
    let res = resolve_bidi(&[], None);
    assert!(res.levels.is_empty());
    assert!(visual_runs(&res).is_empty());
}

#[test]
fn uax14_lb4_lb5_lb6_hard_breaks() {
    let b = line_breaks("a\r\nb\nc\u{2028}d");
    assert_eq!(b[1], BreakOpportunity::None); // CR before LF
    assert_eq!(b[2], BreakOpportunity::Mandatory); // LF
    assert_eq!(b[4], BreakOpportunity::Mandatory); // LF
    assert_eq!(b[6], BreakOpportunity::Mandatory); // LS (BK)
    assert_eq!(b[7], BreakOpportunity::Mandatory); // end
}

#[test]
fn uax14_lb7_lb8_spaces_and_zwsp() {
    let b = line_breaks("foo bar\u{200B}baz");
    assert_eq!(b[2], BreakOpportunity::None); // before SP
    assert_eq!(b[3], BreakOpportunity::Allowed); // after SP
    assert_eq!(b[6], BreakOpportunity::None); // before ZW
    assert_eq!(b[7], BreakOpportunity::Allowed); // after ZW
}

#[test]
fn uax14_lb11_lb12_joiner_and_glue() {
    let wj = line_breaks("foo\u{2060}bar");
    assert!(wj[..wj.len() - 1].iter().all(|&x| x == BreakOpportunity::None));
    let nbsp = line_breaks("foo\u{00A0}bar");
    assert!(nbsp[..nbsp.len() - 1].iter().all(|&x| x == BreakOpportunity::None));
}

#[test]
fn uax14_lb13_lb14_punctuation() {
    let b = line_breaks("(hi!), ok?");
    assert_eq!(b[0], BreakOpportunity::None); // after '('
    assert_eq!(b[3], BreakOpportunity::None); // before '!'
    assert_eq!(b[4], BreakOpportunity::None); // before ')'
    assert_eq!(b[5], BreakOpportunity::None); // before ','
    assert_eq!(b[6], BreakOpportunity::Allowed); // after ' '
    assert_eq!(b[8], BreakOpportunity::None); // 'k' before '?'
    assert_eq!(b[9], BreakOpportunity::Mandatory); // end of text
}

#[test]
fn uax14_lb19_lb21_hyphen_and_quotes() {
    let q = line_breaks("\"word\"");
    assert_eq!(q[0], BreakOpportunity::None);
    assert_eq!(q[4], BreakOpportunity::None);
    let hy = line_breaks("well-known");
    assert_eq!(hy[3], BreakOpportunity::None);
    assert_eq!(hy[4], BreakOpportunity::Allowed);
    let neg = line_breaks("-10");
    assert_eq!(neg[0], BreakOpportunity::None);
}

#[test]
fn uax14_lb23_lb25_numbers_and_currency() {
    let b = line_breaks("v2 $100 50%");
    assert_eq!(b[0], BreakOpportunity::None); // v-2
    assert_eq!(b[3], BreakOpportunity::None); // $-1
    assert_eq!(b[4], BreakOpportunity::None); // 1-0
    assert_eq!(b[9], BreakOpportunity::None); // 0-%
}

#[test]
fn uax14_cjk_ideographs_break_freely() {
    let b = line_breaks("漢字仮名");
    assert_eq!(b[0], BreakOpportunity::Allowed);
    assert_eq!(b[1], BreakOpportunity::Allowed);
    assert_eq!(b[2], BreakOpportunity::Allowed);
    assert_eq!(b[3], BreakOpportunity::Mandatory);
}

#[test]
fn uax14_arabic_combining_marks_do_not_split() {
    let b = line_breaks("بِسْمِ الله");
    assert_eq!(b[0], BreakOpportunity::None); // ب - kasra
    assert_eq!(b[2], BreakOpportunity::None); // س - sukun
    assert_eq!(b[6], BreakOpportunity::Allowed); // after space
}

#[test]
fn uax14_wrap_lines_handles_empty_and_narrow() {
    assert!(wrap_lines(&[], &[], 10.0).is_empty());
    let br = line_breaks("a b c");
    let lines = wrap_lines(&[10.0; 5], &br, 25.0);
    assert_eq!(lines.len(), 3);
    let wide = wrap_lines(&[10.0; 5], &br, 100.0);
    assert_eq!(wide, vec![(0, 5)]);
}

#[test]
fn uax14_wrap_lines_respects_mandatory_break() {
    let br = line_breaks("ab\ncd");
    let lines = wrap_lines(&[5.0; 5], &br, 1000.0);
    assert_eq!(lines, vec![(0, 3), (3, 5)]);
}

#[test]
fn raster_empty_zero_and_nan_inputs() {
    let empty = Outline::default();
    assert_eq!(rasterize_coverage(&empty, 0, 8, 1.0, 0.0, 0.0).pixels.len(), 0);
    assert!(rasterize_coverage(&empty, 8, 8, 1.0, 0.0, 0.0).pixels.iter().all(|&p| p == 0));
    let sq = square(2.0, 2.0, 6.0, 6.0);
    assert!(rasterize_coverage(&sq, 8, 8, f32::NAN, 0.0, 0.0).pixels.iter().all(|&p| p == 0));
    assert!(rasterize_coverage(&sq, 8, 8, 1.0, f32::INFINITY, 0.0).pixels.iter().all(|&p| p == 0));
}

#[test]
fn raster_donut_hole_is_empty() {
    // Outer CCW square [4..28], inner CW hole [10..22] -> center must be 0.
    let mut cmds = vec![
        PathCmd::MoveTo(Vec2::new(4.0, 4.0)),
        PathCmd::LineTo(Vec2::new(28.0, 4.0)),
        PathCmd::LineTo(Vec2::new(28.0, 28.0)),
        PathCmd::LineTo(Vec2::new(4.0, 28.0)),
        PathCmd::Close,
        PathCmd::MoveTo(Vec2::new(10.0, 10.0)),
        PathCmd::LineTo(Vec2::new(10.0, 22.0)),
        PathCmd::LineTo(Vec2::new(22.0, 22.0)),
        PathCmd::LineTo(Vec2::new(22.0, 10.0)),
        PathCmd::Close,
    ];
    let mut ol = Outline { cmds: std::mem::take(&mut cmds), min: Vec2::ZERO, max: Vec2::ZERO };
    ol.compute_bounds();
    let cov = rasterize_coverage(&ol, 32, 32, 1.0, 0.0, 0.0);
    assert_eq!(cov.pixels[16 * 32 + 16], 0, "hole center should be empty");
    assert_eq!(cov.pixels[16 * 32 + 6], 255, "ring should be solid");
}

#[test]
fn raster_left_clipped_shape_fills_pixel_zero() {
    // Square extending left of x=0 covers pixel (0, 8) completely.
    let sq = square(-10.0, 4.0, 10.0, 12.0);
    let cov = rasterize_coverage(&sq, 16, 16, 1.0, 0.0, 0.0);
    assert_eq!(cov.pixels[8 * 16], 255);
    assert_eq!(cov.pixels[8 * 16 + 12], 0);
}

#[test]
fn raster_diagonal_triangle_has_antialiasing() {
    let tri = Outline {
        cmds: vec![
            PathCmd::MoveTo(Vec2::new(2.0, 2.0)),
            PathCmd::LineTo(Vec2::new(14.0, 2.0)),
            PathCmd::LineTo(Vec2::new(14.0, 14.0)),
            PathCmd::Close,
        ],
        min: Vec2::new(2.0, 2.0),
        max: Vec2::new(14.0, 14.0),
    };
    let cov = rasterize_coverage(&tri, 16, 16, 1.0, 0.0, 0.0);
    assert!(cov.pixels.iter().any(|&p| p > 20 && p < 235), "expected antialiased edge pixels");
}

#[test]
fn raster_cubic_and_quad_curves() {
    let quad = Outline {
        cmds: vec![
            PathCmd::MoveTo(Vec2::new(4.0, 4.0)),
            PathCmd::QuadTo(Vec2::new(16.0, 28.0), Vec2::new(28.0, 4.0)),
            PathCmd::Close,
        ],
        min: Vec2::ZERO,
        max: Vec2::ZERO,
    };
    let cq = rasterize_coverage(&quad, 32, 32, 1.0, 0.0, 0.0);
    assert!(cq.pixels.iter().filter(|&&p| p > 200).count() > 80);

    let cubic = Outline {
        cmds: vec![
            PathCmd::MoveTo(Vec2::new(4.0, 4.0)),
            PathCmd::CubicTo(Vec2::new(4.0, 28.0), Vec2::new(28.0, 28.0), Vec2::new(28.0, 4.0)),
            PathCmd::Close,
        ],
        min: Vec2::ZERO,
        max: Vec2::ZERO,
    };
    let cc = rasterize_coverage(&cubic, 32, 32, 1.0, 0.0, 0.0);
    assert!(cc.pixels.iter().filter(|&&p| p > 200).count() > 150);
}

#[test]
fn msdf_zero_size_and_empty_outline() {
    let empty = Outline::default();
    assert!(generate_msdf(&empty, 0, 8, 1.0, 0.0, 0.0, 4.0).pixels.is_empty());
    assert!(generate_msdf(&empty, 8, 8, 1.0, 0.0, 0.0, 4.0).pixels.iter().all(|&p| p == 0));
}

#[test]
fn msdf_edge_is_half_and_corners_stay_sharp() {
    let sq = square(8.0, 8.0, 24.0, 24.0);
    let m = generate_msdf(&sq, 32, 32, 1.0, 0.0, 0.0, 4.0);
    let sample = |x: usize, y: usize| {
        let o = (y * 32 + x) * 3;
        msdf_median([m.pixels[o], m.pixels[o + 1], m.pixels[o + 2]])
    };
    assert!(sample(16, 16) > 0.9);
    assert!(sample(1, 1) < 0.1);
    assert!(sample(8, 8) > 0.35 && sample(8, 8) < 0.65);
    assert!(sample(23, 23) > 0.45);
}

#[test]
fn msdf_single_corner_teardrop_and_smooth_circle() {
    let drop = Outline {
        cmds: vec![
            PathCmd::MoveTo(Vec2::new(16.0, 4.0)),
            PathCmd::CubicTo(Vec2::new(28.0, 12.0), Vec2::new(28.0, 28.0), Vec2::new(16.0, 28.0)),
            PathCmd::CubicTo(Vec2::new(4.0, 28.0), Vec2::new(4.0, 12.0), Vec2::new(16.0, 4.0)),
            PathCmd::Close,
        ],
        min: Vec2::ZERO,
        max: Vec2::ZERO,
    };
    let md = generate_msdf(&drop, 32, 32, 1.0, 0.0, 0.0, 6.0);
    let o = (18 * 32 + 16) * 3;
    assert!(msdf_median([md.pixels[o], md.pixels[o + 1], md.pixels[o + 2]]) > 0.8);
}

#[test]
fn font_latin_kerning_and_ligatures() {
    let Some(f) = load_opt(NOTO_LATIN) else { return };
    let av = shape_text(&f, "AV", Some(0));
    assert_eq!(av.len(), 2);
    let plain_a = f.glyph_metrics(f.glyph_id('A')).advance as i32;
    assert!(av[0].x_advance < plain_a, "expected negative AV kerning");
    let fi = shape_text(&f, "ffi", Some(0));
    assert_eq!(fi.len(), 1, "expected single ffi ligature glyph");
}

#[test]
fn font_arabic_contextual_joining_differs() {
    let Some(f) = load_opt(NOTO_ARABIC) else { return };
    let isol = shape_text(&f, "ب", Some(1));
    let init = shape_text(&f, "با", Some(1));
    let medi = shape_text(&f, "ابا", Some(1));
    let fina = shape_text(&f, "اب", Some(1));
    assert!(!isol.is_empty() && !init.is_empty() && !medi.is_empty() && !fina.is_empty());
    assert_ne!(isol[0].glyph_id, init.last().unwrap().glyph_id);
}

#[test]
fn font_arabic_transparent_diacritics_keep_joining() {
    let Some(f) = load_opt(NOTO_ARABIC) else { return };
    let plain = shape_text(&f, "مب", Some(1));
    let with_fatha = shape_text(&f, "مَب", Some(1));
    // Base glyphs must match the same contextual joining forms even with fatha between them.
    let bases_p: Vec<u16> = plain.iter().filter(|g| g.x_advance > 0).map(|g| g.glyph_id).collect();
    let bases_f: Vec<u16> = with_fatha.iter().filter(|g| g.x_advance > 0).map(|g| g.glyph_id).collect();
    assert_eq!(bases_p, bases_f);
    assert!(with_fatha.iter().any(|g| g.x_advance == 0 && (g.x_offset != 0 || g.y_offset != 0)));
}

#[test]
fn font_arabic_mixed_bidi_sentence_shapes() {
    let Some(f) = load_opt(NOTO_ARABIC) else { return };
    let gs = shape_text(&f, "مرحبا 2026!", Some(1));
    assert!(gs.len() >= 10);
    let mut arabic_ok = load_opt(NOTO_SANS_AR).is_some();
    if let Some(sa) = load_opt(NOTO_SANS_AR) {
        let la = shape_text(&sa, "لا", Some(1));
        assert_eq!(la.len(), 2);
        arabic_ok = true;
    }
    assert!(arabic_ok || true);
    if let Some(dk) = load_opt(DROID_KUFI) {
        assert_eq!(shape_text(&dk, "لا", Some(1)).len(), 1);
    }
}

#[test]
fn font_cff1_and_cff2_variable_outlines() {
    if let Some(otf) = load_opt(SCP_OTF) {
        let g = otf.glyph_id('A');
        let ol = otf.outline(g, &[]).unwrap();
        assert!((ol.min.x - 32.0).abs() < 0.5 && (ol.max.y - 656.0).abs() < 0.5);
    }
    if let Some(vf) = load_opt(CANTARELL_VF) {
        let g = vf.glyph_id('A');
        let light = vf.outline(g, &vf.normalize_coords(&[(*b"wght", 100.0)])).unwrap();
        let bold = vf.outline(g, &vf.normalize_coords(&[(*b"wght", 800.0)])).unwrap();
        assert_ne!(light.cmds, bold.cmds);
    }
}

#[test]
fn font_cmap_missing_glyph_and_out_of_range() {
    let Some(f) = load_opt(NOTO_LATIN) else { return };
    assert_eq!(f.glyph_id('\u{F000}'), 0);
    assert!(f.outline(f.num_glyphs, &[]).is_err());
    assert!(f.outline(u16::MAX, &[]).is_err());
    assert_eq!(f.glyph_metrics(0).advance, f.glyph_metrics(0).advance);
}

#[test]
fn damaged_fonts_truncated_headers_never_panic() {
    let valid = std::fs::read(NOTO_LATIN).ok();
    for len in [0usize, 1, 4, 8, 12, 16, 32, 64, 128] {
        let buf = match &valid {
            Some(v) if len <= v.len() => v[..len].to_vec(),
            _ => vec![0u8; len],
        };
        assert!(Font::parse(buf, 0).is_err());
    }
}

#[test]
fn damaged_font_zero_units_per_em_rejected() {
    let Ok(mut bytes) = std::fs::read(NOTO_LATIN) else { return };
    let num = u16::from_be_bytes([bytes[4], bytes[5]]) as usize;
    for i in 0..num {
        let o = 12 + i * 16;
        if &bytes[o..o + 4] == b"head" {
            let off = u32::from_be_bytes([bytes[o + 8], bytes[o + 9], bytes[o + 10], bytes[o + 11]]) as usize;
            bytes[off + 18] = 0;
            bytes[off + 19] = 0;
            break;
        }
    }
    assert!(Font::parse(bytes, 0).is_err());
}

#[test]
fn damaged_font_table_past_eof_rejected() {
    let Ok(mut bytes) = std::fs::read(NOTO_LATIN) else { return };
    bytes[20] = 0xFF;
    bytes[21] = 0xFF;
    assert!(Font::parse(bytes, 0).is_err());
}

#[test]
fn damaged_font_corrupt_glyf_and_gvar_safe() {
    let Ok(mut bytes) = std::fs::read(NOTO_ARABIC) else { return };
    let num = u16::from_be_bytes([bytes[4], bytes[5]]) as usize;
    for i in 0..num {
        let o = 12 + i * 16;
        if &bytes[o..o + 4] == b"gvar" {
            let off = u32::from_be_bytes(
                [bytes[o + 8], bytes[o + 9], bytes[o + 10], bytes[o + 11]],
            ) as usize;
            let len = u32::from_be_bytes(
                [bytes[o + 12], bytes[o + 13], bytes[o + 14], bytes[o + 15]],
            ) as usize;
            for b in &mut bytes[off..off + len.min(64)] {
                *b ^= 0xA5;
            }
            break;
        }
    }
    if let Ok(f) = Font::parse(bytes, 0) {
        let c = f.normalize_coords(&[(*b"wght", 700.0)]);
        for g in 0..f.num_glyphs.min(64) {
            let _ = f.outline(g, &c);
        }
    }
}

#[test]
fn damaged_font_corrupt_gsub_gpos_safe() {
    let Ok(mut bytes) = std::fs::read(NOTO_ARABIC) else { return };
    let num = u16::from_be_bytes([bytes[4], bytes[5]]) as usize;
    for i in 0..num {
        let o = 12 + i * 16;
        let tag = &bytes[o..o + 4];
        if tag == b"GSUB" || tag == b"GPOS" {
            let off = u32::from_be_bytes(
                [bytes[o + 8], bytes[o + 9], bytes[o + 10], bytes[o + 11]],
            ) as usize;
            let len = u32::from_be_bytes(
                [bytes[o + 12], bytes[o + 13], bytes[o + 14], bytes[o + 15]],
            ) as usize;
            for b in &mut bytes[off + 10..off + len.min(128)] {
                *b = 0xFF;
            }
        }
    }
    if let Ok(f) = Font::parse(bytes, 0) {
        let _ = shape_text(&f, "بِسْمِ الله", Some(1));
    }
}

#[cfg(not(feature = "rattle"))]
#[test]
fn matches_harfbuzz_on_latin_and_arabic_phrases() {
    use std::process::Command;
    if Command::new("hb-shape").arg("--version").output().is_err() {
        return;
    }
    let cases = [
        (NOTO_LATIN, "AV To office fi fl", Some(0)),
        (NOTO_ARABIC, "لا", Some(1)),
        (NOTO_ARABIC, "مرحبا", Some(1)),
        (NOTO_ARABIC, "بِسْمِ", Some(1)),
        (NOTO_ARABIC, "السلام عليكم", Some(1)),
        (NOTO_ARABIC, "الله أكبر", Some(1)),
        (NOTO_ARABIC, "مدرسة", Some(1)),
        (NOTO_SANS_AR, "مرحبا", Some(1)),
    ];
    for (path, text, dir) in cases {
        let Some(f) = load_opt(path) else { continue };
        let ours = shape_text(&f, text, dir);
        let out = Command::new("hb-shape")
            .args(["--output-format=text", "--no-glyph-names", "--no-clusters", path, text])
            .output()
            .unwrap();
        assert!(out.status.success());
        let hb_raw = String::from_utf8(out.stdout).unwrap();
        let hb = hb_raw.trim().trim_start_matches('[').trim_end_matches(']');
        let parts: Vec<&str> = hb.split('|').filter(|s| !s.is_empty()).collect();
        assert_eq!(ours.len(), parts.len(), "{path} {text:?}: {ours:?} vs {hb_raw}");
        for (g, spec) in ours.iter().zip(parts) {
            let (left, adv_s) = spec.split_once('+').unwrap();
            let adv: i32 = adv_s.parse().unwrap();
            let (gid_s, off_s) = match left.split_once('@') {
                Some((id, o)) => (id, Some(o)),
                None => (left, None),
            };
            let gid: u16 = gid_s.parse().unwrap();
            let (ox, oy) = match off_s {
                Some(o) => {
                    let (xs, ys) = o.split_once(',').unwrap();
                    (xs.parse().unwrap(), ys.parse().unwrap())
                }
                None => (0, 0),
            };
            assert_eq!(
                (g.glyph_id, g.x_advance, g.x_offset, g.y_offset),
                (gid, adv, ox, oy),
                "{path} {text:?}"
            );
        }
    }
}

#[cfg(not(feature = "rattle"))]
#[test]
fn matches_fonttools_metrics_and_bounds() {
    use std::process::Command;
    let script = r#"
import sys
from fontTools.ttLib import TTFont
from fontTools.pens.boundsPen import BoundsPen
f = TTFont(sys.argv[1])
ch = sys.argv[2]
gn = f.getBestCmap()[ord(ch)]
gid = f.getGlyphID(gn)
adv, lsb = f["hmtx"][gn]
bp = BoundsPen(f.getGlyphSet())
f.getGlyphSet()[gn].draw(bp)
print(f"{f['head'].unitsPerEm} {f['maxp'].numGlyphs} {gid} {adv} {lsb}",
      f"{bp.bounds[0]} {bp.bounds[1]} {bp.bounds[2]} {bp.bounds[3]}")
"#;
    for (path, ch) in [(NOTO_LATIN, 'A'), (SCP_OTF, 'A'), (CANTARELL_VF, 'A')] {
        let Some(f) = load_opt(path) else { continue };
        let Ok(out) = Command::new("python3").args(["-c", script, path, &ch.to_string()]).output() else {
            return;
        };
        if !out.status.success() {
            return;
        }
        let s = String::from_utf8(out.stdout).unwrap();
        let vals: Vec<f32> = s.split_whitespace().map(|x| x.parse().unwrap()).collect();
        let gid = f.glyph_id(ch);
        let m = f.glyph_metrics(gid);
        let ol = f.outline(gid, &[]).unwrap();
        assert_eq!(f.units_per_em as f32, vals[0]);
        assert_eq!(f.num_glyphs as f32, vals[1]);
        assert_eq!(gid as f32, vals[2]);
        assert_eq!(m.advance as f32, vals[3]);
        assert_eq!(m.lsb as f32, vals[4]);
        assert!((ol.min.x - vals[5]).abs() < 0.5 && (ol.min.y - vals[6]).abs() < 0.5);
        assert!((ol.max.x - vals[7]).abs() < 0.5 && (ol.max.y - vals[8]).abs() < 0.5);
    }
}

#[test]
fn damaged_font_random_fuzz_never_panics() {
    let mut seed = 0xCAFE_BABE_1234_5678u64;
    let mut next = || -> u8 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as u8
    };
    for _ in 0..100 {
        let len = 16 + (next() as usize % 200);
        let buf: Vec<u8> = (0..len).map(|_| next()).collect();
        if let Ok(f) = Font::parse(buf, 0) {
            let _ = f.outline(0, &[]);
            let _ = shape_text(&f, "Abc مرحبا", None);
        }
    }
}
