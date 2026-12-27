//! Scalar-layout POD structs shared between Rust and `aero-fx` GPU shaders.
use crate::desc::{EmitShape, EmitterDesc, SubTrigger};

/// Number of samples in baked GPU `size_over_life` and `color_over_life` lookup tables.
pub const LUT_SAMPLES: usize = 64;

/// Bit flags packed into `FxSimConfig.flags`.
pub const FX_FLAG_SORT: u32 = 1 << 0;
pub const FX_FLAG_ADDITIVE: u32 = 1 << 1;
pub const FX_FLAG_LIT: u32 = 1 << 2;
pub const FX_FLAG_STRETCHED: u32 = 1 << 3;
pub const FX_FLAG_FLIPBOOK_LOOP: u32 = 1 << 4;
pub const FX_FLAG_FLIPBOOK_COLORED: u32 = 1 << 5;
pub const FX_FLAG_COLLIDE_DEPTH: u32 = 1 << 6;
pub const FX_FLAG_KILL_ON_COLLIDE: u32 = 1 << 7;

/// Maximum attractors, sub-emit rules, and dynamic particle lights per emitter dispatch.
pub const MAX_ATTRACTORS: usize = 8;
pub const MAX_SUB_RULES: usize = 8;
pub const MAX_FX_LIGHTS: usize = 64;
pub const MAX_SUB_EVENTS: usize = 4096;

/// GPU attractor record (32 bytes, scalar layout).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FxAttractor {
    pub pos_radius: [f32; 4], // [x, y, z, radius (0 = infinite)]
    pub strength: [f32; 4],   // [strength, 0, 0, 0]
}

/// GPU sub-emitter trigger rule (16 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FxSubRule {
    pub trigger: u32, // 0=OnBirth, 1=OnCollision, 2=OnDeath
    pub emitter_index: u32,
    pub count: u32,
    pub pad: u32,
}

/// Emitted sub-emitter event appended on the GPU (32 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FxSubEvent {
    pub pos_count: [f32; 4], // [x, y, z, bitcast<f32>(count)]
    pub meta: [u32; 4],      // [emitter_index, trigger, count, 0]
}

/// Dynamic point light emitted by bright particles (32 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FxLight {
    pub pos_radius: [f32; 4],
    pub color_intensity: [f32; 4],
}

/// Ribbon/beam vertex pulled directly from a GPU buffer (48 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FxRibbonVert {
    pub pos_width: [f32; 4], // [x, y, z, half_width]
    pub color: [f32; 4],     // linear RGBA
    pub uv_misc: [f32; 4],   // [u, age, core_sharpness, glow_boost]
}

/// Atomic counters buffer layout (`[dead_top, sub_event_count, light_count, sort_count]`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FxCounters {
    pub dead_top: u32,
    pub sub_events: u32,
    pub lights: u32,
    pub sort_count: u32,
    pub spawn_cursor: u32,
    pub pad0: u32,
    pub pad1: u32,
    pub pad2: u32,
}

/// Full scalar GPU simulation & render configuration matching GLSL `struct FxConfig`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct FxConfig {
    pub gravity_drag: [f32; 4],
    pub wind_dt: [f32; 4],
    pub origin_time: [f32; 4],
    pub direction_turb: [f32; 4],
    pub life_speed: [f32; 4], // [life_min, life_max, speed_min, speed_max]
    pub size_rot: [f32; 4],   // [size_min, size_max, rot_min, rot_max]
    pub spin_bounce: [f32; 4], // [spin_min, spin_max, bounce, friction]
    pub shape_a: [f32; 4],    // cone(ang,r), box(hx,hy,hz), sphere(r,shell), line(start)
    pub shape_b: [f32; 4],    // line(end)
    pub light_cfg: [f32; 4],  // [chance, radius, intensity, turb_scale]
    pub render_cfg: [f32; 4], // [soft_depth_dist, stretch_factor, flipbook_fps, blend_additive_mix]
    pub flip_cfg: [u32; 4],   // [cols, rows, shape_kind, flags]
    pub counts: [u32; 4],     // [capacity, attractor_count, sub_rule_count, mesh_tri_count]
}

/// View-projection and depth collision parameters passed per frame.
#[derive(Clone, Copy, Debug)]
pub struct FxView {
    pub view_proj: [[f32; 4]; 4],
    pub inv_view_proj: [[f32; 4]; 4],
    pub camera_pos: [f32; 3],
    pub camera_right: [f32; 3],
    pub camera_up: [f32; 3],
    pub screen_size: [u32; 2],
    /// Optional reversed-Z scene depth image texture handle (`0` disables collision & soft fade).
    pub depth_tex: u32,
    /// Maximum NDC-linearized world thickness for depth collision hits (meters).
    pub depth_thickness: f32,
    /// Soft particle intersection fade range (meters).
    pub soft_depth: f32,
    /// Normalized world-space key light direction pointing toward the light.
    pub light_dir: [f32; 3],
    /// Linear key light RGB.
    pub light_color: [f32; 3],
    /// Linear ambient RGB.
    pub ambient: [f32; 3],
    /// Multiplies what shines by itself, for renderers whose light has another scale.
    pub gain: f32,
    /// A sky map to take the ambient light from, and how much of it. `0` uses `ambient`.
    pub sky_tex: u32,
    pub sky_light: f32,
    /// Optional screen-space sun visibility texture (`0` = fully sunlit).
    pub sun_seen_tex: u32,
    /// Boxes of smoke that flows (`aero-render`'s list of their addresses), and how many. What is behind it is covered.
    pub airs: u64,
    pub air_count: u32,
    /// The address of the number that tells how bright the picture is, or 0, and stops of exposure on top of it.
    pub meter: u64,
    pub exposure: f32,
}

impl Default for FxView {
    fn default() -> Self {
        let id = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        Self {
            view_proj: id,
            inv_view_proj: id,
            camera_pos: [0.0, 1.5, 6.0],
            camera_right: [1.0, 0.0, 0.0],
            camera_up: [0.0, 1.0, 0.0],
            screen_size: [1280, 720],
            depth_tex: 0,
            depth_thickness: 0.45,
            soft_depth: 0.35,
            light_dir: [0.45, 0.78, 0.42],
            light_color: [1.15, 1.06, 0.94],
            ambient: [0.22, 0.25, 0.34],
            gain: 1.0,
            sky_tex: 0,
            sky_light: 1.0,
            sun_seen_tex: 0,
            airs: 0,
            air_count: 0,
            meter: 0,
            exposure: 0.0,
        }
    }
}

/// GPU camera uniform block uploaded to the frame arena (scalar layout).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct FxCameraGpu {
    pub view_proj: [[f32; 4]; 4],
    pub inv_view_proj: [[f32; 4]; 4],
    pub cam_pos_thick: [f32; 4],
    pub cam_right_soft: [f32; 4],
    pub cam_up_tex: [f32; 4],
    pub light_dir_w: [f32; 4],
    pub light_col_h: [f32; 4],
    pub ambient_pad: [f32; 4],
    /// Gain, sky map, part of the sky's light.
    pub extra: [f32; 4],
}

impl FxCameraGpu {
    pub fn from_view(v: &FxView) -> Self {
        Self {
            view_proj: v.view_proj,
            inv_view_proj: v.inv_view_proj,
            cam_pos_thick: [v.camera_pos[0], v.camera_pos[1], v.camera_pos[2], v.depth_thickness],
            cam_right_soft: [v.camera_right[0], v.camera_right[1], v.camera_right[2], v.soft_depth],
            cam_up_tex: [
                v.camera_up[0],
                v.camera_up[1],
                v.camera_up[2],
                f32::from_bits(v.depth_tex),
            ],
            light_dir_w: [v.light_dir[0], v.light_dir[1], v.light_dir[2], v.screen_size[0] as f32],
            light_col_h: [v.light_color[0], v.light_color[1], v.light_color[2], v.screen_size[1] as f32],
            ambient_pad: [v.ambient[0], v.ambient[1], v.ambient[2], 0.0],
            extra: [v.gain, f32::from_bits(v.sky_tex), v.sky_light, 0.0],
        }
    }
}

/// Push constants for spawn pass (48 bytes).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SpawnPush {
    pub cfg: u64,
    pub particles: u64,
    pub dead: u64,
    pub counters: u64,
    pub mesh_verts: u64,
    pub mesh_indices: u64,
    pub sub_rules: u64,
    pub sub_events: u64,
    pub spawn_count: u32,
    pub seed: u32,
    pub origin_override: u32,
    pub pad: u32,
}

/// Push constants for sim pass (80 bytes).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SimPush {
    pub cfg: u64,
    pub cam: u64,
    pub particles: u64,
    pub dead: u64,
    pub counters: u64,
    pub attractors: u64,
    pub sub_rules: u64,
    pub sub_events: u64,
    pub lights: u64,
    pub sort_pairs: u64,
}

/// Push constants for bitonic sort pass (24 bytes).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SortPush {
    pub pairs: u64,
    pub count: u32,
    pub k: u32,
    pub j: u32,
    pub pad: u32,
}

/// Push constants for particle render pass (56 bytes).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RenderPush {
    pub cfg: u64,
    pub cam: u64,
    pub particles: u64,
    pub sort_pairs: u64,
    pub size_lut: u64,
    pub color_lut: u64,
    pub lights: u64,
    pub counters: u64,
    pub flip_tex: u32,
    pub use_sort: u32,
}

/// Push constants for ribbon/beam render pass (32 bytes).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RibbonPush {
    pub cam: u64,
    pub verts: u64,
    pub count: u32,
    pub time: f32,
    pub beam_mode: u32,
    pub pad: u32,
}

/// Encode `EmitterDesc` into `FxConfig` + packed attractors + sub-rules.
pub fn pack_config(
    desc: &EmitterDesc,
    dt: f32,
    emitter_time: f32,
    flags: u32,
    additive_mix: f32,
    stretch: f32,
) -> (FxConfig, Vec<FxAttractor>, Vec<FxSubRule>) {
    let (shape_kind, shape_a, shape_b, mesh_tri_count) = match &desc.shape {
        EmitShape::Point => (0u32, [0.0; 4], [0.0; 4], 0u32),
        EmitShape::Cone { angle_rad, radius } => (1u32, [*angle_rad, *radius, 0.0, 0.0], [0.0; 4], 0u32),
        EmitShape::Box(h) => (2u32, [h.x, h.y, h.z, 0.0], [0.0; 4], 0u32),
        EmitShape::Sphere { radius, shell } => {
            (3u32, [*radius, if *shell { 1.0 } else { 0.0 }, 0.0, 0.0], [0.0; 4], 0u32)
        }
        EmitShape::Line { start, end } => {
            (4u32, [start.x, start.y, start.z, 0.0], [end.x, end.y, end.z, 0.0], 0u32)
        }
        EmitShape::MeshSurface { vertices, indices } => {
            let tris = if indices.len() >= 3 {
                (indices.len() / 3) as u32
            } else {
                0
            };
            (5u32, [vertices.len() as f32, indices.len() as f32, 0.0, 0.0], [0.0; 4], tris)
        }
    };
    let (cols, rows, fps, loop_f) = match desc.flipbook {
        Some(fb) => (
            fb.cols.max(1),
            fb.rows.max(1),
            fb.fps,
            if fb.loop_anim { FX_FLAG_FLIPBOOK_LOOP } else { 0 },
        ),
        None => (4, 4, 16.0, 0),
    };
    let attractors: Vec<FxAttractor> = desc
        .attractors
        .iter()
        .take(MAX_ATTRACTORS)
        .map(|a| FxAttractor {
            pos_radius: [a.pos.x, a.pos.y, a.pos.z, a.radius],
            strength: [a.strength, 0.0, 0.0, 0.0],
        })
        .collect();
    let sub_rules: Vec<FxSubRule> = desc
        .sub_emitters
        .iter()
        .take(MAX_SUB_RULES)
        .map(|s| FxSubRule {
            trigger: match s.trigger {
                SubTrigger::OnBirth => 0,
                SubTrigger::OnCollision => 1,
                SubTrigger::OnDeath => 2,
            },
            emitter_index: s.emitter_index as u32,
            count: s.count,
            pad: 0,
        })
        .collect();
    let dir = if desc.direction.length_squared() > 1e-6 {
        desc.direction.normalize()
    } else {
        aero_math::Vec3::new(0.0, 1.0, 0.0)
    };
    let cfg = FxConfig {
        gravity_drag: [desc.gravity.x, desc.gravity.y, desc.gravity.z, desc.drag],
        wind_dt: [desc.wind.x, desc.wind.y, desc.wind.z, dt],
        origin_time: [desc.origin.x, desc.origin.y, desc.origin.z, emitter_time],
        direction_turb: [dir.x, dir.y, dir.z, desc.turbulence_strength],
        life_speed: [desc.life.min.max(0.01), desc.life.max.max(0.01), desc.speed.min, desc.speed.max],
        size_rot: [desc.size.min, desc.size.max, desc.rotation.min, desc.rotation.max],
        spin_bounce: [desc.spin.min, desc.spin.max, desc.bounce, desc.friction],
        shape_a,
        shape_b,
        light_cfg: [desc.light_chance, desc.light_radius, desc.light_intensity, desc.turbulence_scale],
        render_cfg: [0.35, stretch, fps, additive_mix],
        flip_cfg: [cols, rows, shape_kind, flags | loop_f],
        counts: [desc.max_particles as u32, attractors.len() as u32, sub_rules.len() as u32, mesh_tri_count],
    };
    (cfg, attractors, sub_rules)
}

/// Bake `size_over_life` into `LUT_SAMPLES` floats.
pub fn bake_size_lut(desc: &EmitterDesc) -> [f32; LUT_SAMPLES] {
    let mut out = [1.0f32; LUT_SAMPLES];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = desc.size_over_life.sample(i as f32 / (LUT_SAMPLES - 1) as f32);
    }
    out
}

/// Bake `color_over_life` into `LUT_SAMPLES` linear RGBA vectors.
pub fn bake_color_lut(desc: &EmitterDesc) -> [[f32; 4]; LUT_SAMPLES] {
    let mut out = [[1.0f32; 4]; LUT_SAMPLES];
    for (i, slot) in out.iter_mut().enumerate() {
        let c = desc.color_over_life.sample(i as f32 / (LUT_SAMPLES - 1) as f32);
        *slot = [c.x, c.y, c.z, c.w];
    }
    out
}
