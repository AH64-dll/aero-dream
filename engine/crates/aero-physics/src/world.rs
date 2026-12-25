//! Core 3D physics world orchestrating broadphase, narrowphase, solver, sleeping, and CCD.

use crate::body::{BodyDesc, BodyStore, FLAG_ASLEEP, FLAG_CCD, FLAG_SENSOR};
use crate::collide::{collide_shapes, Manifold};
use crate::color::{GraphColorer, OVERFLOW_COLOR, PARALLEL_COLORS};
use crate::gjk::gjk_cast;
use crate::island::IslandSolver;
use crate::joint::{solve_joints, JointDesc, JointSlot};
use crate::queries::shape_cast_against;
use crate::shape::Shape;
use crate::snapshot::{load_world, save_world};
use crate::solver_wide::{
    pack_color, solve_color_wide, solve_scalar, unpack_color, BodyVelView, ContactConstraint,
    ManifoldGroup, SoftParams, WideManifold8,
};
use crate::tree::{DynamicTree, NULL_NODE};
use crate::types::{
    clean_f32, clean_quat, clean_vec3, fmax, fmin, hash_f32, hash_quat, hash_u32, hash_u64,
    hash_vec3, BodyId, BodyKind, ContactEvent, ContactEventKind, JointId, Material, PhysicsError,
    ShapeId, WorldSettings,
};
use aero_jobs::Pool;
use aero_math::{Quat, Vec3};

#[derive(Clone, Debug)]
pub(crate) struct ShapeSlot {
    pub gen: u32,
    pub shape: Option<Shape>,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CachedContact {
    pub id: u32,
    pub normal_impulse: f32,
    pub t1_impulse: f32,
    pub t2_impulse: f32,
    pub roll_impulse: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct CachedPair {
    pub a: u32,
    pub b: u32,
    pub was_touching: bool,
    pub count: u8,
    pub points: [CachedContact; 4],
}

/// Deterministic 3D rigid-body simulation world.
pub struct World {
    pub settings: WorldSettings,
    pub step_count: u64,
    pub(crate) shapes: Vec<ShapeSlot>,
    shape_free: Vec<u32>,
    pub(crate) bodies: BodyStore,
    pub(crate) tree: DynamicTree,
    pub(crate) pair_cache: Vec<CachedPair>,
    pub(crate) joints: Vec<JointSlot>,
    joint_free: Vec<u32>,
    pub(crate) broken_joints: Vec<u32>,
    pub events: Vec<ContactEvent>,

    // Reusable per-step scratch buffers so settled steps perform zero heap allocations.
    active_bodies: Vec<u32>,
    candidate_pairs: Vec<(u32, u32)>,
    prev_cache: Vec<CachedPair>,
    manifolds_scratch: Vec<Manifold>,
    constraints: Vec<ContactConstraint>,
    manifold_groups: Vec<ManifoldGroup>,
    narrow_results: Vec<Option<Manifold>>,
    colorer: GraphColorer,
    wide_blocks: Vec<WideManifold8>,
    color_block_ranges: [std::ops::Range<usize>; PARALLEL_COLORS],
    sleep_edges: Vec<(u32, u32)>,
    islands: IslandSolver,
    wake_list: Vec<u32>,
    overlap_scratch: Vec<u32>,
    per_body_overlaps: Vec<Vec<u32>>,
    hit_events_scratch: Vec<ContactEvent>,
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
            joints: Vec::new(),
            joint_free: Vec::new(),
            broken_joints: Vec::new(),
            events: Vec::new(),
            active_bodies: Vec::new(),
            candidate_pairs: Vec::new(),
            prev_cache: Vec::new(),
            manifolds_scratch: Vec::new(),
            constraints: Vec::new(),
            manifold_groups: Vec::new(),
            narrow_results: Vec::new(),
            colorer: GraphColorer::new(),
            wide_blocks: Vec::new(),
            color_block_ranges: empty_ranges,
            sleep_edges: Vec::new(),
            islands: IslandSolver::default(),
            wake_list: Vec::new(),
            overlap_scratch: Vec::new(),
            per_body_overlaps: Vec::new(),
            hit_events_scratch: Vec::new(),
        }
    }

    pub fn add_shape(&mut self, shape: Shape) -> ShapeId {
        let idx = if let Some(slot) = self.shape_free.pop() {
            let s = &mut self.shapes[slot as usize];
            s.gen = s.gen.wrapping_add(1);
            s.shape = Some(shape);
            slot
        } else {
            let slot = self.shapes.len() as u32;
            self.shapes.push(ShapeSlot { gen: 1, shape: Some(shape) });
            slot
        };
        ShapeId { index: idx, gen: self.shapes[idx as usize].gen }
    }

    pub fn shape(&self, id: ShapeId) -> Option<&Shape> {
        let s = self.shapes.get(id.index as usize)?;
        if s.gen == id.gen { s.shape.as_ref() } else { None }
    }

    pub fn add_body(&mut self, desc: BodyDesc) -> Result<BodyId, PhysicsError> {
        let shape = self.shape(desc.shape)
            .ok_or_else(|| PhysicsError::new("invalid shape id"))?
            .clone();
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
        let pos = clean_vec3(desc.position);
        let rot = clean_quat(desc.rotation);
        let bounds = shape.world_bounds(pos, rot);
        let id = self.bodies.alloc_slot(&desc, inv_m, inv_i, com, NULL_NODE);
        let proxy = self.tree.insert(bounds, id.index);
        self.bodies.proxy[id.index as usize] = proxy;
        self.bodies.update_world_inertia(id.index as usize);
        Ok(id)
    }

    pub fn remove_body(&mut self, id: BodyId) -> bool {
        if !self.bodies.is_valid(id) {
            return false;
        }
        let i = id.index as usize;
        let p = self.bodies.proxy[i];
        if p != NULL_NODE {
            self.tree.remove(p);
            self.bodies.proxy[i] = NULL_NODE;
        }
        // Wake touching dynamic bodies so nothing stays floating asleep.
        for pair in &self.pair_cache {
            if pair.a == id.index && (pair.b as usize) < self.bodies.len() {
                self.bodies.wake(pair.b as usize);
            } else if pair.b == id.index && (pair.a as usize) < self.bodies.len() {
                self.bodies.wake(pair.a as usize);
            }
        }
        self.bodies.alive[i] = false;
        self.bodies.free_list.push(id.index);
        self.pair_cache.retain(|p| p.a != id.index && p.b != id.index);
        true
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

    pub fn mass(&self, id: BodyId) -> Option<f32> {
        if !self.bodies.is_valid(id) { return None; }
        let im = self.bodies.inv_mass[id.index as usize];
        Some(if im > 0.0 { 1.0 / im } else { 0.0 })
    }

    pub fn set_transform(&mut self, id: BodyId, pos: Vec3, rot: Quat) {
        if !self.bodies.is_valid(id) { return; }
        let i = id.index as usize;
        let (p, q) = (clean_vec3(pos), clean_quat(rot));
        let disp = p - self.bodies.pos(i);
        self.bodies.px[i] = p.x; self.bodies.py[i] = p.y; self.bodies.pz[i] = p.z;
        self.bodies.qx[i] = q.x; self.bodies.qy[i] = q.y; self.bodies.qz[i] = q.z; self.bodies.qw[i] = q.w;
        self.bodies.wake(i);
        self.bodies.update_world_inertia(i);
        if let Some(shape) = self.shape(self.bodies.shape[i]) {
            let bb = shape.world_bounds(p, q);
            self.tree.update(self.bodies.proxy[i], bb, disp);
        }
    }

    pub fn set_velocity(&mut self, id: BodyId, linear: Vec3, angular: Vec3) {
        if !self.bodies.is_valid(id) { return; }
        let i = id.index as usize;
        let (v, w) = (clean_vec3(linear), clean_vec3(angular));
        self.bodies.vx[i] = v.x; self.bodies.vy[i] = v.y; self.bodies.vz[i] = v.z;
        self.bodies.wx[i] = w.x; self.bodies.wy[i] = w.y; self.bodies.wz[i] = w.z;
        self.bodies.wake(i);
    }

    pub fn set_material(&mut self, id: BodyId, mat: Material) {
        if !self.bodies.is_valid(id) { return; }
        let i = id.index as usize;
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
        if !self.bodies.is_valid(id) { return; }
        let i = id.index as usize;
        let f = clean_vec3(force);
        self.bodies.fx[i] += f.x; self.bodies.fy[i] += f.y; self.bodies.fz[i] += f.z;
        if f.length_squared() > 0.0 { self.bodies.wake(i); }
    }

    pub fn apply_torque(&mut self, id: BodyId, torque: Vec3) {
        if !self.bodies.is_valid(id) { return; }
        let i = id.index as usize;
        let t = clean_vec3(torque);
        self.bodies.tx[i] += t.x; self.bodies.ty[i] += t.y; self.bodies.tz[i] += t.z;
        if t.length_squared() > 0.0 { self.bodies.wake(i); }
    }

    pub fn apply_impulse(&mut self, id: BodyId, impulse: Vec3) {
        if !self.bodies.is_valid(id) { return; }
        let i = id.index as usize;
        let im = self.bodies.inv_mass[i];
        if im <= 0.0 { return; }
        let imp = clean_vec3(impulse);
        self.bodies.vx[i] += imp.x * im;
        self.bodies.vy[i] += imp.y * im;
        self.bodies.vz[i] += imp.z * im;
        self.bodies.wake(i);
    }

    pub fn apply_impulse_at(&mut self, id: BodyId, impulse: Vec3, world_point: Vec3) {
        if !self.bodies.is_valid(id) { return; }
        let i = id.index as usize;
        let im = self.bodies.inv_mass[i];
        if im <= 0.0 { return; }
        let imp = clean_vec3(impulse);
        let r = clean_vec3(world_point) - self.bodies.pos(i);
        self.bodies.vx[i] += imp.x * im;
        self.bodies.vy[i] += imp.y * im;
        self.bodies.vz[i] += imp.z * im;
        let dw = self.bodies.apply_world_inv_inertia(i, r.cross(imp));
        self.bodies.wx[i] += dw.x; self.bodies.wy[i] += dw.y; self.bodies.wz[i] += dw.z;
        self.bodies.wake(i);
    }

    pub fn wake_body(&mut self, id: BodyId) {
        if self.bodies.is_valid(id) { self.bodies.wake(id.index as usize); }
    }

    /// Forces a dynamic body into the sleeping state immediately (e.g. spawning settled props).
    pub fn sleep_body(&mut self, id: BodyId) {
        if self.bodies.is_valid(id) && self.bodies.is_dynamic(id.index as usize) {
            self.bodies.sleep(id.index as usize);
        }
    }

    pub fn add_joint(&mut self, desc: JointDesc) -> Result<JointId, PhysicsError> {
        if !self.bodies.is_valid(desc.a) {
            return Err(PhysicsError::new("joint body A is invalid"));
        }
        let is_mouse = matches!(desc.kind, crate::joint::JointKind::Mouse { .. });
        if !is_mouse && !self.bodies.is_valid(desc.b) {
            return Err(PhysicsError::new("joint body B is invalid"));
        }
        self.bodies.wake(desc.a.index as usize);
        if !is_mouse { self.bodies.wake(desc.b.index as usize); }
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

    pub fn snapshot(&self) -> Vec<u8> {
        save_world(self)
    }

    pub fn restore(&mut self, bytes: &[u8]) -> Result<(), PhysicsError> {
        load_world(self, bytes)
    }

    pub(crate) fn rebuild_tree(&mut self) {
        self.tree.clear();
        let n = self.bodies.len();
        for i in 0..n {
            if !self.bodies.alive[i] { continue; }
            if let Some(shape) = self.shape(self.bodies.shape[i]) {
                let bb = shape.world_bounds(self.bodies.pos(i), self.bodies.rot(i));
                let proxy = self.tree.insert(bb, i as u32);
                self.bodies.proxy[i] = proxy;
            }
            self.bodies.update_world_inertia(i);
        }
    }

    /// Exact deterministic 64-bit hash covering all simulation state for replay checks.
    pub fn hash(&self) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        hash_u64(&mut h, self.step_count);
        let b = &self.bodies;
        hash_u32(&mut h, b.len() as u32);
        for i in 0..b.len() {
            hash_u32(&mut h, if b.alive[i] { 1 } else { 0 });
            if !b.alive[i] { continue; }
            hash_u32(&mut h, b.gen[i]);
            hash_u32(&mut h, b.kind[i] as u32);
            hash_u32(&mut h, b.flags[i] as u32);
            hash_vec3(&mut h, b.pos(i));
            hash_quat(&mut h, b.rot(i));
            hash_vec3(&mut h, b.vel(i));
            hash_vec3(&mut h, b.ang_vel(i));
            hash_f32(&mut h, b.sleep_timer[i]);
        }
        hash_u32(&mut h, self.pair_cache.len() as u32);
        for p in &self.pair_cache {
            hash_u32(&mut h, p.a);
            hash_u32(&mut h, p.b);
            hash_u32(&mut h, p.count as u32);
            for c in &p.points[..p.count as usize] {
                hash_u32(&mut h, c.id);
                hash_f32(&mut h, c.normal_impulse);
                hash_f32(&mut h, c.t1_impulse);
                hash_f32(&mut h, c.t2_impulse);
            }
        }
        hash_u32(&mut h, self.joints.len() as u32);
        for j in &self.joints {
            hash_u32(&mut h, if j.alive { 1 } else { 0 });
            hash_u32(&mut h, if j.broken { 1 } else { 0 });
        }
        h
    }

    /// Advances the simulation by `dt` seconds using `pool`. Bit-identical for any thread count.
    pub fn step(&mut self, pool: &Pool, dt: f32) {
        let dt = clean_f32(dt, 0.0).clamp(0.0, 0.25);
        if dt <= 0.0 {
            return;
        }
        self.step_count = self.step_count.wrapping_add(1);
        self.events.clear();
        self.hit_events_scratch.clear();
        self.broken_joints.clear();

        let n = self.bodies.len();
        self.active_bodies.clear();
        for i in 0..n {
            if !self.bodies.alive[i] { continue; }
            let awake_dyn = self.bodies.is_dynamic(i) && !self.bodies.is_asleep(i);
            let is_kin = self.bodies.kind[i] == BodyKind::Kinematic as u8;
            if awake_dyn || is_kin {
                self.bodies.dpx[i] = 0.0; self.bodies.dpy[i] = 0.0; self.bodies.dpz[i] = 0.0;
                self.bodies.dqx[i] = 0.0; self.bodies.dqy[i] = 0.0; self.bodies.dqz[i] = 0.0;
                if awake_dyn { self.bodies.update_world_inertia(i); }
                self.active_bodies.push(i as u32);
            }
        }
        // Fast path when every body is asleep or static (e.g. 1,000 sleeping ragdolls).
        let has_mouse = self.joints.iter().any(|j| {
            j.alive && !j.broken && matches!(j.kind, crate::joint::JointKind::Mouse { .. })
        });
        if self.active_bodies.is_empty() && !has_mouse {
            return;
        }

        // Broadphase: expand tree proxies for active bodies with predicted motion.
        let spec = self.settings.speculative_distance;
        for &bi in &self.active_bodies {
            let i = bi as usize;
            let si = self.bodies.shape[i];
            if let Some(shape) = self.shapes.get(si.index as usize).and_then(|s| s.shape.as_ref()) {
                let tight = shape.world_bounds(self.bodies.pos(i), self.bodies.rot(i)).grow(spec);
                let disp = self.bodies.vel(i) * dt;
                self.tree.update(self.bodies.proxy[i], tight, disp);
            }
        }
        self.tree.rebuild_incremental(4);

        // Parallel overlap gathering writing each active body into its own Vec slot.
        if self.per_body_overlaps.len() < self.active_bodies.len() {
            self.per_body_overlaps.resize_with(self.active_bodies.len(), Vec::new);
        }
        let active_len = self.active_bodies.len();
        let active_ref = &self.active_bodies;
        let tree_ref = &self.tree;
        let bodies_ref = &self.bodies;
        pool.slices(&mut self.per_body_overlaps[..active_len], 32, |start, chunk| {
            for (k, out) in chunk.iter_mut().enumerate() {
                out.clear();
                let bi = active_ref[start + k];
                let i = bi as usize;
                let fat = tree_ref.fat_bounds(bodies_ref.proxy[i]);
                tree_ref.collect_overlaps(&fat, bi, out);
            }
        });

        // Canonicalize & deduplicate candidate pairs in index order.
        self.candidate_pairs.clear();
        for (k, list) in self.per_body_overlaps[..active_len].iter().enumerate() {
            let bi = active_ref[k];
            for &bj in list {
                let (a, b) = if bi < bj { (bi, bj) } else { (bj, bi) };
                if !self.pair_allowed(a as usize, b as usize) {
                    continue;
                }
                self.candidate_pairs.push((a, b));
            }
        }
        self.candidate_pairs.sort_unstable();
        self.candidate_pairs.dedup();

        // Keep asleep-asleep pairs that already exist so sleeping stacks stay persistent.
        std::mem::swap(&mut self.prev_cache, &mut self.pair_cache);
        self.pair_cache.clear();
        self.constraints.clear();
        self.wake_list.clear();
        self.sleep_edges.clear();

        // Parallel narrowphase for convex-convex pairs; complex shapes run sequentially below.
        let pair_len = self.candidate_pairs.len();
        self.narrow_results.clear();
        self.narrow_results.resize(pair_len, None);
        let pairs_ref = &self.candidate_pairs;
        let shapes_ref = &self.shapes;
        let bodies_np = &self.bodies;
        pool.slices(&mut self.narrow_results[..pair_len], 64, |start, chunk| {
            let mut local_ms = Vec::with_capacity(2);
            for (k, slot) in chunk.iter_mut().enumerate() {
                let (a, b) = pairs_ref[start + k];
                let (Some(sa), Some(sb)) = (
                    shapes_ref[bodies_np.shape[a as usize].index as usize].shape.as_ref(),
                    shapes_ref[bodies_np.shape[b as usize].index as usize].shape.as_ref(),
                ) else { continue };
                if sa.is_convex() && sb.is_convex() {
                    local_ms.clear();
                    collide_shapes(
                        sa, bodies_np.pos(a as usize), bodies_np.rot(a as usize),
                        sb, bodies_np.pos(b as usize), bodies_np.rot(b as usize),
                        spec, &mut local_ms,
                    );
                    *slot = local_ms.first().copied();
                }
            }
        });

        // Build manifolds in canonical pair order (warm start from `prev_cache`).
        self.manifold_groups.clear();
        let mut prev_i = 0usize;
        for (pi_cand, &(a, b)) in self.candidate_pairs.iter().enumerate() {
            while prev_i < self.prev_cache.len()
                && (self.prev_cache[prev_i].a, self.prev_cache[prev_i].b) < (a, b)
            {
                let old = &self.prev_cache[prev_i];
                if old.was_touching {
                    let ida = BodyId { index: old.a, gen: self.bodies.gen[old.a as usize] };
                    let idb = BodyId { index: old.b, gen: self.bodies.gen[old.b as usize] };
                    let sens = self.bodies.is_sensor(old.a as usize)
                        || self.bodies.is_sensor(old.b as usize);
                    self.events.push(ContactEvent {
                        kind: ContactEventKind::End,
                        a: ida, b: idb, is_sensor: sens,
                        point: Vec3::ZERO, normal: Vec3::Y, speed: 0.0,
                    });
                }
                prev_i += 1;
            }
            let cached = if prev_i < self.prev_cache.len()
                && self.prev_cache[prev_i].a == a && self.prev_cache[prev_i].b == b
            {
                let c = self.prev_cache[prev_i].clone();
                prev_i += 1;
                Some(c)
            } else {
                None
            };
            let is_sensor = self.bodies.is_sensor(a as usize) || self.bodies.is_sensor(b as usize);
            let was_touching = cached.as_ref().map(|c| c.was_touching).unwrap_or(false);
            let sa = &self.shapes[self.bodies.shape[a as usize].index as usize];
            let sb = &self.shapes[self.bodies.shape[b as usize].index as usize];
            let (Some(shape_a), Some(shape_b)) = (sa.shape.as_ref(), sb.shape.as_ref()) else { continue };
            self.manifolds_scratch.clear();
            if shape_a.is_convex() && shape_b.is_convex() {
                if let Some(m) = self.narrow_results[pi_cand] {
                    self.manifolds_scratch.push(m);
                }
            } else {
                collide_shapes(
                    shape_a, self.bodies.pos(a as usize), self.bodies.rot(a as usize),
                    shape_b, self.bodies.pos(b as usize), self.bodies.rot(b as usize),
                    spec, &mut self.manifolds_scratch,
                );
            }
            let mut new_entry = CachedPair {
                a, b, was_touching: false, count: 0, points: [CachedContact::default(); 4],
            };
            let mut touching = false;
            let mut hit_point = Vec3::ZERO;
            let mut hit_normal = Vec3::Y;
            let mut max_close = 0.0f32;
            let mut pt_slot = 0u8;
            let pair_idx = self.pair_cache.len() as u32;
            for m in &self.manifolds_scratch {
                let grp_first = self.constraints.len() as u32;
                let mut grp_count = 0u8;
                for cp in &m.points[..m.count] {
                    if cp.separation <= 0.002 {
                        touching = true;
                    }
                    if is_sensor {
                        continue;
                    }
                    let warm = cached.as_ref().and_then(|old| {
                        old.points[..old.count as usize].iter().find(|p| p.id == cp.id)
                    });
                    let con = self.prepare_constraint(a, b, pair_idx, pt_slot, m.normal, cp, warm);
                    let close_speed = -con.vn0;
                    if close_speed > max_close {
                        max_close = close_speed;
                        hit_point = (cp.point_a + cp.point_b) * 0.5;
                        hit_normal = m.normal;
                    }
                    if (new_entry.count as usize) < 4 {
                        new_entry.points[new_entry.count as usize] = CachedContact {
                            id: cp.id,
                            normal_impulse: con.normal_impulse,
                            t1_impulse: con.t1_impulse,
                            t2_impulse: con.t2_impulse,
                            roll_impulse: con.roll_impulse,
                        };
                        new_entry.count += 1;
                    }
                    self.constraints.push(con);
                    grp_count += 1;
                    pt_slot = pt_slot.saturating_add(1);
                }
                if grp_count > 0 {
                    self.manifold_groups.push(ManifoldGroup { a, b, first: grp_first, count: grp_count });
                }
            }
            new_entry.was_touching = touching;
            if touching {
                self.sleep_edges.push((a, b));
                // Wake sleeping dynamic partner when touched by an awake body.
                if (self.bodies.is_dynamic(a as usize) && self.bodies.is_asleep(a as usize))
                    && (self.bodies.is_dynamic(b as usize) || self.bodies.kind[b as usize] == BodyKind::Kinematic as u8)
                {
                    let vb = self.bodies.vel(b as usize).length_squared();
                    if vb > 0.01 { self.wake_list.push(a); }
                }
                if (self.bodies.is_dynamic(b as usize) && self.bodies.is_asleep(b as usize))
                    && (self.bodies.is_dynamic(a as usize) || self.bodies.kind[a as usize] == BodyKind::Kinematic as u8)
                {
                    let va = self.bodies.vel(a as usize).length_squared();
                    if va > 0.01 { self.wake_list.push(b); }
                }
                if !was_touching {
                    let ida = BodyId { index: a, gen: self.bodies.gen[a as usize] };
                    let idb = BodyId { index: b, gen: self.bodies.gen[b as usize] };
                    self.events.push(ContactEvent {
                        kind: ContactEventKind::Begin,
                        a: ida, b: idb, is_sensor,
                        point: hit_point, normal: hit_normal, speed: max_close,
                    });
                }
                if !is_sensor && max_close > self.settings.restitution_threshold {
                    let ida = BodyId { index: a, gen: self.bodies.gen[a as usize] };
                    let idb = BodyId { index: b, gen: self.bodies.gen[b as usize] };
                    self.hit_events_scratch.push(ContactEvent {
                        kind: ContactEventKind::Hit,
                        a: ida, b: idb, is_sensor: false,
                        point: hit_point, normal: hit_normal, speed: max_close,
                    });
                }
            } else if was_touching {
                let ida = BodyId { index: a, gen: self.bodies.gen[a as usize] };
                let idb = BodyId { index: b, gen: self.bodies.gen[b as usize] };
                self.events.push(ContactEvent {
                    kind: ContactEventKind::End,
                    a: ida, b: idb, is_sensor,
                    point: Vec3::ZERO, normal: Vec3::Y, speed: 0.0,
                });
            }
            if touching || !self.manifolds_scratch.is_empty() {
                self.pair_cache.push(new_entry);
            }
        }
        // Carry over remaining asleep-asleep pairs or emit End for separated active pairs.
        while prev_i < self.prev_cache.len() {
            let old = &self.prev_cache[prev_i];
            let a_i = old.a as usize;
            let b_i = old.b as usize;
            if a_i < self.bodies.len() && b_i < self.bodies.len()
                && self.bodies.alive[a_i] && self.bodies.alive[b_i]
                && (!self.bodies.is_dynamic(a_i) || self.bodies.is_asleep(a_i))
                && (!self.bodies.is_dynamic(b_i) || self.bodies.is_asleep(b_i))
            {
                self.pair_cache.push(old.clone());
                if old.was_touching {
                    self.sleep_edges.push((old.a, old.b));
                }
            } else if old.was_touching && a_i < self.bodies.len() && b_i < self.bodies.len() {
                let ida = BodyId { index: old.a, gen: self.bodies.gen[a_i] };
                let idb = BodyId { index: old.b, gen: self.bodies.gen[b_i] };
                let sens = self.bodies.is_sensor(a_i) || self.bodies.is_sensor(b_i);
                self.events.push(ContactEvent {
                    kind: ContactEventKind::End,
                    a: ida, b: idb, is_sensor: sens,
                    point: Vec3::ZERO, normal: Vec3::Y, speed: 0.0,
                });
            }
            prev_i += 1;
        }
        for &w in &self.wake_list {
            if self.bodies.is_asleep(w as usize) {
                self.bodies.wake(w as usize);
                self.active_bodies.push(w);
            }
        }
        self.active_bodies.sort_unstable();
        self.active_bodies.dedup();
        self.events.extend_from_slice(&self.hit_events_scratch);

        // Add joint edges for sleeping islands.
        for j in &self.joints {
            if j.alive && !j.broken && !matches!(j.kind, crate::joint::JointKind::Mouse { .. }) {
                self.sleep_edges.push((j.a.index, j.b.index));
            }
        }

        // Graph-colour manifold groups (all 1..4 points stay in one lane!) and pack into 8-wide blocks.
        self.colorer.begin(n, self.manifold_groups.len());
        for g in &self.manifold_groups {
            let da = self.bodies.is_dynamic(g.a as usize);
            let db = self.bodies.is_dynamic(g.b as usize);
            self.colorer.assign(g.a, da, g.b, db);
        }
        self.colorer.finalize();
        self.wide_blocks.clear();
        for c in 0..PARALLEL_COLORS {
            let r = self.colorer.color_range(c);
            let start = self.wide_blocks.len();
            let count = pack_color(
                &self.manifold_groups, &self.constraints, &self.colorer.order[r], &mut self.wide_blocks,
            );
            self.color_block_ranges[c] = start..start + count;
        }

        // Warm-start velocity impulses once before substepping.
        self.warm_start();

        let sub_steps = self.settings.sub_steps.max(1);
        let h = dt / sub_steps as f32;
        let soft = SoftParams::soft(
            h, self.settings.contact_hertz, self.settings.contact_damping,
            self.settings.max_depenetration_speed,
        );
        let relax = SoftParams::relax(h);
        let gravity = self.settings.gravity;

        for sub_idx in 0..sub_steps {
            // 1. Integrate gravity, external forces, and exponential damping into velocity.
            for &bi in &self.active_bodies {
                let i = bi as usize;
                if !self.bodies.is_dynamic(i) || self.bodies.is_asleep(i) { continue; }
                let im = self.bodies.inv_mass[i];
                let gs = self.bodies.gravity_scale[i];
                self.bodies.vx[i] += (gravity.x * gs + self.bodies.fx[i] * im) * h;
                self.bodies.vy[i] += (gravity.y * gs + self.bodies.fy[i] * im) * h;
                self.bodies.vz[i] += (gravity.z * gs + self.bodies.fz[i] * im) * h;
                let t = Vec3::new(self.bodies.tx[i], self.bodies.ty[i], self.bodies.tz[i]);
                let dw = self.bodies.apply_world_inv_inertia(i, t) * h;
                self.bodies.wx[i] += dw.x; self.bodies.wy[i] += dw.y; self.bodies.wz[i] += dw.z;
                let ld = (1.0 / (1.0 + h * self.bodies.linear_damping[i])).clamp(0.0, 1.0);
                let ad = (1.0 / (1.0 + h * self.bodies.angular_damping[i])).clamp(0.0, 1.0);
                self.bodies.vx[i] *= ld; self.bodies.vy[i] *= ld; self.bodies.vz[i] *= ld;
                self.bodies.wx[i] *= ad; self.bodies.wy[i] *= ad; self.bodies.wz[i] *= ad;
            }

            // 2. Solve joints and wide coloured manifolds (2 symmetric passes for tall stacks).
            solve_joints(&mut self.joints, &mut self.bodies, h, &mut self.broken_joints);
            self.solve_all_contacts(pool, soft, (sub_idx & 1) == 1);
            self.solve_all_contacts(pool, soft, (sub_idx & 1) == 0);

            // 3. Integrate positions and orientations (recording step deltas for TGS soft sep).
            for &bi in &self.active_bodies {
                let i = bi as usize;
                if self.bodies.is_asleep(i) { continue; }
                if self.bodies.kind[i] == BodyKind::Static as u8 { continue; }
                let (vx, vy, vz) = (self.bodies.vx[i], self.bodies.vy[i], self.bodies.vz[i]);
                let (wx, wy, wz) = (self.bodies.wx[i], self.bodies.wy[i], self.bodies.wz[i]);
                self.bodies.px[i] += vx * h;
                self.bodies.py[i] += vy * h;
                self.bodies.pz[i] += vz * h;
                self.bodies.dpx[i] += vx * h;
                self.bodies.dpy[i] += vy * h;
                self.bodies.dpz[i] += vz * h;
                self.bodies.dqx[i] += wx * h;
                self.bodies.dqy[i] += wy * h;
                self.bodies.dqz[i] += wz * h;
                let q = self.bodies.rot(i).integrate(Vec3::new(wx, wy, wz), h);
                self.bodies.qx[i] = q.x; self.bodies.qy[i] = q.y;
                self.bodies.qz[i] = q.z; self.bodies.qw[i] = q.w;
            }
        }

        // Clear accumulated forces/torques after substeps finish.
        for &bi in &self.active_bodies {
            let i = bi as usize;
            self.bodies.fx[i] = 0.0; self.bodies.fy[i] = 0.0; self.bodies.fz[i] = 0.0;
            self.bodies.tx[i] = 0.0; self.bodies.ty[i] = 0.0; self.bodies.tz[i] = 0.0;
        }

        // Relax pass removes excess energy injected by soft positional bias.
        self.solve_all_contacts(pool, relax, true);

        // Unpack final impulses, then apply restitution and rolling resistance deterministically.
        for c in 0..PARALLEL_COLORS {
            let r = self.colorer.color_range(c);
            let br = self.color_block_ranges[c].clone();
            unpack_color(
                &self.wide_blocks[br], &self.manifold_groups,
                &self.colorer.order[r], &mut self.constraints,
            );
        }
        self.apply_restitution_and_rolling();
        self.store_warm_impulses();

        // Continuous collision sweep for fast CCD-marked bodies against static & CCD targets.
        if self.settings.enable_ccd {
            self.run_ccd(dt);
        }

        // Update tree bounds to match final positions for queries between steps.
        for &bi in &self.active_bodies {
            let i = bi as usize;
            let si = self.bodies.shape[i];
            if let Some(shape) = self.shapes.get(si.index as usize).and_then(|s| s.shape.as_ref()) {
                let bb = shape.world_bounds(self.bodies.pos(i), self.bodies.rot(i));
                self.tree.update(self.bodies.proxy[i], bb, Vec3::ZERO);
            }
        }

        // Island sleeping update.
        if self.settings.enable_sleeping {
            self.islands.update_sleeping(
                &mut self.bodies,
                &self.sleep_edges,
                dt,
                self.settings.sleep_linear_speed,
                self.settings.sleep_angular_speed,
                self.settings.sleep_time,
            );
        }

        // Canonical event sort order so replays & threads always match.
        self.events.sort_by(|x, y| {
            (x.a.index, x.b.index, x.kind as u8, x.is_sensor as u8)
                .cmp(&(y.a.index, y.b.index, y.kind as u8, y.is_sensor as u8))
        });
    }

    fn pair_allowed(&self, a: usize, b: usize) -> bool {
        let b_s = &self.bodies;
        if !b_s.alive[a] || !b_s.alive[b] { return false; }
        let ka = b_s.kind[a];
        let kb = b_s.kind[b];
        if ka != BodyKind::Dynamic as u8 && kb != BodyKind::Dynamic as u8 {
            return false;
        }
        if ka == BodyKind::Dynamic as u8 && b_s.is_asleep(a)
            && (kb != BodyKind::Dynamic as u8 || b_s.is_asleep(b))
        {
            return false;
        }
        if (b_s.layer[a] & b_s.mask[b]) == 0 || (b_s.layer[b] & b_s.mask[a]) == 0 {
            return false;
        }
        let ga = b_s.ignore_group[a];
        if ga != 0 && ga == b_s.ignore_group[b] {
            return false;
        }
        true
    }

    fn prepare_constraint(
        &self, a: u32, b: u32, pair_idx: u32, pt_slot: u8,
        normal: Vec3, cp: &crate::collide::ContactPoint, warm: Option<&CachedContact>,
    ) -> ContactConstraint {
        let ai = a as usize;
        let bi = b as usize;
        let mid = (cp.point_a + cp.point_b) * 0.5;
        let ra = mid - self.bodies.pos(ai);
        let rb = mid - self.bodies.pos(bi);
        let (t1, t2) = normal.basis();

        let n_mass = self.eff_mass(ai, bi, ra, rb, normal);
        let t1_mass = self.eff_mass(ai, bi, ra, rb, t1);
        let t2_mass = self.eff_mass(ai, bi, ra, rb, t2);
        let vr = (self.bodies.vel(bi) + self.bodies.ang_vel(bi).cross(rb))
            - (self.bodies.vel(ai) + self.bodies.ang_vel(ai).cross(ra));
        let sv_diff = Vec3::new(
            self.bodies.svx[bi] - self.bodies.svx[ai],
            self.bodies.svy[bi] - self.bodies.svy[ai],
            self.bodies.svz[bi] - self.bodies.svz[ai],
        );
        let friction = (self.bodies.friction[ai] * self.bodies.friction[bi]).sqrt();
        let restitution = fmax(self.bodies.restitution[ai], self.bodies.restitution[bi]);
        let rolling_res = (self.bodies.rolling_res[ai] * self.bodies.rolling_res[bi]).sqrt();
        let inv_subs = 1.0f32;
        let (ni, t1i, t2i, ri) = match warm {
            Some(w) => (
                w.normal_impulse * inv_subs,
                w.t1_impulse * inv_subs,
                w.t2_impulse * inv_subs,
                w.roll_impulse * 0.5,
            ),
            None => (0.0, 0.0, 0.0, 0.0),
        };
        let r_a = ra.length();
        let r_b = rb.length();
        ContactConstraint {
            a, b, pair_idx, pt_slot,
            nx: normal.x, ny: normal.y, nz: normal.z,
            t1x: t1.x, t1y: t1.y, t1z: t1.z,
            t2x: t2.x, t2y: t2.y, t2z: t2.z,
            rax: ra.x, ray: ra.y, raz: ra.z,
            rbx: rb.x, rby: rb.y, rbz: rb.z,
            sep0: cp.separation,
            normal_mass: n_mass, t1_mass, t2_mass,
            friction, restitution, rolling_res,
            vn0: vr.dot(normal),
            normal_impulse: ni, t1_impulse: t1i, t2_impulse: t2i, roll_impulse: ri,
            sv_t1: sv_diff.dot(t1), sv_t2: sv_diff.dot(t2),
            anchor_radius: fmax(fmin(r_a, r_b), 0.05),
        }
    }

    fn eff_mass(&self, a: usize, b: usize, ra: Vec3, rb: Vec3, axis: Vec3) -> f32 {
        let rna = ra.cross(axis);
        let rnb = rb.cross(axis);
        let k = self.bodies.inv_mass[a] + self.bodies.inv_mass[b]
            + self.bodies.apply_world_inv_inertia(a, rna).dot(rna)
            + self.bodies.apply_world_inv_inertia(b, rnb).dot(rnb);
        if k > 1e-10 { 1.0 / k } else { 0.0 }
    }

    fn warm_start(&mut self) {
        for c in &self.constraints {
            if c.normal_impulse == 0.0 && c.t1_impulse == 0.0 && c.t2_impulse == 0.0 {
                continue;
            }
            let a = c.a as usize;
            let b = c.b as usize;
            let imp = Vec3::new(
                c.nx * c.normal_impulse + c.t1x * c.t1_impulse + c.t2x * c.t2_impulse,
                c.ny * c.normal_impulse + c.t1y * c.t1_impulse + c.t2y * c.t2_impulse,
                c.nz * c.normal_impulse + c.t1z * c.t1_impulse + c.t2z * c.t2_impulse,
            );
            let ra = Vec3::new(c.rax, c.ray, c.raz);
            let rb = Vec3::new(c.rbx, c.rby, c.rbz);
            let ma = self.bodies.inv_mass[a];
            let mb = self.bodies.inv_mass[b];
            if ma > 0.0 {
                self.bodies.vx[a] -= imp.x * ma;
                self.bodies.vy[a] -= imp.y * ma;
                self.bodies.vz[a] -= imp.z * ma;
                let dw = self.bodies.apply_world_inv_inertia(a, ra.cross(imp));
                self.bodies.wx[a] -= dw.x; self.bodies.wy[a] -= dw.y; self.bodies.wz[a] -= dw.z;
            }
            if mb > 0.0 {
                self.bodies.vx[b] += imp.x * mb;
                self.bodies.vy[b] += imp.y * mb;
                self.bodies.vz[b] += imp.z * mb;
                let dw = self.bodies.apply_world_inv_inertia(b, rb.cross(imp));
                self.bodies.wx[b] += dw.x; self.bodies.wy[b] += dw.y; self.bodies.wz[b] += dw.z;
            }
        }
    }

    fn solve_all_contacts(&mut self, pool: &Pool, params: SoftParams, reverse: bool) {
        let view = BodyVelView {
            vx: self.bodies.vx.as_mut_ptr(),
            vy: self.bodies.vy.as_mut_ptr(),
            vz: self.bodies.vz.as_mut_ptr(),
            wx: self.bodies.wx.as_mut_ptr(),
            wy: self.bodies.wy.as_mut_ptr(),
            wz: self.bodies.wz.as_mut_ptr(),
            dpx: self.bodies.dpx.as_ptr(),
            dpy: self.bodies.dpy.as_ptr(),
            dpz: self.bodies.dpz.as_ptr(),
            dqx: self.bodies.dqx.as_ptr(),
            dqy: self.bodies.dqy.as_ptr(),
            dqz: self.bodies.dqz.as_ptr(),
            inv_m: self.bodies.inv_mass.as_ptr(),
            ixx: self.bodies.ixx.as_ptr(),
            iyy: self.bodies.iyy.as_ptr(),
            izz: self.bodies.izz.as_ptr(),
            ixy: self.bodies.ixy.as_ptr(),
            ixz: self.bodies.ixz.as_ptr(),
            iyz: self.bodies.iyz.as_ptr(),
        };
        if reverse {
            for c in (0..PARALLEL_COLORS).rev() {
                let br = self.color_block_ranges[c].clone();
                if !br.is_empty() {
                    solve_color_wide(pool, &mut self.wide_blocks[br], &view, params);
                }
            }
        } else {
            for c in 0..PARALLEL_COLORS {
                let br = self.color_block_ranges[c].clone();
                if !br.is_empty() {
                    solve_color_wide(pool, &mut self.wide_blocks[br], &view, params);
                }
            }
        }
        let ov = self.colorer.color_range(OVERFLOW_COLOR);
        for &gi in &self.colorer.order[ov] {
            let g = self.manifold_groups[gi as usize];
            let end = g.first as usize + g.count as usize;
            for ci in g.first as usize..end {
                solve_scalar(&mut self.constraints[ci], &view, params);
            }
        }
    }

    fn apply_restitution_and_rolling(&mut self) {
        let thresh = self.settings.restitution_threshold;
        for c in &mut self.constraints {
            let a = c.a as usize;
            let b = c.b as usize;
            let n = Vec3::new(c.nx, c.ny, c.nz);
            let ra = Vec3::new(c.rax, c.ray, c.raz);
            let rb = Vec3::new(c.rbx, c.rby, c.rbz);
            if c.restitution > 0.0 && c.vn0 < -thresh {
                let vr = (self.bodies.vel(b) + self.bodies.ang_vel(b).cross(rb))
                    - (self.bodies.vel(a) + self.bodies.ang_vel(a).cross(ra));
                let vn = vr.dot(n);
                let target_vn = -c.restitution * c.vn0;
                if vn < target_vn {
                    let j = (target_vn - vn) * c.normal_mass;
                    let imp = n * j;
                    let ma = self.bodies.inv_mass[a];
                    let mb = self.bodies.inv_mass[b];
                    if ma > 0.0 {
                        self.bodies.vx[a] -= imp.x * ma;
                        self.bodies.vy[a] -= imp.y * ma;
                        self.bodies.vz[a] -= imp.z * ma;
                        let dw = self.bodies.apply_world_inv_inertia(a, ra.cross(imp));
                        self.bodies.wx[a] -= dw.x; self.bodies.wy[a] -= dw.y; self.bodies.wz[a] -= dw.z;
                    }
                    if mb > 0.0 {
                        self.bodies.vx[b] += imp.x * mb;
                        self.bodies.vy[b] += imp.y * mb;
                        self.bodies.vz[b] += imp.z * mb;
                        let dw = self.bodies.apply_world_inv_inertia(b, rb.cross(imp));
                        self.bodies.wx[b] += dw.x; self.bodies.wy[b] += dw.y; self.bodies.wz[b] += dw.z;
                    }
                }
            }
            if c.rolling_res > 0.0 && c.normal_impulse > 0.0 {
                let w_rel = self.bodies.ang_vel(b) - self.bodies.ang_vel(a);
                let w_len = w_rel.length();
                if w_len > 1e-6 {
                    let axis = w_rel / w_len;
                    let k = self.bodies.apply_world_inv_inertia(a, axis).dot(axis)
                        + self.bodies.apply_world_inv_inertia(b, axis).dot(axis);
                    if k > 1e-10 {
                        let max_imp = c.rolling_res * c.normal_impulse * c.anchor_radius;
                        let imp_mag = (w_len / k).min(max_imp);
                        let imp = axis * imp_mag;
                        if self.bodies.inv_mass[a] > 0.0 {
                            let dw = self.bodies.apply_world_inv_inertia(a, imp);
                            self.bodies.wx[a] += dw.x;
                            self.bodies.wy[a] += dw.y;
                            self.bodies.wz[a] += dw.z;
                        }
                        if self.bodies.inv_mass[b] > 0.0 {
                            let dw = self.bodies.apply_world_inv_inertia(b, imp);
                            self.bodies.wx[b] -= dw.x;
                            self.bodies.wy[b] -= dw.y;
                            self.bodies.wz[b] -= dw.z;
                        }
                    }
                }
            }
        }
    }

    fn store_warm_impulses(&mut self) {
        for c in &self.constraints {
            let pi = c.pair_idx as usize;
            let ps = c.pt_slot as usize;
            if pi < self.pair_cache.len() && ps < self.pair_cache[pi].count as usize {
                let dst = &mut self.pair_cache[pi].points[ps];
                dst.normal_impulse = c.normal_impulse;
                dst.t1_impulse = c.t1_impulse;
                dst.t2_impulse = c.t2_impulse;
                dst.roll_impulse = c.roll_impulse;
            }
        }
    }

    /// Sweeps fast CCD-marked bodies from their start-of-step position against static and CCD bodies.
    fn run_ccd(&mut self, dt: f32) {
        let thresh2 = self.settings.ccd_speed_threshold * self.settings.ccd_speed_threshold;
        let len = self.active_bodies.len();
        for k in 0..len {
            let bi = self.active_bodies[k];
            let i = bi as usize;
            if !self.bodies.is_dynamic(i) || self.bodies.is_asleep(i) {
                continue;
            }
            let disp = Vec3::new(self.bodies.dpx[i], self.bodies.dpy[i], self.bodies.dpz[i]);
            let v2 = self.bodies.vel(i).length_squared();
            if !self.bodies.is_ccd(i) && v2 < thresh2 {
                continue;
            }
            if !self.bodies.is_ccd(i) {
                continue;
            }
            let disp_len = disp.length();
            if disp_len < 1e-6 {
                continue;
            }
            let shape_a = match self.shapes.get(self.bodies.shape[i].index as usize).and_then(|s| s.shape.as_ref()) {
                Some(s) if s.is_convex() => s.clone(),
                _ => continue,
            };
            let start_p = self.bodies.pos(i) - disp;
            let rot_a = self.bodies.rot(i);
            let sweep_bb = shape_a.world_bounds(start_p, rot_a)
                .join(shape_a.world_bounds(self.bodies.pos(i), rot_a))
                .grow(0.05);
            self.overlap_scratch.clear();
            self.tree.query_aabb(&sweep_bb, &mut |other| {
                if other != bi {
                    self.overlap_scratch.push(other);
                }
            });
            self.overlap_scratch.sort_unstable();
            let mut best_t = 1.0f32;
            let mut best_n = Vec3::Y;
            let mut best_p = Vec3::ZERO;
            let mut best_other = u32::MAX;
            for &bj in &self.overlap_scratch {
                let j = bj as usize;
                if !self.bodies.alive[j] || self.bodies.is_sensor(j) { continue; }
                let is_static = self.bodies.kind[j] == BodyKind::Static as u8;
                let is_marked = self.bodies.is_ccd(j);
                if !is_static && !is_marked { continue; }
                if !self.pair_allowed(i, j) { continue; }
                let Some(ref shape_b) = self.shapes[self.bodies.shape[j].index as usize].shape else { continue };
                let hit = if shape_b.is_convex() {
                    gjk_cast(&shape_a, start_p, rot_a, disp, shape_b, self.bodies.pos(j), self.bodies.rot(j), best_t)
                } else {
                    shape_cast_against(&shape_a, start_p, rot_a, disp, shape_b, self.bodies.pos(j), self.bodies.rot(j), best_t)
                };
                if let Some((t, pt, n)) = hit {
                    if t < best_t {
                        best_t = t;
                        best_n = n;
                        best_p = pt;
                        best_other = bj;
                    }
                }
            }
            if best_other != u32::MAX {
                let skin_t = (0.001 / disp_len).min(best_t);
                let stop_t = (best_t - skin_t).max(0.0);
                let hit_pos = start_p + disp * stop_t;
                self.bodies.px[i] = hit_pos.x;
                self.bodies.py[i] = hit_pos.y;
                self.bodies.pz[i] = hit_pos.z;
                let v = self.bodies.vel(i);
                let vn = v.dot(best_n);
                if vn < 0.0 {
                    let e = fmax(self.bodies.restitution[i], self.bodies.restitution[best_other as usize]);
                    let new_v = v - best_n * ((1.0 + e) * vn);
                    self.bodies.vx[i] = new_v.x;
                    self.bodies.vy[i] = new_v.y;
                    self.bodies.vz[i] = new_v.z;
                    self.events.push(ContactEvent {
                        kind: ContactEventKind::Hit,
                        a: BodyId { index: bi, gen: self.bodies.gen[i] },
                        b: BodyId { index: best_other, gen: self.bodies.gen[best_other as usize] },
                        is_sensor: false,
                        point: best_p,
                        normal: best_n,
                        speed: -vn,
                    });
                }
                let _ = dt;
            }
        }
        let _ = FLAG_CCD;
        let _ = FLAG_SENSOR;
        let _ = FLAG_ASLEEP;
    }
}
