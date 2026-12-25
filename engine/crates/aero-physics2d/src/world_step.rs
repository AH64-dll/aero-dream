//! Per-step 2D simulation orchestration: broadphase, parallel NP, colouring, pinning, solve, sleep.

use crate::collide::collide_shapes_2d;
use crate::color::PARALLEL_COLORS;
use crate::solver_wide::{pack_color, unpack_color, ContactConstraint2D, SoftParams2D};
use crate::types::{clean_f32, BodyId2D, BodyKind2D, ContactEvent2D, ContactEventKind2D};
use crate::world::{CachedContact2D, CachedPair2D, World2D};
use crate::world_solve::prep_constraint_raw;
use aero_jobs::Pool;
use aero_math::{sin_cos, Vec2};

struct SyncMutPtr<T>(*mut T);
unsafe impl<T> Sync for SyncMutPtr<T> {}
unsafe impl<T> Send for SyncMutPtr<T> {}
impl<T> SyncMutPtr<T> {
    #[inline] fn get(&self) -> *mut T { self.0 }
}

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
            if !self.bodies.alive[i] { continue; }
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
        let ov_grain = if al >= 256 { 32 } else { 256 };
        pool.slices(&mut self.overlaps[..al], ov_grain, |start, chunk| {
            for (k, out) in chunk.iter_mut().enumerate() {
                out.clear();
                let bi = active_ref[start + k];
                let fat = tree_ref.fat_bounds(bodies_ref.proxy[bi as usize]);
                tree_ref.query_aabb(&fat, &mut |other| {
                    if other == bi { return; }
                    let oi = other as usize;
                    let other_act = (bodies_ref.is_dynamic(oi) && !bodies_ref.is_asleep(oi))
                        || bodies_ref.kind[oi] == BodyKind2D::Kinematic as u8;
                    if !other_act || bi < other {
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
        // Pairs are strictly unique because active-active pairs emit only for `bi < other`.
        self.pairs.sort_unstable();

        std::mem::swap(&mut self.prev_cache, &mut self.pair_cache);
        self.pair_cache.clear();
        self.constraints.clear();
        self.sleep_edges.clear();
        self.joint_edges.clear();
        self.wake_list.clear();

        // Match pairs against sorted previous cache once (O(N+M)).
        let pair_len = self.pairs.len();
        self.cand_prev.clear();
        self.cand_prev.resize(pair_len, -1);
        let mut pscan = 0usize;
        for (k, &(a, b)) in self.pairs.iter().enumerate() {
            while pscan < self.prev_cache.len()
                && (self.prev_cache[pscan].a, self.prev_cache[pscan].b) < (a, b)
            {
                pscan += 1;
            }
            if pscan < self.prev_cache.len()
                && self.prev_cache[pscan].a == a
                && self.prev_cache[pscan].b == b
            {
                self.cand_prev[k] = pscan as i32;
                pscan += 1;
            }
        }

        // Parallel narrowphase + constraint prep for convex-convex non-sensor pairs.
        self.narrow_ms.clear();
        self.narrow_ms.resize(pair_len, None);
        if self.narrow_cons.len() < pair_len {
            self.narrow_cons.resize(pair_len, [ContactConstraint2D::default(); 2]);
        }
        self.narrow_counts.clear();
        self.narrow_counts.resize(pair_len, 0);
        let pairs_ref = &self.pairs;
        let prev_idx_ref = &self.cand_prev;
        let prev_c_ref = &self.prev_cache;
        let shapes_ref = &self.shapes;
        let bodies_np = &self.bodies;
        let cons_ptr = SyncMutPtr(self.narrow_cons.as_mut_ptr());
        let cnt_ptr = SyncMutPtr(self.narrow_counts.as_mut_ptr());
        let np_grain = if pair_len >= 256 { 64 } else { 512 };
        pool.slices(&mut self.narrow_ms[..pair_len], np_grain, |start, chunk| {
            let mut local_ms = Vec::with_capacity(2);
            for (k, slot) in chunk.iter_mut().enumerate() {
                let idx = start + k;
                let (a, b) = pairs_ref[idx];
                let (ai, bi) = (a as usize, b as usize);
                let (Some(sa), Some(sb)) = (
                    shapes_ref[bodies_np.shape[ai].index as usize].shape.as_ref(),
                    shapes_ref[bodies_np.shape[bi].index as usize].shape.as_ref(),
                ) else { continue };
                if !sa.is_convex() || !sb.is_convex() { continue; }
                local_ms.clear();
                collide_shapes_2d(
                    sa, bodies_np.pos(ai), bodies_np.cos[ai], bodies_np.sin[ai],
                    sb, bodies_np.pos(bi), bodies_np.cos[bi], bodies_np.sin[bi],
                    spec, &mut local_ms,
                );
                let m_opt = local_ms.first().copied();
                *slot = m_opt;
                if let Some(m) = m_opt {
                    if !bodies_np.is_sensor(ai) && !bodies_np.is_sensor(bi) && m.count > 0 {
                        let pidx = prev_idx_ref[idx];
                        let cached = if pidx >= 0 { Some(&prev_c_ref[pidx as usize]) } else { None };
                        let out_c = unsafe { &mut *cons_ptr.get().add(idx) };
                        let cnt = m.count.min(2);
                        for ps in 0..cnt {
                            let cp = &m.points[ps];
                            let warm = cached.and_then(|o| {
                                o.points[..o.count as usize].iter().find(|p| p.id == cp.id)
                            });
                            out_c[ps] = prep_constraint_raw(
                                bodies_np, a, b, 0, ps as u8, m.normal, cp, warm,
                            );
                        }
                        unsafe { *cnt_ptr.get().add(idx) = cnt as u8; }
                    }
                }
            }
        });

        let mut prev_i = 0usize;
        for pi_cand in 0..pair_len {
            let (a, b) = self.pairs[pi_cand];
            while prev_i < self.prev_cache.len()
                && (self.prev_cache[prev_i].a, self.prev_cache[prev_i].b) < (a, b)
            {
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
                } else if old.was_touching {
                    let sens = self.bodies.is_sensor(ai) || self.bodies.is_sensor(bi);
                    self.events.push(ContactEvent2D {
                        kind: ContactEventKind2D::End,
                        a: BodyId2D { index: old.a, gen: self.bodies.gen[ai] },
                        b: BodyId2D { index: old.b, gen: self.bodies.gen[bi] },
                        is_sensor: sens, point: Vec2::ZERO, normal: Vec2::Y, speed: 0.0,
                    });
                }
                prev_i += 1;
            }
            let pidx = self.cand_prev[pi_cand];
            let cached = if pidx >= 0 {
                prev_i = pidx as usize + 1;
                Some(&self.prev_cache[pidx as usize])
            } else {
                None
            };
            let (ai, bi) = (a as usize, b as usize);
            let (Some(sa), Some(sb)) = (
                self.shapes[self.bodies.shape[ai].index as usize].shape.as_ref(),
                self.shapes[self.bodies.shape[bi].index as usize].shape.as_ref(),
            ) else { continue };
            let sens = self.bodies.is_sensor(ai) || self.bodies.is_sensor(bi);
            let was = cached.map(|c| c.was_touching).unwrap_or(false);
            let use_pre = sa.is_convex() && sb.is_convex();
            self.ms.clear();
            if use_pre {
                if let Some(m) = self.narrow_ms[pi_cand] { self.ms.push(m); }
            } else {
                collide_shapes_2d(
                    sa, self.bodies.pos(ai), self.bodies.cos[ai], self.bodies.sin[ai],
                    sb, self.bodies.pos(bi), self.bodies.cos[bi], self.bodies.sin[bi],
                    spec, &mut self.ms,
                );
            }
            let mut entry = CachedPair2D {
                a, b, was_touching: false, count: 0, points: [CachedContact2D::default(); 2],
            };
            let mut touch = false;
            let mut max_close = 0.0f32;
            let mut hp = Vec2::ZERO;
            let mut hn = Vec2::Y;
            let mut slot = 0u8;
            let pi = self.pair_cache.len() as u32;
            let pre_cnt = self.narrow_counts[pi_cand];
            for m in &self.ms {
                for cp in &m.points[..m.count] {
                    if cp.separation <= 0.002 { touch = true; }
                    if sens { continue; }
                    let mut con = if use_pre && slot < pre_cnt {
                        let mut c = self.narrow_cons[pi_cand][slot as usize];
                        c.pair_idx = pi;
                        c
                    } else {
                        let warm = cached.and_then(|o| {
                            o.points[..o.count as usize].iter().find(|p| p.id == cp.id)
                        });
                        prep_constraint_raw(&self.bodies, a, b, pi, slot, m.normal, cp, warm)
                    };
                    con.pair_idx = pi;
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
                if self.bodies.is_dynamic(ai) && self.bodies.is_asleep(ai)
                    && self.bodies.vel(bi).length_squared() > 0.01
                {
                    self.wake_list.push(a);
                }
                if self.bodies.is_dynamic(bi) && self.bodies.is_asleep(bi)
                    && self.bodies.vel(ai).length_squared() > 0.01
                {
                    self.wake_list.push(b);
                }
                if !was {
                    self.events.push(ContactEvent2D {
                        kind: ContactEventKind2D::Begin,
                        a: BodyId2D { index: a, gen: self.bodies.gen[ai] },
                        b: BodyId2D { index: b, gen: self.bodies.gen[bi] },
                        is_sensor: sens, point: hp, normal: hn, speed: max_close,
                    });
                }
                if !sens && max_close > self.settings.restitution_threshold {
                    self.hit_scratch.push(ContactEvent2D {
                        kind: ContactEventKind2D::Hit,
                        a: BodyId2D { index: a, gen: self.bodies.gen[ai] },
                        b: BodyId2D { index: b, gen: self.bodies.gen[bi] },
                        is_sensor: false, point: hp, normal: hn, speed: max_close,
                    });
                }
            } else if was {
                self.events.push(ContactEvent2D {
                    kind: ContactEventKind2D::End,
                    a: BodyId2D { index: a, gen: self.bodies.gen[ai] },
                    b: BodyId2D { index: b, gen: self.bodies.gen[bi] },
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
                self.joint_edges.push((j.a.index, j.b.index));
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
        self.pin_asleep_in_contacts();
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
        for j in &mut self.joints {
            j.accum_lin_vec = Vec2::ZERO;
            j.accum_ang = 0.0;
        }
        self.joint_par.gather(&self.joints, &self.bodies);
        let has_joints_2d = !self.joint_par.is_empty();
        if has_joints_2d {
            self.joint_par.moved(pool, &self.joints, &mut self.bodies, false);
        }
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
                self.bodies.vx[i] *= ld;
                self.bodies.vy[i] *= ld;
                self.bodies.w[i] *= ad;
            }
            if has_joints_2d {
                self.joint_par.solve(pool, &mut self.joints, &mut self.bodies, h);
            }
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
            if has_joints_2d {
                self.joint_par.moved(pool, &self.joints, &mut self.bodies, true);
            }
        }
        if has_joints_2d {
            self.joint_par.break_some(&mut self.joints, &mut self.bodies, dt, &mut self.broken_joints);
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
        self.unpin_asleep();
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
                &mut self.bodies, &self.sleep_edges, &self.joint_edges, dt,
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
