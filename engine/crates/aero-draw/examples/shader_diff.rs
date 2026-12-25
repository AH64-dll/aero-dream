//! Differential test: 2,000+ random valid compute programs comparing CPU interp vs unopt GPU vs opt GPU.
use aero_gpu::{Commands, ComputeDesc, Gpu, Memory, Options, Prefer, Shader, Stage};
use aero_shader::{compile, interp, validate, Options as ShOpts, Stage as ShStage};
use std::time::Instant;

fn next_u32(state: &mut u64) -> u32 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    (*state >> 16) as u32
}

fn gen_program(seed: u64) -> (String, Vec<u32>) {
    let mut s = seed ^ 0x9e37_79b9_7f4a_7c15;
    let mut r = || next_u32(&mut s);
    let mut code = String::from(
        "#version 460\nlayout(local_size_x = 8) in;\n\
         layout(set = 0, binding = 0, std430) readonly buffer In { uint data[]; };\n\
         layout(set = 0, binding = 1, std430) writeonly buffer Out { uint outv[]; };\n",
    );
    let has_fn = r() % 3 != 0;
    let fn_multi = r() % 2 == 0;
    if has_fn {
        let k = 1 + (r() % 29);
        if fn_multi {
            code.push_str(&format!(
                "uint helper(uint a, uint b) {{\n  if ((a & 3u) == 0u) return a ^ (b + {k}u);\n  if ((a & 3u) == 1u) return (a + b) * {k}u;\n  return (a - b) ^ {k}u;\n}}\n"
            ));
        } else {
            code.push_str(&format!("uint helper(uint a, uint b) {{ return (a * {k}u + b) ^ (a >> 2u); }}\n"));
        }
    }
    let has_arr = r() % 2 == 0;
    code.push_str("void main() {\n  uint i = gl_GlobalInvocationID.x;\n  uint x = data[i];\n");
    if has_arr {
        let c0 = 1 + (r() % 15);
        let c1 = 1 + (r() % 15);
        code.push_str(&format!(
            "  uint arr[4];\n  arr[0] = x;\n  arr[1] = x ^ {c0}u;\n  arr[2] = x + {c1}u;\n  arr[3] = x * 3u;\n  uint acc = arr[i & 3u];\n"
        ));
    } else {
        code.push_str("  uint acc = x ^ 0x1357u;\n");
    }
    let loop_n = 1 + (r() % 5);
    code.push_str(&format!("  for (uint k = 0u; k < {loop_n}u; k++) {{\n"));
    let stmts = 1 + (r() % 4);
    for _ in 0..stmts {
        let c = 1 + (r() % 31);
        match r() % 8 {
            0 => code.push_str(&format!("    acc = acc + {c}u;\n")),
            1 => code.push_str(&format!("    acc = acc ^ (k * {c}u);\n")),
            2 => code.push_str(&format!("    acc = acc * {c}u + 1u;\n")),
            3 => code.push_str("    acc = (acc << (k & 7u)) | (acc >> (32u - (k & 7u)));\n"),
            4 => code.push_str(&format!("    if ((acc & 4u) != 0u) {{ acc += {c}u; }} else {{ acc -= 3u; }}\n")),
            5 if has_fn && has_arr => code.push_str("    acc = helper(acc, arr[k & 3u]);\n"),
            5 if has_fn => code.push_str(&format!("    acc = helper(acc, k + {c}u);\n")),
            6 => code.push_str(&format!(
                "    switch (k & 3u) {{ case 0u: acc += {c}u; break; case 1u: acc ^= 0x55u; break; default: acc += 7u; break; }}\n"
            )),
            _ => code.push_str("    if (k == 4u) { continue; }\n"),
        }
    }
    code.push_str("  }\n");
    let use_float = r() % 2 == 0;
    if use_float {
        let mul = 1 + (r() % 7);
        code.push_str(&format!(
            "  float f = float(acc & 255u) * 0.25 + float({mul});\n  float g = f * 1.5 - 0.5;\n  outv[i] = acc ^ uint(max(g, 0.0));\n}}\n"
        ));
    } else {
        code.push_str("  outv[i] = acc;\n}\n");
    }
    let inputs: Vec<u32> = (0..16u32).map(|k| r().wrapping_add(k * 2654435761)).collect();
    (code, inputs)
}

fn run_on_gpu(gpu: &mut Gpu, spirv: &[u32], in_buf: &aero_gpu::Buffer, out_buf: &aero_gpu::Buffer, back: &aero_gpu::Buffer) -> Result<Vec<u32>, String> {
    let pipe = gpu.compute(&ComputeDesc { shader: Shader { stage: Stage::Compute, code: spirv }, constants: &[] })?;
    let res = gpu.now(|c| {
        c.dispatch(&pipe, &(), [2, 1, 1]);
        let _ = (in_buf, out_buf, back);
        Ok(())
    });
    gpu.destroy_pipeline(pipe);
    res?;
    Ok(Vec::new())
}

fn main() {
    let total: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(2000);
    let mut gpu = Gpu::new(&Options { prefer: Prefer::Fast, validate: false, ..Default::default() })
        .expect("open GPU");
    println!("Running {total} random compute programs on {} (interp vs unopt GPU vs opt GPU)...", gpu.name);
    let _ = run_on_gpu;
    // Note: aero-gpu's fixed descriptor set binds textures/images/samplers only, so GPU tests use buffer_reference!
    let t0 = Instant::now();
    let mut opt_total = 0usize;
    let mut unopt_total = 0usize;
    let mut mismatches = 0usize;
    let in_b = gpu.buffer(16 * 4, Memory::Upload).expect("in buf");
    let out_u = gpu.buffer(16 * 4, Memory::Gpu).expect("out unopt");
    let out_o = gpu.buffer(16 * 4, Memory::Gpu).expect("out opt");
    let back_u = gpu.buffer(16 * 4, Memory::Readback).expect("back u");
    let back_o = gpu.buffer(16 * 4, Memory::Readback).expect("back o");

    for case in 0..total {
        let (interp_src, inputs) = gen_program(case as u64 + 1);
        // Adapt to buffer_reference for aero-gpu's bindless layout.
        let gpu_src = interp_src
            .replace(
                "layout(set = 0, binding = 0, std430) readonly buffer In { uint data[]; };\nlayout(set = 0, binding = 1, std430) writeonly buffer Out { uint outv[]; };\n",
                "#extension GL_EXT_buffer_reference : require\n#extension GL_EXT_scalar_block_layout : require\nlayout(buffer_reference, scalar) buffer Buf { uint v[]; };\nlayout(push_constant, scalar) uniform Pc { Buf src; Buf dst; } pc;\n",
            )
            .replace("data[", "pc.src.v[")
            .replace("outv[", "pc.dst.v[");
        let ui = compile(&interp_src, "r", ShStage::Compute, &ShOpts { optimize: false, debug_info: false, ..Default::default() }, None).expect("compile interp unopt");
        let oi = compile(&interp_src, "r", ShStage::Compute, &ShOpts { optimize: true, debug_info: false, ..Default::default() }, None).expect("compile interp opt");
        validate(&ui.spirv).expect("val ui");
        validate(&oi.spirv).expect("val oi");
        unopt_total += ui.spirv.len();
        opt_total += oi.spirv.len();

        let mut env = interp::DispatchEnv::new();
        env.write_u32s(0, 0, &inputs);
        env.write_u32s(0, 1, &[0u32; 16]);
        interp::run_compute(&oi.spirv, [2, 1, 1], &mut env).expect("interp run");
        let cpu_res = env.read_u32s(0, 1);

        let ug = compile(&gpu_src, "g", ShStage::Compute, &ShOpts { optimize: false, debug_info: false, ..Default::default() }, None).expect("compile gpu unopt");
        let og = compile(&gpu_src, "g", ShStage::Compute, &ShOpts { optimize: true, debug_info: false, ..Default::default() }, None).expect("compile gpu opt");
        validate(&ug.spirv).expect("val ug");
        validate(&og.spirv).expect("val og");

        in_b.write(0, &inputs);
        let pu = gpu.compute(&ComputeDesc { shader: Shader { stage: Stage::Compute, code: &ug.spirv }, constants: &[] })
            .unwrap_or_else(|e| panic!("case {case} GPU unopt pipeline failed: {e}\n{gpu_src}"));
        let po = gpu.compute(&ComputeDesc { shader: Shader { stage: Stage::Compute, code: &og.spirv }, constants: &[] })
            .unwrap_or_else(|e| panic!("case {case} GPU opt pipeline failed: {e}\n{gpu_src}"));
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct Pc { src: u64, dst: u64 }
        gpu.now(|c| {
            c.dispatch(&pu, &Pc { src: in_b.address, dst: out_u.address }, [2, 1, 1]);
            c.dispatch(&po, &Pc { src: in_b.address, dst: out_o.address }, [2, 1, 1]);
            c.barrier(Commands::COMPUTE, Commands::COPY);
            c.copy_buffer(&out_u, &back_u, 64);
            c.copy_buffer(&out_o, &back_o, 64);
            Ok(())
        }).expect("gpu run");
        gpu.destroy_pipeline(pu);
        gpu.destroy_pipeline(po);

        let gu: Vec<u32> = back_u.read(0, 16);
        let go: Vec<u32> = back_o.read(0, 16);
        if gu != cpu_res || go != cpu_res {
            mismatches += 1;
            if mismatches <= 5 {
                eprintln!("MISMATCH case {case}:\n  cpu={cpu_res:?}\n  gpu_unopt={gu:?}\n  gpu_opt={go:?}\n{gpu_src}");
            }
        }
        if (case + 1) % 500 == 0 {
            println!("  progress: {}/{total} ({mismatches} mismatches, {:.1}s)", case + 1, t0.elapsed().as_secs_f32());
        }
    }
    gpu.destroy_buffer(&in_b);
    gpu.destroy_buffer(&out_u);
    gpu.destroy_buffer(&out_o);
    gpu.destroy_buffer(&back_u);
    gpu.destroy_buffer(&back_o);
    let pct = (1.0 - opt_total as f64 / unopt_total.max(1) as f64) * 100.0;
    println!("DONE {total} programs in {:.2}s: {mismatches} mismatches | total words unopt={unopt_total} opt={opt_total} ({pct:.1}% smaller)", t0.elapsed().as_secs_f32());
    if mismatches > 0 {
        std::process::exit(1);
    }
}
