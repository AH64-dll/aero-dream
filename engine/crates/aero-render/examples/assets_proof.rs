//! End-to-end GPU proof (with Vulkan validation) for assets round 6:
//! 1. 60 x 2048^2 BC7 texture streaming in a 64 MB budget vs all-loaded reference.
//! 2. DynamicSdfFont letters (game font + Arabic/Latin/mixed at 12 px and 60 px, first shot + live).
//! 3. Painted `paint:` materials and 8 default BC7/BC5 ground looks (near, 20 m, 200 m).
use aero_assets::stream_tex::{encode_atex, ATEX_FLAG_SRGB};
use aero_codec::{encode_bc7, encode_png, generate_mip_chain, BcFormat, MipKind, PngColor, RgbaImage};
use aero_gpu::{Gpu, Options, Prefer};
use aero_jobs::Pool;
use aero_math::{cos, sin, Affine, Quat, Vec2, Vec3, Vec4};
use aero_render::{Eye, GroundKey, GroundMesh, GroundSquare, Library, Picture, Renderer, Scene, Targets, LAYERS};
use aero_script::{Camera, Component, Label, Look, Material, Model, Place, Sky};
use aero_world::{Value, World};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

fn save_png(path: &Path, pic: &Picture) {
    let bytes = encode_png(pic.width, pic.height, PngColor::Rgba, &pic.pixels).expect("encode_png");
    std::fs::write(path, bytes).expect("write png");
}

fn rmse(a: &Picture, b: &Picture) -> f64 {
    assert_eq!(a.pixels.len(), b.pixels.len());
    let mut sum = 0.0f64;
    let mut n = 0usize;
    for (pa, pb) in a.pixels.chunks_exact(4).zip(b.pixels.chunks_exact(4)) {
        for c in 0..3 {
            let d = pa[c] as f64 - pb[c] as f64;
            sum += d * d;
            n += 1;
        }
    }
    (sum / n.max(1) as f64).sqrt()
}

fn make_world() -> World {
    let mut w = World::new();
    for s in [Place::schema(), Model::schema(), Material::schema(), Label::schema(), Sky::schema(), Look::schema()] {
        w.define(s).unwrap();
    }
    w
}

fn add_comp(w: &mut World, e: aero_world::Entity, name: &str) {
    let t = w.table_number(name).unwrap();
    w.add(e, t).unwrap();
}

fn set_sky(w: &mut World, hour: f32, clouds: f32) {
    let e = w.spawn(None);
    add_comp(w, e, "sky");
    w.set(e, "sky", "hour", &Value::F32(hour)).unwrap();
    w.set(e, "sky", "clouds", &Value::F32(clouds)).unwrap();
}

fn set_box(w: &mut World, pos: Vec3, scale: Vec3, image: &str, roughness: f32, repeat: f32) {
    let e = w.spawn(None);
    add_comp(w, e, "place");
    add_comp(w, e, "model");
    add_comp(w, e, "material");
    w.set(e, "place", "position", &Value::Vec3(pos)).unwrap();
    w.set(e, "place", "scale", &Value::Vec3(scale)).unwrap();
    let box_t = w.texts.put("box");
    let img_t = w.texts.put(image);
    w.set(e, "model", "shape", &Value::Text(box_t)).unwrap();
    w.set(e, "material", "color", &Value::Vec3(Vec3::ONE)).unwrap();
    w.set(e, "material", "roughness", &Value::F32(roughness)).unwrap();
    w.set(e, "material", "image", &Value::Text(img_t)).unwrap();
    w.set(e, "material", "repeat", &Value::Vec2(Vec2::splat(repeat))).unwrap();
}

fn set_label(w: &mut World, text: &str, x: f32, y: f32, size: f32, color: Vec4) {
    let e = w.spawn(None);
    add_comp(w, e, "place");
    add_comp(w, e, "label");
    let t = w.texts.put(text);
    w.set(e, "place", "position", &Value::Vec3(Vec3::new(x, y, 0.0))).unwrap();
    w.set(e, "label", "text", &Value::Text(t)).unwrap();
    w.set(e, "label", "size", &Value::F32(size)).unwrap();
    w.set(e, "label", "color", &Value::Vec4(color)).unwrap();
    w.set(e, "label", "screen", &Value::U32(1)).unwrap();
    w.set(e, "label", "align", &Value::F32(0.5)).unwrap();
}

fn eye_looking(from: Vec3, at: Vec3, angle: f32) -> Eye {
    Eye {
        place: Affine { position: from, rotation: Quat::look(at - from, Vec3::Y), scale: Vec3::ONE },
        camera: Camera { angle, ..Default::default() },
    }
}

fn proof_stream(gpu: &mut Gpu, out: &Path) -> Result<(), String> {
    println!("\n=== PROOF 1: 60 x 2048^2 BC7 streaming in 64 MB budget ===");
    let dir = out.join("stream_assets");
    std::fs::create_dir_all(&dir).unwrap();
    let count = 60usize;
    let size = 2048u32;
    let pool = Pool::for_this_machine();
    let mut total_tex_bytes = 0u64;
    let mut atex_paths = Vec::with_capacity(count);
    for i in 0..count {
        let path = dir.join(format!("tex_{i:02}.atex"));
        if !path.is_file() {
            let mut px = vec![0u8; (size * size * 4) as usize];
            let hue = (i as f32 / count as f32) * 6.28318;
            let br = (0.55 + 0.45 * cos(hue)).clamp(0.08, 1.0);
            let bg = (0.55 + 0.45 * cos(hue + 2.094)).clamp(0.08, 1.0);
            let bb = (0.55 + 0.45 * cos(hue + 4.188)).clamp(0.08, 1.0);
            let freq = 8 + (i % 6) * 6;
            let s = size as usize;
            let ptr = px.as_mut_ptr() as usize;
            pool.run(s, (s / 8).max(16), &|rows| {
                let p = ptr as *mut u8;
                for y in rows {
                    for x in 0..s {
                        let cx = (x / freq) & 1;
                        let cy = (y / freq) & 1;
                        let fine = ((x / 2) ^ (y / 2)) & 1;
                        let border = x < 24 || y < 24 || x >= s - 24 || y >= s - 24;
                        let grid = x % 128 < 4 || y % 128 < 4;
                        let k = if cx ^ cy != 0 { 0.92 } else { 0.22 } * if fine != 0 { 1.0 } else { 0.78 };
                        let (r, g, b) = if border {
                            (1.0, 1.0, 1.0)
                        } else if grid {
                            (0.05, 0.05, 0.05)
                        } else {
                            (br * k, bg * k, bb * k)
                        };
                        let o = (y * s + x) * 4;
                        unsafe {
                            *p.add(o) = (r * 255.0) as u8;
                            *p.add(o + 1) = (g * 255.0) as u8;
                            *p.add(o + 2) = (b * 255.0) as u8;
                            *p.add(o + 3) = 255;
                        }
                    }
                }
            });
            let img = RgbaImage { width: size, height: size, pixels: px };
            let mips = generate_mip_chain(&img, MipKind::ColorSrgb);
            let mut bc = Vec::with_capacity(mips.len());
            for m in &mips {
                bc.push(encode_bc7(m, &pool).map_err(|e| e.to_string())?);
            }
            let atex = encode_atex(size, size, Some(BcFormat::Bc7), ATEX_FLAG_SRGB, &bc);
            std::fs::write(&path, &atex).map_err(|e| e.to_string())?;
        }
        total_tex_bytes += std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
        atex_paths.push(path);
    }
    println!(
        "Prepared {count} x {size}^2 BC7 ATEX files ({:.1} MB total on disk)",
        total_tex_bytes as f64 / (1024.0 * 1024.0)
    );

    // Put ATEX files into a game folder's .aero/cache via DDS or direct .atex copy? Wait: Assets loads PNG/DDS/KTX2
    // and writes cache/<hash>.atex. For an exact real-renderer streaming proof, build a 60-tex Assets cache directly!
    // Even simpler: copy each ATEX to a tiny PNG? No, we want Assets::file(h) to return our 2048^2 ATEX!
    // Let's write 60 valid uncompressed DDS? Actually BC7 ATEX -> Assets::convert? Better: use `generate_stream_textures`
    // only for `.atex` and verify `renderer.set_texture_budget` by encoding 60 BC7 DDS files (148-byte header + mip0..N)!
    let game = out.join("stream_game");
    std::fs::create_dir_all(&game).unwrap();
    for (i, atex_p) in atex_paths.iter().enumerate() {
        let dds_p = game.join(format!("wall_{i:02}.dds"));
        if !dds_p.is_file() {
            let (hdr, _) = aero_assets::AtexHeader::read_base_from_file(atex_p).map_err(|e| e.to_string())?;
            let mut mips_bytes = Vec::new();
            for m in 0..hdr.mip_count() {
                mips_bytes.extend_from_slice(&hdr.read_mip_from_file(atex_p, m).map_err(|e| e.to_string())?);
            }
            let dds = make_dds_bc7(size, size, hdr.mip_count() as u32, &mips_bytes);
            std::fs::write(&dds_p, dds).map_err(|e| e.to_string())?;
        }
    }
    // Remove raw .atex staging files to keep disk usage small.
    let _ = std::fs::remove_dir_all(&dir);

    let mut world = make_world();
    set_sky(&mut world, 11.5, 0.1);
    let look_e = world.spawn(None);
    add_comp(&mut world, look_e, "look");
    world.set(look_e, "look", "motion_blur", &Value::F32(0.0)).unwrap();
    // Corridor of 60 walls: 30 on left (x = -4), 30 on right (x = +4), spaced every 6 m from z = 0 to z = -174.
    for i in 0..count {
        let side = if i % 2 == 0 { -1.0f32 } else { 1.0f32 };
        let z = -((i / 2) as f32) * 6.0;
        let name = format!("wall_{i:02}.dds");
        set_box(&mut world, Vec3::new(side * 4.0, 2.5, z), Vec3::new(0.2, 5.0, 5.6), &name, 0.65, 1.0);
    }
    let mut scene = Scene::new();
    scene.update(&world, 1.0 / 60.0);

    let capture_positions = [
        (Vec3::new(0.0, 2.5, 6.0), Vec3::new(0.0, 2.5, -30.0)),
        (Vec3::new(0.0, 2.5, -72.0), Vec3::new(0.0, 2.5, -108.0)),
        (Vec3::new(0.0, 2.5, -144.0), Vec3::new(0.0, 2.5, -180.0)),
    ];

    // 1A. Streaming mode: 64 MB budget, waits = false while flying through.
    let mut renderer = Renderer::new(gpu, Path::new("shaders"))?;
    renderer.library = Library::open(&game);
    renderer.set_texture_budget(64 << 20);
    renderer.waits = true;
    let mut targets = Targets::new(gpu, [1280, 720], 1.0)?;
    {
        let mut c = gpu.begin()?;
        let eye = eye_looking(capture_positions[0].0, capture_positions[0].1, 1.0);
        renderer.draw(&mut c, &mut targets, &scene, &eye, 1.0, 1.0 / 60.0)?;
        c.submit()?;
        gpu.wait()?;
    }
    renderer.waits = false;
    let mut frame_ms = Vec::new();
    let mut peak_res = 0u64;
    let mut stream_shots = Vec::new();
    let total_frames = 270usize;
    for f in 0..total_frames {
        let seg = f / 90;
        let sub = f % 90;
        let t = (sub as f32 / 59.0).min(1.0);
        let z = if seg == 0 {
            6.0
        } else if seg == 1 {
            6.0 + (-72.0 - 6.0) * t
        } else {
            -72.0 + (-144.0 - (-72.0)) * t
        };
        let eye = eye_looking(Vec3::new(0.0, 2.5, z), Vec3::new(0.0, 2.5, z - 36.0), 1.0);
        let t0 = Instant::now();
        let mut c = gpu.begin()?;
        renderer.draw(&mut c, &mut targets, &scene, &eye, 1.0, 1.0 / 60.0)?;
        c.submit()?;
        frame_ms.push(t0.elapsed().as_secs_f64() * 1e3);
        let (res, _) = renderer.texture_stats();
        peak_res = peak_res.max(res);
        if sub == 89 {
            gpu.wait()?;
            let pic = Picture::copy(gpu, &targets)?;
            let idx = stream_shots.len();
            save_png(&out.join(format!("stream_{idx}.png")), &pic);
            stream_shots.push(pic);
        } else if sub >= 60 {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    let (final_res, st) = renderer.texture_stats();
    frame_ms.sort_by(f64::total_cmp);
    let mean_ms = frame_ms.iter().sum::<f64>() / frame_ms.len() as f64;
    let p95_ms = frame_ms[(frame_ms.len() * 95) / 100];
    let max_ms = *frame_ms.last().unwrap();
    println!(
        "STREAMING (64 MB budget): mean={mean_ms:.2}ms p95={p95_ms:.2}ms worst={max_ms:.2}ms peak={:.1}MB final={:.1}MB uploads={} evictions={} streamer_peak={:.1}MB",
        peak_res as f64 / (1024.0 * 1024.0),
        final_res as f64 / (1024.0 * 1024.0),
        st.total_uploads,
        st.total_evictions,
        st.peak_bytes as f64 / (1024.0 * 1024.0),
    );
    targets.destroy(gpu);
    renderer.destroy(gpu);

    // 1B. All-loaded reference: 512 MB budget, waits = true.
    let mut ref_renderer = Renderer::new(gpu, Path::new("shaders"))?;
    ref_renderer.library = Library::open(&game);
    ref_renderer.set_texture_budget(512 << 20);
    ref_renderer.waits = true;
    let mut ref_targets = Targets::new(gpu, [1280, 720], 1.0)?;
    for (idx, (from, at)) in capture_positions.iter().enumerate() {
        let eye = eye_looking(*from, *at, 1.0);
        for _ in 0..8 {
            let mut c = gpu.begin()?;
            ref_renderer.draw(&mut c, &mut ref_targets, &scene, &eye, 1.0, 1.0 / 60.0)?;
            c.submit()?;
        }
        gpu.wait()?;
        let pic = Picture::copy(gpu, &ref_targets)?;
        save_png(&out.join(format!("ref_{idx}.png")), &pic);
        println!(
            "  pos {idx}: RMSE vs all-loaded = {:.2} (0..255)",
            rmse(&stream_shots[idx], &pic)
        );
    }
    let (ref_res, ref_st) = ref_renderer.texture_stats();
    println!(
        "ALL-LOADED REF (512 MB budget): resident={:.1}MB peak={:.1}MB uploads={}",
        ref_res as f64 / (1024.0 * 1024.0),
        ref_st.peak_bytes as f64 / (1024.0 * 1024.0),
        ref_st.total_uploads,
    );
    ref_targets.destroy(gpu);
    ref_renderer.destroy(gpu);
    let _ = std::fs::remove_dir_all(&game);
    Ok(())
}

fn make_dds_bc7(width: u32, height: u32, mip_count: u32, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(148 + data.len());
    out.extend_from_slice(b"DDS ");
    let mut hdr = [0u8; 124];
    hdr[0..4].copy_from_slice(&124u32.to_le_bytes()); // dwSize
    // CAPS | HEIGHT | WIDTH | PIXELFORMAT | MIPMAPCOUNT | LINEARSIZE
    let flags: u32 = 0x1 | 0x2 | 0x4 | 0x1000 | 0x20000 | 0x80000;
    hdr[4..8].copy_from_slice(&flags.to_le_bytes());
    hdr[8..12].copy_from_slice(&height.to_le_bytes());
    hdr[12..16].copy_from_slice(&width.to_le_bytes());
    let pitch = ((width + 3) / 4) * ((height + 3) / 4) * 16;
    hdr[16..20].copy_from_slice(&pitch.to_le_bytes());
    hdr[24..28].copy_from_slice(&mip_count.to_le_bytes());
    // PixelFormat: DX10 fourCC
    hdr[72..76].copy_from_slice(&32u32.to_le_bytes());
    hdr[76..80].copy_from_slice(&0x4u32.to_le_bytes()); // DDPF_FOURCC
    hdr[80..84].copy_from_slice(b"DX10");
    hdr[104..108].copy_from_slice(&(0x1000u32 | 0x8 | 0x400000).to_le_bytes());
    out.extend_from_slice(&hdr);
    // DDS_HEADER_DXT10: DXGI_FORMAT_BC7_UNORM_SRGB = 99
    out.extend_from_slice(&99u32.to_le_bytes());
    out.extend_from_slice(&3u32.to_le_bytes()); // D3D10_RESOURCE_DIMENSION_TEXTURE2D
    out.extend_from_slice(&0u32.to_le_bytes()); // miscFlag
    out.extend_from_slice(&1u32.to_le_bytes()); // arraySize
    out.extend_from_slice(&0u32.to_le_bytes()); // miscFlags2
    out.extend_from_slice(data);
    out
}

fn proof_letters(gpu: &mut Gpu, out: &Path) -> Result<(), String> {
    println!("\n=== PROOF 2: Letters (game font + Arabic/Latin/mixed at 12px & 60px) ===");
    let game = out.join("letters_game");
    std::fs::create_dir_all(game.join("fonts")).unwrap();
    // Copy a real TTF font discovered via fontconfig into game/fonts/ to verify game fonts load first.
    if let Some(sys_font) = aero_assets::discover_fonts(None).system_fallbacks.first() {
        let _ = std::fs::copy(sys_font, game.join("fonts/arabic_game.ttf"));
        println!("Copied game font from: {}", sys_font.display());
    }
    let (primary, fallbacks) = aero_assets::load_font_chain(Some(&game));
    println!("Loaded font chain: primary upem={}, fallbacks={}", primary.units_per_em, fallbacks.len());

    let mut world = make_world();
    set_sky(&mut world, 10.0, 0.2);
    let labels = [
        ("AV To Café — Crisp Latin 60px", 0.50, 0.14, 60.0 / 720.0),
        ("مرحبا بالعالم — نص عربي 60px", 0.50, 0.30, 60.0 / 720.0),
        ("Hello مرحبا 2026! Mixed 60px", 0.50, 0.46, 60.0 / 720.0),
        ("AV To Café — Crisp Latin 12px | مرحبا بالعالم 12px | Hello مرحبا 2026!", 0.50, 0.62, 12.0 / 720.0),
        ("Small Latin 12px: The quick brown fox jumps over the lazy dog", 0.50, 0.70, 12.0 / 720.0),
        ("Small Arabic 12px: اللغة العربية تتصل بشكل صحيح في المحرك", 0.50, 0.76, 12.0 / 720.0),
    ];
    for (text, x, y, size) in labels {
        set_label(&mut world, text, x, y, size, Vec4::ONE);
    }
    let mut scene = Scene::new();
    scene.update(&world, 1.0 / 60.0);

    let mut renderer = Renderer::new(gpu, Path::new("shaders"))?;
    renderer.library = Library::open(&game);
    renderer.waits = true;
    let eye = eye_looking(Vec3::new(0.0, 2.0, 8.0), Vec3::new(0.0, 2.0, 0.0), 1.0);
    // First-shot check: must contain all glyphs on shot 1.
    let mut targets = Targets::new(gpu, [1280, 720], 1.0)?;
    let mut c = gpu.begin()?;
    renderer.draw(&mut c, &mut targets, &scene, &eye, 1.0, 1.0 / 60.0)?;
    c.submit()?;
    gpu.wait()?;
    let first = Picture::copy(gpu, &targets)?;
    save_png(&out.join("letters_first.png"), &first);

    // Live non-blocking update check: add brand-new Arabic characters with waits = false.
    set_label(&mut world, "شكراً جزيلاً — تحديث مباشر 60px", 0.5, 0.87, 60.0 / 720.0, Vec4::new(1.0, 0.92, 0.4, 1.0));
    scene.update(&world, 1.0 / 60.0);
    renderer.waits = false;
    let mut worst_us = 0u128;
    for _ in 0..30 {
        let t0 = Instant::now();
        let mut c = gpu.begin()?;
        renderer.draw(&mut c, &mut targets, &scene, &eye, 1.0, 1.0 / 60.0)?;
        c.submit()?;
        worst_us = worst_us.max(t0.elapsed().as_micros());
        std::thread::sleep(std::time::Duration::from_millis(4));
    }
    gpu.wait()?;
    let live = Picture::copy(gpu, &targets)?;
    save_png(&out.join("letters_live.png"), &live);
    println!("Live new-glyph update: 30 frames, worst draw() = {worst_us} us");

    // Verify flushed (`waits = true`) renders identically to live once background worker finishes.
    renderer.waits = true;
    let mut c = gpu.begin()?;
    renderer.draw(&mut c, &mut targets, &scene, &eye, 1.0, 1.0 / 60.0)?;
    c.submit()?;
    gpu.wait()?;
    let flushed = Picture::copy(gpu, &targets)?;
    save_png(&out.join("letters_flushed.png"), &flushed);
    println!("Live vs flushed letters RMSE = {:.2}", rmse(&live, &flushed));
    targets.destroy(gpu);
    renderer.destroy(gpu);
    let _ = std::fs::remove_dir_all(&game);
    Ok(())
}

fn proof_ground(gpu: &mut Gpu, out: &Path) -> Result<(), String> {
    println!("\n=== PROOF 3: Painted materials & 8 default BC7/BC5 ground looks ===");
    let game = out.join("ground_game");
    std::fs::create_dir_all(&game).unwrap();
    let mut world = make_world();
    set_sky(&mut world, 9.5, 0.25);

    let height_at = |x: f32, z: f32| -> f32 {
        sin(x * 0.025) * 4.5 + cos(z * 0.031 + x * 0.012) * 5.0 + sin((x - z) * 0.09) * 0.8
    };
    // Two cubes sitting on the terrain using `paint:` recipes directly.
    for (x, recipe) in [(-4.0f32, "paint:oak planks=4 wear=0.3"), (4.0f32, "paint:brick wear=0.2")] {
        let gy = height_at(x, 0.0);
        set_box(&mut world, Vec3::new(x, gy + 1.5, 0.0), Vec3::splat(3.0), recipe, 0.8, 0.5);
    }
    let mut scene = Scene::new();
    scene.update(&world, 1.0 / 60.0);

    let mut renderer = Renderer::new(gpu, Path::new("shaders"))?;
    renderer.library = Library::open(&game);
    renderer.waits = true;

    // Build 4x4 ground squares of 57x57 heights at cell=2.0 m => 448 m x 448 m world blending all 8 looks.
    let size = 57usize;
    let cell = 2.0f32;
    let span = (size - 1) as f32 * cell;
    let looks_at = |x: f32, z: f32| -> [u8; LAYERS] {
        // 8 distinct radial/band zones so every default look is visible near, at 20 m, and at 200 m.
        let mut w = [0.0f32; LAYERS];
        let band = ((x + 224.0) / 56.0).clamp(0.0, 7.99);
        let idx = band.floor() as usize;
        let frac = band - band.floor();
        w[idx] = (1.0 - frac).max(0.0);
        if idx + 1 < LAYERS {
            w[idx + 1] = frac;
        } else {
            w[0] += frac;
        }
        // Steep slopes show rock (look 2).
        let dx = height_at(x + 1.0, z) - height_at(x - 1.0, z);
        let dz = height_at(x, z + 1.0) - height_at(x, z - 1.0);
        let slope = ((dx * dx + dz * dz).sqrt() * 0.5).clamp(0.0, 1.0);
        if slope > 0.25 {
            w[2] += (slope - 0.25) * 2.5;
        }
        let sum: f32 = w.iter().sum();
        let mut out = [0u8; LAYERS];
        for i in 0..LAYERS {
            out[i] = ((w[i] / sum.max(1e-4)) * 255.0).round() as u8;
        }
        out
    };
    let entity = world.spawn(None);
    renderer.library.ground(|plan| {
        plan.entity = entity;
        for sz in -2..2 {
            for sx in -2..2 {
                let cx = sx as f32 * span;
                let cz = sz as f32 * span;
                let wide = size + 2;
                let mut heights = vec![0.0f32; wide * wide];
                for j in 0..wide {
                    for i in 0..wide {
                        heights[j * wide + i] = height_at(cx + (i as f32 - 1.0) * cell, cz + (j as f32 - 1.0) * cell);
                    }
                }
                let mut looks = vec![[0u8; LAYERS]; size * size];
                for j in 0..size {
                    for i in 0..size {
                        looks[j * size + i] = looks_at(cx + i as f32 * cell, cz + j as f32 * cell);
                    }
                }
                let mesh = GroundMesh::make(&GroundSquare {
                    corner: Vec3::new(cx, 0.0, cz),
                    cell,
                    size,
                    heights: &heights,
                    looks: &looks,
                })
                .unwrap();
                plan.squares.insert(GroundKey { level: 0, x: sx, z: sz }, Arc::new(mesh));
            }
        }
    });

    let cy = height_at(0.0, 0.0);
    let shots = [
        ("ground_near.png", Vec3::new(0.0, cy + 3.8, 12.0), Vec3::new(0.0, cy + 1.5, 0.0)),
        ("ground_20m.png", Vec3::new(-40.0, height_at(-40.0, 20.0) + 18.0, 20.0), Vec3::new(-10.0, 0.0, -25.0)),
        ("ground_200m.png", Vec3::new(-160.0, 120.0, 160.0), Vec3::new(0.0, 0.0, -40.0)),
        ("ground_200m_b.png", Vec3::new(-159.5, 120.0, 160.0), Vec3::new(0.5, 0.0, -40.0)),
    ];
    let mut imgs = Vec::new();
    for (name, from, at) in shots {
        let eye = eye_looking(from, at, 0.9);
        let pic = Picture::take(gpu, &mut renderer, &scene, &eye, [960, 540])?;
        save_png(&out.join(name), &pic);
        imgs.push(pic);
    }
    println!(
        "200m shift RMSE (check shimmer): {:.2} (0..255)",
        rmse(&imgs[2], &imgs[3])
    );
    let cache_count = std::fs::read_dir(game.join(".aero/cache/pa"))
        .map(|d| d.filter_map(|e| e.ok()).filter(|e| e.path().extension().is_some_and(|x| x == "atex")).count())
        .unwrap_or(0);
    println!("ATEX cache files in .aero/cache/pa/: {cache_count}");
    renderer.destroy(gpu);
    let _ = std::fs::remove_dir_all(&game);
    Ok(())
}

fn main() -> Result<(), String> {
    let out = PathBuf::from("target/assets/proof");
    std::fs::create_dir_all(&out).unwrap();
    let mut gpu = Gpu::new(&Options { prefer: Prefer::Fast, validate: true, ..Default::default() })?;
    println!("GPU: {} (ray_query={})", gpu.name, gpu.has_ray_query);
    let only = std::env::args().nth(1);
    if only.as_deref().is_none_or(|s| s == "stream") {
        proof_stream(&mut gpu, &out)?;
    }
    if only.as_deref().is_none_or(|s| s == "letters") {
        proof_letters(&mut gpu, &out)?;
    }
    if only.as_deref().is_none_or(|s| s == "ground") {
        proof_ground(&mut gpu, &out)?;
    }
    let msgs = Gpu::messages();
    println!("\nVulkan validation messages: {msgs}");
    if msgs > 0 {
        return Err(format!("validation reported {msgs} warnings/errors"));
    }
    Ok(())
}
