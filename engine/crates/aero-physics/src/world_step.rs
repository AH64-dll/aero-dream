//! Per-step orchestration: SAP broadphase, pose-cached narrowphase, colouring, solve, sleep.

use crate::collide::{collide_shapes, ContactPoint, Manifold};
use crate::color::{OVERFLOW_COLOR, PARALLEL_COLORS};
use crate::joint::{solve_joints, JointKind};
use crate::solver_wide::{pack_color_into, SoftParams, WideManifold8};
use crate::types::{clean_f32, BodyKind, StepTimings};
use crate::world::World;
use aero_jobs::Pool;
use aero_math::{Aabb, Vec3};
use std::time::Instant;


impl World {
    /// Advances the simulation by `dt` seconds. Bit-identical for any thread count.
    pub fn step(&mut self, pool: &Pool, dt: f32) {
        let _ = self.step_timed(pool, dt);
    }

    /// Advances the simulation by `dt` seconds and returns per-phase millisecond timings.
    pub fn step_timed(&mut self, pool: &Pool, dt: f32) -> StepTimings {
        let t_total = Instant::now();
        let mut tim = StepTimings::default();
        let dt = clean_f32(dt, 0.0).clamp(0.0, 0.25);
        if dt <= 0.0 {
            return tim;
        }
        self.step_count = self.step_count.wrapping_add(1);
        self.events.clear();
        self.hit_events_scratch.clear();
        self.broken_joints.clear();

        let n = self.bodies.len();
        self.active_bodies.clear();
        self.active_flags.clear();
        self.active_flags.resize(n, false);
        self.sap_bounds.resize(n, Aabb::EMPTY);
        self.sap_known.resize(n, u32::MAX);
        let spec = self.settings.speculative_distance;

        for i in 0..n {
            if !self.bodies.alive[i] { continue; }
            let awake_dyn = self.bodies.is_dynamic(i) && !self.bodies.is_asleep(i);
            let is_kin = self.bodies.kind[i] == BodyKind::Kinematic as u8;
            if awake_dyn || is_kin {
                self.bodies.dpx[i] = 0.0; self.bodies.dpy[i] = 0.0; self.bodies.dpz[i] = 0.0;
                self.bodies.dqx[i] = 0.0; self.bodies.dqy[i] = 0.0; self.bodies.dqz[i] = 0.0;
                self.bodies.pvx[i] = 0.0; self.bodies.pvy[i] = 0.0; self.bodies.pvz[i] = 0.0;
                self.bodies.pwx[i] = 0.0; self.bodies.pwy[i] = 0.0; self.bodies.pwz[i] = 0.0;
                if awake_dyn { self.bodies.update_world_inertia(i); }
                self.active_bodies.push(i as u32);
                self.active_flags[i] = true;
            }
        }

        let has_mouse = self.joints.iter().any(|j| {
            j.alive && !j.broken && matches!(j.kind, JointKind::Mouse { .. })
        });
        if self.active_bodies.is_empty() && !has_mouse {
            tim.total_ms = t_total.elapsed().as_secs_f64() * 1000.0;
            return tim;
        }

        // 1. Broadphase: tight AABBs (grown by speculative distance + motion) into parallel SAP.
        let t_bp = Instant::now();
        let active_len = self.active_bodies.len();
        let _ = active_len;
        for i in 0..n {
            if !self.bodies.alive[i] { continue; }
            // Most bodies lie still in most steps.
            let still = !self.active_flags[i];
            if still && self.sap_known[i] == self.bodies.gen[i] {
                continue;
            }
            self.sap_known[i] = if still { self.bodies.gen[i] } else { u32::MAX };
            let si = self.bodies.shape[i];
            if let Some(shape) = self.shapes.get(si.index as usize).and_then(|s| s.shape.as_ref()) {
                let mut bb = shape.world_bounds(self.bodies.pos(i), self.bodies.rot(i)).grow(spec);
                if self.active_flags[i] {
                    let dx = self.bodies.vx[i] * dt;
                    let dy = self.bodies.vy[i] * dt;
                    let dz = self.bodies.vz[i] * dt;
                    if dx < 0.0 { bb.min.x += dx; } else { bb.max.x += dx; }
                    if dy < 0.0 { bb.min.y += dy; } else { bb.max.y += dy; }
                    if dz < 0.0 { bb.min.z += dz; } else { bb.max.z += dz; }
                }
                self.sap_bounds[i] = bb;
            }
        }
        self.sap.collect_pairs(
            pool,
            &self.bodies.alive,
            &self.active_flags,
            &self.sap_bounds,
            &mut self.candidate_pairs,
        );
        let mut keep_p = 0usize;
        for idx in 0..self.candidate_pairs.len() {
            let (a, b) = self.candidate_pairs[idx];
            if self.pair_allowed(a as usize, b as usize) {
                self.candidate_pairs[keep_p] = (a, b);
                keep_p += 1;
            }
        }
        self.candidate_pairs.truncate(keep_p);
        tim.broadphase_ms = t_bp.elapsed().as_secs_f64() * 1000.0;

        // 2. Match candidate pairs against previous cache (O(N+M) sorted scan) to tag reusable pairs.
        let t_pc = Instant::now();
        std::mem::swap(&mut self.prev_cache, &mut self.pair_cache);
        std::mem::swap(&mut self.prev_poses, &mut self.pair_poses);
        self.pair_cache.clear();
        self.pair_poses.clear();
        self.constraints.clear();
        self.wake_list.clear();
        self.sleep_edges.clear();
        self.joint_edges.clear();

        let pair_len = self.candidate_pairs.len();
        self.cand_reuse.clear();
        self.cand_reuse.resize(pair_len, -1);
        self.cand_prev.clear();
        self.cand_prev.resize(pair_len, -1);
        let mut prev_scan = 0usize;
        let mut reused = 0usize;
        for (k, &(a, b)) in self.candidate_pairs.iter().enumerate() {
            while prev_scan < self.prev_cache.len()
                && (self.prev_cache[prev_scan].a, self.prev_cache[prev_scan].b) < (a, b)
            {
                prev_scan += 1;
            }
            if prev_scan < self.prev_cache.len()
                && self.prev_cache[prev_scan].a == a
                && self.prev_cache[prev_scan].b == b
            {
                self.cand_prev[k] = prev_scan as i32;
                let old_c = self.prev_cache[prev_scan];
                let old_p = self.prev_poses[prev_scan];
                let (ai, bi) = (a as usize, b as usize);
                if old_c.count > 0 && self.can_reuse_pose(ai, bi, &old_p) {
                    self.cand_reuse[k] = prev_scan as i32;
                    reused += 1;
                }
                prev_scan += 1;
            }
        }
        tim.pairs_tested = pair_len;
        tim.pairs_reused = reused;
        tim.pair_cache_ms = t_pc.elapsed().as_secs_f64() * 1000.0;

        // 3. Parallel narrowphase and constraint preparation for convex-convex pairs.
        let t_np = Instant::now();
        self.narrow_results.clear();
        self.narrow_results.resize(pair_len, None);
        if self.narrow_cons.len() < pair_len {
            self.narrow_cons.resize(pair_len, [crate::solver_wide::ContactConstraint::default(); 4]);
        }
        self.narrow_con_counts.clear();
        self.narrow_con_counts.resize(pair_len, 0);
        let pairs_ref = &self.candidate_pairs;
        let reuse_ref = &self.cand_reuse;
        let prev_idx_ref = &self.cand_prev;
        let prev_c_ref = &self.prev_cache;
        let prev_p_ref = &self.prev_poses;
        let shapes_ref = &self.shapes;
        let bodies_np = &self.bodies;
        let cons_ptr = SyncMutPtr(self.narrow_cons.as_mut_ptr());
        let cnt_ptr = SyncMutPtr(self.narrow_con_counts.as_mut_ptr());
        let grain_np = if pair_len >= 512 { 64 } else { 1024 };
        pool.slices(&mut self.narrow_results[..pair_len], grain_np, |start, chunk| {
            let mut local_ms = Vec::with_capacity(2);
            for (k, slot) in chunk.iter_mut().enumerate() {
                let idx = start + k;
                let (a, b) = pairs_ref[idx];
                let (ai, bi) = (a as usize, b as usize);
                let (Some(sa), Some(sb)) = (
                    shapes_ref[bodies_np.shape[ai].index as usize].shape.as_ref(),
                    shapes_ref[bodies_np.shape[bi].index as usize].shape.as_ref(),
                ) else { continue };
                if !sa.is_convex() || !sb.is_convex() {
                    continue;
                }
                let r_idx = reuse_ref[idx];
                let m_opt = if r_idx >= 0 {
                    let old_c = prev_c_ref[r_idx as usize];
                    let old_p = prev_p_ref[r_idx as usize];
                    let (pa, ra) = (bodies_np.pos(ai), bodies_np.rot(ai));
                    let (pb, rb) = (bodies_np.pos(bi), bodies_np.rot(bi));
                    let empty_cp = ContactPoint {
                        point_a: Vec3::ZERO, point_b: Vec3::ZERO, separation: 0.0, id: 0,
                    };
                    let mut m = Manifold {
                        normal: (ra * old_p.local_normal).normalize_or(Vec3::Y),
                        count: old_c.count as usize,
                        points: [empty_cp; 4],
                    };
                    for pi in 0..m.count {
                        let wa = pa + ra * old_p.local_a[pi];
                        let wb = pb + rb * old_p.local_b[pi];
                        m.points[pi] = ContactPoint {
                            point_a: wa,
                            point_b: wb,
                            separation: (wb - wa).dot(m.normal),
                            id: old_c.points[pi].id,
                        };
                    }
                    Some(m)
                } else {
                    local_ms.clear();
                    collide_shapes(
                        sa, bodies_np.pos(ai), bodies_np.rot(ai),
                        sb, bodies_np.pos(bi), bodies_np.rot(bi),
                        spec, &mut local_ms,
                    );
                    local_ms.first().copied()
                };
                *slot = m_opt;
                if let Some(m) = m_opt {
                    if !bodies_np.is_sensor(ai) && !bodies_np.is_sensor(bi) && m.count > 0 {
                        let pidx = prev_idx_ref[idx];
                        let cached = if pidx >= 0 { Some(&prev_c_ref[pidx as usize]) } else { None };
                        let out_c = unsafe { &mut *cons_ptr.get().add(idx) };
                        for ps in 0..m.count.min(4) {
                            let cp = &m.points[ps];
                            let warm = cached.and_then(|old| {
                                old.points[..old.count as usize].iter().find(|p| p.id == cp.id)
                            });
                            out_c[ps] = crate::world_solve::prepare_constraint_raw(
                                bodies_np, a, b, 0, ps as u8, m.normal, cp, warm,
                            );
                        }
                        unsafe { *cnt_ptr.get().add(idx) = m.count.min(4) as u8; }
                    }
                }
            }
        });
        // Meshes and bodies of many parts can touch in many places at once.
        self.wide_pairs.clear();
        for (k, &(a, b)) in self.candidate_pairs.iter().enumerate() {
            let convex = |i: u32| {
                let shape = self.shapes[self.bodies.shape[i as usize].index as usize].shape.as_ref();
                shape.is_none_or(|s| s.is_convex())
            };
            if !convex(a) || !convex(b) {
                self.wide_pairs.push(k as u32);
            }
        }
        if self.wide_results.len() < self.wide_pairs.len() {
            self.wide_results.resize_with(self.wide_pairs.len(), Vec::new);
        }
        let (wide, pairs, shapes, bodies) = (&self.wide_pairs, &self.candidate_pairs, &self.shapes, &self.bodies);
        let count = wide.len();
        pool.slices(&mut self.wide_results[..count], 4, |start, chunk| {
            for (k, out) in chunk.iter_mut().enumerate() {
                out.clear();
                let (a, b) = pairs[wide[start + k] as usize];
                let (a, b) = (a as usize, b as usize);
                let of = |i: usize| shapes[bodies.shape[i].index as usize].shape.as_ref();
                if let (Some(sa), Some(sb)) = (of(a), of(b)) {
                    collide_shapes(sa, bodies.pos(a), bodies.rot(a), sb, bodies.pos(b), bodies.rot(b), spec, out);
                }
            }
        });
        tim.narrowphase_ms = t_np.elapsed().as_secs_f64() * 1000.0;

        // 4. Two-pointer merge building `pair_cache` and `pair_poses` in sorted order (no re-sort!).
        let t_pc2 = Instant::now();
        self.manifold_groups.clear();
        self.group_color_hints.clear();
        self.group_pair_idx.clear();
        let mut prev_i = 0usize;
        let mut wide_i = 0usize;
        for pi_cand in 0..self.candidate_pairs.len() {
            let (a, b) = self.candidate_pairs[pi_cand];
            while prev_i < self.prev_cache.len()
                && (self.prev_cache[prev_i].a, self.prev_cache[prev_i].b) < (a, b)
            {
                self.drain_prev_pair(prev_i);
                prev_i += 1;
            }
            let cached = if prev_i < self.prev_cache.len()
                && self.prev_cache[prev_i].a == a && self.prev_cache[prev_i].b == b
            {
                let c = self.prev_cache[prev_i];
                prev_i += 1;
                Some(c)
            } else {
                None
            };
            let mut wide = None;
            if self.wide_pairs.get(wide_i) == Some(&(pi_cand as u32)) {
                wide = Some(wide_i);
                wide_i += 1;
            }
            self.process_candidate_pair(pi_cand, a, b, wide, cached);
        }
        while prev_i < self.prev_cache.len() {
            self.drain_prev_pair(prev_i);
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
        for j in &self.joints {
            if j.alive && !j.broken && !matches!(j.kind, JointKind::Mouse { .. }) {
                self.joint_edges.push((j.a.index, j.b.index));
            }
        }
        tim.pair_cache_ms += t_pc2.elapsed().as_secs_f64() * 1000.0;

        // 5. Persistent graph colouring + parallel block packing.
        let t_col = Instant::now();
        let group_count = self.manifold_groups.len();
        self.colorer.begin(n, group_count);
        for gi in 0..group_count {
            let g = self.manifold_groups[gi];
            let da = self.bodies.is_dynamic(g.a as usize);
            let db = self.bodies.is_dynamic(g.b as usize);
            self.colorer.try_keep(gi as u32, g.a, da, g.b, db, OVERFLOW_COLOR as u8);
        }
        self.colorer.assign_queued();
        self.colorer.finalize();
        for gi in 0..group_count {
            let col = self.colorer.assigned[gi];
            let pi = self.group_pair_idx[gi] as usize;
            if pi < self.pair_cache.len() {
                self.pair_cache[pi].color = col;
            }
        }
        // Pin asleep bodies participating in active boundary pairs before packing wide blocks.
        self.pin_asleep_in_contacts();
        let mut total_blocks = 0usize;
        for c in 0..PARALLEL_COLORS {
            let len = self.colorer.color_range(c).len();
            let blocks_c = (len + 7) / 8;
            self.color_block_ranges[c] = total_blocks..total_blocks + blocks_c;
            total_blocks += blocks_c;
        }
        if self.wide_blocks.len() < total_blocks {
            self.wide_blocks.resize(total_blocks, WideManifold8::default());
        }
        let groups_ref = &self.manifold_groups;
        let cons_ref = &self.constraints;
        let order_ref = &self.colorer.order;
        for c in 0..PARALLEL_COLORS {
            let r = self.colorer.color_range(c);
            let br = self.color_block_ranges[c].clone();
            if br.is_empty() { continue; }
            if br.len() >= 24 {
                let dst = &mut self.wide_blocks[br];
                pool.slices(dst, 8, |start_b, chunk| {
                    let lo = r.start + start_b * 8;
                    let hi = (lo + chunk.len() * 8).min(r.end);
                    pack_color_into(groups_ref, cons_ref, &order_ref[lo..hi], chunk);
                });
            } else {
                pack_color_into(groups_ref, cons_ref, &order_ref[r], &mut self.wide_blocks[br]);
            }
        }
        tim.coloring_ms = t_col.elapsed().as_secs_f64() * 1000.0;

        // 6. Warm start + split-impulse sequential impulse solver.
        let t_sol = Instant::now();
        self.warm_start(pool);
        let sub_steps = self.settings.sub_steps.max(1);
        let vel_iters = self.settings.velocity_iterations.max(1);
        let h = dt / sub_steps as f32;
        let soft_fwd = SoftParams::soft(
            h, self.settings.contact_hertz, self.settings.contact_damping,
            self.settings.max_depenetration_speed, false,
        );
        let soft_rev = SoftParams::soft(
            h, self.settings.contact_hertz, self.settings.contact_damping,
            self.settings.max_depenetration_speed, true,
        );
        let relax_fwd = SoftParams::relax(h, false);
        let relax_rev = SoftParams::relax(h, true);
        let gravity = self.settings.gravity;
        let has_joints = self.joints.iter().any(|j| j.alive && !j.broken);

        for sub_idx in 0..sub_steps {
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
            if has_joints && sub_idx == 0 {
                for j in &mut self.joints {
                    j.accum_lin_impulse = 0.0;
                    j.accum_ang_impulse = 0.0;
                }
            }
            if has_joints {
                let check_b = sub_idx + 1 == sub_steps;
                solve_joints(&mut self.joints, &mut self.bodies, h, &mut self.broken_joints, check_b);
            }
            for it in 0..vel_iters {
                if has_joints && it > 0 {
                    crate::joint_ball::relax_ball_joints(&mut self.joints, &mut self.bodies);
                }
                let rev = ((it + sub_idx) & 1) == 1;
                let sp = if rev { soft_rev } else { soft_fwd };
                self.solve_all_contacts(pool, sp, rev);
            }
            let rev = (sub_idx & 1) == 1;
            for &bi in &self.active_bodies {
                let i = bi as usize;
                if self.bodies.is_asleep(i) || self.bodies.kind[i] == BodyKind::Static as u8 { continue; }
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
            if has_joints {
                crate::joint_ball::project_ball_positions(&self.joints, &mut self.bodies);
            }
            let rp = if rev { relax_fwd } else { relax_rev };
            if has_joints {
                // Converge articulated chains against floor contacts without extra contact passes.
                for ri in 0..4 {
                    crate::joint_ball::relax_ball_joints(&mut self.joints, &mut self.bodies);
                    if ri == 1 || ri == 3 {
                        self.solve_all_contacts(pool, rp, (ri & 2) == 0);
                    }
                }
                crate::joint_ball::damp_ball_joints(&self.joints, &mut self.bodies, (8.0 * h).min(0.06));
                crate::joint_ball::relax_ball_joints(&mut self.joints, &mut self.bodies);
                self.solve_all_contacts(pool, rp, rev);
            } else {
                self.solve_all_contacts(pool, rp, !rev);
            }
        }
        for &bi in &self.active_bodies {
            let i = bi as usize;
            self.bodies.fx[i] = 0.0; self.bodies.fy[i] = 0.0; self.bodies.fz[i] = 0.0;
            self.bodies.tx[i] = 0.0; self.bodies.ty[i] = 0.0; self.bodies.tz[i] = 0.0;
        }
        self.unpack_and_post_solve();
        self.unpin_asleep();
        // Keep world-space inverse inertia synchronized with post-integration rotation
        // so between-step impulses (vehicles, buoyancy) match save/restore exactly.
        for &bi in &self.active_bodies {
            let i = bi as usize;
            if self.bodies.is_dynamic(i) && !self.bodies.is_asleep(i) {
                self.bodies.update_world_inertia(i);
            }
        }
        tim.solver_ms = t_sol.elapsed().as_secs_f64() * 1000.0;

        // 7. Continuous collision sweep for CCD-marked bodies.
        let t_ccd = Instant::now();
        if self.settings.enable_ccd {
            self.run_ccd(dt);
        }
        tim.ccd_ms = t_ccd.elapsed().as_secs_f64() * 1000.0;

        // 8. Update dynamic BVH bounds for queries between steps.
        let t_tree = Instant::now();
        let (bodies, shapes, active) = (&self.bodies, &self.shapes, &self.active_bodies);
        self.moved_bounds.resize(active.len(), Aabb::EMPTY);
        pool.slices(&mut self.moved_bounds, 256, |start, some| {
            for (bb, i) in some.iter_mut().zip(&active[start..]) {
                let i = *i as usize;
                let shape = shapes.get(bodies.shape[i].index as usize).and_then(|s| s.shape.as_ref());
                *bb = shape.map_or(Aabb::EMPTY, |s| s.world_bounds(bodies.pos(i), bodies.rot(i)));
            }
        });
        for (bi, bb) in self.active_bodies.iter().zip(&self.moved_bounds) {
            let i = *bi as usize;
            if bb.min.x <= bb.max.x {
                // Room for some steps of the way it is going, or fast things would change the tree in each.
                self.tree.update(self.bodies.proxy[i], *bb, self.bodies.vel(i) * (dt * 4.0));
            }
        }
        self.tree.rebuild_incremental(16);
        tim.tree_update_ms = t_tree.elapsed().as_secs_f64() * 1000.0;

        // 9. Partial island sleeping update.
        let t_sl = Instant::now();
        if self.settings.enable_sleeping {
            self.islands.update_sleeping(
                &mut self.bodies,
                &self.sleep_edges,
                &self.joint_edges,
                dt,
                self.settings.sleep_linear_speed,
                self.settings.sleep_angular_speed,
                self.settings.sleep_time,
            );
        }
        tim.sleeping_ms = t_sl.elapsed().as_secs_f64() * 1000.0;

        self.events.sort_by(|x, y| {
            (x.a.index, x.b.index, x.kind as u8, x.is_sensor as u8)
                .cmp(&(y.a.index, y.b.index, y.kind as u8, y.is_sensor as u8))
        });
        let _ = OVERFLOW_COLOR;
        tim.total_ms = t_total.elapsed().as_secs_f64() * 1000.0;
        tim
    }

}

struct SyncMutPtr<T>(*mut T);
unsafe impl<T> Sync for SyncMutPtr<T> {}
unsafe impl<T> Send for SyncMutPtr<T> {}
impl<T> SyncMutPtr<T> {
    #[inline] fn get(&self) -> *mut T { self.0 }
}
