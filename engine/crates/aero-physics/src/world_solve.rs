//! Constraint preparation, wide warm start / solve dispatch, restitution, and CCD sweep.

use crate::collide::ContactPoint;
use crate::color::{OVERFLOW_COLOR, PARALLEL_COLORS};
use crate::gjk::gjk_cast;
use crate::queries::shape_cast_against;
use crate::solver_wide::{
    solve_color_wide, solve_scalar, unpack_color, warm_start_color_wide, warm_start_scalar,
    BodyVelView, ContactConstraint, SoftParams, WideManifold8,
};
use crate::snapshot::{load_world, save_world};
use crate::types::{
    fmax, fmin, hash_f32, hash_quat, hash_u32, hash_u64, hash_vec3, BodyId, BodyKind,
    ContactEvent, ContactEventKind, PhysicsError,
};
use crate::world::{CachedContact, World};
use aero_jobs::Pool;
use crate::world_step::SyncMutPtr;
use aero_math::{Aabb, Vec3};

#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare_constraint_raw(
    bodies: &crate::body::BodyStore,
    a: u32,
    b: u32,
    pair_idx: u32,
    pt_slot: u8,
    normal: Vec3,
    cp: &ContactPoint,
    warm: Option<&CachedContact>,
) -> ContactConstraint {
    let (ai, bi) = (a as usize, b as usize);
    let mid = (cp.point_a + cp.point_b) * 0.5;
    let ra = mid - bodies.pos(ai);
    let rb = mid - bodies.pos(bi);
    let (t1, t2) = normal.basis();
    let eff = |axis: Vec3| -> f32 {
        let rna = ra.cross(axis);
        let rnb = rb.cross(axis);
        let k = bodies.inv_mass[ai] + bodies.inv_mass[bi]
            + bodies.apply_world_inv_inertia(ai, rna).dot(rna)
            + bodies.apply_world_inv_inertia(bi, rnb).dot(rnb);
        if k > 1e-10 { 1.0 / k } else { 0.0 }
    };
    let n_mass = eff(normal);
    let t1_mass = eff(t1);
    let t2_mass = eff(t2);
    let vr = (bodies.vel(bi) + bodies.ang_vel(bi).cross(rb))
        - (bodies.vel(ai) + bodies.ang_vel(ai).cross(ra));
    let sv_diff = Vec3::new(
        bodies.svx[bi] - bodies.svx[ai],
        bodies.svy[bi] - bodies.svy[ai],
        bodies.svz[bi] - bodies.svz[ai],
    );
    let friction = (bodies.friction[ai] * bodies.friction[bi]).sqrt();
    let restitution = fmax(bodies.restitution[ai], bodies.restitution[bi]);
    let rolling_res = fmax(bodies.rolling_res[ai], bodies.rolling_res[bi]);
    let (ni, t1i, t2i, ri) = match warm {
        Some(w) => (w.normal_impulse, w.t1_impulse, w.t2_impulse, w.roll_impulse * 0.5),
        None => (0.0, 0.0, 0.0, 0.0),
    };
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
        anchor_radius: fmax(fmin(ra.length(), rb.length()), 0.05),
        inv_masses: bodies.inv_mass[ai] + bodies.inv_mass[bi],
    }
}

fn cmp_impact(a: &crate::types::Impact, b: &crate::types::Impact) -> std::cmp::Ordering {
    b.impulse.total_cmp(&a.impulse)
        .then(a.body_a.index.cmp(&b.body_a.index))
        .then(a.body_b.index.cmp(&b.body_b.index))
}

impl World {
    pub(crate) fn prepare_constraint(
        &self,
        a: u32,
        b: u32,
        pair_idx: u32,
        pt_slot: u8,
        normal: Vec3,
        cp: &ContactPoint,
        warm: Option<&CachedContact>,
    ) -> ContactConstraint {
        prepare_constraint_raw(&self.bodies, a, b, pair_idx, pt_slot, normal, cp, warm)
    }

    /// Temporarily pins asleep bodies referenced by active contacts/joints to infinite mass
    /// so awake neighbors resting on them cannot inject phantom velocity into sleeping bodies.
    pub(crate) fn pin_asleep_in_contacts(&mut self) {
        self.pinned_bodies.clear();
        for g in &self.manifold_groups {
            for idx in [g.a, g.b] {
                let i = idx as usize;
                if self.bodies.is_asleep(i) && self.bodies.inv_mass[i] > 0.0 {
                    self.pinned_bodies.push((
                        idx,
                        self.bodies.inv_mass[i],
                        self.bodies.ixx[i],
                        self.bodies.iyy[i],
                        self.bodies.izz[i],
                        self.bodies.ixy[i],
                        self.bodies.ixz[i],
                        self.bodies.iyz[i],
                    ));
                    self.bodies.inv_mass[i] = 0.0;
                    self.bodies.ixx[i] = 0.0;
                    self.bodies.iyy[i] = 0.0;
                    self.bodies.izz[i] = 0.0;
                    self.bodies.ixy[i] = 0.0;
                    self.bodies.ixz[i] = 0.0;
                    self.bodies.iyz[i] = 0.0;
                }
            }
        }
        if self.pinned_bodies.is_empty() {
            return;
        }
        for gi in 0..self.manifold_groups.len() {
            let g = self.manifold_groups[gi];
            let (ai, bi) = (g.a as usize, g.b as usize);
            if !self.bodies.is_asleep(ai) && !self.bodies.is_asleep(bi) {
                continue;
            }
            let inv_masses = self.bodies.inv_mass[ai] + self.bodies.inv_mass[bi];
            for ps in 0..g.count as usize {
                let c = if g.cand != u32::MAX {
                    self.narrow_cons[g.cand as usize][ps]
                } else {
                    self.constraints[g.first as usize + ps]
                };
                let ra = Vec3::new(c.rax, c.ray, c.raz);
                let rb = Vec3::new(c.rbx, c.rby, c.rbz);
                let n = Vec3::new(c.nx, c.ny, c.nz);
                let t1 = Vec3::new(c.t1x, c.t1y, c.t1z);
                let t2 = Vec3::new(c.t2x, c.t2y, c.t2z);
                let nm = self.eff_mass(ai, bi, ra, rb, n);
                let t1m = self.eff_mass(ai, bi, ra, rb, t1);
                let t2m = self.eff_mass(ai, bi, ra, rb, t2);
                let dst = if g.cand != u32::MAX {
                    &mut self.narrow_cons[g.cand as usize][ps]
                } else {
                    &mut self.constraints[g.first as usize + ps]
                };
                dst.normal_mass = nm;
                dst.t1_mass = t1m;
                dst.t2_mass = t2m;
                dst.inv_masses = inv_masses;
            }
        }
    }

    pub(crate) fn unpin_asleep(&mut self) {
        for &(idx, im, ixx, iyy, izz, ixy, ixz, iyz) in &self.pinned_bodies {
            let i = idx as usize;
            self.bodies.inv_mass[i] = im;
            self.bodies.ixx[i] = ixx;
            self.bodies.iyy[i] = iyy;
            self.bodies.izz[i] = izz;
            self.bodies.ixy[i] = ixy;
            self.bodies.ixz[i] = ixz;
            self.bodies.iyz[i] = iyz;
        }
        self.pinned_bodies.clear();
    }

    fn eff_mass(&self, a: usize, b: usize, ra: Vec3, rb: Vec3, axis: Vec3) -> f32 {
        let rna = ra.cross(axis);
        let rnb = rb.cross(axis);
        let k = self.bodies.inv_mass[a] + self.bodies.inv_mass[b]
            + self.bodies.apply_world_inv_inertia(a, rna).dot(rna)
            + self.bodies.apply_world_inv_inertia(b, rnb).dot(rnb);
        if k > 1e-10 { 1.0 / k } else { 0.0 }
    }

    fn vel_view(&mut self) -> BodyVelView {
        BodyVelView {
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
        }
    }

    /// Gravity, forces and damping, for all that is awake.
    pub(crate) fn speed_up(&mut self, pool: &Pool, h: f32, gravity: Vec3) {
        let (view, bodies) = (self.vel_view(), &self.bodies);
        // Sound: each body is in the list once, and nobody reads these speeds meanwhile.
        pool.slices(&mut self.active_bodies, 512, |_, some| {
            let view: &BodyVelView = &view;
            for i in some.iter().map(|i| *i as usize).filter(|i| bodies.is_dynamic(*i) && !bodies.is_asleep(*i)) {
                let (im, gs) = (bodies.inv_mass[i], bodies.gravity_scale[i]);
                let force = Vec3::new(bodies.fx[i], bodies.fy[i], bodies.fz[i]);
                let twist = Vec3::new(bodies.tx[i], bodies.ty[i], bodies.tz[i]);
                let dw = if twist == Vec3::ZERO { twist } else { bodies.apply_world_inv_inertia(i, twist) * h };
                let ld = (1.0 / (1.0 + h * bodies.linear_damping[i])).clamp(0.0, 1.0);
                let ad = (1.0 / (1.0 + h * bodies.angular_damping[i])).clamp(0.0, 1.0);
                unsafe {
                    for (v, g, f) in [(view.vx, gravity.x, force.x), (view.vy, gravity.y, force.y), (view.vz, gravity.z, force.z)] {
                        *v.add(i) = (*v.add(i) + (g * gs + f * im) * h) * ld;
                    }
                    for (w, d) in [(view.wx, dw.x), (view.wy, dw.y), (view.wz, dw.z)] {
                        *w.add(i) = (*w.add(i) + d) * ad;
                    }
                }
            }
        });
    }

    /// Goes on for `h` seconds with the speeds as they are.
    pub(crate) fn move_on(&mut self, pool: &Pool, h: f32) {
        let b = &mut self.bodies;
        let to = [&mut b.px, &mut b.py, &mut b.pz, &mut b.dpx, &mut b.dpy, &mut b.dpz, &mut b.dqx, &mut b.dqy, &mut b.dqz, &mut b.qx, &mut b.qy, &mut b.qz, &mut b.qw]
            .map(|v| SyncMutPtr(v.as_mut_ptr()));
        let (vel, spin) = ([&b.vx, &b.vy, &b.vz], [&b.wx, &b.wy, &b.wz]);
        let (kind, flags) = (&b.kind, &b.flags);
        // Sound: each body is in the list once.
        pool.slices(&mut self.active_bodies, 512, |_, some| {
            for i in some.iter().map(|i| *i as usize) {
                if flags[i] & crate::body::FLAG_ASLEEP != 0 || kind[i] == BodyKind::Static as u8 {
                    continue;
                }
                let at = |k: usize| unsafe { &mut *to[k].get().add(i) };
                for k in 0..3 {
                    *at(k) += vel[k][i] * h;
                    *at(3 + k) += vel[k][i] * h;
                    *at(6 + k) += spin[k][i] * h;
                }
                let q = aero_math::Quat { x: *at(9), y: *at(10), z: *at(11), w: *at(12) };
                let q = q.integrate(Vec3::new(spin[0][i], spin[1][i], spin[2][i]), h);
                (*at(9), *at(10), *at(11), *at(12)) = (q.x, q.y, q.z, q.w);
            }
        });
    }

    /// Turns the inertia of all that is awake with the bodies.
    pub(crate) fn turn_inertia(&mut self, pool: &Pool) {
        let b = &mut self.bodies;
        let to = [&mut b.ixx, &mut b.iyy, &mut b.izz, &mut b.ixy, &mut b.ixz, &mut b.iyz].map(|v| SyncMutPtr(v.as_mut_ptr()));
        let b = &self.bodies;
        // Sound: each body is in the list once.
        pool.slices(&mut self.active_bodies, 512, |_, some| {
            for i in some.iter().map(|i| *i as usize).filter(|i| b.is_dynamic(*i) && !b.is_asleep(*i)) {
                let new = b.world_inertia(i);
                (0..6).for_each(|k| unsafe { *to[k].get().add(i) = new[k] });
            }
        });
    }

    pub(crate) fn warm_start(&mut self, pool: &Pool) {
        let view = self.vel_view();
        for c in 0..PARALLEL_COLORS {
            let br = self.color_block_ranges[c].clone();
            if !br.is_empty() {
                warm_start_color_wide(pool, &mut self.wide_blocks[br], &view);
            }
        }
        let ov = self.colorer.color_range(OVERFLOW_COLOR);
        for &gi in &self.colorer.order[ov] {
            let g = self.manifold_groups[gi as usize];
            if g.cand != u32::MAX {
                for ps in 0..g.count as usize {
                    warm_start_scalar(&self.narrow_cons[g.cand as usize][ps], &view);
                }
            } else {
                let end = g.first as usize + g.count as usize;
                for ci in g.first as usize..end {
                    warm_start_scalar(&self.constraints[ci], &view);
                }
            }
        }
    }

    pub(crate) fn solve_all_contacts(&mut self, pool: &Pool, params: SoftParams, reverse: bool) {
        let view = self.vel_view();
        if reverse {
            for c in (0..PARALLEL_COLORS).rev() {
                let mut br = self.color_block_ranges[c].clone();
                if params.skip_quiet {
                    br.end = br.start + self.color_fast_blocks[c];
                }
                if !br.is_empty() {
                    solve_color_wide(pool, &mut self.wide_blocks[br], &view, params);
                }
            }
        } else {
            for c in 0..PARALLEL_COLORS {
                let mut br = self.color_block_ranges[c].clone();
                if params.skip_quiet {
                    br.end = br.start + self.color_fast_blocks[c];
                }
                if !br.is_empty() {
                    solve_color_wide(pool, &mut self.wide_blocks[br], &view, params);
                }
            }
        }
        let ov = self.colorer.color_range(OVERFLOW_COLOR);
        for &gi in &self.colorer.order[ov] {
            let g = self.manifold_groups[gi as usize];
            if g.cand != u32::MAX {
                for ps in 0..g.count as usize {
                    solve_scalar(&mut self.narrow_cons[g.cand as usize][ps], &view, params);
                }
            } else {
                let end = g.first as usize + g.count as usize;
                for ci in g.first as usize..end {
                    solve_scalar(&mut self.constraints[ci], &view, params);
                }
            }
        }
    }

    pub(crate) fn unpack_and_post_solve(&mut self, pool: &Pool) {
        let pc_ptr = SyncMutPtr(self.pair_cache.as_mut_ptr());
        let pc_len = self.pair_cache.len();
        let groups_ref = &self.manifold_groups;
        let blocks_ref = &self.wide_blocks;
        let order_ref = &self.colorer.order;
        let has_fast = !self.fast_groups.is_empty();
        for c in 0..PARALLEL_COLORS {
            let r = self.colorer.color_range(c);
            let br = self.color_block_ranges[c].clone();
            if br.is_empty() { continue; }
            let fast_b = self.color_fast_blocks[c];
            let ord = &order_ref[r.clone()];
            let mut fast_count = 0usize;
            for bi in 0..fast_b {
                let w = &blocks_ref[br.start + bi];
                for lane in 0..8 {
                    if w.active[lane] { fast_count += 1; }
                }
            }
            let (fast_blocks, quiet_blocks) = blocks_ref[br].split_at(fast_b);
            let (ord_fast, ord_quiet) = ord.split_at(fast_count.min(ord.len()));
            let unpack_slice = |blks: &[WideManifold8], ords: &[u32]| {
                if blks.is_empty() { return; }
                let write_blk = |bi: usize| {
                    let w = &blks[bi];
                    let base = bi * 8;
                    for lane in 0..8 {
                        if !w.active[lane] || base + lane >= ords.len() { break; }
                        let g = groups_ref[ords[base + lane] as usize];
                        let pi = g.pair_idx as usize;
                        if pi < pc_len {
                            unsafe {
                                let p_dst = &mut *pc_ptr.get().add(pi);
                                let n = (g.count as usize).min(p_dst.count as usize).min(4);
                                for p in 0..n {
                                    p_dst.points[p].normal_impulse = w.n_imp[p][lane];
                                    p_dst.points[p].t1_impulse = w.t1_imp[p][lane];
                                    p_dst.points[p].t2_impulse = w.t2_imp[p][lane];
                                }
                            }
                        }
                    }
                };
                if blks.len() >= 32 {
                    pool.run(blks.len(), 16, &|range| {
                        for bi in range { write_blk(bi); }
                    });
                } else {
                    for bi in 0..blks.len() { write_blk(bi); }
                }
            };
            unpack_slice(fast_blocks, ord_fast);
            unpack_slice(quiet_blocks, ord_quiet);
        }
        // Write back overflow color impulses to pair_cache.
        let ov = self.colorer.color_range(OVERFLOW_COLOR);
        for &gi in &self.colorer.order[ov] {
            let g = self.manifold_groups[gi as usize];
            let pi = g.pair_idx as usize;
            if pi >= pc_len { continue; }
            for p in 0..(g.count as usize).min(self.pair_cache[pi].count as usize).min(4) {
                let c = if g.cand != u32::MAX {
                    &self.narrow_cons[g.cand as usize][p]
                } else {
                    &self.constraints[g.first as usize + p]
                };
                let dst = &mut self.pair_cache[pi].points[p];
                dst.normal_impulse = c.normal_impulse;
                dst.t1_impulse = c.t1_impulse;
                dst.t2_impulse = c.t2_impulse;
                dst.roll_impulse = c.roll_impulse;
            }
        }
        let thresh = self.settings.restitution_threshold;
        let roll_scale = self.settings.sub_steps.max(1) as f32;
        if has_fast {
            for fidx in 0..self.fast_groups.len() {
                let g = self.manifold_groups[self.fast_groups[fidx] as usize];
                for ps in 0..g.count as usize {
                    let c = if g.cand != u32::MAX {
                        &self.narrow_cons[g.cand as usize][ps]
                    } else {
                        &self.constraints[g.first as usize + ps]
                    };
                    if c.restitution > 0.0 && c.vn0 < -thresh {
                        let (a, b) = (c.a as usize, c.b as usize);
                        let n = Vec3::new(c.nx, c.ny, c.nz);
                        let ra = Vec3::new(c.rax, c.ray, c.raz);
                        let rb = Vec3::new(c.rbx, c.rby, c.rbz);
                        let vr = (self.bodies.vel(b) + self.bodies.ang_vel(b).cross(rb))
                            - (self.bodies.vel(a) + self.bodies.ang_vel(a).cross(ra));
                        let vn = vr.dot(n);
                        let target_vn = -c.restitution * c.vn0;
                        if vn < target_vn {
                            let imp = n * ((target_vn - vn) * c.normal_mass);
                            let (ma, mb) = (self.bodies.inv_mass[a], self.bodies.inv_mass[b]);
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
                    let n_imp = self.pair_cache.get(g.pair_idx as usize)
                        .and_then(|pc| pc.points.get(ps))
                        .map_or(c.normal_impulse, |pt| pt.normal_impulse);
                    if c.rolling_res > 0.0 && n_imp > 0.0 {
                        let (a, b) = (c.a as usize, c.b as usize);
                        let w_rel = self.bodies.ang_vel(b) - self.bodies.ang_vel(a);
                        let w_len2 = w_rel.length_squared();
                        if w_len2 > 1e-4 {
                            let w_len = w_len2.sqrt();
                            let axis = w_rel / w_len;
                            let k = self.bodies.apply_world_inv_inertia(a, axis).dot(axis)
                                + self.bodies.apply_world_inv_inertia(b, axis).dot(axis);
                            if k > 1e-10 {
                                let max_imp = c.rolling_res * n_imp * c.anchor_radius * roll_scale;
                                let imp = axis * (w_len / k).min(max_imp);
                                if self.bodies.inv_mass[a] > 0.0 {
                                    let dw = self.bodies.apply_world_inv_inertia(a, imp);
                                    self.bodies.wx[a] += dw.x; self.bodies.wy[a] += dw.y; self.bodies.wz[a] += dw.z;
                                }
                                if self.bodies.inv_mass[b] > 0.0 {
                                    let dw = self.bodies.apply_world_inv_inertia(b, imp);
                                    self.bodies.wx[b] -= dw.x; self.bodies.wy[b] -= dw.y; self.bodies.wz[b] -= dw.z;
                                }
                            }
                        }
                    }
                }
            }
        }
        let _ = unpack_color;
        self.collect_impacts_fast();
    }

    /// Gathers the strongest per-pair impact impulses strictly from `fast_groups`.
    fn collect_impacts_fast(&mut self) {
        if self.fast_groups.is_empty() {
            return;
        }
        let bodies = &self.bodies;
        let mut out = std::mem::take(&mut self.impacts);
        out.clear();
        for &gi in &self.fast_groups {
            let g = self.manifold_groups[gi as usize];
            let (a, b) = (g.a, g.b);
            let mut total_imp = 0.0f32;
            let mut max_speed = 0.0f32;
            let mut pt_acc = Vec3::ZERO;
            let mut best_n = Vec3::Y;
            let mut best_imp = 0.0f32;
            for ps in 0..g.count as usize {
                let c = if g.cand != u32::MAX {
                    &self.narrow_cons[g.cand as usize][ps]
                } else {
                    &self.constraints[g.first as usize + ps]
                };
                let imp = self.pair_cache.get(g.pair_idx as usize)
                    .and_then(|pc| pc.points.get(ps))
                    .map_or(c.normal_impulse, |pt| pt.normal_impulse);
                if imp > 0.05 && c.vn0 < -0.35 {
                    total_imp += imp;
                    let spd = -c.vn0;
                    if spd > max_speed { max_speed = spd; }
                    let pt = bodies.pos(a as usize) + Vec3::new(c.rax, c.ray, c.raz);
                    pt_acc += pt * imp;
                    if imp > best_imp {
                        best_imp = imp;
                        best_n = Vec3::new(c.nx, c.ny, c.nz);
                    }
                }
            }
            if total_imp > 0.1 {
                let (ai, bi) = (a as usize, b as usize);
                let hit = crate::types::Impact {
                    point: pt_acc / total_imp,
                    normal: best_n,
                    impulse: total_imp,
                    speed: max_speed,
                    mat_a: bodies.mat_kind[ai],
                    mat_b: bodies.mat_kind[bi],
                    body_a: BodyId { index: a, gen: bodies.gen[ai] },
                    body_b: BodyId { index: b, gen: bodies.gen[bi] },
                    is_footstep: false,
                };
                if out.len() < crate::types::MAX_IMPACTS {
                    out.push(hit);
                    if out.len() == crate::types::MAX_IMPACTS { out.sort_by(cmp_impact); }
                } else if cmp_impact(&hit, &out[crate::types::MAX_IMPACTS - 1]).is_lt() {
                    out[crate::types::MAX_IMPACTS - 1] = hit;
                    out.sort_by(cmp_impact);
                }
            }
        }
        if out.len() < crate::types::MAX_IMPACTS {
            out.sort_by(cmp_impact);
        }
        self.impacts = out;
    }

    pub(crate) fn run_ccd(&mut self, _dt: f32) {
        let len = self.active_bodies.len();
        for k in 0..len {
            let bi = self.active_bodies[k];
            let i = bi as usize;
            if !self.bodies.is_dynamic(i) || self.bodies.is_asleep(i) || !self.bodies.is_ccd(i) {
                continue;
            }
            let disp = Vec3::new(self.bodies.dpx[i], self.bodies.dpy[i], self.bodies.dpz[i]);
            let disp_len = disp.length();
            if disp_len < 1e-6 { continue; }
            let shape_a = match self.shapes.get(self.bodies.shape[i].index as usize)
                .and_then(|s| s.shape.as_ref())
            {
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
                if other != bi { self.overlap_scratch.push(other); }
            });
            self.overlap_scratch.sort_unstable();
            let (mut best_t, mut best_n) = (1.0f32, Vec3::Y);
            let (mut best_p, mut best_other) = (Vec3::ZERO, u32::MAX);
            for &bj in &self.overlap_scratch {
                let j = bj as usize;
                if !self.bodies.alive[j] || self.bodies.is_sensor(j) { continue; }
                let is_static = self.bodies.kind[j] == BodyKind::Static as u8;
                if !is_static && !self.bodies.is_ccd(j) { continue; }
                if !self.pair_allowed(i, j) { continue; }
                let Some(ref shape_b) = self.shapes[self.bodies.shape[j].index as usize].shape else {
                    continue;
                };
                let (pb, rb) = (self.bodies.pos(j), self.bodies.rot(j));
                let hit = if shape_b.is_convex() {
                    gjk_cast(&shape_a, start_p, rot_a, disp, shape_b, pb, rb, best_t)
                } else {
                    shape_cast_against(&shape_a, start_p, rot_a, disp, shape_b, pb, rb, best_t)
                };
                if let Some((t, pt, n)) = hit {
                    if t < best_t { best_t = t; best_n = n; best_p = pt; best_other = bj; }
                }
            }
            if best_other != u32::MAX {
                let skin_t = (0.001 / disp_len).min(best_t);
                let hit_pos = start_p + disp * (best_t - skin_t).max(0.0);
                self.bodies.px[i] = hit_pos.x;
                self.bodies.py[i] = hit_pos.y;
                self.bodies.pz[i] = hit_pos.z;
                let v = self.bodies.vel(i);
                let vn = v.dot(best_n);
                if vn < 0.0 {
                    let e = fmax(self.bodies.restitution[i], self.bodies.restitution[best_other as usize]);
                    let nv = v - best_n * ((1.0 + e) * vn);
                    self.bodies.vx[i] = nv.x; self.bodies.vy[i] = nv.y; self.bodies.vz[i] = nv.z;
                    self.events.push(ContactEvent {
                        kind: ContactEventKind::Hit,
                        a: BodyId { index: bi, gen: self.bodies.gen[i] },
                        b: BodyId { index: best_other, gen: self.bodies.gen[best_other as usize] },
                        is_sensor: false, point: best_p, normal: best_n, speed: -vn,
                    });
                }
            }
        }
    }

    pub fn snapshot(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.snapshot_to(&mut out);
        out
    }

    /// Behind what is there already, so that a list can be used again and again.
    pub fn snapshot_to(&self, out: &mut Vec<u8>) {
        save_world(self, out)
    }

    pub fn restore(&mut self, bytes: &[u8]) -> Result<(), PhysicsError> {
        load_world(self, bytes)
    }

    pub(crate) fn rebuild_tree(&mut self) {
        self.tree.clear();
        let n = self.bodies.len();
        self.body_nonconvex.clear();
        self.body_nonconvex.resize(n, 0);
        self.bounds.clear();
        self.bounds.resize(n, Aabb::EMPTY);
        for i in 0..n {
            if !self.bodies.alive[i] { continue; }
            if let Some(shape) = self.shape(self.bodies.shape[i]) {
                let nc = u8::from(!shape.is_convex());
                let bb = shape.world_bounds(self.bodies.pos(i), self.bodies.rot(i));
                self.body_nonconvex[i] = nc;
                self.bounds[i] = bb.grow(self.settings.speculative_distance);
                let proxy = self.tree.insert(bb, i as u32);
                self.bodies.proxy[i] = proxy;
            }
            self.bodies.update_world_inertia(i);
        }
        self.bodies.rebuild_awake();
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
            hash_u32(&mut h, p.color as u32);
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
}
