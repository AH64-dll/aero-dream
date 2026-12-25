//! Buoyancy and hydrodynamic drag in water volumes defined by a height function.

use crate::types::BodyId;
use crate::world::World;
use aero_math::Vec3;

/// Water volume parameters for Archimedes buoyancy and linear/angular drag.
#[derive(Clone, Copy, Debug)]
pub struct WaterVolume {
    /// Fluid density in kg/m^3 (fresh water is ~1000).
    pub density: f32,
    pub linear_drag: f32,
    pub angular_drag: f32,
    pub flow_velocity: Vec3,
    pub gravity_y: f32,
}

impl Default for WaterVolume {
    fn default() -> Self {
        Self {
            density: 1000.0,
            linear_drag: 2.5,
            angular_drag: 1.5,
            flow_velocity: Vec3::ZERO,
            gravity_y: 9.81,
        }
    }
}

/// Applies buoyant forces, stabilizing torque, and water drag to `bodies` using `height_at(x, z)`.
pub fn apply_buoyancy<F>(
    world: &mut World,
    bodies: &[BodyId],
    volume: &WaterVolume,
    dt: f32,
    mut height_at: F,
) where
    F: FnMut(f32, f32) -> f32,
{
    if dt <= 0.0 || !dt.is_finite() {
        return;
    }
    for &bid in bodies {
        if !world.is_valid(bid) { continue; }
        let i = bid.index as usize;
        if !world.bodies.is_dynamic(i) { continue; }
        let Some(shape) = world.shape(world.bodies.shape[i]) else { continue };
        let pos = world.bodies.pos(i);
        let rot = world.bodies.rot(i);
        let bb = shape.world_bounds(pos, rot);
        let h_min = bb.min.y;
        let h_max = bb.max.y;
        let height = (h_max - h_min).max(0.01);

        // Estimate volume from shape mass properties at unit density.
        let approx_vol = shape.mass_props(1.0).mass.max(0.0);
        if approx_vol <= 1e-8 { continue; }

        // Sample 4 horizontal corners + center to capture wave tilt torque cleanly.
        let cx = (bb.min.x + bb.max.x) * 0.5;
        let cz = (bb.min.z + bb.max.z) * 0.5;
        let samples = [
            Vec3::new(cx, pos.y, cz),
            Vec3::new(bb.min.x, pos.y, bb.min.z),
            Vec3::new(bb.max.x, pos.y, bb.min.z),
            Vec3::new(bb.min.x, pos.y, bb.max.z),
            Vec3::new(bb.max.x, pos.y, bb.max.z),
        ];
        let mut sub_sum = 0.0f32;
        let mut cob = Vec3::ZERO;
        for sp in &samples {
            let water_y = height_at(sp.x, sp.z);
            let frac = ((water_y - h_min) / height).clamp(0.0, 1.0);
            if frac > 0.0 {
                sub_sum += frac;
                let sample_y = h_min + 0.5 * frac * height;
                cob += Vec3::new(sp.x, sample_y, sp.z) * frac;
            }
        }
        if sub_sum <= 1e-6 { continue; }
        let avg_sub = sub_sum / samples.len() as f32;
        cob /= sub_sum;

        let buoy_force = Vec3::new(0.0, volume.density * volume.gravity_y * approx_vol * avg_sub, 0.0);
        world.apply_impulse_at(bid, buoy_force * dt, cob);

        // Linear & angular drag proportional to submerged fraction.
        let v = world.bodies.vel(i) - volume.flow_velocity;
        let w = world.bodies.ang_vel(i);
        let ld = (1.0 / (1.0 + volume.linear_drag.max(0.0) * avg_sub * dt)).clamp(0.0, 1.0);
        let ad = (1.0 / (1.0 + volume.angular_drag.max(0.0) * avg_sub * dt)).clamp(0.0, 1.0);
        let new_v = volume.flow_velocity + v * ld;
        world.set_velocity(bid, new_v, w * ad);
    }
}
