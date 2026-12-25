//! Core 2D rigid-body world struct, CRUD operations, accessors, snapshots, and hash.

use crate::body::{BodyDesc2D, BodyStore2D, FLAG_CCD};
use crate::color::{GraphColorer2D, PARALLEL_COLORS};
use crate::island::IslandSolver2D;
use crate::joint::{JointDesc2D, JointSlot2D};
use crate::shape::Shape2D;
use crate::snapshot::{load_world_2d, save_world_2d};
use crate::solver_wide::{ContactConstraint2D, WideContact2D8};
use crate::tree::{DynamicTree2D, NULL_NODE};
use crate::types::{
    clean_f32, clean_vec2, hash_f32, hash_u32, hash_u64, hash_vec2, BodyId2D, BodyKind2D,
    ContactEvent2D, JointId2D, Material2D, PhysicsError2D, ShapeId2D, WorldSettings2D,
};
use crate::collide::Manifold2D;
use aero_math::{sin_cos, Vec2};

#[derive(Clone, Debug)]
pub(crate) struct ShapeSlot2D {
    pub gen: u32,
    pub shape: Option<Shape2D>,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CachedContact2D {
    pub id: u32,
    pub n_imp: f32,
    pub t_imp: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct CachedPair2D {
    pub a: u32,
    pub b: u32,
    pub was_touching: bool,
    pub count: u8,
    pub points: [CachedContact2D; 2],
}

pub struct World2D {
    pub settings: WorldSettings2D,
    pub step_count: u64,
    pub(crate) shapes: Vec<ShapeSlot2D>,
    shape_free: Vec<u32>,
    pub(crate) bodies: BodyStore2D,
    pub(crate) tree: DynamicTree2D,
    pub(crate) pair_cache: Vec<CachedPair2D>,
    pub(crate) joints: Vec<JointSlot2D>,
    joint_free: Vec<u32>,
    pub(crate) broken_joints: Vec<u32>,
    pub events: Vec<ContactEvent2D>,

    pub(crate) active: Vec<u32>,
    pub(crate) overlaps: Vec<Vec<u32>>,
    pub(crate) pairs: Vec<(u32, u32)>,
    pub(crate) prev_cache: Vec<CachedPair2D>,
    pub(crate) ms: Vec<Manifold2D>,
    pub(crate) constraints: Vec<ContactConstraint2D>,
    pub(crate) colorer: GraphColorer2D,
    pub(crate) blocks: Vec<WideContact2D8>,
    pub(crate) ranges: [std::ops::Range<usize>; PARALLEL_COLORS],
    pub(crate) sleep_edges: Vec<(u32, u32)>,
    pub(crate) wake_list: Vec<u32>,
    pub(crate) islands: IslandSolver2D,
    pub(crate) hit_scratch: Vec<ContactEvent2D>,
}

impl World2D {
    pub fn new(settings: WorldSettings2D) -> Self {
        Self {
            settings: settings.sanitize(),
            step_count: 0,
            shapes: Vec::new(),
            shape_free: Vec::new(),
            bodies: BodyStore2D::default(),
            tree: DynamicTree2D::new(),
            pair_cache: Vec::new(),
            joints: Vec::new(),
            joint_free: Vec::new(),
            broken_joints: Vec::new(),
            events: Vec::new(),
            active: Vec::new(),
            overlaps: Vec::new(),
            pairs: Vec::new(),
            prev_cache: Vec::new(),
            ms: Vec::new(),
            constraints: Vec::new(),
            colorer: GraphColorer2D::default(),
            blocks: Vec::new(),
            ranges: [
                0..0, 0..0, 0..0, 0..0, 0..0, 0..0,
                0..0, 0..0, 0..0, 0..0, 0..0, 0..0,
            ],
            sleep_edges: Vec::new(),
            wake_list: Vec::new(),
            islands: IslandSolver2D::default(),
            hit_scratch: Vec::new(),
        }
    }

    pub fn add_shape(&mut self, shape: Shape2D) -> ShapeId2D {
        let idx = if let Some(slot) = self.shape_free.pop() {
            let s = &mut self.shapes[slot as usize];
            s.gen = s.gen.wrapping_add(1);
            s.shape = Some(shape);
            slot
        } else {
            let slot = self.shapes.len() as u32;
            self.shapes.push(ShapeSlot2D { gen: 1, shape: Some(shape) });
            slot
        };
        ShapeId2D { index: idx, gen: self.shapes[idx as usize].gen }
    }

    pub fn shape(&self, id: ShapeId2D) -> Option<&Shape2D> {
        let s = self.shapes.get(id.index as usize)?;
        if s.gen == id.gen { s.shape.as_ref() } else { None }
    }

    pub fn add_body(&mut self, desc: BodyDesc2D) -> Result<BodyId2D, PhysicsError2D> {
        let sh = self
            .shape(desc.shape)
            .ok_or_else(|| PhysicsError2D::new("invalid 2d shape id"))?
            .clone();
        if desc.kind == BodyKind2D::Dynamic
            && !sh.is_convex()
            && !matches!(sh, Shape2D::Compound(_))
        {
            return Err(PhysicsError2D::new("dynamic 2d bodies require convex or compound shape"));
        }
        let (im, ii) = if desc.kind == BodyKind2D::Dynamic {
            let mp = sh.mass_props(desc.density);
            let has_ov = desc.mass_override.is_finite() && desc.mass_override > 0.0;
            let m = if has_ov { desc.mass_override } else { mp.mass };
            let inertia = if has_ov && mp.mass > 1e-8 {
                mp.inertia * (desc.mass_override / mp.mass)
            } else {
                mp.inertia
            };
            let inv_m = if m > 1e-8 { 1.0 / m } else { 0.0 };
            let inv_i = if desc.fixed_rotation || inertia <= 1e-8 { 0.0 } else { 1.0 / inertia };
            (inv_m, inv_i)
        } else {
            (0.0, 0.0)
        };
        let (s, c) = sin_cos(clean_f32(desc.angle, 0.0));
        let bb = sh.world_bounds(clean_vec2(desc.position), c, s);
        let id = self.bodies.alloc(&desc, im, ii, NULL_NODE);
        let proxy = self.tree.insert(bb, id.index);
        self.bodies.proxy[id.index as usize] = proxy;
        Ok(id)
    }

    pub fn remove_body(&mut self, id: BodyId2D) -> bool {
        if !self.bodies.is_valid(id) {
            return false;
        }
        let i = id.index as usize;
        self.tree.remove(self.bodies.proxy[i]);
        self.bodies.proxy[i] = NULL_NODE;
        for p in &self.pair_cache {
            if p.a == id.index {
                self.bodies.wake(p.b as usize);
            } else if p.b == id.index {
                self.bodies.wake(p.a as usize);
            }
        }
        self.bodies.alive[i] = false;
        self.bodies.free_list.push(id.index);
        self.pair_cache.retain(|p| p.a != id.index && p.b != id.index);
        true
    }

    pub fn is_valid(&self, id: BodyId2D) -> bool {
        self.bodies.is_valid(id)
    }

    pub fn position(&self, id: BodyId2D) -> Option<Vec2> {
        self.bodies.is_valid(id).then(|| self.bodies.pos(id.index as usize))
    }

    pub fn angle(&self, id: BodyId2D) -> Option<f32> {
        self.bodies.is_valid(id).then(|| self.bodies.angle[id.index as usize])
    }

    pub fn linear_velocity(&self, id: BodyId2D) -> Option<Vec2> {
        self.bodies.is_valid(id).then(|| self.bodies.vel(id.index as usize))
    }

    pub fn angular_velocity(&self, id: BodyId2D) -> Option<f32> {
        self.bodies.is_valid(id).then(|| self.bodies.w[id.index as usize])
    }

    pub fn is_asleep(&self, id: BodyId2D) -> Option<bool> {
        self.bodies.is_valid(id).then(|| self.bodies.is_asleep(id.index as usize))
    }

    pub fn set_transform(&mut self, id: BodyId2D, pos: Vec2, angle: f32) {
        if !self.bodies.is_valid(id) {
            return;
        }
        let i = id.index as usize;
        let (p, a) = (clean_vec2(pos), clean_f32(angle, 0.0));
        let (s, c) = sin_cos(a);
        let disp = p - self.bodies.pos(i);
        self.bodies.px[i] = p.x;
        self.bodies.py[i] = p.y;
        self.bodies.angle[i] = a;
        self.bodies.cos[i] = c;
        self.bodies.sin[i] = s;
        self.bodies.wake(i);
        if let Some(sh) = self.shape(self.bodies.shape[i]) {
            self.tree.update(self.bodies.proxy[i], sh.world_bounds(p, c, s), disp);
        }
    }

    pub fn set_velocity(&mut self, id: BodyId2D, v: Vec2, w: f32) {
        if !self.bodies.is_valid(id) {
            return;
        }
        let i = id.index as usize;
        let vc = clean_vec2(v);
        self.bodies.vx[i] = vc.x;
        self.bodies.vy[i] = vc.y;
        self.bodies.w[i] = clean_f32(w, 0.0);
        self.bodies.wake(i);
    }

    pub fn set_material(&mut self, id: BodyId2D, m: Material2D) {
        if !self.bodies.is_valid(id) {
            return;
        }
        let i = id.index as usize;
        let m = m.sanitize();
        self.bodies.friction[i] = m.friction;
        self.bodies.restitution[i] = m.restitution;
        self.bodies.rolling_res[i] = m.rolling_resistance;
        self.bodies.surface_speed[i] = m.surface_speed;
    }

    pub fn set_ccd(&mut self, id: BodyId2D, on: bool) {
        if !self.bodies.is_valid(id) {
            return;
        }
        let i = id.index as usize;
        if on {
            self.bodies.flags[i] |= FLAG_CCD;
        } else {
            self.bodies.flags[i] &= !FLAG_CCD;
        }
    }

    pub fn apply_impulse(&mut self, id: BodyId2D, imp: Vec2) {
        if !self.bodies.is_valid(id) {
            return;
        }
        let i = id.index as usize;
        let im = self.bodies.inv_mass[i];
        if im <= 0.0 {
            return;
        }
        let ic = clean_vec2(imp);
        self.bodies.vx[i] += ic.x * im;
        self.bodies.vy[i] += ic.y * im;
        self.bodies.wake(i);
    }

    pub fn apply_force(&mut self, id: BodyId2D, f: Vec2) {
        if !self.bodies.is_valid(id) {
            return;
        }
        let i = id.index as usize;
        let fc = clean_vec2(f);
        self.bodies.fx[i] += fc.x;
        self.bodies.fy[i] += fc.y;
        if fc.length_squared() > 0.0 {
            self.bodies.wake(i);
        }
    }

    pub fn add_joint(&mut self, desc: JointDesc2D) -> Result<JointId2D, PhysicsError2D> {
        if !self.bodies.is_valid(desc.a) {
            return Err(PhysicsError2D::new("invalid joint body A"));
        }
        let is_mouse = matches!(desc.kind, crate::joint::JointKind2D::Mouse { .. });
        if !is_mouse && !self.bodies.is_valid(desc.b) {
            return Err(PhysicsError2D::new("invalid joint body B"));
        }
        self.bodies.wake(desc.a.index as usize);
        if !is_mouse {
            self.bodies.wake(desc.b.index as usize);
        }
        let idx = if let Some(sl) = self.joint_free.pop() {
            let gen = self.joints[sl as usize].gen.wrapping_add(1);
            self.joints[sl as usize] = JointSlot2D::from_desc(&desc, gen);
            sl
        } else {
            let sl = self.joints.len() as u32;
            self.joints.push(JointSlot2D::from_desc(&desc, 1));
            sl
        };
        Ok(JointId2D { index: idx, gen: self.joints[idx as usize].gen })
    }

    pub fn is_joint_broken(&self, id: JointId2D) -> Option<bool> {
        let j = self.joints.get(id.index as usize)?;
        (j.alive && j.gen == id.gen).then_some(j.broken)
    }

    pub fn snapshot(&self) -> Vec<u8> {
        save_world_2d(self)
    }

    pub fn restore(&mut self, bytes: &[u8]) -> Result<(), PhysicsError2D> {
        load_world_2d(self, bytes)
    }

    pub(crate) fn rebuild_tree(&mut self) {
        self.tree.clear();
        for i in 0..self.bodies.len() {
            if !self.bodies.alive[i] {
                continue;
            }
            if let Some(sh) = self.shape(self.bodies.shape[i]) {
                let bb = sh.world_bounds(
                    self.bodies.pos(i), self.bodies.cos[i], self.bodies.sin[i],
                );
                let p = self.tree.insert(bb, i as u32);
                self.bodies.proxy[i] = p;
            }
        }
    }

    pub fn hash(&self) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        hash_u64(&mut h, self.step_count);
        let b = &self.bodies;
        hash_u32(&mut h, b.len() as u32);
        for i in 0..b.len() {
            hash_u32(&mut h, if b.alive[i] { 1 } else { 0 });
            if !b.alive[i] {
                continue;
            }
            hash_u32(&mut h, b.gen[i]);
            hash_u32(&mut h, b.kind[i] as u32);
            hash_u32(&mut h, b.flags[i] as u32);
            hash_vec2(&mut h, b.pos(i));
            hash_f32(&mut h, b.angle[i]);
            hash_vec2(&mut h, b.vel(i));
            hash_f32(&mut h, b.w[i]);
            hash_f32(&mut h, b.sleep_timer[i]);
        }
        hash_u32(&mut h, self.pair_cache.len() as u32);
        for p in &self.pair_cache {
            hash_u32(&mut h, p.a);
            hash_u32(&mut h, p.b);
            hash_u32(&mut h, p.count as u32);
            for c in &p.points[..p.count as usize] {
                hash_u32(&mut h, c.id);
                hash_f32(&mut h, c.n_imp);
                hash_f32(&mut h, c.t_imp);
            }
        }
        h
    }
}
