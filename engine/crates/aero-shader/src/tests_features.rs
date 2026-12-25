//! 170+ real-world GLSL 4.60 feature compilation & validation tests.
use crate::{compile, compile_simple, Options, Stage};

fn ok(name: &str, stage: Stage, src: &str) {
    let out = compile_simple(src, name, stage)
        .unwrap_or_else(|e| panic!("compile failed for {name}:\n{e}\n--- src ---\n{src}"));
    crate::tests::spirv_val_check(&out.spirv, name);
    // Also verify unoptimized output validates cleanly against spirv-val.
    let unopt = compile(
        src,
        name,
        stage,
        &Options { optimize: false, ..Options::default() },
        None,
    )
    .unwrap_or_else(|e| panic!("unopt compile failed for {name}:\n{e}"));
    crate::tests::spirv_val_check(&unopt.spirv, &format!("{name}_unopt"));
}

fn comp(name: &str, body: &str) {
    let src = format!(
        "#version 460\n\
         #extension GL_EXT_buffer_reference : require\n\
         #extension GL_EXT_buffer_reference2 : require\n\
         #extension GL_EXT_scalar_block_layout : require\n\
         #extension GL_EXT_nonuniform_qualifier : require\n\
         #extension GL_EXT_shader_explicit_arithmetic_types : require\n\
         #extension GL_EXT_shader_image_load_formatted : require\n\
         #extension GL_EXT_samplerless_texture_functions : require\n\
         #extension GL_EXT_ray_query : require\n\
         #extension GL_KHR_shader_subgroup_basic : require\n\
         #extension GL_KHR_shader_subgroup_vote : require\n\
         #extension GL_KHR_shader_subgroup_arithmetic : require\n\
         #extension GL_KHR_shader_subgroup_ballot : require\n\
         #extension GL_KHR_shader_subgroup_shuffle : require\n\
         #extension GL_KHR_shader_subgroup_shuffle_relative : require\n\
         #extension GL_KHR_shader_subgroup_quad : require\n\
         layout(local_size_x = 8) in;\n{body}\n"
    );
    ok(name, Stage::Compute, &src);
}

#[test]
fn feature_types_and_storage() {
    let scalars = [
        ("t_bool", "bool x = true; outb.u = x ? 1u : 0u;"),
        ("t_int", "int x = -7; outb.i = x + 3;"),
        ("t_uint", "uint x = 9u; outb.u = x * 2u;"),
        ("t_float", "float x = 1.5f; outb.f = x - 0.5f;"),
        ("t_double", "double x = 1.25lf; outb.f = float(x + 2.0lf);"),
        ("t_f16", "float16_t x = 1.5hf; outb.f = float(x + 0.5hf);"),
        ("t_i8", "int8_t x = int8_t(-3); outb.i = int(x);"),
        ("t_u8", "uint8_t x = uint8_t(200); outb.u = uint(x);"),
        ("t_i16", "int16_t x = int16_t(-500); outb.i = int(x);"),
        ("t_u16", "uint16_t x = uint16_t(60000); outb.u = uint(x);"),
        ("t_i64", "int64_t x = -123456l; outb.i = int(x);"),
        ("t_u64", "uint64_t x = 987654ul; outb.u = uint(x);"),
        ("t_bvec", "bvec2 a = bvec2(true, false); bvec3 b = bvec3(a, true); bvec4 c = bvec4(b, false); outb.u = c.x ? 1u : 0u;"),
        ("t_ivec", "ivec2 a = ivec2(1, 2); ivec3 b = ivec3(a, 3); ivec4 c = ivec4(b, 4); outb.i = c.w;"),
        ("t_uvec", "uvec2 a = uvec2(1u, 2u); uvec3 b = uvec3(a, 3u); uvec4 c = uvec4(b, 4u); outb.u = c.z;"),
        ("t_vec", "vec2 a = vec2(1.0, 2.0); vec3 b = vec3(a, 3.0); vec4 c = vec4(b, 4.0); outb.f = c.y;"),
        ("t_dvec", "dvec4 a = dvec4(1.0lf, 2.0lf, 3.0lf, 4.0lf); outb.f = float(a.x + a.w);"),
        ("t_f16vec", "f16vec4 a = f16vec4(1.0hf); outb.f = float(a.x);"),
        ("t_i8vec", "i8vec4 a = i8vec4(int8_t(1)); outb.i = int(a.x);"),
        ("t_u8vec", "u8vec4 a = u8vec4(uint8_t(2)); outb.u = uint(a.y);"),
        ("t_i16vec", "i16vec3 a = i16vec3(int16_t(3)); outb.i = int(a.z);"),
        ("t_u16vec", "u16vec2 a = u16vec2(uint16_t(4)); outb.u = uint(a.x);"),
        ("t_i64vec", "i64vec2 a = i64vec2(5l, 6l); outb.i = int(a.y);"),
        ("t_u64vec", "u64vec2 a = u64vec2(7ul, 8ul); outb.u = uint(a.x);"),
        ("t_mat2", "mat2 m = mat2(1.0, 2.0, 3.0, 4.0); outb.f = m[0][1];"),
        ("t_mat3", "mat3 m = mat3(1.0); mat3 n = mat3(m); outb.f = n[2][2];"),
        ("t_mat4", "mat4 m = mat4(2.0); mat3 k = mat3(m); mat4 p = mat4(k); outb.f = p[3][3];"),
        ("t_mat_rect", "mat2x3 a = mat2x3(vec3(1.0), vec3(2.0)); mat3x2 b = transpose(a); mat2x2 c = b * a; outb.f = c[0][0];"),
        ("t_dmat", "dmat4 m = dmat4(1.0lf); outb.f = float(m[0][0]);"),
        ("t_f16mat", "f16mat3 m = f16mat3(1.0hf); outb.f = float(m[1][1]);"),
    ];
    for (n, stmt) in scalars {
        comp(n, &format!("layout(set=0,binding=0,std430) buffer O {{ uint u; int i; float f; }} outb;\nvoid main() {{ {stmt} }}"));
    }
    comp("storage_8_16_64",
        "layout(set=0,binding=0,scalar) buffer S { uint8_t a; int8_t b; uint16_t c; int16_t d; float16_t e; uint64_t f; int64_t g; double h; } s;\n\
         void main() { s.a = uint8_t(1); s.b = int8_t(-2); s.c = uint16_t(3); s.d = int16_t(-4); s.e = 1.0hf; s.f = 5ul; s.g = -6l; s.h = 2.0lf; }");
}

#[test]
fn feature_operators_swizzles_structs_arrays() {
    let ops = [
        ("op_vec_add", "vec4 a = vec4(1.0); vec4 b = vec4(2.0); o.f = (a + b).x + (a + 3.0).y + (3.0 + a).z;"),
        ("op_vec_sub", "vec4 a = vec4(5.0); o.f = (a - vec4(1.0)).x + (a - 2.0).y + (10.0 - a).z;"),
        ("op_vec_mul", "vec3 a = vec3(2.0); o.f = (a * vec3(3.0)).x + (a * 4.0).y + (5.0 * a).z;"),
        ("op_vec_div", "vec2 a = vec2(8.0); o.f = (a / vec2(2.0)).x + (a / 4.0).y + (16.0 / a).x;"),
        ("op_vec_eq", "bool e = vec3(1.0) == vec3(1.0); bool ne = ivec2(1,2) != ivec2(1,3); o.u = (e && ne) ? 1u : 0u;"),
        ("op_bool_eq", "bool e = (true == false); bool ne = (true != false); bvec2 q = equal(bvec2(true,false), bvec2(true,true)); o.u = (e || ne || q.x) ? 1u : 0u;"),
        ("op_ivec_shift", "ivec4 v = ivec4(1,2,3,4); ivec4 w = (v << 2) >> 1; uvec2 u = uvec2(4u,8u) >> uvec2(1u,2u); o.i = w.w + int(u.x);"),
        ("op_ivec_bit", "ivec3 a = ivec3(1,3,5); ivec3 b = (~a ^ ivec3(7)) & ivec3(15) | ivec3(2); o.i = b.x;"),
        ("op_mat_addsub", "mat4 a = mat4(1.0); mat4 b = mat4(2.0); mat4 c = (a + b) - (a * 0.5); o.f = c[0][0];"),
        ("op_mat_divneg", "mat2 a = mat2(4.0); mat2 b = -a / 2.0; mat2 c = b + 1.0 - 0.5; o.f = c[0][0];"),
        ("op_mat_mul", "mat4 m = mat4(1.0); vec4 v = vec4(1.0,2.0,3.0,4.0); vec4 r = m * v; vec4 l = v * m; mat4 p = m * m; o.f = r.x + l.y + p[0][0];"),
        ("op_mat_eq", "mat2 a = mat2(1.0); mat2 b = mat2(1.0); o.u = (a == b && !(a != b)) ? 1u : 0u;"),
        ("swz_lhs_single", "vec4 v = vec4(0.0); v.w = 3.0; v.r = 1.0; v.t = 2.0; o.f = v.x + v.y + v.w;"),
        ("swz_lhs_multi", "vec4 v = vec4(1.0,2.0,3.0,4.0); v.wz = vec2(9.0, 8.0); v.xy = v.yx; o.f = v.x + v.w;"),
        ("swz_lhs_chain", "vec4 v = vec4(1.0,2.0,3.0,4.0); v.xyz.zy = vec2(7.0, 6.0); o.f = v.y + v.z;"),
        ("swz_lhs_scalar", "vec3 v = vec3(0.0); v.xy = 4.0; o.f = v.x + v.y + v.z;"),
        ("swz_index", "vec4 v = vec4(1.0,2.0,3.0,4.0); o.f = v.zw[1] + v[2];"),
        ("arr_of_arr", "float g[2][3]; g[1][2] = 4.5; o.f = g[1][2];"),
        ("arr_of_arr_shared", "float a = 1.0; float m[4][2]; for (int i=0;i<4;i++) for (int j=0;j<2;j++) m[i][j]=a; o.f = m[3][1];"),
        ("const_arr_init", "const float lut[4] = { 1.0, 2.0, 3.0, 4.0 }; o.f = lut[2];"),
        ("const_arr_unsized", "const float lut[] = float[](1.0, 2.0, 5.0); o.f = lut[2] + float(lut.length());"),
        ("const_arr_struct", "const vec2 pts[2] = vec2[](vec2(1.0,2.0), vec2(3.0,4.0)); o.f = pts[1].y;"),
        ("unary_incdec", "int x = 1; int a = ++x; int b = x--; o.i = a + b + x;"),
        ("compound_assign", "uint x = 5u; x += 3u; x -= 1u; x *= 2u; x /= 2u; x %= 5u; x <<= 2u; x >>= 1u; x |= 8u; x &= 15u; x ^= 3u; o.u = x;"),
        ("ternary_nested", "uint k = gl_GlobalInvocationID.x; o.f = (k == 0u) ? 1.0 : ((k == 1u) ? 2.0 : 3.0);"),
    ];
    for (n, s) in ops {
        comp(n, &format!("layout(set=0,binding=0,std430) buffer O {{ uint u; int i; float f; }} o;\nvoid main() {{ {s} }}"));
    }
    comp("struct_in_struct_eq",
        "struct A { vec2 p; float w; };\nstruct B { A inner; int tag; };\n\
         layout(set=0,binding=0,std430) buffer O { B out_b; uint eq; } o;\n\
         void main() { B x = B(A(vec2(1.0, 2.0), 3.0), 4); B y = x; o.out_b = x; o.eq = (x == y) ? 1u : 0u; }");
    comp("global_const_array",
        "const float G[4] = { 0.25, 0.5, 0.75, 1.0 };\n\
         layout(set=0,binding=0,std430) buffer O { float v; } o;\n\
         void main() { o.v = G[gl_GlobalInvocationID.x & 3u]; }");
    comp("struct_array_field",
        "struct S { vec4 rows[3]; };\nlayout(set=0,binding=0,std430) buffer O { S s[2]; } o;\n\
         void main() { o.s[0].rows[2].zw = vec2(1.0, 2.0); }");
}

#[test]
fn feature_control_flow_functions_macros() {
    comp("cf_switch_neg_fallthrough",
        "layout(set=0,binding=0,std430) buffer O { int r; } o;\n\
         void main() { int x = int(gl_GlobalInvocationID.x) - 2; int y = 0;\n\
         switch (x) { case -1: y += 1; case 0: y += 2; break; case 1: y = 9; break; default: y = -5; break; } o.r = y; }");
    comp("cf_nested_loops_break_continue",
        "layout(set=0,binding=0,std430) buffer O { int r; } o;\n\
         void main() { int s = 0; for (int i=0;i<8;i++) { if (i==2) continue; int j=0;\n\
         while (j<8) { j++; if (j==3) continue; if (j>5) break; s += i*j; } if (s>50) break; } o.r = s; }");
    comp("cf_dowhile",
        "layout(set=0,binding=0,std430) buffer O { int r; } o;\n\
         void main() { int i = 0; do { i++; } while (i < 5); o.r = i; }");
    comp("cf_early_return",
        "layout(set=0,binding=0,std430) buffer O { float r; } o;\n\
         float f(float x) { if (x < 0.0) return -1.0; if (x == 0.0) return 0.0; return sqrt(x); }\n\
         void main() { o.r = f(float(gl_GlobalInvocationID.x) - 2.0); }");
    comp("fn_inout_elem_swizzle",
        "layout(set=0,binding=0,std430) buffer O { float arr[4]; vec4 v; } o;\n\
         void bump(inout float x) { x = x * 2.0 + 1.0; }\n\
         void swap2(inout vec2 p) { p = p.yx; }\n\
         void main() { bump(o.arr[1]); swap2(o.v.zw); }");
    comp("fn_overloading",
        "layout(set=0,binding=0,std430) buffer O { float f; int i; } o;\n\
         int add_one(int x) { return x + 1; }\n\
         float add_one(float x) { return x + 1.5; }\n\
         vec2 add_one(vec2 x) { return x + vec2(2.0); }\n\
         void main() { o.i = add_one(3); o.f = add_one(2.0) + add_one(vec2(1.0)).x; }");
    comp("fn_proto_and_overload",
        "float helper(float x); int helper(int x);\n\
         layout(set=0,binding=0,std430) buffer O { float f; } o;\n\
         void main() { o.f = helper(1.0) + float(helper(2)); }\n\
         float helper(float x) { return x * 2.0; }\nint helper(int x) { return x + 3; }");
    comp("macro_functions",
        "#define SQR(x) ((x) * (x))\n#define MAX2(a, b) ((a) > (b) ? (a) : (b))\n\
         #define MAKE_VAR(n) val_##n\n\
         layout(set=0,binding=0,std430) buffer O { float f; } o;\n\
         void main() { float MAKE_VAR(0) = SQR(3.0); o.f = MAX2(MAKE_VAR(0), 4.0); }");
    comp("spec_constants_and_local_size_id",
        "layout(local_size_x_id = 0, local_size_y = 2) in;\n\
         layout(constant_id = 1) const float SCALE = 2.5;\n\
         layout(constant_id = 2) const bool FLAG = true;\n\
         layout(set=0,binding=0,std430) buffer O { float f; uint s; } o;\n\
         void main() { o.f = FLAG ? SCALE : 0.0; o.s = gl_WorkGroupSize.x; }");
    comp("unsized_len_ssbo",
        "layout(set=0,binding=0,std430) buffer B { uint hdr; uint data[]; } b;\n\
         layout(set=0,binding=1,std430) buffer O { int n; } o;\n\
         void main() { o.n = b.data.length(); }");
    comp("unsized_len_anon",
        "layout(set=0,binding=0,std430) buffer B { float vals[]; };\n\
         layout(set=0,binding=1,std430) buffer O { int n; } o;\n\
         void main() { o.n = vals.length(); }");
    comp("shared_arrays_and_barriers",
        "shared float tile[8][8];\nshared uint counter;\n\
         layout(set=0,binding=0,std430) buffer O { float f; } o;\n\
         void main() { uint l = gl_LocalInvocationID.x; tile[l][0] = float(l); memoryBarrierShared(); barrier();\n\
         if (l == 0u) counter = 0u; groupMemoryBarrier(); barrier(); atomicAdd(counter, 1u); o.f = tile[l][0]; }");
}

#[test]
fn feature_builtins_every_overload() {
    let builtins = [
        ("bi_round", "o.f = round(1.5) + round(vec2(1.2, 2.7)).x;"),
        ("bi_roundEven", "o.f = roundEven(2.5) + roundEven(vec3(1.5)).y;"),
        ("bi_trunc", "o.f = trunc(-1.7) + trunc(vec4(2.9)).x;"),
        ("bi_abs", "o.f = abs(-2.0) + abs(vec2(-1.0, 2.0)).x + float(abs(-5) + abs(ivec2(-1, 2)).x);"),
        ("bi_sign", "o.f = sign(-3.0) + sign(vec2(0.0, 2.0)).y + float(sign(-4));"),
        ("bi_floor_ceil_fract", "o.f = floor(1.7) + ceil(1.2) + fract(2.75);"),
        ("bi_mod", "o.f = mod(5.5, 2.0) + mod(vec2(5.5, 4.2), 2.0).x + mod(vec2(5.5, 4.2), vec2(2.0)).y;"),
        ("bi_rad_deg", "o.f = radians(180.0) + degrees(3.14159);"),
        ("bi_trig", "o.f = sin(1.0) + cos(1.0) + tan(0.5) + asin(0.5) + acos(0.5) + atan(1.0) + atan(1.0, 2.0);"),
        ("bi_hyp", "o.f = sinh(0.5) + cosh(0.5) + tanh(0.5) + asinh(0.5) + acosh(1.5) + atanh(0.5);"),
        ("bi_exp_log", "o.f = pow(2.0, 3.0) + exp(1.0) + log(2.0) + exp2(3.0) + log2(8.0) + sqrt(9.0) + inversesqrt(4.0);"),
        ("bi_min_max", "o.f = min(1.0, 2.0) + min(vec2(1.0,3.0), 2.0).x + min(2.0, vec2(1.0,3.0)).x + max(1.0, vec2(0.0,4.0)).y;"),
        ("bi_min_max_int", "o.i = min(-1, 2) + max(-1, 2) + int(min(3u, 5u) + max(3u, 5u));"),
        ("bi_clamp", "o.f = clamp(3.0, 0.0, 1.0) + clamp(vec3(-1.0, 0.5, 2.0), 0.0, 1.0).z; o.i = clamp(-5, 0, 10) + int(clamp(5u, 1u, 3u));"),
        ("bi_mix", "o.f = mix(0.0, 10.0, 0.5) + mix(vec2(0.0), vec2(2.0), 0.5).x + mix(vec2(0.0), vec2(2.0), bvec2(true, false)).x;"),
        ("bi_step_smooth", "o.f = step(0.5, 0.7) + step(vec2(0.5), vec2(0.2, 0.8)).y + smoothstep(0.0, 1.0, 0.5) + smoothstep(vec2(0.0), vec2(1.0), vec2(0.5)).x;"),
        ("bi_fma", "o.f = fma(2.0, 3.0, 4.0) + fma(vec2(1.0), vec2(2.0), vec2(3.0)).x;"),
        ("bi_geom", "vec3 a=vec3(1,0,0), b=vec3(0,1,0); o.f = length(a) + distance(a,b) + dot(a,b) + cross(a,b).z + normalize(a+b).x + reflect(a,b).x + refract(a,b,0.5).y + faceforward(a,b,a).x;"),
        ("bi_mat_fns", "mat2 m = mat2(1.0, 2.0, 3.0, 4.0); o.f = determinant(m) + inverse(m)[0][0] + transpose(m)[1][0] + matrixCompMult(m, m)[1][1] + outerProduct(vec2(1.0), vec2(2.0))[0][1];"),
        ("bi_nan_inf", "bvec2 a = isnan(vec2(1.0)); bvec2 b = isinf(vec2(1.0)); o.u = (any(a) || all(b)) ? 1u : 0u;"),
        ("bi_vec_cmp", "bvec3 a = lessThan(vec3(1.0), vec3(2.0)); bvec3 b = greaterThanEqual(ivec3(2), ivec3(1)); bvec3 c = notEqual(uvec3(1u), uvec3(2u)); bvec3 d = lessThanEqual(vec3(1.0), vec3(1.0)); bvec3 e = greaterThan(vec3(2.0), vec3(1.0)); o.u = (all(a) && all(b) && all(c) && all(d) && all(e)) ? 1u : 0u;"),
        ("bi_ldexp_frexp_modf", "int ex; float ip; float fr = frexp(3.5, ex); float mf = modf(2.75, ip); o.f = ldexp(fr, ex) + mf + ip;"),
        ("bi_bits_cast", "int i = floatBitsToInt(1.0); uint u = floatBitsToUint(1.0); uint64_t u6 = doubleBitsToUint64(1.0lf); o.f = intBitsToFloat(i) + uintBitsToFloat(u) + float(uint64BitsToDouble(u6));"),
        ("bi_pack_half", "uint p = packHalf2x16(vec2(1.0, 2.0)); o.f = unpackHalf2x16(p).y;"),
        ("bi_pack_unorm2", "uint p = packUnorm2x16(vec2(0.2, 0.8)); o.f = unpackUnorm2x16(p).x;"),
        ("bi_pack_snorm2", "uint p = packSnorm2x16(vec2(-0.5, 0.5)); o.f = unpackSnorm2x16(p).y;"),
        ("bi_pack_unorm4", "uint p = packUnorm4x8(vec4(0.1, 0.2, 0.3, 0.4)); o.f = unpackUnorm4x8(p).w;"),
        ("bi_pack_snorm4", "uint p = packSnorm4x8(vec4(-1.0, 0.0, 0.5, 1.0)); o.f = unpackSnorm4x8(p).z;"),
        ("bi_pack_double", "double d = packDouble2x32(uvec2(1u, 2u)); uvec2 v = unpackDouble2x32(d); o.u = v.x + v.y;"),
        ("bi_pack_int64", "uint64_t u = packUint2x32(uvec2(1u, 2u)); int64_t i = packInt2x32(ivec2(3, 4)); o.u = unpackUint2x32(u).y + uint(unpackInt2x32(i).x);"),
        ("bi_bitops", "uint v = 0xf0u; uint x = bitfieldReverse(bitfieldInsert(v, 3u, 2, 2)); o.i = bitCount(v) + findLSB(v) + findMSB(v) + int(bitfieldExtract(x, 0, 4)) + findMSB(-5);"),
        ("bi_carry_mul", "uint c, b, msb, lsb; uint s = uaddCarry(0xffffffffu, 1u, c); uint d = usubBorrow(0u, 1u, b); umulExtended(10u, 20u, msb, lsb); o.u = s + c + d + b + msb + lsb;"),
        ("bi_imul_ext", "int msb, lsb; imulExtended(-3, 7, msb, lsb); o.i = msb + lsb;"),
    ];
    for (n, s) in builtins {
        comp(n, &format!("layout(set=0,binding=0,std430) buffer O {{ uint u; int i; float f; }} o;\nvoid main() {{ {s} }}"));
    }
}

#[test]
fn feature_bref_nonuniform_subgroups_rayquery_atomics() {
    comp("bref_recursive_and_arith",
        "layout(buffer_reference, scalar) buffer Node;\n\
         layout(buffer_reference, scalar) buffer Node { Node next; vec4 data; uint flag; };\n\
         layout(push_constant, scalar) uniform Pc { Node head; } pc;\n\
         layout(set=0,binding=0,std430) buffer O { vec4 outv; int64_t diff; uint flag; } o;\n\
         void main() {\n\
           Node p = pc.head + 2;\n\
           Node q = p - 1;\n\
           Node r = pc.head[3].next;\n\
           uint64_t a = uint64_t(p);\n\
           uvec2 u2 = uvec2(q);\n\
           Node rebuilt = Node(u2);\n\
           o.diff = p - q;\n\
           o.outv = rebuilt.data + r.data;\n\
           o.flag = atomicAdd(p.flag, 1u) + ((p != Node(a)) ? 1u : 0u);\n\
         }");
    comp("bref_atomics_all",
        "layout(buffer_reference, scalar) buffer A { uint u; int i; };\n\
         layout(push_constant, scalar) uniform Pc { A a; } pc;\n\
         void main() {\n\
           atomicAdd(pc.a.u, 1u); atomicMin(pc.a.u, 5u); atomicMax(pc.a.u, 2u);\n\
           atomicAnd(pc.a.u, 7u); atomicOr(pc.a.u, 1u); atomicXor(pc.a.u, 3u);\n\
           atomicExchange(pc.a.u, 9u); atomicCompSwap(pc.a.u, 9u, 0u);\n\
           atomicMin(pc.a.i, -2); atomicMax(pc.a.i, 4);\n\
         }");
    comp("nonuniform_all_places",
        "layout(set=0,binding=0) uniform texture2D texs[];\n\
         layout(set=0,binding=1) uniform image2D imgs[];\n\
         layout(set=0,binding=2) uniform sampler smps[];\n\
         layout(set=0,binding=3,std430) buffer B { float x; } bufs[];\n\
         layout(set=0,binding=4,std140) uniform U { float y; } ubos[];\n\
         void main() {\n\
           uint i = gl_GlobalInvocationID.x;\n\
           uint ni = nonuniformEXT(i);\n\
           vec4 c = textureLod(sampler2D(texs[nonuniformEXT(i)], smps[ni]), vec2(0.5), 0);\n\
           float v = bufs[nonuniformEXT(i)].x + ubos[nonuniformEXT(i)].y;\n\
           imageStore(imgs[nonuniformEXT(i)], ivec2(0), c + v);\n\
         }");
    let sg_ops = [
        ("sg_vote", "bool a = subgroupAll(true); bool b = subgroupAny(false); bool c = subgroupAllEqual(gl_SubgroupInvocationID); bool e = subgroupElect(); o.u = (a||b||c||e)?1u:0u;"),
        ("sg_ballot", "uvec4 m = subgroupBallot(true); bool ib = subgroupInverseBallot(m); bool be = subgroupBallotBitExtract(m, 0u); o.u = subgroupBallotBitCount(m) + subgroupBallotInclusiveBitCount(m) + subgroupBallotExclusiveBitCount(m) + subgroupBallotFindLSB(m) + subgroupBallotFindMSB(m) + (ib||be?1u:0u);"),
        ("sg_bcast", "o.f = subgroupBroadcast(1.0, 0u) + subgroupBroadcastFirst(2.0);"),
        ("sg_shuffle", "uint v = gl_SubgroupInvocationID; o.u = subgroupShuffle(v, 0u) + subgroupShuffleXor(v, 1u) + subgroupShuffleUp(v, 1u) + subgroupShuffleDown(v, 1u);"),
        ("sg_quad", "float v = float(gl_SubgroupInvocationID); o.f = subgroupQuadBroadcast(v, 0u) + subgroupQuadSwapHorizontal(v) + subgroupQuadSwapVertical(v) + subgroupQuadSwapDiagonal(v);"),
        ("sg_arith_f", "float x = 1.0; o.f = subgroupAdd(x) + subgroupMul(x) + subgroupMin(x) + subgroupMax(x) + subgroupInclusiveAdd(x) + subgroupExclusiveAdd(x);"),
        ("sg_arith_u", "uint x = 1u; o.u = subgroupAdd(x) + subgroupMul(x) + subgroupMin(x) + subgroupMax(x) + subgroupAnd(x) + subgroupOr(x) + subgroupXor(x) + subgroupInclusiveMax(x) + subgroupExclusiveMin(x);"),
        ("sg_barriers", "subgroupBarrier(); subgroupMemoryBarrier(); subgroupMemoryBarrierBuffer(); subgroupMemoryBarrierShared(); subgroupMemoryBarrierImage(); o.u = gl_SubgroupSize + gl_SubgroupID + gl_NumSubgroups + gl_SubgroupEqMask.x + gl_SubgroupLtMask.x;"),
    ];
    for (n, s) in sg_ops {
        comp(n, &format!("layout(set=0,binding=0,std430) buffer O {{ uint u; float f; }} o;\nvoid main() {{ {s} }}"));
    }
    comp("rq_u64_addr",
        "layout(push_constant, scalar) uniform Pc { uint64_t tlas_addr; } pc;\n\
         layout(set=0,binding=0,std430) buffer O { float t; int pid; } o;\n\
         void main() {\n\
           accelerationStructureEXT tlas = accelerationStructureEXT(pc.tlas_addr);\n\
           rayQueryEXT rq;\n\
           rayQueryInitializeEXT(rq, tlas, gl_RayFlagsOpaqueEXT, 0xffu, vec3(0.0), 0.01, vec3(0,0,-1), 100.0);\n\
           while (rayQueryProceedEXT(rq)) {\n\
             if (rayQueryGetIntersectionTypeEXT(rq, false) == gl_RayQueryCandidateIntersectionAABBEXT) {\n\
               bool opq = rayQueryGetIntersectionCandidateAABBOpaqueEXT(rq);\n\
               if (!opq) rayQueryGenerateIntersectionEXT(rq, 1.0);\n\
             } else { rayQueryConfirmIntersectionEXT(rq); }\n\
           }\n\
           if (rayQueryGetIntersectionTypeEXT(rq, true) == gl_RayQueryCommittedIntersectionTriangleEXT) {\n\
             o.t = rayQueryGetIntersectionTEXT(rq, true);\n\
             o.pid = rayQueryGetIntersectionPrimitiveIndexEXT(rq, true);\n\
           } else { rayQueryTerminateEXT(rq); }\n\
         }");
    comp("rq_uvec2_addr",
        "layout(push_constant, scalar) uniform Pc { uvec2 tlas_addr; } pc;\n\
         layout(set=0,binding=0,std430) buffer O { vec2 bary; uint ff; mat4x3 m; vec3 odir; } o;\n\
         void main() {\n\
           accelerationStructureEXT tlas = accelerationStructureEXT(pc.tlas_addr);\n\
           rayQueryEXT rq;\n\
           rayQueryInitializeEXT(rq, tlas, gl_RayFlagsNoneEXT, 0xffu, vec3(0), 0.0, vec3(0,1,0), 50.0);\n\
           while (rayQueryProceedEXT(rq)) {}\n\
           o.bary = rayQueryGetIntersectionBarycentricsEXT(rq, true);\n\
           o.ff = rayQueryGetIntersectionFrontFaceEXT(rq, true) ? 1u : 0u;\n\
           o.m = rayQueryGetIntersectionObjectToWorldEXT(rq, true);\n\
           o.odir = rayQueryGetIntersectionObjectRayDirectionEXT(rq, true) + rayQueryGetWorldRayOriginEXT(rq) + rayQueryGetWorldRayDirectionEXT(rq);\n\
         }");
    comp("img_atomics_all",
        "layout(set=0,binding=0,r32ui) uniform uimage2D uimg;\n\
         layout(set=0,binding=1,r32i) uniform iimage2D iimg;\n\
         void main() {\n\
           ivec2 p = ivec2(0, 0);\n\
           imageAtomicAdd(uimg, p, 1u); imageAtomicMin(uimg, p, 2u); imageAtomicMax(uimg, p, 3u);\n\
           imageAtomicAnd(uimg, p, 7u); imageAtomicOr(uimg, p, 1u); imageAtomicXor(uimg, p, 3u);\n\
           imageAtomicExchange(uimg, p, 9u); imageAtomicCompSwap(uimg, p, 9u, 0u);\n\
           imageAtomicAdd(iimg, p, -1); imageAtomicMin(iimg, p, -5); imageAtomicMax(iimg, p, 5);\n\
         }");
}

#[test]
fn feature_stages_textures_mesh_task_frag() {
    let task_src = "#version 460\n#extension GL_EXT_mesh_shader : require\n\
        layout(local_size_x = 32) in;\n\
        struct Payload { uint base; uint count; };\n\
        taskPayloadSharedEXT Payload payload;\n\
        void main() { payload.base = gl_WorkGroupID.x; payload.count = 4u; EmitMeshTasksEXT(4u, 1u, 1u); }";
    ok("task_payload", Stage::Task, task_src);

    let mesh_src = "#version 460\n#extension GL_EXT_mesh_shader : require\n\
        layout(local_size_x = 32) in;\n\
        layout(triangles, max_vertices = 3, max_primitives = 1) out;\n\
        struct Payload { uint base; uint count; };\n\
        taskPayloadSharedEXT Payload payload;\n\
        layout(location = 0) out vec2 vUv[];\n\
        layout(location = 1) perprimitiveEXT out vec4 pCol[];\n\
        void main() {\n\
          SetMeshOutputsEXT(3u, 1u);\n\
          gl_MeshVerticesEXT[0].gl_Position = vec4(-1,-1,0,1);\n\
          gl_MeshVerticesEXT[1].gl_Position = vec4( 1,-1,0,1);\n\
          gl_MeshVerticesEXT[2].gl_Position = vec4( 0, 1,0,1);\n\
          vUv[0] = vec2(0); vUv[1] = vec2(1,0); vUv[2] = vec2(0.5,1);\n\
          gl_PrimitiveTriangleIndicesEXT[0] = uvec3(0,1,2);\n\
          gl_MeshPrimitivesEXT[0].gl_Layer = int(payload.base);\n\
          gl_MeshPrimitivesEXT[0].gl_ViewportIndex = 0;\n\
          gl_MeshPrimitivesEXT[0].gl_CullPrimitiveEXT = false;\n\
          pCol[0] = vec4(1,0,0,1);\n\
        }";
    ok("mesh_per_prim_layer", Stage::Mesh, mesh_src);

    let mesh_lines = "#version 460\n#extension GL_EXT_mesh_shader : require\n\
        layout(local_size_x = 1) in; layout(lines, max_vertices = 2, max_primitives = 1) out;\n\
        void main() { SetMeshOutputsEXT(2u,1u); gl_MeshVerticesEXT[0].gl_Position=vec4(0); gl_MeshVerticesEXT[1].gl_Position=vec4(1); gl_PrimitiveLineIndicesEXT[0]=uvec2(0,1); }";
    ok("mesh_lines", Stage::Mesh, mesh_lines);

    let mesh_pts = "#version 460\n#extension GL_EXT_mesh_shader : require\n\
        layout(local_size_x = 1) in; layout(points, max_vertices = 1, max_primitives = 1) out;\n\
        void main() { SetMeshOutputsEXT(1u,1u); gl_MeshVerticesEXT[0].gl_Position=vec4(0); gl_MeshVerticesEXT[0].gl_PointSize=2.0; gl_PrimitivePointIndicesEXT[0]=0u; }";
    ok("mesh_points", Stage::Mesh, mesh_pts);

    let vert_layer = "#version 460\n\
        layout(location = 0) in vec3 pos;\nlayout(location = 0) out vec3 vPos;\n\
        void main() { gl_Position = vec4(pos, 1.0); gl_Layer = gl_InstanceIndex; gl_ViewportIndex = 0; vPos = pos; }";
    ok("vert_layer_iface", Stage::Vertex, vert_layer);

    let frag_src = "#version 460\n\
        layout(early_fragment_tests) in;\n\
        layout(depth_greater) out float gl_FragDepth;\n\
        layout(location = 0) in vec2 uv;\n\
        layout(location = 1) flat in int layer;\n\
        layout(location = 0) out vec4 col;\n\
        layout(set=0,binding=0) uniform sampler2D tex;\n\
        layout(set=0,binding=1) uniform sampler2DShadow sh;\n\
        void main() {\n\
          vec2 dx = dFdx(uv); vec2 dy = dFdy(uv); vec2 fw = fwidth(uv);\n\
          vec2 dxf = dFdxFine(uv); vec2 dyc = dFdyCoarse(uv); vec2 fwf = fwidthFine(uv);\n\
          vec4 g = textureGather(tex, uv, 0);\n\
          vec4 go = textureGatherOffset(tex, uv, ivec2(1, -1), 1);\n\
          vec4 gr = textureGrad(tex, uv, dxf, dyc);\n\
          vec4 gro = textureGradOffset(tex, uv, dx, dy, ivec2(1, 0));\n\
          vec4 lo = textureLodOffset(tex, uv, 0, ivec2(0, 1));\n\
          vec4 to = textureOffset(tex, uv, ivec2(1, 1), 0.5);\n\
          vec4 tf = texelFetch(tex, ivec2(gl_FragCoord.xy), 0);\n\
          vec4 tfo = texelFetchOffset(tex, ivec2(0,0), 0, ivec2(1,0));\n\
          ivec2 sz = textureSize(tex, 0);\n\
          int lv = textureQueryLevels(tex);\n\
          vec2 ql = textureQueryLod(tex, uv);\n\
          float sv = texture(sh, vec3(uv, 0.5));\n\
          vec4 sg = textureGather(sh, uv, 0.5);\n\
          vec4 pj = textureProj(tex, vec4(uv, 1.0, 1.0));\n\
          vec4 pjl = textureProjLod(tex, vec4(uv, 1.0, 1.0), 0.0);\n\
          vec2 ic = interpolateAtCentroid(uv);\n\
          if (!gl_FrontFacing || gl_HelperInvocation || col.a < 0.0) discard;\n\
          gl_FragDepth = gl_FragCoord.z * 0.5;\n\
          col = g + go + gr + gro + lo + to + tf + tfo + pj + pjl + vec4(fw, ql) + vec4(fwf, ic) + vec4(sv, float(sz.x+lv+layer), sg.x, 1.0);\n\
        }";
    ok("frag_all_tex_deriv_depth_discard", Stage::Fragment, frag_src);

    // Every texture / sampler / image kind (float, int, uint, 64-bit, shadow, MS, buffer, cube, array).
    let kinds = [
        "image1D", "image2D", "image3D", "imageCube", "image1DArray", "image2DArray", "imageCubeArray", "imageBuffer",
        "iimage1D", "iimage2D", "iimage3D", "iimageCube", "iimage1DArray", "iimage2DArray", "iimageCubeArray", "iimageBuffer",
        "uimage1D", "uimage2D", "uimage3D", "uimageCube", "uimage1DArray", "uimage2DArray", "uimageCubeArray", "uimageBuffer",
        "texture1D", "texture2D", "texture3D", "textureCube", "texture1DArray", "texture2DArray", "textureCubeArray", "textureBuffer",
        "texture2DMS", "texture2DMSArray",
        "itexture1D", "itexture2D", "itexture3D", "itextureCube", "itexture1DArray", "itexture2DArray", "itextureCubeArray", "itextureBuffer",
        "utexture1D", "utexture2D", "utexture3D", "utextureCube", "utexture1DArray", "utexture2DArray", "utextureCubeArray", "utextureBuffer",
        "sampler1D", "sampler2D", "sampler3D", "samplerCube", "sampler1DArray", "sampler2DArray", "samplerCubeArray", "samplerBuffer",
        "sampler2DMS", "sampler2DMSArray",
        "sampler1DShadow", "sampler2DShadow", "samplerCubeShadow", "sampler1DArrayShadow", "sampler2DArrayShadow", "samplerCubeArrayShadow",
        "isampler2D", "isampler3D", "isamplerCube", "isampler2DArray",
        "usampler2D", "usampler3D", "usamplerCube", "usampler2DArray",
    ];
    for k in kinds {
        comp(&format!("kind_{k}"), &format!("layout(set=0,binding=0) uniform {k} r;\nvoid main() {{}}"));
    }
    comp("img_rw_all_kinds",
        "layout(set=0,binding=0,rgba16f) uniform image2D fi;\n\
         layout(set=0,binding=1,rgba32i) uniform iimage2D ii;\n\
         layout(set=0,binding=2,rgba32ui) uniform uimage2D ui;\n\
         void main() {\n\
           vec4 a = imageLoad(fi, ivec2(0)); imageStore(fi, ivec2(0), a);\n\
           ivec4 b = imageLoad(ii, ivec2(0)); imageStore(ii, ivec2(0), b);\n\
           uvec4 c = imageLoad(ui, ivec2(0)); imageStore(ui, ivec2(0), c);\n\
           ivec2 s = imageSize(fi) + imageSize(ii) + imageSize(ui);\n\
           imageStore(ii, s, ivec4(1));\n\
         }");
}

/// Each of these once made a module that drivers can refuse, or crash on.
#[test]
fn layouts_early_returns_and_whole_numbers_are_valid() {
    let src = r#"
#version 460
#extension GL_EXT_buffer_reference : require
#extension GL_EXT_scalar_block_layout : require
layout(local_size_x = 1) in;
struct Pair { uint a; vec3 b; float c[3]; };
struct Two { Pair one; Pair two; };
layout(buffer_reference, scalar) buffer List { uvec3 groups; Two at[]; };
layout(push_constant, scalar) uniform Push { List list; Pair own; } push;

float early(float x) {
    if (x > 1.0) return 5.0;
    float sum = 0.0;
    for (int i = 0; i < 8; i++) sum += x * float(i);
    if (sum > 3.0) { if (sum > 4.0) return sum; sum += 1.0; }
    return sum * 2.0;
}
float from_loop(float x) {
    for (int i = 0; i < 8; i++) { if (x > float(i)) return float(i); }
    return x;
}
vec3 always(vec3 v, float x) {
    if (x > 0.5) {
        bool yes = true;
        if (yes) v += vec3(early(x), x, 1.0);
    }
    return v;
}
int constant_switch(int x) {
    switch (2) { case 2: if (x > 4) break; return 7; default: break; }
    return x;
}
void main() {
    ivec2 p = ivec2(gl_GlobalInvocationID.xy) * 2;
    uvec2 q = 3u * gl_GlobalInvocationID.xy;
    Two t = push.list.at[p.x];
    t.two = push.own;
    Pair last = t.one;
    push.list.at[q.y] = t;
    push.list.at[1].one = last;
    push.list.at[2].two.b.y = early(last.b.x) + from_loop(last.c[1]) + float(constant_switch(p.y)) + always(vec3(p, 1), last.c[0]).x;
    atomicMax(push.list.groups.y, q.x);
}
"#;
    let out = compile_simple(src, "strict", Stage::Compute).unwrap_or_else(|e| panic!("{e}"));
    crate::tests::spirv_val_check(&out.spirv, "strict");
}
