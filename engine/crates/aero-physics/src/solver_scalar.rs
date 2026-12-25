//! Scalar overflow contact solver matching `solver_wide` TGS soft semantics exactly.

use crate::solver_wide::{BodyVelView, ContactConstraint, SoftParams};

/// Applies a cached scalar constraint impulse during warm starting.
pub fn warm_start_scalar(c: &ContactConstraint, view: &BodyVelView) {
    if c.normal_impulse == 0.0 && c.t1_impulse == 0.0 && c.t2_impulse == 0.0 {
        return;
    }
    let (a, b) = (c.a as usize, c.b as usize);
    let px = c.nx * c.normal_impulse + c.t1x * c.t1_impulse + c.t2x * c.t2_impulse;
    let py = c.ny * c.normal_impulse + c.t1y * c.t1_impulse + c.t2y * c.t2_impulse;
    let pz = c.nz * c.normal_impulse + c.t1z * c.t1_impulse + c.t2z * c.t2_impulse;
    unsafe {
        let (ma, mb) = (*view.inv_m.add(a), *view.inv_m.add(b));
        if ma > 0.0 {
            *view.vx.add(a) -= px * ma; *view.vy.add(a) -= py * ma; *view.vz.add(a) -= pz * ma;
            let (tx, ty, tz) = (c.ray * pz - c.raz * py, c.raz * px - c.rax * pz, c.rax * py - c.ray * px);
            *view.wx.add(a) -= *view.ixx.add(a) * tx + *view.ixy.add(a) * ty + *view.ixz.add(a) * tz;
            *view.wy.add(a) -= *view.ixy.add(a) * tx + *view.iyy.add(a) * ty + *view.iyz.add(a) * tz;
            *view.wz.add(a) -= *view.ixz.add(a) * tx + *view.iyz.add(a) * ty + *view.izz.add(a) * tz;
        }
        if mb > 0.0 {
            *view.vx.add(b) += px * mb; *view.vy.add(b) += py * mb; *view.vz.add(b) += pz * mb;
            let (tx, ty, tz) = (c.rby * pz - c.rbz * py, c.rbz * px - c.rbx * pz, c.rbx * py - c.rby * px);
            *view.wx.add(b) += *view.ixx.add(b) * tx + *view.ixy.add(b) * ty + *view.ixz.add(b) * tz;
            *view.wy.add(b) += *view.ixy.add(b) * tx + *view.iyy.add(b) * ty + *view.iyz.add(b) * tz;
            *view.wz.add(b) += *view.ixz.add(b) * tx + *view.iyz.add(b) * ty + *view.izz.add(b) * tz;
        }
    }
}

/// Scalar TGS soft solver for overflow colour constraints.
pub fn solve_scalar(c: &mut ContactConstraint, view: &BodyVelView, params: SoftParams) {
    let (a, b) = (c.a as usize, c.b as usize);
    unsafe {
        let (ma, mb) = (*view.inv_m.add(a), *view.inv_m.add(b));
        let (mut vax, mut vay, mut vaz) = (*view.vx.add(a), *view.vy.add(a), *view.vz.add(a));
        let (mut wax, mut way, mut waz) = (*view.wx.add(a), *view.wy.add(a), *view.wz.add(a));
        let (mut vbx, mut vby, mut vbz) = (*view.vx.add(b), *view.vy.add(b), *view.vz.add(b));
        let (mut wbx, mut wby, mut wbz) = (*view.wx.add(b), *view.wy.add(b), *view.wz.add(b));
        let (mut bias, mut ms, mut ims) = (0.0f32, 1.0f32, 0.0f32);
        if params.use_bias {
            let drx = (*view.dqy.add(b) * c.rbz - *view.dqz.add(b) * c.rby)
                - (*view.dqy.add(a) * c.raz - *view.dqz.add(a) * c.ray)
                + (*view.dpx.add(b) - *view.dpx.add(a));
            let dry = (*view.dqz.add(b) * c.rbx - *view.dqx.add(b) * c.rbz)
                - (*view.dqz.add(a) * c.rax - *view.dqx.add(a) * c.raz)
                + (*view.dpy.add(b) - *view.dpy.add(a));
            let drz = (*view.dqx.add(b) * c.rby - *view.dqy.add(b) * c.rbx)
                - (*view.dqx.add(a) * c.ray - *view.dqy.add(a) * c.rax)
                + (*view.dpz.add(b) - *view.dpz.add(a));
            let sep = c.sep0 + drx * c.nx + dry * c.ny + drz * c.nz;
            if sep > 0.0 {
                bias = sep * params.inv_h;
            } else {
                bias = ((sep + 0.002).min(0.0) * params.bias_rate).max(-params.max_depen);
                ms = params.mass_scale;
                ims = params.impulse_scale;
            }
        }
        let rvx = (vbx + (wby * c.rbz - wbz * c.rby)) - (vax + (way * c.raz - waz * c.ray));
        let rvy = (vby + (wbz * c.rbx - wbx * c.rbz)) - (vay + (waz * c.rax - wax * c.raz));
        let rvz = (vbz + (wbx * c.rby - wby * c.rbx)) - (vaz + (wax * c.ray - way * c.rax));
        let vn = rvx * c.nx + rvy * c.ny + rvz * c.nz;
        let old_n = c.normal_impulse;
        c.normal_impulse = (old_n - ms * c.normal_mass * (vn + bias) - ims * old_n).max(0.0);
        let act_n = c.normal_impulse - old_n;
        let (px, py, pz) = (c.nx * act_n, c.ny * act_n, c.nz * act_n);
        if ma > 0.0 {
            vax -= px * ma; vay -= py * ma; vaz -= pz * ma;
            let (tx, ty, tz) = (c.ray * pz - c.raz * py, c.raz * px - c.rax * pz, c.rax * py - c.ray * px);
            wax -= *view.ixx.add(a) * tx + *view.ixy.add(a) * ty + *view.ixz.add(a) * tz;
            way -= *view.ixy.add(a) * tx + *view.iyy.add(a) * ty + *view.iyz.add(a) * tz;
            waz -= *view.ixz.add(a) * tx + *view.iyz.add(a) * ty + *view.izz.add(a) * tz;
        }
        if mb > 0.0 {
            vbx += px * mb; vby += py * mb; vbz += pz * mb;
            let (tx, ty, tz) = (c.rby * pz - c.rbz * py, c.rbz * px - c.rbx * pz, c.rbx * py - c.rby * px);
            wbx += *view.ixx.add(b) * tx + *view.ixy.add(b) * ty + *view.ixz.add(b) * tz;
            wby += *view.ixy.add(b) * tx + *view.iyy.add(b) * ty + *view.iyz.add(b) * tz;
            wbz += *view.ixz.add(b) * tx + *view.iyz.add(b) * ty + *view.izz.add(b) * tz;
        }
        let rvx = (vbx + (wby * c.rbz - wbz * c.rby)) - (vax + (way * c.raz - waz * c.ray));
        let rvy = (vby + (wbz * c.rbx - wbx * c.rbz)) - (vay + (waz * c.rax - wax * c.raz));
        let rvz = (vbz + (wbx * c.rby - wby * c.rbx)) - (vaz + (wax * c.ray - way * c.rax));
        let vt1 = rvx * c.t1x + rvy * c.t1y + rvz * c.t1z + c.sv_t1;
        let vt2 = rvx * c.t2x + rvy * c.t2y + rvz * c.t2z + c.sv_t2;
        let max_f = c.friction * c.normal_impulse;
        let mut nt1 = c.t1_impulse - c.t1_mass * vt1;
        let mut nt2 = c.t2_impulse - c.t2_mass * vt2;
        let len2 = nt1 * nt1 + nt2 * nt2;
        if len2 > max_f * max_f {
            let s = max_f / len2.sqrt().max(1e-12);
            nt1 *= s; nt2 *= s;
        }
        let (at1, at2) = (nt1 - c.t1_impulse, nt2 - c.t2_impulse);
        c.t1_impulse = nt1; c.t2_impulse = nt2;
        let (fx, fy, fz) = (
            c.t1x * at1 + c.t2x * at2, c.t1y * at1 + c.t2y * at2, c.t1z * at1 + c.t2z * at2,
        );
        if ma > 0.0 {
            vax -= fx * ma; vay -= fy * ma; vaz -= fz * ma;
            let (tx, ty, tz) = (c.ray * fz - c.raz * fy, c.raz * fx - c.rax * fz, c.rax * fy - c.ray * fx);
            wax -= *view.ixx.add(a) * tx + *view.ixy.add(a) * ty + *view.ixz.add(a) * tz;
            way -= *view.ixy.add(a) * tx + *view.iyy.add(a) * ty + *view.iyz.add(a) * tz;
            waz -= *view.ixz.add(a) * tx + *view.iyz.add(a) * ty + *view.izz.add(a) * tz;
            *view.vx.add(a) = vax; *view.vy.add(a) = vay; *view.vz.add(a) = vaz;
            *view.wx.add(a) = wax; *view.wy.add(a) = way; *view.wz.add(a) = waz;
        }
        if mb > 0.0 {
            vbx += fx * mb; vby += fy * mb; vbz += fz * mb;
            let (tx, ty, tz) = (c.rby * fz - c.rbz * fy, c.rbz * fx - c.rbx * fz, c.rbx * fy - c.rby * fx);
            wbx += *view.ixx.add(b) * tx + *view.ixy.add(b) * ty + *view.ixz.add(b) * tz;
            wby += *view.ixy.add(b) * tx + *view.iyy.add(b) * ty + *view.iyz.add(b) * tz;
            wbz += *view.ixz.add(b) * tx + *view.iyz.add(b) * ty + *view.izz.add(b) * tz;
            *view.vx.add(b) = vbx; *view.vy.add(b) = vby; *view.vz.add(b) = vbz;
            *view.wx.add(b) = wbx; *view.wy.add(b) = wby; *view.wz.add(b) = wbz;
        }
    }
}
