//! Compares `aero-shader` vs `.aero/borrowed/usr/bin/glslang -Os` (word counts + RTX 4050 pass times).
use aero_gpu::{
    Commands, ComputeDesc, Format, Gpu, ImageDesc, Memory, Options, Pipeline, Prefer, Shader, Stage,
};
use aero_math::{Mat4, Vec2, Vec3, Vec4};
use aero_shader::{compile, Options as ShOpts, Stage as ShStage};

#[repr(C)] #[derive(Clone, Copy, Default)]
struct MaterialData { color: Vec4, shine: Vec3, glow: f32, roughness: f32, metal: f32, clear: f32, cutoff: f32, repeat: Vec2, images: [u32; 4], flags: u32, pad: u32 }
#[repr(C)] #[derive(Clone, Copy, Default)]
struct LightData { position: Vec3, reach: f32, color: Vec3, size: f32, forward: Vec3, cone: f32 }
#[repr(C)] #[derive(Clone, Copy, Default)]
struct TracedImages { lamps: u32, lamps_whole: u32, mirror: u32, fog: u32, gathered: u32, gathered_lean: u32, sun_seen: u32, pad: u32 }
#[repr(C)] #[derive(Clone, Copy, Default)]
struct Images { visible: u32, depth: u32, pyramid: u32, pyramid_mips: u32, color: u32, normal: u32, motion: u32, light: u32, history: u32, sky: u32, shadows: u32, bloom: u32, dark: u32, glow: u32, resolved: u32, noise: u32 }
#[repr(C)] #[derive(Clone, Copy, Default)]
struct LookData { bloom: f32, contrast: f32, saturation: f32, warmth: f32, vignette: f32, grain: f32, fade: f32, flat_height: f32 }
#[repr(C)] #[derive(Clone, Copy)]
struct FrameData {
    matrix: Mat4, inverse_matrix: Mat4, steady: Mat4, steady_before: Mat4,
    eye: Vec3, near: f32, sun: Vec3, sun_size: f32, sun_color: Vec3, sky_light: f32,
    fog_color: Vec3, fog: f32, size: Vec2, output_size: Vec2, jitter: Vec2, jitter_before: Vec2,
    time: f32, exposure: f32, clouds: f32, number: u32, light_count: u32, chunk_count: u32,
    flags: u32, most_clusters: u32, cascades: [Vec4; 4],
    meshes: u64, instances: u64, materials: u64, lights: u64, chunks: u64, views: u64,
    images: Images, look: LookData, meter: u64, rays: u64, cells: u64, probes: u64,
    spans: u64, wanted: u64, traced: TracedImages, size_before: Vec2, airs: u64, air_count: u32, pad: u32,
}
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn inc(path: &str, _: &str, _: bool) -> Result<String, String> {
    if path.contains("..") || path.starts_with('/') {
        return Err(format!("bad include {path}"));
    }
    fs::read_to_string(Path::new("shaders").join(path)).map_err(|e| format!("{path}: {e}"))
}

fn glslang_compile(path: &Path, stage: &str, out_dir: &Path, name: &str, opt: bool) -> Result<Vec<u32>, String> {
    let raw = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut lines = raw.lines();
    let first = lines.next().unwrap_or("#version 460");
    let patched = format!(
        "{first}\n#extension GL_GOOGLE_include_directive : require\n{}",
        lines.collect::<Vec<_>>().join("\n")
    );
    let src_p = out_dir.join(format!("{name}.glsl"));
    let spv_p = out_dir.join(format!("{name}.{}.spv", if opt { "os" } else { "o0" }));
    fs::write(&src_p, patched).map_err(|e| e.to_string())?;
    let mut cmd = Command::new(".aero/borrowed/usr/bin/glslang");
    cmd.arg("-V").arg("--target-env").arg("vulkan1.3").arg("-Ishaders");
    if opt {
        cmd.arg("-Os");
    }
    cmd.arg("-S").arg(stage).arg(&src_p).arg("-o").arg(&spv_p);
    let st = cmd.output().map_err(|e| e.to_string())?;
    if !st.status.success() {
        return Err(String::from_utf8_lossy(&st.stderr).into_owned());
    }
    let bytes = fs::read(&spv_p).map_err(|e| e.to_string())?;
    Ok(bytes.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect())
}

fn spirv_opt_os(in_spv: &[u32], out_dir: &Path, name: &str) -> Option<Vec<u32>> {
    let inp = out_dir.join(format!("{name}.in.spv"));
    let outp = out_dir.join(format!("{name}.opt.spv"));
    let bytes: Vec<u8> = in_spv.iter().flat_map(|w| w.to_le_bytes()).collect();
    fs::write(&inp, bytes).ok()?;
    let st = Command::new(".aero/borrowed/usr/bin/spirv-opt")
        .arg("-Os")
        .arg(&inp)
        .arg("-o")
        .arg(&outp)
        .output()
        .ok()?;
    if !st.status.success() {
        return None;
    }
    let out_b = fs::read(&outp).ok()?;
    Some(out_b.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect())
}

fn stage_of(name: &str) -> (ShStage, &'static str) {
    if name.ends_with(".comp") { (ShStage::Compute, "comp") }
    else if name.ends_with(".frag") { (ShStage::Fragment, "frag") }
    else if name.ends_with(".vert") { (ShStage::Vertex, "vert") }
    else if name.ends_with(".mesh") { (ShStage::Mesh, "mesh") }
    else { (ShStage::Task, "task") }
}

fn time_pair(
    gpu: &mut Gpu,
    name: &'static str,
    pa: Pipeline,
    pb: Pipeline,
    record: impl Fn(&mut Commands, Pipeline),
) -> (f32, f32) {
    let mut ta = Vec::new();
    let mut tb = Vec::new();
    for it in 0..80 {
        let mut c = gpu.begin().unwrap();
        if it % 2 == 0 {
            c.zone("A", |c| { record(c, pa); Ok::<(), String>(()) }).unwrap();
            c.barrier(Commands::COMPUTE, Commands::COMPUTE);
            c.zone("B", |c| { record(c, pb); Ok::<(), String>(()) }).unwrap();
        } else {
            c.zone("B", |c| { record(c, pb); Ok::<(), String>(()) }).unwrap();
            c.barrier(Commands::COMPUTE, Commands::COMPUTE);
            c.zone("A", |c| { record(c, pa); Ok::<(), String>(()) }).unwrap();
        }
        c.submit().unwrap();
        if it >= 20 {
            for &(zn, ms) in &gpu.timings().zones {
                if zn == "A" { ta.push(ms); }
                if zn == "B" { tb.push(ms); }
            }
        }
    }
    ta.sort_by(f32::total_cmp);
    tb.sort_by(f32::total_cmp);
    let ma = ta[ta.len() / 2];
    let mb = tb[tb.len() / 2];
    let _ = name;
    (ma, mb)
}

fn main() {
    let tmp = PathBuf::from("target/interface/spv_bench");
    let _ = fs::create_dir_all(&tmp);
    let passes = [
        "render/sky.comp",
        "render/half.comp",
        "render/pyramid.comp",
        "render/dark.comp",
        "render/light.comp",
        "render/steady.comp",
        "render/bloom.comp",
        "render/finish.comp",
        "render/surface.comp",
    ];
    let mut gpu = Gpu::new(&Options { prefer: Prefer::Fast, validate: false, ..Default::default() }).expect("gpu");
    let (w, h) = (1280u32, 720u32);
    let color = gpu.image(&ImageDesc { width: w, height: h, format: Format::Rgba16f, ..Default::default() }).unwrap();
    let normal = gpu.image(&ImageDesc { width: w, height: h, format: Format::Rgba16f, ..Default::default() }).unwrap();
    let motion = gpu.image(&ImageDesc { width: w, height: h, format: Format::Rgba16f, ..Default::default() }).unwrap();
    let light = gpu.image(&ImageDesc { width: w, height: h, format: Format::Rgba16f, ..Default::default() }).unwrap();
    let dark = gpu.image(&ImageDesc { width: w, height: h, format: Format::Rgba16f, ..Default::default() }).unwrap();
    let glow = gpu.image(&ImageDesc { width: w, height: h, format: Format::Rgba16f, ..Default::default() }).unwrap();
    let history = gpu.image(&ImageDesc { width: w, height: h, format: Format::Rgba16f, ..Default::default() }).unwrap();
    let next = gpu.image(&ImageDesc { width: w, height: h, format: Format::Rgba16f, ..Default::default() }).unwrap();
    let out_img = gpu.image(&ImageDesc { width: w, height: h, format: Format::Rgba8, ..Default::default() }).unwrap();
    let vis = gpu.image(&ImageDesc { width: w, height: h, format: Format::Rg32u, ..Default::default() }).unwrap();
    let depth = gpu.image(&ImageDesc { width: w, height: h, format: Format::Depth, target: true, ..Default::default() }).unwrap();
    let pyr = gpu.image(&ImageDesc { width: w / 2, height: h / 2, mips: 6, format: Format::R32f, ..Default::default() }).unwrap();
    let bloom = gpu.image(&ImageDesc { width: w / 2, height: h / 2, mips: 6, format: Format::Rgba16f, ..Default::default() }).unwrap();
    let sky = gpu.image(&ImageDesc { width: 256, height: 128, mips: 7, format: Format::Rgba16f, ..Default::default() }).unwrap();
    let shad = gpu.image(&ImageDesc { width: 2048, height: 2048, format: Format::Depth, target: true, ..Default::default() }).unwrap();
    let meter = gpu.buffer(64, Memory::Gpu).unwrap();
    let lights_data: Vec<LightData> = (0..16)
        .map(|i| LightData {
            position: Vec3::new((i as f32 - 8.0) * 1.5, 2.5, -4.0),
            reach: 12.0,
            color: Vec3::new(3.0, 2.4, 1.8),
            size: 0.25,
            forward: Vec3::new(0.0, -1.0, 0.0),
            cone: -1.0,
        })
        .collect();
    let mat_data = [MaterialData { color: Vec4::new(0.6, 0.5, 0.4, 1.0), roughness: 0.45, ..Default::default() }];
    let mats_buf = gpu.buffer(std::mem::size_of::<MaterialData>() as u64, Memory::Gpu).unwrap();
    let lights_buf = gpu.buffer((16 * std::mem::size_of::<LightData>()) as u64, Memory::Gpu).unwrap();
    let frame_buf = gpu.buffer(std::mem::size_of::<FrameData>() as u64, Memory::Gpu).unwrap();
    let view = Mat4::perspective(0.85, w as f32 / h as f32, 0.05);
    let fd = FrameData {
        matrix: view,
        inverse_matrix: view.inverse(),
        steady: view,
        steady_before: view,
        eye: Vec3::new(0.0, 1.6, 5.0),
        near: 0.05,
        sun: Vec3::new(0.5, 0.72, 0.48).normalize(),
        sun_size: 0.012,
        sun_color: Vec3::new(18.0, 17.0, 15.0),
        sky_light: 1.0,
        fog_color: Vec3::new(0.5, 0.6, 0.75),
        fog: 0.004,
        size: Vec2::new(w as f32, h as f32),
        output_size: Vec2::new(w as f32, h as f32),
        jitter: Vec2::ZERO,
        jitter_before: Vec2::ZERO,
        time: 1.2,
        exposure: 1.0,
        clouds: 0.45,
        number: 5,
        light_count: 16,
        chunk_count: 0,
        flags: 0,
        most_clusters: 4096,
        cascades: [Vec4::new(10.0, 10.0, 0.0, 0.0); 4],
        meshes: 0,
        instances: 0,
        materials: mats_buf.address,
        lights: lights_buf.address,
        chunks: 0,
        views: 0,
        images: Images {
            visible: vis.texture,
            depth: depth.texture,
            pyramid: pyr.texture,
            pyramid_mips: 6,
            color: color.texture,
            normal: normal.texture,
            motion: motion.texture,
            light: light.texture,
            history: history.texture,
            sky: sky.texture,
            shadows: shad.texture,
            bloom: bloom.texture,
            dark: dark.texture,
            glow: glow.texture,
            resolved: next.texture,
            noise: 0,
        },
        look: LookData { bloom: 0.15, contrast: 1.0, saturation: 1.0, warmth: 0.0, vignette: 0.15, grain: 0.0, fade: 0.0, flat_height: 0.0 },
        meter: meter.address,
        rays: 0, cells: 0, probes: 0, spans: 0, wanted: 0,
        traced: TracedImages::default(),
        size_before: Vec2::new(w as f32, h as f32),
        airs: 0, air_count: 0, pad: 0,
    };
    let white_rgba: Vec<u16> = (0..(w * h * 4)).map(|_| 0x3800u16).collect();
    let vis_zero = vec![0u32; (w * h * 2) as usize];
    gpu.now(|c| {
        let s1 = c.room(std::mem::size_of::<MaterialData>() as u64)?;
        s1.write(0, &mat_data);
        c.copy(&s1, &mats_buf, 0);
        let s2 = c.room((16 * std::mem::size_of::<LightData>()) as u64)?;
        s2.write(0, &lights_data);
        c.copy(&s2, &lights_buf, 0);
        let s3 = c.room(std::mem::size_of::<FrameData>() as u64)?;
        s3.write(0, &[fd]);
        c.copy(&s3, &frame_buf, 0);
        let bytes: &[u8] = unsafe { std::slice::from_raw_parts(white_rgba.as_ptr() as *const u8, white_rgba.len() * 2) };
        let vb: &[u8] = unsafe { std::slice::from_raw_parts(vis_zero.as_ptr() as *const u8, vis_zero.len() * 4) };
        c.write_image(&color, 0, 0, bytes)?;
        c.write_image(&normal, 0, 0, bytes)?;
        c.write_image(&history, 0, 0, bytes)?;
        c.write_image(&vis, 0, 0, vb)?;
        c.fill(&meter, 0x3f80_0000);
        c.barrier(Commands::COPY, Commands::COMPUTE);
        Ok(())
    }).unwrap();

    println!("{:<22} {:>8} {:>8} {:>8} {:>9} {:>9} {:>7}", "pass", "aero_w", "gl_Os_w", "spv_w", "aero_ms", "gl_Os_ms", "gap %");
    println!("{}", "-".repeat(78));
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct To4 { frame: u64, to: [u32; 4] }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Level { from: u32, level: u32, to: u32, size: [u32; 2], wraps: u32, limit: f32 }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct BloomPc { img: u32, level: u32, to: u32, size: [u32; 2], part: f32 }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct FinishPc { frame: u64, meter: u64, to: u32, seconds: f32 }

    let full = [w.div_ceil(8), h.div_ceil(8), 1];
    let frame_a = frame_buf.address;
    let meter_a = meter.address;
    for name in passes {
        let path = Path::new("shaders").join(format!("{name}.glsl"));
        let src = fs::read_to_string(&path).unwrap();
        let (sh_st, gl_st) = stage_of(name);
        let aero = compile(&src, name, sh_st, &ShOpts::default(), Some(&inc)).expect("aero compile");
        let gl_os = match glslang_compile(&path, gl_st, &tmp, &name.replace('/', "_"), true) {
            Ok(v) => v,
            Err(e) => {
                println!("{:<22} glslang err: {}", name, e.lines().next().unwrap_or(""));
                continue;
            }
        };
        let spv_opt = spirv_opt_os(&gl_os, &tmp, &name.replace('/', "_"));
        let pa = gpu.compute(&ComputeDesc { shader: Shader { stage: Stage::Compute, code: &aero.spirv }, constants: &[] }).unwrap();
        let pb = gpu.compute(&ComputeDesc { shader: Shader { stage: Stage::Compute, code: &gl_os }, constants: &[] }).unwrap();
        let (ma, mb) = time_pair(&mut gpu, name, pa, pb, |c, p| match name {
            "render/sky.comp" => {
                c.dispatch(&p, &To4 { frame: frame_a, to: [sky.storage, 256, 128, 0] }, [32, 16, 1]);
            }
            "render/half.comp" => {
                let pc = Level { from: color.texture, level: 0, to: bloom.storage, size: [w / 2, h / 2], wraps: 0, limit: 6e4 };
                c.dispatch(&p, &pc, [(w / 2).div_ceil(8), (h / 2).div_ceil(8), 1]);
            }
            "render/pyramid.comp" => {
                c.dispatch(&p, &(depth.texture, 0u32, pyr.storage, w / 2, h / 2), [(w / 2).div_ceil(8), (h / 2).div_ceil(8), 1]);
            }
            "render/surface.comp" => {
                c.dispatch(&p, &To4 { frame: frame_a, to: [color.storage, normal.storage, motion.storage, glow.storage] }, full);
            }
            "render/dark.comp" => {
                c.dispatch(&p, &To4 { frame: frame_a, to: [dark.storage, 0, 0, 0] }, full);
            }
            "render/light.comp" => {
                c.dispatch(&p, &To4 { frame: frame_a, to: [light.storage, 0, 0, 0] }, full);
            }
            "render/steady.comp" => {
                c.dispatch(&p, &To4 { frame: frame_a, to: [next.storage, 0, 0, 0] }, full);
            }
            "render/bloom.comp" => {
                let pc = BloomPc { img: bloom.texture, level: 1, to: bloom.storage, size: [w / 2, h / 2], part: 0.55 };
                c.dispatch(&p, &pc, [(w / 2).div_ceil(8), (h / 2).div_ceil(8), 1]);
            }
            "render/finish.comp" => {
                let pc = FinishPc { frame: frame_a, meter: meter_a, to: out_img.storage, seconds: 0.016 };
                c.dispatch(&p, &pc, full);
            }
            _ => {}
        });
        let gap = (ma - mb) / mb.max(1e-6) * 100.0;
        let spv_w = spv_opt.as_ref().map(|v| v.len()).unwrap_or(0);
        println!("{:<22} {:>8} {:>8} {:>8} {:>9.4} {:>9.4} {:>+6.1}%", name, aero.spirv.len(), gl_os.len(), spv_w, ma, mb, gap);
        gpu.destroy_pipeline(pa);
        gpu.destroy_pipeline(pb);
    }
    let _ = fs::remove_dir_all(&tmp);
    for img in [&color, &normal, &motion, &light, &dark, &glow, &history, &next, &out_img, &vis, &depth, &pyr, &bloom, &sky, &shad] {
        gpu.destroy_image(img);
    }
    for b in [&meter, &mats_buf, &lights_buf, &frame_buf] {
        gpu.destroy_buffer(b);
    }
}
