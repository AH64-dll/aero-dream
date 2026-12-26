//! Benchmarks `shaders/render/ui_blur.comp.glsl` at 1920x1080 and renders UI proof sheets (1x, 1.5x, Arabic).
use aero_codec::{encode_png, PngColor};
use aero_draw::{kind, Batch, Draw2d, DrawItem};
use aero_gpu::{Commands, ComputeDesc, Format, Gpu, Image, ImageDesc, Memory, Options, Prefer, Shader, Stage};
use aero_math::{powf, Vec2};
use aero_shader::{compile, Options as ShOpts, Stage as ShStage};
use aero_ui::{AeroFont, DrawList, Gradient, UiSystem};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

#[repr(C)]
#[derive(Clone, Copy)]
struct BlurPush { from: u32, to: u32, size: [u32; 2], offset: f32, mode: u32 }

fn lin_to_srgb(c: [f32; 4]) -> [f32; 4] {
    let f = |x: f32| {
        let l = x.clamp(0.0, 1.0);
        if l <= 0.003_130_8 { l * 12.92 } else { 1.055 * powf(l, 1.0 / 2.4) - 0.055 }
    };
    [f(c[0]), f(c[1]), f(c[2]), c[3]]
}

fn make_bg_pixels(w: u32, h: u32) -> Vec<u8> {
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let gx = x / 48;
            let gy = y / 48;
            let checker = ((gx + gy) & 1) == 0;
            let mut r = if checker { 48u8 } else { 96 };
            let mut g = if checker { 62u8 } else { 112 };
            let mut b = if checker { 84u8 } else { 134 };
            // Bright colored stripes behind the pause menu to prove blur clearly.
            if x > w / 3 && x < (w * 2) / 3 {
                let stripe = (x / 22) % 3;
                if stripe == 0 { (r, g, b) = (225, 65, 55); }
                if stripe == 1 { (r, g, b) = (55, 195, 125); }
                if stripe == 2 { (r, g, b) = (240, 195, 50); }
            }
            let i = ((y * w + x) * 4) as usize;
            px[i] = r; px[i + 1] = g; px[i + 2] = b; px[i + 3] = 255;
        }
    }
    px
}

fn save_img(gpu: &mut Gpu, img: &Image, path: &str) {
    let [w, h] = img.size();
    let rb = gpu.buffer((w * h * 4) as u64, Memory::Readback).unwrap();
    gpu.now(|c| { c.barrier(Commands::ALL, Commands::COPY); c.read_image(img, &rb); Ok(()) }).unwrap();
    let px = rb.read::<u8>(0, (w * h * 4) as usize);
    gpu.destroy_buffer(&rb);
    let png = encode_png(w, h, PngColor::Rgba, &px).unwrap();
    fs::write(path, png).unwrap();
}

fn render_ui(
    gpu: &mut Gpu,
    draw2d: &mut Draw2d,
    blur_pipe: aero_gpu::Pipeline,
    font: &AeroFont,
    ui: &mut UiSystem,
    w: u32,
    h: u32,
    out_path: &str,
) {
    let target = gpu.image(&ImageDesc { width: w, height: h, format: Format::Rgba8, target: true, ..Default::default() }).unwrap();
    let bg = make_bg_pixels(w, h);
    gpu.now(|c| c.write_image(&target, 0, 0, &bg)).unwrap();
    let qsz = [w.div_ceil(4).max(16), h.div_ceil(4).max(16)];
    let blur_a = gpu.image(&ImageDesc { width: qsz[0], height: qsz[1], format: Format::Rgba8, ..Default::default() }).unwrap();
    let blur_b = gpu.image(&ImageDesc { width: qsz[0], height: qsz[1], format: Format::Rgba8, ..Default::default() }).unwrap();

    let mut list = DrawList::default();
    ui.tree.paint_dirty = true;
    ui.paint_to(Vec2::new(w as f32, h as f32), font, &mut list);

    let groups = [qsz[0].div_ceil(8), qsz[1].div_ceil(8), 1];
    gpu.now(|c| {
        c.barrier(Commands::COPY, Commands::COMPUTE);
        c.dispatch(&blur_pipe, &BlurPush { from: target.texture, to: blur_a.storage, size: qsz, offset: 1.0, mode: 0 }, groups);
        c.barrier(Commands::COMPUTE, Commands::COMPUTE);
        c.dispatch(&blur_pipe, &BlurPush { from: blur_a.texture, to: blur_b.storage, size: qsz, offset: 2.0, mode: 1 }, groups);
        c.barrier(Commands::COMPUTE, Commands::COMPUTE);
        c.dispatch(&blur_pipe, &BlurPush { from: blur_b.texture, to: blur_a.storage, size: qsz, offset: 3.2, mode: 1 }, groups);
        Ok(())
    }).unwrap();

    let mut atlas_px = vec![0u8; 1024 * 1024];
    let mut map: BTreeMap<(u32, u16), [f32; 4]> = BTreeMap::new();
    let (mut cx, mut cy, mut rh) = (1u32, 1u32, 0u32);
    let atlas = gpu.image(&ImageDesc { width: 1024, height: 1024, format: Format::R8, ..Default::default() }).unwrap();
    let mut batch = Batch::new(w as f32, h as f32, draw2d.white.texture, atlas.texture);
    for b in &list.blurs {
        batch.items.push(DrawItem {
            rect: [b.rect.x, b.rect.y, b.rect.w, b.rect.h],
            clip: [b.clip.x, b.clip.y, b.clip.w, b.clip.h],
            color: [1.0; 4],
            uv: [b.rect.x / w as f32, b.rect.y / h as f32, (b.rect.x + b.rect.w) / w as f32, (b.rect.y + b.rect.h) / h as f32],
            radii: b.radii,
            xform: [0.0, 1.0, 1.0, 1.0],
            meta: [kind::IMAGE, blur_a.texture, 1, 0],
            ..Default::default()
        });
    }
    for q in &list.quads {
        let mut item = DrawItem {
            rect: [q.rect.x, q.rect.y, q.rect.w, q.rect.h],
            clip: [q.clip.x, q.clip.y, q.clip.w, q.clip.h],
            color: lin_to_srgb(q.color.to_array()),
            border_color: lin_to_srgb(q.border_color.to_array()),
            radii: q.radii,
            extra: [0.0, 0.0, 0.0, if q.is_shadow { q.shadow_blur } else { q.border_width }],
            xform: [q.transform.rotation, q.transform.scale.x, q.transform.scale.y, q.opacity],
            meta: [if q.is_shadow { kind::SHADOW } else { kind::QUAD }, draw2d.white.texture, 1, 0],
            ..Default::default()
        };
        if let Some(Gradient::Linear { angle_rad, start, end }) = q.gradient {
            item.color = lin_to_srgb(start.to_array());
            item.color2 = lin_to_srgb(end.to_array());
            item.extra[0] = angle_rad;
            item.meta[0] |= kind::FLAG_GRAD_LINEAR;
        }
        batch.items.push(item);
    }
    for g in &list.glyphs {
        let key_px = (g.uv_min.x.max(8.0) * 2.0).round() as u16;
        let uv = *map.entry((g.glyph_id, key_px)).or_insert_with(|| {
            let Some((gw, gh, bmp)) = font.rasterize_packed(g.glyph_id, key_px as f32 * 0.5) else { return [0.0; 4] };
            if cx + gw + 1 > 1024 { cx = 1; cy += rh + 1; rh = 0; }
            for row in 0..gh {
                let s = (row * gw) as usize;
                let d = ((cy + row) * 1024 + cx) as usize;
                atlas_px[d..d + gw as usize].copy_from_slice(&bmp[s..s + gw as usize]);
            }
            let r = [cx as f32 / 1024.0, cy as f32 / 1024.0, (cx + gw) as f32 / 1024.0, (cy + gh) as f32 / 1024.0];
            cx += gw + 1; rh = rh.max(gh);
            r
        });
        if uv == [0.0; 4] { continue; }
        batch.items.push(DrawItem {
            rect: [g.rect.x, g.rect.y, g.rect.w, g.rect.h],
            clip: [g.clip.x, g.clip.y, g.clip.w, g.clip.h],
            color: lin_to_srgb(g.color.to_array()),
            uv,
            xform: [0.0, 1.0, 1.0, g.opacity],
            meta: [kind::GLYPH_COV, atlas.texture, 2, 0],
            ..Default::default()
        });
    }
    gpu.now(|c| { c.write_image(&atlas, 0, 0, &atlas_px)?; c.barrier(Commands::COPY, Commands::RASTER); Ok(()) }).unwrap();
    draw2d.draw_into(gpu, &target, None, None, &batch).unwrap();
    save_img(gpu, &target, out_path);
    gpu.destroy_image(&atlas);
    gpu.destroy_image(&blur_a);
    gpu.destroy_image(&blur_b);
    gpu.destroy_image(&target);
}

fn main() {
    let mut gpu = Gpu::new(&Options { prefer: Prefer::Fast, validate: true, ..Default::default() }).unwrap();
    let dir = Path::new("shaders");
    let src = fs::read_to_string(dir.join("render/ui_blur.comp.glsl")).unwrap();
    let inc = |p: &str, _: &str, _: bool| fs::read_to_string(dir.join(p)).map_err(|e| e.to_string());
    let spv = compile(&src, "ui_blur.comp", ShStage::Compute, &ShOpts::default(), Some(&inc)).unwrap();
    aero_shader::validate(&spv.spirv).unwrap();
    let blur_pipe = gpu.compute(&ComputeDesc { shader: Shader { stage: Stage::Compute, code: &spv.spirv }, constants: &[] }).unwrap();

    // Benchmark ui_blur at 1920x1080.
    let (w, h) = (1920u32, 1080u32);
    let qsz = [w.div_ceil(4), h.div_ceil(4)];
    let full = gpu.image(&ImageDesc { width: w, height: h, format: Format::Rgba8, target: true, ..Default::default() }).unwrap();
    let ba = gpu.image(&ImageDesc { width: qsz[0], height: qsz[1], format: Format::Rgba8, ..Default::default() }).unwrap();
    let bb = gpu.image(&ImageDesc { width: qsz[0], height: qsz[1], format: Format::Rgba8, ..Default::default() }).unwrap();
    let groups = [qsz[0].div_ceil(8), qsz[1].div_ceil(8), 1];
    let mut times = Vec::new();
    for it in 0..40 {
        let mut c = gpu.begin().unwrap();
        c.zone("ui_blur_1080p", |c| {
            c.dispatch(&blur_pipe, &BlurPush { from: full.texture, to: ba.storage, size: qsz, offset: 1.0, mode: 0 }, groups);
            c.barrier(Commands::COMPUTE, Commands::COMPUTE);
            c.dispatch(&blur_pipe, &BlurPush { from: ba.texture, to: bb.storage, size: qsz, offset: 2.0, mode: 1 }, groups);
            c.barrier(Commands::COMPUTE, Commands::COMPUTE);
            c.dispatch(&blur_pipe, &BlurPush { from: bb.texture, to: ba.storage, size: qsz, offset: 3.2, mode: 1 }, groups);
        });
        c.submit().unwrap();
        if it >= 10 {
            if let Some(&(_, ms)) = gpu.timings().zones.iter().find(|z| z.0 == "ui_blur_1080p") {
                times.push(ms);
            }
        }
    }
    times.sort_by(|a, b| a.total_cmp(b));
    let med = times.get(times.len() / 2).copied().unwrap_or(0.0);
    println!("ui_blur 1920x1080 (quarter-res 3-pass Dual-Kawase): median={med:.4} ms (budget < 0.15 ms)");
    gpu.destroy_image(&full); gpu.destroy_image(&ba); gpu.destroy_image(&bb);

    let ui_src = fs::read_to_string("target/interface/scenes/ui_demo/ui.ui")
        .or_else(|_| fs::read_to_string("../../target/interface/scenes/ui_demo/ui.ui")).unwrap();
    let mut draw2d = Draw2d::new(&mut gpu, Format::Rgba8).unwrap();
    let font = AeroFont::system_or_builtin(None);
    println!("Arabic font loaded: {}", font.has_arabic_font());
    fs::create_dir_all("target/interface/ui_proof").unwrap();
    for (name, screen, scale) in [
        ("ui_1x.png", "pause", 1.0f32),
        ("ui_15x.png", "pause", 1.5),
        ("ui_arabic_1x.png", "arabic", 1.0),
        ("ui_arabic_15x.png", "arabic", 1.5),
    ] {
        let mut ui = UiSystem::from_text(&ui_src);
        ui.font_scale = scale;
        ui.set_screen(screen);
        let out = format!("target/interface/ui_proof/{name}");
        render_ui(&mut gpu, &mut draw2d, blur_pipe, &font, &mut ui, 1280, 720, &out);
        println!("wrote {out} | see: {}", ui.pressable_summary());
    }
    draw2d.destroy(&mut gpu);
    gpu.destroy_pipeline(blur_pipe);
}
