//! Engine shader checks, optimizer size measurements, 20k fuzz damage, and random compute diffs.
use crate::{compile, compile_simple, interp, validate, Options, Stage};
use std::fs;
use std::path::Path;

#[test]
fn engine_shaders_compile_with_aero_glsl() {
    let dir = Path::new("../../shaders");
    let aero_src = fs::read_to_string(dir.join("aero.glsl")).expect("read shaders/aero.glsl");
    let inc = |path: &str, _from: &str, _sys: bool| -> Result<String, String> {
        if path == "aero.glsl" {
            Ok(aero_src.clone())
        } else {
            fs::read_to_string(dir.join(path)).map_err(|e| e.to_string())
        }
    };
    let mut count = 0usize;
    let files = [dir.to_path_buf(), dir.join("render")].map(|d| fs::read_dir(d).expect("read shaders dir"));
    for entry in files.into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Some(stem) = name.strip_suffix(".glsl") else { continue };
        let Some(ext) = stem.rsplit('.').next() else { continue };
        if !stem.contains('.') {
            continue;
        }
        let stage = match ext {
            "comp" => Stage::Compute,
            "vert" => Stage::Vertex,
            "frag" => Stage::Fragment,
            "mesh" => Stage::Mesh,
            "task" => Stage::Task,
            _ => continue,
        };
        let src = fs::read_to_string(entry.path()).expect("read shader");
        let unopt = compile(
            &src,
            &name,
            stage,
            &Options { optimize: false, debug_info: false, ..Options::default() },
            Some(&inc),
        )
        .unwrap_or_else(|e| panic!("engine shader {name} unopt failed:\n{e}"));
        let out = compile(
            &src,
            &name,
            stage,
            &Options { optimize: true, debug_info: false, ..Options::default() },
            Some(&inc),
        )
        .unwrap_or_else(|e| panic!("engine shader {name} failed:\n{e}"));
        let full = compile(&src, &name, stage, &Options::default(), Some(&inc))
            .unwrap_or_else(|e| panic!("engine shader {name} default failed:\n{e}"));
        validate(&out.spirv)
            .unwrap_or_else(|e| panic!("engine shader {name} failed validate:\n{}", e.join("\n")));
        crate::tests::spirv_val_check(&unopt.spirv, &format!("{name}_unopt"));
        crate::tests::spirv_val_check(&out.spirv, &format!("{name}_opt"));
        crate::tests::spirv_val_check(&full.spirv, &name);
        let red = (1.0 - out.spirv.len() as f64 / unopt.spirv.len().max(1) as f64) * 100.0;
        println!(
            "engine shader {name}: unopt={} opt={} ({red:.1}% smaller)",
            unopt.spirv.len(),
            out.spirv.len()
        );
        count += 1;
    }
    println!("total engine shaders validated with spirv-val: {count}");
    assert!(count >= 19, "expected at least 19 engine shaders, got {count}");
}

#[test]
fn optimizer_inlining_gvn_dead_branch_vec_fold_and_size() {
    let src = r#"
#version 460
layout(local_size_x = 1) in;
layout(set = 0, binding = 0, std430) buffer Out { vec4 v; uint u; } o;

float helper_branch(float x) {
    if (x > 1.0) {
        return x * 2.0 + 1.0;
    } else {
        return x + 5.0;
    }
}

void main() {
    vec4 cv = vec4(1.0, 2.0, 3.0, 4.0) + vec4(10.0, 20.0, 30.0, 40.0);
    vec4 cv2 = cv * 2.0;
    float d = dot(vec3(1.0, 2.0, 3.0), vec3(4.0, 5.0, 6.0));
    float shared_a = o.v.x * o.v.y + 7.0;
    float res = 0.0;
    if (false) {
        res = 999.0 * helper_branch(99.0) + helper_branch(88.0);
    } else {
        float shared_b = o.v.x * o.v.y + 7.0;
        res = shared_a + shared_b + helper_branch(o.v.z) + d;
    }
    if (true) {
        o.v = cv2 + vec4(res);
    } else {
        o.v = vec4(-1.0);
    }
    o.u = (12u + 8u) * 3u;
}
"#;
    let unopt = compile(src, "opt.comp", Stage::Compute, &Options { optimize: false, debug_info: false, ..Options::default() }, None)
        .expect("unopt");
    let opt = compile(src, "opt.comp", Stage::Compute, &Options { optimize: true, debug_info: false, ..Options::default() }, None)
        .expect("opt");
    validate(&unopt.spirv).expect("validate unopt");
    validate(&opt.spirv).expect("validate opt");
    assert!(
        opt.spirv.len() < unopt.spirv.len(),
        "expected optimizer to shrink shader: unopt={} opt={}",
        unopt.spirv.len(),
        opt.spirv.len()
    );
    eprintln!("optimizer size: unopt={} words, opt={} words ({:.1}% reduction)",
        unopt.spirv.len(), opt.spirv.len(),
        (1.0 - opt.spirv.len() as f64 / unopt.spirv.len() as f64) * 100.0);

    // Check functional equivalence between unoptimized and optimized output on CPU interpreter.
    let init = [3.0f32, 4.0, 5.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let mut init_bytes = Vec::with_capacity(init.len() * 4);
    for &x in &init { init_bytes.extend_from_slice(&x.to_le_bytes()); }
    let mut e1 = interp::DispatchEnv::new();
    let mut e2 = interp::DispatchEnv::new();
    e1.set_buffer(0, 0, init_bytes.clone());
    e2.set_buffer(0, 0, init_bytes);
    interp::run_compute(&unopt.spirv, [1, 1, 1], &mut e1).expect("interp unopt");
    interp::run_compute(&opt.spirv, [1, 1, 1], &mut e2).expect("interp opt");
    assert_eq!(e1.get_buffer(0, 0), e2.get_buffer(0, 0), "opt changed shader result!");
}

#[test]
fn fuzz_damage_20000_never_panics() {
    let seeds = [
        "#version 460\nlayout(local_size_x = 8) in;\nlayout(set=0,binding=0,std430) buffer B { float a[]; };\nvoid main() { uint i = gl_GlobalInvocationID.x; a[i] = a[i] * 2.0 + 1.0; }\n",
        "#version 460\n#define F(x) ((x)+1)\nstruct S { vec3 p; uint k; };\nvoid main() { S s = S(vec3(1), F(2)); switch(s.k){case 1u: break; default: break;} }\n",
        "#version 460\nlayout(buffer_reference, scalar) buffer R { float x; };\nvoid main() { R r = R(0ul); if (r != 0ul) r.x = 1.0; }\n",
        "#version 460\nlayout(triangles, max_vertices=3, max_primitives=1) out;\nvoid main() { SetMeshOutputsEXT(3,1); gl_MeshVerticesEXT[0].gl_Position = vec4(0); }\n",
    ];
    let alphabet = b" \n\t{}()[];,.+-*/%=&|^!~<>?:0123456789abcdefxyz_#\"'\\/*\0\x01\xff";
    let mut rng = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = || -> usize {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng as usize
    };
    for i in 0..20_000usize {
        let base = seeds[i % seeds.len()].as_bytes();
        let mut buf = base.to_vec();
        let mode = next() % 4;
        if mode == 0 && !buf.is_empty() {
            // Cut a random slice out.
            let a = next() % buf.len();
            let b = (a + 1 + next() % (buf.len() - a)).min(buf.len());
            buf.drain(a..b);
        } else if mode == 1 {
            // Replace random bytes.
            let edits = 1 + next() % 6;
            for _ in 0..edits {
                if !buf.is_empty() {
                    let p = next() % buf.len();
                    buf[p] = alphabet[next() % alphabet.len()];
                }
            }
        } else if mode == 2 {
            // Insert random token fragments.
            let pos = if buf.is_empty() { 0 } else { next() % buf.len() };
            let n = 1 + next() % 8;
            for k in 0..n {
                buf.insert((pos + k).min(buf.len()), alphabet[next() % alphabet.len()]);
            }
        } else {
            // Truncate randomly.
            let cut = next() % (buf.len() + 1);
            buf.truncate(cut);
        }
        let s = String::from_utf8_lossy(&buf);
        let stage = match i % 5 {
            0 => Stage::Compute,
            1 => Stage::Vertex,
            2 => Stage::Fragment,
            3 => Stage::Mesh,
            _ => Stage::Task,
        };
        let _ = compile_simple(&s, "fuzz.glsl", stage);
    }
}

#[test]
fn random_compute_opt_matches_unopt_500() {
    let mut rng = 0x1234_5678_9abc_def0u64;
    let mut next = || -> u32 {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        (rng >> 16) as u32
    };
    for case in 0..500usize {
        let mut src = String::from(
            "#version 460\nlayout(local_size_x = 4) in;\n\
             layout(set=0,binding=0,std430) readonly buffer In { uint data[]; };\n\
             layout(set=0,binding=1,std430) writeonly buffer Out { uint outv[]; };\n",
        );
        let use_fn = next() % 2 == 0;
        if use_fn {
            let k = (next() % 13) + 1;
            src.push_str(&format!(
                "uint mix_fn(uint a, uint b) {{ if ((a & 1u) != 0u) return a ^ (b + {k}u); return a + (b * {k}u); }}\n"
            ));
        }
        src.push_str("void main() {\n  uint i = gl_GlobalInvocationID.x;\n  uint x = data[i];\n  uint arr[4];\n  arr[0] = x;\n  arr[1] = x ^ 0x5au;\n  arr[2] = x + 3u;\n  arr[3] = x * 5u;\n");
        let iters = 1 + (next() % 5);
        src.push_str(&format!("  uint acc = arr[i & 3u];\n  for (uint k = 0u; k < {iters}u; k++) {{\n"));
        for _ in 0..(1 + next() % 3) {
            let c = 1 + (next() % 17);
            match next() % 5 {
                0 => src.push_str(&format!("    acc = acc + {c}u;\n")),
                1 => src.push_str(&format!("    acc = acc ^ ({c}u + k);\n")),
                2 => src.push_str(&format!("    acc = acc * {c}u;\n")),
                3 => src.push_str(&format!("    acc = (acc << (k & 3u)) | (acc >> (32u - (k & 3u)));\n")),
                _ => {
                    if use_fn {
                        src.push_str("    acc = mix_fn(acc, arr[k & 3u]);\n");
                    } else {
                        src.push_str(&format!("    if ((acc & 2u) != 0u) acc += {c}u; else acc -= 1u;\n"));
                    }
                }
            }
        }
        src.push_str("  }\n  float f = float(acc & 255u) * 0.25 + 1.5;\n  outv[i] = acc ^ uint(f);\n}\n");
        let unopt = compile(&src, "rnd", Stage::Compute, &Options { optimize: false, ..Options::default() }, None)
            .unwrap_or_else(|e| panic!("case {case} unopt failed:\n{e}\n{src}"));
        let opt = compile(&src, "rnd", Stage::Compute, &Options { optimize: true, ..Options::default() }, None)
            .unwrap_or_else(|e| panic!("case {case} opt failed:\n{e}\n{src}"));
        validate(&unopt.spirv).unwrap_or_else(|e| panic!("case {case} unopt val: {e:?}\n{src}"));
        validate(&opt.spirv).unwrap_or_else(|e| panic!("case {case} opt val: {e:?}\n{src}"));
        let input: Vec<u32> = (0..8u32).map(|k| next().wrapping_add(k * 97)).collect();
        let mut e1 = interp::DispatchEnv::new();
        let mut e2 = interp::DispatchEnv::new();
        e1.write_u32s(0, 0, &input);
        e1.write_u32s(0, 1, &[0u32; 8]);
        e2.write_u32s(0, 0, &input);
        e2.write_u32s(0, 1, &[0u32; 8]);
        interp::run_compute(&unopt.spirv, [2, 1, 1], &mut e1).expect("interp unopt");
        interp::run_compute(&opt.spirv, [2, 1, 1], &mut e2).expect("interp opt");
        assert_eq!(e1.read_u32s(0, 1), e2.read_u32s(0, 1), "mismatch in case {case}\n{src}");
    }
}

/// `?:`, `&&` and `||` leave out the side that wasn't chosen, with all that it would do.
#[test]
fn choices_do_only_one_side() {
    let src = r#"#version 460
layout(local_size_x = 1) in;
layout(set=0,binding=0,std430) buffer O { uint a[8]; } o;
uint calls = 0u;
uint called(uint v) { calls++; return v; }
bool yes() { calls += 10u; return true; }
void main() {
    uint zero = o.a[7];
    o.a[0] = zero == 0u ? 5u : called(6u);
    o.a[1] = zero != 0u ? called(7u) : zero == 0u ? called(8u) : called(9u);
    o.a[2] = zero != 0u && yes() ? 1u : 2u;
    o.a[3] = zero == 0u || yes() ? 3u : 4u;
    o.a[4] = zero == 0u && yes() ? 1u : 2u;
    uint sum = 0u;
    for (uint i = 0u; i < 4u && (i < 3u || yes()); i++) sum += i % 2u == 0u ? i : called(100u);
    o.a[5] = sum;
    o.a[6] = calls;
}
"#;
    for optimize in [false, true] {
        let made = compile(src, "choice.comp", Stage::Compute, &Options { optimize, ..Options::default() }, None).expect("compiles");
        validate(&made.spirv).expect("is valid");
        let mut env = interp::DispatchEnv::new();
        env.write_u32s(0, 0, &[0; 8]);
        interp::run_compute(&made.spirv, [1, 1, 1], &mut env).expect("runs");
        assert_eq!(env.read_u32s(0, 0), [5, 8, 2, 3, 1, 100 + 2 + 100, 1 + 10 + 10 + 2, 0], "optimize: {optimize}");
    }
}

#[test]
fn inout_struct_member_and_array_element_valid_and_exact() {
    let src = r#"#version 460
layout(local_size_x = 1) in;
layout(set=0,binding=0,std430) buffer O { uint res[4]; } o;
struct Pair { uint a; uint b; };
void bump(inout uint x, uint d) { x = x * 2u + d; }
void swap_u(inout uint x, inout uint y) { uint t = x; x = y; y = t; }
void main() {
    Pair p = Pair(3u, 5u);
    bump(p.a, 1u);
    bump(p.b, 2u);
    uint arr[2];
    arr[0] = p.a;
    arr[1] = p.b;
    swap_u(arr[0], arr[1]);
    o.res[0] = p.a;
    o.res[1] = p.b;
    o.res[2] = arr[0];
    o.res[3] = arr[1];
}
"#;
    for optimize in [false, true] {
        let made = compile(src, "inout_mem.comp", Stage::Compute, &Options { optimize, ..Options::default() }, None)
            .unwrap_or_else(|e| panic!("inout compile opt={optimize}: {e}"));
        validate(&made.spirv).unwrap_or_else(|e| panic!("inout validate opt={optimize}: {e:?}"));
        crate::tests::spirv_val_check(&made.spirv, &format!("inout_mem_{optimize}"));
        let mut env = interp::DispatchEnv::new();
        env.write_u32s(0, 0, &[0; 4]);
        interp::run_compute(&made.spirv, [1, 1, 1], &mut env).expect("runs");
        assert_eq!(env.read_u32s(0, 0), [7, 12, 12, 7], "optimize={optimize}");
    }
}

#[test]
fn sroa_unroll_and_branch_hoist_match_unopt() {
    let src = r#"#version 460
layout(local_size_x = 1) in;
layout(set=0,binding=0,std430) buffer IO { uint a[4]; } io;
struct Acc { uint x; uint y; };
void main() {
    Acc acc = Acc(io.a[0], io.a[1]);
    for (uint i = 0u; i < 4u; i++) {
        acc.x += i * 3u + 1u;
        acc.y ^= acc.x + i;
    }
    uint s = io.a[2] + io.a[3];
    uint outv;
    if ((io.a[0] & 1u) != 0u) {
        uint c = (s * 7u) ^ 0x55u;
        outv = c + acc.x;
    } else {
        uint c = (0x55u ^ (s * 7u));
        outv = c + acc.y;
    }
    io.a[0] = acc.x;
    io.a[1] = acc.y;
    io.a[2] = outv;
}
"#;
    let unopt = compile(src, "opt3", Stage::Compute, &Options { optimize: false, debug_info: false, ..Options::default() }, None).expect("unopt");
    let opt = compile(src, "opt3", Stage::Compute, &Options { optimize: true, debug_info: false, ..Options::default() }, None).expect("opt");
    validate(&opt.spirv).expect("validate");
    crate::tests::spirv_val_check(&opt.spirv, "opt3");
    let vars_of = |w: &[u32]| {
        let (mut i, mut n) = (5usize, 0usize);
        while i < w.len() && (w[i] >> 16) > 0 { if (w[i] & 0xffff) == 59 { n += 1; } i += (w[i] >> 16) as usize; }
        n
    };
    let loops_of = |w: &[u32]| {
        let (mut i, mut n) = (5usize, 0usize);
        while i < w.len() && (w[i] >> 16) > 0 { if (w[i] & 0xffff) == 246 { n += 1; } i += (w[i] >> 16) as usize; }
        n
    };
    assert!(vars_of(&opt.spirv) < vars_of(&unopt.spirv), "expected SROA to drop OpVariables: {} -> {}", vars_of(&unopt.spirv), vars_of(&opt.spirv));
    assert_eq!(loops_of(&opt.spirv), 0, "expected small loop to unroll");
    for inp in [[3u32, 9, 5, 11], [4u32, 2, 7, 13]] {
        let (mut e1, mut e2) = (interp::DispatchEnv::new(), interp::DispatchEnv::new());
        e1.write_u32s(0, 0, &inp);
        e2.write_u32s(0, 0, &inp);
        interp::run_compute(&unopt.spirv, [1, 1, 1], &mut e1).expect("unopt");
        interp::run_compute(&opt.spirv, [1, 1, 1], &mut e2).expect("opt");
        assert_eq!(e1.read_u32s(0, 0), e2.read_u32s(0, 0), "input {inp:?}");
    }
}
