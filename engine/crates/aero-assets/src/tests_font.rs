//! Tests for paged/evicting `DynamicSdfFont`, fallback chain, 5,000 glyphs < 1 ms stall, and specimen PNGs.
use crate::sdf_font::DynamicSdfFont;
use aero_codec::{encode_png_rgba8, RgbaImage};
use aero_font::{rasterize_coverage, Font};
use std::time::{Duration, Instant};

fn find_font(paths: &[&str]) -> Option<Font> {
    for &p in paths {
        if let Ok(bytes) = std::fs::read(p) {
            if let Ok(f) = Font::parse(bytes, 0) {
                return Some(f);
            }
        }
    }
    None
}

#[test]
fn dynamic_sdf_pages_grow_and_evict_with_fallback_chain() {
    let mut sdf = DynamicSdfFont::with_builtin_max_pages(128, 128, 32, 4); // 4x4 = 16 glyphs/page.
    assert!(sdf.page_count() >= 2, "ASCII should already grow beyond 1 tiny page");
    assert!(sdf.evictions() > 0, "ASCII (95 glyphs) should evict LRU pages at max_pages=4");
    assert_eq!(sdf.page_count(), 4);

    if let Some(ar) = find_font(&[
        "/usr/share/fonts/google-noto-vf/NotoNaskhArabic[wght].ttf",
        "/usr/share/fonts/google-droid-sans-fonts/DroidKufi-Regular.ttf",
    ]) {
        sdf.add_fallback(ar);
        let shaped = sdf.shape_text("Hello سلام Café", 24.0, None);
        sdf.flush_all(Duration::from_secs(5));
        assert!(shaped.len() >= 10);
        assert!(sdf.font_count() == 2);
    }
}

#[test]
fn rtl_mixed_subrun_order_and_space_stay_attached() {
    let (primary, fallbacks) = crate::font_lookup::load_font_chain(None);
    let mut sdf = DynamicSdfFont::new(primary, 512, 512, 48);
    for f in fallbacks {
        sdf.add_fallback(f);
    }
    if sdf.font_count() < 2 {
        return;
    }
    let text = "مرحبا بالعالم — نص عربي 60px";
    let _ = sdf.shape_text(text, 60.0, None);
    sdf.flush_all(Duration::from_secs(10));
    let shaped = sdf.shape_text(text, 60.0, None);
    // Visual order for RTL base direction: LTR "60px" sits on the left; Arabic "مرحبا" sits on the right.
    let latin_max_x = shaped
        .iter()
        .filter(|pg| pg.cluster >= text.find("60px").unwrap() as u32)
        .map(|pg| pg.x + pg.glyph.advance)
        .fold(f32::NEG_INFINITY, f32::max);
    let arabic_min_x = shaped
        .iter()
        .filter(|pg| (pg.cluster as usize) < text.find('—').unwrap())
        .map(|pg| pg.x)
        .fold(f32::INFINITY, f32::min);
    let dash_x = shaped
        .iter()
        .find(|pg| pg.cluster as usize == text.find('—').unwrap())
        .map(|pg| pg.x);
    let first_word_min_x = shaped
        .iter()
        .filter(|pg| (pg.cluster as usize) < text.find(' ').unwrap())
        .map(|pg| pg.x)
        .fold(f32::INFINITY, f32::min);
    // Verify "60px" < Arabic phrase left edge < em-dash < "مرحبا" (rightmost).
    assert!(latin_max_x <= arabic_min_x + 0.5, "latin_max={latin_max_x} arabic_min={arabic_min_x}");
    if let Some(dx) = dash_x {
        assert!(dx <= first_word_min_x + 0.5, "dash_x={dx} marhaba_min={first_word_min_x}");
    }
    // Check there is a real whitespace gap between "60px" and the rightmost Arabic word "عربي".
    let arabi_start = text.find("عربي").unwrap() as u32;
    let arabi_min_x = shaped
        .iter()
        .filter(|pg| pg.cluster >= arabi_start && (pg.cluster as usize) < text.find("60px").unwrap())
        .map(|pg| pg.x)
        .fold(f32::INFINITY, f32::min);
    assert!(
        arabi_min_x - latin_max_x >= 5.0,
        "RTL/LTR seam gap too tight: arabi_min_x={arabi_min_x}, latin_max_x={latin_max_x}"
    );
}

#[test]
#[ignore]
fn dynamic_sdf_5000_glyphs_under_1ms_frame_stall() {
    let mut sdf = DynamicSdfFont::with_builtin(512, 512, 24);
    sdf.set_max_pages(8);
    if let Some(ar) = find_font(&[
        "/usr/share/fonts/google-noto-vf/NotoNaskhArabic[wght].ttf",
        "/usr/share/fonts/google-droid-sans-fonts/DroidKufi-Regular.ttf",
    ]) {
        sdf.add_fallback(ar);
    }
    if let Some(cjk) = find_font(&[
        "/usr/share/fonts/google-noto-sans-cjk-vf-fonts/NotoSansCJK-VF.ttc",
        "/usr/share/fonts/google-droid-sans-fonts/DroidSansFallbackFull.ttf",
    ]) {
        sdf.add_fallback(cjk);
    }

    // Collect up to 5,000 distinct codepoints across Latin, Arabic, and CJK.
    let mut chars: Vec<char> = Vec::with_capacity(5000);
    for cp in (0x21u32..=0x7E)
        .chain(0xA1..=0xFF)
        .chain(0x0621..=0x064A)
        .chain(0x4E00..=0x9FFF)
    {
        if chars.len() >= 5000 {
            break;
        }
        if let Some(ch) = char::from_u32(cp) {
            chars.push(ch);
        }
    }

    let mut max_frame_us = 0u128;
    let mut max_shape_us = 0u128;
    let mut max_poll_us = 0u128;
    let mut cursor = 0usize;
    let mut frames = 0usize;
    let t0 = Instant::now();
    while cursor < chars.len() || sdf.pending_count() > 0 {
        sdf.begin_frame();
        let tf = Instant::now();
        if cursor < chars.len() {
            let end = (cursor + 25).min(chars.len());
            let s: String = chars[cursor..end].iter().collect();
            let _ = sdf.shape_text(&s, 20.0, None);
            cursor = end;
        }
        let shape_us = tf.elapsed().as_micros();
        let tp = Instant::now();
        let _ = sdf.poll_uploads(250);
        let poll_us = tp.elapsed().as_micros();
        let us = tf.elapsed().as_micros();
        max_shape_us = max_shape_us.max(shape_us);
        max_poll_us = max_poll_us.max(poll_us);
        if us > max_frame_us {
            max_frame_us = us;
        }
        frames += 1;
        if sdf.pending_count() > 0 && cursor >= chars.len() {
            std::thread::sleep(Duration::from_millis(1));
        }
        if frames > 50_000 {
            break;
        }
    }
    println!(
        "5000 glyphs: {frames} frames, total={:.1} ms, max_frame={max_frame_us} us (shape={max_shape_us} us, poll={max_poll_us} us), pages={}, evictions={}, uploaded={}, cached={}",
        t0.elapsed().as_secs_f64() * 1000.0,
        sdf.page_count(),
        sdf.evictions(),
        sdf.total_uploaded(),
        sdf.cached_count(),
    );
    assert!(max_frame_us < 1000, "frame stall {max_frame_us} us exceeded 1000 us!");
}

fn draw_line(font: &Font, img: &mut RgbaImage, text: &str, px: f32, x0: f32, baseline_y: f32, rgb: [u8; 3]) {
    let scale = px / font.units_per_em as f32;
    let mut pen_x = x0;
    let mut prev_gid = 0u16;
    for ch in text.chars() {
        let gid = font.glyph_id(ch);
        if prev_gid != 0 {
            pen_x += font.kern_pair(prev_gid, gid) as f32 * scale;
        }
        let m = font.glyph_metrics(gid);
        if ch != ' ' {
            if let Ok(ol) = font.outline(gid, &[]) {
                if !ol.cmds.is_empty() && ol.max.x > ol.min.x {
                    let gx0 = (ol.min.x * scale).floor();
                    let gy0 = (ol.min.y * scale).floor();
                    let gx1 = (ol.max.x * scale).ceil();
                    let gy1 = (ol.max.y * scale).ceil();
                    let bw = (gx1 - gx0).max(1.0) as u32;
                    let bh = (gy1 - gy0).max(1.0) as u32;
                    let ox = -gx0;
                    let oy = -gy0;
                    let cov = rasterize_coverage(&ol, bw, bh, scale, ox, oy);
                    let dst_x = (pen_x + gx0).round() as i32;
                    let dst_y = (baseline_y - gy1).round() as i32;
                    for py in 0..bh as i32 {
                        for px_i in 0..bw as i32 {
                            let sx = dst_x + px_i;
                            let sy = dst_y + py;
                            if sx < 0 || sy < 0 || sx >= img.width as i32 || sy >= img.height as i32 {
                                continue;
                            }
                            // Rasterizer already outputs Y-down rows matching PNG layout.
                            let a = cov.pixels[(py * bw as i32 + px_i) as usize] as f32 / 255.0;
                            if a <= 0.0 {
                                continue;
                            }
                            let o = ((sy as u32 * img.width + sx as u32) * 4) as usize;
                            for c in 0..3 {
                                let bg = img.pixels[o + c] as f32;
                                img.pixels[o + c] = (bg * (1.0 - a) + rgb[c] as f32 * a).round() as u8;
                            }
                        }
                    }
                }
            }
        }
        pen_x += m.advance as f32 * scale;
        prev_gid = gid;
    }
}

#[test]
#[ignore]
fn render_builtin_font_specimens() {
    let out_dir = std::env::var("AERO_FONT_PREVIEW_DIR").unwrap_or_else(|_| ".".into());
    let font = Font::builtin();
    let white = [242, 244, 248];
    let accent = [120, 200, 255];

    let mut large = RgbaImage { width: 1200, height: 640, pixels: [18u8, 22, 30, 255].repeat(1200 * 640) };
    draw_line(&font, &mut large, "AERO ENGINE", 112.0, 48.0, 140.0, white);
    draw_line(&font, &mut large, "ABCDEFGHIJKLM", 58.0, 48.0, 232.0, white);
    draw_line(&font, &mut large, "NOPQRSTUVWXYZ", 58.0, 48.0, 304.0, white);
    draw_line(&font, &mut large, "abcdefghijklmnopqrstuvwxyz", 56.0, 48.0, 384.0, accent);
    draw_line(&font, &mut large, "0123456789  !?.,:;()[]{}@#%&*", 50.0, 48.0, 468.0, white);
    draw_line(&font, &mut large, "Café naïve über Ångström Façade", 50.0, 48.0, 548.0, white);
    draw_line(&font, &mut large, "AV AW AY LT TO VA WA YA  ©®°±½×÷ß", 42.0, 48.0, 610.0, accent);
    std::fs::write(format!("{out_dir}/aero_sans_large.png"), encode_png_rgba8(&large).unwrap()).unwrap();

    let mut small = RgbaImage { width: 960, height: 320, pixels: [246u8, 247, 250, 255].repeat(960 * 320) };
    let ink = [20, 24, 34];
    let mut y = 40.0;
    for px in [12.0f32, 14.0, 16.0, 20.0, 26.0, 34.0] {
        let line = format!("{px:.0}px  The quick brown fox jumps over the lazy dog 0123456789  Café");
        draw_line(&font, &mut small, &line, px, 24.0, y, ink);
        y += px * 1.7 + 12.0;
    }
    std::fs::write(format!("{out_dir}/aero_sans_small.png"), encode_png_rgba8(&small).unwrap()).unwrap();
}

/// A letter on its page: left, top, right and bottom in pixels.
fn square(glyph: &aero_draw::sdf_font::SdfGlyph, page: (u32, u32, &[u8])) -> [usize; 4] {
    let [w, h] = [page.0 as f32, page.1 as f32];
    [glyph.uv[0] * w, glyph.uv[1] * h, glyph.uv[2] * w, glyph.uv[3] * h].map(|v| v.round() as usize)
}

#[test]
fn letters_are_only_as_large_as_their_ink() {
    let mut sdf = DynamicSdfFont::with_builtin(512, 512, 48);
    let shaped = sdf.shape_text("l-M", 1.0, None);
    for letter in &shaped {
        let (w, h, pixels) = sdf.page_r8(letter.page as usize).unwrap();
        let [left, top, right, bottom] = square(&letter.glyph, (w, h, pixels));
        let (x, y) = (left / 48 * 48, top / 48 * 48);
        let is_in = |px: usize, py: usize| (left..right).contains(&px) && (top..bottom).contains(&py);
        for (px, py) in (y..y + 48).flat_map(|py| (x..x + 48).map(move |px| (px, py))) {
            assert!(is_in(px, py) || pixels[py * w as usize + px] < 8, "a piece of its outline is cut off at {px} {py}");
        }
        // Pixels are as wide as high, or letters would be stretched.
        let (a, b) = (letter.glyph.w / (right - left) as f32, letter.glyph.h / (bottom - top) as f32);
        assert!((a / b - 1.0).abs() < 0.01, "{a} {b}");
    }
    let of = |n: usize| square(&shaped[n].glyph, sdf.page_r8(0).unwrap());
    let ([left, _, right, _], [_, top, _, bottom]) = (of(0), of(1));
    assert!(right - left < 24, "an l is thin: {left} {right}");
    assert!(bottom - top < 24, "a dash is low: {top} {bottom}");
}

#[test]
fn a_named_font_comes_first_and_stands_in_for_no_other() {
    let mut sdf = DynamicSdfFont::with_builtin(512, 512, 48);
    let number = sdf.add_named(Font::builtin()).unwrap();
    let page_of = |sdf: &mut DynamicSdfFont, text: &str, first| {
        let _ = sdf.shape_text_in(text, 1.0, None, first);
        sdf.flush_all(Duration::from_secs(5));
        sdf.cached_count()
    };
    let before = page_of(&mut sdf, "AB", None);
    assert_eq!(page_of(&mut sdf, "AB", Some(number)), before + 2, "its own two letters were made");
    let fallback = sdf.font_count();
    assert_eq!(page_of(&mut sdf, "AB", Some(fallback)), before + 2, "a number that nobody has is the usual font");
    // Nobody has this letter. It is a box of the usual font then, not of the named one.
    let missing = sdf.shape_text("\u{10FFFD}", 1.0, None);
    assert_eq!(missing.len(), 1);
    sdf.flush_all(Duration::from_secs(5));
    assert!(sdf.cached_count() <= before + 3);
}
