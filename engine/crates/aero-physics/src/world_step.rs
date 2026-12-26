//! Per-step orchestration: SAP broadphase, pose-cached narrowphase, colouring, solve, sleep.

use crate::collide::{collide_shapes, ContactPoint, Manifold};
use crate::color::{OVERFLOW_COLOR, PARALLEL_COLORS};
use crate::joint::JointKind;
use crate::solver_wide::{pack_color_into, SoftParams, WideManifold8};
use crate::types::{clean_f32, StepTimings};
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
        self.impacts.clear();
        self.hit_events_scratch.clear();
        self.broken_joints.clear();

        let n = self.bodies.len();
        self.weld_ensure_len(n);
        self.break_fast_welds();
        self.active_bodies.clear();
        self.active_bodies.extend_from_slice(&self.bodies.awake_list);
        self.active_bodies.sort_unstable();
        self.active_flags.resize(n, false);
        self.sap_bounds.resize(n, Aabb::EMPTY);
        self.sap_known.resize(n, u32::MAX);
        self.body_nonconvex.resize(n, 0);
        let spec = self.settings.speculative_distance;

        // Zero per-step deltas and mark active flags strictly for awake/kinematic bodies.
        for &bi in &self.active_bodies {
            let i = bi as usize;
            self.bodies.dpx[i] = 0.0; self.bodies.dpy[i] = 0.0; self.bodies.dpz[i] = 0.0;
            self.bodies.dqx[i] = 0.0; self.bodies.dqy[i] = 0.0; self.bodies.dqz[i] = 0.0;
            self.bodies.pvx[i] = 0.0; self.bodies.pvy[i] = 0.0; self.bodies.pvz[i] = 0.0;
            self.bodies.pwx[i] = 0.0; self.bodies.pwy[i] = 0.0; self.bodies.pwz[i] = 0.0;
            self.active_flags[i] = true;
        }

        self.turn_inertia(pool);

        let has_mouse = self.joints.iter().any(|j| {
            j.alive && !j.broken && matches!(j.kind, JointKind::Mouse { .. })
        });
        if self.active_bodies.is_empty() && !has_mouse {
            tim.total_ms = t_total.elapsed().as_secs_f64() * 1000.0;
            return tim;
        }

        // 1. Broadphase: update bounds ONLY for active bodies (+ dirty statics), then SAP.
        let t_bp = Instant::now();
        if self.bodies.static_dirty {
            self.sap.mark_static_dirty();
            self.bodies.static_dirty = false;
        }
        let act_slice = &self.active_bodies;
        let (bodies, shapes) = (&self.bodies, &self.shapes);
        let bounds_ptr = SyncMutPtr(self.sap_bounds.as_mut_ptr());
        let grain_b = if act_slice.len() >= 512 { 256 } else { 512 };
        pool.run(act_slice.len(), grain_b, &|range| {
            for k in range {
                let i = act_slice[k] as usize;
                let Some(shape) = shapes.get(bodies.shape[i].index as usize)
                    .and_then(|s| s.shape.as_ref()) else { continue };
                let mut bb = shape.world_bounds(bodies.pos(i), bodies.rot(i)).grow(spec);
                let way = bodies.vel(i) * dt;
                bb.min += way.min(Vec3::ZERO);
                bb.max += way.max(Vec3::ZERO);
                unsafe { *bounds_ptr.get().add(i) = bb; }
            }
        });
        let pf = crate::sap_grid::PairFilter {
            alive: &self.bodies.alive,
            kind: &self.bodies.kind,
            flags: &self.bodies.flags,
            layer: &self.bodies.layer,
            mask: &self.bodies.mask,
            ignore_group: &self.bodies.ignore_group,
            weld_root: &self.weld_root,
        };
        let used_grid = self.active_bodies.len() >= 1024;
        self.sap.collect_pairs_filtered(
            pool,
            pf,
            &self.active_flags,
            &self.active_bodies,
            &self.sap_bounds,
            &mut self.candidate_pairs,
        );
        if !used_grid {
            let mut keep_p = 0usize;
            for idx in 0..self.candidate_pairs.len() {
                let (a, b) = self.candidate_pairs[idx];
                if self.pair_allowed(a as usize, b as usize) {
                    self.candidate_pairs[keep_p] = (a, b);
                    keep_p += 1;
                }
            }
            self.candidate_pairs.truncate(keep_p);
        }
        tim.broadphase_ms = t_bp.elapsed().as_secs_f64() * 1000.0;

        // 2. Match candidate pairs against previous cache (O(N+M) sorted scan); pose checks
        //    run in parallel inside narrowphase below.
        let t_pc = Instant::now();
        std::mem::swap(&mut self.prev_cache, &mut self.pair_cache);
        std::mem::swap(&mut self.prev_poses, &mut self.pair_poses);
        std::mem::swap(&mut self.prev_cons, &mut self.narrow_cons);
        self.pair_cache.clear();
        self.pair_poses.clear();
        self.constraints.clear();
        self.fast_groups.clear();
        self.wake_list.clear();
        self.sleep_edges.clear();
        self.joint_edges.clear();

        let pair_len = self.candidate_pairs.len();
        self.cand_reuse.clear();
        self.cand_reuse.resize(pair_len, -1);
        self.cand_prev.clear();
        self.cand_prev.resize(pair_len, -1);
        if pair_len >= 1024 && !self.prev_cache.is_empty() {
            let pairs_s = &self.candidate_pairs;
            let prev_s = &self.prev_cache;
            pool.slices(&mut self.cand_prev[..pair_len], 512, |start, chunk| {
                let mut prev_scan = prev_s.partition_point(|p| (p.a, p.b) < pairs_s[start]);
                for (k, out) in chunk.iter_mut().enumerate() {
                    let (a, b) = pairs_s[start + k];
                    while prev_scan < prev_s.len()
                        && (prev_s[prev_scan].a, prev_s[prev_scan].b) < (a, b)
                    {
                        prev_scan += 1;
                    }
                    if prev_scan < prev_s.len()
                        && prev_s[prev_scan].a == a
                        && prev_s[prev_scan].b == b
                    {
                        *out = prev_scan as i32;
                        prev_scan += 1;
                    }
                }
            });
        } else {
            let mut prev_scan = 0usize;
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
                    prev_scan += 1;
                }
            }
        }
        tim.pairs_tested = pair_len;
        tim.pair_cache_ms = t_pc.elapsed().as_secs_f64() * 1000.0;

        // 3. Parallel narrowphase (with pose-reuse check) and constraint preparation.
        let t_np = Instant::now();
        self.narrow_results.clear();
        self.narrow_results.resize(pair_len, None);
        if self.narrow_cons.len() < pair_len {
            self.narrow_cons.resize(pair_len, [crate::solver_wide::ContactConstraint::default(); 4]);
        }
        self.narrow_con_counts.clear();
        self.narrow_con_counts.resize(pair_len, 0);
        let pairs_ref = &self.candidate_pairs;
        let prev_idx_ref = &self.cand_prev;
        let prev_c_ref = &self.prev_cache;
        let prev_p_ref = &self.prev_poses;
        let prev_cons_ref = &self.prev_cons;
        let weld_root_ref = &self.weld_root;
        let shapes_ref = &self.shapes;
        let bodies_np = &self.bodies;
        let nonconvex_ref = &self.body_nonconvex;
        let cons_ptr = SyncMutPtr(self.narrow_cons.as_mut_ptr());
        let cnt_ptr = SyncMutPtr(self.narrow_con_counts.as_mut_ptr());
        let reuse_ptr = SyncMutPtr(self.cand_reuse.as_mut_ptr());
        let grain_np = if pair_len >= 2048 { 256 } else if pair_len >= 512 { 64 } else { 1024 };
        pool.slices(&mut self.narrow_results[..pair_len], grain_np, |start, chunk| {
            let mut local_ms = Vec::with_capacity(2);
            for (k, slot) in chunk.iter_mut().enumerate() {
                let idx = start + k;
                let (a, b) = pairs_ref[idx];
                let (ai, bi) = (a as usize, b as usize);
                if nonconvex_ref[ai] != 0 || nonconvex_ref[bi] != 0 {
                    continue;
                }
                let slot_a = &shapes_ref[bodies_np.shape[ai].index as usize];
                let slot_b = &shapes_ref[bodies_np.shape[bi].index as usize];
                let (Some(sa), Some(sb)) = (slot_a.shape.as_ref(), slot_b.shape.as_ref()) else { continue };
                let min_half = slot_a.min_half.min(slot_b.min_half);
                let pidx = prev_idx_ref[idx];
                let can_reuse = pidx >= 0
                    && prev_c_ref[pidx as usize].count > 0
                    && crate::world_pairs::can_reuse_pose_raw(bodies_np, ai, bi, &prev_p_ref[pidx as usize], min_half);
                let m_opt = if can_reuse {
                    unsafe { *reuse_ptr.get().add(idx) = pidx; }
                    let old_c = prev_c_ref[pidx as usize];
                    let old_p = prev_p_ref[pidx as usize];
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
                    let dyn_fast = bodies_np.is_dynamic(ai) && bodies_np.is_dynamic(bi)
                        && !bodies_np.is_sensor(ai) && !bodies_np.is_sensor(bi)
                        && (bodies_np.vel(bi) - bodies_np.vel(ai)).length_squared() > 2.25
                        && matches!(sa, crate::shape::Shape::Box { .. } | crate::shape::Shape::ConvexHull(_))
                        && matches!(sb, crate::shape::Shape::Box { .. } | crate::shape::Shape::ConvexHull(_));
                    if dyn_fast {
                        crate::solids::fast_solid_contact(
                            sa, bodies_np.pos(ai), bodies_np.rot(ai),
                            sb, bodies_np.pos(bi), bodies_np.rot(bi),
                            spec,
                        )
                    } else {
                        local_ms.clear();
                        collide_shapes(
                            sa, bodies_np.pos(ai), bodies_np.rot(ai),
                            sb, bodies_np.pos(bi), bodies_np.rot(bi),
                            spec, &mut local_ms,
                        );
                        local_ms.first().copied()
                    }
                };
                *slot = m_opt;
                if let Some(m) = m_opt {
                    if !bodies_np.is_sensor(ai) && !bodies_np.is_sensor(bi) && m.count > 0 {
                        let cached = if pidx >= 0 { Some(&prev_c_ref[pidx as usize]) } else { None };
                        let cached_slot = if can_reuse
                            && weld_root_ref[ai] == 0
                            && weld_root_ref[bi] == 0
                        {
                            let s = prev_p_ref[pidx as usize].con_slot as usize;
                            (s < prev_cons_ref.len()
                                && prev_cons_ref[s][0].a == a
                                && prev_cons_ref[s][0].b == b)
                                .then_some(s)
                        } else {
                            None
                        };
                        let out_c = unsafe { &mut *cons_ptr.get().add(idx) };
                        for ps in 0..m.count.min(4) {
                            let cp = &m.points[ps];
                            let warm = cached.and_then(|old| {
                                old.points[..old.count as usize].iter().find(|p| p.id == cp.id)
                            });
                            if let (Some(slot), Some(w)) = (cached_slot, warm) {
                                let mut c = prev_cons_ref[slot][ps];
                                let mid = (cp.point_a + cp.point_b) * 0.5;
                                let ra = mid - bodies_np.pos(ai);
                                let rb = mid - bodies_np.pos(bi);
                                let vr = (bodies_np.vel(bi) + bodies_np.ang_vel(bi).cross(rb))
                                    - (bodies_np.vel(ai) + bodies_np.ang_vel(ai).cross(ra));
                                c.a = a; c.b = b; c.pt_slot = ps as u8;
                                c.nx = m.normal.x; c.ny = m.normal.y; c.nz = m.normal.z;
                                c.rax = ra.x; c.ray = ra.y; c.raz = ra.z;
                                c.rbx = rb.x; c.rby = rb.y; c.rbz = rb.z;
                                c.sep0 = cp.separation;
                                c.vn0 = vr.dot(m.normal);
                                c.normal_impulse = w.normal_impulse;
                                c.t1_impulse = w.t1_impulse;
                                c.t2_impulse = w.t2_impulse;
                                c.roll_impulse = w.roll_impulse * 0.5;
                                out_c[ps] = c;
                            } else {
                                out_c[ps] = crate::world_solve::prepare_constraint_raw(
                                    bodies_np, a, b, 0, ps as u8, m.normal, cp, warm,
                                );
                            }
                        }
                        unsafe { *cnt_ptr.get().add(idx) = m.count.min(4) as u8; }
                    }
                }
            }
        });
        tim.pairs_reused = self.cand_reuse.iter().filter(|&&r| r >= 0).count();
        // Meshes and bodies of many parts can touch in many places at once.
        self.wide_pairs.clear();
        for (k, &(a, b)) in self.candidate_pairs.iter().enumerate() {
            if self.body_nonconvex[a as usize] != 0 || self.body_nonconvex[b as usize] != 0 {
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
        self.merge_pairs(pool);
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
        // Enter weld clusters: swap combined rigid states into roots and refresh contacts
        // touching welded clusters so arms/effective masses use the cluster CoM & inertia.
        let has_welds = !self.weld_clusters.is_empty();
        if has_welds {
            self.weld_enter_solve();
            // Cap redundant member-to-member manifolds between the same cluster pair
            // so dense interlocked piles never overflow the 24-colour parallel solver.
            let g_len = self.manifold_groups.len();
            let mut key_idx: Vec<(u32, u32, u32)> = Vec::with_capacity(g_len);
            for gi in 0..g_len {
                let g = self.manifold_groups[gi];
                let (ea, eb) = if g.a <= g.b { (g.a, g.b) } else { (g.b, g.a) };
                key_idx.push((ea, eb, gi as u32));
            }
            key_idx.sort_unstable();
            let mut keep_grp = vec![true; g_len];
            let mut rs = 0usize;
            while rs < key_idx.len() {
                let (ea, eb, _) = key_idx[rs];
                let mut re = rs + 1;
                while re < key_idx.len() && key_idx[re].0 == ea && key_idx[re].1 == eb {
                    re += 1;
                }
                let run_len = re - rs;
                if run_len > 2 {
                    let is_stat = !self.bodies.is_dynamic(ea as usize)
                        || !self.bodies.is_dynamic(eb as usize);
                    let max_keep = if is_stat { 4usize } else { 2usize };
                    if run_len > max_keep {
                        for k in rs..re {
                            keep_grp[key_idx[k].2 as usize] = false;
                        }
                        for s in 0..max_keep {
                            let pick = rs + s * (run_len - 1) / (max_keep - 1).max(1);
                            keep_grp[key_idx[pick].2 as usize] = true;
                        }
                    }
                }
                rs = re;
            }
            let mut write_g = 0usize;
            for gi in 0..g_len {
                if keep_grp[gi] {
                    self.manifold_groups[write_g] = self.manifold_groups[gi];
                    self.group_color_hints[write_g] = self.group_color_hints[gi];
                    self.group_pair_idx[write_g] = self.group_pair_idx[gi];
                    write_g += 1;
                }
            }
            self.manifold_groups.truncate(write_g);
            self.group_color_hints.truncate(write_g);
            self.group_pair_idx.truncate(write_g);
            // Also keep `fast_groups` consistent by rebuilding indices only for kept groups.
            if write_g < g_len {
                self.fast_groups.clear();
                for gi in 0..write_g {
                    if self.manifold_groups[gi].fast != 0 {
                        self.fast_groups.push(gi as u32);
                    }
                }
            }
            let g_len = self.manifold_groups.len();
            for gi in 0..g_len {
                let g = self.manifold_groups[gi];
                let pi = g.pair_idx as usize;
                let (orig_a, orig_b) = (self.pair_cache[pi].a, self.pair_cache[pi].b);
                if self.weld_root[orig_a as usize] == 0 && self.weld_root[orig_b as usize] == 0 {
                    continue;
                }
                let (ea, eb) = (g.a, g.b);
                let (pa, pb) = (self.bodies.pos(ea as usize), self.bodies.pos(eb as usize));
                let (va, wa) = (self.bodies.vel(ea as usize), self.bodies.ang_vel(ea as usize));
                let (vb, wb) = (self.bodies.vel(eb as usize), self.bodies.ang_vel(eb as usize));
                let (ma, mb) = (self.bodies.inv_mass[ea as usize], self.bodies.inv_mass[eb as usize]);
                let orig_a_welded = self.weld_root[orig_a as usize] != 0;
                let (oa_pos, oa_rot) = if orig_a_welded && orig_a == ea {
                    if let Some(wc) = self.weld_cluster_of(orig_a) {
                        (wc.saved_root_pos, wc.saved_root_rot)
                    } else {
                        (self.bodies.pos(orig_a as usize), self.bodies.rot(orig_a as usize))
                    }
                } else {
                    (self.bodies.pos(orig_a as usize), self.bodies.rot(orig_a as usize))
                };
                for ps in 0..g.count as usize {
                    let c = if g.cand != u32::MAX {
                        &mut self.narrow_cons[g.cand as usize][ps]
                    } else {
                        &mut self.constraints[g.first as usize + ps]
                    };
                    let mid = if orig_a_welded {
                        (oa_rot * self.pair_poses[pi].local_a[ps]) + oa_pos
                    } else {
                        Vec3::new(c.rax, c.ray, c.raz) + oa_pos
                    };
                    let r_a = mid - pa;
                    let r_b = mid - pb;
                    let n = Vec3::new(c.nx, c.ny, c.nz);
                    let t1 = Vec3::new(c.t1x, c.t1y, c.t1z);
                    let t2 = Vec3::new(c.t2x, c.t2y, c.t2z);
                    let eff = |axis: Vec3| {
                        let rna = r_a.cross(axis);
                        let rnb = r_b.cross(axis);
                        let k = ma + mb
                            + self.bodies.apply_world_inv_inertia(ea as usize, rna).dot(rna)
                            + self.bodies.apply_world_inv_inertia(eb as usize, rnb).dot(rnb);
                        if k > 1e-10 { 1.0 / k } else { 0.0 }
                    };
                    c.a = ea;
                    c.b = eb;
                    c.rax = r_a.x; c.ray = r_a.y; c.raz = r_a.z;
                    c.rbx = r_b.x; c.rby = r_b.y; c.rbz = r_b.z;
                    c.normal_mass = eff(n);
                    c.t1_mass = eff(t1);
                    c.t2_mass = eff(t2);
                    let vr = (vb + wb.cross(r_b)) - (va + wa.cross(r_a));
                    c.vn0 = vr.dot(n);
                }
                // Never let a cluster's effective mass leak into `prev_cons` after breaking.
                self.pair_poses[pi].con_slot = u32::MAX;
            }
            self.saved_active_bodies.clear();
            self.saved_active_bodies.extend_from_slice(&self.active_bodies);
            let mut keep = 0usize;
            for k in 0..self.active_bodies.len() {
                let bi = self.active_bodies[k];
                let wr = self.weld_root[bi as usize];
                if wr == 0 || wr - 1 == bi {
                    self.active_bodies[keep] = bi;
                    keep += 1;
                }
            }
            self.active_bodies.truncate(keep);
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
            self.colorer.try_keep(gi as u32, g.a, da, g.b, db, self.group_color_hints[gi]);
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
        let mut fast_counts = [0usize; PARALLEL_COLORS];
        for c in 0..PARALLEL_COLORS {
            let r = self.colorer.color_range(c);
            let len = r.len();
            self.fast_order_tmp.clear();
            self.quiet_order_tmp.clear();
            for &gi in &self.colorer.order[r.clone()] {
                if self.manifold_groups[gi as usize].fast != 0 {
                    self.fast_order_tmp.push(gi);
                } else {
                    self.quiet_order_tmp.push(gi);
                }
            }
            let fast_n = self.fast_order_tmp.len();
            fast_counts[c] = fast_n;
            let ord_dst = &mut self.colorer.order[r];
            ord_dst[..fast_n].copy_from_slice(&self.fast_order_tmp);
            ord_dst[fast_n..].copy_from_slice(&self.quiet_order_tmp);
            let fast_blocks = (fast_n + 7) / 8;
            let quiet_blocks = (len - fast_n + 7) / 8;
            let blocks_c = fast_blocks + quiet_blocks;
            self.color_fast_blocks[c] = fast_blocks;
            self.color_block_ranges[c] = total_blocks..total_blocks + blocks_c;
            total_blocks += blocks_c;
        }
        if self.wide_blocks.len() < total_blocks {
            self.wide_blocks.resize(total_blocks, WideManifold8::default());
        }
        let groups_ref = &self.manifold_groups;
        let cons_ref = &self.constraints;
        let narrow_ref = &self.narrow_cons;
        let order_ref = &self.colorer.order;
        for c in 0..PARALLEL_COLORS {
            let r = self.colorer.color_range(c);
            let br = self.color_block_ranges[c].clone();
            if br.is_empty() { continue; }
            let fast_b = self.color_fast_blocks[c];
            let fast_end_idx = r.start + fast_counts[c];
            let (fast_dst, quiet_dst) = self.wide_blocks[br].split_at_mut(fast_b);
            if !fast_dst.is_empty() {
                if fast_dst.len() >= 24 {
                    pool.slices(fast_dst, 8, |start_b, chunk| {
                        let lo = r.start + start_b * 8;
                        let hi = (lo + chunk.len() * 8).min(fast_end_idx);
                        pack_color_into(groups_ref, cons_ref, narrow_ref, &order_ref[lo..hi], chunk);
                    });
                } else {
                    pack_color_into(groups_ref, cons_ref, narrow_ref, &order_ref[r.start..fast_end_idx], fast_dst);
                }
            }
            if !quiet_dst.is_empty() {
                if quiet_dst.len() >= 24 {
                    pool.slices(quiet_dst, 8, |start_b, chunk| {
                        let lo = fast_end_idx + start_b * 8;
                        let hi = (lo + chunk.len() * 8).min(r.end);
                        pack_color_into(groups_ref, cons_ref, narrow_ref, &order_ref[lo..hi], chunk);
                    });
                } else {
                    pack_color_into(groups_ref, cons_ref, narrow_ref, &order_ref[fast_end_idx..r.end], quiet_dst);
                }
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

        for j in &mut self.joints {
            (j.accum_lin_impulse, j.accum_ang_impulse) = (Vec3::ZERO, Vec3::ZERO);
        }
        self.others.gather(&self.joints, &self.bodies);
        self.balls.gather(&self.joints, &self.bodies);
        let has_others = !self.others.is_empty();
        let has_balls = !self.balls.is_empty();
        let tight_balls = has_balls && self.balls.has_tight_chains(&self.joints);
        if has_others {
            self.others.moved(pool, &self.joints, &mut self.bodies, false);
        }
        self.balls.moved(pool, &self.joints, &mut self.bodies, false);

        for sub_idx in 0..sub_steps {
            self.speed_up(pool, h, gravity);
            if has_others {
                self.others.solve(pool, &mut self.joints, &mut self.bodies, h);
            }
            if has_balls {
                self.balls.solve(pool, &mut self.bodies, 1);
                self.balls.damp(pool, &mut self.bodies, (26.0 * h).min(0.32));
            }
            for it in 0..vel_iters {
                if has_balls && it > 0 {
                    self.balls.solve(pool, &mut self.bodies, 1);
                }
                let rev = ((it + sub_idx) & 1) == 1;
                let sp = (if rev { soft_rev } else { soft_fwd })
                    .with_skip_quiet(!has_others && it > 0);
                self.solve_all_contacts(pool, sp, rev);
            }
            let rev = (sub_idx & 1) == 1;
            self.move_on(pool, h);
            let rp = (if rev { relax_fwd } else { relax_rev })
                .with_skip_quiet(!has_others && sub_idx != 0 && sub_idx != 2);
            if has_others {
                self.others.moved(pool, &self.joints, &mut self.bodies, true);
            }
            if tight_balls {
                self.balls.moved(pool, &self.joints, &mut self.bodies, true);
                // Chains need more turns than contacts until they agree with the floor.
                let rp_fast = rp.with_skip_quiet(true);
                self.balls.solve(pool, &mut self.bodies, 2);
                self.solve_all_contacts(pool, rp, true);
                self.balls.solve(pool, &mut self.bodies, 2);
                self.solve_all_contacts(pool, rp_fast, false);
                self.balls.damp(pool, &mut self.bodies, (18.0 * h).min(0.18));
                self.balls.solve(pool, &mut self.bodies, 1);
                self.solve_all_contacts(pool, rp_fast, rev);
            } else if has_balls {
                self.balls.moved(pool, &self.joints, &mut self.bodies, true);
                self.balls.solve(pool, &mut self.bodies, 2);
                self.solve_all_contacts(pool, rp, !rev);
                self.balls.damp(pool, &mut self.bodies, (18.0 * h).min(0.18));
                self.balls.solve(pool, &mut self.bodies, 1);
            } else {
                self.solve_all_contacts(pool, rp, !rev);
            }
        }
        if has_others {
            self.others.break_some(&mut self.joints, &mut self.bodies, dt, &mut self.broken_joints);
        }
        self.balls.break_some(&mut self.joints, &mut self.bodies, dt, &mut self.broken_joints);
        let _ = has_joints;
        for &bi in &self.active_bodies {
            let i = bi as usize;
            self.bodies.fx[i] = 0.0; self.bodies.fy[i] = 0.0; self.bodies.fz[i] = 0.0;
            self.bodies.tx[i] = 0.0; self.bodies.ty[i] = 0.0; self.bodies.tz[i] = 0.0;
        }
        self.unpack_and_post_solve(pool);
        self.unpin_asleep();
        if has_welds {
            self.weld_exit_solve();
        }
        // Keep world-space inverse inertia synchronized with post-integration rotation
        // so between-step impulses (vehicles, buoyancy) match save/restore exactly.
        self.turn_inertia(pool);
        tim.solver_ms = t_sol.elapsed().as_secs_f64() * 1000.0;

        // 7. Continuous collision sweep for CCD-marked bodies.
        let t_ccd = Instant::now();
        if self.settings.enable_ccd {
            self.run_ccd(dt);
        }
        tim.ccd_ms = t_ccd.elapsed().as_secs_f64() * 1000.0;

        // 8. Update dynamic BVH bounds for queries between steps.
        let t_tree = Instant::now();
        let bodies = &self.bodies;
        if self.active_bodies.len() < 1024 {
            let (shapes, active) = (&self.shapes, &self.active_bodies);
            self.moved_bounds.resize(active.len(), Aabb::EMPTY);
            pool.slices(&mut self.moved_bounds, 256, |start, some| {
                for (bb, i) in some.iter_mut().zip(&active[start..]) {
                    let i = *i as usize;
                    let shape = shapes.get(bodies.shape[i].index as usize).and_then(|s| s.shape.as_ref());
                    *bb = shape.map_or(Aabb::EMPTY, |s| s.world_bounds(bodies.pos(i), bodies.rot(i)));
                }
            });
            let moved = self.active_bodies.iter().zip(&self.moved_bounds).filter(|(_, bb)| bb.min.x <= bb.max.x);
            self.tree.update_many(moved.map(|(i, bb)| {
                (bodies.proxy[*i as usize], *bb, bodies.vel(*i as usize) * (dt * 6.0))
            }));
            self.tree.rebuild_incremental(16);
        } else {
            // Reuse `sap_bounds` (already computed in broadphase) and widen lookahead to avoid churn.
            let sap_b = &self.sap_bounds;
            let moved = self.active_bodies.iter().filter(|i| sap_b[**i as usize].min.x <= sap_b[**i as usize].max.x);
            self.tree.update_many_no_shrink(moved.map(|i| {
                (bodies.proxy[*i as usize], sap_b[*i as usize], bodies.vel(*i as usize) * (dt * 16.0))
            }));
        }
        tim.tree_update_ms = t_tree.elapsed().as_secs_f64() * 1000.0;

        // 9. Partial island sleeping update (strictly over active bodies).
        let t_sl = Instant::now();
        if self.settings.enable_sleeping {
            if self.islands.update_sleeping(
                &mut self.bodies,
                &self.active_bodies,
                &self.sleep_edges,
                &self.joint_edges,
                dt,
                self.settings.sleep_linear_speed,
                self.settings.sleep_angular_speed,
                self.settings.sleep_time,
            ) {
                self.sap.mark_static_dirty();
            }
            if has_welds {
                self.sync_weld_sleep();
            }
        }
        if has_welds {
            std::mem::swap(&mut self.active_bodies, &mut self.saved_active_bodies);
        }
        self.break_welds_from_hits();
        self.update_welds();
        for &bi in &self.active_bodies {
            self.active_flags[bi as usize] = false;
        }
        tim.sleeping_ms = t_sl.elapsed().as_secs_f64() * 1000.0;
        let (wc, wb) = self.weld_stats();
        tim.weld_clusters = wc;
        tim.welded_bodies = wb;

        self.events.sort_by(|x, y| {
            (x.a.index, x.b.index, x.kind as u8, x.is_sensor as u8)
                .cmp(&(y.a.index, y.b.index, y.kind as u8, y.is_sensor as u8))
        });
        let _ = OVERFLOW_COLOR;
        tim.total_ms = t_total.elapsed().as_secs_f64() * 1000.0;
        tim
    }

}

pub(crate) struct SyncMutPtr<T>(pub *mut T);
unsafe impl<T> Sync for SyncMutPtr<T> {}
unsafe impl<T> Send for SyncMutPtr<T> {}
impl<T> SyncMutPtr<T> {
    #[inline] pub(crate) fn get(&self) -> *mut T { self.0 }
}
