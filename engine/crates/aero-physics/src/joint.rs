//! Joint definitions and snapshot parameter serialization.

use crate::types::{clean_nonneg, clean_quat, clean_vec3, BodyId, PhysicsError};
use aero_math::{Quat, Vec3};

#[allow(unused_imports)]
pub(crate) use crate::joint_solve::solve_joints;

/// Parameters defining a joint between two bodies (or one body and the world for `Mouse`).
#[derive(Clone, Copy, Debug)]
pub enum JointKind {
    Fixed,
    Ball {
        /// Half-angle of swing cone in radians (`>= PI` disables cone limit).
        cone_limit: f32,
        /// Symmetric twist half-limit in radians (`>= PI` disables twist limit).
        twist_limit: f32,
        /// How far the second body may leave the plane that `frame_a`'s Y stands on, in radians (`>= PI`: as it likes).
        /// With a cone around the middle of the range this is an elbow or a knee.
        side_limit: f32,
    },
    Hinge {
        limit_enabled: bool,
        min_angle: f32,
        max_angle: f32,
        motor_enabled: bool,
        motor_speed: f32,
        max_motor_torque: f32,
        spring_hertz: f32,
        spring_damping: f32,
        spring_target: f32,
    },
    Slider {
        limit_enabled: bool,
        min_pos: f32,
        max_pos: f32,
        motor_enabled: bool,
        motor_speed: f32,
        max_motor_force: f32,
        spring_hertz: f32,
        spring_damping: f32,
        spring_target: f32,
    },
    Distance {
        length: f32,
        hertz: f32,
        damping: f32,
    },
    Rope {
        max_length: f32,
    },
    Wheel {
        suspension_min: f32,
        suspension_max: f32,
        spring_hertz: f32,
        spring_damping: f32,
        motor_enabled: bool,
        motor_speed: f32,
        max_motor_torque: f32,
    },
    /// Couples angular velocity of `a` (local X) to `b` (local X) by `ratio`.
    Gear {
        ratio: f32,
    },
    /// Soft grab constraint pulling `anchor_a` on body `a` toward world `target`.
    Mouse {
        target: Vec3,
        hertz: f32,
        damping: f32,
        max_force: f32,
    },
}

/// Creation descriptor for any joint type.
#[derive(Clone, Copy, Debug)]
pub struct JointDesc {
    pub a: BodyId,
    pub b: BodyId,
    pub anchor_a: Vec3,
    pub anchor_b: Vec3,
    pub frame_a: Quat,
    pub frame_b: Quat,
    pub kind: JointKind,
    /// Linear impulse magnitude / dt threshold above which the joint breaks (`0` = unbreakable).
    pub break_force: f32,
    /// Angular impulse magnitude / dt threshold above which the joint breaks (`0` = unbreakable).
    pub break_torque: f32,
}

impl JointDesc {
    pub fn simple(a: BodyId, b: BodyId, anchor_a: Vec3, anchor_b: Vec3, kind: JointKind) -> Self {
        Self {
            a, b, anchor_a, anchor_b,
            frame_a: Quat::IDENTITY,
            frame_b: Quat::IDENTITY,
            kind,
            break_force: 0.0,
            break_torque: 0.0,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct JointSlot {
    pub alive: bool,
    pub gen: u32,
    pub a: BodyId,
    pub b: BodyId,
    pub anchor_a: Vec3,
    pub anchor_b: Vec3,
    pub frame_a: Quat,
    pub frame_b: Quat,
    pub kind: JointKind,
    pub break_force: f32,
    pub break_torque: f32,
    pub broken: bool,
    /// All pushes of this step together.
    pub accum_lin_impulse: Vec3,
    pub accum_ang_impulse: Vec3,
}

impl JointSlot {
    pub fn dead(gen: u32) -> Self {
        Self {
            alive: false,
            gen,
            a: BodyId::INVALID,
            b: BodyId::INVALID,
            anchor_a: Vec3::ZERO,
            anchor_b: Vec3::ZERO,
            frame_a: Quat::IDENTITY,
            frame_b: Quat::IDENTITY,
            kind: JointKind::Fixed,
            break_force: 0.0,
            break_torque: 0.0,
            broken: false,
            accum_lin_impulse: Vec3::ZERO,
            accum_ang_impulse: Vec3::ZERO,
        }
    }

    pub fn from_desc(desc: &JointDesc, gen: u32) -> Self {
        Self {
            alive: true,
            gen,
            a: desc.a,
            b: desc.b,
            anchor_a: clean_vec3(desc.anchor_a),
            anchor_b: clean_vec3(desc.anchor_b),
            frame_a: clean_quat(desc.frame_a),
            frame_b: clean_quat(desc.frame_b),
            kind: desc.kind,
            break_force: clean_nonneg(desc.break_force, 0.0),
            break_torque: clean_nonneg(desc.break_torque, 0.0),
            broken: false,
            accum_lin_impulse: Vec3::ZERO,
            accum_ang_impulse: Vec3::ZERO,
        }
    }

    pub fn kind_tag(&self) -> u8 {
        match self.kind {
            JointKind::Fixed => 1,
            JointKind::Ball { .. } => 2,
            JointKind::Hinge { .. } => 3,
            JointKind::Slider { .. } => 4,
            JointKind::Distance { .. } => 5,
            JointKind::Rope { .. } => 6,
            JointKind::Wheel { .. } => 7,
            JointKind::Gear { .. } => 8,
            JointKind::Mouse { .. } => 9,
        }
    }

    pub fn write_params(&self, wf: &mut Vec<f32>, wb: &mut Vec<bool>) {
        wf.clear();
        wb.clear();
        match self.kind {
            JointKind::Fixed => {}
            JointKind::Ball { cone_limit, twist_limit, side_limit } => {
                wf.push(cone_limit); wf.push(twist_limit); wf.push(side_limit);
            }
            JointKind::Hinge {
                limit_enabled, min_angle, max_angle, motor_enabled, motor_speed,
                max_motor_torque, spring_hertz, spring_damping, spring_target,
            } => {
                wb.push(limit_enabled); wf.push(min_angle); wf.push(max_angle);
                wb.push(motor_enabled); wf.push(motor_speed); wf.push(max_motor_torque);
                wf.push(spring_hertz); wf.push(spring_damping); wf.push(spring_target);
            }
            JointKind::Slider {
                limit_enabled, min_pos, max_pos, motor_enabled, motor_speed,
                max_motor_force, spring_hertz, spring_damping, spring_target,
            } => {
                wb.push(limit_enabled); wf.push(min_pos); wf.push(max_pos);
                wb.push(motor_enabled); wf.push(motor_speed); wf.push(max_motor_force);
                wf.push(spring_hertz); wf.push(spring_damping); wf.push(spring_target);
            }
            JointKind::Distance { length, hertz, damping } => {
                wf.push(length); wf.push(hertz); wf.push(damping);
            }
            JointKind::Rope { max_length } => { wf.push(max_length); }
            JointKind::Wheel {
                suspension_min, suspension_max, spring_hertz, spring_damping,
                motor_enabled, motor_speed, max_motor_torque,
            } => {
                wf.push(suspension_min); wf.push(suspension_max);
                wf.push(spring_hertz); wf.push(spring_damping);
                wb.push(motor_enabled); wf.push(motor_speed); wf.push(max_motor_torque);
            }
            JointKind::Gear { ratio } => { wf.push(ratio); }
            JointKind::Mouse { target, hertz, damping, max_force } => {
                wf.push(target.x); wf.push(target.y); wf.push(target.z);
                wf.push(hertz); wf.push(damping); wf.push(max_force);
            }
        }
    }

    pub fn param_counts(tag: u8) -> Option<(usize, usize)> {
        match tag {
            1 => Some((0, 0)),
            2 => Some((3, 0)),
            3 => Some((7, 2)),
            4 => Some((7, 2)),
            5 => Some((3, 0)),
            6 => Some((1, 0)),
            7 => Some((6, 1)),
            8 => Some((1, 0)),
            9 => Some((6, 0)),
            _ => None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn read_params(
        tag: u8, gen: u32, a: BodyId, b: BodyId,
        anchor_a: Vec3, anchor_b: Vec3, frame_a: Quat, frame_b: Quat,
        break_force: f32, break_torque: f32, broken: bool,
        fs: &[f32], bs: &[bool],
    ) -> Result<Self, PhysicsError> {
        let kind = match tag {
            1 => JointKind::Fixed,
            2 => JointKind::Ball { cone_limit: fs[0], twist_limit: fs[1], side_limit: fs[2] },
            3 => JointKind::Hinge {
                limit_enabled: bs[0], min_angle: fs[0], max_angle: fs[1],
                motor_enabled: bs[1], motor_speed: fs[2], max_motor_torque: fs[3],
                spring_hertz: fs[4], spring_damping: fs[5], spring_target: fs[6],
            },
            4 => JointKind::Slider {
                limit_enabled: bs[0], min_pos: fs[0], max_pos: fs[1],
                motor_enabled: bs[1], motor_speed: fs[2], max_motor_force: fs[3],
                spring_hertz: fs[4], spring_damping: fs[5], spring_target: fs[6],
            },
            5 => JointKind::Distance { length: fs[0], hertz: fs[1], damping: fs[2] },
            6 => JointKind::Rope { max_length: fs[0] },
            7 => JointKind::Wheel {
                suspension_min: fs[0], suspension_max: fs[1],
                spring_hertz: fs[2], spring_damping: fs[3],
                motor_enabled: bs[0], motor_speed: fs[4], max_motor_torque: fs[5],
            },
            8 => JointKind::Gear { ratio: fs[0] },
            9 => JointKind::Mouse {
                target: Vec3::new(fs[0], fs[1], fs[2]),
                hertz: fs[3], damping: fs[4], max_force: fs[5],
            },
            _ => return Err(PhysicsError::new("unknown joint kind in snapshot")),
        };
        Ok(Self {
            alive: true, gen, a, b, anchor_a, anchor_b, frame_a, frame_b, kind,
            break_force, break_torque, broken, accum_lin_impulse: Vec3::ZERO, accum_ang_impulse: Vec3::ZERO,
        })
    }
}
