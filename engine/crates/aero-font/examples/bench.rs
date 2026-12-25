//! Benchmarks for `aero-font`: parsing, shaping Latin/Arabic, coverage raster, and MSDF.
use aero_font::*;
use std::time::Instant;

fn main() {
    let path = "/usr/share/fonts/google-noto-vf/NotoNaskhArabic[wght].ttf";
    let bytes = std::fs::read(path).expect("NotoNaskhArabic font missing");
    let t = Instant::now();
    let font = Font::parse(bytes, 0).unwrap();
    println!("parse NotoNaskhArabic: {:.2} ms", t.elapsed().as_secs_f64() * 1000.0);

    let t = Instant::now();
    for _ in 0..200 {
        let _ = shape_text(&font, "السلام عليكم ورحمة الله وبركاته", Some(1));
    }
    println!("shape Arabic x200: {:.2} ms", t.elapsed().as_secs_f64() * 1000.0);

    let gid = font.glyph_id('م');
    let ol = font.outline(gid, &[]).unwrap();
    let scale = 40.0 / font.units_per_em as f32;
    let t = Instant::now();
    for _ in 0..50 {
        let _ = rasterize_coverage(&ol, 48, 48, scale, 8.0, 12.0);
    }
    println!("coverage 48x48 x50: {:.2} ms", t.elapsed().as_secs_f64() * 1000.0);

    let t = Instant::now();
    let _ = generate_msdf(&ol, 48, 48, scale, 8.0, 12.0, 6.0);
    println!("msdf 48x48 x1: {:.2} ms", t.elapsed().as_secs_f64() * 1000.0);
}
