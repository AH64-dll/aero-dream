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
    /// The middle of all directions that it may take from its joint, in ragdoll root space. Bodies are not made like
    /// cones around the pose they rest in: a knee bends back and never forward.
    pub middle: Vec3,
    /// How far from the middle, in radians.
    pub cone_limit: f32,
    pub twist_limit: f32,
    /// What bends like a hinge, and around which axis.
    pub hinge: Option<Vec3>,
}

/// Where the joints of somebody are who stands on y = 0 and looks along -Z, with arms 35 degrees out. Pairs are left, right.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Build {
    pub height: f32,
    pub pelvis: Vec3,
    pub torso: Vec3,
    pub neck: Vec3,
    /// Where the head sits on the neck.
    pub head: Vec3,
    pub shoulders: [Vec3; 2],
    pub elbows: [Vec3; 2],
    pub wrists: [Vec3; 2],
    pub hips: [Vec3; 2],
    pub knees: [Vec3; 2],
}

impl Default for Build {
    /// A man of 1.75 m, as `aero_anim::humanoid_skeleton` has him.
    fn default() -> Build {
        let both = |x: f32, y: f32, z: f32| [Vec3::new(-x, y, z), Vec3::new(x, y, z)];
        Build {
            height: 1.75,
            pelvis: Vec3::new(0.0, 0.919, 0.0),
            torso: Vec3::new(0.0, 1.094, 0.0),
            neck: Vec3::new(0.0, 1.465, 0.006),
            head: Vec3::new(0.0, 1.535, 0.006),
            shoulders: both(0.188, 1.403, 0.004),
            elbows: both(0.365_235, 1.149_882, 0.004),
            wrists: both(0.493_152, 0.967_194, -0.043_404),
            hips: both(0.084, 0.899, 0.0),
            knees: both(0.084, 0.481, 0.0),
        }
    }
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
            // Both frames look along the bone. In the first that is the middle of its range, and the second is turned from
            // there to where the bone is now, so that nothing is twisted at rest.
            let dir_w = (pb - anchor_w).normalize_or((root_rot * Vec3::Y).normalize_or(Vec3::Y));
            let middle = (root_rot * b.middle).normalize_or(dir_w);
            let up = b.hinge.map_or(middle.basis().0, |h| {
                let h = root_rot * h;
                (h - middle * h.dot(middle)).normalize_or(middle.basis().0)
            });
            let middle_w = Quat::from_mat3(Mat3 { x: middle, y: up, z: middle.cross(up) }).normalize();
            let q_frame_w = (Quat::from_to(middle, dir_w) * middle_w).normalize();
            let jd = JointDesc {
                a: bodies[pi],
                b: bodies[i],
                anchor_a: ra.conjugate() * (anchor_w - pa),
                anchor_b: rb.conjugate() * (anchor_w - pb),
                frame_a: (ra.conjugate() * middle_w).normalize(),
                frame_b: (rb.conjugate() * q_frame_w).normalize(),
                kind: JointKind::Ball {
                    cone_limit: b.cone_limit,
                    twist_limit: b.twist_limit,
                    side_limit: if b.hinge.is_some() { 0.06 } else { aero_math::PI },
                },
                break_force: 0.0,
                break_torque: 0.0,
            };
            joints.push(world.add_joint(jd)?);
        }
        Ok(Self { bodies, joints, ignore_group })
    }

    /// The 11 large bones of a man of 1.75 m, times `scale`.
    pub fn humanoid_template(scale: f32) -> Vec<RagdollBone> {
        Self::humanoid(&Build::default(), scale)
    }

    /// The 11 large bones of somebody, times `scale`: standing on y = 0, arms 35 degrees out and elbows a little bent.
    /// What is seen goes along with these bodies, so they have to lie inside it.
    pub fn humanoid(build: &Build, scale: f32) -> Vec<RagdollBone> {
        let s = scale.max(0.1);
        let v = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);
        // How thick everything is, against a man of 1.75 m.
        let k = (build.height / 1.75).max(0.1);
        let bx = |x: f32, y: f32, z: f32| Shape::Box { half: v(x, y, z) * s };
        let bone = |name, parent, shape, joint: Vec3, at: Vec3, middle: Vec3, limits: [f32; 2], hinge: Option<Vec3>, density| RagdollBone {
            name,
            parent,
            shape,
            position: at * s,
            rotation: Quat::IDENTITY,
            joint_anchor: joint * s,
            density,
            middle: middle.normalize_or(Vec3::Y),
            cone_limit: limits[0],
            twist_limit: limits[1],
            hinge,
        };
        // A limb from one end to the other. Capsules stand upright.
        let limb = |name, parent, ends: [Vec3; 2], radius: f32, middle, limits, hinge, density| {
            let along = ends[1] - ends[0];
            let half = (along.length() * 0.5 - radius).max(0.01);
            let shape = Shape::Capsule { half_height: half * s, radius: radius * s };
            let mut b = bone(name, Some(parent), shape, ends[0], (ends[0] + ends[1]) * 0.5, middle, limits, hinge, density);
            b.rotation = Quat::from_to(Vec3::Y, -along.normalize_or(-Vec3::Y));
            b
        };
        let (hips, trunk) = (build.pelvis + v(0.0, 0.021, 0.0) * k, build.neck - build.torso);
        let chest = v(build.torso.x, build.torso.y + trunk.y * 0.474_4, build.torso.z - 0.012 * k);
        // Children have large heads for their size.
        let above = (build.height - build.head.y).max(0.05);
        let skull = v(build.head.x, build.head.y + above * 0.465, build.head.z - above * 0.167);
        let mut all = vec![
            bone("pelvis", None, bx(0.14 * k, 0.09 * k, 0.09 * k), hips, hips, Vec3::Y, [0.0; 2], None, 950.0),
            bone("torso", Some(0), bx(0.15 * k, trunk.y.abs() * 0.539, 0.095 * k), build.torso, chest, v(0.0, 1.0, -0.3), [0.6, 0.5], None, 950.0),
            bone("head", Some(1), Shape::Sphere { radius: above * 0.488 * s }, build.neck, skull, v(0.0, 1.0, -0.15), [0.65, 0.8], None, 900.0),
        ];
        for (side, arm) in [(-1.0, 3), (1.0, 5)] {
            let i = (arm > 3) as usize;
            let (shoulder, elbow) = (build.shoulders[i], build.elbows[i]);
            let down = (elbow - shoulder).normalize_or(v(side * 0.573_576, -0.819_152, 0.0));
            // Up to where the fingers begin to bend.
            let end = elbow + (build.wrists[i] - elbow) * 1.667;
            // Forward, out and down. Neither straight up nor far behind the back.
            let middle = v(side * 0.6, -0.6, -0.5);
            all.push(limb(["upper_arm_l", "upper_arm_r"][i], 1, [shoulder, elbow], 0.045 * k, middle, [1.25, 0.8], None, 900.0));
            // An elbow goes from straight to 145 degrees forward: the middle is halfway.
            let axis = v(0.819_152, side * 0.573_576, 0.0);
            let middle = Quat::from_axis_angle(axis, 1.27) * down;
            all.push(limb(["forearm_l", "forearm_r"][i], arm, [elbow, end], 0.04 * k, middle, [1.22, 0.6], Some(axis), 900.0));
        }
        for (side, leg) in [(-1.0, 7), (1.0, 9)] {
            // The knee is a little in front of the line that weight goes along, so that legs give way forward.
            let i = (leg > 7) as usize;
            let (hip, knee) = (build.hips[i], build.knees[i] - v(0.0, 0.0, 0.02) * k);
            let sole = v(knee.x, 0.0, 0.01 * k);
            let middle = v(side * 0.12, -0.80, -0.55);
            all.push(limb(["thigh_l", "thigh_r"][i], 0, [hip, knee], 0.07 * k, middle, [0.95, 0.4], None, 950.0));
            // And a knee from straight to 140 degrees back.
            let middle = Quat::from_axis_angle(-Vec3::X, 1.22) * -Vec3::Y;
            all.push(limb(["shin_l", "shin_r"][i], leg, [knee, sole], 0.055 * k, middle, [1.20, 0.2], Some(Vec3::X), 900.0));
        }
        all
    }
}
