//! Renders all 12 `aero-fx` presets at 3 moments, ribbons/beams, depth collision, and 1M benchmark.
use aero_codec::{encode_png_rgba8, RgbaImage};
use aero_fx::gpu_fx::{make_fx_view, sample_ribbon_arc, GpuEmitter, GpuFxSystem};
use aero_fx::gpu_types::FxView;
use aero_fx::{
    presets, BeamDesc, CurveColor, CurveF32, EmitShape, EmitterDesc, GpuParticle, ParticlePool,
    RangeF32, RibbonDesc, SubEmitter, SubTrigger,
};
use aero_gpu::{Format, Gpu, Image, ImageDesc, Memory, Options, Pass, Prefer, Target};
use aero_math::{Vec3, Vec4};
use std::fs;
use std::path::PathBuf;

fn out_dir() -> PathBuf {
    let dir = PathBuf::from("target/interface/out");
    let _ = fs::create_dir_all(&dir);
    dir
}

fn read_rgba(gpu: &mut Gpu, img: &Image) -> Vec<u8> {
    let [w, h] = img.size();
    let bytes = (w * h * 4) as u64;
    let rb = gpu.buffer(bytes, Memory::Readback).expect("readback");
    gpu.now(|c| {
        c.read_image(img, &rb);
        Ok(())
    })
    .expect("read image");
    let out = rb.read::<u8>(0, bytes as usize);
    gpu.destroy_buffer(&rb);
    out
}

fn save_png(name: &str, w: u32, h: u32, pixels: Vec<u8>) {
    let path = out_dir().join(name);
    let png = encode_png_rgba8(&RgbaImage { width: w, height: h, pixels }).expect("encode png");
    fs::write(&path, png).expect("write png");
}

fn blit_into_sheet(sheet: &mut [u8], sw: u32, dst_x: u32, dst_y: u32, src: &[u8], w: u32, h: u32) {
    for y in 0..h {
        let s = (y * w * 4) as usize;
        let d = (((dst_y + y) * sw + dst_x) * 4) as usize;
        sheet[d..d + (w * 4) as usize].copy_from_slice(&src[s..s + (w * 4) as usize]);
    }
}

fn preset_camera(name: &str, w: u32, h: u32) -> (Vec3, FxView) {
    let (eye, target, origin) = match name {
        "rain" => (Vec3::new(0.0, 0.2, 13.0), Vec3::new(0.0, -0.5, 0.0), Vec3::new(0.0, 2.2, 0.0)),
        "snow" => (Vec3::new(0.0, 0.2, 11.5), Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.8, 0.0)),
        "leaves" => (Vec3::new(0.0, 0.2, 10.0), Vec3::new(0.0, -0.1, 0.0), Vec3::new(0.0, 0.9, 0.0)),
        "dust" => (Vec3::new(0.0, 0.4, 7.0), Vec3::new(0.0, 0.2, 0.0), Vec3::new(0.0, 0.2, 0.0)),
        "explosion" => (Vec3::new(0.0, 1.0, 9.5), Vec3::new(0.0, 0.6, 0.0), Vec3::new(0.0, 0.3, 0.0)),
        "smoke" => (Vec3::new(0.0, 2.4, 9.0), Vec3::new(0.0, 2.2, 0.0), Vec3::new(0.0, 0.2, 0.0)),
        "portal" => (Vec3::new(0.0, 0.0, 6.2), Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 0.0)),
        "sparks" => (Vec3::new(0.0, 1.5, 7.5), Vec3::new(0.0, 1.1, 0.0), Vec3::new(0.0, 0.0, 0.0)),
        "water_splash" => (Vec3::new(0.0, 1.6, 6.8), Vec3::new(0.0, 0.8, 0.0), Vec3::new(0.0, 0.0, 0.0)),
        _ => (Vec3::new(0.0, 1.2, 5.6), Vec3::new(0.0, 0.9, 0.0), Vec3::new(0.0, 0.0, 0.0)),
    };
    let view = make_fx_view(eye, target, 0.85, w as f32 / h as f32, 0.1, [w, h], 0);
    (origin, view)
}

fn preset_moments(name: &str) -> [usize; 3] {
    match name {
        "explosion" => [4, 22, 58],
        "blood_free_hit" => [3, 10, 22],
        "water_splash" => [5, 18, 38],
        "rain" => [18, 42, 72],
        "snow" => [35, 85, 140],
        "smoke" => [24, 60, 110],
        "dust" => [25, 65, 120],
        "leaves" => [30, 85, 145],
        _ => [12, 34, 68],
    }
}

fn run_depth_collision_check(gpu: &mut Gpu, sys: &GpuFxSystem) {
    let (w, h) = (256u32, 256u32);
    // Synthetic reversed-Z floor plane depth buffer: close wall at bottom half (`z = 0.25`).
    let depth_img = gpu
        .image(&ImageDesc { width: w, height: h, format: Format::R32f, ..Default::default() })
        .expect("depth img");
    let mut view = make_fx_view(Vec3::new(0.0, 2.0, 6.0), Vec3::new(0.0, 0.0, 0.0), 0.9, 1.0, 0.1, [w, h], depth_img.texture);
    view.depth_thickness = 1.5;

    // Bake exact plane y = 0 reversed-Z depths into the R32f depth image.
    let mut zbytes = Vec::with_capacity((w * h * 4) as usize);
    for py in 0..h {
        let v = (py as f32 + 0.5) / h as f32;
        for px in 0..w {
            let u = (px as f32 + 0.5) / w as f32;
            let ndc = [u * 2.0 - 1.0, v * 2.0 - 1.0];
            let unp = |z: f32| -> Vec3 {
                let m = view.inv_view_proj;
                let wx = m[0][0] * ndc[0] + m[1][0] * ndc[1] + m[2][0] * z + m[3][0];
                let wy = m[0][1] * ndc[0] + m[1][1] * ndc[1] + m[2][1] * z + m[3][1];
                let wz = m[0][2] * ndc[0] + m[1][2] * ndc[1] + m[2][2] * z + m[3][2];
                let ww = m[0][3] * ndc[0] + m[1][3] * ndc[1] + m[2][3] * z + m[3][3];
                Vec3::new(wx / ww, wy / ww, wz / ww)
            };
            let p0 = unp(0.9);
            let p1 = unp(0.01);
            let dy = p1.y - p0.y;
            let z_hit = if dy.abs() > 1e-5 {
                let t = -p0.y / dy;
                if t > 0.0 && t < 1.0 {
                    let hp = p0 + (p1 - p0) * t;
                    let m = view.view_proj;
                    let cz = m[0][2] * hp.x + m[1][2] * hp.y + m[2][2] * hp.z + m[3][2];
                    let cw = m[0][3] * hp.x + m[1][3] * hp.y + m[2][3] * hp.z + m[3][3];
                    if cw > 1e-4 { (cz / cw).clamp(0.0, 1.0) } else { 0.0 }
                } else {
                    0.0
                }
            } else {
                0.0
            };
            zbytes.extend_from_slice(&z_hit.to_le_bytes());
        }
    }
    gpu.now(|c| c.write_image(&depth_img, 0, 0, &zbytes)).expect("write depth");

    let mut desc = EmitterDesc {
        name: "sparks".into(),
        max_particles: 32,
        rate: 0.0,
        gravity: Vec3::new(0.0, -9.81, 0.0),
        bounce: 0.8,
        friction: 0.1,
        life: RangeF32::fixed(2.0),
        sub_emitters: vec![SubEmitter { trigger: SubTrigger::OnCollision, emitter_index: 1, count: 2 }],
        ..EmitterDesc::default()
    };
    let mut em = GpuEmitter::new(gpu, desc.clone(), 1, true).expect("collide em");
    let seed_p: Vec<GpuParticle> = (0..16)
        .map(|i| GpuParticle {
            pos_age: [(i as f32 - 7.5) * 0.15, 0.08, 0.0, 0.0],
            vel_life: [0.0, -8.0, 0.0, 2.0],
            misc: [0.1, 0.0, 0.0, 0.0],
        })
        .collect();
    em.upload_particles(gpu, &seed_p).expect("upload");
    gpu.now(|c| em.step(c, sys, 0.025, &view)).expect("step collide");
    let after = em.read_particles(gpu, 16).expect("read");
    let evs = em.read_sub_events(gpu).expect("read evs");
    let bounced = after.iter().filter(|p| p.vel_life[1] > 0.0).count();
    println!("Depth collision check: {bounced}/16 bounced upward, {} OnCollision sub-events", evs.len());
    assert!(bounced >= 12, "expected particles to bounce off reversed-Z depth floor");
    assert!(!evs.is_empty(), "expected OnCollision sub-emitter events");

    // Also run CPU parity check on free-flight forces/attractor/drag/spin.
    desc.shape = EmitShape::Point;
    desc.sub_emitters.clear();
    let mut cpu = ParticlePool::new(desc.clone(), 77);
    cpu.fill_all();
    let packed = aero_fx::pack_particles(&cpu);
    let mut gp = GpuEmitter::new(gpu, desc, 77, false).expect("parity em");
    gp.upload_particles(gpu, &packed).expect("upload parity");
    gpu.now(|c| gp.step_sim_only(c, sys, 1.0 / 60.0, &FxView::default())).expect("sim parity");
    let g_after = gp.read_particles(gpu, cpu.count).expect("read parity");
    cpu.step(1.0 / 60.0, Vec3::ZERO, None);
    let mut max_err = 0.0f32;
    for i in 0..cpu.count {
        let e = (cpu.py[i] - g_after[i].pos_age[1]).abs();
        max_err = max_err.max(e);
    }
    println!("CPU vs GPU sim parity max pos error: {max_err:.6}");
    assert!(max_err < 1e-3);

    em.destroy(gpu);
    gp.destroy(gpu);
    gpu.destroy_image(&depth_img);
}

fn bench_1m(gpu: &mut Gpu, sys: &GpuFxSystem) {
    let n = 1_000_000usize;
    let desc = EmitterDesc {
        name: "bench1m".into(),
        max_particles: n,
        rate: 0.0,
        gravity: Vec3::new(0.0, -9.81, 0.0),
        wind: Vec3::new(1.0, 0.0, 0.2),
        drag: 0.2,
        turbulence_strength: 1.5,
        turbulence_scale: 0.35,
        life: RangeF32::fixed(100.0),
        attractors: vec![aero_fx::Attractor { pos: Vec3::new(0.0, 2.0, 0.0), strength: 4.0, radius: 50.0 }],
        ..EmitterDesc::default()
    };
    let mut em = GpuEmitter::new(gpu, desc, 123, false).expect("1M emitter");
    // Seed 1M particles directly on GPU in one upload chunk.
    let mut batch = Vec::with_capacity(n);
    for i in 0..n {
        let f = i as f32 * 0.001;
        batch.push(GpuParticle {
            pos_age: [(f.sin() * 10.0), (f.cos() * 5.0), ((f * 0.3).sin() * 10.0), 0.1],
            vel_life: [0.5, 1.0, -0.3, 100.0],
            misc: [0.05, 0.0, 1.0, f32::from_bits(i as u32)],
        });
    }
    em.upload_particles(gpu, &batch).expect("upload 1M");
    let view = FxView::default();
    let mut samples = Vec::new();
    for i in 0..14 {
        gpu.now(|c| {
            c.zone("fx_sim_1m", |c| em.step_sim_only(c, sys, 1.0 / 60.0, &view))
        })
        .expect("bench 1M");
        if i >= 4 {
            for z in &gpu.timings().zones {
                if z.0 == "fx_sim_1m" {
                    samples.push(z.1);
                }
            }
        }
    }
    samples.sort_by(|a, b| a.total_cmp(b));
    let med = samples.get(samples.len() / 2).copied().unwrap_or(0.0);
    println!("1,000,000 particles GPU sim (gravity+wind+drag+attractor+turbulence): median={med:.3} ms  samples={samples:.3?}");
    em.destroy(gpu);
}

fn main() {
    let mut gpu = Gpu::new(&Options { prefer: Prefer::Fast, validate: false, ..Default::default() })
        .expect("open GPU");
    println!("aero-fx GPU showcase on {}", gpu.name);
    let sys = GpuFxSystem::new(&mut gpu, Format::Rgba8Srgb).expect("init GpuFxSystem");

    run_depth_collision_check(&mut gpu, &sys);
    bench_1m(&mut gpu, &sys);

    // Render all 12 presets at 3 moments (320x240 each), save contact sheets + closeups.
    let (cw, ch) = (320u32, 240u32);
    let target = gpu
        .image(&ImageDesc { width: cw, height: ch, format: Format::Rgba8Srgb, target: true, ..Default::default() })
        .expect("preset target");
    let names = presets::all_preset_names();
    let mut sheet_a = vec![0u8; ((cw * 3) * (ch * 6) * 4) as usize];
    let mut sheet_b = vec![0u8; ((cw * 3) * (ch * 6) * 4) as usize];

    for (pi, &name) in names.iter().enumerate() {
        let mut desc = presets::by_name(name).expect("preset");
        let (origin, view) = preset_camera(name, cw, ch);
        desc.origin = origin;
        // Boost particle visibility slightly for small thumbnail previews where needed.
        if name == "sparks" || name == "rain" || name == "blood_free_hit" {
            desc.rate *= 2.0;
        }
        let mut em = GpuEmitter::new(&mut gpu, desc, 100 + pi as u64, false).expect("preset em");
        let moments = preset_moments(name);
        let max_step = moments[2];
        let mut m_idx = 0usize;
        for step in 1..=max_step {
            gpu.now(|c| {
                em.step(c, &sys, 1.0 / 60.0, &view)?;
                if step == moments[m_idx] {
                    let bg = match name {
                        "snow" | "rain" => [0.05, 0.08, 0.14, 1.0],
                        "water_splash" => [0.03, 0.08, 0.12, 1.0],
                        "leaves" => [0.07, 0.09, 0.12, 1.0],
                        "smoke" | "dust" => [0.09, 0.11, 0.15, 1.0],
                        _ => [0.02, 0.025, 0.045, 1.0],
                    };
                    c.begin(&Pass { colors: &[Target::clear(&target, bg)], ..Default::default() });
                    sys.draw_emitter(c, &em, &view)?;
                    c.end();
                }
                Ok(())
            })
            .expect("preset step");
            if step == moments[m_idx] {
                let px = read_rgba(&mut gpu, &target);
                save_png(&format!("fx_{name}_{m_idx}.png"), cw, ch, px.clone());
                let (sheet, row) = if pi < 6 { (&mut sheet_a, pi as u32) } else { (&mut sheet_b, (pi - 6) as u32) };
                blit_into_sheet(sheet, cw * 3, (m_idx as u32) * cw, row * ch, &px, cw, ch);
                m_idx += 1;
                if m_idx >= 3 {
                    break;
                }
            }
        }
        em.destroy(&mut gpu);
    }
    save_png("fx_sheet_1.png", cw * 3, ch * 6, sheet_a);
    save_png("fx_sheet_2.png", cw * 3, ch * 6, sheet_b);

    // Render ribbons & glowing lightning/laser beams showcase (960x540).
    let (rw, rh) = (960u32, 540u32);
    let rtarget = gpu
        .image(&ImageDesc { width: rw, height: rh, format: Format::Rgba8Srgb, target: true, ..Default::default() })
        .expect("ribbon target");
    let rview = make_fx_view(Vec3::new(0.0, 0.5, 6.2), Vec3::new(0.0, 0.0, 0.0), 0.85, rw as f32 / rh as f32, 0.1, [rw, rh], 0);
    let rib_a = sample_ribbon_arc(Vec3::new(-1.8, 0.1, 0.0), 1.4, 48, 0.22);
    let rib_b = sample_ribbon_arc(Vec3::new(1.8, -0.1, -0.2), 1.2, 48, 0.18);
    let rib_desc = RibbonDesc {
        max_points: 48,
        min_distance: 0.02,
        width: CurveF32::linear(1.2, 0.1),
        color: CurveColor::linear(Vec4::new(0.25, 0.85, 1.0, 0.95), Vec4::new(0.85, 0.2, 1.0, 0.1)),
    };
    let rib_desc2 = RibbonDesc {
        max_points: 48,
        min_distance: 0.02,
        width: CurveF32::linear(1.1, 0.15),
        color: CurveColor::linear(Vec4::new(1.0, 0.65, 0.15, 0.95), Vec4::new(1.0, 0.15, 0.05, 0.05)),
    };
    let lightning = BeamDesc {
        start: Vec3::new(-3.2, 1.35, 0.0),
        end: Vec3::new(3.2, 1.05, 0.0),
        segments: 20,
        width: 0.07,
        jitter: 0.24,
        color: Vec4::new(0.35, 0.78, 1.0, 1.0),
    };
    let fork = BeamDesc {
        start: Vec3::new(-0.3, 1.3, 0.0),
        end: Vec3::new(1.8, 0.2, 0.2),
        segments: 12,
        width: 0.045,
        jitter: 0.16,
        color: Vec4::new(0.55, 0.85, 1.0, 0.85),
    };
    let laser = BeamDesc {
        start: Vec3::new(-3.2, -1.25, 0.0),
        end: Vec3::new(3.2, -1.25, 0.0),
        segments: 4,
        width: 0.09,
        jitter: 0.0,
        color: Vec4::new(1.0, 0.22, 0.38, 1.0),
    };
    gpu.now(|c| {
        c.begin(&Pass { colors: &[Target::clear(&rtarget, [0.018, 0.022, 0.045, 1.0])], ..Default::default() });
        sys.draw_ribbon(c, &rib_a, &rib_desc, &rview, 1.0)?;
        sys.draw_ribbon(c, &rib_b, &rib_desc2, &rview, 1.4)?;
        sys.draw_beam(c, &lightning, &rview, 7, 1.0)?;
        sys.draw_beam(c, &fork, &rview, 19, 1.0)?;
        sys.draw_beam(c, &laser, &rview, 3, 2.0)?;
        c.end();
        Ok(())
    })
    .expect("ribbons & beams");
    save_png("fx_ribbons_beams.png", rw, rh, read_rgba(&mut gpu, &rtarget));

    gpu.destroy_image(&target);
    gpu.destroy_image(&rtarget);
    sys.destroy(&mut gpu);
    println!("Wrote preset sheets + 36 preset PNGs + fx_ribbons_beams.png to target/interface/out/");
}
