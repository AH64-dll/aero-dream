use super::*;

#[cfg(not(feature = "rattle"))]
pub fn spirv_val_check(words: &[u32], label: &str) {
    use std::path::Path;
    use std::process::Command;
    if let Err(errs) = validate(words) {
        panic!("internal validator failed for {label}:\n{}", errs.join("\n"));
    }
    let tool = Path::new("../../.aero/borrowed/usr/bin/spirv-val");
    if !tool.exists() {
        eprintln!("note: skipping spirv-val for {label} (tool missing)");
        return;
    }
    let tmp = std::env::temp_dir().join(format!("aero_val_{}_{}.spv", std::process::id(), label.replace('/', "_")));
    let mut bytes = Vec::with_capacity(words.len() * 4);
    for &w in words {
        bytes.extend_from_slice(&w.to_le_bytes());
    }
    std::fs::write(&tmp, &bytes).unwrap();
    let out = Command::new(tool)
        .args(["--target-env", "vulkan1.4", "--scalar-block-layout"])
        .arg(&tmp)
        .output()
        .expect("run spirv-val");
    let _ = std::fs::remove_file(&tmp);
    if !out.status.success() {
        let dis = Path::new("../../.aero/borrowed/usr/bin/spirv-dis");
        let dis_txt = if dis.exists() {
            let tmp2 = std::env::temp_dir().join(format!("aero_dis_{}.spv", std::process::id()));
            let _ = std::fs::write(&tmp2, &bytes);
            let d = Command::new(dis).arg(&tmp2).output().ok();
            let _ = std::fs::remove_file(&tmp2);
            d.map(|x| String::from_utf8_lossy(&x.stdout).to_string()).unwrap_or_default()
        } else {
            String::new()
        };
        panic!(
            "spirv-val failed for {label}:\n{}{}\n--- disasm ---\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
            dis_txt
        );
    }
}

#[cfg(feature = "rattle")]
pub fn spirv_val_check(words: &[u32], label: &str) {
    if let Err(errs) = validate(words) {
        panic!("internal validator failed for {label}:\n{}", errs.join("\n"));
    }
}

#[test]
fn compute_saxpy_matches_rust() {
    let src = r#"
#version 460
layout(local_size_x = 64) in;
layout(push_constant) uniform Push {
    uint count;
    float alpha;
} pc;
layout(set = 0, binding = 0, std430) readonly buffer InA { float a[]; };
layout(set = 0, binding = 1, std430) readonly buffer InB { float b[]; };
layout(set = 0, binding = 2, std430) writeonly buffer Out { float y[]; };

float saxpy(float k, float x, float z) {
    return k * x + z;
}

void main() {
    uint i = gl_GlobalInvocationID.x;
    if (i < pc.count) {
        y[i] = saxpy(pc.alpha, a[i], b[i]);
    }
}
"#;
    let out = compile_simple(src, "saxpy.comp", Stage::Compute).expect("compile saxpy");
    spirv_val_check(&out.spirv, "saxpy");
    assert_eq!(out.reflect.bindings.len(), 3);
    assert_eq!(out.reflect.local_size, [64, 1, 1]);
    assert_eq!(out.reflect.push_constants.as_ref().unwrap().size, 8);

    let n = 130u32;
    let alpha = 2.5f32;
    let mut a = vec![0.0f32; n as usize];
    let mut b = vec![0.0f32; n as usize];
    let mut seed = 12345u32;
    for i in 0..n as usize {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        a[i] = ((seed >> 8) as f32 / 16_777_216.0) * 10.0 - 5.0;
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        b[i] = ((seed >> 8) as f32 / 16_777_216.0) * 10.0 - 5.0;
    }
    let mut env = interp::DispatchEnv::new();
    env.write_f32s(0, 0, &a);
    env.write_f32s(0, 1, &b);
    env.write_f32s(0, 2, &vec![0.0f32; n as usize]);
    let mut pc = Vec::new();
    pc.extend_from_slice(&n.to_le_bytes());
    pc.extend_from_slice(&alpha.to_le_bytes());
    env.push_constants = pc;
    interp::run_compute(&out.spirv, [3, 1, 1], &mut env).expect("interp saxpy");
    let got = env.read_f32s(0, 2);
    for i in 0..n as usize {
        let want = alpha * a[i] + b[i];
        assert!((got[i] - want).abs() < 1e-4, "i={i}: got={} want={want}", got[i]);
    }
}

#[test]
fn loops_switch_inout_and_math_interp() {
    let src = r#"
#version 460
layout(local_size_x = 16) in;
layout(set = 0, binding = 0, std430) readonly buffer In { uint xs[]; };
layout(set = 0, binding = 1, std430) writeonly buffer Out { uint ys[]; };

void step_val(inout uint v, uint mode) {
    switch (mode) {
        case 0u:
            v = v * 3u + 1u;
            break;
        case 1u:
            v = v ^ 0x5au;
            break;
        default:
            v = v + 7u;
            break;
    }
}

void main() {
    uint i = gl_GlobalInvocationID.x;
    uint acc = xs[i];
    for (uint k = 0u; k < 4u; k++) {
        step_val(acc, (i + k) & 3u);
    }
    ys[i] = acc;
}
"#;
    let out = compile_simple(src, "ctrl.comp", Stage::Compute).expect("compile ctrl");
    spirv_val_check(&out.spirv, "ctrl");
    let xs: Vec<u32> = (0..32u32).map(|i| i * 17 + 3).collect();
    let mut env = interp::DispatchEnv::new();
    env.write_u32s(0, 0, &xs);
    env.write_u32s(0, 1, &vec![0u32; 32]);
    interp::run_compute(&out.spirv, [2, 1, 1], &mut env).expect("interp ctrl");
    let got = env.read_u32s(0, 1);
    for i in 0..32u32 {
        let mut acc = xs[i as usize];
        for k in 0..4u32 {
            match (i + k) & 3 {
                0 => acc = acc.wrapping_mul(3).wrapping_add(1),
                1 => acc ^= 0x5a,
                _ => acc = acc.wrapping_add(7),
            }
        }
        assert_eq!(got[i as usize], acc, "mismatch at {i}");
    }
}

#[test]
fn reflection_std140_std430_scalar() {
    let src = r#"
#version 460
layout(local_size_x = 1) in;
struct Item {
    float a;
    vec3 b;
    vec2 c;
};
layout(set = 0, binding = 0, std140) uniform Ubo {
    float f;
    vec3 v;
    float arr[2];
    mat4 m;
} ubo;
layout(set = 0, binding = 1, std430) buffer Ssbo {
    Item items[];
} ssbo;
layout(set = 1, binding = 2, scalar) buffer ScalarBuf {
    float x;
    vec3 y;
    uint16_t z;
} sb;
layout(constant_id = 3) const uint TILE = 8u;
void main() {
    ssbo.items[0].a = ubo.f + sb.x + float(TILE);
}
"#;
    let out = compile_simple(src, "layouts.comp", Stage::Compute).expect("compile layouts");
    spirv_val_check(&out.spirv, "layouts");
    let ubo = &out.reflect.bindings[0].layout.as_ref().unwrap();
    assert_eq!(ubo.mem_layout, MemLayout::Std140);
    assert_eq!(ubo.fields[0].offset, 0);
    assert_eq!(ubo.fields[1].offset, 16);
    assert_eq!(ubo.fields[2].offset, 32);
    assert_eq!(ubo.fields[2].array_stride, Some(16));
    assert_eq!(ubo.fields[3].offset, 64);
    assert_eq!(ubo.fields[3].matrix_stride, Some(16));

    let sb = &out.reflect.bindings[2].layout.as_ref().unwrap();
    assert_eq!(sb.mem_layout, MemLayout::Scalar);
    assert_eq!(sb.fields[0].offset, 0);
    assert_eq!(sb.fields[1].offset, 4);
    assert_eq!(sb.fields[2].offset, 16);
    assert_eq!(out.reflect.spec_constants[0].id, 3);
}

#[test]
fn graphics_mesh_textures_subgroups_rayquery_bref() {
    let vs = r#"
#version 460
layout(location = 0) in vec3 inPos;
layout(location = 1) in vec2 inUv;
layout(location = 0) out vec2 outUv;
layout(set = 0, binding = 0) uniform Cam { mat4 mvp; } cam;
void main() {
    gl_Position = cam.mvp * vec4(inPos, 1.0);
    outUv = inUv;
}
"#;
    let v_out = compile_simple(vs, "tri.vert", Stage::Vertex).expect("compile vert");
    spirv_val_check(&v_out.spirv, "tri_vert");

    let fs = r#"
#version 460
#extension GL_EXT_nonuniform_qualifier : enable
layout(location = 0) in vec2 inUv;
layout(location = 0) out vec4 outColor;
layout(set = 0, binding = 1) uniform texture2D textures[];
layout(set = 0, binding = 2) uniform sampler smp;
layout(push_constant) uniform Pc { uint idx; } pc;
void main() {
    vec4 c = texture(sampler2D(textures[nonuniformEXT(pc.idx)], smp), inUv);
    vec4 g = textureGather(sampler2D(textures[0], smp), inUv, 0);
    outColor = c + g * 0.1;
}
"#;
    let f_out = compile_simple(fs, "tri.frag", Stage::Fragment).expect("compile frag");
    spirv_val_check(&f_out.spirv, "tri_frag");

    let ms = r#"
#version 460
#extension GL_EXT_mesh_shader : require
layout(local_size_x = 1) in;
layout(triangles, max_vertices = 3, max_primitives = 1) out;
void main() {
    SetMeshOutputsEXT(3u, 1u);
    gl_MeshVerticesEXT[0].gl_Position = vec4(0.0, 0.5, 0.0, 1.0);
    gl_MeshVerticesEXT[1].gl_Position = vec4(-0.5, -0.5, 0.0, 1.0);
    gl_MeshVerticesEXT[2].gl_Position = vec4(0.5, -0.5, 0.0, 1.0);
    gl_PrimitiveTriangleIndicesEXT[0] = uvec3(0u, 1u, 2u);
}
"#;
    let m_out = compile_simple(ms, "tri.mesh", Stage::Mesh).expect("compile mesh");
    spirv_val_check(&m_out.spirv, "tri_mesh");

    let adv = r#"
#version 460
#extension GL_EXT_buffer_reference : require
#extension GL_KHR_shader_subgroup_arithmetic : require
#extension GL_EXT_ray_query : require
layout(local_size_x = 32) in;
layout(buffer_reference, scalar) buffer DataRef { float v; };
layout(set = 0, binding = 0) uniform accelerationStructureEXT tlas;
layout(set = 0, binding = 1, std430) buffer Out { uint64_t ptr; float sum; uint hit; } o;
void main() {
    DataRef r = DataRef(o.ptr);
    float x = r.v;
    float s = subgroupAdd(x);
    rayQueryEXT rq;
    rayQueryInitializeEXT(rq, tlas, gl_RayFlagsOpaqueEXT, 0xffu, vec3(0.0), 0.01, vec3(0.0, 0.0, -1.0), 100.0);
    while (rayQueryProceedEXT(rq)) {}
    uint t = rayQueryGetIntersectionTypeEXT(rq, true);
    o.sum = s;
    o.hit = t;
}
"#;
    let a_out = compile_simple(adv, "adv.comp", Stage::Compute).expect("compile adv");
    spirv_val_check(&a_out.spirv, "adv_comp");
}

#[test]
fn pp_and_multi_error_and_hostile_inputs() {
    let inc = |path: &str, _from: &str, _sys: bool| -> Result<String, String> {
        if path == "self.glsl" {
            Ok("#include \"self.glsl\"\n".into())
        } else if path == "defs.glsl" {
            Ok("#define SCALE 2.0\n".into())
        } else {
            Err("not found".into())
        }
    };
    let src = "#version 460\n#include \"defs.glsl\"\n#line 10\nlayout(local_size_x = 1) in;\nvoid main() { float a = SCALE; }\n";
    let ok = compile(src, "ok.comp", Stage::Compute, &Options::default(), Some(&inc));
    assert!(ok.is_ok(), "{}", ok.unwrap_err());

    let cyc = "#include \"self.glsl\"\n";
    assert!(compile(cyc, "cyc.comp", Stage::Compute, &Options::default(), Some(&inc)).is_err());

    // A file that is reached twice counts once, but two bodies are a mistake.
    let once = |_: &str, _: &str, _: bool| -> Result<String, String> { Ok("float one() { return 1.0; }\n".into()) };
    let twice = "#version 460\n#include \"a.glsl\"\n#include \"a.glsl\"\nlayout(local_size_x = 1) in;\nvoid main() { float a = one(); }\n";
    let plain = Options { optimize: false, ..Options::default() };
    spirv_val_check(&compile(twice, "once.comp", Stage::Compute, &plain, Some(&once)).expect("once").spirv, "once_comp");
    let two = "#version 460\nfloat one() { return 1.0; }\nfloat one() { return 2.0; }\nlayout(local_size_x = 1) in;\nvoid main() { float a = one(); }\n";
    assert!(compile_simple(two, "two.comp", Stage::Compute).unwrap_err().to_string().contains("already has a body"));

    let bad = "void main() {\n  int a = ;\n  float b = unknown_var;\n}\n";
    let errs = compile_simple(bad, "bad.comp", Stage::Compute).unwrap_err();
    assert!(errs.len() >= 2, "expected multiple errors, got:\n{errs}");
    let txt = errs.to_string();
    assert!(txt.contains("bad.comp:"));

    for weird in ["", "/* unterminated", "\"unterminated", "((((((((", "}}}}", "#define A A\nA", "\0\0\x01"] {
        let _ = compile_simple(weird, "fuzz.comp", Stage::Compute);
    }
}

#[test]
fn shared_memory_and_atomics_val() {
    let src = r#"
#version 460
layout(local_size_x = 64) in;
shared uint smem[64];
layout(set = 0, binding = 0, std430) buffer Out { uint total; } outb;
layout(set = 0, binding = 1, r32ui) uniform uimage2D img;
void main() {
    uint li = gl_LocalInvocationIndex;
    smem[li] = li + 1u;
    barrier();
    if (li == 0u) {
        uint s = 0u;
        for (uint k = 0u; k < 64u; k++) s += smem[k];
        atomicAdd(outb.total, s);
        imageAtomicAdd(img, ivec2(0, 0), s);
    }
}
"#;
    let out = compile_simple(src, "atom.comp", Stage::Compute).expect("compile atom");
    spirv_val_check(&out.spirv, "atom");
}

/// Every float, int and uint image, texture and sampler type parses. `image2D` once lost its `i`.
#[test]
fn every_image_type() {
    for kind in ["image", "texture", "sampler"] {
        for shape in ["1D", "2D", "3D", "Cube", "1DArray", "2DArray", "CubeArray", "Buffer"] {
            for prefix in ["", "i", "u"] {
                let name = format!("{prefix}{kind}{shape}");
                let source = format!(
                    "#version 460\n#extension GL_EXT_shader_image_load_formatted : require\n\
                     layout(local_size_x = 1) in;\nlayout(set = 0, binding = 0) uniform {name} it;\nvoid main() {{}}\n"
                );
                if let Err(e) = compile_simple(&source, &name, Stage::Compute) {
                    panic!("{name}: {e}");
                }
            }
        }
    }
}
