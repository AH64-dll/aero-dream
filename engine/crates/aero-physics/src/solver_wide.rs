//! Wide 8-manifold TGS soft contact solver using `aero_math::F32x8`.
//!
//! Each SIMD lane holds one complete contact manifold (up to 4 points) between a unique pair
//! of bodies. Soft regularization (`mass_scale`, `impulse_scale`) balances the 4 over-constrained
//! corners of flat faces, alternating corner order eliminates directional tilt bias, and a final
//! zero-bias relax pass strips residual depenetration velocity so resting stacks hit zero speed.

use aero_jobs::Pool;
use aero_math::F32x8;

pub use crate::solver_scalar::{solve_scalar, warm_start_scalar};

/// One prepared scalar contact point belonging to a manifold.
#[derive(Clone, Copy, Debug, Default)]
pub struct ContactConstraint {
    pub a: u32,
    pub b: u32,
    pub pair_idx: u32,
    pub pt_slot: u8,
    pub nx: f32, pub ny: f32, pub nz: f32,
    pub t1x: f32, pub t1y: f32, pub t1z: f32,
    pub t2x: f32, pub t2y: f32, pub t2z: f32,
    pub rax: f32, pub ray: f32, pub raz: f32,
    pub rbx: f32, pub rby: f32, pub rbz: f32,
    pub sep0: f32,
    pub normal_mass: f32, pub t1_mass: f32, pub t2_mass: f32,
    pub friction: f32, pub restitution: f32, pub rolling_res: f32,
    pub vn0: f32,
    pub normal_impulse: f32, pub t1_impulse: f32, pub t2_impulse: f32, pub roll_impulse: f32,
    pub sv_t1: f32, pub sv_t2: f32,
    pub anchor_radius: f32,
    /// What both could be moved together when the masses here were found: `inv_mass` of A and B. With others it is no use.
    pub inv_masses: f32,
}

/// Group of 1..=4 constraints sharing `(a, b)` and normal so they solve in one colour lane.
#[derive(Clone, Copy, Debug)]
pub struct ManifoldGroup {
    pub a: u32,
    pub b: u32,
    pub first: u32,
    pub count: u8,
    /// Non-zero when either body moves fast or penetrates enough to need extra solver passes.
    pub fast: u8,
    /// When `!= u32::MAX`, constraints live directly at `narrow_cons[cand][0..count]`.
    pub cand: u32,
    pub pair_idx: u32,
}

/// Eight independent manifolds (up to 4 points each) packed in SoA form for `F32x8`.
#[derive(Clone, Copy)]
pub struct WideManifold8 {
    pub body_a: [u32; 8],
    pub body_b: [u32; 8],
    pub active: [bool; 8],
    pub count: u8,
    pub nx: [f32; 8], pub ny: [f32; 8], pub nz: [f32; 8],
    pub t1x: [f32; 8], pub t1y: [f32; 8], pub t1z: [f32; 8],
    pub t2x: [f32; 8], pub t2y: [f32; 8], pub t2z: [f32; 8],
    pub friction: [f32; 8],
    pub sv_t1: [f32; 8], pub sv_t2: [f32; 8],
    pub active_pt: [[f32; 8]; 4],
    pub rax: [[f32; 8]; 4], pub ray: [[f32; 8]; 4], pub raz: [[f32; 8]; 4],
    pub rbx: [[f32; 8]; 4], pub rby: [[f32; 8]; 4], pub rbz: [[f32; 8]; 4],
    pub sep0: [[f32; 8]; 4],
    pub n_mass: [[f32; 8]; 4], pub t1_mass: [[f32; 8]; 4], pub t2_mass: [[f32; 8]; 4],
    pub n_imp: [[f32; 8]; 4], pub t1_imp: [[f32; 8]; 4], pub t2_imp: [[f32; 8]; 4],
}

impl Default for WideManifold8 {
    fn default() -> Self {
        Self {
            body_a: [0; 8], body_b: [0; 8], active: [false; 8], count: 0,
            nx: [0.0; 8], ny: [1.0; 8], nz: [0.0; 8],
            t1x: [1.0; 8], t1y: [0.0; 8], t1z: [0.0; 8],
            t2x: [0.0; 8], t2y: [0.0; 8], t2z: [0.0; 8],
            friction: [0.0; 8], sv_t1: [0.0; 8], sv_t2: [0.0; 8],
            active_pt: [[0.0; 8]; 4],
            rax: [[0.0; 8]; 4], ray: [[0.0; 8]; 4], raz: [[0.0; 8]; 4],
            rbx: [[0.0; 8]; 4], rby: [[0.0; 8]; 4], rbz: [[0.0; 8]; 4],
            sep0: [[0.0; 8]; 4],
            n_mass: [[0.0; 8]; 4], t1_mass: [[0.0; 8]; 4], t2_mass: [[0.0; 8]; 4],
            n_imp: [[0.0; 8]; 4], t1_imp: [[0.0; 8]; 4], t2_imp: [[0.0; 8]; 4],
        }
    }
}

/// Mutable SoA body velocity and inverse-inertia view shared across disjoint colour lanes.
pub struct BodyVelView {
    pub vx: *mut f32, pub vy: *mut f32, pub vz: *mut f32,
    pub wx: *mut f32, pub wy: *mut f32, pub wz: *mut f32,
    pub dpx: *const f32, pub dpy: *const f32, pub dpz: *const f32,
    pub dqx: *const f32, pub dqy: *const f32, pub dqz: *const f32,
    pub inv_m: *const f32,
    pub ixx: *const f32, pub iyy: *const f32, pub izz: *const f32,
    pub ixy: *const f32, pub ixz: *const f32, pub iyz: *const f32,
}

unsafe impl Sync for BodyVelView {}
unsafe impl Send for BodyVelView {}

/// Soft-step solver parameters for one substep (Erin Catto's TGS Soft).
#[derive(Clone, Copy, Debug)]
pub struct SoftParams {
    pub inv_h: f32,
    pub bias_rate: f32,
    pub mass_scale: f32,
    pub impulse_scale: f32,
    pub max_depen: f32,
    pub use_bias: bool,
    pub rev_pts: bool,
    pub skip_quiet: bool,
}

impl SoftParams {
    pub fn soft(h: f32, hertz: f32, damping: f32, max_depen: f32, rev_pts: bool) -> Self {
        let omega = 2.0 * aero_math::PI * hertz;
        let a1 = 2.0 * damping + h * omega;
        let a2 = h * omega * a1;
        let a3 = 1.0 / (1.0 + a2);
        Self {
            inv_h: if h > 1e-8 { 1.0 / h } else { 0.0 },
            bias_rate: omega / a1,
            mass_scale: a2 * a3,
            impulse_scale: a3,
            max_depen,
            use_bias: true,
            rev_pts,
            skip_quiet: false,
        }
    }

    pub fn relax(h: f32, rev_pts: bool) -> Self {
        Self {
            inv_h: if h > 1e-8 { 1.0 / h } else { 0.0 },
            bias_rate: 0.0, mass_scale: 1.0, impulse_scale: 0.0,
            max_depen: 0.0, use_bias: false, rev_pts,
            skip_quiet: false,
        }
    }

    #[inline]
    pub fn with_skip_quiet(mut self, skip_quiet: bool) -> Self {
        self.skip_quiet = skip_quiet;
        self
    }
}

/// Packs one colour range into a pre-sized slice of `WideManifold8` blocks (parallelizable).
pub fn pack_color_into(
    groups: &[ManifoldGroup],
    constraints: &[ContactConstraint],
    narrow_cons: &[[ContactConstraint; 4]],
    order: &[u32],
    dst: &mut [WideManifold8],
) {
    let mut bi = 0usize;
    let mut i = 0usize;
    while i < order.len() {
        let mut w = WideManifold8::default();
        let mut max_pts = 0u8;
        for lane in 0..8 {
            if i + lane >= order.len() { break; }
            let g = groups[order[i + lane] as usize];
            if g.count == 0 { continue; }
            let slice: &[ContactConstraint] = if g.cand != u32::MAX {
                &narrow_cons[g.cand as usize][..]
            } else {
                &constraints[g.first as usize..]
            };
            let c0 = &slice[0];
            w.active[lane] = true;
            w.body_a[lane] = g.a; w.body_b[lane] = g.b;
            w.nx[lane] = c0.nx; w.ny[lane] = c0.ny; w.nz[lane] = c0.nz;
            w.t1x[lane] = c0.t1x; w.t1y[lane] = c0.t1y; w.t1z[lane] = c0.t1z;
            w.t2x[lane] = c0.t2x; w.t2y[lane] = c0.t2y; w.t2z[lane] = c0.t2z;
            w.friction[lane] = c0.friction;
            w.sv_t1[lane] = c0.sv_t1; w.sv_t2[lane] = c0.sv_t2;
            let pts = (g.count as usize).min(4);
            if pts as u8 > max_pts { max_pts = pts as u8; }
            for p in 0..pts {
                let c = &slice[p];
                w.active_pt[p][lane] = 1.0;
                w.rax[p][lane] = c.rax; w.ray[p][lane] = c.ray; w.raz[p][lane] = c.raz;
                w.rbx[p][lane] = c.rbx; w.rby[p][lane] = c.rby; w.rbz[p][lane] = c.rbz;
                w.sep0[p][lane] = c.sep0;
                w.n_mass[p][lane] = c.normal_mass;
                w.t1_mass[p][lane] = c.t1_mass;
                w.t2_mass[p][lane] = c.t2_mass;
                w.n_imp[p][lane] = c.normal_impulse;
                w.t1_imp[p][lane] = c.t1_impulse;
                w.t2_imp[p][lane] = c.t2_impulse;
            }
        }
        w.count = max_pts;
        dst[bi] = w;
        bi += 1;
        i += 8;
    }
}

/// Copies updated wide impulses back to the canonical scalar constraints array.
pub fn unpack_color(
    blocks: &[WideManifold8],
    groups: &[ManifoldGroup],
    order: &[u32],
    constraints: &mut [ContactConstraint],
    narrow_cons: &mut [[ContactConstraint; 4]],
) {
    let mut i = 0usize;
    for w in blocks {
        for lane in 0..8 {
            if i + lane >= order.len() { return; }
            let g = groups[order[i + lane] as usize];
            for p in 0..(g.count as usize).min(4) {
                let c = if g.cand != u32::MAX {
                    &mut narrow_cons[g.cand as usize][p]
                } else {
                    &mut constraints[g.first as usize + p]
                };
                c.normal_impulse = w.n_imp[p][lane];
                c.t1_impulse = w.t1_imp[p][lane];
                c.t2_impulse = w.t2_imp[p][lane];
            }
        }
        i += 8;
    }
}

/// Applies cached warm-start impulses in parallel across one disjoint colour batch.
pub fn warm_start_color_wide(pool: &Pool, blocks: &mut [WideManifold8], view: &BodyVelView) {
    if blocks.is_empty() { return; }
    if blocks.len() < 48 {
        for w in blocks { warm_block_8(w, view); }
        return;
    }
    pool.slices(blocks, 32, |_start, chunk| {
        for w in chunk { warm_block_8(w, view); }
    });
}

#[inline(always)]
fn warm_block_8(w: &WideManifold8, view: &BodyVelView) {
    if w.count == 0 { return; }
    let pts = w.count as usize;
    unsafe {
        for l in 0..8 {
            if !w.active[l] { continue; }
            let (a, b) = (w.body_a[l] as usize, w.body_b[l] as usize);
            let (ma, mb) = (*view.inv_m.add(a), *view.inv_m.add(b));
            let (mut dvx, mut dvy, mut dvz) = (0.0f32, 0.0f32, 0.0f32);
            let (mut dtax, mut dtay, mut dtaz) = (0.0f32, 0.0f32, 0.0f32);
            let (mut dtbx, mut dtby, mut dtbz) = (0.0f32, 0.0f32, 0.0f32);
            let (nx, ny, nz) = (w.nx[l], w.ny[l], w.nz[l]);
            let (t1x, t1y, t1z) = (w.t1x[l], w.t1y[l], w.t1z[l]);
            let (t2x, t2y, t2z) = (w.t2x[l], w.t2y[l], w.t2z[l]);
            for p in 0..pts {
                if w.active_pt[p][l] == 0.0 { continue; }
                let (ni, t1i, t2i) = (w.n_imp[p][l], w.t1_imp[p][l], w.t2_imp[p][l]);
                if ni == 0.0 && t1i == 0.0 && t2i == 0.0 { continue; }
                let px = nx * ni + t1x * t1i + t2x * t2i;
                let py = ny * ni + t1y * t1i + t2y * t2i;
                let pz = nz * ni + t1z * t1i + t2z * t2i;
                dvx += px; dvy += py; dvz += pz;
                if ma > 0.0 {
                    let (rx, ry, rz) = (w.rax[p][l], w.ray[p][l], w.raz[p][l]);
                    dtax += ry * pz - rz * py; dtay += rz * px - rx * pz; dtaz += rx * py - ry * px;
                }
                if mb > 0.0 {
                    let (rx, ry, rz) = (w.rbx[p][l], w.rby[p][l], w.rbz[p][l]);
                    dtbx += ry * pz - rz * py; dtby += rz * px - rx * pz; dtbz += rx * py - ry * px;
                }
            }
            if dvx == 0.0 && dvy == 0.0 && dvz == 0.0 { continue; }
            if ma > 0.0 {
                *view.vx.add(a) -= dvx * ma; *view.vy.add(a) -= dvy * ma; *view.vz.add(a) -= dvz * ma;
                *view.wx.add(a) -=
                    *view.ixx.add(a) * dtax + *view.ixy.add(a) * dtay + *view.ixz.add(a) * dtaz;
                *view.wy.add(a) -=
                    *view.ixy.add(a) * dtax + *view.iyy.add(a) * dtay + *view.iyz.add(a) * dtaz;
                *view.wz.add(a) -=
                    *view.ixz.add(a) * dtax + *view.iyz.add(a) * dtay + *view.izz.add(a) * dtaz;
            }
            if mb > 0.0 {
                *view.vx.add(b) += dvx * mb; *view.vy.add(b) += dvy * mb; *view.vz.add(b) += dvz * mb;
                *view.wx.add(b) +=
                    *view.ixx.add(b) * dtbx + *view.ixy.add(b) * dtby + *view.ixz.add(b) * dtbz;
                *view.wy.add(b) +=
                    *view.ixy.add(b) * dtbx + *view.iyy.add(b) * dtby + *view.iyz.add(b) * dtbz;
                *view.wz.add(b) +=
                    *view.ixz.add(b) * dtbx + *view.iyz.add(b) * dtby + *view.izz.add(b) * dtbz;
            }
        }
    }
}

/// Solves a slice of disjoint `WideManifold8` blocks in parallel across `pool`.
pub fn solve_color_wide(
    pool: &Pool,
    blocks: &mut [WideManifold8],
    view: &BodyVelView,
    params: SoftParams,
) {
    if blocks.is_empty() { return; }
    if blocks.len() < 48 {
        for w in blocks { solve_block_8(w, view, params); }
        return;
    }
    pool.slices(blocks, 16, |_start, chunk| {
        for w in chunk { solve_block_8(w, view, params); }
    });
}

#[inline(always)]
fn solve_block_8(w: &mut WideManifold8, view: &BodyVelView, params: SoftParams) {
    if w.count == 0 { return; }
    let (mut vax, mut vay, mut vaz) = ([0.0f32; 8], [0.0f32; 8], [0.0f32; 8]);
    let (mut wax, mut way, mut waz) = ([0.0f32; 8], [0.0f32; 8], [0.0f32; 8]);
    let (mut vbx, mut vby, mut vbz) = ([0.0f32; 8], [0.0f32; 8], [0.0f32; 8]);
    let (mut wbx, mut wby, mut wbz) = ([0.0f32; 8], [0.0f32; 8], [0.0f32; 8]);
    let (mut dpax, mut dpay, mut dpaz) = ([0.0f32; 8], [0.0f32; 8], [0.0f32; 8]);
    let (mut dpbx, mut dpby, mut dpbz) = ([0.0f32; 8], [0.0f32; 8], [0.0f32; 8]);
    let (mut dqax, mut dqay, mut dqaz) = ([0.0f32; 8], [0.0f32; 8], [0.0f32; 8]);
    let (mut dqbx, mut dqby, mut dqbz) = ([0.0f32; 8], [0.0f32; 8], [0.0f32; 8]);
    let (mut ma, mut mb) = ([0.0f32; 8], [0.0f32; 8]);
    let (mut aixx, mut aiyy, mut aizz) = ([0.0f32; 8], [0.0f32; 8], [0.0f32; 8]);
    let (mut aixy, mut aixz, mut aiyz) = ([0.0f32; 8], [0.0f32; 8], [0.0f32; 8]);
    let (mut bixx, mut biyy, mut bizz) = ([0.0f32; 8], [0.0f32; 8], [0.0f32; 8]);
    let (mut bixy, mut bixz, mut biyz) = ([0.0f32; 8], [0.0f32; 8], [0.0f32; 8]);

    unsafe {
        for l in 0..8 {
            if !w.active[l] { continue; }
            let (a, b) = (w.body_a[l] as usize, w.body_b[l] as usize);
            vax[l] = *view.vx.add(a); vay[l] = *view.vy.add(a); vaz[l] = *view.vz.add(a);
            wax[l] = *view.wx.add(a); way[l] = *view.wy.add(a); waz[l] = *view.wz.add(a);
            vbx[l] = *view.vx.add(b); vby[l] = *view.vy.add(b); vbz[l] = *view.vz.add(b);
            wbx[l] = *view.wx.add(b); wby[l] = *view.wy.add(b); wbz[l] = *view.wz.add(b);
            if params.use_bias {
                dpax[l] = *view.dpx.add(a); dpay[l] = *view.dpy.add(a); dpaz[l] = *view.dpz.add(a);
                dpbx[l] = *view.dpx.add(b); dpby[l] = *view.dpy.add(b); dpbz[l] = *view.dpz.add(b);
                dqax[l] = *view.dqx.add(a); dqay[l] = *view.dqy.add(a); dqaz[l] = *view.dqz.add(a);
                dqbx[l] = *view.dqx.add(b); dqby[l] = *view.dqy.add(b); dqbz[l] = *view.dqz.add(b);
            }
            ma[l] = *view.inv_m.add(a); mb[l] = *view.inv_m.add(b);
            aixx[l] = *view.ixx.add(a); aiyy[l] = *view.iyy.add(a); aizz[l] = *view.izz.add(a);
            aixy[l] = *view.ixy.add(a); aixz[l] = *view.ixz.add(a); aiyz[l] = *view.iyz.add(a);
            bixx[l] = *view.ixx.add(b); biyy[l] = *view.iyy.add(b); bizz[l] = *view.izz.add(b);
            bixy[l] = *view.ixy.add(b); bixz[l] = *view.ixz.add(b); biyz[l] = *view.iyz.add(b);
        }
    }

    if params.skip_quiet {
        let mut quiet = true;
        for l in 0..8 {
            if !w.active[l] { continue; }
            let va2 = vax[l] * vax[l] + vay[l] * vay[l] + vaz[l] * vaz[l];
            let vb2 = vbx[l] * vbx[l] + vby[l] * vby[l] + vbz[l] * vbz[l];
            let wa2 = wax[l] * wax[l] + way[l] * way[l] + waz[l] * waz[l];
            let wb2 = wbx[l] * wbx[l] + wby[l] * wby[l] + wbz[l] * wbz[l];
            if va2 > 0.0025 || vb2 > 0.0025 || wa2 > 0.01 || wb2 > 0.01 {
                quiet = false;
                break;
            }
            if params.use_bias {
                for p in 0..w.count as usize {
                    if w.active_pt[p][l] != 0.0 && w.sep0[p][l] < -0.004 {
                        quiet = false;
                        break;
                    }
                }
                if !quiet { break; }
            }
        }
        if quiet { return; }
    }

    let zero = F32x8::splat(0.0);
    let one = F32x8::splat(1.0);
    let slop = F32x8::splat(0.002);
    let bias_rate = F32x8::splat(params.bias_rate);
    let max_depen = F32x8::splat(-params.max_depen);
    let inv_h = F32x8::splat(params.inv_h);
    let p_ms = F32x8::splat(params.mass_scale);
    let p_ims = F32x8::splat(params.impulse_scale);
    let eps = F32x8::splat(1e-12);
    let (mut vax, mut vay, mut vaz) = (F32x8::new(vax), F32x8::new(vay), F32x8::new(vaz));
    let (mut wax, mut way, mut waz) = (F32x8::new(wax), F32x8::new(way), F32x8::new(waz));
    let (mut vbx, mut vby, mut vbz) = (F32x8::new(vbx), F32x8::new(vby), F32x8::new(vbz));
    let (mut wbx, mut wby, mut wbz) = (F32x8::new(wbx), F32x8::new(wby), F32x8::new(wbz));
    let (nx, ny, nz) = (F32x8::new(w.nx), F32x8::new(w.ny), F32x8::new(w.nz));
    let (t1x, t1y, t1z) = (F32x8::new(w.t1x), F32x8::new(w.t1y), F32x8::new(w.t1z));
    let (t2x, t2y, t2z) = (F32x8::new(w.t2x), F32x8::new(w.t2y), F32x8::new(w.t2z));
    let fric = F32x8::new(w.friction);
    let (sv1, sv2) = (F32x8::new(w.sv_t1), F32x8::new(w.sv_t2));
    let (ma, mb) = (F32x8::new(ma), F32x8::new(mb));
    let (aixx, aiyy, aizz) = (F32x8::new(aixx), F32x8::new(aiyy), F32x8::new(aizz));
    let (aixy, aixz, aiyz) = (F32x8::new(aixy), F32x8::new(aixz), F32x8::new(aiyz));
    let (bixx, biyy, bizz) = (F32x8::new(bixx), F32x8::new(biyy), F32x8::new(bizz));
    let (bixy, bixz, biyz) = (F32x8::new(bixy), F32x8::new(bixz), F32x8::new(biyz));
    let (dpx, dpy, dpz) = (
        F32x8::new(dpbx) - F32x8::new(dpax),
        F32x8::new(dpby) - F32x8::new(dpay),
        F32x8::new(dpbz) - F32x8::new(dpaz),
    );
    let (qax, qay, qaz) = (F32x8::new(dqax), F32x8::new(dqay), F32x8::new(dqaz));
    let (qbx, qby, qbz) = (F32x8::new(dqbx), F32x8::new(dqby), F32x8::new(dqbz));
    let pts = w.count as usize;

    for pi in 0..pts {
        let p = if params.rev_pts { pts - 1 - pi } else { pi };
        let mask = F32x8::new(w.active_pt[p]);
        let (rax, ray, raz) = (
            F32x8::new(w.rax[p]), F32x8::new(w.ray[p]), F32x8::new(w.raz[p]),
        );
        let (rbx, rby, rbz) = (
            F32x8::new(w.rbx[p]), F32x8::new(w.rby[p]), F32x8::new(w.rbz[p]),
        );
        let old_n = F32x8::new(w.n_imp[p]);
        let (mut bias, mut ms, mut ims) = (zero, one, zero);
        if params.use_bias {
            let drx = (qby * rbz - qbz * rby) - (qay * raz - qaz * ray) + dpx;
            let dry = (qbz * rbx - qbx * rbz) - (qaz * rax - qax * raz) + dpy;
            let drz = (qbx * rby - qby * rbx) - (qax * ray - qay * rax) + dpz;
            let sep = F32x8::new(w.sep0[p]) + (drx * nx + dry * ny + drz * nz);
            let is_spec = zero.lt(sep);
            let soft_bias = ((sep + slop).min(zero) * bias_rate).max(max_depen);
            bias = is_spec.select(sep * inv_h, soft_bias);
            ms = is_spec.select(one, p_ms);
            ims = is_spec.select(zero, p_ims);
        }
        let rvx = (vbx + (wby * rbz - wbz * rby)) - (vax + (way * raz - waz * ray));
        let rvy = (vby + (wbz * rbx - wbx * rbz)) - (vay + (waz * rax - wax * raz));
        let rvz = (vbz + (wbx * rby - wby * rbx)) - (vaz + (wax * ray - way * rax));
        let vn = rvx * nx + rvy * ny + rvz * nz;
        let d_imp = -ms * F32x8::new(w.n_mass[p]) * (vn + bias) - ims * old_n;
        let new_n = (old_n + d_imp).max(zero);
        let act_n = (new_n - old_n) * mask;
        w.n_imp[p] = (old_n + act_n).to_array();
        let (px, py, pz) = (nx * act_n, ny * act_n, nz * act_n);
        vax -= px * ma; vay -= py * ma; vaz -= pz * ma;
        vbx += px * mb; vby += py * mb; vbz += pz * mb;
        let (tax, tay, taz) = (ray * pz - raz * py, raz * px - rax * pz, rax * py - ray * px);
        let (tbx, tby, tbz) = (rby * pz - rbz * py, rbz * px - rbx * pz, rbx * py - rby * px);
        wax -= aixx * tax + aixy * tay + aixz * taz;
        way -= aixy * tax + aiyy * tay + aiyz * taz;
        waz -= aixz * tax + aiyz * tay + aizz * taz;
        wbx += bixx * tbx + bixy * tby + bixz * tbz;
        wby += bixy * tbx + biyy * tby + biyz * tbz;
        wbz += bixz * tbx + biyz * tby + bizz * tbz;
    }

    for pi in 0..pts {
        let p = if params.rev_pts { pts - 1 - pi } else { pi };
        let mask = F32x8::new(w.active_pt[p]);
        let (rax, ray, raz) = (F32x8::new(w.rax[p]), F32x8::new(w.ray[p]), F32x8::new(w.raz[p]));
        let (rbx, rby, rbz) = (F32x8::new(w.rbx[p]), F32x8::new(w.rby[p]), F32x8::new(w.rbz[p]));
        let rvx = (vbx + (wby * rbz - wbz * rby)) - (vax + (way * raz - waz * ray));
        let rvy = (vby + (wbz * rbx - wbx * rbz)) - (vay + (waz * rax - wax * raz));
        let rvz = (vbz + (wbx * rby - wby * rbx)) - (vaz + (wax * ray - way * rax));
        let vt1 = rvx * t1x + rvy * t1y + rvz * t1z + sv1;
        let vt2 = rvx * t2x + rvy * t2y + rvz * t2z + sv2;
        let max_f = fric * F32x8::new(w.n_imp[p]);
        let old_t1 = F32x8::new(w.t1_imp[p]);
        let old_t2 = F32x8::new(w.t2_imp[p]);
        let mut new_t1 = old_t1 - F32x8::new(w.t1_mass[p]) * vt1;
        let mut new_t2 = old_t2 - F32x8::new(w.t2_mass[p]) * vt2;
        let len2 = new_t1 * new_t1 + new_t2 * new_t2;
        let exceed = (max_f * max_f).lt(len2);
        let scale = max_f / len2.sqrt().max(eps);
        new_t1 = exceed.select(new_t1 * scale, new_t1);
        new_t2 = exceed.select(new_t2 * scale, new_t2);
        let act_t1 = (new_t1 - old_t1) * mask;
        let act_t2 = (new_t2 - old_t2) * mask;
        w.t1_imp[p] = (old_t1 + act_t1).to_array();
        w.t2_imp[p] = (old_t2 + act_t2).to_array();
        let fx = t1x * act_t1 + t2x * act_t2;
        let fy = t1y * act_t1 + t2y * act_t2;
        let fz = t1z * act_t1 + t2z * act_t2;
        vax -= fx * ma; vay -= fy * ma; vaz -= fz * ma;
        vbx += fx * mb; vby += fy * mb; vbz += fz * mb;
        let (tax, tay, taz) = (ray * fz - raz * fy, raz * fx - rax * fz, rax * fy - ray * fx);
        let (tbx, tby, tbz) = (rby * fz - rbz * fy, rbz * fx - rbx * fz, rbx * fy - rby * fx);
        wax -= aixx * tax + aixy * tay + aixz * taz;
        way -= aixy * tax + aiyy * tay + aiyz * taz;
        waz -= aixz * tax + aiyz * tay + aizz * taz;
        wbx += bixx * tbx + bixy * tby + bixz * tbz;
        wby += bixy * tbx + biyy * tby + biyz * tbz;
        wbz += bixz * tbx + biyz * tby + bizz * tbz;
    }

    let (vax, vay, vaz) = (vax.to_array(), vay.to_array(), vaz.to_array());
    let (wax, way, waz) = (wax.to_array(), way.to_array(), waz.to_array());
    let (vbx, vby, vbz) = (vbx.to_array(), vby.to_array(), vbz.to_array());
    let (wbx, wby, wbz) = (wbx.to_array(), wby.to_array(), wbz.to_array());
    let (ma_a, mb_a) = (ma.to_array(), mb.to_array());
    unsafe {
        for l in 0..8 {
            if !w.active[l] { continue; }
            if ma_a[l] > 0.0 {
                let a = w.body_a[l] as usize;
                *view.vx.add(a) = vax[l]; *view.vy.add(a) = vay[l]; *view.vz.add(a) = vaz[l];
                *view.wx.add(a) = wax[l]; *view.wy.add(a) = way[l]; *view.wz.add(a) = waz[l];
            }
            if mb_a[l] > 0.0 {
                let b = w.body_b[l] as usize;
                *view.vx.add(b) = vbx[l]; *view.vy.add(b) = vby[l]; *view.vz.add(b) = vbz[l];
                *view.wx.add(b) = wbx[l]; *view.wy.add(b) = wby[l]; *view.wz.add(b) = wbz[l];
            }
        }
    }
}
