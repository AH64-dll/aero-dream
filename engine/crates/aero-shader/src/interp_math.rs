//! Software math and IEEE-754 half-precision helpers for the CPU SPIR-V interpreter.
use crate::spirv;

/// Convert IEEE-754 binary16 bits to `f32`.
pub fn f16_to_f32(h: u16) -> f32 {
    let sign = ((h & 0x8000) as u32) << 16;
    let exp = ((h >> 10) & 0x1f) as u32;
    let mant = (h & 0x03ff) as u32;
    if exp == 0 {
        if mant == 0 {
            return f32::from_bits(sign);
        }
        let mut m = mant;
        let mut e = -14i32;
        while (m & 0x0400) == 0 {
            m <<= 1;
            e -= 1;
        }
        let bits = sign | (((e + 127) as u32) << 23) | ((m & 0x03ff) << 13);
        return f32::from_bits(bits);
    }
    if exp == 31 {
        let bits = sign | 0x7f80_0000 | (mant << 13);
        return f32::from_bits(bits);
    }
    let bits = sign | ((exp + 127 - 15) << 23) | (mant << 13);
    f32::from_bits(bits)
}

/// Convert `f32` to IEEE-754 binary16 bits.
pub fn f32_to_f16(v: f32) -> u16 {
    crate::emit_decl::f32_to_f16(v)
}

/// Value stored in the interpreter's SSA registers and memory slots.
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Bool(bool),
    U32(u32),
    U64(u64),
    F32(f32),
    F64(f64),
    Vec(Vec<Val>),
    Mat(Vec<Val>),
    Arr(Vec<Val>),
    Struct(Vec<Val>),
    Ptr(Ptr),
}

/// Addressable memory target inside the interpreter.
#[derive(Clone, Debug, PartialEq)]
pub enum Ptr {
    Local(u32, u32, Vec<usize>),
    Global(u32, Vec<usize>),
    Buffer { set: u32, binding: u32, offset: u64, stride_path: Vec<usize> },
    PushConst(u64),
    Shared(u32, Vec<usize>),
    PhysAddr(u64),
}

impl Val {
    pub fn as_u32(&self) -> u32 {
        match self {
            Val::U32(v) => *v,
            Val::Bool(b) => if *b { 1 } else { 0 },
            Val::F32(f) => f.to_bits(),
            Val::U64(v) => *v as u32,
            Val::F64(f) => *f as u32,
            _ => 0,
        }
    }
    pub fn as_i32(&self) -> i32 {
        self.as_u32() as i32
    }
    pub fn as_u64(&self) -> u64 {
        match self {
            Val::U64(v) => *v,
            Val::U32(v) => *v as u64,
            Val::Bool(b) => if *b { 1 } else { 0 },
            Val::Ptr(Ptr::PhysAddr(a)) => *a,
            _ => 0,
        }
    }
    pub fn as_f32(&self) -> f32 {
        match self {
            Val::F32(f) => *f,
            Val::F64(f) => *f as f32,
            Val::U32(v) => f32::from_bits(*v),
            _ => 0.0,
        }
    }
    pub fn as_bool(&self) -> bool {
        match self {
            Val::Bool(b) => *b,
            Val::U32(v) => *v != 0,
            Val::U64(v) => *v != 0,
            _ => false,
        }
    }
}

/// Evaluate a GLSL.std.450 extended instruction on interpreted `Val`s.
pub fn eval_glsl_ext(ext_op: u32, args: &[Val]) -> Val {
    let map1 = |v: &Val, f: fn(f32) -> f32| match v {
        Val::F32(x) => Val::F32(f(*x)),
        Val::Vec(xs) => Val::Vec(xs.iter().map(|c| Val::F32(f(c.as_f32()))).collect()),
        other => other.clone(),
    };
    let map2 = |a: &Val, b: &Val, f: fn(f32, f32) -> f32| match (a, b) {
        (Val::F32(x), Val::F32(y)) => Val::F32(f(*x, *y)),
        (Val::Vec(xs), Val::Vec(ys)) => {
            Val::Vec(xs.iter().zip(ys).map(|(p, q)| Val::F32(f(p.as_f32(), q.as_f32()))).collect())
        }
        (Val::Vec(xs), y) => Val::Vec(xs.iter().map(|p| Val::F32(f(p.as_f32(), y.as_f32()))).collect()),
        _ => a.clone(),
    };
    let map3 = |a: &Val, b: &Val, c: &Val, f: fn(f32, f32, f32) -> f32| match (a, b, c) {
        (Val::F32(x), Val::F32(y), Val::F32(z)) => Val::F32(f(*x, *y, *z)),
        (Val::Vec(xs), Val::Vec(ys), Val::Vec(zs)) => Val::Vec(
            xs.iter()
                .zip(ys)
                .zip(zs)
                .map(|((p, q), r)| Val::F32(f(p.as_f32(), q.as_f32(), r.as_f32())))
                .collect(),
        ),
        (Val::Vec(xs), y, z) => Val::Vec(
            xs.iter().map(|p| Val::F32(f(p.as_f32(), y.as_f32(), z.as_f32()))).collect(),
        ),
        _ => a.clone(),
    };
    match ext_op {
        spirv::GLSL_ROUND => map1(&args[0], |x| x.round()),
        spirv::GLSL_ROUND_EVEN => map1(&args[0], |x| x.round_ties_even()),
        spirv::GLSL_TRUNC => map1(&args[0], |x| x.trunc()),
        spirv::GLSL_F_ABS => map1(&args[0], |x| x.abs()),
        spirv::GLSL_S_ABS => match &args[0] {
            Val::U32(x) => Val::U32((*x as i32).wrapping_abs() as u32),
            Val::Vec(xs) => Val::Vec(xs.iter().map(|c| Val::U32(c.as_i32().wrapping_abs() as u32)).collect()),
            other => other.clone(),
        },
        spirv::GLSL_F_SIGN => map1(&args[0], |x| if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { 0.0 }),
        spirv::GLSL_S_SIGN => Val::U32(args[0].as_i32().signum() as u32),
        spirv::GLSL_FLOOR => map1(&args[0], |x| x.floor()),
        spirv::GLSL_CEIL => map1(&args[0], |x| x.ceil()),
        spirv::GLSL_FRACT => map1(&args[0], |x| x - x.floor()),
        spirv::GLSL_RADIANS => map1(&args[0], |x| x * (std::f32::consts::PI / 180.0)),
        spirv::GLSL_DEGREES => map1(&args[0], |x| x * (180.0 / std::f32::consts::PI)),
        spirv::GLSL_SIN => map1(&args[0], |x| x.sin()),
        spirv::GLSL_COS => map1(&args[0], |x| x.cos()),
        spirv::GLSL_TAN => map1(&args[0], |x| x.tan()),
        spirv::GLSL_ASIN => map1(&args[0], |x| x.asin()),
        spirv::GLSL_ACOS => map1(&args[0], |x| x.acos()),
        spirv::GLSL_ATAN => map1(&args[0], |x| x.atan()),
        spirv::GLSL_SINH => map1(&args[0], |x| x.sinh()),
        spirv::GLSL_COSH => map1(&args[0], |x| x.cosh()),
        spirv::GLSL_TANH => map1(&args[0], |x| x.tanh()),
        spirv::GLSL_ATAN2 => map2(&args[0], &args[1], |y, x| y.atan2(x)),
        spirv::GLSL_POW => map2(&args[0], &args[1], |x, y| x.powf(y)),
        spirv::GLSL_EXP => map1(&args[0], |x| x.exp()),
        spirv::GLSL_LOG => map1(&args[0], |x| x.ln()),
        spirv::GLSL_EXP2 => map1(&args[0], |x| x.exp2()),
        spirv::GLSL_LOG2 => map1(&args[0], |x| x.log2()),
        spirv::GLSL_SQRT => map1(&args[0], |x| x.sqrt()),
        spirv::GLSL_INVERSE_SQRT => map1(&args[0], |x| 1.0 / x.sqrt()),
        spirv::GLSL_F_MIN => map2(&args[0], &args[1], |a, b| a.min(b)),
        spirv::GLSL_F_MAX => map2(&args[0], &args[1], |a, b| a.max(b)),
        spirv::GLSL_U_MIN => Val::U32(args[0].as_u32().min(args[1].as_u32())),
        spirv::GLSL_U_MAX => Val::U32(args[0].as_u32().max(args[1].as_u32())),
        spirv::GLSL_S_MIN => Val::U32(args[0].as_i32().min(args[1].as_i32()) as u32),
        spirv::GLSL_S_MAX => Val::U32(args[0].as_i32().max(args[1].as_i32()) as u32),
        spirv::GLSL_F_CLAMP => map3(&args[0], &args[1], &args[2], |x, lo, hi| x.clamp(lo, hi)),
        spirv::GLSL_U_CLAMP => Val::U32(args[0].as_u32().clamp(args[1].as_u32(), args[2].as_u32())),
        spirv::GLSL_S_CLAMP => {
            Val::U32(args[0].as_i32().clamp(args[1].as_i32(), args[2].as_i32()) as u32)
        }
        spirv::GLSL_F_MIX => map3(&args[0], &args[1], &args[2], |x, y, a| x + (y - x) * a),
        spirv::GLSL_STEP => map2(&args[0], &args[1], |edge, x| if x < edge { 0.0 } else { 1.0 }),
        spirv::GLSL_SMOOTH_STEP => map3(&args[0], &args[1], &args[2], |e0, e1, x| {
            let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        }),
        spirv::GLSL_FMA => map3(&args[0], &args[1], &args[2], |a, b, c| a * b + c),
        spirv::GLSL_LENGTH => Val::F32(vec_len(&args[0])),
        spirv::GLSL_DISTANCE => {
            let d = vec_sub(&args[0], &args[1]);
            Val::F32(vec_len(&d))
        }
        spirv::GLSL_NORMALIZE => {
            let len = vec_len(&args[0]);
            if len == 0.0 {
                args[0].clone()
            } else {
                map1(&args[0], |x| x).div_scalar(len)
            }
        }
        spirv::GLSL_CROSS => {
            if let (Val::Vec(a), Val::Vec(b)) = (&args[0], &args[1]) {
                let (ax, ay, az) = (a[0].as_f32(), a[1].as_f32(), a[2].as_f32());
                let (bx, by, bz) = (b[0].as_f32(), b[1].as_f32(), b[2].as_f32());
                Val::Vec(vec![
                    Val::F32(ay * bz - az * by),
                    Val::F32(az * bx - ax * bz),
                    Val::F32(ax * by - ay * bx),
                ])
            } else {
                Val::F32(0.0)
            }
        }
        spirv::GLSL_REFLECT => {
            let d = vec_dot(&args[1], &args[0]);
            let two_d = 2.0 * d;
            match (&args[0], &args[1]) {
                (Val::Vec(xs), Val::Vec(ys)) => Val::Vec(
                    xs.iter()
                        .zip(ys)
                        .map(|(i, n)| Val::F32(i.as_f32() - n.as_f32() * two_d))
                        .collect(),
                ),
                (x, y) => Val::F32(x.as_f32() - y.as_f32() * two_d),
            }
        }
        spirv::GLSL_PACK_HALF_2X16 => {
            if let Val::Vec(v) = &args[0] {
                let lo = f32_to_f16(v[0].as_f32()) as u32;
                let hi = f32_to_f16(v[1].as_f32()) as u32;
                Val::U32(lo | (hi << 16))
            } else {
                Val::U32(0)
            }
        }
        spirv::GLSL_UNPACK_HALF_2X16 => {
            let u = args[0].as_u32();
            Val::Vec(vec![
                Val::F32(f16_to_f32((u & 0xffff) as u16)),
                Val::F32(f16_to_f32((u >> 16) as u16)),
            ])
        }
        spirv::GLSL_PACK_UNORM_4X8 => {
            if let Val::Vec(v) = &args[0] {
                let mut res = 0u32;
                for i in 0..4 {
                    let q = (v[i].as_f32().clamp(0.0, 1.0) * 255.0).round() as u32;
                    res |= q << (i * 8);
                }
                Val::U32(res)
            } else {
                Val::U32(0)
            }
        }
        spirv::GLSL_UNPACK_UNORM_4X8 => {
            let u = args[0].as_u32();
            Val::Vec((0..4).map(|i| Val::F32(((u >> (i * 8)) & 0xff) as f32 / 255.0)).collect())
        }
        spirv::GLSL_FIND_I_LSB => {
            let x = args[0].as_u32();
            Val::U32(if x == 0 { (-1i32) as u32 } else { x.trailing_zeros() })
        }
        spirv::GLSL_FIND_U_MSB => {
            let x = args[0].as_u32();
            Val::U32(if x == 0 { (-1i32) as u32 } else { 31 - x.leading_zeros() })
        }
        _ => Val::F32(0.0),
    }
}

impl Val {
    fn div_scalar(&self, s: f32) -> Val {
        match self {
            Val::F32(x) => Val::F32(x / s),
            Val::Vec(xs) => Val::Vec(xs.iter().map(|c| Val::F32(c.as_f32() / s)).collect()),
            other => other.clone(),
        }
    }
}

fn vec_dot(a: &Val, b: &Val) -> f32 {
    match (a, b) {
        (Val::Vec(xs), Val::Vec(ys)) => xs.iter().zip(ys).map(|(p, q)| p.as_f32() * q.as_f32()).sum(),
        _ => a.as_f32() * b.as_f32(),
    }
}

fn vec_len(v: &Val) -> f32 {
    vec_dot(v, v).sqrt()
}

fn vec_sub(a: &Val, b: &Val) -> Val {
    match (a, b) {
        (Val::Vec(xs), Val::Vec(ys)) => {
            Val::Vec(xs.iter().zip(ys).map(|(p, q)| Val::F32(p.as_f32() - q.as_f32())).collect())
        }
        _ => Val::F32(a.as_f32() - b.as_f32()),
    }
}
