//! Wide 8-lane 2D TGS soft contact solver using `aero_math::F32x8`.

use aero_jobs::Pool;
use aero_math::F32x8;

#[derive(Clone, Copy, Debug, Default)]
pub struct ContactConstraint2D {
    pub a: u32,
    pub b: u32,
    pub pair_idx: u32,
    pub pt_slot: u8,
    pub nx: f32,
    pub ny: f32,
    pub rax: f32,
    pub ray: f32,
    pub rbx: f32,
    pub rby: f32,
    pub sep0: f32,
    pub n_mass: f32,
    pub t_mass: f32,
    pub friction: f32,
    pub restitution: f32,
    pub rolling_res: f32,
    pub vn0: f32,
    pub n_imp: f32,
    pub t_imp: f32,
    pub surface_speed: f32,
}

#[derive(Clone, Copy)]
pub struct WideContact2D8 {
    pub body_a: [u32; 8], pub body_b: [u32; 8], pub active: [bool; 8],
    pub nx: [f32; 8], pub ny: [f32; 8],
    pub rax: [f32; 8], pub ray: [f32; 8],
    pub rbx: [f32; 8], pub rby: [f32; 8],
    pub sep0: [f32; 8], pub n_mass: [f32; 8], pub t_mass: [f32; 8],
    pub friction: [f32; 8], pub n_imp: [f32; 8], pub t_imp: [f32; 8],
    pub surf: [f32; 8],
}

impl Default for WideContact2D8 {
    fn default() -> Self {
        Self {
            body_a: [0; 8], body_b: [0; 8], active: [false; 8],
            nx: [0.0; 8], ny: [1.0; 8],
            rax: [0.0; 8], ray: [0.0; 8], rbx: [0.0; 8], rby: [0.0; 8],
            sep0: [0.0; 8], n_mass: [0.0; 8], t_mass: [0.0; 8],
            friction: [0.0; 8], n_imp: [0.0; 8], t_imp: [0.0; 8], surf: [0.0; 8],
        }
    }
}

pub struct BodyView2D {
    pub vx: *mut f32, pub vy: *mut f32, pub w: *mut f32,
    pub dpx: *const f32, pub dpy: *const f32, pub da: *const f32,
    pub im: *const f32, pub ii: *const f32,
}
unsafe impl Sync for BodyView2D {}
unsafe impl Send for BodyView2D {}

#[derive(Clone, Copy)]
pub struct SoftParams2D {
    pub inv_h: f32, pub bias_rate: f32, pub mass_scale: f32,
    pub impulse_scale: f32, pub max_depen: f32, pub use_bias: bool,
}

impl SoftParams2D {
    pub fn soft(h: f32, hertz: f32, damp: f32, max_depen: f32) -> Self {
        let omega = 2.0 * aero_math::PI * hertz;
        let a1 = 2.0 * damp + h * omega;
        let a2 = h * omega * a1;
        let a3 = 1.0 / (1.0 + a2);
        Self {
            inv_h: if h > 1e-8 { 1.0 / h } else { 0.0 },
            bias_rate: omega / a1, mass_scale: a2 * a3, impulse_scale: a3, max_depen, use_bias: true,
        }
    }
    pub fn relax(h: f32) -> Self {
        Self {
            inv_h: if h > 1e-8 { 1.0 / h } else { 0.0 },
            bias_rate: 0.0, mass_scale: 1.0, impulse_scale: 0.0, max_depen: 0.0, use_bias: false,
        }
    }
}

pub fn pack_color(cs: &[ContactConstraint2D], order: &[u32], out: &mut Vec<WideContact2D8>) -> usize {
    let start = out.len();
    let mut i = 0usize;
    while i < order.len() {
        let mut w = WideContact2D8::default();
        for l in 0..8 {
            if i + l >= order.len() { break; }
            let c = &cs[order[i + l] as usize];
            w.active[l] = true; w.body_a[l] = c.a; w.body_b[l] = c.b;
            w.nx[l] = c.nx; w.ny[l] = c.ny;
            w.rax[l] = c.rax; w.ray[l] = c.ray; w.rbx[l] = c.rbx; w.rby[l] = c.rby;
            w.sep0[l] = c.sep0; w.n_mass[l] = c.n_mass; w.t_mass[l] = c.t_mass;
            w.friction[l] = c.friction; w.n_imp[l] = c.n_imp; w.t_imp[l] = c.t_imp;
            w.surf[l] = c.surface_speed;
        }
        out.push(w);
        i += 8;
    }
    out.len() - start
}

pub fn unpack_color(blocks: &[WideContact2D8], order: &[u32], cs: &mut [ContactConstraint2D]) {
    let mut i = 0usize;
    for w in blocks {
        for l in 0..8 {
            if i + l >= order.len() { return; }
            let c = &mut cs[order[i + l] as usize];
            c.n_imp = w.n_imp[l];
            c.t_imp = w.t_imp[l];
        }
        i += 8;
    }
}

pub fn solve_color_wide(pool: &Pool, blocks: &mut [WideContact2D8], v: &BodyView2D, p: SoftParams2D) {
    if blocks.is_empty() { return; }
    if blocks.len() < 16 {
        for w in blocks { solve_block_8(w, v, p); }
        return;
    }
    pool.slices(blocks, 8, |_s, chunk| {
        for w in chunk { solve_block_8(w, v, p); }
    });
}

#[inline(always)]
fn solve_block_8(w: &mut WideContact2D8, view: &BodyView2D, p: SoftParams2D) {
    let (mut vax, mut vay, mut wa) = ([0.0f32; 8], [0.0f32; 8], [0.0f32; 8]);
    let (mut vbx, mut vby, mut wb) = ([0.0f32; 8], [0.0f32; 8], [0.0f32; 8]);
    let (mut dpax, mut dpay, mut daa) = ([0.0f32; 8], [0.0f32; 8], [0.0f32; 8]);
    let (mut dpbx, mut dpby, mut dab) = ([0.0f32; 8], [0.0f32; 8], [0.0f32; 8]);
    let (mut ma, mut mb, mut ia, mut ib) = ([0.0f32; 8], [0.0f32; 8], [0.0f32; 8], [0.0f32; 8]);
    unsafe {
        for l in 0..8 {
            if !w.active[l] { continue; }
            let a = w.body_a[l] as usize;
            let b = w.body_b[l] as usize;
            vax[l] = *view.vx.add(a); vay[l] = *view.vy.add(a); wa[l] = *view.w.add(a);
            vbx[l] = *view.vx.add(b); vby[l] = *view.vy.add(b); wb[l] = *view.w.add(b);
            dpax[l] = *view.dpx.add(a); dpay[l] = *view.dpy.add(a); daa[l] = *view.da.add(a);
            dpbx[l] = *view.dpx.add(b); dpby[l] = *view.dpy.add(b); dab[l] = *view.da.add(b);
            ma[l] = *view.im.add(a); mb[l] = *view.im.add(b);
            ia[l] = *view.ii.add(a); ib[l] = *view.ii.add(b);
        }
    }
    let zero = F32x8::splat(0.0);
    let one = F32x8::splat(1.0);
    let (mut vax, mut vay, mut wa) = (F32x8::new(vax), F32x8::new(vay), F32x8::new(wa));
    let (mut vbx, mut vby, mut wb) = (F32x8::new(vbx), F32x8::new(vby), F32x8::new(wb));
    let (nx, ny) = (F32x8::new(w.nx), F32x8::new(w.ny));
    let (tx, ty) = (-ny, nx);
    let (rax, ray) = (F32x8::new(w.rax), F32x8::new(w.ray));
    let (rbx, rby) = (F32x8::new(w.rbx), F32x8::new(w.rby));
    let (ma, mb, ia, ib) = (F32x8::new(ma), F32x8::new(mb), F32x8::new(ia), F32x8::new(ib));

    let (mut bias, mut ms, mut ims) = (zero, one, zero);
    if p.use_bias {
        let q_a = F32x8::new(daa);
        let q_b = F32x8::new(dab);
        let drx = (F32x8::new(dpbx) - q_b * rby) - (F32x8::new(dpax) - q_a * ray);
        let dry = (F32x8::new(dpby) + q_b * rbx) - (F32x8::new(dpay) + q_a * rax);
        let sep = F32x8::new(w.sep0) + (drx * nx + dry * ny);
        let is_spec = zero.lt(sep);
        let pen = (sep + F32x8::splat(0.002)).min(zero);
        bias = is_spec.select(
            sep * F32x8::splat(p.inv_h),
            (pen * F32x8::splat(p.bias_rate)).max(F32x8::splat(-p.max_depen)),
        );
        ms = is_spec.select(one, F32x8::splat(p.mass_scale));
        ims = is_spec.select(zero, F32x8::splat(p.impulse_scale));
    }

    let rvx = (vbx - wb * rby) - (vax - wa * ray);
    let rvy = (vby + wb * rbx) - (vay + wa * rax);
    let vn = rvx * nx + rvy * ny;
    let old_n = F32x8::new(w.n_imp);
    let new_n = (old_n - ms * F32x8::new(w.n_mass) * (vn + bias) - ims * old_n).max(zero);
    let act_n = new_n - old_n;
    let (px, py) = (nx * act_n, ny * act_n);
    vax -= px * ma; vay -= py * ma; wa -= (rax * py - ray * px) * ia;
    vbx += px * mb; vby += py * mb; wb += (rbx * py - rby * px) * ib;

    let rvx = (vbx - wb * rby) - (vax - wa * ray);
    let rvy = (vby + wb * rbx) - (vay + wa * rax);
    // Subtract so positive `surface_speed` drives a box on a horizontal floor toward +X.
    let vt = rvx * tx + rvy * ty - F32x8::new(w.surf);
    let max_f = F32x8::new(w.friction) * new_n;
    let old_t = F32x8::new(w.t_imp);
    let new_t = (old_t - F32x8::new(w.t_mass) * vt).max(-max_f).min(max_f);
    let act_t = new_t - old_t;
    let (fx, fy) = (tx * act_t, ty * act_t);
    vax -= fx * ma; vay -= fy * ma; wa -= (rax * fy - ray * fx) * ia;
    vbx += fx * mb; vby += fy * mb; wb += (rbx * fy - rby * fx) * ib;

    w.n_imp = new_n.to_array();
    w.t_imp = new_t.to_array();
    let (vax, vay, wa) = (vax.to_array(), vay.to_array(), wa.to_array());
    let (vbx, vby, wb) = (vbx.to_array(), vby.to_array(), wb.to_array());
    let (ma_a, mb_a) = (ma.to_array(), mb.to_array());
    unsafe {
        for l in 0..8 {
            if !w.active[l] { continue; }
            if ma_a[l] > 0.0 {
                let a = w.body_a[l] as usize;
                *view.vx.add(a) = vax[l]; *view.vy.add(a) = vay[l]; *view.w.add(a) = wa[l];
            }
            if mb_a[l] > 0.0 {
                let b = w.body_b[l] as usize;
                *view.vx.add(b) = vbx[l]; *view.vy.add(b) = vby[l]; *view.w.add(b) = wb[l];
            }
        }
    }
}

pub fn solve_scalar(c: &mut ContactConstraint2D, view: &BodyView2D, p: SoftParams2D) {
    let (a, b) = (c.a as usize, c.b as usize);
    let (tx, ty) = (-c.ny, c.nx);
    unsafe {
        let (ma, mb, ia, ib) = (
            *view.im.add(a), *view.im.add(b), *view.ii.add(a), *view.ii.add(b),
        );
        let (mut vax, mut vay, mut wa) = (*view.vx.add(a), *view.vy.add(a), *view.w.add(a));
        let (mut vbx, mut vby, mut wb) = (*view.vx.add(b), *view.vy.add(b), *view.w.add(b));
        let (mut bias, mut ms, mut ims) = (0.0f32, 1.0f32, 0.0f32);
        if p.use_bias {
            let drx = (*view.dpx.add(b) - *view.da.add(b) * c.rby)
                - (*view.dpx.add(a) - *view.da.add(a) * c.ray);
            let dry = (*view.dpy.add(b) + *view.da.add(b) * c.rbx)
                - (*view.dpy.add(a) + *view.da.add(a) * c.rax);
            let sep = c.sep0 + drx * c.nx + dry * c.ny;
            if sep > 0.0 {
                bias = sep * p.inv_h;
            } else {
                bias = ((sep + 0.002).min(0.0) * p.bias_rate).max(-p.max_depen);
                ms = p.mass_scale;
                ims = p.impulse_scale;
            }
        }
        let vn = ((vbx - wb * c.rby) - (vax - wa * c.ray)) * c.nx
            + ((vby + wb * c.rbx) - (vay + wa * c.rax)) * c.ny;
        let old_n = c.n_imp;
        c.n_imp = (old_n - ms * c.n_mass * (vn + bias) - ims * old_n).max(0.0);
        let act_n = c.n_imp - old_n;
        let (px, py) = (c.nx * act_n, c.ny * act_n);
        if ma > 0.0 { vax -= px * ma; vay -= py * ma; wa -= (c.rax * py - c.ray * px) * ia; }
        if mb > 0.0 { vbx += px * mb; vby += py * mb; wb += (c.rbx * py - c.rby * px) * ib; }
        let vt = ((vbx - wb * c.rby) - (vax - wa * c.ray)) * tx
            + ((vby + wb * c.rbx) - (vay + wa * c.rax)) * ty - c.surface_speed;
        let max_f = c.friction * c.n_imp;
        let old_t = c.t_imp;
        c.t_imp = (old_t - c.t_mass * vt).clamp(-max_f, max_f);
        let act_t = c.t_imp - old_t;
        let (fx, fy) = (tx * act_t, ty * act_t);
        if ma > 0.0 {
            vax -= fx * ma; vay -= fy * ma; wa -= (c.rax * fy - c.ray * fx) * ia;
            *view.vx.add(a) = vax; *view.vy.add(a) = vay; *view.w.add(a) = wa;
        }
        if mb > 0.0 {
            vbx += fx * mb; vby += fy * mb; wb += (c.rbx * fy - c.rby * fx) * ib;
            *view.vx.add(b) = vbx; *view.vy.add(b) = vby; *view.w.add(b) = wb;
        }
    }
}
