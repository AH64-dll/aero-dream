//! Core 3D physics world storage, body/shape/joint management, and determinism hashing.

use crate::body::{BodyDesc, BodyStore, FLAG_CCD};
use crate::collide::Manifold;
use crate::color::{GraphColorer, PARALLEL_COLORS};
use crate::island::IslandSolver;
use crate::joint::{JointDesc, JointKind, JointSlot};
use crate::sap::SapBroadphase;
use crate::shape::Shape;
use crate::solver_wide::{ContactConstraint, ManifoldGroup, WideManifold8};
use crate::tree::{DynamicTree, NULL_NODE};
use crate::types::{
    BodyId, BodyKind, ContactEvent, Impact,
    JointId, Material, PhysicsError, ShapeId, WorldSettings,
};
use aero_math::{Aabb, Quat, Vec3};

#[derive(Clone, Debug)]
pub(crate) struct ShapeSlot {
    pub gen: u32,
    pub shape: Option<Shape>,
    /// Minimum local-bounds half-extent used to scale pose-reuse tolerances without walking hulls.
    pub min_half: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CachedContact {
    pub id: u32,
    pub normal_impulse: f32,
    pub t1_impulse: f32,
    pub t2_impulse: f32,
    pub roll_impulse: f32,
}

/// Hot pair cache record kept sorted by `(a, b)`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CachedPair {
    pub a: u32,
    pub b: u32,
    pub was_touching: bool,
    pub count: u8,
    pub color: u8,
    pub points: [CachedContact; 4],
}

/// Cold relative-pose and local-space contact snapshot enabling narrowphase skip.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CachedPairPose {
    pub rel_p: Vec3,
    pub rel_q: Quat,
    pub local_normal: Vec3,
    pub local_a: [Vec3; 4],
    pub local_b: [Vec3; 4],
    pub sep: [f32; 4],
    pub age: u8,
    /// Index into `prev_cons` holding cached effective masses & tangent basis (`u32::MAX` = none).
    pub con_slot: u32,
}

impl Default for CachedPairPose {
    fn default() -> Self {
        Self {
            rel_p: Vec3::ZERO,
            rel_q: Quat::IDENTITY,
            local_normal: Vec3::Y,
            local_a: [Vec3::ZERO; 4],
            local_b: [Vec3::ZERO; 4],
            sep: [0.0; 4],
            age: 0,
            con_slot: u32::MAX,
        }
    }
}

#[inline]
pub(crate) fn is_valid_quat(q: Quat) -> bool {
    q.x.is_finite() && q.y.is_finite() && q.z.is_finite() && q.w.is_finite() && q.dot(q) > 1e-8
}

/// Deterministic 3D rigid-body simulation world.
pub struct World {
    pub settings: WorldSettings,
    pub step_count: u64,
    pub(crate) shapes: Vec<ShapeSlot>,
    pub(crate) shape_free: Vec<u32>,
    pub bodies: BodyStore,
    pub(crate) tree: DynamicTree,
    pub(crate) pair_cache: Vec<CachedPair>,
    pub(crate) pair_poses: Vec<CachedPairPose>,
    pub(crate) joints: Vec<JointSlot>,
    joint_free: Vec<u32>,
    pub(crate) broken_joints: Vec<u32>,
    pub(crate) balls: crate::joint_ball::BallJoints,
    pub(crate) others: crate::joint_solve::OtherJoints,
    pub events: Vec<ContactEvent>,
    /// Strongest impacts from the most recent tick, sorted descending by impulse (at most 64).
    pub impacts: Vec<Impact>,

    // Reusable per-step scratch buffers so settled steps perform zero heap allocations.
    pub(crate) active_bodies: Vec<u32>,
    pub(crate) active_flags: Vec<bool>,
    pub(crate) sap_bounds: Vec<Aabb>,
    /// The generation of the body that a bound was made for, while that body lies still.
    pub(crate) sap_known: Vec<u32>,
    /// Pairs with contacts in many places, and those contacts.
    pub(crate) wide_pairs: Vec<u32>,
    pub(crate) wide_results: Vec<Vec<crate::collide::Manifold>>,
    pub(crate) sap: SapBroadphase,
    pub(crate) candidate_pairs: Vec<(u32, u32)>,
    pub(crate) cand_reuse: Vec<i32>,
    pub(crate) cand_prev: Vec<i32>,
    pub(crate) prev_cache: Vec<CachedPair>,
    pub(crate) prev_poses: Vec<CachedPairPose>,
    pub(crate) pair_outs: Vec<crate::world_pairs::PairOut>,
    pub(crate) constraints: Vec<ContactConstraint>,
    pub(crate) manifold_groups: Vec<ManifoldGroup>,
    pub(crate) group_color_hints: Vec<u8>,
    pub(crate) group_pair_idx: Vec<u32>,
    pub(crate) narrow_results: Vec<Option<Manifold>>,
    pub(crate) narrow_cons: Vec<[ContactConstraint; 4]>,
    pub(crate) prev_cons: Vec<[ContactConstraint; 4]>,
    pub(crate) narrow_con_counts: Vec<u8>,
    pub(crate) colorer: GraphColorer,
    pub(crate) wide_blocks: Vec<WideManifold8>,
    pub(crate) color_block_ranges: [std::ops::Range<usize>; PARALLEL_COLORS],
    pub(crate) color_fast_blocks: [usize; PARALLEL_COLORS],
    pub(crate) fast_groups: Vec<u32>,
    pub(crate) fast_order_tmp: Vec<u32>,
    pub(crate) quiet_order_tmp: Vec<u32>,
    pub(crate) sleep_edges: Vec<(u32, u32)>,
    pub(crate) moved_bounds: Vec<aero_math::Aabb>,
    pub(crate) joint_edges: Vec<(u32, u32)>,
    pub(crate) islands: IslandSolver,
    pub(crate) wake_list: Vec<u32>,
    pub(crate) overlap_scratch: Vec<u32>,
    pub(crate) hit_events_scratch: Vec<ContactEvent>,
    pub(crate) pinned_bodies: Vec<(u32, f32, f32, f32, f32, f32, f32, f32)>,
    pub(crate) body_nonconvex: Vec<u8>,
    pub(crate) still_ticks: Vec<u16>,
    /// `0` = unwelded; otherwise `cluster_root + 1`.
    pub(crate) weld_root: Vec<u32>,
    /// Maps `cluster_root` body index -> index into `weld_clusters` (`u32::MAX` if none).
    pub(crate) weld_slot: Vec<u32>,
    pub(crate) weld_clusters: Vec<crate::weld::WeldCluster>,
    pub(crate) saved_active_bodies: Vec<u32>,
}

impl World {
    pub fn new(settings: WorldSettings) -> Self {
        let empty_ranges: [std::ops::Range<usize>; PARALLEL_COLORS] = [
            0..0, 0..0, 0..0, 0..0, 0..0, 0..0, 0..0, 0..0,
            0..0, 0..0, 0..0, 0..0, 0..0, 0..0, 0..0, 0..0,
            0..0, 0..0, 0..0, 0..0, 0..0, 0..0, 0..0, 0..0,
        ];
        Self {
            settings: settings.sanitize(),
            step_count: 0,
            shapes: Vec::new(),
            shape_free: Vec::new(),
            bodies: BodyStore::default(),
            tree: DynamicTree::new(),
            pair_cache: Vec::new(),
            pair_poses: Vec::new(),
            joints: Vec::new(),
            joint_free: Vec::new(),
            broken_joints: Vec::new(),
            balls: Default::default(),
            others: Default::default(),
            events: Vec::new(),
            impacts: Vec::new(),
            active_bodies: Vec::new(),
            active_flags: Vec::new(),
            sap_bounds: Vec::new(),
            sap_known: Vec::new(),
            wide_pairs: Vec::new(),
            wide_results: Vec::new(),
            sap: SapBroadphase::new(),
            candidate_pairs: Vec::new(),
            cand_reuse: Vec::new(),
            cand_prev: Vec::new(),
            prev_cache: Vec::new(),
            prev_poses: Vec::new(),
            pair_outs: Vec::new(),
            constraints: Vec::new(),
            manifold_groups: Vec::new(),
            group_color_hints: Vec::new(),
            group_pair_idx: Vec::new(),
            narrow_results: Vec::new(),
            narrow_cons: Vec::new(),
            prev_cons: Vec::new(),
            narrow_con_counts: Vec::new(),
            colorer: GraphColorer::new(),
            wide_blocks: Vec::new(),
            color_block_ranges: empty_ranges,
            color_fast_blocks: [0; PARALLEL_COLORS],
            fast_groups: Vec::new(),
            fast_order_tmp: Vec::new(),
            quiet_order_tmp: Vec::new(),
            sleep_edges: Vec::new(),
            moved_bounds: Vec::new(),
            joint_edges: Vec::new(),
            islands: IslandSolver::default(),
            wake_list: Vec::new(),
            overlap_scratch: Vec::new(),
            hit_events_scratch: Vec::new(),
            pinned_bodies: Vec::new(),
            body_nonconvex: Vec::new(),
            still_ticks: Vec::new(),
            weld_root: Vec::new(),
            weld_slot: Vec::new(),
            weld_clusters: Vec::new(),
            saved_active_bodies: Vec::new(),
        }
    }

    pub fn add_shape(&mut self, shape: Shape) -> ShapeId {
        let min_half = shape.local_bounds().half().min_element().max(0.0);
        let idx = if let Some(slot) = self.shape_free.pop() {
            let s = &mut self.shapes[slot as usize];
            s.gen = s.gen.wrapping_add(1);
            s.shape = Some(shape);
            s.min_half = min_half;
            slot
        } else {
            let slot = self.shapes.len() as u32;
            self.shapes.push(ShapeSlot { gen: 1, shape: Some(shape), min_half });
            slot
        };
        ShapeId { index: idx, gen: self.shapes[idx as usize].gen }
    }

    pub fn shape(&self, id: ShapeId) -> Option<&Shape> {
        let s = self.shapes.get(id.index as usize)?;
        if s.gen == id.gen { s.shape.as_ref() } else { None }
    }

    pub fn add_body(&mut self, desc: BodyDesc) -> Result<BodyId, PhysicsError> {
        if !desc.position.is_finite()
            || !is_valid_quat(desc.rotation)
            || !desc.linear_velocity.is_finite()
            || !desc.angular_velocity.is_finite()
            || !desc.density.is_finite()
            || !desc.gravity_scale.is_finite()
            || !desc.linear_damping.is_finite()
            || !desc.angular_damping.is_finite()
        {
            return Err(PhysicsError::new("non-finite value in body descriptor"));
        }
        let shape = self.shape(desc.shape)
            .ok_or_else(|| PhysicsError::new("invalid shape id"))?;
        if desc.kind == BodyKind::Dynamic && !shape.is_convex()
            && !matches!(shape, Shape::Compound(_))
        {
            return Err(PhysicsError::new("dynamic bodies require convex or compound shapes"));
        }
        let (inv_m, inv_i, com) = if desc.kind == BodyKind::Dynamic {
            let mut mp = shape.mass_props(desc.density);
            if desc.mass_override.is_finite() && desc.mass_override > 0.0 && mp.mass > 1e-12 {
                let scale = desc.mass_override / mp.mass;
                mp = crate::mass::MassProps::from_mass_inertia(
                    desc.mass_override,
                    mp.center,
                    mp.inertia * scale,
                );
            } else if desc.mass_override.is_finite() && desc.mass_override > 0.0 {
                mp = crate::mass::MassProps::from_mass_inertia(
                    desc.mass_override, Vec3::ZERO, Vec3::splat(desc.mass_override * 0.1),
                );
            }
            (mp.inv_mass, mp.inv_inertia, mp.center)
        } else {
            (0.0, Vec3::ZERO, Vec3::ZERO)
        };
        let pos = desc.position;
        let rot = desc.rotation.normalize();
        let bounds = shape.world_bounds(pos, rot);
        let nonconvex = u8::from(!shape.is_convex());
        let id = self.bodies.alloc_slot(&desc, inv_m, inv_i, com, NULL_NODE);
        let i = id.index as usize;
        if i >= self.body_nonconvex.len() {
            self.body_nonconvex.resize(i + 1, 0);
        }
        self.body_nonconvex[i] = nonconvex;
        if i >= self.sap_known.len() {
            self.sap_known.resize(i + 1, u32::MAX);
        }
        self.sap_known[i] = u32::MAX;
        if i >= self.sap_bounds.len() {
            self.sap_bounds.resize(i + 1, Aabb::EMPTY);
        }
        self.weld_ensure_len(i + 1);
        self.weld_root[i] = 0;
        self.still_ticks[i] = 0;
        self.sap_bounds[i] = bounds.grow(self.settings.speculative_distance);
        let proxy = self.tree.insert(bounds, id.index);
        self.bodies.proxy[i] = proxy;
        self.bodies.update_world_inertia(i);
        Ok(id)
    }

    /// Adds many bodies at once, reserving buffers once for fast fracture bursts.
    pub fn add_bodies(&mut self, descs: &[BodyDesc]) -> Result<Vec<BodyId>, PhysicsError> {
        let mut out = Vec::with_capacity(descs.len());
        if descs.is_empty() {
            return Ok(out);
        }
        let extra = descs.len();
        self.body_nonconvex.reserve(extra);
        self.sap_known.reserve(extra);
        self.sap_bounds.reserve(extra);
        for desc in descs {
            out.push(self.add_body(*desc)?);
        }
        Ok(out)
    }

    /// Forgets a shape. No body may still use it.
    pub fn remove_shape(&mut self, id: ShapeId) {
        if let Some(slot) = self.shapes.get_mut(id.index as usize) {
            if slot.gen == id.gen && slot.shape.take().is_some() {
                self.shape_free.push(id.index);
            }
        }
    }

    /// Removes many at once, which is far quicker than one by one, and wakes what touched them.
    pub fn remove_bodies(&mut self, ids: &[BodyId]) {
        let mut gone = vec![false; self.bodies.len()];
        let mut any = false;
        for id in ids {
            if !self.bodies.is_valid(*id) {
                continue;
            }
            let i = id.index as usize;
            self.break_weld_of(i);
            let proxy = std::mem::replace(&mut self.bodies.proxy[i], NULL_NODE);
            if proxy != NULL_NODE {
                self.tree.remove(proxy);
            }
            self.bodies.alive[i] = false;
            self.bodies.remove_awake(i);
            self.bodies.static_dirty = true;
            self.bodies.free_list.push(id.index);
            (gone[i], any) = (true, true);
        }
        if !any {
            return;
        }
        let mut keep = 0usize;
        for k in 0..self.pair_cache.len() {
            let pair = self.pair_cache[k];
            match (gone[pair.a as usize], gone[pair.b as usize]) {
                (false, false) => {
                    self.pair_cache[keep] = pair;
                    self.pair_poses[keep] = self.pair_poses[k];
                    keep += 1;
                }
                (true, false) => self.bodies.wake(pair.b as usize),
                (false, true) => self.bodies.wake(pair.a as usize),
                _ => {}
            }
        }
        self.pair_cache.truncate(keep);
        self.pair_poses.truncate(keep);
    }

    pub fn remove_body(&mut self, id: BodyId) -> bool {
        let was_there = self.bodies.is_valid(id);
        self.remove_bodies(&[id]);
        was_there
    }

    pub fn body_count(&self) -> usize {
        self.bodies.alive.iter().filter(|&&a| a).count()
    }

    pub fn is_valid(&self, id: BodyId) -> bool {
        self.bodies.is_valid(id)
    }

    pub fn position(&self, id: BodyId) -> Option<Vec3> {
        self.bodies.is_valid(id).then(|| self.bodies.pos(id.index as usize))
    }

    pub fn rotation(&self, id: BodyId) -> Option<Quat> {
        self.bodies.is_valid(id).then(|| self.bodies.rot(id.index as usize))
    }

    pub fn linear_velocity(&self, id: BodyId) -> Option<Vec3> {
        self.bodies.is_valid(id).then(|| self.bodies.vel(id.index as usize))
    }

    pub fn angular_velocity(&self, id: BodyId) -> Option<Vec3> {
        self.bodies.is_valid(id).then(|| self.bodies.ang_vel(id.index as usize))
    }

    pub fn is_asleep(&self, id: BodyId) -> Option<bool> {
        self.bodies.is_valid(id).then(|| self.bodies.is_asleep(id.index as usize))
    }

    /// Indices of all currently awake dynamic and kinematic bodies.
    pub fn awake_indices(&self) -> &[u32] {
        &self.bodies.awake_list
    }

    pub fn mass(&self, id: BodyId) -> Option<f32> {
        if !self.bodies.is_valid(id) { return None; }
        let im = self.bodies.inv_mass[id.index as usize];
        Some(if im > 0.0 { 1.0 / im } else { 0.0 })
    }

    /// Teleports a body to `(pos, rot)`. Non-finite inputs are refused silently.
    pub fn set_transform(&mut self, id: BodyId, pos: Vec3, rot: Quat) {
        if !self.bodies.is_valid(id) || !pos.is_finite() || !is_valid_quat(rot) {
            return;
        }
        let i = id.index as usize;
        self.break_weld_of(i);
        if let Some(known) = self.sap_known.get_mut(i) {
            *known = u32::MAX;
        }
        self.bodies.static_dirty = true;
        let q = rot.normalize();
        let disp = pos - self.bodies.pos(i);
        self.bodies.px[i] = pos.x; self.bodies.py[i] = pos.y; self.bodies.pz[i] = pos.z;
        self.bodies.qx[i] = q.x; self.bodies.qy[i] = q.y; self.bodies.qz[i] = q.z; self.bodies.qw[i] = q.w;
        self.bodies.wake(i);
        self.bodies.update_world_inertia(i);
        if let Some(shape) = self.shape(self.bodies.shape[i]) {
            let bb = shape.world_bounds(pos, q);
            if i < self.sap_bounds.len() {
                self.sap_bounds[i] = bb.grow(self.settings.speculative_distance);
            }
            self.tree.update(self.bodies.proxy[i], bb, disp);
        }
    }

    /// Sets linear and angular velocities. Non-finite inputs are refused silently.
    pub fn set_velocity(&mut self, id: BodyId, linear: Vec3, angular: Vec3) {
        if !self.bodies.is_valid(id) || !linear.is_finite() || !angular.is_finite() {
            return;
        }
        let i = id.index as usize;
        self.break_weld_of(i);
        self.bodies.vx[i] = linear.x; self.bodies.vy[i] = linear.y; self.bodies.vz[i] = linear.z;
        self.bodies.wx[i] = angular.x; self.bodies.wy[i] = angular.y; self.bodies.wz[i] = angular.z;
        self.bodies.wake(i);
    }

    /// Sets a body's gravity multiplier. Non-finite values are refused silently.
    pub fn set_gravity_scale(&mut self, id: BodyId, scale: f32) {
        if !self.bodies.is_valid(id) || !scale.is_finite() {
            return;
        }
        let i = id.index as usize;
        self.bodies.gravity_scale[i] = scale.clamp(-100.0, 100.0);
        if scale != 0.0 { self.bodies.wake(i); }
    }

    pub fn set_material(&mut self, id: BodyId, mat: Material) {
        if !self.bodies.is_valid(id) { return; }
        let i = id.index as usize;
        if !mat.friction.is_finite() || !mat.restitution.is_finite()
            || !mat.rolling_resistance.is_finite() || !mat.surface_velocity.is_finite()
        {
            return;
        }
        let m = mat.sanitize();
        self.bodies.friction[i] = m.friction;
        self.bodies.restitution[i] = m.restitution;
        self.bodies.rolling_res[i] = m.rolling_resistance;
        self.bodies.svx[i] = m.surface_velocity.x;
        self.bodies.svy[i] = m.surface_velocity.y;
        self.bodies.svz[i] = m.surface_velocity.z;
    }

    pub fn set_ccd(&mut self, id: BodyId, enabled: bool) {
        if !self.bodies.is_valid(id) { return; }
        let i = id.index as usize;
        if enabled { self.bodies.flags[i] |= FLAG_CCD; } else { self.bodies.flags[i] &= !FLAG_CCD; }
    }

    pub fn set_user_data(&mut self, id: BodyId, user: u64) {
        if self.bodies.is_valid(id) { self.bodies.user_data[id.index as usize] = user; }
    }

    pub fn user_data(&self, id: BodyId) -> Option<u64> {
        self.bodies.is_valid(id).then(|| self.bodies.user_data[id.index as usize])
    }

    pub fn apply_force(&mut self, id: BodyId, force: Vec3) {
        if !self.bodies.is_valid(id) || !force.is_finite() { return; }
        let i = id.index as usize;
        self.break_weld_of(i);
        self.bodies.fx[i] += force.x; self.bodies.fy[i] += force.y; self.bodies.fz[i] += force.z;
        if force.length_squared() > 0.0 { self.bodies.wake(i); }
    }

    pub fn apply_torque(&mut self, id: BodyId, torque: Vec3) {
        if !self.bodies.is_valid(id) || !torque.is_finite() { return; }
        let i = id.index as usize;
        self.break_weld_of(i);
        self.bodies.tx[i] += torque.x; self.bodies.ty[i] += torque.y; self.bodies.tz[i] += torque.z;
        if torque.length_squared() > 0.0 { self.bodies.wake(i); }
    }

    pub fn apply_impulse(&mut self, id: BodyId, impulse: Vec3) {
        if !self.bodies.is_valid(id) || !impulse.is_finite() { return; }
        let i = id.index as usize;
        self.break_weld_of(i);
        let im = self.bodies.inv_mass[i];
        if im <= 0.0 { return; }
        self.bodies.vx[i] += impulse.x * im;
        self.bodies.vy[i] += impulse.y * im;
        self.bodies.vz[i] += impulse.z * im;
        self.bodies.wake(i);
    }

    pub fn apply_impulse_at(&mut self, id: BodyId, impulse: Vec3, world_point: Vec3) {
        if !self.bodies.is_valid(id) || !impulse.is_finite() || !world_point.is_finite() { return; }
        let i = id.index as usize;
        self.break_weld_of(i);
        let im = self.bodies.inv_mass[i];
        if im <= 0.0 { return; }
        let r = world_point - self.bodies.pos(i);
        self.bodies.vx[i] += impulse.x * im;
        self.bodies.vy[i] += impulse.y * im;
        self.bodies.vz[i] += impulse.z * im;
        let dw = self.bodies.apply_world_inv_inertia(i, r.cross(impulse));
        self.bodies.wx[i] += dw.x; self.bodies.wy[i] += dw.y; self.bodies.wz[i] += dw.z;
        self.bodies.wake(i);
    }

    /// Applies a pure angular impulse (torque * dt) to a dynamic body.
    pub fn apply_angular_impulse(&mut self, id: BodyId, impulse: Vec3) {
        if !self.bodies.is_valid(id) || !impulse.is_finite() { return; }
        let i = id.index as usize;
        self.break_weld_of(i);
        if self.bodies.inv_mass[i] <= 0.0 { return; }
        let dw = self.bodies.apply_world_inv_inertia(i, impulse);
        self.bodies.wx[i] += dw.x; self.bodies.wy[i] += dw.y; self.bodies.wz[i] += dw.z;
        self.bodies.wake(i);
    }

    /// Applies an impulse at `world_point` without resetting sleep timers (for resting springs).
    pub(crate) fn apply_impulse_at_no_wake(&mut self, id: BodyId, impulse: Vec3, world_point: Vec3) {
        if !self.bodies.is_valid(id) || !impulse.is_finite() || !world_point.is_finite() { return; }
        let i = id.index as usize;
        let im = self.bodies.inv_mass[i];
        if im <= 0.0 { return; }
        let r = world_point - self.bodies.pos(i);
        self.bodies.vx[i] += impulse.x * im;
        self.bodies.vy[i] += impulse.y * im;
        self.bodies.vz[i] += impulse.z * im;
        let dw = self.bodies.apply_world_inv_inertia(i, r.cross(impulse));
        self.bodies.wx[i] += dw.x; self.bodies.wy[i] += dw.y; self.bodies.wz[i] += dw.z;
    }

    pub fn wake_body(&mut self, id: BodyId) {
        if self.bodies.is_valid(id) {
            let i = id.index as usize;
            self.break_weld_of(i);
            self.bodies.wake(i);
        }
    }

    /// Forces a dynamic body into the sleeping state immediately (e.g. spawning settled props).
    pub fn sleep_body(&mut self, id: BodyId) {
        if self.bodies.is_valid(id) && self.bodies.is_dynamic(id.index as usize) {
            let i = id.index as usize;
            self.break_weld_of(i);
            self.bodies.sleep(i);
        }
    }

    pub fn add_joint(&mut self, desc: JointDesc) -> Result<JointId, PhysicsError> {
        if !desc.anchor_a.is_finite() || !desc.anchor_b.is_finite()
            || !is_valid_quat(desc.frame_a) || !is_valid_quat(desc.frame_b)
            || !desc.break_force.is_finite() || !desc.break_torque.is_finite()
        {
            return Err(PhysicsError::new("non-finite value in joint descriptor"));
        }
        if !self.bodies.is_valid(desc.a) {
            return Err(PhysicsError::new("joint body A is invalid"));
        }
        let is_mouse = matches!(desc.kind, JointKind::Mouse { .. });
        if !is_mouse && !self.bodies.is_valid(desc.b) {
            return Err(PhysicsError::new("joint body B is invalid"));
        }
        self.break_weld_of(desc.a.index as usize);
        self.bodies.wake(desc.a.index as usize);
        if !is_mouse {
            self.break_weld_of(desc.b.index as usize);
            self.bodies.wake(desc.b.index as usize);
        }
        let idx = if let Some(slot) = self.joint_free.pop() {
            let gen = self.joints[slot as usize].gen.wrapping_add(1);
            self.joints[slot as usize] = JointSlot::from_desc(&desc, gen);
            slot
        } else {
            let slot = self.joints.len() as u32;
            self.joints.push(JointSlot::from_desc(&desc, 1));
            slot
        };
        Ok(JointId { index: idx, gen: self.joints[idx as usize].gen })
    }

    pub fn remove_joint(&mut self, id: JointId) -> bool {
        let Some(j) = self.joints.get_mut(id.index as usize) else { return false };
        if !j.alive || j.gen != id.gen { return false; }
        let (a, b) = (j.a, j.b);
        j.alive = false;
        self.joint_free.push(id.index);
        self.wake_body(a);
        self.wake_body(b);
        true
    }

    pub fn is_joint_broken(&self, id: JointId) -> Option<bool> {
        let j = self.joints.get(id.index as usize)?;
        (j.alive && j.gen == id.gen).then_some(j.broken)
    }

    /// Indices of joints that snapped during the most recent `step`.
    pub fn broken_joints(&self) -> Vec<JointId> {
        self.broken_joints.iter()
            .filter_map(|&idx| {
                let j = self.joints.get(idx as usize)?;
                Some(JointId { index: idx, gen: j.gen })
            })
            .collect()
    }

}
