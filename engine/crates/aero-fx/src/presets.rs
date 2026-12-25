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
        "portal",
        "leaves",
    ]
}

pub fn fire() -> EmitterDesc {
    EmitterDesc {
        name: "fire".into(),
        max_particles: 512,
        rate: 120.0,
        shape: EmitShape::Cone { angle_rad: 0.35, radius: 0.25 },
        life: RangeF32::new(0.4, 0.9),
        speed: RangeF32::new(1.5, 3.2),
        size: RangeF32::new(0.25, 0.55),
        gravity: Vec3::new(0.0, 2.2, 0.0),
        drag: 0.8,
        turbulence_strength: 1.4,
        size_over_life: CurveF32 { keys: vec![(0.0, 0.4), (0.3, 1.0), (1.0, 0.1)] },
        color_over_life: CurveColor {
            keys: vec![
                (0.0, Vec4::new(1.0, 0.95, 0.4, 1.0)),
                (0.45, Vec4::new(1.0, 0.35, 0.04, 0.85)),
                (1.0, Vec4::new(0.15, 0.02, 0.01, 0.0)),
            ],
        },
        flipbook: Some(Flipbook { cols: 4, rows: 4, fps: 20.0, loop_anim: false }),
        light_chance: 0.05,
        light_radius: 5.0,
        light_intensity: 3.5,
        sort_by_depth: true,
        ..EmitterDesc::default()
    }
}

pub fn smoke() -> EmitterDesc {
    EmitterDesc {
        name: "smoke".into(),
        max_particles: 512,
        rate: 30.0,
        shape: EmitShape::Sphere { radius: 0.3, shell: false },
        life: RangeF32::new(2.0, 4.0),
        speed: RangeF32::new(0.4, 1.0),
        size: RangeF32::new(0.4, 0.8),
        gravity: Vec3::new(0.0, 0.8, 0.0),
        wind: Vec3::new(0.6, 0.0, 0.2),
        drag: 0.5,
        turbulence_strength: 0.7,
        size_over_life: CurveF32::linear(0.6, 2.2),
        color_over_life: CurveColor::linear(
            Vec4::new(0.18, 0.18, 0.2, 0.55),
            Vec4::new(0.12, 0.12, 0.14, 0.0),
        ),
        sort_by_depth: true,
        ..EmitterDesc::default()
    }
}

pub fn sparks() -> EmitterDesc {
    EmitterDesc {
        name: "sparks".into(),
        max_particles: 512,
        rate: 80.0,
        shape: EmitShape::Cone { angle_rad: 0.8, radius: 0.05 },
        life: RangeF32::new(0.25, 0.75),
        speed: RangeF32::new(5.0, 12.0),
        size: RangeF32::new(0.03, 0.07),
        gravity: Vec3::new(0.0, -9.81, 0.0),
        drag: 0.35,
        bounce: 0.65,
        friction: 0.15,
        color_over_life: CurveColor::linear(
            Vec4::new(1.0, 0.82, 0.35, 1.0),
            Vec4::new(1.0, 0.25, 0.02, 0.0),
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
        bursts: vec![Burst { time: 0.0, count: 240, cycles: 1, interval: 0.0 }],
        looping: false,
        duration: 1.5,
        shape: EmitShape::Sphere { radius: 0.25, shell: true },
        life: RangeF32::new(0.4, 1.4),
        speed: RangeF32::new(4.0, 16.0),
        size: RangeF32::new(0.3, 0.9),
        gravity: Vec3::new(0.0, -3.5, 0.0),
        drag: 1.8,
        turbulence_strength: 2.0,
        size_over_life: CurveF32::linear(0.5, 2.0),
        color_over_life: CurveColor {
            keys: vec![
                (0.0, Vec4::new(1.0, 0.95, 0.7, 1.0)),
                (0.3, Vec4::new(1.0, 0.4, 0.05, 0.9)),
                (1.0, Vec4::new(0.1, 0.1, 0.1, 0.0)),
            ],
        },
        light_chance: 0.1,
        light_radius: 12.0,
        light_intensity: 8.0,
        sort_by_depth: true,
        ..EmitterDesc::default()
    }
}

pub fn dust() -> EmitterDesc {
    EmitterDesc {
        name: "dust".into(),
        max_particles: 512,
        rate: 25.0,
        shape: EmitShape::Box(Vec3::new(4.0, 1.5, 4.0)),
        life: RangeF32::new(3.0, 6.0),
        speed: RangeF32::new(0.05, 0.2),
        size: RangeF32::new(0.05, 0.18),
        gravity: Vec3::new(0.0, -0.05, 0.0),
        turbulence_strength: 0.25,
        color_over_life: CurveColor {
            keys: vec![
                (0.0, Vec4::new(0.7, 0.65, 0.55, 0.0)),
                (0.5, Vec4::new(0.7, 0.65, 0.55, 0.35)),
                (1.0, Vec4::new(0.7, 0.65, 0.55, 0.0)),
            ],
        },
        ..EmitterDesc::default()
    }
}

pub fn rain() -> EmitterDesc {
    EmitterDesc {
        name: "rain".into(),
        max_particles: 2048,
        rate: 600.0,
        shape: EmitShape::Box(Vec3::new(12.0, 0.5, 12.0)),
        life: RangeF32::new(0.8, 1.4),
        speed: RangeF32::new(14.0, 18.0),
        size: RangeF32::new(0.02, 0.04),
        direction: Vec3::new(0.0, -1.0, 0.0),
        gravity: Vec3::new(0.0, -9.81, 0.0),
        drag: 0.05,
        bounce: 0.1,
        color_over_life: CurveColor::constant(Vec4::new(0.65, 0.78, 0.95, 0.55)),
        ..EmitterDesc::default()
    }
}

pub fn snow() -> EmitterDesc {
    EmitterDesc {
        name: "snow".into(),
        max_particles: 2048,
        rate: 250.0,
        shape: EmitShape::Box(Vec3::new(14.0, 0.5, 14.0)),
        life: RangeF32::new(4.0, 8.0),
        speed: RangeF32::new(0.6, 1.2),
        size: RangeF32::new(0.04, 0.09),
        direction: Vec3::new(0.0, -1.0, 0.0),
        gravity: Vec3::new(0.0, -0.35, 0.0),
        wind: Vec3::new(0.4, 0.0, 0.1),
        drag: 1.2,
        turbulence_strength: 0.65,
        color_over_life: CurveColor::constant(Vec4::new(0.92, 0.95, 1.0, 0.85)),
        ..EmitterDesc::default()
    }
}

pub fn magic() -> EmitterDesc {
    EmitterDesc {
        name: "magic".into(),
        max_particles: 512,
        rate: 90.0,
        shape: EmitShape::Sphere { radius: 0.6, shell: true },
        life: RangeF32::new(0.7, 1.4),
        speed: RangeF32::new(0.4, 1.5),
        size: RangeF32::new(0.08, 0.18),
        gravity: Vec3::new(0.0, 0.6, 0.0),
        drag: 0.6,
        turbulence_strength: 1.5,
        color_over_life: CurveColor {
            keys: vec![
                (0.0, Vec4::new(0.3, 0.85, 1.0, 0.0)),
                (0.3, Vec4::new(0.55, 0.35, 1.0, 1.0)),
                (1.0, Vec4::new(0.9, 0.2, 0.85, 0.0)),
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
        bursts: vec![Burst { time: 0.0, count: 36, cycles: 1, interval: 0.0 }],
        looping: false,
        duration: 0.5,
        shape: EmitShape::Cone { angle_rad: 1.1, radius: 0.04 },
        life: RangeF32::new(0.15, 0.4),
        speed: RangeF32::new(3.5, 9.0),
        size: RangeF32::new(0.06, 0.14),
        gravity: Vec3::new(0.0, -5.0, 0.0),
        drag: 2.2,
        color_over_life: CurveColor::linear(
            Vec4::new(1.0, 0.92, 0.65, 1.0),
            Vec4::new(0.95, 0.5, 0.15, 0.0),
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
        bursts: vec![Burst { time: 0.0, count: 64, cycles: 1, interval: 0.0 }],
        looping: false,
        duration: 1.0,
        shape: EmitShape::Cone { angle_rad: 0.7, radius: 0.18 },
        life: RangeF32::new(0.35, 0.9),
        speed: RangeF32::new(2.5, 6.5),
        size: RangeF32::new(0.08, 0.2),
        gravity: Vec3::new(0.0, -9.81, 0.0),
        drag: 0.4,
        bounce: 0.2,
        color_over_life: CurveColor::linear(
            Vec4::new(0.75, 0.9, 1.0, 0.85),
            Vec4::new(0.88, 0.95, 1.0, 0.0),
        ),
        sort_by_depth: true,
        ..EmitterDesc::default()
    }
}

pub fn portal() -> EmitterDesc {
    EmitterDesc {
        name: "portal".into(),
        max_particles: 768,
        rate: 150.0,
        shape: EmitShape::Sphere { radius: 1.4, shell: true },
        life: RangeF32::new(0.8, 1.6),
        speed: RangeF32::new(0.2, 0.8),
        size: RangeF32::new(0.09, 0.22),
        gravity: Vec3::ZERO,
        drag: 0.4,
        turbulence_strength: 1.1,
        attractors: vec![crate::desc::Attractor { pos: Vec3::ZERO, strength: 6.5, radius: 3.5 }],
        color_over_life: CurveColor::linear(
            Vec4::new(0.2, 0.95, 0.9, 0.95),
            Vec4::new(0.25, 0.15, 0.95, 0.0),
        ),
        light_chance: 0.03,
        ..EmitterDesc::default()
    }
}

pub fn leaves() -> EmitterDesc {
    EmitterDesc {
        name: "leaves".into(),
        max_particles: 512,
        rate: 18.0,
        shape: EmitShape::Box(Vec3::new(8.0, 1.0, 8.0)),
        life: RangeF32::new(3.5, 6.5),
        speed: RangeF32::new(0.2, 0.7),
        size: RangeF32::new(0.12, 0.22),
        spin: RangeF32::new(-3.0, 3.0),
        direction: Vec3::new(0.0, -1.0, 0.0),
        gravity: Vec3::new(0.0, -0.65, 0.0),
        wind: Vec3::new(0.9, 0.0, 0.3),
        drag: 1.1,
        turbulence_strength: 1.2,
        color_over_life: CurveColor::linear(
            Vec4::new(0.85, 0.42, 0.08, 1.0),
            Vec4::new(0.55, 0.22, 0.05, 0.0),
        ),
        ..EmitterDesc::default()
    }
}
