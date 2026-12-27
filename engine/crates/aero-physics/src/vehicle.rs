//! Raycast vehicle controller with suspension, tire friction curves, engine, and gearbox.

use crate::types::{BodyId, QueryFilter};
use crate::vehicle_kinds::{step_bike_balance, step_boat, step_hovercraft, step_plane, VehicleKind};
use crate::world::World;
use aero_math::{Quat, Ray, Vec3};

/// Pacejka Magic Formula producing normalized grip in `[-D..D]` from slip angle or ratio.
#[inline]
pub fn pacejka(slip: f32, stiffness_b: f32, shape_c: f32, peak_d: f32, curve_e: f32) -> f32 {
    let bx = stiffness_b * slip;
    let at = aero_math::atan2(bx, 1.0);
    let arg = shape_c * aero_math::atan2(bx - curve_e * (bx - at), 1.0);
    peak_d * aero_math::sin(arg)
}

/// Configuration for one wheel attached in chassis local coordinates.
#[derive(Clone, Copy, Debug)]
pub struct WheelDesc {
    pub anchor_local: Vec3,
    pub suspension_dir_local: Vec3,
    pub rest_length: f32,
    pub radius: f32,
    pub spring_stiffness: f32,
    pub damper_compression: f32,
    pub damper_rebound: f32,
    pub max_suspension_force: f32,
    pub grip_lateral: f32,
    pub grip_longitudinal: f32,
    pub steered: bool,
    pub driven: bool,
    pub handbrake: bool,
    /// Optional anti-roll partner wheel index (e.g., left-front pairs with right-front).
    pub axle_pair: Option<usize>,
}

/// Runtime telemetry for a single wheel.
#[derive(Clone, Copy, Debug, Default)]
pub struct WheelState {
    pub grounded: bool,
    pub contact_point: Vec3,
    pub contact_normal: Vec3,
    pub ground_body: BodyId,
    pub compression: f32,
    pub prev_compression: f32,
    pub suspension_force: f32,
    pub steer_angle: f32,
    pub spin_angle: f32,
    pub spin_speed: f32,
}

/// Engine torque curve and transmission parameters.
#[derive(Clone, Copy, Debug)]
pub struct Drivetrain {
    pub max_engine_torque: f32,
    pub idle_rpm: f32,
    pub redline_rpm: f32,
    pub final_drive: f32,
    /// Forward gear ratios (indices 1..=gear_count). Reverse is `reverse_ratio`.
    pub gear_ratios: [f32; 6],
    pub gear_count: usize,
    pub reverse_ratio: f32,
    pub shift_up_rpm: f32,
    pub shift_down_rpm: f32,
    pub automatic: bool,
    pub anti_roll_stiffness: f32,
}

impl Default for Drivetrain {
    fn default() -> Self {
        Self {
            max_engine_torque: 450.0,
            idle_rpm: 900.0,
            redline_rpm: 6500.0,
            final_drive: 3.7,
            gear_ratios: [3.2, 2.1, 1.45, 1.05, 0.85, 0.7],
            gear_count: 5,
            reverse_ratio: -3.0,
            shift_up_rpm: 5600.0,
            shift_down_rpm: 2200.0,
            automatic: true,
            anti_roll_stiffness: 4000.0,
        }
    }
}

impl Drivetrain {
    /// Piecewise-parabolic torque fraction `[0.35..1.0]` peaking around 65% of redline.
    pub fn torque_curve(&self, rpm: f32) -> f32 {
        let peak = self.idle_rpm + (self.redline_rpm - self.idle_rpm) * 0.65;
        let span = (self.redline_rpm - self.idle_rpm).max(1.0);
        let norm = (rpm - peak) / span;
        (1.0 - 1.4 * norm * norm).clamp(0.35, 1.0)
    }
}

/// How far up to the middle of a car its tyres push.
const LOW: f32 = 0.6;

/// Driver control inputs for one tick.
#[derive(Clone, Copy, Debug, Default)]
pub struct VehicleInput {
    /// Below 0 it goes backwards.
    pub throttle: f32,
    pub brake: f32,
    /// 1 to the right.
    pub steer: f32,
    pub handbrake: bool,
    /// Optional manual gear override (`-1` reverse, `0` neutral, `1..=6` forward).
    pub manual_gear: Option<i32>,
}

/// Stateful raycast vehicle supporting cars, motorbikes, boats, hovercraft, and simple planes.
#[derive(Clone, Debug)]
pub struct Vehicle {
    pub chassis: BodyId,
    pub kind: VehicleKind,
    pub drivetrain: Drivetrain,
    pub wheels: Vec<WheelDesc>,
    pub states: Vec<WheelState>,
    pub gear: i32,
    pub rpm: f32,
    pub max_steer_angle: f32,
    /// Speed (m/s) at which maximum steering angle halves for high-speed stability.
    pub steer_speed_falloff: f32,
    pub max_brake_force: f32,
    /// Optional water surface height sampled by boats and hovercraft.
    pub water_level: Option<f32>,
    pub filter: QueryFilter,
}

impl Vehicle {
    pub fn new(chassis: BodyId, drivetrain: Drivetrain, wheels: Vec<WheelDesc>) -> Self {
        let count = wheels.len();
        let mut filter = QueryFilter::default();
        filter.ignore_body = chassis;
        Self {
            chassis,
            kind: VehicleKind::Car,
            drivetrain,
            wheels,
            states: vec![WheelState { ground_body: BodyId::INVALID, ..WheelState::default() }; count],
            gear: 1,
            rpm: drivetrain.idle_rpm,
            max_steer_angle: 0.55,
            steer_speed_falloff: 20.0,
            max_brake_force: 9000.0,
            water_level: None,
            filter,
        }
    }

    /// Steps suspension, tire slip curves, and specialized vehicle modes (`Bike`, `Boat`, `Hovercraft`, `Plane`).
    pub fn step(&mut self, world: &mut World, input: VehicleInput, dt: f32) {
        self.step_with_pitch(world, input, 0.0, dt);
    }

    /// Steps vehicle dynamics with an optional airplane pitch input (`-1..=1`).
    pub fn step_with_pitch(&mut self, world: &mut World, input: VehicleInput, pitch: f32, dt: f32) {
        if dt <= 0.0 || !dt.is_finite() || !world.is_valid(self.chassis) {
            return;
        }
        let pos = world.position(self.chassis).unwrap_or(Vec3::ZERO);
        let rot = world.rotation(self.chassis).unwrap_or(Quat::IDENTITY);
        let chassis_vel = world.linear_velocity(self.chassis).unwrap_or(Vec3::ZERO);
        let chassis_w = world.angular_velocity(self.chassis).unwrap_or(Vec3::ZERO);
        let mut throttle = input.throttle.clamp(-1.0, 1.0);
        let mut brake = input.brake.clamp(0.0, 1.0);
        let mut steer_in = input.steer.clamp(-1.0, 1.0);
        if matches!(self.kind, VehicleKind::Car | VehicleKind::Bike) {
            // Against the way it rolls the pedal is the brake. Once it stands, the gear changes.
            let rolls = chassis_vel.dot(rot * -Vec3::Z);
            if throttle * rolls < 0.0 && rolls.abs() > 0.6 {
                (brake, throttle) = (brake.max(throttle.abs()), 0.0);
            } else if throttle < 0.0 {
                self.gear = -1;
            } else if throttle > 0.0 && self.gear == -1 {
                self.gear = 1;
            }
            throttle = throttle.abs();
            // Angles grow to the left.
            steer_in = -steer_in;
        }
        let max_thrust = (self.drivetrain.max_engine_torque * self.drivetrain.final_drive * 3.2).max(1500.0);

        // Allow parked sleeping vehicles to stay asleep until driven, bumped, or unsupported.
        let sleeping = world.is_asleep(self.chassis) == Some(true);
        let no_input = throttle < 0.001 && brake < 0.001 && steer_in.abs() < 0.001 && pitch.abs() < 0.001;
        if sleeping && no_input && matches!(self.kind, VehicleKind::Car | VehicleKind::Bike) {
            let support_lost = self.states.iter().any(|s| s.grounded && !world.is_valid(s.ground_body));
            if !support_lost {
                return;
            }
            world.wake_body(self.chassis);
        }

        match self.kind {
            VehicleKind::Boat => {
                step_boat(
                    world, self.chassis, pos, rot, chassis_vel, chassis_w,
                    throttle, brake, steer_in, self.water_level, max_thrust, dt,
                );
                return;
            }
            VehicleKind::Hovercraft => {
                step_hovercraft(
                    world, self.chassis, pos, rot, chassis_vel, chassis_w,
                    throttle, brake, steer_in, self.water_level, max_thrust, &self.filter, dt,
                );
                return;
            }
            VehicleKind::Plane => {
                step_plane(
                    world, self.chassis, pos, rot, chassis_vel, chassis_w,
                    throttle, brake, steer_in, pitch.clamp(-1.0, 1.0), max_thrust, dt,
                );
                // Keep landing gear active while rolling on ground.
                if pos.y > 40.0 {
                    return;
                }
            }
            VehicleKind::Bike => {
                step_bike_balance(world, self.chassis, rot, chassis_vel, chassis_w, steer_in, dt);
            }
            VehicleKind::Car => {}
        }

        let fwd_world = rot * -Vec3::Z;
        let forward_speed = chassis_vel.dot(fwd_world);
        // Speed-dependent steering keeps low-speed turning tight and high-speed driving stable.
        let falloff = self.steer_speed_falloff.max(4.0);
        let speed_ratio = forward_speed.abs() / falloff;
        let eff_max_steer = self.max_steer_angle / (1.0 + speed_ratio * speed_ratio);

        // Update gear selection & engine RPM from average driven wheel angular speed.
        if let Some(mg) = input.manual_gear {
            self.gear = mg.clamp(-1, self.drivetrain.gear_count as i32);
        }
        let mut avg_wheel_w = 0.0f32;
        let mut driven_count = 0usize;
        for (i, w) in self.wheels.iter().enumerate() {
            if w.driven {
                avg_wheel_w += (forward_speed / w.radius.max(0.05)).abs();
                driven_count += 1;
            }
            let _ = i;
        }
        if driven_count > 0 { avg_wheel_w /= driven_count as f32; }
        let gear_ratio = self.active_ratio();
        let wheel_rpm = (avg_wheel_w * gear_ratio.abs() * self.drivetrain.final_drive * 60.0)
            / aero_math::TAU;
        self.rpm = (wheel_rpm + throttle * 400.0)
            .clamp(self.drivetrain.idle_rpm, self.drivetrain.redline_rpm);
        if self.drivetrain.automatic && input.manual_gear.is_none() {
            if self.gear >= 1 {
                if self.rpm > self.drivetrain.shift_up_rpm
                    && (self.gear as usize) < self.drivetrain.gear_count
                {
                    self.gear += 1;
                } else if self.rpm < self.drivetrain.shift_down_rpm && self.gear > 1 {
                    self.gear -= 1;
                }
            }
        }
        let engine_torque = self.drivetrain.max_engine_torque
            * self.drivetrain.torque_curve(self.rpm)
            * throttle
            * self.active_ratio()
            * self.drivetrain.final_drive;
        let driven_share = if driven_count > 0 { engine_torque / driven_count as f32 } else { 0.0 };

        let n_wheels = self.wheels.len();
        let mut ray_hits = vec![None; n_wheels];
        for i in 0..n_wheels {
            let w = self.wheels[i];
            let anchor_w = pos + rot * w.anchor_local;
            let dir_w = (rot * w.suspension_dir_local).normalize_or(-Vec3::Y);
            let max_len = w.rest_length + w.radius;
            // Multi-ray curved wheel profile rolls cleanly over stairs and rubble edges.
            let steer_a = if w.steered { steer_in * eff_max_steer } else { 0.0 };
            let w_fwd = (rot * Quat::from_axis_angle(Vec3::Y, steer_a) * -Vec3::Z).normalize_or(fwd_world);
            let mut best = world.raycast(&Ray { origin: anchor_w, direction: dir_w }, max_len, &self.filter);
            for side in [-1.0f32, 1.0f32] {
                let dx = side * (w.radius * 0.45);
                let rim_drop = w.radius - (w.radius * w.radius - dx * dx).max(0.0).sqrt();
                let side_origin = anchor_w + w_fwd * dx;
                let side_len = (max_len - rim_drop).max(0.05);
                if let Some(sh) = world.raycast(&Ray { origin: side_origin, direction: dir_w }, side_len, &self.filter) {
                    let adj_t = sh.t + rim_drop;
                    if best.is_none_or(|b| adj_t < b.t) {
                        let mut h = sh;
                        h.t = adj_t;
                        best = Some(h);
                    }
                }
            }
            ray_hits[i] = best;
            self.states[i].prev_compression = self.states[i].compression;
            self.states[i].steer_angle = steer_a;
        }

        // Apply suspension spring + damper forces.
        let mut susp_forces = vec![0.0f32; n_wheels];
        for i in 0..n_wheels {
            let w = self.wheels[i];
            let Some(hit) = ray_hits[i] else {
                self.states[i].grounded = false;
                self.states[i].compression = 0.0;
                self.states[i].suspension_force = 0.0;
                self.states[i].ground_body = BodyId::INVALID;
                continue;
            };
            let comp = (w.rest_length + w.radius - hit.t).clamp(0.0, w.rest_length);
            let comp_vel = (comp - self.states[i].prev_compression) / dt;
            let damper = if comp_vel >= 0.0 { w.damper_compression } else { w.damper_rebound };
            let force = (comp * w.spring_stiffness + comp_vel * damper)
                .clamp(0.0, w.max_suspension_force);
            susp_forces[i] = force;
            self.states[i].grounded = true;
            self.states[i].compression = comp;
            self.states[i].contact_point = hit.point;
            self.states[i].contact_normal = hit.normal;
            self.states[i].ground_body = hit.body;
        }

        // Anti-roll bars transfer force across paired wheels to reduce body roll in turns.
        if self.drivetrain.anti_roll_stiffness > 0.0 {
            for i in 0..n_wheels {
                if let Some(j) = self.wheels[i].axle_pair {
                    if j > i && j < n_wheels {
                        let diff = self.states[i].compression - self.states[j].compression;
                        let arf = diff * self.drivetrain.anti_roll_stiffness;
                        if self.states[i].grounded { susp_forces[i] = (susp_forces[i] + arf).max(0.0); }
                        if self.states[j].grounded { susp_forces[j] = (susp_forces[j] - arf).max(0.0); }
                    }
                }
            }
        }

        // Apply suspension, traction, braking, and lateral tire forces at each contact patch.
        let chassis_mass = world.mass(self.chassis).unwrap_or(1000.0).max(1.0);
        for i in 0..n_wheels {
            let w = self.wheels[i];
            let st = &mut self.states[i];
            let f_susp = susp_forces[i];
            st.suspension_force = f_susp;
            if !st.grounded {
                st.spin_angle = (st.spin_angle + st.spin_speed * dt).rem_euclid(aero_math::TAU);
                continue;
            }
            let dir_w = (rot * w.suspension_dir_local).normalize_or(-Vec3::Y);
            let push_dir = -dir_w;
            let resting = no_input && chassis_vel.length_squared() < 0.04 && chassis_w.length_squared() < 0.04;
            if resting {
                world.apply_impulse_at_no_wake(self.chassis, push_dir * (f_susp * dt), st.contact_point);
            } else {
                world.apply_impulse_at(self.chassis, push_dir * (f_susp * dt), st.contact_point);
            }

            let wheel_rot = rot * Quat::from_axis_angle(Vec3::Y, st.steer_angle);
            let w_fwd = (wheel_rot * -Vec3::Z).normalize_or(fwd_world);
            let w_right = (wheel_rot * Vec3::X).normalize_or(Vec3::X);
            let r = st.contact_point - pos;
            let pt_vel = chassis_vel + chassis_w.cross(r);
            let ground_vel = world.linear_velocity(st.ground_body).unwrap_or(Vec3::ZERO);
            let rel_v = pt_vel - ground_vel;
            let v_long = rel_v.dot(w_fwd);
            let v_lat = rel_v.dot(w_right);

            // Pacejka Magic Formula tire slip curve with combined friction ellipse.
            let lat_grip = if input.handbrake && w.handbrake {
                w.grip_lateral * 0.28
            } else {
                w.grip_lateral
            };
            let max_lat = f_susp * lat_grip;
            let max_long = f_susp * w.grip_longitudinal;
            let slip_angle = aero_math::atan2(v_lat, v_long.abs().max(0.6));
            let lat_curve = pacejka(-slip_angle, 8.5, 1.4, 1.0, 0.92);
            let max_lat_stop = (v_lat.abs() * chassis_mass) / (dt * n_wheels as f32).max(1e-4);
            let mut f_lat = (lat_curve * max_lat).clamp(-max_lat_stop, max_lat_stop);
            if v_long.abs() < 0.35 && v_lat.abs() < 0.35 && no_input {
                // Static parking friction holds parked vehicles dead still so they sleep promptly.
                f_lat = (-v_lat * chassis_mass / (dt * n_wheels as f32).max(1e-4)).clamp(-max_lat, max_lat);
            }

            let mut f_long = if w.driven { driven_share / w.radius.max(0.05) } else { 0.0 };
            if brake > 0.0 || (input.handbrake && w.handbrake) {
                let bf = if input.handbrake && w.handbrake {
                    self.max_brake_force
                } else {
                    self.max_brake_force * brake
                };
                let sign = if v_long >= 0.0 { -1.0 } else { 1.0 };
                let max_stop = (v_long.abs() * chassis_mass) / (dt * n_wheels as f32).max(1e-4);
                f_long += sign * bf.min(max_stop);
            } else if throttle < 0.001 && v_long.abs() < 0.4 {
                let max_stop = (v_long.abs() * chassis_mass) / (dt * n_wheels as f32).max(1e-4);
                f_long -= v_long.signum() * max_stop.min(max_long * 0.25);
            }
            // Combined friction ellipse prevents simultaneous full braking and full cornering grip.
            let nx = if max_long > 1e-4 { f_long / max_long } else { 0.0 };
            let ny = if max_lat > 1e-4 { f_lat / max_lat } else { 0.0 };
            let ell = (nx * nx + ny * ny).sqrt();
            if ell > 1.0 {
                f_long /= ell;
                f_lat /= ell;
            }

            let tire_imp = (w_fwd * f_long + w_right * f_lat) * dt;
            // For a balancing two-wheeler, apply lateral tire impulse near the roll center to avoid instant flip.
            let tire_pt = if self.kind == VehicleKind::Bike {
                let lat_off = w_fwd * (st.contact_point - pos).dot(w_fwd);
                pos + lat_off
            } else {
                // Cars have their weight low down, and a body of the same stuff all through hasn't: it would roll over in
                // every bend.
                let up = rot * Vec3::Y;
                st.contact_point + up * ((pos - st.contact_point).dot(up) * LOW)
            };
            if resting {
                if tire_imp.length_squared() > 1e-8 {
                    world.apply_impulse_at_no_wake(self.chassis, tire_imp, tire_pt);
                }
            } else if tire_imp.length_squared() > 1e-8 || !no_input {
                world.apply_impulse_at(self.chassis, tire_imp, tire_pt);
            }
            st.spin_speed = v_long / w.radius.max(0.05);
            st.spin_angle = (st.spin_angle + st.spin_speed * dt).rem_euclid(aero_math::TAU);
        }
    }

    fn active_ratio(&self) -> f32 {
        if self.gear < 0 {
            self.drivetrain.reverse_ratio
        } else if self.gear == 0 {
            0.0
        } else {
            let idx = (self.gear as usize - 1).min(self.drivetrain.gear_count.saturating_sub(1));
            self.drivetrain.gear_ratios[idx]
        }
    }
}
