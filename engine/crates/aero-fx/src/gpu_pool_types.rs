//! Scalar-layout structs, slice math, explosion sub-layers, noise bake, and row packing for `GpuPoolFx`.
use crate::desc::{EmitShape, EmitterDesc};

pub const MAX_POOL_EMITTERS: usize = 1024;
pub const DEPTH_SLICES: u32 = 32;
pub const MAX_FX_BODIES: usize = 32;
pub const CLOUD_NX: u32 = 32;
pub const CLOUD_NY: u32 = 16;
pub const CLOUD_NZ: u32 = 32;
pub const CLOUD_CELLS: usize = (CLOUD_NX * CLOUD_NY * CLOUD_NZ) as usize;
pub const CLOUD_CELL_M: f32 = 2.0;

const SLICE_MIN_M: f32 = 0.05;
const SLICE_MAX_M: f32 = 120.0;

/// Particle sub-role packed into bits `16..19` of `PoolParticle::misc.w`.
pub const ROLE_FLASH: u32 = 0;
pub const ROLE_FIREBALL: u32 = 1;
pub const ROLE_SHOCK_RING: u32 = 2;
pub const ROLE_SPARKS: u32 = 3;
pub const ROLE_DEBRIS: u32 = 4;
pub const ROLE_SMOKE_COL: u32 = 5;
pub const ROLE_TRAIL: u32 = 6;
pub const ROLE_EMBERS: u32 = 7;

/// Internal fire sub-roles (reusing the 3-bit role field on `mode == 1`).
pub const FIRE_FLAME: u32 = 0;
pub const FIRE_CORE: u32 = 1;
pub const FIRE_SMOKE: u32 = 2;
pub const FIRE_SPARK: u32 = 3;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PoolParticle {
    pub pos_age: [f32; 4],
    pub vel_life: [f32; 4],
    pub misc: [f32; 4],
}

/// Moving collider/walker body driving visible wake turbulence in nearby particles.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct FxBody {
    pub pos_radius: [f32; 4],
    pub vel_halfh: [f32; 4],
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
    /// Lower 10 bits = emitter slot, bits `16..19` = sub-role (`0..7`), bit `20` = delayed flag.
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
    /// Min world corner of the 32x16x32 cloud shadow/glow grid + `cell_m` in `w`.
    pub cloud_origin: [f32; 4],
    /// `x`: near plane, `y`: bitcast(body_count), `z`: lod_mode (0=all, 1=half, 2=quarter),
    /// `w`: bitcast(noise_3d_tex).
    pub near_cfg: [f32; 4],
    /// `x`: bitcast(smoke_tex), `y`: bitcast(scene_color_tex), `z`: bitcast(spare_flag),
    /// `w`: bitcast(hit_slot).
    pub aux_cfg: [u32; 4],
    /// The address of the list of smoke boxes in two halves, and how many there are.
    pub airs: [u32; 4],
    /// The address of the number that tells how bright the picture is in two halves, or 0, and stops of exposure as bits.
    pub meter: [u32; 4],
}

impl PoolCamGpu {
    pub(crate) fn from_view(
        v: &crate::gpu_types::FxView,
        time: f32,
        cloud_origin: [f32; 4],
        near_plane: f32,
        body_count: u32,
        lod_mode: f32,
        noise_3d_tex: u32,
        smoke_tex: u32,
        scene_color_tex: u32,
        spare: bool,
        hit_slot: u32,
    ) -> Self {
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
            cloud_origin,
            near_cfg: [near_plane, f32::from_bits(body_count), lod_mode, f32::from_bits(noise_3d_tex)],
            aux_cfg: [smoke_tex, scene_color_tex, spare as u32, hit_slot],
            airs: [v.airs as u32, (v.airs >> 32) as u32, v.air_count, 0],
            meter: [v.meter as u32, (v.meter >> 32) as u32, v.exposure.to_bits(), 0],
        }
    }
}

/// Computes the cell-snapped min world corner of the 32x16x32 shared cloud density grid,
/// centered ahead of the camera with finer resolution near small blasts.
pub(crate) fn snap_cloud_origin(cam_pos: [f32; 3], cam_fwd: [f32; 3], cell_m: f32) -> [f32; 4] {
    let cm = (cell_m.max(cam_pos[1].abs() * 0.25)).clamp(0.75, 8.0);
    let focus = [
        cam_pos[0] + cam_fwd[0] * (12.0 * cm),
        cam_pos[1],
        cam_pos[2] + cam_fwd[2] * (12.0 * cm),
    ];
    let half_x = CLOUD_NX as f32 * 0.5 * cm;
    let half_z = CLOUD_NZ as f32 * 0.5 * cm;
    let sx = (focus[0] / cm).floor() * cm;
    let sy = (focus[1] / cm).floor() * cm;
    let sz = (focus[2] / cm).floor() * cm;
    [sx - half_x, (sy - 6.0 * cm).max(-2.0 * cm), sz - half_z, cm]
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct SpawnPush {
    pub rows: u64, pub parts: u64, pub dead: u64, pub cnt: u64, pub jobs: u64, pub cam: u64,
    pub hits: u64,
    pub job_count: u32, pub total_spawns: u32, pub cap: u32, pub pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct SimPush {
    pub rows: u64, pub parts: u64, pub dead: u64, pub cnt: u64, pub slice_of: u64,
    pub hist: u64, pub lights: u64, pub cam: u64,
    pub cloud_dens: u64, pub cloud_glow: u64, pub bodies: u64,
    pub dt: f32, pub cap: u32, pub time: f32, pub scene_lights: u32,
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
    pub cloud_dens: u64, pub cloud_glow: u64,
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
        "dust" => (3, 0.05, 0.0, 0),
        "water_splash" | "splash" | "spray" => (4, 0.14, 0.55, 4),
        "magic" | "portal" => (5, 0.88, 0.0, 0),
        "sparks" | "blood_free_hit" => (6, 0.94, 1.55, 4),
        "explosion" | "blast_bits" => (7, 0.0, 0.0, 0),
        "rain" => (8, 0.06, 3.8, 4),
        "snow" => (9, 0.0, 0.0, 0),
        "leaves" => (10, 0.0, 0.0, 0),
        "hit_fx" => (13, 0.0, 0.0, 0),
        _ => (0, 0.0, 0.0, 0),
    }
}

/// Expands one explosion burst count into 7 synchronized sub-layer spawn jobs.
/// On slow GPUs (`spare`), trims particle counts by ~45% while preserving the full silhouette.
pub(crate) fn push_explosion_jobs(
    slot: u32,
    base_n: u32,
    seed: u32,
    cap: u32,
    spare: bool,
    only_bits: bool,
    jobs: &mut Vec<SpawnJob>,
    total: &mut u32,
) {
    let k = if spare { 0.55 } else { 1.0 };
    let layers: [(u32, u32); 7] = [
        (ROLE_FLASH, if spare { 2 } else { 3 }),
        (ROLE_FIREBALL, ((base_n as f32 * 0.56 * k) as u32).clamp(18, 92)),
        (ROLE_SHOCK_RING, ((base_n as f32 * 0.42 * k) as u32).clamp(16, 68)),
        (ROLE_SPARKS, ((base_n as f32 * 0.2 * k) as u32).clamp(10, 36)),
        (ROLE_DEBRIS, ((base_n as f32 * 0.11 * k) as u32).clamp(5, 18)),
        (ROLE_SMOKE_COL, ((base_n as f32 * 0.44 * k) as u32).clamp(16, 72)),
        (ROLE_EMBERS, ((base_n as f32 * 0.14 * k) as u32).clamp(6, 26)),
    ];
    for (role, raw_c) in layers {
        let count = raw_c.min(cap.saturating_sub(*total));
        if count == 0 || only_bits && !matches!(role, ROLE_SPARKS | ROLE_DEBRIS | ROLE_EMBERS) {
            continue;
        }
        jobs.push(SpawnJob {
            emitter: (slot & 0x3ff) | ((role & 0x7) << 16),
            count,
            seed: seed.wrapping_add(role.wrapping_mul(0x9e37_79b9)),
            offset: *total,
        });
        *total = total.saturating_add(count);
    }
}

/// Splits continuous fire spawning into flames, blue-hot core foot, above-flame smoke, and sparks.
pub(crate) fn push_fire_jobs(
    slot: u32,
    seed: u32,
    cap: u32,
    spare: bool,
    jobs: &mut Vec<SpawnJob>,
    total: &mut u32,
) {
    // The flames themselves are drawn as one body, see `flames.rs` of aero-render.
    let n_smoke = if (seed & if spare { 7 } else { 1 }) == 1 { 1 } else { 0 };
    let n_spark = if !spare && (seed & 7) == 2 { 1 } else { 0 };
    let layers = [
        (FIRE_SMOKE, n_smoke),
        (FIRE_SPARK, n_spark),
    ];
    for (role, raw_c) in layers {
        let count = raw_c.min(cap.saturating_sub(*total));
        if count == 0 { continue; }
        jobs.push(SpawnJob {
            emitter: (slot & 0x3ff) | ((role & 0x7) << 16),
            count,
            seed: seed.wrapping_add(role.wrapping_mul(0x85eb_ca6b)),
            offset: *total,
        });
        *total = total.saturating_add(count);
    }
}

/// Bakes a seamless 32^3 R8 3D value-noise texture for single-fetch world-space cloud erosion.
pub(crate) fn bake_noise_3d(side: u32) -> Vec<u8> {
    let hash = |x: u32, y: u32, z: u32, n: u32| -> f32 {
        let mut h = x
            .wrapping_mul(73_856_093)
            ^ y.wrapping_mul(19_349_663)
            ^ z.wrapping_mul(83_492_791)
            ^ n.wrapping_mul(2_654_435_761);
        h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
        ((h ^ (h >> 12)) & 0xffff) as f32 / 65535.0
    };
    let oct = |x: u32, y: u32, z: u32, freq: u32| -> f32 {
        let fx = (x * freq) as f32 / side as f32;
        let fy = (y * freq) as f32 / side as f32;
        let fz = (z * freq) as f32 / side as f32;
        let (bx, by, bz) = (fx as u32, fy as u32, fz as u32);
        let smooth = |t: f32| t * t * (3.0 - 2.0 * t);
        let (tx, ty, tz) = (smooth(fx - bx as f32), smooth(fy - by as f32), smooth(fz - bz as f32));
        let mut acc = 0.0;
        for j in 0..8u32 {
            let (ox, oy, oz) = (j & 1, (j >> 1) & 1, j >> 2);
            let wx = if ox == 1 { tx } else { 1.0 - tx };
            let wy = if oy == 1 { ty } else { 1.0 - ty };
            let wz = if oz == 1 { tz } else { 1.0 - tz };
            acc += hash((bx + ox) % freq, (by + oy) % freq, (bz + oz) % freq, freq) * wx * wy * wz;
        }
        acc
    };
    let mut out = Vec::with_capacity((side * side * side) as usize);
    for z in 0..side {
        for y in 0..side {
            for x in 0..side {
                let n = oct(x, y, z, 4) * 0.52 + oct(x, y, z, 8) * 0.30 + oct(x, y, z, 16) * 0.18;
                out.push((((n - 0.5) * 1.65 + 0.5).clamp(0.0, 1.0) * 255.0) as u8);
            }
        }
    }
    out
}

pub(crate) fn pack_row(
    slot: u32,
    gen: u32,
    active: bool,
    bounces: bool,
    d: &EmitterDesc,
    tint: [f32; 4],
    flip_tex: u32,
    vol_rlub_tex: u32,
    vol_bf_mv_tex: u32,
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
    let packed_vol = (vol_rlub_tex & 0xffff) | ((vol_bf_mv_tex & 0xffff) << 16);
    PoolRow {
        gravity_drag: [d.gravity.x, d.gravity.y, d.gravity.z, d.drag],
        wind_turb: [d.wind.x, d.wind.y, d.wind.z, d.turbulence_strength],
        origin_tscale: [d.origin.x, d.origin.y, d.origin.z, d.turbulence_scale],
        dir_bounce: [dir.x, dir.y, dir.z, d.bounce],
        life_speed: [d.life.min.max(0.02), d.life.max.max(0.02), d.speed.min, d.speed.max],
        size_rot: [d.size.min, d.size.max, d.rotation.min, d.rotation.max],
        spin_fric: [d.spin.min, d.spin.max, d.friction, 0.65],
        shape_a,
        shape_b: [shape_b[0], shape_b[1], shape_b[2], d.attractors.first().map_or(0.0, |a| a.strength)],
        light_cfg: [d.light_chance, d.light_radius, d.light_intensity, add_mix],
        render_cfg: [stretch, fps, mode as f32, f32::from_bits(packed_vol)],
        tint,
        flip_cfg: [flip_tex, cols, rows, flags],
        state: [active as u32, gen & 0x3f, shape_kind, slot],
    }
}
