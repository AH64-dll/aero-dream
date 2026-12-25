//! Core 2D rigid-body world with wide graph-coloured TGS soft solving, sleeping, and CCD.

use crate::body::{BodyDesc2D, BodyStore2D, FLAG_CCD};
use crate::collide::{collide_shapes_2d, Manifold2D};
use crate::color::{GraphColorer2D, OVERFLOW_COLOR, PARALLEL_COLORS};
use crate::island::IslandSolver2D;
use crate::joint::{solve_joints_2d, JointDesc2D, JointSlot2D};
use crate::shape::Shape2D;
use crate::snapshot::{load_world_2d, save_world_2d};
use crate::solver_wide::{
    pack_color, solve_color_wide, solve_scalar, unpack_color, BodyView2D, ContactConstraint2D,
    SoftParams2D, WideContact2D8,
};
use crate::tree::{DynamicTree2D, NULL_NODE};
use crate::types::{
    clean_f32, clean_vec2, fmax, hash_f32, hash_u32, hash_u64, hash_vec2, BodyId2D, BodyKind2D,
    ContactEvent2D, ContactEventKind2D, JointId2D, Material2D, PhysicsError2D, ShapeId2D,
    WorldSettings2D,
};
use aero_jobs::Pool;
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
    pub a: u32, pub b: u32, pub was_touching: bool, pub count: u8, pub points: [CachedContact2D; 2],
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

    active: Vec<u32>,
    overlaps: Vec<Vec<u32>>,
    pairs: Vec<(u32, u32)>,
    prev_cache: Vec<CachedPair2D>,
    ms: Vec<Manifold2D>,
    constraints: Vec<ContactConstraint2D>,
    colorer: GraphColorer2D,
    blocks: Vec<WideContact2D8>,
    ranges: [std::ops::Range<usize>; PARALLEL_COLORS],
    sleep_edges: Vec<(u32, u32)>,
    wake_list: Vec<u32>,
    islands: IslandSolver2D,
    hit_scratch: Vec<ContactEvent2D>,
}

impl World2D {
    pub fn new(settings: WorldSettings2D) -> Self {
        Self {
            settings: settings.sanitize(),
            step_count: 0,
            shapes: Vec::new(), shape_free: Vec::new(),
            bodies: BodyStore2D::default(),
            tree: DynamicTree2D::new(),
            pair_cache: Vec::new(),
            joints: Vec::new(), joint_free: Vec::new(), broken_joints: Vec::new(),
            events: Vec::new(),
            active: Vec::new(), overlaps: Vec::new(), pairs: Vec::new(), prev_cache: Vec::new(),
            ms: Vec::new(), constraints: Vec::new(), colorer: GraphColorer2D::default(),
            blocks: Vec::new(),
            ranges: [0..0, 0..0, 0..0, 0..0, 0..0, 0..0, 0..0, 0..0, 0..0, 0..0, 0..0, 0..0],
            sleep_edges: Vec::new(), wake_list: Vec::new(), islands: IslandSolver2D::default(),
            hit_scratch: Vec::new(),
        }
    }

    pub fn add_shape(&mut self, shape: Shape2D) -> ShapeId2D {
        let idx = if let Some(slot) = self.shape_free.pop() {
            let s = &mut self.shapes[slot as usize];
            s.gen = s.gen.wrapping_add(1); s.shape = Some(shape); slot
        } else {
            let slot = self.shapes.len() as u32;
            self.shapes.push(ShapeSlot2D { gen: 1, shape: Some(shape) }); slot
        };
        ShapeId2D { index: idx, gen: self.shapes[idx as usize].gen }
    }

    pub fn shape(&self, id: ShapeId2D) -> Option<&Shape2D> {
        let s = self.shapes.get(id.index as usize)?;
        if s.gen == id.gen { s.shape.as_ref() } else { None }
    }

    pub fn add_body(&mut self, desc: BodyDesc2D) -> Result<BodyId2D, PhysicsError2D> {
        let sh = self.shape(desc.shape).ok_or_else(|| PhysicsError2D::new("invalid 2d shape id"))?.clone();
        if desc.kind == BodyKind2D::Dynamic && !sh.is_convex() && !matches!(sh, Shape2D::Compound(_)) {
            return Err(PhysicsError2D::new("dynamic 2d bodies require convex or compound shape"));
        }
        let (im, ii) = if desc.kind == BodyKind2D::Dynamic {
            let mp = sh.mass_props(desc.density);
            let m = if desc.mass_override.is_finite() && desc.mass_override > 0.0 {
                desc.mass_override
            } else { mp.mass };
            let inertia = if desc.mass_override.is_finite() && desc.mass_override > 0.0 && mp.mass > 1e-8 {
                mp.inertia * (desc.mass_override / mp.mass)
            } else { mp.inertia };
            let inv_m = if m > 1e-8 { 1.0 / m } else { 0.0 };
            let inv_i = if desc.fixed_rotation || inertia <= 1e-8 { 0.0 } else { 1.0 / inertia };
            (inv_m, inv_i)
        } else { (0.0, 0.0) };
        let (s, c) = sin_cos(clean_f32(desc.angle, 0.0));
        let bb = sh.world_bounds(clean_vec2(desc.position), c, s);
        let id = self.bodies.alloc(&desc, im, ii, NULL_NODE);
        let proxy = self.tree.insert(bb, id.index);
        self.bodies.proxy[id.index as usize] = proxy;
        Ok(id)
    }

    pub fn remove_body(&mut self, id: BodyId2D) -> bool {
        if !self.bodies.is_valid(id) { return false; }
        let i = id.index as usize;
        self.tree.remove(self.bodies.proxy[i]);
        self.bodies.proxy[i] = NULL_NODE;
        for p in &self.pair_cache {
            if p.a == id.index { self.bodies.wake(p.b as usize); }
            else if p.b == id.index { self.bodies.wake(p.a as usize); }
        }
        self.bodies.alive[i] = false;
        self.bodies.free_list.push(id.index);
        self.pair_cache.retain(|p| p.a != id.index && p.b != id.index);
        true
    }

    pub fn is_valid(&self, id: BodyId2D) -> bool { self.bodies.is_valid(id) }
    pub fn position(&self, id: BodyId2D) -> Option<Vec2> { self.bodies.is_valid(id).then(|| self.bodies.pos(id.index as usize)) }
    pub fn angle(&self, id: BodyId2D) -> Option<f32> { self.bodies.is_valid(id).then(|| self.bodies.angle[id.index as usize]) }
    pub fn linear_velocity(&self, id: BodyId2D) -> Option<Vec2> { self.bodies.is_valid(id).then(|| self.bodies.vel(id.index as usize)) }
    pub fn angular_velocity(&self, id: BodyId2D) -> Option<f32> { self.bodies.is_valid(id).then(|| self.bodies.w[id.index as usize]) }
    pub fn is_asleep(&self, id: BodyId2D) -> Option<bool> { self.bodies.is_valid(id).then(|| self.bodies.is_asleep(id.index as usize)) }

    pub fn set_transform(&mut self, id: BodyId2D, pos: Vec2, angle: f32) {
        if !self.bodies.is_valid(id) { return; }
        let i = id.index as usize;
        let (p, a) = (clean_vec2(pos), clean_f32(angle, 0.0));
        let (s, c) = sin_cos(a);
        let disp = p - self.bodies.pos(i);
        self.bodies.px[i] = p.x; self.bodies.py[i] = p.y;
        self.bodies.angle[i] = a; self.bodies.cos[i] = c; self.bodies.sin[i] = s;
        self.bodies.wake(i);
        if let Some(sh) = self.shape(self.bodies.shape[i]) {
            self.tree.update(self.bodies.proxy[i], sh.world_bounds(p, c, s), disp);
        }
    }

    pub fn set_velocity(&mut self, id: BodyId2D, v: Vec2, w: f32) {
        if !self.bodies.is_valid(id) { return; }
        let i = id.index as usize;
        let vc = clean_vec2(v);
        self.bodies.vx[i] = vc.x; self.bodies.vy[i] = vc.y; self.bodies.w[i] = clean_f32(w, 0.0);
        self.bodies.wake(i);
    }

    pub fn set_material(&mut self, id: BodyId2D, m: Material2D) {
        if !self.bodies.is_valid(id) { return; }
        let i = id.index as usize; let m = m.sanitize();
        self.bodies.friction[i] = m.friction; self.bodies.restitution[i] = m.restitution;
        self.bodies.rolling_res[i] = m.rolling_resistance; self.bodies.surface_speed[i] = m.surface_speed;
    }

    pub fn set_ccd(&mut self, id: BodyId2D, on: bool) {
        if !self.bodies.is_valid(id) { return; }
        let i = id.index as usize;
        if on { self.bodies.flags[i] |= FLAG_CCD; } else { self.bodies.flags[i] &= !FLAG_CCD; }
    }

    pub fn apply_impulse(&mut self, id: BodyId2D, imp: Vec2) {
        if !self.bodies.is_valid(id) { return; }
        let i = id.index as usize; let im = self.bodies.inv_mass[i];
        if im <= 0.0 { return; }
        let ic = clean_vec2(imp);
        self.bodies.vx[i] += ic.x * im; self.bodies.vy[i] += ic.y * im;
        self.bodies.wake(i);
    }

    pub fn apply_force(&mut self, id: BodyId2D, f: Vec2) {
        if !self.bodies.is_valid(id) { return; }
        let i = id.index as usize; let fc = clean_vec2(f);
        self.bodies.fx[i] += fc.x; self.bodies.fy[i] += fc.y;
        if fc.length_squared() > 0.0 { self.bodies.wake(i); }
    }

    pub fn add_joint(&mut self, desc: JointDesc2D) -> Result<JointId2D, PhysicsError2D> {
        if !self.bodies.is_valid(desc.a) { return Err(PhysicsError2D::new("invalid joint body A")); }
        let is_mouse = matches!(desc.kind, crate::joint::JointKind2D::Mouse { .. });
        if !is_mouse && !self.bodies.is_valid(desc.b) { return Err(PhysicsError2D::new("invalid joint body B")); }
        self.bodies.wake(desc.a.index as usize);
        if !is_mouse { self.bodies.wake(desc.b.index as usize); }
        let idx = if let Some(sl) = self.joint_free.pop() {
            let gen = self.joints[sl as usize].gen.wrapping_add(1);
            self.joints[sl as usize] = JointSlot2D::from_desc(&desc, gen); sl
        } else {
            let sl = self.joints.len() as u32;
            self.joints.push(JointSlot2D::from_desc(&desc, 1)); sl
        };
        Ok(JointId2D { index: idx, gen: self.joints[idx as usize].gen })
    }

    pub fn is_joint_broken(&self, id: JointId2D) -> Option<bool> {
        let j = self.joints.get(id.index as usize)?;
        (j.alive && j.gen == id.gen).then_some(j.broken)
    }

    pub fn snapshot(&self) -> Vec<u8> { save_world_2d(self) }
    pub fn restore(&mut self, bytes: &[u8]) -> Result<(), PhysicsError2D> { load_world_2d(self, bytes) }

    pub(crate) fn rebuild_tree(&mut self) {
        self.tree.clear();
        for i in 0..self.bodies.len() {
            if !self.bodies.alive[i] { continue; }
            if let Some(sh) = self.shape(self.bodies.shape[i]) {
                let p = self.tree.insert(sh.world_bounds(self.bodies.pos(i), self.bodies.cos[i], self.bodies.sin[i]), i as u32);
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
            if !b.alive[i] { continue; }
            hash_u32(&mut h, b.gen[i]); hash_u32(&mut h, b.kind[i] as u32); hash_u32(&mut h, b.flags[i] as u32);
            hash_vec2(&mut h, b.pos(i)); hash_f32(&mut h, b.angle[i]);
            hash_vec2(&mut h, b.vel(i)); hash_f32(&mut h, b.w[i]); hash_f32(&mut h, b.sleep_timer[i]);
        }
        hash_u32(&mut h, self.pair_cache.len() as u32);
        for p in &self.pair_cache {
            hash_u32(&mut h, p.a); hash_u32(&mut h, p.b); hash_u32(&mut h, p.count as u32);
            for c in &p.points[..p.count as usize] {
                hash_u32(&mut h, c.id); hash_f32(&mut h, c.n_imp); hash_f32(&mut h, c.t_imp);
            }
        }
        h
    }

    pub fn step(&mut self, pool: &Pool, dt: f32) {
        let dt = clean_f32(dt, 0.0).clamp(0.0, 0.25);
        if dt <= 0.0 { return; }
        self.step_count = self.step_count.wrapping_add(1);
        self.events.clear(); self.hit_scratch.clear(); self.broken_joints.clear();

        let n = self.bodies.len();
        self.active.clear();
        for i in 0..n {
            if !self.bodies.alive[i] { continue; }
            self.bodies.dpx[i] = 0.0; self.bodies.dpy[i] = 0.0; self.bodies.da[i] = 0.0;
            let kin = self.bodies.kind[i] == BodyKind2D::Kinematic as u8;
            if (self.bodies.is_dynamic(i) && !self.bodies.is_asleep(i)) || kin {
                self.active.push(i as u32);
            }
        }
        let spec = self.settings.speculative_distance;
        for &bi in &self.active {
            let i = bi as usize;
            if let Some(sh) = self.shapes.get(self.bodies.shape[i].index as usize).and_then(|s| s.shape.as_ref()) {
                let bb = sh.world_bounds(self.bodies.pos(i), self.bodies.cos[i], self.bodies.sin[i]).grow(spec);
                self.tree.update(self.bodies.proxy[i], bb, self.bodies.vel(i) * dt);
            }
        }

        let al = self.active.len();
        if self.overlaps.len() < al { self.overlaps.resize_with(al, Vec::new); }
        let active_ref = &self.active;
        let tree_ref = &self.tree;
        let bodies_ref = &self.bodies;
        pool.slices(&mut self.overlaps[..al], 32, |start, chunk| {
            for (k, out) in chunk.iter_mut().enumerate() {
                out.clear();
                let bi = active_ref[start + k];
                let fat = tree_ref.fat_bounds(bodies_ref.proxy[bi as usize]);
                tree_ref.query_aabb(&fat, &mut |other| { if other != bi { out.push(other); } });
            }
        });

        self.pairs.clear();
        for (k, list) in self.overlaps[..al].iter().enumerate() {
            let bi = self.active[k];
            for &bj in list {
                let (a, b) = if bi < bj { (bi, bj) } else { (bj, bi) };
                if self.pair_allowed(a as usize, b as usize) { self.pairs.push((a, b)); }
            }
        }
        self.pairs.sort_unstable();
        self.pairs.dedup();

        std::mem::swap(&mut self.prev_cache, &mut self.pair_cache);
        self.pair_cache.clear(); self.constraints.clear();
        self.sleep_edges.clear(); self.wake_list.clear();

        let mut prev_i = 0usize;
        for &(a, b) in &self.pairs {
            while prev_i < self.prev_cache.len() && (self.prev_cache[prev_i].a, self.prev_cache[prev_i].b) < (a, b) {
                let old = &self.prev_cache[prev_i];
                if old.was_touching {
                    self.events.push(ContactEvent2D {
                        kind: ContactEventKind2D::End,
                        a: BodyId2D { index: old.a, gen: self.bodies.gen[old.a as usize] },
                        b: BodyId2D { index: old.b, gen: self.bodies.gen[old.b as usize] },
                        is_sensor: self.bodies.is_sensor(old.a as usize) || self.bodies.is_sensor(old.b as usize),
                        point: Vec2::ZERO, normal: Vec2::Y, speed: 0.0,
                    });
                }
                prev_i += 1;
            }
            let cached = if prev_i < self.prev_cache.len() && self.prev_cache[prev_i].a == a && self.prev_cache[prev_i].b == b {
                let c = self.prev_cache[prev_i].clone(); prev_i += 1; Some(c)
            } else { None };
            let (Some(sa), Some(sb)) = (
                self.shapes[self.bodies.shape[a as usize].index as usize].shape.as_ref(),
                self.shapes[self.bodies.shape[b as usize].index as usize].shape.as_ref(),
            ) else { continue };
            let sens = self.bodies.is_sensor(a as usize) || self.bodies.is_sensor(b as usize);
            let was = cached.as_ref().map(|c| c.was_touching).unwrap_or(false);
            self.ms.clear();
            collide_shapes_2d(
                sa, self.bodies.pos(a as usize), self.bodies.cos[a as usize], self.bodies.sin[a as usize],
                sb, self.bodies.pos(b as usize), self.bodies.cos[b as usize], self.bodies.sin[b as usize],
                spec, &mut self.ms,
            );
            let mut entry = CachedPair2D { a, b, was_touching: false, count: 0, points: [CachedContact2D::default(); 2] };
            let (mut touch, mut max_close, mut hp, mut hn, mut slot) = (false, 0.0f32, Vec2::ZERO, Vec2::Y, 0u8);
            let pi = self.pair_cache.len() as u32;
            for m in &self.ms {
                for cp in &m.points[..m.count] {
                    if cp.separation <= 0.002 { touch = true; }
                    if sens { continue; }
                    let warm = cached.as_ref().and_then(|o| o.points[..o.count as usize].iter().find(|p| p.id == cp.id));
                    let con = self.prep_constraint(a, b, pi, slot, m.normal, cp, warm);
                    if -con.vn0 > max_close { max_close = -con.vn0; hp = (cp.point_a + cp.point_b) * 0.5; hn = m.normal; }
                    if (entry.count as usize) < 2 {
                        entry.points[entry.count as usize] = CachedContact2D { id: cp.id, n_imp: con.n_imp, t_imp: con.t_imp };
                        entry.count += 1;
                    }
                    self.constraints.push(con);
                    slot = slot.saturating_add(1);
                }
            }
            entry.was_touching = touch;
            if touch {
                self.sleep_edges.push((a, b));
                if self.bodies.is_dynamic(a as usize) && self.bodies.is_asleep(a as usize) && self.bodies.vel(b as usize).length_squared() > 0.01 { self.wake_list.push(a); }
                if self.bodies.is_dynamic(b as usize) && self.bodies.is_asleep(b as usize) && self.bodies.vel(a as usize).length_squared() > 0.01 { self.wake_list.push(b); }
                if !was {
                    self.events.push(ContactEvent2D {
                        kind: ContactEventKind2D::Begin,
                        a: BodyId2D { index: a, gen: self.bodies.gen[a as usize] },
                        b: BodyId2D { index: b, gen: self.bodies.gen[b as usize] },
                        is_sensor: sens, point: hp, normal: hn, speed: max_close,
                    });
                }
                if !sens && max_close > self.settings.restitution_threshold {
                    self.hit_scratch.push(ContactEvent2D {
                        kind: ContactEventKind2D::Hit,
                        a: BodyId2D { index: a, gen: self.bodies.gen[a as usize] },
                        b: BodyId2D { index: b, gen: self.bodies.gen[b as usize] },
                        is_sensor: false, point: hp, normal: hn, speed: max_close,
                    });
                }
            } else if was {
                self.events.push(ContactEvent2D {
                    kind: ContactEventKind2D::End,
                    a: BodyId2D { index: a, gen: self.bodies.gen[a as usize] },
                    b: BodyId2D { index: b, gen: self.bodies.gen[b as usize] },
                    is_sensor: sens, point: Vec2::ZERO, normal: Vec2::Y, speed: 0.0,
                });
            }
            if touch || !self.ms.is_empty() { self.pair_cache.push(entry); }
        }
        while prev_i < self.prev_cache.len() {
            let old = &self.prev_cache[prev_i];
            let (ai, bi) = (old.a as usize, old.b as usize);
            if ai < n && bi < n && self.bodies.alive[ai] && self.bodies.alive[bi]
                && (!self.bodies.is_dynamic(ai) || self.bodies.is_asleep(ai))
                && (!self.bodies.is_dynamic(bi) || self.bodies.is_asleep(bi))
            {
                self.pair_cache.push(old.clone());
                if old.was_touching { self.sleep_edges.push((old.a, old.b)); }
            }
            prev_i += 1;
        }
        for &w in &self.wake_list {
            if self.bodies.is_asleep(w as usize) { self.bodies.wake(w as usize); self.active.push(w); }
        }
        self.active.sort_unstable(); self.active.dedup();
        self.events.extend_from_slice(&self.hit_scratch);
        for j in &self.joints {
            if j.alive && !j.broken && !matches!(j.kind, crate::joint::JointKind2D::Mouse { .. }) {
                self.sleep_edges.push((j.a.index, j.b.index));
            }
        }

        self.colorer.begin(n, self.constraints.len());
        for c in &self.constraints {
            self.colorer.assign(c.a, self.bodies.is_dynamic(c.a as usize), c.b, self.bodies.is_dynamic(c.b as usize));
        }
        self.colorer.finalize();
        self.blocks.clear();
        for c in 0..PARALLEL_COLORS {
            let r = self.colorer.color_range(c);
            let s = self.blocks.len();
            let cnt = pack_color(&self.constraints, &self.colorer.order[r], &mut self.blocks);
            self.ranges[c] = s..s + cnt;
        }

        self.warm_start();
        let subs = self.settings.sub_steps.max(1);
        let h = dt / subs as f32;
        let soft = SoftParams2D::soft(h, self.settings.contact_hertz, self.settings.contact_damping, self.settings.max_depenetration_speed);
        let relax = SoftParams2D::relax(h);
        let g = self.settings.gravity;
        for sub_i in 0..subs {
            for &bi in &self.active {
                let i = bi as usize;
                if !self.bodies.is_dynamic(i) || self.bodies.is_asleep(i) { continue; }
                let im = self.bodies.inv_mass[i];
                let gs = self.bodies.gravity_scale[i];
                self.bodies.vx[i] += (g.x * gs + self.bodies.fx[i] * im) * h;
                self.bodies.vy[i] += (g.y * gs + self.bodies.fy[i] * im) * h;
                self.bodies.w[i] += self.bodies.torque[i] * self.bodies.inv_inertia[i] * h;
                let ld = (1.0 / (1.0 + h * self.bodies.linear_damping[i])).clamp(0.0, 1.0);
                let ad = (1.0 / (1.0 + h * self.bodies.angular_damping[i])).clamp(0.0, 1.0);
                self.bodies.vx[i] *= ld; self.bodies.vy[i] *= ld; self.bodies.w[i] *= ad;
            }
            solve_joints_2d(&mut self.joints, &mut self.bodies, h, &mut self.broken_joints);
            self.solve_contacts(pool, soft, (sub_i & 1) == 1);
            self.solve_contacts(pool, soft, (sub_i & 1) == 0);
            for &bi in &self.active {
                let i = bi as usize;
                if self.bodies.is_asleep(i) || self.bodies.kind[i] == BodyKind2D::Static as u8 { continue; }
                self.bodies.px[i] += self.bodies.vx[i] * h;
                self.bodies.py[i] += self.bodies.vy[i] * h;
                self.bodies.angle[i] += self.bodies.w[i] * h;
                let (sn, cs) = sin_cos(self.bodies.angle[i]);
                self.bodies.sin[i] = sn; self.bodies.cos[i] = cs;
                self.bodies.dpx[i] += self.bodies.vx[i] * h;
                self.bodies.dpy[i] += self.bodies.vy[i] * h;
                self.bodies.da[i] += self.bodies.w[i] * h;
            }
        }
        for &bi in &self.active {
            let i = bi as usize;
            self.bodies.fx[i] = 0.0; self.bodies.fy[i] = 0.0; self.bodies.torque[i] = 0.0;
        }
        self.solve_contacts(pool, relax, true);
        for c in 0..PARALLEL_COLORS {
            let r = self.colorer.color_range(c);
            unpack_color(&self.blocks[self.ranges[c].clone()], &self.colorer.order[r], &mut self.constraints);
        }
        self.apply_restitution();
        for c in &self.constraints {
            let (pi, ps) = (c.pair_idx as usize, c.pt_slot as usize);
            if pi < self.pair_cache.len() && ps < self.pair_cache[pi].count as usize {
                self.pair_cache[pi].points[ps].n_imp = c.n_imp;
                self.pair_cache[pi].points[ps].t_imp = c.t_imp;
            }
        }
        if self.settings.enable_ccd { self.run_ccd(); }
        for &bi in &self.active {
            let i = bi as usize;
            if let Some(sh) = self.shapes.get(self.bodies.shape[i].index as usize).and_then(|s| s.shape.as_ref()) {
                let bb = sh.world_bounds(self.bodies.pos(i), self.bodies.cos[i], self.bodies.sin[i]);
                self.tree.update(self.bodies.proxy[i], bb, Vec2::ZERO);
            }
        }
        if self.settings.enable_sleeping {
            self.islands.update_sleeping(
                &mut self.bodies, &self.sleep_edges, dt,
                self.settings.sleep_linear_speed, self.settings.sleep_angular_speed, self.settings.sleep_time,
            );
        }
        self.events.sort_by(|x, y| {
            (x.a.index, x.b.index, x.kind as u8, x.is_sensor as u8)
                .cmp(&(y.a.index, y.b.index, y.kind as u8, y.is_sensor as u8))
        });
    }

    fn pair_allowed(&self, a: usize, b: usize) -> bool {
        let bs = &self.bodies;
        if !bs.alive[a] || !bs.alive[b] { return false; }
        if bs.kind[a] != BodyKind2D::Dynamic as u8 && bs.kind[b] != BodyKind2D::Dynamic as u8 { return false; }
        if bs.is_asleep(a) && (!bs.is_dynamic(b) || bs.is_asleep(b)) { return false; }
        if (bs.layer[a] & bs.mask[b]) == 0 || (bs.layer[b] & bs.mask[a]) == 0 { return false; }
        bs.ignore_group[a] == 0 || bs.ignore_group[a] != bs.ignore_group[b]
    }

    fn prep_constraint(
        &self, a: u32, b: u32, pi: u32, slot: u8, n: Vec2,
        cp: &crate::collide::ContactPoint2D, warm: Option<&CachedContact2D>,
    ) -> ContactConstraint2D {
        let (ai, bi) = (a as usize, b as usize);
        let mid = (cp.point_a + cp.point_b) * 0.5;
        let ra = mid - self.bodies.pos(ai); let rb = mid - self.bodies.pos(bi);
        let t = Vec2::new(-n.y, n.x);
        let rna = ra.cross(n); let rnb = rb.cross(n);
        let kn = self.bodies.inv_mass[ai] + self.bodies.inv_mass[bi]
            + rna * rna * self.bodies.inv_inertia[ai] + rnb * rnb * self.bodies.inv_inertia[bi];
        let rta = ra.cross(t); let rtb = rb.cross(t);
        let kt = self.bodies.inv_mass[ai] + self.bodies.inv_mass[bi]
            + rta * rta * self.bodies.inv_inertia[ai] + rtb * rtb * self.bodies.inv_inertia[bi];
        let vr = (self.bodies.vel(bi) + Vec2::new(-self.bodies.w[bi] * rb.y, self.bodies.w[bi] * rb.x))
            - (self.bodies.vel(ai) + Vec2::new(-self.bodies.w[ai] * ra.y, self.bodies.w[ai] * ra.x));
        let inv_subs = 1.0f32;
        let (ni, ti) = match warm { Some(w) => (w.n_imp * inv_subs, w.t_imp * inv_subs), None => (0.0, 0.0) };
        ContactConstraint2D {
            a, b, pair_idx: pi, pt_slot: slot, nx: n.x, ny: n.y,
            rax: ra.x, ray: ra.y, rbx: rb.x, rby: rb.y, sep0: cp.separation,
            n_mass: if kn > 1e-10 { 1.0 / kn } else { 0.0 },
            t_mass: if kt > 1e-10 { 1.0 / kt } else { 0.0 },
            friction: (self.bodies.friction[ai] * self.bodies.friction[bi]).sqrt(),
            restitution: fmax(self.bodies.restitution[ai], self.bodies.restitution[bi]),
            rolling_res: (self.bodies.rolling_res[ai] * self.bodies.rolling_res[bi]).sqrt(),
            vn0: vr.dot(n), n_imp: ni, t_imp: ti,
            surface_speed: self.bodies.surface_speed[bi] - self.bodies.surface_speed[ai],
        }
    }

    fn warm_start(&mut self) {
        for c in &self.constraints {
            if c.n_imp == 0.0 && c.t_imp == 0.0 { continue; }
            let (a, b) = (c.a as usize, c.b as usize);
            let (tx, ty) = (-c.ny, c.nx);
            let (px, py) = (c.nx * c.n_imp + tx * c.t_imp, c.ny * c.n_imp + ty * c.t_imp);
            let (ma, mb) = (self.bodies.inv_mass[a], self.bodies.inv_mass[b]);
            if ma > 0.0 {
                self.bodies.vx[a] -= px * ma; self.bodies.vy[a] -= py * ma;
                self.bodies.w[a] -= (c.rax * py - c.ray * px) * self.bodies.inv_inertia[a];
            }
            if mb > 0.0 {
                self.bodies.vx[b] += px * mb; self.bodies.vy[b] += py * mb;
                self.bodies.w[b] += (c.rbx * py - c.rby * px) * self.bodies.inv_inertia[b];
            }
        }
    }

    fn solve_contacts(&mut self, pool: &Pool, p: SoftParams2D, reverse: bool) {
        let view = BodyView2D {
            vx: self.bodies.vx.as_mut_ptr(), vy: self.bodies.vy.as_mut_ptr(), w: self.bodies.w.as_mut_ptr(),
            dpx: self.bodies.dpx.as_ptr(), dpy: self.bodies.dpy.as_ptr(), da: self.bodies.da.as_ptr(),
            im: self.bodies.inv_mass.as_ptr(), ii: self.bodies.inv_inertia.as_ptr(),
        };
        if reverse {
            for c in (0..PARALLEL_COLORS).rev() {
                let r = self.ranges[c].clone();
                if !r.is_empty() { solve_color_wide(pool, &mut self.blocks[r], &view, p); }
            }
        } else {
            for c in 0..PARALLEL_COLORS {
                let r = self.ranges[c].clone();
                if !r.is_empty() { solve_color_wide(pool, &mut self.blocks[r], &view, p); }
            }
        }
        let ov = self.colorer.color_range(OVERFLOW_COLOR);
        for &ci in &self.colorer.order[ov] { solve_scalar(&mut self.constraints[ci as usize], &view, p); }
    }

    fn apply_restitution(&mut self) {
        let thresh = self.settings.restitution_threshold;
        for c in &self.constraints {
            if c.restitution <= 0.0 || c.vn0 >= -thresh { continue; }
            let (a, b) = (c.a as usize, c.b as usize);
            let n = Vec2::new(c.nx, c.ny);
            let ra = Vec2::new(c.rax, c.ray); let rb = Vec2::new(c.rbx, c.rby);
            let vr = (self.bodies.vel(b) + Vec2::new(-self.bodies.w[b] * rb.y, self.bodies.w[b] * rb.x))
                - (self.bodies.vel(a) + Vec2::new(-self.bodies.w[a] * ra.y, self.bodies.w[a] * ra.x));
            let vn = vr.dot(n);
            let tgt = -c.restitution * c.vn0;
            if vn < tgt {
                let imp = n * ((tgt - vn) * c.n_mass);
                if self.bodies.inv_mass[a] > 0.0 {
                    self.bodies.vx[a] -= imp.x * self.bodies.inv_mass[a];
                    self.bodies.vy[a] -= imp.y * self.bodies.inv_mass[a];
                    self.bodies.w[a] -= ra.cross(imp) * self.bodies.inv_inertia[a];
                }
                if self.bodies.inv_mass[b] > 0.0 {
                    self.bodies.vx[b] += imp.x * self.bodies.inv_mass[b];
                    self.bodies.vy[b] += imp.y * self.bodies.inv_mass[b];
                    self.bodies.w[b] += rb.cross(imp) * self.bodies.inv_inertia[b];
                }
            }
        }
    }

    fn run_ccd(&mut self) {
        let active_len = self.active.len();
        let mut filter = crate::types::QueryFilter2D::default();
        filter.include_dynamic = false;
        for k in 0..active_len {
            let bi = self.active[k];
            let i = bi as usize;
            if !self.bodies.is_dynamic(i) || self.bodies.is_asleep(i) || !self.bodies.is_ccd(i) { continue; }
            let disp = Vec2::new(self.bodies.dpx[i], self.bodies.dpy[i]);
            let d_len = disp.length();
            if d_len < 1e-5 { continue; }
            let Some(sh) = self.shape(self.bodies.shape[i]).cloned() else { continue };
            let start = self.bodies.pos(i) - disp;
            filter.ignore_body = BodyId2D { index: bi, gen: self.bodies.gen[i] };
            if let Some(hit) = self.shape_cast(&sh, start, self.bodies.angle[i], disp, &filter) {
                let skin = (0.001 / d_len).min(hit.t);
                let p = start + disp * (hit.t - skin).max(0.0);
                self.bodies.px[i] = p.x; self.bodies.py[i] = p.y;
                let v = self.bodies.vel(i);
                let vn = v.dot(hit.normal);
                if vn < 0.0 {
                    let e = fmax(self.bodies.restitution[i], self.bodies.restitution[hit.body.index as usize]);
                    let nv = v - hit.normal * ((1.0 + e) * vn);
                    self.bodies.vx[i] = nv.x; self.bodies.vy[i] = nv.y;
                }
            }
        }
    }
}
