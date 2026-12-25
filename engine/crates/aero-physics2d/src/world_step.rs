//! Per-step 2D simulation orchestration: broadphase, manifolds, colouring, solver, CCD, sleep.

use crate::collide::collide_shapes_2d;
use crate::color::PARALLEL_COLORS;
use crate::joint::solve_joints_2d;
use crate::solver_wide::{pack_color, unpack_color, SoftParams2D};
use crate::types::{
    clean_f32, BodyId2D, BodyKind2D, ContactEvent2D, ContactEventKind2D,
};
use crate::world::{CachedContact2D, CachedPair2D, World2D};
use aero_jobs::Pool;
use aero_math::{sin_cos, Vec2};

impl World2D {
    pub fn step(&mut self, pool: &Pool, dt: f32) {
        let dt = clean_f32(dt, 0.0).clamp(0.0, 0.25);
        if dt <= 0.0 {
            return;
        }
        self.step_count = self.step_count.wrapping_add(1);
        self.events.clear();
        self.hit_scratch.clear();
        self.broken_joints.clear();

        let n = self.bodies.len();
        self.active.clear();
        for i in 0..n {
            if !self.bodies.alive[i] {
                continue;
            }
            self.bodies.dpx[i] = 0.0;
            self.bodies.dpy[i] = 0.0;
            self.bodies.da[i] = 0.0;
            let kin = self.bodies.kind[i] == BodyKind2D::Kinematic as u8;
            if (self.bodies.is_dynamic(i) && !self.bodies.is_asleep(i)) || kin {
                self.active.push(i as u32);
            }
        }
        let spec = self.settings.speculative_distance;
        for &bi in &self.active {
            let i = bi as usize;
            let si = self.bodies.shape[i].index as usize;
            if let Some(sh) = self.shapes.get(si).and_then(|s| s.shape.as_ref()) {
                let bb = sh
                    .world_bounds(self.bodies.pos(i), self.bodies.cos[i], self.bodies.sin[i])
                    .grow(spec);
                self.tree.update(self.bodies.proxy[i], bb, self.bodies.vel(i) * dt);
            }
        }

        let al = self.active.len();
        if self.overlaps.len() < al {
            self.overlaps.resize_with(al, Vec::new);
        }
        let active_ref = &self.active;
        let tree_ref = &self.tree;
        let bodies_ref = &self.bodies;
        pool.slices(&mut self.overlaps[..al], 32, |start, chunk| {
            for (k, out) in chunk.iter_mut().enumerate() {
                out.clear();
                let bi = active_ref[start + k];
                let fat = tree_ref.fat_bounds(bodies_ref.proxy[bi as usize]);
                tree_ref.query_aabb(&fat, &mut |other| {
                    if other != bi {
                        out.push(other);
                    }
                });
            }
        });

        self.pairs.clear();
        for (k, list) in self.overlaps[..al].iter().enumerate() {
            let bi = self.active[k];
            for &bj in list {
                let (a, b) = if bi < bj { (bi, bj) } else { (bj, bi) };
                if self.pair_allowed(a as usize, b as usize) {
                    self.pairs.push((a, b));
                }
            }
        }
        self.pairs.sort_unstable();
        self.pairs.dedup();

        std::mem::swap(&mut self.prev_cache, &mut self.pair_cache);
        self.pair_cache.clear();
        self.constraints.clear();
        self.sleep_edges.clear();
        self.wake_list.clear();

        let mut prev_i = 0usize;
        for &(a, b) in &self.pairs {
            while prev_i < self.prev_cache.len()
                && (self.prev_cache[prev_i].a, self.prev_cache[prev_i].b) < (a, b)
            {
                let old = &self.prev_cache[prev_i];
                if old.was_touching {
                    let sens = self.bodies.is_sensor(old.a as usize)
                        || self.bodies.is_sensor(old.b as usize);
                    self.events.push(ContactEvent2D {
                        kind: ContactEventKind2D::End,
                        a: BodyId2D { index: old.a, gen: self.bodies.gen[old.a as usize] },
                        b: BodyId2D { index: old.b, gen: self.bodies.gen[old.b as usize] },
                        is_sensor: sens,
                        point: Vec2::ZERO,
                        normal: Vec2::Y,
                        speed: 0.0,
                    });
                }
                prev_i += 1;
            }
            let cached = if prev_i < self.prev_cache.len()
                && self.prev_cache[prev_i].a == a
                && self.prev_cache[prev_i].b == b
            {
                let c = self.prev_cache[prev_i].clone();
                prev_i += 1;
                Some(c)
            } else {
                None
            };
            let (Some(sa), Some(sb)) = (
                self.shapes[self.bodies.shape[a as usize].index as usize].shape.as_ref(),
                self.shapes[self.bodies.shape[b as usize].index as usize].shape.as_ref(),
            ) else {
                continue;
            };
            let sens = self.bodies.is_sensor(a as usize) || self.bodies.is_sensor(b as usize);
            let was = cached.as_ref().map(|c| c.was_touching).unwrap_or(false);
            self.ms.clear();
            collide_shapes_2d(
                sa, self.bodies.pos(a as usize), self.bodies.cos[a as usize],
                self.bodies.sin[a as usize],
                sb, self.bodies.pos(b as usize), self.bodies.cos[b as usize],
                self.bodies.sin[b as usize],
                spec, &mut self.ms,
            );
            let mut entry = CachedPair2D {
                a, b, was_touching: false, count: 0, points: [CachedContact2D::default(); 2],
            };
            let mut touch = false;
            let mut max_close = 0.0f32;
            let mut hp = Vec2::ZERO;
            let mut hn = Vec2::Y;
            let mut slot = 0u8;
            let pi = self.pair_cache.len() as u32;
            for m in &self.ms {
                for cp in &m.points[..m.count] {
                    if cp.separation <= 0.002 {
                        touch = true;
                    }
                    if sens {
                        continue;
                    }
                    let warm = cached.as_ref().and_then(|o| {
                        o.points[..o.count as usize].iter().find(|p| p.id == cp.id)
                    });
                    let con = self.prep_constraint(a, b, pi, slot, m.normal, cp, warm);
                    if -con.vn0 > max_close {
                        max_close = -con.vn0;
                        hp = (cp.point_a + cp.point_b) * 0.5;
                        hn = m.normal;
                    }
                    if (entry.count as usize) < 2 {
                        entry.points[entry.count as usize] =
                            CachedContact2D { id: cp.id, n_imp: con.n_imp, t_imp: con.t_imp };
                        entry.count += 1;
                    }
                    self.constraints.push(con);
                    slot = slot.saturating_add(1);
                }
            }
            entry.was_touching = touch;
            if touch {
                self.sleep_edges.push((a, b));
                if self.bodies.is_dynamic(a as usize)
                    && self.bodies.is_asleep(a as usize)
                    && self.bodies.vel(b as usize).length_squared() > 0.01
                {
                    self.wake_list.push(a);
                }
                if self.bodies.is_dynamic(b as usize)
                    && self.bodies.is_asleep(b as usize)
                    && self.bodies.vel(a as usize).length_squared() > 0.01
                {
                    self.wake_list.push(b);
                }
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
            if touch || !self.ms.is_empty() {
                self.pair_cache.push(entry);
            }
        }
        while prev_i < self.prev_cache.len() {
            let old = &self.prev_cache[prev_i];
            let (ai, bi) = (old.a as usize, old.b as usize);
            if ai < n && bi < n && self.bodies.alive[ai] && self.bodies.alive[bi]
                && (!self.bodies.is_dynamic(ai) || self.bodies.is_asleep(ai))
                && (!self.bodies.is_dynamic(bi) || self.bodies.is_asleep(bi))
            {
                self.pair_cache.push(old.clone());
                if old.was_touching {
                    self.sleep_edges.push((old.a, old.b));
                }
            }
            prev_i += 1;
        }
        for &w in &self.wake_list {
            if self.bodies.is_asleep(w as usize) {
                self.bodies.wake(w as usize);
                self.active.push(w);
            }
        }
        self.active.sort_unstable();
        self.active.dedup();
        self.events.extend_from_slice(&self.hit_scratch);
        for j in &self.joints {
            if j.alive && !j.broken && !matches!(j.kind, crate::joint::JointKind2D::Mouse { .. }) {
                self.sleep_edges.push((j.a.index, j.b.index));
            }
        }

        self.colorer.begin(n, self.constraints.len());
        for c in &self.constraints {
            self.colorer.assign(
                c.a, self.bodies.is_dynamic(c.a as usize),
                c.b, self.bodies.is_dynamic(c.b as usize),
            );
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
        let soft = SoftParams2D::soft(
            h, self.settings.contact_hertz, self.settings.contact_damping,
            self.settings.max_depenetration_speed,
        );
        let relax = SoftParams2D::relax(h);
        let g = self.settings.gravity;
        for sub_i in 0..subs {
            for &bi in &self.active {
                let i = bi as usize;
                if !self.bodies.is_dynamic(i) || self.bodies.is_asleep(i) {
                    continue;
                }
                let im = self.bodies.inv_mass[i];
                let gs = self.bodies.gravity_scale[i];
                self.bodies.vx[i] += (g.x * gs + self.bodies.fx[i] * im) * h;
                self.bodies.vy[i] += (g.y * gs + self.bodies.fy[i] * im) * h;
                self.bodies.w[i] += self.bodies.torque[i] * self.bodies.inv_inertia[i] * h;
                let ld = (1.0 / (1.0 + h * self.bodies.linear_damping[i])).clamp(0.0, 1.0);
                let ad = (1.0 / (1.0 + h * self.bodies.angular_damping[i])).clamp(0.0, 1.0);
                self.bodies.vx[i] *= ld;
                self.bodies.vy[i] *= ld;
                self.bodies.w[i] *= ad;
            }
            solve_joints_2d(&mut self.joints, &mut self.bodies, h, &mut self.broken_joints);
            self.solve_contacts(pool, soft, (sub_i & 1) == 1);
            self.solve_contacts(pool, soft, (sub_i & 1) == 0);
            for &bi in &self.active {
                let i = bi as usize;
                if self.bodies.is_asleep(i) || self.bodies.kind[i] == BodyKind2D::Static as u8 {
                    continue;
                }
                self.bodies.px[i] += self.bodies.vx[i] * h;
                self.bodies.py[i] += self.bodies.vy[i] * h;
                self.bodies.angle[i] += self.bodies.w[i] * h;
                let (sn, cs) = sin_cos(self.bodies.angle[i]);
                self.bodies.sin[i] = sn;
                self.bodies.cos[i] = cs;
                self.bodies.dpx[i] += self.bodies.vx[i] * h;
                self.bodies.dpy[i] += self.bodies.vy[i] * h;
                self.bodies.da[i] += self.bodies.w[i] * h;
            }
        }
        for &bi in &self.active {
            let i = bi as usize;
            self.bodies.fx[i] = 0.0;
            self.bodies.fy[i] = 0.0;
            self.bodies.torque[i] = 0.0;
        }
        self.solve_contacts(pool, relax, true);
        for c in 0..PARALLEL_COLORS {
            let r = self.colorer.color_range(c);
            let br = self.ranges[c].clone();
            unpack_color(&self.blocks[br], &self.colorer.order[r], &mut self.constraints);
        }
        self.apply_restitution();
        for c in &self.constraints {
            let (pi, ps) = (c.pair_idx as usize, c.pt_slot as usize);
            if pi < self.pair_cache.len() && ps < self.pair_cache[pi].count as usize {
                self.pair_cache[pi].points[ps].n_imp = c.n_imp;
                self.pair_cache[pi].points[ps].t_imp = c.t_imp;
            }
        }
        if self.settings.enable_ccd {
            self.run_ccd();
        }
        for &bi in &self.active {
            let i = bi as usize;
            let si = self.bodies.shape[i].index as usize;
            if let Some(sh) = self.shapes.get(si).and_then(|s| s.shape.as_ref()) {
                let bb = sh.world_bounds(
                    self.bodies.pos(i), self.bodies.cos[i], self.bodies.sin[i],
                );
                self.tree.update(self.bodies.proxy[i], bb, Vec2::ZERO);
            }
        }
        if self.settings.enable_sleeping {
            self.islands.update_sleeping(
                &mut self.bodies, &self.sleep_edges, dt,
                self.settings.sleep_linear_speed, self.settings.sleep_angular_speed,
                self.settings.sleep_time,
            );
        }
        self.events.sort_by(|x, y| {
            (x.a.index, x.b.index, x.kind as u8, x.is_sensor as u8)
                .cmp(&(y.a.index, y.b.index, y.kind as u8, y.is_sensor as u8))
        });
    }
}
