//! Checks aero-gpu on each GPU of this machine, with no window. Run `cargo aero shaders` first.
use aero_gpu::{Commands, ComputeDesc, Format, Gpu, ImageDesc, Memory, Options, Pass, Prefer, RasterDesc, Shader, Stage, Target};
use std::time::Instant;

type Result<T> = std::result::Result<T, String>;

fn spirv(name: &str) -> Result<Vec<u32>> {
    let folder = std::env::var("AERO_SPIRV").unwrap_or(".aero/spirv".into());
    let bytes = std::fs::read(format!("{folder}/{name}.spv")).map_err(|e| format!("{name}: {e}"))?;
    Ok(bytes.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect())
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Square {
    from: u64,
    to: u64,
    count: u32,
    pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Triangle {
    color: [f32; 4],
    size: f32,
}

fn compute(gpu: &mut Gpu) -> Result<()> {
    let code = spirv("check_square.comp")?;
    let square = gpu.compute(&ComputeDesc { shader: Shader { stage: Stage::Compute, code: &code }, constants: &[] })?;
    let count = 100_000u32;
    let numbers: Vec<u32> = (0..count).collect();
    let on_gpu = gpu.buffer(count as u64 * 4, Memory::Gpu)?;
    let back = gpu.buffer(count as u64 * 4, Memory::Readback)?;
    gpu.now(|c| {
        let from = c.data(&numbers)?;
        c.dispatch(&square, &Square { from, to: on_gpu.address, count, pad: 0 }, [count.div_ceil(64), 1, 1]);
        c.barrier(Commands::COMPUTE, Commands::COPY);
        c.copy_buffer(&on_gpu, &back, count as u64 * 4);
        Ok(())
    })?;
    let out: Vec<u32> = back.read(0, count as usize);
    let wrong = out.iter().enumerate().filter(|(i, v)| **v != (*i as u32).wrapping_mul(*i as u32).wrapping_add(1)).count();
    gpu.destroy_buffer(&on_gpu);
    gpu.destroy_buffer(&back);
    gpu.destroy_pipeline(square);
    if wrong == 0 { Ok(()) } else { Err(format!("{wrong} wrong squares")) }
}

fn draw(gpu: &mut Gpu) -> Result<()> {
    let (mesh, frag, double) = (spirv("check_triangle.mesh")?, spirv("check_triangle.frag")?, spirv("check_double.comp")?);
    let shaders = [Shader { stage: Stage::Mesh, code: &mesh }, Shader { stage: Stage::Fragment, code: &frag }];
    let triangle = gpu.raster(&RasterDesc { shaders: &shaders, colors: &[Format::Rgba16f], depth: true, ..Default::default() })?;
    let double = gpu.compute(&ComputeDesc { shader: Shader { stage: Stage::Compute, code: &double }, constants: &[] })?;
    let desc = ImageDesc { width: 64, height: 64, format: Format::Rgba16f, target: true, ..Default::default() };
    let color = gpu.image(&desc)?;
    let depth = gpu.image(&ImageDesc { format: Format::Depth, ..desc })?;
    let result = gpu.image(&ImageDesc { format: Format::Rgba8, mips: 3, ..desc })?;
    let back = gpu.buffer(64 * 64 * 4, Memory::Readback)?;
    gpu.now(|c| {
        c.zone("draw", |c| {
            let targets = [Target::clear(&color, [0.0, 0.0, 0.25, 0.5])];
            c.begin(&Pass { colors: &targets, depth: Some(Target::clear(&depth, [0.0; 4])), ..Default::default() });
            c.draw_mesh(&triangle, &Triangle { color: [0.5, 0.25, 0.0, 0.5], size: 1.0 }, [1, 1, 1]);
            c.end();
        });
        c.barrier(Commands::RASTER, Commands::COMPUTE);
        c.zone("double", |c| c.dispatch(&double, &[color.texture, result.storage], [8, 8, 1]));
        c.barrier(Commands::COMPUTE, Commands::COPY);
        c.read_image(&result, &back);
        Ok(())
    })?;
    let out: Vec<[u8; 4]> = back.read(0, 64 * 64);
    let (inside, outside) = (out[60 * 64 + 3], out[3 * 64 + 60]);
    let near = |a: [u8; 4], b: [u8; 4]| (0..4).all(|i| a[i].abs_diff(b[i]) <= 1);
    if !near(inside, [255, 128, 0, 255]) || !near(outside, [0, 0, 128, 255]) {
        return Err(format!("wrong colours {inside:?} {outside:?}"));
    }
    for image in [color, depth, result] {
        gpu.destroy_image(&image);
    }
    gpu.destroy_buffer(&back);
    gpu.destroy_pipeline(triangle);
    gpu.destroy_pipeline(double);
    Ok(())
}

/// Things come and go for many frames, and no memory is lost.
fn churn(gpu: &mut Gpu) -> Result<()> {
    for _ in 0..4 {
        gpu.now(|_| Ok(()))?;
    }
    let before = gpu.memory_used();
    let mut rng = aero_math::Rng::new(1);
    let mut held = Vec::new();
    for _ in 0..200 {
        let frame = gpu.begin()?;
        for _ in 0..3 {
            let size = 1 + rng.below(3_000_000) as u64;
            held.push(frame.gpu.buffer(size, Memory::Gpu)?);
            let side = 1 + rng.below(300);
            let image = frame.gpu.image(&ImageDesc { width: side, height: 40, mips: 9, format: Format::Rgba16f, ..Default::default() })?;
            frame.gpu.destroy_image(&image);
        }
        while held.len() > 20 {
            let one = held.swap_remove(rng.below(held.len() as u32) as usize);
            frame.gpu.destroy_buffer(&one);
        }
        frame.submit()?;
    }
    held.iter().for_each(|b| gpu.destroy_buffer(b));
    for _ in 0..4 {
        gpu.now(|_| Ok(()))?;
    }
    if gpu.memory_used() == before { Ok(()) } else { Err(format!("{before} bytes became {}", gpu.memory_used())) }
}

fn all(prefer: Prefer, validate: bool) -> Result<()> {
    let start = Instant::now();
    let mut gpu = Gpu::new(&Options { prefer, validate, ..Default::default() })?;
    println!("{} (rays: {}), open in {} ms", gpu.name, gpu.has_ray_query, start.elapsed().as_millis());
    for (name, check) in [("compute", compute as fn(&mut Gpu) -> Result<()>), ("draw", draw), ("churn", churn)] {
        let start = Instant::now();
        check(&mut gpu).map_err(|e| format!("{name}: {e}"))?;
        println!("  {name} ok, {:.1} ms", start.elapsed().as_micros() as f32 / 1000.0);
    }
    Ok(())
}

fn main() {
    let validate = std::env::args().any(|a| a == "--validate");
    let mut failed = false;
    for prefer in [Prefer::Fast, Prefer::Integrated, Prefer::Software] {
        if let Err(why) = all(prefer, validate) {
            println!("  FAILED {why}");
            failed = true;
        }
    }
    println!("{} validation messages", Gpu::messages());
    if failed || Gpu::messages() > 0 {
        std::process::exit(1);
    }
}
