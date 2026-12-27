//! Fires: each is one body of flames that the shader looks through. Matches `shaders/render/flame.glsl`.
use crate::camera::Eye;
use crate::scene::Scene;
use aero_math::{powf, sin, Vec3};
use aero_script::Light;
use aero_world::Entity;

/// Seconds until it burns as high as it will, or is out.
const GROWS: f64 = 0.6;
/// Metres that a fire of size 1 is high and wide.
const HIGH: f32 = 1.5;
const WIDE: f32 = 0.34;

/// Within the 128 bytes that every GPU takes along with a drawing.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct FlamePush {
    pub frame: u64,
    pub noise: u32,
    pub seed: f32,
    pub foot: Vec3,
    pub high: f32,
    /// How far wind and its own way bend the tip.
    pub lean: Vec3,
    pub wide: f32,
    pub color: Vec3,
    pub strength: f32,
}

pub(crate) struct Flame {
    pub push: FlamePush,
    /// How far ahead of the camera it is.
    pub far: f32,
}

/// All fires in front of the camera, the farthest first.
pub(crate) fn collect(scene: &Scene, eye: &Eye, part: f32) -> Vec<Flame> {
    let now = scene.seconds + (part as f64 - 1.0) * scene.dt as f64;
    let forward = eye.place.rotation * -Vec3::Z;
    let fires = scene.effects.iter().filter(|e| e.kind == "fire" && e.effect.on != 0 && e.effect.amount > 0.0);
    let mut all: Vec<Flame> = fires.filter_map(|e| {
        let (place, was) = (scene.place(e.entity, part)?, scene.place(e.entity, 0.0)?);
        let to = scene.place(e.entity, 1.0)?;
        let size = e.effect.size.max(0.01);
        let grown = (((now - e.since) / GROWS) as f32).clamp(0.0, 1.0);
        let high = HIGH * size * powf(e.effect.amount, 0.35) * (0.35 + 0.65 * grown);
        let wide = WIDE * size * powf(e.effect.amount, 0.25);
        let far = (place.position - eye.place.position).dot(forward);
        if far < -2.0 * high {
            return None;
        }
        // Flames rise at some metres per second, and lag behind by what their fire does meanwhile.
        let rises = 1.6 + 1.4 * high.sqrt();
        let speed = (to.position - was.position) / scene.dt.max(1e-4);
        let lean = (scene.sky.wind * 0.45 - speed) * (high / rises);
        let lean = Vec3::new(lean.x, 0.0, lean.z);
        let lean = lean * (1.2 * high / lean.length().max(1.2 * high));
        let push = FlamePush {
            frame: 0, noise: 0, seed: (e.entity.index % 97) as f32 * 0.137, foot: place.position, high, lean, wide,
            color: e.effect.color, strength: grown,
        };
        Some(Flame { push, far })
    }).collect();
    all.sort_by(|a, b| b.far.total_cmp(&a.far));
    // Smoke is joined with the picture once before the fires and once after them, not between any two: that costs
    // more than the flames. So all are as far away as the one that is seen largest.
    let large = |f: &Flame| f.push.high / f.far.max(0.1);
    if let Some(far) = all.iter().max_by(|a, b| large(a).total_cmp(&large(b))).map(|f| f.far) {
        all.iter_mut().for_each(|f| f.far = far);
    }
    all
}

/// The light of a fire that has no `light` of its own, and where it is above the foot.
pub(crate) fn lamp(entity: Entity, size: f32, amount: f32, color: Vec3, seconds: f64) -> (Light, Vec3) {
    use aero_script::Component;
    let t = (seconds % 1000.0) as f32 + entity.index as f32 * 1.7;
    let flickers = 1.0 + 0.10 * sin(t * 11.3) + 0.08 * sin(t * 17.9 + 1.3) + 0.06 * sin(t * 29.7 + 0.4);
    let power = 80.0 * powf(size, 1.3) * powf(amount.max(0.0), 0.6) * flickers;
    let light = Light { color: Vec3::new(1.0, 0.72, 0.42) * color, power, reach: (9.0 * size.sqrt()).clamp(4.0, 40.0), size: 0.16 * size, ..Light::start() };
    (light, Vec3::Y * (0.45 * HIGH * size))
}
