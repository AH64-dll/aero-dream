use aero_shader::{compile_simple, Stage};
use std::time::Instant;

fn make_500_line_shader() -> String {
    let mut s = String::from(
        "#version 460\n\
         layout(local_size_x = 64) in;\n\
         layout(set = 0, binding = 0, std430) buffer Buf { vec4 data[]; } buf;\n\
         layout(push_constant) uniform Pc { vec4 k; uint n; } pc;\n\
         vec3 helper(vec3 p, float t) {\n\
             vec3 q = p * 1.15 + vec3(t, t * 0.5, -t * 0.3);\n\
             return normalize(q + sin(q) * 0.25);\n\
         }\n\
         void main() {\n\
             uint i = gl_GlobalInvocationID.x;\n\
             if (i >= pc.n) return;\n\
             vec4 v = buf.data[i];\n\
             vec3 p = v.xyz;\n\
             float acc = v.w;\n",
    );
    for k in 0..475 {
        s.push_str(&format!(
            "    p = helper(p + vec3({:.3}), acc + {:.3}); acc += dot(p, pc.k.xyz) * 0.001;\n",
            k as f32 * 0.01,
            k as f32 * 0.002
        ));
    }
    s.push_str("    buf.data[i] = vec4(p, acc);\n}\n");
    s
}

fn main() {
    let src = make_500_line_shader();
    let lines = src.lines().count();
    let _ = compile_simple(&src, "bench.comp", Stage::Compute).expect("warmup");
    let iters = 50;
    let start = Instant::now();
    let mut words = 0usize;
    for _ in 0..iters {
        let out = compile_simple(&src, "bench.comp", Stage::Compute).expect("bench");
        words = out.spirv.len();
    }
    let elapsed = start.elapsed();
    let per_ms = elapsed.as_secs_f64() * 1000.0 / iters as f64;
    println!("aero-shader: {lines} lines -> {words} words in {per_ms:.3} ms/compile ({iters} runs)");
}
