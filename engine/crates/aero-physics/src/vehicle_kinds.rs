//! Specialized vehicle dynamics: motorbike balance, boat buoyancy/rudder, hovercraft air cushion,
//! and simple aerodynamic airplane flight. Shared with `vehicle.rs`.

use crate::types::{BodyId, QueryFilter};
use crate::world::World;
use aero_math::{Quat, Ray, Vec3};

/// Vehicle archetype selectable from the single `Car` component.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum VehicleKind {
    #[default]
    Car = 0,
    Bike = 1,
    Boat = 2,
    Hovercraft = 3,
    Plane = 4,
}

impl VehicleKind {
    pub fn from_u32(v: u32) -> Self {
        match v {
            1 => Self::Bike,
            2 => Self::Boat,
            3 => Self::Hovercraft,
            4 => Self::Plane,
            _ => Self::Car,
        }
    }
}

/// Applies upright lean/balance torque to a two-wheel motorbike so it leans into turns and stays up.
pub(crate) fn step_bike_balance(
    world: &mut World,
    chassis: BodyId,
    rot: Quat,
    vel: Vec3,
    ang_vel: Vec3,
    steer: f32,
    dt: f32,
) {
    let fwd = (rot * -Vec3::Z).normalize_or(-Vec3::Z);
    let up = (rot * Vec3::Y).normalize_or(Vec3::Y);
    let right = (rot * Vec3::X).normalize_or(Vec3::X);
    let speed = vel.dot(fwd).abs();
    // Lean into the turn proportional to speed (clamped ~30 deg).
    let target_lean = -steer * (speed * 0.045).clamp(0.0, 0.52);
    // Right-handed frame (-Z forward, +Y up): target up leans into the turn by `target_lean`.
    let flat_right = Vec3::new(right.x, 0.0, right.z).normalize_or(Vec3::X);
    let (sn, cs) = aero_math::sin_cos(target_lean);
    let target_up = (Vec3::Y * cs + flat_right * sn).normalize();
    let roll_err = up.cross(target_up).dot(fwd);
    let roll_rate = ang_vel.dot(fwd);
    let mass = world.mass(chassis).unwrap_or(220.0).max(1.0);
    // Counteract lateral tire overturn torque cleanly so a two-wheeler balances while cornering.
    let eff_i = mass * 0.45;
    let torque = (roll_err * 95.0 - roll_rate * 16.0) * eff_i;
    let imp = fwd * (torque * dt);
    world.apply_angular_impulse(chassis, imp);
}

/// Steps a buoyancy-driven boat with hull keel drag, propeller thrust, and rudder yaw.
pub(crate) fn step_boat(
    world: &mut World,
    chassis: BodyId,
    pos: Vec3,
    rot: Quat,
    vel: Vec3,
    ang_vel: Vec3,
    throttle: f32,
    brake: f32,
    steer: f32,
    water_level: Option<f32>,
    max_thrust: f32,
    dt: f32,
) {
    let mass = world.mass(chassis).unwrap_or(800.0).max(1.0);
    let level = water_level.unwrap_or(0.0);
    let corners = [
        Vec3::new(-0.9, -0.3, -1.6),
        Vec3::new(0.9, -0.3, -1.6),
        Vec3::new(-0.9, -0.3, 1.6),
        Vec3::new(0.9, -0.3, 1.6),
    ];
    let mut submerged = 0usize;
    let grav = world.settings.gravity.y.abs().max(0.1);
    for c in corners {
        let wp = pos + rot * c;
        let depth = (level - wp.y).max(0.0);
        if depth <= 0.0 { continue; }
        submerged += 1;
        let r = wp - pos;
        let pt_v = vel + ang_vel.cross(r);
        let buoy = (mass * grav * 0.55 * depth.min(1.6)) - pt_v.y * mass * 1.4;
        if buoy > 0.0 {
            world.apply_impulse_at(chassis, Vec3::Y * (buoy * dt), wp);
        }
    }
    if submerged == 0 {
        return;
    }
    let frac = submerged as f32 * 0.25;
    let fwd = (rot * -Vec3::Z).normalize_or(-Vec3::Z);
    let right = (rot * Vec3::X).normalize_or(Vec3::X);
    let v_fwd = vel.dot(fwd);
    let v_lat = vel.dot(right);
    // Keel resists sideways slip much harder than forward motion.
    let drag_lat = -v_lat * mass * 3.8 * frac;
    let drag_fwd = -(v_fwd * 0.55 + v_fwd * v_fwd.abs() * 0.08) * mass * frac;
    let drive = (throttle - brake * 0.6) * max_thrust * 0.8 * frac;
    let thrust_pt = pos + rot * Vec3::new(0.0, -0.25, 1.6);
    world.apply_impulse_at(chassis, (fwd * (drive + drag_fwd) + right * drag_lat) * dt, thrust_pt);
    // Rudder yaw torque scales with forward flow (plus gentle bow thruster at zero speed).
    let rudder = -steer * (v_fwd.abs().max(1.5) * 0.65) * mass * frac;
    let yaw_damp = -ang_vel.y * mass * 3.5 * frac;
    world.apply_angular_impulse(chassis, Vec3::Y * ((rudder + yaw_damp) * dt));
    // Gentle hull righting torque so waves don't capsize the boat permanently.
    let up = rot * Vec3::Y;
    let tilt = up.cross(Vec3::Y);
    world.apply_angular_impulse(chassis, tilt * (mass * 8.0 * dt) - Vec3::new(ang_vel.x, 0.0, ang_vel.z) * (mass * 2.2 * dt));
}

/// Steps an air-cushion hovercraft riding over both solid ground and water.
pub(crate) fn step_hovercraft(
    world: &mut World,
    chassis: BodyId,
    pos: Vec3,
    rot: Quat,
    vel: Vec3,
    ang_vel: Vec3,
    throttle: f32,
    brake: f32,
    steer: f32,
    water_level: Option<f32>,
    max_thrust: f32,
    filter: &QueryFilter,
    dt: f32,
) {
    let mass = world.mass(chassis).unwrap_or(600.0).max(1.0);
    let hover_h = 0.85f32;
    let grav = world.settings.gravity.y.abs().max(0.1);
    let pads = [
        Vec3::new(-0.9, -0.2, -1.3),
        Vec3::new(0.9, -0.2, -1.3),
        Vec3::new(-0.9, -0.2, 1.3),
        Vec3::new(0.9, -0.2, 1.3),
    ];
    let mut grounded = 0usize;
    for p in pads {
        let wp = pos + rot * p;
        let ray_hit = world.raycast(&Ray { origin: wp, direction: -Vec3::Y }, hover_h * 1.5, filter);
        let ground_y = ray_hit.map_or(f32::NEG_INFINITY, |h| h.point.y);
        let support_y = match water_level {
            Some(wl) => ground_y.max(wl),
            None => ground_y,
        };
        let dist = wp.y - support_y;
        if dist < hover_h && dist.is_finite() {
            grounded += 1;
            let comp = hover_h - dist;
            let r = wp - pos;
            let pt_v = vel + ang_vel.cross(r);
            let f_up = (comp * mass * grav * 1.4 - pt_v.y * mass * 2.2).max(0.0);
            world.apply_impulse_at(chassis, Vec3::Y * (f_up * dt), wp);
        }
    }
    let fwd = (rot * -Vec3::Z).normalize_or(-Vec3::Z);
    let right = (rot * Vec3::X).normalize_or(Vec3::X);
    let v_fwd = vel.dot(fwd);
    let v_lat = vel.dot(right);
    if grounded > 0 {
        let drive = (throttle - brake * 0.7) * max_thrust * 0.85;
        let drag = -(fwd * v_fwd * 0.45 + right * v_lat * 1.35) * mass;
        world.apply_impulse_at(chassis, (fwd * drive + drag) * dt, pos);
    }
    let yaw = -steer * mass * 3.8 - ang_vel.y * mass * 2.6;
    world.apply_angular_impulse(chassis, Vec3::Y * (yaw * dt));
    let up = rot * Vec3::Y;
    let tilt = up.cross(Vec3::Y);
    world.apply_angular_impulse(chassis, tilt * (mass * 12.0 * dt) - Vec3::new(ang_vel.x, 0.0, ang_vel.z) * (mass * 3.5 * dt));
}

/// Steps simple aerodynamic lift, drag, thrust, and attitude control for a fixed-wing airplane.
pub(crate) fn step_plane(
    world: &mut World,
    chassis: BodyId,
    pos: Vec3,
    rot: Quat,
    vel: Vec3,
    ang_vel: Vec3,
    throttle: f32,
    brake: f32,
    steer: f32,
    pitch_in: f32,
    max_thrust: f32,
    dt: f32,
) {
    let mass = world.mass(chassis).unwrap_or(900.0).max(1.0);
    let fwd = (rot * -Vec3::Z).normalize_or(-Vec3::Z);
    let up = (rot * Vec3::Y).normalize_or(Vec3::Y);
    let right = (rot * Vec3::X).normalize_or(Vec3::X);
    let v_fwd = vel.dot(fwd).max(0.0);
    let v_up = vel.dot(up);
    let v_lat = vel.dot(right);
    // Lift scales with forward airspeed squared and small angle of attack (wing ~14 m^2, gentle stall).
    let aoa = aero_math::atan2(-v_up, v_fwd.max(2.0)).clamp(-0.35, 0.35);
    let cl = (0.38 + aoa * 4.5).clamp(-0.6, 1.55);
    let lift_mag = (0.5 * 1.225 * v_fwd * v_fwd * 14.0 * cl).clamp(-mass * 18.0, mass * 24.0);
    let drag_mag = 0.5 * 1.225 * v_fwd * v_fwd * 0.65;
    let thrust = (throttle.max(0.0) * max_thrust * 1.8) - brake * mass * v_fwd.min(8.0) * 0.6;
    let side_force = -v_lat * mass * 0.9;
    let total_f = fwd * (thrust - drag_mag) + up * lift_mag + right * side_force;
    world.apply_impulse_at(chassis, total_f * dt, pos);
    // Control authority grows with airspeed so planes rotate smoothly at takeoff speed.
    let auth = (v_fwd / 12.0).clamp(0.15, 1.6);
    let roll_t = steer * auth * mass * 3.0;
    let pitch_t = pitch_in * auth * mass * 5.0;
    let yaw_t = -steer * auth * mass * 1.0;
    let ctrl = fwd * roll_t + right * pitch_t + up * yaw_t;
    let damp = -ang_vel * (mass * (1.8 + auth * 1.2));
    world.apply_angular_impulse(chassis, (ctrl + damp) * dt);
}
