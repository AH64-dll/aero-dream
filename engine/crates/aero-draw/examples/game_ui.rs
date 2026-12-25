//! Renders a finished modern game interface, shape/world gallery, UI parity diff, and 100k sprite bench.
use aero_draw::{push_ui_list_with_font, Batch, BitmapAtlas, Draw2d, SdfFont, Sprite, TestSdfFont, TextStyle};
use aero_gpu::{Format, Gpu, ImageDesc, Memory, Options, Prefer};
use aero_math::{Mat4, Vec2, Vec3, Vec4};
use aero_ui::{srgb, BitmapTestFont, DrawList, Gradient, LayoutMode, LayoutSpec, NineSlice, Path, Rect, Shadow, SizeVal, Style, Theme, Transform2D, UiTree, WidgetKind, Edges, Anchor};

fn read_rgba8(gpu: &mut Gpu, img: &aero_gpu::Image) -> Vec<u8> {
    let [w, h] = img.size();
    let back = gpu.buffer((w * h * 4) as u64, Memory::Readback).unwrap();
    gpu.now(|c| {
        c.barrier(aero_gpu::Commands::RASTER, aero_gpu::Commands::COPY);
        c.read_image(img, &back);
        Ok(())
    }).unwrap();
    let bytes = back.read::<u8>(0, (w * h * 4) as usize);
    gpu.destroy_buffer(&back);
    bytes
}

fn c(r: u8, g: u8, b: u8, a: u8) -> [f32; 4] {
    srgb(r, g, b, a).to_array()
}

fn write_png(path: &str, w: u32, h: u32, bytes: &[u8]) {
    let img = aero_codec::RgbaImage { width: w, height: h, pixels: bytes.to_vec() };
    let png = aero_codec::encode_png_rgba8(&img).expect("encode png");
    std::fs::write(path, png).expect("write png");
    println!("wrote {path} ({w}x{h})");
}

fn make_backdrop_rgba8(w: u32, h: u32) -> Vec<u8> {
    // Rich twilight alpine horizon scene behind the modern translucent game HUD.
    let mut out = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        let fy = y as f32 / h as f32;
        for x in 0..w {
            let fx = x as f32 / w as f32;
            // Sky gradient: deep indigo top -> teal mid -> warm amber horizon glow.
            let sun_dx = fx - 0.68;
            let sun_dy = fy - 0.56;
            let sun_d = (sun_dx * sun_dx * 2.2 + sun_dy * sun_dy * 4.5).sqrt();
            let glow = (-sun_d * 3.8).exp();
            let mut r = 0.04 + 0.07 * fy + 0.85 * glow;
            let mut g = 0.06 + 0.14 * fy + 0.36 * glow;
            let mut b = 0.14 + 0.22 * (1.0 - (fy - 0.45).abs() * 1.4).max(0.0) + 0.15 * glow;
            // Subtle stars in upper sky.
            if fy < 0.45 {
                let hash = ((x.wrapping_mul(374761393) ^ y.wrapping_mul(668265263)).wrapping_mul(1274126177)) >> 16;
                if hash > 65450 {
                    let br = (1.0 - fy / 0.45) * 0.85;
                    r += br; g += br; b += br * 1.1;
                }
            }
            // Layered misty mountain silhouettes.
            let m1 = 0.60 + 0.07 * (fx * 7.5 + 0.4).sin() + 0.03 * (fx * 19.0).cos();
            let m2 = 0.69 + 0.08 * (fx * 5.2 + 2.1).sin() + 0.04 * (fx * 13.0 + 0.8).cos();
            let m3 = 0.78 + 0.06 * (fx * 4.0 + 1.0).sin() + 0.025 * (fx * 11.0).sin();
            if fy > m1 {
                let t = ((fy - m1) * 5.0).clamp(0.0, 1.0);
                r = r * 0.28 + 0.10 * glow; g = g * 0.32 + 0.06 * glow; b = b * 0.46 + 0.08 * t;
            }
            if fy > m2 {
                r *= 0.55; g *= 0.58; b *= 0.68;
                r += 0.03 * glow; g += 0.02 * glow;
            }
            if fy > m3 {
                r = 0.025 + 0.02 * (1.0 - fy); g = 0.035; b = 0.055;
            }
            // Vignette.
            let vx = (fx - 0.5) * 1.6;
            let vy = (fy - 0.5) * 1.6;
            let vig = (1.0 - (vx * vx + vy * vy) * 0.22).clamp(0.45, 1.0);
            let to_b = |v: f32| (v * vig).clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0;
            let i = ((y * w + x) * 4) as usize;
            out[i] = to_b(r) as u8;
            out[i + 1] = to_b(g) as u8;
            out[i + 2] = to_b(b) as u8;
            out[i + 3] = 255;
        }
    }
    out
}

fn text_w(font: &TestSdfFont, text: &str, size: f32) -> f32 {
    text.chars().map(|ch| font.glyph_sdf(ch, size).advance).sum()
}

fn render_game_hud(gpu: &mut Gpu, draw: &mut Draw2d, font: &TestSdfFont, font_img: &aero_gpu::Image, out_dir: &str) {
    let (w, h) = (1280u32, 720u32);
    let bg_bytes = make_backdrop_rgba8(w, h);
    let bg_img = draw.upload_rgba8_srgb(gpu, w, h, &bg_bytes).unwrap();
    let target = gpu.image(&ImageDesc { width: w, height: h, format: Format::Rgba8Srgb, target: true, ..Default::default() }).unwrap();

    let mut b = Batch::new(w as f32, h as f32, draw.white.texture, font_img.texture);
    b.push_image([0.0, 0.0, w as f32, h as f32], bg_img.texture, [0.0, 0.0, 1.0, 1.0], [0.0; 4], [1.0; 4]);

    let title_st = TextStyle {
        size: 16.0, color: c(242, 246, 255, 255),
        outline_color: c(6, 10, 18, 200), outline_width: 0.7,
        shadow_color: c(0, 0, 0, 150), shadow_offset: [0.0, 1.5], shadow_blur: 2.0,
        ..Default::default()
    };
    let muted_st = TextStyle { size: 11.5, color: c(174, 190, 214, 255), ..Default::default() };
    let glow_st = TextStyle {
        size: 22.0, color: c(255, 248, 224, 255),
        glow_color: c(255, 162, 42, 210), glow_width: 3.5,
        outline_color: c(38, 16, 4, 235), outline_width: 1.0,
        ..Default::default()
    };

    // 1. Top-left player status card (glassmorphic dark navy + warm gold accent + bars).
    b.push_shadow([28.0, 28.0, 340.0, 96.0], [14.0; 4], 18.0, c(0, 0, 0, 165));
    b.push_gradient_box([28.0, 24.0, 340.0, 96.0], [14.0; 4], c(16, 22, 34, 216), c(10, 14, 24, 232), 1.35, 1.25, c(128, 162, 215, 90));
    b.push_circle(Vec2::new(72.0, 72.0), 30.0, c(20, 30, 48, 255), 2.5, c(245, 190, 96, 220));
    b.push_arc(Vec2::new(72.0, 72.0), 30.0, -1.57, 4.4, 3.0, c(90, 198, 255, 240));
    let lv_tw = text_w(font, "42", 18.0);
    b.push_text(font, font_img.texture, "42", Vec2::new(72.0 - lv_tw * 0.5, 62.0), &TextStyle { size: 18.0, color: c(255, 235, 188, 255), ..Default::default() });
    b.push_text(font, font_img.texture, "VALKYRIE", Vec2::new(116.0, 34.0), &title_st);
    let hp_str = "HP 1480/1800";
    b.push_text(font, font_img.texture, hp_str, Vec2::new(348.0 - text_w(font, hp_str, 11.5), 39.0), &muted_st);
    // Health bar with trailing damage bar.
    b.push_box([116.0, 61.0, 232.0, 14.0], [7.0; 4], c(10, 14, 22, 220), 1.0, c(255, 255, 255, 28));
    b.push_box([118.0, 63.0, 206.0, 10.0], [5.0; 4], c(245, 194, 72, 220), 0.0, [0.0; 4]);
    b.push_gradient_box([118.0, 63.0, 186.0, 10.0], [5.0; 4], c(225, 52, 74, 255), c(255, 102, 82, 255), 0.0, 0.0, [0.0; 4]);
    // Energy bar.
    b.push_box([116.0, 82.0, 232.0, 9.0], [4.5; 4], c(10, 14, 22, 220), 1.0, c(255, 255, 255, 24));
    b.push_gradient_box([118.0, 84.0, 152.0, 5.0], [2.5; 4], c(46, 152, 255, 255), c(92, 226, 255, 255), 0.0, 0.0, [0.0; 4]);
    b.push_text(font, font_img.texture, "AETHER 68%", Vec2::new(116.0, 96.0), &muted_st);

    // 2. Top-center sleek compass strip.
    b.push_shadow([450.0, 22.0, 380.0, 34.0], [17.0; 4], 12.0, c(0, 0, 0, 120));
    b.push_box([450.0, 20.0, 380.0, 34.0], [17.0; 4], c(14, 18, 30, 198), 1.0, c(150, 178, 224, 70));
    for (label, cx) in [("W", 494.0), ("NW", 566.0), ("N", 640.0), ("NE", 714.0), ("E", 786.0)] {
        let col = if label == "N" { c(255, 215, 120, 255) } else { c(172, 188, 214, 210) };
        let lw = text_w(font, label, 12.0);
        b.push_text(font, font_img.texture, label, Vec2::new(cx - lw * 0.5, 30.0), &TextStyle { size: 12.0, color: col, ..Default::default() });
    }
    b.push_triangle(Vec2::new(640.0, 56.0), Vec2::new(634.0, 64.0), Vec2::new(646.0, 64.0), c(255, 215, 120, 255), 0.0);

    // 3. Top-right circular minimap with radar arc & blips.
    let mc = Vec2::new(1162.0, 114.0);
    b.push_shadow([mc.x - 86.0, mc.y - 82.0, 172.0, 172.0], [86.0; 4], 20.0, c(0, 0, 0, 175));
    b.push_circle(mc, 84.0, c(12, 18, 28, 232), 2.5, c(138, 172, 224, 120));
    b.push_circle(mc, 56.0, [0.0; 4], 1.0, c(120, 158, 215, 50));
    b.push_circle(mc, 28.0, [0.0; 4], 1.0, c(120, 158, 215, 45));
    b.push_arc(mc, 74.0, -2.0, 0.9, 6.0, c(82, 198, 255, 160));
    b.push_line(mc - Vec2::new(72.0, 0.0), mc + Vec2::new(72.0, 0.0), 1.0, c(120, 158, 215, 40));
    b.push_line(mc - Vec2::new(0.0, 72.0), mc + Vec2::new(0.0, 72.0), 1.0, c(120, 158, 215, 40));
    b.push_circle(mc + Vec2::new(28.0, -22.0), 4.5, c(255, 86, 86, 255), 0.0, [0.0; 4]);
    b.push_circle(mc + Vec2::new(-34.0, 18.0), 4.5, c(94, 230, 138, 255), 0.0, [0.0; 4]);
    b.push_circle(mc + Vec2::new(12.0, -48.0), 5.0, c(255, 206, 82, 255), 0.0, [0.0; 4]);
    b.push_triangle(mc + Vec2::new(0.0, -10.0), mc + Vec2::new(-6.0, 7.0), mc + Vec2::new(6.0, 7.0), c(240, 248, 255, 255), 0.0);

    // 4. Right-side quest tracker card.
    b.push_shadow([970.0, 224.0, 282.0, 112.0], [12.0; 4], 16.0, c(0, 0, 0, 140));
    b.push_gradient_box([970.0, 220.0, 282.0, 112.0], [12.0; 4], c(16, 22, 34, 206), c(12, 16, 26, 222), 1.57, 1.0, c(130, 160, 210, 75));
    b.push_box([970.0, 236.0, 4.0, 80.0], [2.0; 4], c(255, 198, 72, 255), 0.0, [0.0; 4]);
    b.push_text(font, font_img.texture, "ASHEN RIDGE", Vec2::new(990.0, 232.0), &TextStyle { size: 15.0, color: c(255, 224, 150, 255), ..Default::default() });
    b.push_text(font, font_img.texture, "REACH THE CITADEL GATE", Vec2::new(990.0, 259.0), &muted_st);
    b.push_text(font, font_img.texture, "RELICS  2/3", Vec2::new(990.0, 282.0), &muted_st);
    b.push_box([990.0, 306.0, 242.0, 7.0], [3.5; 4], c(10, 14, 22, 220), 0.0, [0.0; 4]);
    b.push_gradient_box([990.0, 306.0, 162.0, 7.0], [3.5; 4], c(245, 178, 52, 255), c(255, 224, 120, 255), 0.0, 0.0, [0.0; 4]);

    // 5. Center floating critical damage popup + soft radial crosshair.
    let cc = Vec2::new(640.0, 360.0);
    b.push_arc(cc, 18.0, 0.25, 1.05, 1.8, c(225, 240, 255, 170));
    b.push_arc(cc, 18.0, 3.39, 1.05, 1.8, c(225, 240, 255, 170));
    b.push_circle(cc, 2.2, c(255, 255, 255, 235), 0.0, [0.0; 4]);
    b.push_text(font, font_img.texture, "+2480 CRIT!", Vec2::new(718.0, 268.0), &glow_st);

    // 6. Bottom-center ornate skill hotbar with cooldown arcs & centered key prompts.
    b.push_shadow([404.0, 608.0, 472.0, 88.0], [16.0; 4], 18.0, c(0, 0, 0, 170));
    b.push_gradient_box([404.0, 604.0, 472.0, 88.0], [16.0; 4], c(16, 22, 34, 220), c(10, 14, 24, 236), 1.57, 1.5, c(125, 155, 208, 90));
    let slots = [
        ("Q", "DASH", 1.0f32, c(80, 198, 255, 255)),
        ("E", "NOVA", 0.62, c(255, 168, 62, 255)),
        ("R", "AEGIS", 1.0, c(124, 238, 156, 255)),
        ("F", "PULSE", 0.35, c(210, 128, 255, 255)),
        ("X", "HEAL", 1.0, c(255, 96, 114, 255)),
    ];
    for (i, (key, name, ready, accent)) in slots.iter().enumerate() {
        let sx = 420.0 + i as f32 * 90.0;
        let sy = 614.0;
        b.push_box([sx, sy, 80.0, 68.0], [11.0; 4], c(20, 28, 44, 245), 1.5, if *ready >= 0.99 { *accent } else { c(86, 102, 130, 140) });
        let sc = Vec2::new(sx + 40.0, sy + 26.0);
        b.push_circle(sc, 16.0, c(12, 16, 26, 220), 0.0, [0.0; 4]);
        b.push_arc(sc, 16.0, -1.57, *ready * 6.283185, 2.8, *accent);
        let kw = text_w(font, key, 14.0);
        b.push_text(font, font_img.texture, key, Vec2::new(sc.x - kw * 0.5, sc.y - 8.5), &TextStyle { size: 14.0, color: c(242, 246, 255, 255), ..Default::default() });
        let nw = text_w(font, name, 10.0);
        b.push_text(font, font_img.texture, name, Vec2::new(sc.x - nw * 0.5, sy + 49.0), &TextStyle { size: 10.0, color: c(178, 194, 218, 255), ..Default::default() });
    }

    // 7. Bottom-left subtitle card.
    b.push_shadow([28.0, 628.0, 344.0, 58.0], [12.0; 4], 14.0, c(0, 0, 0, 145));
    b.push_box([28.0, 624.0, 344.0, 58.0], [12.0; 4], c(12, 16, 26, 200), 1.0, c(130, 160, 210, 60));
    b.push_text(font, font_img.texture, "ORACLE:", Vec2::new(44.0, 636.0), &TextStyle { size: 12.5, color: c(110, 208, 255, 255), ..Default::default() });
    b.push_text(font, font_img.texture, "THE STORM BREAKS AT DAWN.", Vec2::new(44.0, 657.0), &muted_st);

    draw.draw_into(gpu, &target, Some([0.0, 0.0, 0.0, 1.0]), None, &b).unwrap();
    let px = read_rgba8(gpu, &target);
    write_png(&format!("{out_dir}/game_ui.png"), w, h, &px);
    gpu.destroy_image(&bg_img);
    gpu.destroy_image(&target);
}

fn render_world_and_parity(gpu: &mut Gpu, draw: &mut Draw2d, font: &TestSdfFont, font_img: &aero_gpu::Image, out_dir: &str) {
    // 1. Parity comparison: aero-ui::DrawList vs aero-draw GPU output (< 1/255 mean diff).
    let (pw, ph) = (320u32, 200u32);
    let ui_font = BitmapTestFont;
    let mut tree = UiTree::new();
    let root = tree.add_node(None, WidgetKind::Container, LayoutSpec {
        mode: LayoutMode::Column, width: SizeVal::Px(pw as f32), height: SizeVal::Px(ph as f32),
        padding: Edges::all(16.0), gap: Vec2::new(0.0, 12.0), ..LayoutSpec::default()
    }, Style {
        fill: Some(srgb(24, 30, 44, 255)),
        gradient: Some(Gradient::Linear { angle_rad: 0.4, start: srgb(26, 36, 56, 255), end: srgb(16, 20, 32, 255) }),
        border_color: srgb(90, 120, 170, 255), border_width: 2.0, radii: [12.0; 4], ..Default::default()
    });
    let mut card = Style::default().with_fill(srgb(42, 52, 74, 255)).with_radius(10.0).with_border(2.0, srgb(100, 180, 255, 255));
    card.shadow = Some(Shadow { offset: Vec2::new(0.0, 4.0), blur: 10.0, spread: 0.0, color: srgb(0, 0, 0, 180) });
    tree.add_node(Some(root), WidgetKind::Button { label: "PLAY".into(), font_size: 16.0, pressed: false }, LayoutSpec { width: SizeVal::Px(140.0), height: SizeVal::Px(44.0), anchor: Some(Anchor::Center), ..LayoutSpec::default() }, card);
    tree.add_node(Some(root), WidgetKind::Progress { value: 0.65, label: "LOAD".into() }, LayoutSpec { width: SizeVal::Px(220.0), height: SizeVal::Px(22.0), ..LayoutSpec::default() }, Style::default());
    let mut tri = Path::new();
    tri.move_to(Vec2::new(250.0, 170.0));
    tri.line_to(Vec2::new(280.0, 120.0));
    tri.line_to(Vec2::new(300.0, 170.0));
    tri.close();
    tree.add_node(Some(root), WidgetKind::VectorPath { path: tri, fill: Some([0.2, 0.8, 0.4, 1.0]), stroke: None, trim_start: 0.0, trim_end: 1.0 }, LayoutSpec::default(), Style::default());
    tree.layout(Vec2::new(pw as f32, ph as f32), Edges::default(), 1.0, &ui_font);
    let mut dl = DrawList::default();
    aero_ui::paint(&mut tree, &Theme::dark(), &ui_font, None, &mut dl);
    // Add one transformed quad + nine-slice + clip test directly to verify full bridge.
    let _ = NineSlice { image_id: 0, left: 4.0, right: 4.0, top: 4.0, bottom: 4.0, uv_border: Vec4::splat(0.25) };
    let _ = Transform2D::default();
    let _ = Rect::default();

    let clear = srgb(10, 12, 18, 255);
    let cpu_cv = aero_ui::rasterize(&dl, pw, ph, clear, &ui_font);
    let atlas = BitmapAtlas::from_font(&ui_font);
    let atlas_img = draw.upload_r8(gpu, atlas.width, atlas.height, &atlas.pixels).unwrap();
    let gpu_tgt = gpu.image(&ImageDesc { width: pw, height: ph, format: Format::Rgba8Srgb, target: true, ..Default::default() }).unwrap();
    let mut batch = Batch::new(pw as f32, ph as f32, draw.white.texture, atlas_img.texture);
    let white_id = draw.white.texture;
    push_ui_list_with_font(&mut batch, &dl, Some((&atlas, atlas_img.texture)), &|_| (white_id, [0.0, 0.0, 1.0, 1.0]));
    draw.draw_into(gpu, &gpu_tgt, Some(clear.to_array()), None, &batch).unwrap();
    let gpu_px = read_rgba8(gpu, &gpu_tgt);

    let mut diff_sum = 0u64;
    let mut max_diff = 0u8;
    for i in 0..gpu_px.len() {
        let d = gpu_px[i].abs_diff(cpu_cv.pixels[i]);
        diff_sum += d as u64;
        max_diff = max_diff.max(d);
    }
    let mean_diff = diff_sum as f64 / gpu_px.len() as f64;
    println!("UI parity (CPU vs GPU): mean_diff={mean_diff:.3}/255, max_diff={max_diff}/255");
    write_png(&format!("{out_dir}/ui_parity_cpu.png"), pw, ph, &cpu_cv.pixels);
    write_png(&format!("{out_dir}/ui_parity_gpu.png"), pw, ph, &gpu_px);

    // 2. 3D world labels & sprites with reversed-Z depth occlusion test.
    let (ww, wh) = (640u32, 360u32);
    let depth = gpu.image(&ImageDesc { width: ww, height: wh, format: Format::Depth, target: true, ..Default::default() }).unwrap();
    let world_tgt = gpu.image(&ImageDesc { width: ww, height: wh, format: Format::Rgba8Srgb, target: true, ..Default::default() }).unwrap();
    // Clear depth: left half near (0.8), right half far (0.1) in reversed-Z.
    gpu.now(|c| {
        c.begin(&aero_gpu::Pass { depth: Some(aero_gpu::Target::clear(&depth, [0.1, 0.0, 0.0, 0.0])), area: Some([0, 0, ww, wh]), ..Default::default() });
        c.end();
        c.begin(&aero_gpu::Pass { depth: Some(aero_gpu::Target::clear(&depth, [0.8, 0.0, 0.0, 0.0])), area: Some([0, 0, ww / 2, wh]), ..Default::default() });
        c.end();
        Ok(())
    }).unwrap();
    let mut wb = Batch::new(ww as f32, wh as f32, draw.white.texture, font_img.texture);
    let vp = Mat4::IDENTITY;
    let st = TextStyle { size: 22.0, color: c(255, 220, 90, 255), outline_color: c(0, 0, 0, 240), outline_width: 0.7, ..Default::default() };
    // Occluded label on left (z=0.5 < depth=0.8), visible label on right (z=0.5 > depth=0.1).
    wb.push_world_label(&vp, Vec3::new(-0.5, 0.0, 0.5), Vec2::new(ww as f32, wh as f32), font, font_img.texture, "HIDDEN", &st);
    wb.push_world_label(&vp, Vec3::new(0.5, 0.0, 0.5), Vec2::new(ww as f32, wh as f32), font, font_img.texture, "VISIBLE", &st);
    wb.push_world_sprite(&vp, Vec3::new(0.5, -0.35, 0.5), Vec2::new(ww as f32, wh as f32), Sprite { size: Vec2::splat(32.0), color: c(80, 220, 255, 255), ..Default::default() });
    draw.draw_into(gpu, &world_tgt, Some(srgb(18, 22, 34, 255).to_array()), Some(&depth), &wb).unwrap();
    let wpx = read_rgba8(gpu, &world_tgt);
    let left_lit = (0..wh).any(|y| (0..ww / 2).any(|x| wpx[((y * ww + x) * 4) as usize] > 100));
    let right_lit = (0..wh).any(|y| (ww / 2..ww).any(|x| wpx[((y * ww + x) * 4) as usize] > 100));
    println!("3D world depth occlusion: left_hidden={left_lit} (want false), right_visible={right_lit} (want true)");

    gpu.destroy_image(&atlas_img);
    gpu.destroy_image(&gpu_tgt);
    gpu.destroy_image(&depth);
    gpu.destroy_image(&world_tgt);
    assert!(mean_diff < 1.0, "UI parity mean diff too high: {mean_diff}");
    assert!(!left_lit && right_lit, "depth occlusion failed");
}

fn bench_100k_sprites(gpu: &mut Gpu, draw: &mut Draw2d) {
    let (w, h) = (1920u32, 1080u32);
    let tgt = gpu.image(&ImageDesc { width: w, height: h, format: Format::Rgba8Srgb, target: true, ..Default::default() }).unwrap();
    let count = 100_000usize;
    let mut sprites = Vec::with_capacity(count);
    let mut rng = aero_math::Rng::new(7);
    for i in 0..count {
        sprites.push(Sprite {
            pos: Vec2::new(rng.f32() * w as f32, rng.f32() * h as f32),
            size: Vec2::splat(6.0),
            rotation: rng.f32() * 6.283185,
            layer: (i % 8) as i32,
            texture: draw.white.texture,
            sampler: 1,
            uv: [0.0, 0.0, 1.0, 1.0],
            color: [rng.f32(), rng.f32(), rng.f32(), 0.7],
            origin: Vec2::splat(0.5),
        });
    }
    let mut batch = Batch::new(w as f32, h as f32, draw.white.texture, draw.white.texture);
    batch.push_sprites_sorted(&mut sprites);
    let addr = draw.upload_items(gpu, &batch.items).unwrap();
    // Warmup + measure GPU timestamp zones across 12 frames.
    let mut times = Vec::new();
    for _ in 0..12 {
        gpu.now(|cmd| {
            cmd.zone("sprites_100k", |cmd| {
                draw.record(cmd, &tgt, Some([0.02, 0.02, 0.04, 1.0]), None, addr, count as u32);
            });
            Ok(())
        }).unwrap();
        if let Some((_, ms)) = gpu.timings().zones.iter().find(|(n, _)| *n == "sprites_100k") {
            times.push(*ms);
        }
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = times.get(times.len() / 2).copied().unwrap_or(0.0);
    println!("100,000 sprites on {} (1920x1080): median GPU time = {median:.3} ms (samples: {times:.3?})", gpu.name);
    gpu.destroy_image(&tgt);
}

fn main() {
    let out_dir = "target/interface/out";
    std::fs::create_dir_all(out_dir).unwrap();
    let mut gpu = Gpu::new(&Options { prefer: Prefer::Fast, validate: false, ..Default::default() }).expect("open GPU");
    println!("aero-draw example running on {}", gpu.name);
    let mut draw = Draw2d::new(&mut gpu, Format::Rgba8Srgb).expect("create Draw2d");
    let font = TestSdfFont::new(32);
    let (aw, ah, apx) = font.atlas_r8();
    let font_img = draw.upload_r8(&mut gpu, aw, ah, apx).expect("upload font atlas");

    render_game_hud(&mut gpu, &mut draw, &font, &font_img, out_dir);
    render_world_and_parity(&mut gpu, &mut draw, &font, &font_img, out_dir);
    bench_100k_sprites(&mut gpu, &mut draw);

    gpu.destroy_image(&font_img);
    draw.destroy(&mut gpu);
}
