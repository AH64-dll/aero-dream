//! Tests for `aero-font`: BiDi, line breaking, TTF/OTF/CFF/CFF2/VF parsing, shaping, and MSDF.
use crate::*;
use aero_math::Vec2;

fn try_font(path: &str) -> Option<Font> {
    let bytes = std::fs::read(path).ok()?;
    Font::parse(bytes, 0).ok()
}

#[test]
fn bidi_mixed_arabic_and_latin() {
    let text: Vec<char> = "Hello مرحبا 123!".chars().collect();
    let res = resolve_bidi(&text, Some(0));
    assert_eq!(res.base_level, 0);
    let runs = visual_runs(&res);
    assert!(runs.iter().any(|r| r.is_rtl()));
    assert_eq!(bidi_mirror('('), ')');
    assert_eq!(bidi_mirror(')'), '(');
}

#[test]
fn linebreak_rules_and_wrap() {
    let br = line_breaks("Hi, world!\nGo");
    assert_eq!(br[2], BreakOpportunity::None); // comma attaches to Hi
    assert_eq!(br[3], BreakOpportunity::Allowed); // break after space
    assert_eq!(br[10], BreakOpportunity::Mandatory); // newline
    let adv = vec![10.0f32; 13];
    let lines = wrap_lines(&adv, &br, 55.0);
    assert!(lines.len() >= 2);
}

#[test]
fn msdf_preserves_sharp_square_corners() {
    let outline = Outline {
        cmds: vec![
            PathCmd::MoveTo(Vec2::new(10.0, 10.0)),
            PathCmd::LineTo(Vec2::new(50.0, 10.0)),
            PathCmd::LineTo(Vec2::new(50.0, 50.0)),
            PathCmd::LineTo(Vec2::new(10.0, 50.0)),
            PathCmd::Close,
        ],
        min: Vec2::new(10.0, 10.0),
        max: Vec2::new(50.0, 50.0),
    };
    let cov = rasterize_coverage(&outline, 64, 64, 1.0, 0.0, 0.0);
    // Center is inside (solid white), corner outside is black.
    assert_eq!(cov.pixels[32 * 64 + 32], 255);
    assert_eq!(cov.pixels[2 * 64 + 2], 0);

    let msdf = generate_msdf(&outline, 64, 64, 1.0, 0.0, 0.0, 8.0);
    let center = &msdf.pixels[(32 * 64 + 32) * 3..][..3];
    let outside = &msdf.pixels[(2 * 64 + 2) * 3..][..3];
    assert!(msdf_median([center[0], center[1], center[2]]) > 0.9);
    assert!(msdf_median([outside[0], outside[1], outside[2]]) < 0.1);
}

#[test]
fn system_fonts_ttf_otf_variable_and_arabic() {
    // 1. Static TTF Latin (Noto Sans or Liberation Sans).
    let latin_path = if std::path::Path::new("/usr/share/fonts/google-noto/NotoSans-Regular.ttf").exists() {
        "/usr/share/fonts/google-noto/NotoSans-Regular.ttf"
    } else {
        "/usr/share/fonts/liberation-sans-fonts/LiberationSans-Regular.ttf"
    };
    if let Some(font) = try_font(latin_path) {
        let g = font.glyph_id('A');
        assert!(g > 0);
        let ol = font.outline(g, &[]).unwrap();
        assert!(!ol.cmds.is_empty());
        let shaped = shape_text(&font, "AV fi office", Some(0));
        assert!(!shaped.is_empty());
        let cov = rasterize_coverage(&ol, 32, 32, 24.0 / font.units_per_em as f32, 4.0, 4.0);
        assert!(cov.pixels.iter().any(|&p| p > 200));
    }
    // 2. Static CFF OTF (Source Code Pro / Cantarell).
    if let Some(otf) = try_font("/usr/share/fonts/adobe-source-code-pro-fonts/SourceCodePro-Regular.otf") {
        let g = otf.glyph_id('g');
        assert!(g > 0);
        let ol = otf.outline(g, &[]).unwrap();
        assert!(!ol.cmds.is_empty());
    }
    // 3. Variable CFF2 OTF (Cantarell-VF).
    if let Some(vf) = try_font("/usr/share/fonts/abattis-cantarell-vf-fonts/Cantarell-VF.otf") {
        let g = vf.glyph_id('A');
        let c0 = vf.normalize_coords(&[(*b"wght", 100.0)]);
        let c1 = vf.normalize_coords(&[(*b"wght", 800.0)]);
        let o0 = vf.outline(g, &c0).unwrap();
        let o1 = vf.outline(g, &c1).unwrap();
        assert!(!o0.cmds.is_empty() && !o1.cmds.is_empty());
        assert_ne!(o0.cmds, o1.cmds, "variable CFF2 weight axis should alter outline");
    }
    // 4. Variable TTF Arabic (NotoNaskhArabic / NotoSansArabic) with joining & lam-alef ligature!
    if let Some(ar) = try_font("/usr/share/fonts/google-noto-vf/NotoNaskhArabic[wght].ttf") {
        assert!(!ar.axes().is_empty());
        let c0 = ar.normalize_coords(&[(*b"wght", 400.0)]);
        let c1 = ar.normalize_coords(&[(*b"wght", 700.0)]);
        let g_lam = ar.glyph_id('\u{0644}');
        assert!(g_lam > 0);
        let o0 = ar.outline(g_lam, &c0).unwrap();
        let o1 = ar.outline(g_lam, &c1).unwrap();
        assert!(!o0.cmds.is_empty() && o0.cmds != o1.cmds);
        // Verify exact shaping against HarfBuzz `hb-shape` on Arabic words and diacritics.
        let la = shape_text(&ar, "لا", Some(1));
        assert_eq!(
            la.iter().map(|g| (g.glyph_id, g.x_advance)).collect::<Vec<_>>(),
            vec![(10, 300), (71, 218)]
        );
        let hello = shape_text(&ar, "مرحبا", Some(1));
        assert_eq!(
            hello.iter().map(|g| (g.glyph_id, g.x_advance, g.x_offset, g.y_offset)).collect::<Vec<_>>(),
            vec![
                (9, 253, 0, 0),
                (320, 0, 90, -31),
                (16, 292, 0, 0),
                (25, 636, 0, 0),
                (29, 404, 0, 0),
                (77, 456, 0, 0),
            ]
        );
        let bism = shape_text(&ar, "بِسْمِ", Some(1));
        assert_eq!(
            bism.iter().map(|g| (g.glyph_id, g.x_advance, g.x_offset, g.y_offset)).collect::<Vec<_>>(),
            vec![
                (433, 0, 238, -62),
                (75, 528, 0, 0),
                (385, 0, 294, -222),
                (34, 663, 0, 0),
                (433, 0, 39, -201),
                (320, 0, 70, -31),
                (19, 275, 0, 0),
            ]
        );
    }
    // Also test a font with true 1-glyph Arabic lam-alef ligature (PakType / Droid Kufi).
    if let Some(dk) = try_font("/usr/share/fonts/google-droid-sans-fonts/DroidKufi-Regular.ttf") {
        let la = shape_text(&dk, "لا", Some(1));
        assert_eq!(la.len(), 1, "DroidKufi lam+alef should ligate to 1 glyph");
    }
}

#[test]
fn rejects_corrupt_fonts() {
    assert!(Font::parse(Vec::new(), 0).is_err());
    assert!(Font::parse(vec![0, 1, 0, 0, 0, 5], 0).is_err());
    assert!(Font::parse(b"ttcf\0\x01\0\0\0\0\0\x02".to_vec(), 9).is_err());
}
