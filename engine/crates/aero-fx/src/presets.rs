//! Ready-made effect presets covering all 12 core engine particle archetypes.
use crate::desc::{Burst, CurveColor, CurveF32, EmitShape, EmitterDesc, Flipbook, RangeF32};
use aero_math::{Vec3, Vec4};

/// Look up any preset by short name (`fire`, `smoke`, `sparks`, `explosion`, `dust`, `rain`,
/// `snow`, `magic`, `hit`, `water_splash`, `portal`, `leaves`).
pub fn by_name(name: &str) -> Option<EmitterDesc> {
    match name {
        "fire" => Some(fire()),
        "smoke" => Some(smoke()),
        "sparks" => Some(sparks()),
        "explosion" => Some(explosion()),
        "dust" => Some(dust()),
        "rain" => Some(rain()),
        "snow" => Some(snow()),
        "magic" => Some(magic()),
        "hit" | "blood_free_hit" => Some(blood_free_hit()),
        "water_splash" | "splash" => Some(water_splash()),
        "spray" => Some(spray()),
        "portal" => Some(portal()),
        "leaves" => Some(leaves()),
        _ => None,
    }
}

pub fn all_preset_names() -> &'static [&'static str] {
    &[
        "fire",
        "smoke",
        "sparks",
        "explosion",
        "dust",
        "rain",
        "snow",
        "magic",
        "blood_free_hit",
        "water_splash",
        "spray",
        "portal",
        "leaves",
    ]
}

pub fn fire() -> EmitterDesc {
    EmitterDesc {
        name: "fire".into(),
        max_particles: 512,
        rate: 120.0,
        shape: EmitShape::Cone { angle_rad: 0.18, radius: 0.26 },
        life: RangeF32::new(0.42, 0.96),
        speed: RangeF32::new(1.8, 3.6),
        size: RangeF32::new(0.42, 0.78),
        rotation: RangeF32::new(-0.18, 0.18),
        spin: RangeF32::new(-0.28, 0.28),
        gravity: Vec3::new(0.0, 3.2, 0.0),
        drag: 0.78,
        turbulence_strength: 1.65,
        size_over_life: CurveF32 { keys: vec![(0.0, 0.72), (0.30, 1.15), (0.75, 0.82), (1.0, 0.38)] },
        color_over_life: CurveColor {
            keys: vec![
                (0.0, Vec4::new(1.0, 0.95, 0.70, 0.96)),
                (0.40, Vec4::new(1.0, 0.42, 0.05, 0.90)),
                (1.0, Vec4::new(0.28, 0.04, 0.01, 0.0)),
            ],
        },
        flipbook: Some(Flipbook { cols: 4, rows: 4, fps: 20.0, loop_anim: false }),
        light_chance: 0.06,
        light_radius: 6.5,
        light_intensity: 5.2,
        sort_by_depth: true,
        ..EmitterDesc::default()
    }
}

pub fn smoke() -> EmitterDesc {
    EmitterDesc {
        name: "smoke".into(),
        max_particles: 512,
        rate: 22.0,
        shape: EmitShape::Sphere { radius: 0.34, shell: false },
        life: RangeF32::new(3.2, 5.6),
        speed: RangeF32::new(0.45, 1.05),
        size: RangeF32::new(0.95, 1.65),
        rotation: RangeF32::new(-3.14, 3.14),
        spin: RangeF32::new(-0.20, 0.20),
        gravity: Vec3::new(0.0, 0.75, 0.0),
        wind: Vec3::new(0.55, 0.0, 0.18),
        drag: 0.48,
        turbulence_strength: 0.58,
        size_over_life: CurveF32 { keys: vec![(0.0, 0.58), (0.35, 1.35), (1.0, 2.55)] },
        // Linear smoke tint matching `air_seen.comp.glsl` default `a.color = 0.55`.
        color_over_life: CurveColor {
            keys: vec![
                (0.0, Vec4::new(0.55, 0.55, 0.55, 0.62)),
                (0.45, Vec4::new(0.55, 0.55, 0.55, 0.54)),
                (1.0, Vec4::new(0.52, 0.52, 0.52, 0.0)),
            ],
        },
        sort_by_depth: true,
        ..EmitterDesc::default()
    }
}

pub fn sparks() -> EmitterDesc {
    EmitterDesc {
        name: "sparks".into(),
        max_particles: 512,
        rate: 160.0,
        shape: EmitShape::Cone { angle_rad: 0.75, radius: 0.08 },
        life: RangeF32::new(0.3, 0.85),
        speed: RangeF32::new(5.5, 12.5),
        size: RangeF32::new(0.06, 0.13),
        gravity: Vec3::new(0.0, -9.81, 0.0),
        drag: 0.32,
        bounce: 0.65,
        friction: 0.15,
        color_over_life: CurveColor::linear(
            Vec4::new(1.0, 0.88, 0.42, 1.0),
            Vec4::new(1.0, 0.28, 0.03, 0.0),
        ),
        light_chance: 0.02,
        ..EmitterDesc::default()
    }
}

pub fn explosion() -> EmitterDesc {
    EmitterDesc {
        name: "explosion".into(),
        max_particles: 1024,
        rate: 0.0,
        // Single trigger burst expanded by `GpuPoolFx` into 7 synchronized explosion phases:
        // flash+light, rolling fireball, delayed dust ring, sparks, debris ribbons, mushroom smoke, embers.
        bursts: vec![Burst { time: 0.0, count: 180, cycles: 1, interval: 0.0 }],
        looping: false,
        duration: 8.5,
        shape: EmitShape::Sphere { radius: 0.35, shell: true },
        life: RangeF32::new(1.2, 2.8),
        speed: RangeF32::new(3.2, 10.5),
        size: RangeF32::new(0.85, 1.65),
        rotation: RangeF32::new(-3.14, 3.14),
        spin: RangeF32::new(-0.45, 0.45),
        gravity: Vec3::new(0.0, 1.35, 0.0),
        drag: 2.1,
        turbulence_strength: 1.55,
        size_over_life: CurveF32 { keys: vec![(0.0, 0.56), (0.25, 1.42), (1.0, 2.95)] },
        color_over_life: CurveColor {
            keys: vec![
                (0.0, Vec4::new(1.0, 0.96, 0.80, 0.98)),
                (0.26, Vec4::new(1.0, 0.52, 0.14, 0.92)),
                (0.58, Vec4::new(0.24, 0.21, 0.19, 0.78)),
                (1.0, Vec4::new(0.42, 0.40, 0.38, 0.0)),
            ],
        },
        light_chance: 0.1,
        light_radius: 18.0,
        light_intensity: 14.0,
        sort_by_depth: true,
        ..EmitterDesc::default()
    }
}

pub fn dust() -> EmitterDesc {
    EmitterDesc {
        name: "dust".into(),
        max_particles: 512,
        rate: 28.0,
        shape: EmitShape::Box(Vec3::new(3.8, 1.4, 3.6)),
        life: RangeF32::new(2.4, 4.8),
        speed: RangeF32::new(0.22, 0.65),
        size: RangeF32::new(0.65, 1.25),
        rotation: RangeF32::new(-3.14, 3.14),
        spin: RangeF32::new(-0.18, 0.18),
        gravity: Vec3::new(0.0, -0.06, 0.0),
        drag: 0.72,
        turbulence_strength: 0.38,
        size_over_life: CurveF32 { keys: vec![(0.0, 0.62), (0.4, 1.45), (1.0, 2.35)] },
        // Linear dust color matching `air_seen.comp.glsl` `(0.46, 0.40, 0.33)`.
        color_over_life: CurveColor {
            keys: vec![
                (0.0, Vec4::new(0.46, 0.40, 0.33, 0.0)),
                (0.20, Vec4::new(0.46, 0.40, 0.33, 0.52)),
                (1.0, Vec4::new(0.46, 0.40, 0.33, 0.0)),
            ],
        },
        ..EmitterDesc::default()
    }
}

pub fn rain() -> EmitterDesc {
    EmitterDesc {
        name: "rain".into(),
        max_particles: 2048,
        rate: 720.0,
        shape: EmitShape::Box(Vec3::new(14.0, 2.2, 12.0)),
        life: RangeF32::new(0.85, 1.45),
        speed: RangeF32::new(14.0, 18.0),
        size: RangeF32::new(0.032, 0.052),
        direction: Vec3::new(0.0, -1.0, 0.0),
        gravity: Vec3::new(0.0, -9.81, 0.0),
        drag: 0.05,
        bounce: 0.1,
        color_over_life: CurveColor::constant(Vec4::new(0.74, 0.82, 0.90, 0.46)),
        ..EmitterDesc::default()
    }
}

pub fn snow() -> EmitterDesc {
    EmitterDesc {
        name: "snow".into(),
        max_particles: 2048,
        rate: 320.0,
        shape: EmitShape::Box(Vec3::new(12.0, 3.2, 10.0)),
        life: RangeF32::new(4.0, 8.0),
        speed: RangeF32::new(0.6, 1.2),
        size: RangeF32::new(0.06, 0.13),
        direction: Vec3::new(0.0, -1.0, 0.0),
        gravity: Vec3::new(0.0, -0.45, 0.0),
        wind: Vec3::new(0.45, 0.0, 0.1),
        drag: 1.1,
        turbulence_strength: 0.75,
        color_over_life: CurveColor::constant(Vec4::new(0.94, 0.97, 1.0, 0.9)),
        ..EmitterDesc::default()
    }
}

pub fn magic() -> EmitterDesc {
    EmitterDesc {
        name: "magic".into(),
        max_particles: 512,
        rate: 120.0,
        shape: EmitShape::Sphere { radius: 0.75, shell: true },
        life: RangeF32::new(0.8, 1.5),
        speed: RangeF32::new(0.45, 1.55),
        size: RangeF32::new(0.16, 0.34),
        gravity: Vec3::new(0.0, 0.65, 0.0),
        drag: 0.55,
        turbulence_strength: 1.6,
        color_over_life: CurveColor {
            keys: vec![
                (0.0, Vec4::new(0.3, 0.9, 1.0, 0.0)),
                (0.3, Vec4::new(0.62, 0.38, 1.0, 0.95)),
                (1.0, Vec4::new(0.95, 0.22, 0.88, 0.0)),
            ],
        },
        light_chance: 0.04,
        ..EmitterDesc::default()
    }
}

/// Crisp non-gore impact burst (kinetic flash, sparks, and micro-dust ring).
pub fn blood_free_hit() -> EmitterDesc {
    EmitterDesc {
        name: "blood_free_hit".into(),
        max_particles: 256,
        rate: 0.0,
        bursts: vec![Burst { time: 0.0, count: 64, cycles: 1, interval: 0.0 }],
        looping: false,
        duration: 0.5,
        shape: EmitShape::Cone { angle_rad: 1.15, radius: 0.06 },
        life: RangeF32::new(0.2, 0.5),
        speed: RangeF32::new(3.8, 9.5),
        size: RangeF32::new(0.10, 0.22),
        gravity: Vec3::new(0.0, -5.0, 0.0),
        drag: 2.0,
        color_over_life: CurveColor::linear(
            Vec4::new(1.0, 0.94, 0.68, 1.0),
            Vec4::new(1.0, 0.45, 0.12, 0.0),
        ),
        light_chance: 0.08,
        light_radius: 3.0,
        ..EmitterDesc::default()
    }
}

pub fn water_splash() -> EmitterDesc {
    EmitterDesc {
        name: "water_splash".into(),
        max_particles: 512,
        rate: 0.0,
        bursts: vec![Burst { time: 0.0, count: 110, cycles: 1, interval: 0.0 }],
        looping: false,
        duration: 1.0,
        shape: EmitShape::Cone { angle_rad: 0.72, radius: 0.24 },
        life: RangeF32::new(0.4, 0.95),
        speed: RangeF32::new(2.8, 6.8),
        size: RangeF32::new(0.15, 0.34),
        gravity: Vec3::new(0.0, -9.81, 0.0),
        drag: 0.38,
        bounce: 0.2,
        color_over_life: CurveColor::linear(
            Vec4::new(0.76, 0.92, 1.0, 0.92),
            Vec4::new(0.9, 0.96, 1.0, 0.0),
        ),
        sort_by_depth: true,
        ..EmitterDesc::default()
    }
}

/// A jet of water that goes on: a sprinkler, a burst pipe, a fountain. It goes along the upright axis of its entity.
pub fn spray() -> EmitterDesc {
    EmitterDesc {
        name: "spray".into(),
        max_particles: 2048,
        rate: 1100.0,
        shape: EmitShape::Cone { angle_rad: 0.07, radius: 0.012 },
        life: RangeF32::new(0.9, 1.7),
        speed: RangeF32::new(6.2, 7.6),
        size: RangeF32::new(0.018, 0.055),
        gravity: Vec3::new(0.0, -9.81, 0.0),
        drag: 0.16,
        bounce: 0.12,
        size_over_life: CurveF32 { keys: vec![(0.0, 0.7), (0.4, 1.0), (1.0, 1.5)] },
        color_over_life: CurveColor::linear(Vec4::new(0.9, 0.97, 1.0, 0.85), Vec4::new(0.9, 0.96, 1.0, 0.0)),
        sort_by_depth: true,
        ..EmitterDesc::default()
    }
}

pub fn portal() -> EmitterDesc {
    EmitterDesc {
        name: "portal".into(),
        max_particles: 768,
        rate: 190.0,
        shape: EmitShape::Sphere { radius: 1.45, shell: true },
        life: RangeF32::new(0.85, 1.65),
        speed: RangeF32::new(0.25, 0.85),
        size: RangeF32::new(0.18, 0.38),
        gravity: Vec3::ZERO,
        drag: 0.4,
        turbulence_strength: 1.15,
        attractors: vec![crate::desc::Attractor { pos: Vec3::ZERO, strength: 6.5, radius: 3.5 }],
        color_over_life: CurveColor::linear(
            Vec4::new(0.22, 0.95, 0.92, 0.9),
            Vec4::new(0.32, 0.18, 0.98, 0.0),
        ),
        light_chance: 0.03,
        ..EmitterDesc::default()
    }
}

pub fn leaves() -> EmitterDesc {
    EmitterDesc {
        name: "leaves".into(),
        max_particles: 512,
        rate: 32.0,
        shape: EmitShape::Box(Vec3::new(7.0, 2.6, 5.0)),
        life: RangeF32::new(3.5, 6.5),
        speed: RangeF32::new(0.25, 0.75),
        size: RangeF32::new(0.22, 0.38),
        spin: RangeF32::new(-3.2, 3.2),
        direction: Vec3::new(0.0, -1.0, 0.0),
        gravity: Vec3::new(0.0, -0.7, 0.0),
        wind: Vec3::new(1.05, 0.0, 0.35),
        drag: 1.0,
        turbulence_strength: 1.55,
        bounce: 0.08,
        friction: 0.65,
        color_over_life: CurveColor::linear(
            Vec4::new(0.94, 0.48, 0.10, 1.0),
            Vec4::new(0.68, 0.24, 0.04, 0.0),
        ),
        ..EmitterDesc::default()
    }
}
