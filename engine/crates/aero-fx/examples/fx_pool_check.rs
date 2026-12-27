//! Benchmarks `GpuPoolFx` (200 emitters / 200k particles, 1M particles), tests eviction & slices,
//! and renders 7 upgraded effects at 5 moments x (day, night, bright sky).
use aero_codec::{encode_png_rgba8, RgbaImage};
use aero_fx::{
    presets, slice_bounds, slice_of_dist, BeamDesc, FxView, GpuPoolFx, PoolParticle,
    RibbonDesc, RibbonPoint,
};
use aero_gpu::{Commands, Format, Gpu, Image, ImageDesc, Memory, Options, Pass, Prefer, Target};
use aero_math::{Mat4, Quat, Vec3, Vec4};
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

fn out_dir() -> PathBuf {
    let d = PathBuf::from("target/effects/out");
    let _ = fs::create_dir_all(&d);
    d
}

fn cols(m: &Mat4) -> [[f32; 4]; 4] {
    [m.x.to_array(), m.y.to_array(), m.z.to_array(), m.w.to_array()]
}

fn make_view(pos: Vec3, target: Vec3, w: u32, h: u32, light_dir: Vec3, light_col: [f32; 3], amb: [f32; 3], gain: f32) -> FxView {
    let aspect = w as f32 / h as f32;
    let fwd = (target - pos).normalize();
    let right = fwd.cross(Vec3::Y).normalize();
    let up = right.cross(fwd).normalize();
    let view = Mat4::view(pos, Quat::look(fwd, Vec3::Y));
    let proj = Mat4::perspective(0.78, aspect, 0.05);
    let vp = proj * view;
    FxView {
        view_proj: cols(&vp),
        inv_view_proj: cols(&vp.inverse()),
        camera_pos: pos.to_array(),
        camera_right: right.to_array(),
        camera_up: up.to_array(),
        screen_size: [w, h],
        depth_tex: 0,
        depth_thickness: 0.45,
        soft_depth: 0.25,
        light_dir: light_dir.normalize().to_array(),
        light_color: light_col,
        ambient: amb,
        gain,
        sky_tex: 0,
        sky_light: 1.0,
        sun_seen_tex: 0,
        ..FxView::default()
    }
}

fn read_rgba(gpu: &mut Gpu, img: &Image) -> Vec<u8> {
    let [w, h] = img.size();
    let rb = gpu.buffer((w * h * 4) as u64, Memory::Readback).unwrap();
    gpu.now(|c| { c.barrier(Commands::ALL, Commands::COPY); c.read_image(img, &rb); Ok(()) }).unwrap();
    let px = rb.read::<u8>(0, (w * h * 4) as usize);
    gpu.destroy_buffer(&rb);
    px
}

fn blit(sheet: &mut [u8], sw: u32, dx: u32, dy: u32, src: &[u8], w: u32, h: u32) {
    for y in 0..h {
        let s = (y * w * 4) as usize;
        let d = (((dy + y) * sw + dx) * 4) as usize;
        sheet[d..d + (w * 4) as usize].copy_from_slice(&src[s..s + (w * 4) as usize]);
    }
}

fn bench_pool(gpu: &mut Gpu) {
    // 1. Slice ordering sanity.
    assert!(slice_of_dist(0.05) >= slice_of_dist(1.0));
    assert!(slice_of_dist(1.0) >= slice_of_dist(100.0));
    let (n0, f0) = slice_bounds(0);
    let (n31, f31) = slice_bounds(31);
    assert!(n0 > 80.0 && f0.is_infinite() && n31 == 0.0 && f31 < 0.2);

    // 2. Full-pool least-visible eviction test (tiny 128 pool, spawn 300).
    let view = make_view(Vec3::new(0.0, 1.5, 6.0), Vec3::new(0.0, 1.0, 0.0), 320, 180, Vec3::new(0.4, 0.8, 0.3), [1.0; 3], [0.2; 3], 1.0);
    let mut tiny = GpuPoolFx::new(gpu, 128, Format::Rgba8Srgb).expect("tiny pool");
    let h_far = tiny.add_emitter(presets::smoke(), 1, false).unwrap();
    let mut far_d = presets::smoke();
    far_d.origin = Vec3::new(0.0, 0.0, -80.0);
    far_d.rate = 0.0;
    tiny.update_emitter(h_far, far_d, [1.0; 4], true);
    tiny.queue_burst(h_far, 128);
    gpu.now(|c| tiny.step(c, 1.0 / 60.0, &view)).unwrap();
    let h_near = tiny.add_emitter(presets::fire(), 2, false).unwrap();
    let mut near_d = presets::fire();
    near_d.rate = 0.0;
    tiny.update_emitter(h_near, near_d, [1.0; 4], true);
    tiny.queue_burst(h_near, 64);
    gpu.now(|c| tiny.step(c, 1.0 / 60.0, &view)).unwrap();
    let cnt = tiny.read_counters(gpu).unwrap();
    println!("Pool eviction test (cap=128): live={} evicted={}", cnt.live_count, cnt.evicted);
    assert!(cnt.evicted >= 32, "expected evictions when pool full, got {}", cnt.evicted);
    // O(1) remove emitter test.
    tiny.remove_emitter(h_far);
    gpu.now(|c| tiny.step(c, 1.0 / 60.0, &view)).unwrap();
    let cnt2 = tiny.read_counters(gpu).unwrap();
    assert!(cnt2.live_count <= 64, "removed emitter particles should drain immediately, got {}", cnt2.live_count);
    tiny.destroy(gpu);

    // 3. Benchmark: 200 emitters, 200,000 particles.
    let mut pool200 = GpuPoolFx::new(gpu, 200_000, Format::Rgba16f).expect("pool200");
    let mut handles = Vec::new();
    for i in 0..200 {
        let mut d = if i % 2 == 0 { presets::fire() } else { presets::smoke() };
        d.origin = Vec3::new((i % 20) as f32 * 1.8 - 17.0, 0.0, -((i / 20) as f32) * 2.5 - 3.0);
        d.rate = 0.0;
        let h = pool200.add_emitter(d, i as u64 + 1, false).unwrap();
        handles.push(h);
    }
    let parts200: Vec<PoolParticle> = (0..200_000u32).map(|i| {
        let ei = i % 200;
        let x = (ei % 20) as f32 * 1.8 - 17.0;
        let z = -((ei / 20) as f32) * 2.5 - 3.0;
        let meta = (ei & 0x3ff) | (1 << 10) | ((i.wrapping_mul(7919) & 0xffff) << 16);
        PoolParticle {
            pos_age: [x, (i % 50) as f32 * 0.05, z, (i % 60) as f32 * 0.015],
            vel_life: [0.0, 1.2, 0.0, 2.5],
            misc: [0.12, 0.0, 0.5, f32::from_bits(meta)],
        }
    }).collect();
    pool200.upload_particles(gpu, &parts200).unwrap();
    // Warmup + GPU timestamp median over 20 frames.
    let mut times200 = Vec::new();
    let img = gpu.image(&ImageDesc { width: 1280, height: 720, format: Format::Rgba16f, target: true, ..Default::default() }).unwrap();
    for it in 0..25 {
        let mut c = gpu.begin().unwrap();
        c.zone("pool200_step", |c| pool200.step(c, 1.0 / 60.0, &view)).unwrap();
        c.begin(&Pass { colors: &[Target::clear(&img, [0.0, 0.0, 0.0, 1.0])], ..Default::default() });
        c.zone("pool200_draw", |c| pool200.draw_all(c, &view)).unwrap();
        c.end();
        c.submit().unwrap();
        if it >= 5 {
            let mut step_ms = 0.0f32;
            let mut draw_ms = 0.0f32;
            for &(name, ms) in &gpu.timings().zones {
                if name == "pool200_step" { step_ms += ms; }
                if name == "pool200_draw" { draw_ms += ms; }
            }
            if step_ms > 0.0 { times200.push((step_ms, draw_ms)); }
        }
    }
    if !times200.is_empty() {
        times200.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mid = times200[times200.len() / 2];
        println!("RTX 4050 — 200 emitters / 200k particles (full-res): step+sort={:.3} ms  draw(1 call)={:.3} ms  total={:.3} ms",
            mid.0, mid.1, mid.0 + mid.1);
    }
    let mut times200h = Vec::new();
    for it in 0..25 {
        let mut c = gpu.begin().unwrap();
        c.zone("pool200h_step", |c| pool200.step(c, 1.0 / 60.0, &view)).unwrap();
        c.zone("pool200h_draw", |c| pool200.draw_all_half(c, &img, [1280, 720], 0, &view)).unwrap();
        c.submit().unwrap();
        if it >= 5 {
            let mut step_ms = 0.0f32;
            let mut draw_ms = 0.0f32;
            for &(name, ms) in &gpu.timings().zones {
                if name == "pool200h_step" { step_ms += ms; }
                if name == "pool200h_draw" { draw_ms += ms; }
            }
            if step_ms > 0.0 { times200h.push((step_ms, draw_ms)); }
        }
    }
    if !times200h.is_empty() {
        times200h.sort_by(|a, b| a.1.total_cmp(&b.1));
        let mid = times200h[times200h.len() / 2];
        println!("RTX 4050 — 200 emitters / 200k particles (half-res+merge): step+sort={:.3} ms  draw+merge={:.3} ms  total={:.3} ms",
            mid.0, mid.1, mid.0 + mid.1);
    }
    pool200.destroy(gpu);

    // 4. Benchmark: 1,000,000 particles.
    let mut pool1m = GpuPoolFx::new(gpu, 1_000_000, Format::Rgba16f).expect("pool1m");
    let mut d = presets::sparks();
    d.rate = 0.0;
    pool1m.add_emitter(d, 7, false).unwrap();
    let parts1m: Vec<PoolParticle> = (0..1_000_000u32).map(|i| {
        let meta = (1 << 10) | ((i.wrapping_mul(2654435761) & 0xffff) << 16);
        PoolParticle {
            pos_age: [((i % 100) as f32 - 50.0) * 0.25, ((i / 100) % 100) as f32 * 0.06, -((i / 10_000) as f32) * 0.3 - 4.0, (i % 60) as f32 * 0.01],
            vel_life: [0.1, 0.8, -0.1, 3.0],
            misc: [0.06, 0.0, 0.5, f32::from_bits(meta)],
        }
    }).collect();
    pool1m.upload_particles(gpu, &parts1m).unwrap();
    let mut times1m = Vec::new();
    for it in 0..25 {
        let t0 = Instant::now();
        let mut c = gpu.begin().unwrap();
        c.zone("pool1m_step", |c| pool1m.step(c, 1.0 / 60.0, &view)).unwrap();
        c.submit().unwrap();
        let _ = t0;
        if it >= 5 {
            for &(name, ms) in &gpu.timings().zones {
                if name == "pool1m_step" { times1m.push(ms); }
            }
        }
    }
    if !times1m.is_empty() {
        times1m.sort_by(|a: &f32, b: &f32| a.total_cmp(b));
        println!("RTX 4050 — 1M particles: step+sort median={:.3} ms (min={:.3} max={:.3})",
            times1m[times1m.len() / 2], times1m[0], times1m[times1m.len() - 1]);
    }
    gpu.destroy_image(&img);
    pool1m.destroy(gpu);

    // 5. Worst-case player stress: 10 explosions within 1 s, camera inside smoke @ 1920x1080.
    let img1080 = gpu.image(&ImageDesc { width: 1920, height: 1080, format: Format::Rgba16f, target: true, ..Default::default() }).unwrap();
    let v_in = make_view(Vec3::new(0.0, 1.4, 1.2), Vec3::new(0.0, 1.8, -4.0), 1920, 1080, Vec3::new(0.4, 0.8, 0.3), [1.2; 3], [0.25; 3], 1.5);
    let mut p_boom = GpuPoolFx::new(gpu, 50_000, Format::Rgba16f).expect("pool booms");
    let mut t_boom = Vec::new();
    let mut fired = 0usize;
    for tick in 0..60 {
        if tick % 5 == 0 && fired < 10 {
            let mut d = presets::explosion();
            let ang = fired as f32 * 0.628;
            d.origin = Vec3::new(ang.cos() * 2.4, 0.3, -1.8 + ang.sin() * 2.4);
            d.size = aero_fx::RangeF32::new(1.4, 2.8);
            p_boom.add_emitter(d, 100 + fired as u64, true).unwrap();
            fired += 1;
        }
        let mut c = gpu.begin().unwrap();
        c.zone("boom10_step", |c| p_boom.step(c, 1.0 / 60.0, &v_in)).unwrap();
        c.zone("boom10_draw", |c| p_boom.draw_all_half(c, &img1080, [1920, 1080], 0, &v_in)).unwrap();
        c.submit().unwrap();
        if tick >= 15 {
            let (mut s_ms, mut d_ms) = (0.0f32, 0.0f32);
            for &(name, ms) in &gpu.timings().zones {
                if name == "boom10_step" { s_ms += ms; }
                if name == "boom10_draw" { d_ms += ms; }
            }
            if d_ms > 0.0 { t_boom.push((s_ms, d_ms)); }
        }
    }
    if !t_boom.is_empty() {
        t_boom.sort_by(|a, b| (a.0 + a.1).total_cmp(&(b.0 + b.1)));
        let mid = t_boom[t_boom.len() / 2];
        let mx = t_boom[t_boom.len() - 1];
        println!("RTX 4050 — 10 explosions / 1 s, camera inside smoke @ 1080p: step={:.3} ms  draw+merge={:.3} ms  median_total={:.3} ms (max={:.3})",
            mid.0, mid.1, mid.0 + mid.1, mx.0 + mx.1);
    }
    gpu.destroy_image(&img1080);
    p_boom.destroy(gpu);
}

fn render_sheets(gpu: &mut Gpu) {
    let (cw, ch) = (256u32, 160u32);
    let target = gpu.image(&ImageDesc { width: cw, height: ch, format: Format::Rgba8Srgb, target: true, ..Default::default() }).unwrap();
    let moods: [(&str, [f32; 4], Vec3, [f32; 3], [f32; 3], f32); 3] = [
        ("day", [0.12, 0.22, 0.40, 1.0], Vec3::new(0.42, 0.55, -0.72), [1.3, 1.18, 0.96], [0.22, 0.28, 0.38], 1.15),
        ("night", [0.010, 0.016, 0.038, 1.0], Vec3::new(-0.3, 0.65, -0.5), [0.20, 0.26, 0.46], [0.03, 0.04, 0.09], 1.35),
        ("bright", [0.62, 0.74, 0.90, 1.0], Vec3::new(0.2, 0.80, -0.55), [1.9, 1.78, 1.62], [0.50, 0.58, 0.68], 1.25),
    ];
    let moments = [0.08f32, 0.28, 0.55, 0.95, 1.45];
    let kinds = ["fire_smoke", "dust", "water_splash", "magic", "lightning", "ribbon", "explosion"];

    for (mood_name, bg, ldir, lcol, amb, gain) in moods {
        let mut sheet = vec![0u8; (cw * 5 * ch * kinds.len() as u32 * 4) as usize];
        let view = make_view(Vec3::new(0.0, 1.5, 5.4), Vec3::new(0.0, 0.9, 0.0), cw, ch, ldir, lcol, amb, gain);
        for (row_i, &kind) in kinds.iter().enumerate() {
            let mut pool = GpuPoolFx::new(gpu, 4096, Format::Rgba8Srgb).unwrap();
            match kind {
                "fire_smoke" => {
                    let mut f = presets::fire(); f.origin = Vec3::new(0.0, 0.05, 0.0); f.rate = 95.0;
                    let mut sm = presets::smoke(); sm.origin = Vec3::new(0.0, 0.55, -0.15); sm.rate = 42.0;
                    let mut sp = presets::sparks(); sp.origin = Vec3::new(0.0, 0.25, 0.0); sp.rate = 30.0;
                    pool.add_emitter(f, 1, false).unwrap();
                    pool.add_emitter(sm, 2, false).unwrap();
                    pool.add_emitter(sp, 3, false).unwrap();
                }
                "dust" => {
                    let mut d = presets::dust();
                    d.origin = Vec3::new(0.0, 0.95, 0.0);
                    d.rate = 140.0;
                    d.size = aero_fx::RangeF32::new(0.07, 0.16);
                    pool.add_emitter(d, 4, false).unwrap();
                }
                "water_splash" => {
                    let mut d = presets::water_splash();
                    d.origin = Vec3::new(0.0, 0.2, 0.0);
                    d.size = aero_fx::RangeF32::new(0.14, 0.30);
                    let h = pool.add_emitter(d, 5, false).unwrap();
                    pool.queue_burst(h, 90);
                }
                "magic" => {
                    let mut d = presets::magic();
                    d.origin = Vec3::new(0.0, 0.9, 0.0);
                    d.rate = 90.0;
                    d.size = aero_fx::RangeF32::new(0.22, 0.48);
                    pool.add_emitter(d, 6, false).unwrap();
                }
                "explosion" => {
                    let mut d = presets::explosion();
                    d.origin = Vec3::new(0.0, 0.85, 0.0);
                    d.size = aero_fx::RangeF32::new(0.32, 0.62);
                    d.speed = aero_fx::RangeF32::new(1.0, 3.2);
                    let h = pool.add_emitter(d, 7, false).unwrap();
                    pool.queue_burst(h, 42);
                }
                _ => {}
            }
            let mut sim_t = 0.0f32;
            for (col_i, &target_t) in moments.iter().enumerate() {
                while sim_t < target_t {
                    let dt = (target_t - sim_t).min(1.0 / 60.0);
                    gpu.now(|c| pool.step(c, dt, &view)).unwrap();
                    sim_t += dt;
                }
                gpu.now(|c| {
                    c.begin(&Pass { colors: &[Target::clear(&target, bg)], ..Default::default() });
                    if kind == "lightning" {
                        let b = BeamDesc {
                            start: Vec3::new(-1.5, 2.0, 0.0),
                            end: Vec3::new(1.5, 0.05, 0.0),
                            segments: 12,
                            width: 0.08,
                            jitter: 0.42,
                            color: Vec4::new(0.45, 0.78, 1.0, 1.0),
                        };
                        pool.draw_beam(c, &b, &view, 10 + col_i as u64, sim_t)?;
                    } else if kind == "ribbon" {
                        let pts: Vec<RibbonPoint> = (0..18).map(|k| {
                            let u = k as f32 / 17.0;
                            let ang = sim_t * 3.8 - u * 2.8;
                            RibbonPoint {
                                pos: Vec3::new(ang.cos() * 1.15, 0.9 + (ang * 1.7).sin() * 0.45, ang.sin() * 0.4),
                                age: u * 0.8,
                                width: 0.26,
                            }
                        }).collect();
                        let rd = RibbonDesc {
                            max_points: 24,
                            min_distance: 0.04,
                            width: aero_fx::CurveF32::linear(1.0, 0.05),
                            color: aero_fx::CurveColor::linear(
                                Vec4::new(0.25, 0.85, 1.0, 0.95),
                                Vec4::new(0.10, 0.35, 1.0, 0.0),
                            ),
                        };
                        pool.draw_ribbon(c, &pts, &rd, &view, sim_t)?;
                    } else {
                        pool.draw_all(c, &view)?;
                    }
                    c.end();
                    Ok(())
                }).unwrap();
                let px = read_rgba(gpu, &target);
                blit(&mut sheet, cw * 5, col_i as u32 * cw, row_i as u32 * ch, &px, cw, ch);
            }
            pool.destroy(gpu);
        }
        let png = encode_png_rgba8(&RgbaImage { width: cw * 5, height: ch * kinds.len() as u32, pixels: sheet }).unwrap();
        fs::write(out_dir().join(format!("fx_{mood_name}.png")), png).unwrap();
    }
    gpu.destroy_image(&target);
    println!("Wrote fx_day.png, fx_night.png, fx_bright.png to target/effects/out/");
}

fn main() {
    let mut gpu = Gpu::new(&Options { prefer: Prefer::Fast, validate: false, ..Default::default() }).expect("gpu");
    bench_pool(&mut gpu);
    render_sheets(&mut gpu);
}
