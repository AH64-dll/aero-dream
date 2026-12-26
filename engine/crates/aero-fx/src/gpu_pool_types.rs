//! Scalar-layout structs, slice math, and row packing for `GpuPoolFx`.
use crate::desc::{EmitShape, EmitterDesc};

pub const MAX_POOL_EMITTERS: usize = 1024;
pub const DEPTH_SLICES: u32 = 32;
const SLICE_MIN_M: f32 = 0.05;
const SLICE_MAX_M: f32 = 120.0;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PoolParticle {
    pub pos_age: [f32; 4],
    pub vel_life: [f32; 4],
    pub misc: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PoolRow {
    pub gravity_drag: [f32; 4],
    pub wind_turb: [f32; 4],
    pub origin_tscale: [f32; 4],
    pub dir_bounce: [f32; 4],
    pub life_speed: [f32; 4],
    pub size_rot: [f32; 4],
    pub spin_fric: [f32; 4],
    pub shape_a: [f32; 4],
    pub shape_b: [f32; 4],
    pub light_cfg: [f32; 4],
    pub render_cfg: [f32; 4],
    pub tint: [f32; 4],
    pub flip_cfg: [u32; 4],
    pub state: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SpawnJob {
    pub emitter: u32,
    pub count: u32,
    pub seed: u32,
    pub offset: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PoolCounters {
    pub dead_top: u32,
    pub live_count: u32,
    pub light_count: u32,
    pub evicted: u32,
    pub total_sorted: u32,
    pub pad0: u32,
    pub pad1: u32,
    pub pad2: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct PoolCamGpu {
    pub view_proj: [[f32; 4]; 4],
    pub inv_view_proj: [[f32; 4]; 4],
    pub cam_pos_thick: [f32; 4],
    pub cam_right_soft: [f32; 4],
    pub cam_up_tex: [f32; 4],
    pub light_dir_w: [f32; 4],
    pub light_col_h: [f32; 4],
    pub ambient_pad: [f32; 4],
    pub extra: [f32; 4],
}

impl PoolCamGpu {
    pub(crate) fn from_view(v: &crate::gpu_types::FxView, time: f32) -> Self {
        Self {
            view_proj: v.view_proj,
            inv_view_proj: v.inv_view_proj,
            cam_pos_thick: [v.camera_pos[0], v.camera_pos[1], v.camera_pos[2], v.depth_thickness],
            cam_right_soft: [v.camera_right[0], v.camera_right[1], v.camera_right[2], v.soft_depth],
            cam_up_tex: [v.camera_up[0], v.camera_up[1], v.camera_up[2], f32::from_bits(v.depth_tex)],
            light_dir_w: [v.light_dir[0], v.light_dir[1], v.light_dir[2], v.screen_size[0] as f32],
            light_col_h: [v.light_color[0], v.light_color[1], v.light_color[2], v.screen_size[1] as f32],
            ambient_pad: [v.ambient[0], v.ambient[1], v.ambient[2], f32::from_bits(v.sun_seen_tex)],
            extra: [v.gain, f32::from_bits(v.sky_tex), v.sky_light, time],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct SpawnPush {
    pub rows: u64, pub parts: u64, pub dead: u64, pub cnt: u64, pub jobs: u64, pub cam: u64,
    pub job_count: u32, pub total_spawns: u32, pub cap: u32, pub pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct SimPush {
    pub rows: u64, pub parts: u64, pub dead: u64, pub cnt: u64, pub slice_of: u64,
    pub hist: u64, pub lights: u64, pub cam: u64,
    pub dt: f32, pub cap: u32, pub time: f32, pub pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct PrefixPush { pub hist: u64, pub cursor: u64, pub cmds: u64, pub cnt: u64 }

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct ScatterPush { pub slice_of: u64, pub cursor: u64, pub sorted: u64, pub cap: u32, pub pad: u32 }

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct RenderPush {
    pub rows: u64, pub parts: u64, pub sorted: u64, pub size_luts: u64,
    pub col_luts: u64, pub lights: u64, pub cnt: u64, pub cam: u64,
}

/// Stable O(1) handle referencing one row in `GpuPoolFx`'s emitter table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PoolEmitterHandle {
    pub slot: u32,
    pub generation: u32,
}

/// Log-depth slice index (`0` = farthest `>=120m`, `31` = nearest `<=0.05m`).
pub fn slice_of_dist(dist_m: f32) -> u32 {
    let d = dist_m.max(SLICE_MIN_M);
    let norm = ((d / SLICE_MIN_M).ln() / (SLICE_MAX_M / SLICE_MIN_M).ln()).clamp(0.0, 0.9999);
    31 - ((norm * 32.0) as u32).min(31)
}

/// Depth interval `(near_m, far_m)` owned by one slice (`0` farthest, `31` nearest).
pub fn slice_bounds(slice: u32) -> (f32, f32) {
    let s = slice.min(31);
    let inv = 31 - s;
    let k = (SLICE_MAX_M / SLICE_MIN_M).ln();
    let near = if s == 31 { 0.0 } else { SLICE_MIN_M * ((inv as f32 / 32.0) * k).exp() };
    let far = if s == 0 { f32::INFINITY } else { SLICE_MIN_M * (((inv + 1) as f32 / 32.0) * k).exp() };
    (near, far)
}

pub(crate) fn kind_mode_and_mix(desc: &EmitterDesc) -> (u32, f32, f32, u32) {
    match desc.name.as_str() {
        "fire" => (1, 0.72, 0.0, 0),
        "smoke" => (2, 0.0, 0.0, 0),
        "dust" => (3, 0.12, 0.0, 0),
        "water_splash" | "splash" => (4, 0.18, 0.55, 4),
        "magic" | "portal" => (5, 0.88, 0.0, 0),
        "sparks" | "blood_free_hit" => (6, 0.94, 1.55, 4),
        "explosion" => (7, 0.0, 0.0, 0),
        "rain" => (8, 0.12, 3.6, 4),
        "snow" => (9, 0.0, 0.0, 0),
        "leaves" => (10, 0.0, 0.0, 0),
        _ => (0, 0.0, 0.0, 0),
    }
}

pub(crate) fn pack_row(
    slot: u32,
    gen: u32,
    active: bool,
    bounces: bool,
    d: &EmitterDesc,
    tint: [f32; 4],
    flip_tex: u32,
) -> PoolRow {
    let (shape_kind, shape_a, shape_b) = match &d.shape {
        EmitShape::Point => (0u32, [0.0; 4], [0.0; 4]),
        EmitShape::Cone { angle_rad, radius } => (1u32, [*angle_rad, *radius, 0.0, 0.0], [0.0; 4]),
        EmitShape::Box(h) => (2u32, [h.x, h.y, h.z, 0.0], [0.0; 4]),
        EmitShape::Sphere { radius, shell } => {
            (3u32, [*radius, if *shell { 1.0 } else { 0.0 }, 0.0, 0.0], [0.0; 4])
        }
        EmitShape::Line { start, end } => (4u32, [start.x, start.y, start.z, 0.0], [end.x, end.y, end.z, 0.0]),
        EmitShape::MeshSurface { .. } => (0u32, [0.0; 4], [0.0; 4]),
    };
    let dir = if d.direction.length_squared() > 1e-6 {
        d.direction.normalize()
    } else {
        aero_math::Vec3::new(0.0, 1.0, 0.0)
    };
    let (cols, rows, fps) = match d.flipbook {
        Some(fb) => (fb.cols.max(1), fb.rows.max(1), fb.fps),
        None => (4, 4, 16.0),
    };
    let (mode, add_mix, stretch, xflags) = kind_mode_and_mix(d);
    let flags = xflags | if bounces { 2 } else { 0 };
    PoolRow {
        gravity_drag: [d.gravity.x, d.gravity.y, d.gravity.z, d.drag],
        wind_turb: [d.wind.x, d.wind.y, d.wind.z, d.turbulence_strength],
        origin_tscale: [d.origin.x, d.origin.y, d.origin.z, d.turbulence_scale],
        dir_bounce: [dir.x, dir.y, dir.z, d.bounce],
        life_speed: [d.life.min.max(0.02), d.life.max.max(0.02), d.speed.min, d.speed.max],
        size_rot: [d.size.min, d.size.max, d.rotation.min, d.rotation.max],
        spin_fric: [d.spin.min, d.spin.max, d.friction, 0.35],
        shape_a,
        shape_b,
        light_cfg: [d.light_chance, d.light_radius, d.light_intensity, add_mix],
        render_cfg: [stretch, fps, mode as f32, 0.0],
        tint,
        flip_cfg: [flip_tex, cols, rows, flags],
        state: [active as u32, gen & 0x3f, shape_kind, slot],
    }
}
