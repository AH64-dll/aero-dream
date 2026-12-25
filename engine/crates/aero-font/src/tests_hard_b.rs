//! Extended font tests split from `tests_hard.rs`: damaged fonts, HarfBuzz & fontTools checks.
use crate::sfnt::Font;
use crate::shape::shape_text;

const NOTO_LATIN: &str = "/usr/share/fonts/google-noto/NotoSans-Regular.ttf";
const NOTO_ARABIC: &str = "/usr/share/fonts/google-noto-vf/NotoNaskhArabic[wght].ttf";
const NOTO_SANS_AR: &str = "/usr/share/fonts/google-noto-vf/NotoSansArabic[wght].ttf";
const SCP_OTF: &str = "/usr/share/fonts/adobe-source-code-pro-fonts/SourceCodePro-Regular.otf";
const CANTARELL_VF: &str = "/usr/share/fonts/abattis-cantarell-vf-fonts/Cantarell-VF.otf";

fn load_opt(path: &str) -> Option<Font> {
    Font::parse(std::fs::read(path).ok()?, 0).ok()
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
            let off = u32::from_be_bytes(
                [bytes[o + 8], bytes[o + 9], bytes[o + 10], bytes[o + 11]],
            ) as usize;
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
