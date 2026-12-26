//! Ragdoll builder turning a bone list into linked dynamic bodies with cone/twist limits.

use crate::body::BodyDesc;
use crate::joint::{JointDesc, JointKind};
use crate::shape::Shape;
use crate::types::{BodyId, JointId, PhysicsError};
use crate::world::World;
use aero_math::{Mat3, Quat, Vec3};

/// One bone specification in a ragdoll skeleton.
#[derive(Clone, Debug)]
pub struct RagdollBone {
    pub name: &'static str,
    pub parent: Option<usize>,
    pub shape: Shape,
    /// Bone center position in ragdoll root space.
    pub position: Vec3,
    pub rotation: Quat,
    /// Joint anchor point in ragdoll root space connecting this bone to its parent.
    pub joint_anchor: Vec3,
    pub density: f32,
    pub cone_limit: f32,
    pub twist_limit: f32,
}

/// Spawned ragdoll handles for cleanup, pose sync, and wake/sleep control.
#[derive(Clone, Debug)]
pub struct Ragdoll {
    pub bodies: Vec<BodyId>,
    pub joints: Vec<JointId>,
    pub ignore_group: u32,
}

impl Ragdoll {
    /// Spawns a ragdoll into `world` at `root_pos` / `root_rot` using a shared self-ignore group.
    pub fn build(
        world: &mut World,
        bones: &[RagdollBone],
        root_pos: Vec3,
        root_rot: Quat,
        ignore_group: u32,
    ) -> Result<Self, PhysicsError> {
        if bones.is_empty() {
            return Err(PhysicsError::new("ragdoll needs at least one bone"));
        }
        let mut bodies = Vec::with_capacity(bones.len());
        for b in bones {
            let sid = world.add_shape(b.shape.clone());
            let mut bd = BodyDesc::dynamic(sid, root_pos + root_rot * b.position);
            bd.rotation = (root_rot * b.rotation).normalize();
            bd.density = b.density;
            bd.ignore_group = ignore_group;
            bd.linear_damping = 0.75;
            bd.angular_damping = 2.9;
            bd.material.rolling_resistance = 0.22;
            let bid = world.add_body(bd)?;
            // Stabilize thin capsule limbs (like Jolt/PhysX) by bounding principal inertia anisotropy
            // to 4:1 so torso-to-forearm joints cannot pump residual impulses into rapid axial spin.
            let bi = bid.index as usize;
            let min_inv = world.bodies.inv_ix[bi]
                .min(world.bodies.inv_iy[bi])
                .min(world.bodies.inv_iz[bi]);
            if min_inv > 0.0 {
                let cap_inv = min_inv * 4.0;
                world.bodies.inv_ix[bi] = world.bodies.inv_ix[bi].min(cap_inv);
                world.bodies.inv_iy[bi] = world.bodies.inv_iy[bi].min(cap_inv);
                world.bodies.inv_iz[bi] = world.bodies.inv_iz[bi].min(cap_inv);
                world.bodies.update_world_inertia(bi);
            }
            bodies.push(bid);
        }
        let mut joints = Vec::new();
        for (i, b) in bones.iter().enumerate() {
            let Some(pi) = b.parent else { continue };
            if pi >= bodies.len() || pi == i {
                return Err(PhysicsError::new("ragdoll parent index invalid"));
            }
            let anchor_w = root_pos + root_rot * b.joint_anchor;
            let pa = world.position(bodies[pi]).unwrap_or(Vec3::ZERO);
            let ra = world.rotation(bodies[pi]).unwrap_or(Quat::IDENTITY);
            let pb = world.position(bodies[i]).unwrap_or(Vec3::ZERO);
            let rb = world.rotation(bodies[i]).unwrap_or(Quat::IDENTITY);
            // Align both joint frames along the bone direction so rest pose has zero cone error.
            let dir_w = (pb - anchor_w).normalize_or((root_rot * Vec3::Y).normalize_or(Vec3::Y));
            let (u, v) = dir_w.basis();
            let q_frame_w = Quat::from_mat3(Mat3 { x: dir_w, y: u, z: v }).normalize();
            let jd = JointDesc {
                a: bodies[pi],
                b: bodies[i],
                anchor_a: ra.conjugate() * (anchor_w - pa),
                anchor_b: rb.conjugate() * (anchor_w - pb),
                frame_a: (ra.conjugate() * q_frame_w).normalize(),
                frame_b: (rb.conjugate() * q_frame_w).normalize(),
                kind: JointKind::Ball { cone_limit: b.cone_limit, twist_limit: b.twist_limit },
                break_force: 0.0,
                break_torque: 0.0,
            };
            joints.push(world.add_joint(jd)?);
        }
        Ok(Self { bodies, joints, ignore_group })
    }

    /// Standard 11-bone humanoid ragdoll template scaled by `scale`.
    pub fn humanoid_template(scale: f32) -> Vec<RagdollBone> {
        let s = scale.max(0.1);
        let cap = |hh: f32, r: f32| Shape::Capsule { half_height: hh * s, radius: r * s };
        let bx = |x: f32, y: f32, z: f32| Shape::Box { half: Vec3::new(x * s, y * s, z * s) };
        vec![
            RagdollBone {
                name: "pelvis", parent: None, shape: bx(0.16, 0.10, 0.10),
                position: Vec3::new(0.0, 1.0 * s, 0.0), rotation: Quat::IDENTITY,
                joint_anchor: Vec3::new(0.0, 1.0 * s, 0.0), density: 950.0,
                cone_limit: 0.0, twist_limit: 0.0,
            },
            RagdollBone {
                name: "torso", parent: Some(0), shape: bx(0.18, 0.22, 0.11),
                position: Vec3::new(0.015 * s, 1.35 * s, -0.025 * s), rotation: Quat::IDENTITY,
                joint_anchor: Vec3::new(0.0, 1.12 * s, 0.0), density: 950.0,
                cone_limit: 0.5, twist_limit: 0.4,
            },
            RagdollBone {
                name: "head", parent: Some(1), shape: Shape::Sphere { radius: 0.12 * s },
                position: Vec3::new(0.02 * s, 1.71 * s, -0.045 * s), rotation: Quat::IDENTITY,
                joint_anchor: Vec3::new(0.0, 1.58 * s, 0.0), density: 900.0,
                cone_limit: 0.6, twist_limit: 0.5,
            },
            RagdollBone {
                name: "upper_arm_l", parent: Some(1), shape: cap(0.13, 0.05),
                position: Vec3::new(-0.34 * s, 1.44 * s, -0.03 * s),
                rotation: Quat::from_axis_angle(Vec3::Z, aero_math::PI * 0.5),
                joint_anchor: Vec3::new(-0.2 * s, 1.48 * s, 0.0), density: 850.0,
                cone_limit: 1.2, twist_limit: 0.8,
            },
            RagdollBone {
                name: "forearm_l", parent: Some(3), shape: cap(0.12, 0.045),
                position: Vec3::new(-0.62 * s, 1.40 * s, -0.05 * s),
                rotation: Quat::from_axis_angle(Vec3::Z, aero_math::PI * 0.5),
                joint_anchor: Vec3::new(-0.48 * s, 1.45 * s, -0.02 * s), density: 800.0,
                cone_limit: 1.1, twist_limit: 0.2,
            },
            RagdollBone {
                name: "upper_arm_r", parent: Some(1), shape: cap(0.13, 0.05),
                position: Vec3::new(0.34 * s, 1.43 * s, 0.02 * s),
                rotation: Quat::from_axis_angle(Vec3::Z, aero_math::PI * 0.5),
                joint_anchor: Vec3::new(0.2 * s, 1.48 * s, 0.0), density: 850.0,
                cone_limit: 1.2, twist_limit: 0.8,
            },
            RagdollBone {
                name: "forearm_r", parent: Some(5), shape: cap(0.12, 0.045),
                position: Vec3::new(0.62 * s, 1.39 * s, 0.04 * s),
                rotation: Quat::from_axis_angle(Vec3::Z, aero_math::PI * 0.5),
                joint_anchor: Vec3::new(0.48 * s, 1.44 * s, 0.02 * s), density: 800.0,
                cone_limit: 1.1, twist_limit: 0.2,
            },
            RagdollBone {
                name: "thigh_l", parent: Some(0), shape: cap(0.18, 0.07),
                position: Vec3::new(-0.1 * s, 0.68 * s, -0.03 * s), rotation: Quat::IDENTITY,
                joint_anchor: Vec3::new(-0.1 * s, 0.9 * s, 0.0), density: 950.0,
                cone_limit: 0.9, twist_limit: 0.4,
            },
            RagdollBone {
                name: "shin_l", parent: Some(7), shape: cap(0.18, 0.06),
                position: Vec3::new(-0.1 * s, 0.26 * s, 0.04 * s), rotation: Quat::IDENTITY,
                joint_anchor: Vec3::new(-0.1 * s, 0.47 * s, -0.02 * s), density: 900.0,
                cone_limit: 1.1, twist_limit: 0.15,
            },
            RagdollBone {
                name: "thigh_r", parent: Some(0), shape: cap(0.18, 0.07),
                position: Vec3::new(0.1 * s, 0.68 * s, -0.02 * s), rotation: Quat::IDENTITY,
                joint_anchor: Vec3::new(0.1 * s, 0.9 * s, 0.0), density: 950.0,
                cone_limit: 0.9, twist_limit: 0.4,
            },
            RagdollBone {
                name: "shin_r", parent: Some(9), shape: cap(0.18, 0.06),
                position: Vec3::new(0.1 * s, 0.26 * s, 0.045 * s), rotation: Quat::IDENTITY,
                joint_anchor: Vec3::new(0.1 * s, 0.47 * s, -0.015 * s), density: 900.0,
                cone_limit: 1.1, twist_limit: 0.15,
            },
        ]
    }
}
