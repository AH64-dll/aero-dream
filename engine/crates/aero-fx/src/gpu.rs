//! Packed `std430` GPU particle structs and matching GLSL compute shader source.
use crate::desc::EmitterDesc;
use crate::pool::ParticlePool;

/// Packed `std430` particle record (48 bytes = three `vec4` lanes) shared between CPU and GPU.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GpuParticle {
    pub pos_age: [f32; 4],
    pub vel_life: [f32; 4],
    pub misc: [f32; 4], // [size, rot, spin, flags]
}

/// Packed `std430` emitter simulation uniforms (48 bytes) matching `PARTICLE_UPDATE_GLSL`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GpuEmitterParams {
    pub gravity_drag: [f32; 4],
    pub wind_dt: [f32; 4],
    pub attr_pos_str: [f32; 4],
    pub counts: [u32; 4], // [count, has_attractor, 0, 0]
}

/// GLSL 4.60 compute shader implementing the exact integration step used by `step_simple`.
pub const PARTICLE_UPDATE_GLSL: &str = r#"
#version 460
layout(local_size_x = 64) in;

struct GpuParticle {
    vec4 pos_age;
    vec4 vel_life;
    vec4 misc;
};

layout(set = 0, binding = 0, std430) readonly buffer Params {
    vec4 gravity_drag;
    vec4 wind_dt;
    vec4 attr_pos_str;
    uvec4 counts;
} params;

layout(set = 0, binding = 1, std430) buffer Particles {
    GpuParticle items[];
} buf;

void main() {
    uint i = gl_GlobalInvocationID.x;
    if (i >= params.counts.x) return;
    GpuParticle p = buf.items[i];
    float age = p.pos_age.w;
    float life = p.vel_life.w;
    if (age >= life) return;

    float dt = params.wind_dt.w;
    float drag = params.gravity_drag.w;
    vec3 pos = p.pos_age.xyz;
    vec3 vel = p.vel_life.xyz;
    vec3 acc = params.gravity_drag.xyz + params.wind_dt.xyz;

    if (params.counts.y != 0u) {
        vec3 delta = params.attr_pos_str.xyz - pos;
        float d2 = dot(delta, delta) + 0.01;
        float inv_d = inversesqrt(d2);
        acc += delta * (inv_d * params.attr_pos_str.w / d2);
    }

    float damp = max(0.0, 1.0 - drag * dt);
    vel = vel * damp + acc * dt;
    pos = pos + vel * dt;
    age = age + dt;

    p.pos_age = vec4(pos, age);
    p.vel_life = vec4(vel, life);
    p.misc.y = p.misc.y + p.misc.z * dt;
    buf.items[i] = p;
}
"#;

/// Pack emitter simulation parameters into the exact `std430` GPU buffer layout.
pub fn pack_params(desc: &EmitterDesc, count: u32, dt: f32) -> GpuEmitterParams {
    let (ax, ay, az, astr, has_a) = match desc.attractors.first() {
        Some(a) => (a.pos.x, a.pos.y, a.pos.z, a.strength, 1u32),
        None => (0.0, 0.0, 0.0, 0.0, 0u32),
    };
    GpuEmitterParams {
        gravity_drag: [desc.gravity.x, desc.gravity.y, desc.gravity.z, desc.drag],
        wind_dt: [desc.wind.x, desc.wind.y, desc.wind.z, dt],
        attr_pos_str: [ax, ay, az, astr],
        counts: [count, has_a, 0, 0],
    }
}

/// Convert `GpuEmitterParams` to little-endian `std430` bytes.
pub fn params_to_bytes(p: &GpuEmitterParams) -> Vec<u8> {
    let mut out = Vec::with_capacity(64);
    for &x in &p.gravity_drag { out.extend_from_slice(&x.to_le_bytes()); }
    for &x in &p.wind_dt { out.extend_from_slice(&x.to_le_bytes()); }
    for &x in &p.attr_pos_str { out.extend_from_slice(&x.to_le_bytes()); }
    for &x in &p.counts { out.extend_from_slice(&x.to_le_bytes()); }
    out
}

/// Pack active SoA CPU particles into contiguous `GpuParticle` records.
pub fn pack_particles(pool: &ParticlePool) -> Vec<GpuParticle> {
    let n = pool.count;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        out.push(GpuParticle {
            pos_age: [pool.px[i], pool.py[i], pool.pz[i], pool.age[i]],
            vel_life: [pool.vx[i], pool.vy[i], pool.vz[i], pool.life[i]],
            misc: [pool.size[i], pool.rot[i], pool.spin[i], 0.0],
        });
    }
    out
}

/// Convert packed particles to little-endian `std430` bytes.
pub fn particles_to_bytes(items: &[GpuParticle]) -> Vec<u8> {
    let mut out = Vec::with_capacity(items.len() * 48);
    for p in items {
        for &x in &p.pos_age { out.extend_from_slice(&x.to_le_bytes()); }
        for &x in &p.vel_life { out.extend_from_slice(&x.to_le_bytes()); }
        for &x in &p.misc { out.extend_from_slice(&x.to_le_bytes()); }
    }
    out
}

/// Decode `std430` particle bytes back into `GpuParticle` structs.
pub fn bytes_to_particles(bytes: &[u8]) -> Vec<GpuParticle> {
    let n = bytes.len() / 48;
    let mut out = Vec::with_capacity(n);
    let rf = |o: usize| f32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]);
    for i in 0..n {
        let base = i * 48;
        out.push(GpuParticle {
            pos_age: [rf(base), rf(base + 4), rf(base + 8), rf(base + 12)],
            vel_life: [rf(base + 16), rf(base + 20), rf(base + 24), rf(base + 28)],
            misc: [rf(base + 32), rf(base + 36), rf(base + 40), rf(base + 44)],
        });
    }
    out
}
