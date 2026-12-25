//! 2D constraint preparation, warm starting, wide contact solving, restitution, and CCD.

use crate::collide::ContactPoint2D;
use crate::color::{OVERFLOW_COLOR, PARALLEL_COLORS};
use crate::solver_wide::{
    solve_color_wide, solve_scalar, BodyView2D, ContactConstraint2D, SoftParams2D,
};
use crate::types::{fmax, BodyId2D, BodyKind2D, QueryFilter2D};
use crate::world::{CachedContact2D, World2D};
use aero_jobs::Pool;
use aero_math::Vec2;

impl World2D {
    pub(crate) fn pair_allowed(&self, a: usize, b: usize) -> bool {
        let bs = &self.bodies;
        if !bs.alive[a] || !bs.alive[b] {
            return false;
        }
        if bs.kind[a] != BodyKind2D::Dynamic as u8 && bs.kind[b] != BodyKind2D::Dynamic as u8 {
            return false;
        }
        if bs.is_asleep(a) && (!bs.is_dynamic(b) || bs.is_asleep(b)) {
            return false;
        }
        if (bs.layer[a] & bs.mask[b]) == 0 || (bs.layer[b] & bs.mask[a]) == 0 {
            return false;
        }
        bs.ignore_group[a] == 0 || bs.ignore_group[a] != bs.ignore_group[b]
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prep_constraint(
        &self,
        a: u32,
        b: u32,
        pi: u32,
        slot: u8,
        n: Vec2,
        cp: &ContactPoint2D,
        warm: Option<&CachedContact2D>,
    ) -> ContactConstraint2D {
        let (ai, bi) = (a as usize, b as usize);
        let mid = (cp.point_a + cp.point_b) * 0.5;
        let ra = mid - self.bodies.pos(ai);
        let rb = mid - self.bodies.pos(bi);
        let t = Vec2::new(-n.y, n.x);
        let (rna, rnb) = (ra.cross(n), rb.cross(n));
        let kn = self.bodies.inv_mass[ai]
            + self.bodies.inv_mass[bi]
            + rna * rna * self.bodies.inv_inertia[ai]
            + rnb * rnb * self.bodies.inv_inertia[bi];
        let (rta, rtb) = (ra.cross(t), rb.cross(t));
        let kt = self.bodies.inv_mass[ai]
            + self.bodies.inv_mass[bi]
            + rta * rta * self.bodies.inv_inertia[ai]
            + rtb * rtb * self.bodies.inv_inertia[bi];
        let va = self.bodies.vel(ai)
            + Vec2::new(-self.bodies.w[ai] * ra.y, self.bodies.w[ai] * ra.x);
        let vb = self.bodies.vel(bi)
            + Vec2::new(-self.bodies.w[bi] * rb.y, self.bodies.w[bi] * rb.x);
        let (ni, ti) = match warm {
            Some(w) => (w.n_imp, w.t_imp),
            None => (0.0, 0.0),
        };
        ContactConstraint2D {
            a,
            b,
            pair_idx: pi,
            pt_slot: slot,
            nx: n.x,
            ny: n.y,
            rax: ra.x,
            ray: ra.y,
            rbx: rb.x,
            rby: rb.y,
            sep0: cp.separation,
            n_mass: if kn > 1e-10 { 1.0 / kn } else { 0.0 },
            t_mass: if kt > 1e-10 { 1.0 / kt } else { 0.0 },
            friction: (self.bodies.friction[ai] * self.bodies.friction[bi]).sqrt(),
            restitution: fmax(self.bodies.restitution[ai], self.bodies.restitution[bi]),
            rolling_res: (self.bodies.rolling_res[ai] * self.bodies.rolling_res[bi]).sqrt(),
            vn0: (vb - va).dot(n),
            n_imp: ni,
            t_imp: ti,
            surface_speed: self.bodies.surface_speed[bi] - self.bodies.surface_speed[ai],
        }
    }

    pub(crate) fn warm_start(&mut self) {
        for c in &self.constraints {
            if c.n_imp == 0.0 && c.t_imp == 0.0 {
                continue;
            }
            let (a, b) = (c.a as usize, c.b as usize);
            let (tx, ty) = (-c.ny, c.nx);
            let (px, py) = (c.nx * c.n_imp + tx * c.t_imp, c.ny * c.n_imp + ty * c.t_imp);
            let (ma, mb) = (self.bodies.inv_mass[a], self.bodies.inv_mass[b]);
            if ma > 0.0 {
                self.bodies.vx[a] -= px * ma;
                self.bodies.vy[a] -= py * ma;
                self.bodies.w[a] -= (c.rax * py - c.ray * px) * self.bodies.inv_inertia[a];
            }
            if mb > 0.0 {
                self.bodies.vx[b] += px * mb;
                self.bodies.vy[b] += py * mb;
                self.bodies.w[b] += (c.rbx * py - c.rby * px) * self.bodies.inv_inertia[b];
            }
        }
    }

    pub(crate) fn solve_contacts(&mut self, pool: &Pool, p: SoftParams2D, reverse: bool) {
        let view = BodyView2D {
            vx: self.bodies.vx.as_mut_ptr(),
            vy: self.bodies.vy.as_mut_ptr(),
            w: self.bodies.w.as_mut_ptr(),
            dpx: self.bodies.dpx.as_ptr(),
            dpy: self.bodies.dpy.as_ptr(),
            da: self.bodies.da.as_ptr(),
            im: self.bodies.inv_mass.as_ptr(),
            ii: self.bodies.inv_inertia.as_ptr(),
        };
        if reverse {
            for c in (0..PARALLEL_COLORS).rev() {
                let r = self.ranges[c].clone();
                if !r.is_empty() {
                    solve_color_wide(pool, &mut self.blocks[r], &view, p);
                }
            }
        } else {
            for c in 0..PARALLEL_COLORS {
                let r = self.ranges[c].clone();
                if !r.is_empty() {
                    solve_color_wide(pool, &mut self.blocks[r], &view, p);
                }
            }
        }
        let ov = self.colorer.color_range(OVERFLOW_COLOR);
        for &ci in &self.colorer.order[ov] {
            solve_scalar(&mut self.constraints[ci as usize], &view, p);
        }
    }

    pub(crate) fn apply_restitution(&mut self) {
        let thresh = self.settings.restitution_threshold;
        for c in &self.constraints {
            if c.restitution <= 0.0 || c.vn0 >= -thresh {
                continue;
            }
            let (a, b) = (c.a as usize, c.b as usize);
            let n = Vec2::new(c.nx, c.ny);
            let ra = Vec2::new(c.rax, c.ray);
            let rb = Vec2::new(c.rbx, c.rby);
            let va = self.bodies.vel(a)
                + Vec2::new(-self.bodies.w[a] * ra.y, self.bodies.w[a] * ra.x);
            let vb = self.bodies.vel(b)
                + Vec2::new(-self.bodies.w[b] * rb.y, self.bodies.w[b] * rb.x);
            let vn = (vb - va).dot(n);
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

    pub(crate) fn run_ccd(&mut self) {
        let active_len = self.active.len();
        let mut filter = QueryFilter2D::default();
        filter.include_dynamic = false;
        for k in 0..active_len {
            let bi = self.active[k];
            let i = bi as usize;
            if !self.bodies.is_dynamic(i) || self.bodies.is_asleep(i) || !self.bodies.is_ccd(i) {
                continue;
            }
            let disp = Vec2::new(self.bodies.dpx[i], self.bodies.dpy[i]);
            let d_len = disp.length();
            if d_len < 1e-5 {
                continue;
            }
            let Some(sh) = self.shape(self.bodies.shape[i]).cloned() else {
                continue;
            };
            let start = self.bodies.pos(i) - disp;
            filter.ignore_body = BodyId2D { index: bi, gen: self.bodies.gen[i] };
            if let Some(hit) = self.shape_cast(&sh, start, self.bodies.angle[i], disp, &filter) {
                let skin = (0.001 / d_len).min(hit.t);
                let p = start + disp * (hit.t - skin).max(0.0);
                self.bodies.px[i] = p.x;
                self.bodies.py[i] = p.y;
                let v = self.bodies.vel(i);
                let vn = v.dot(hit.normal);
                if vn < 0.0 {
                    let e = fmax(
                        self.bodies.restitution[i],
                        self.bodies.restitution[hit.body.index as usize],
                    );
                    let nv = v - hit.normal * ((1.0 + e) * vn);
                    self.bodies.vx[i] = nv.x;
                    self.bodies.vy[i] = nv.y;
                }
            }
        }
    }
}
