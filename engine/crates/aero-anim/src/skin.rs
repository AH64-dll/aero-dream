//! Dual quaternion skinning (DQS) and joint volume-loss measurement (LBS vs DQS).
use aero_math::{Affine, Mat4, Quat, Vec3};

/// Normalized rigid transform represented as a dual quaternion `(real, dual)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DualQuat {
    pub real: Quat,
    pub dual: Quat,
}

impl DualQuat {
    pub const IDENTITY: Self = Self { real: Quat::IDENTITY, dual: Quat::new(0.0, 0.0, 0.0, 0.0) };

    /// Converts a rigid rotation + translation into a unit dual quaternion.
    #[inline]
    pub fn from_rot_pos(rot: Quat, pos: Vec3) -> Self {
        let r = rot.normalize();
        let d = Quat::new(
            0.5 * (pos.x * r.w + pos.y * r.z - pos.z * r.y),
            0.5 * (-pos.x * r.z + pos.y * r.w + pos.z * r.x),
            0.5 * (pos.x * r.y - pos.y * r.x + pos.z * r.w),
            -0.5 * (pos.x * r.x + pos.y * r.y + pos.z * r.z),
        );
        Self { real: r, dual: d }
    }

    #[inline]
    pub fn from_affine(a: &Affine) -> Self {
        Self::from_rot_pos(a.rotation, a.position)
    }

    /// Blends up to 4 dual quaternions with antipodality sign alignment (shortest-arc blending).
    #[inline]
    pub fn blend(dqs: &[DualQuat], joints: [u16; 4], weights: [f32; 4]) -> Self {
        let r0 = dqs[joints[0] as usize].real;
        let mut rx = 0.0f32;
        let mut ry = 0.0f32;
        let mut rz = 0.0f32;
        let mut rw = 0.0f32;
        let mut dx = 0.0f32;
        let mut dy = 0.0f32;
        let mut dz = 0.0f32;
        let mut dw = 0.0f32;
        for k in 0..4 {
            let w = weights[k];
            if w <= 1e-6 {
                continue;
            }
            let dq = dqs[joints[k] as usize];
            let dot = r0.x * dq.real.x + r0.y * dq.real.y + r0.z * dq.real.z + r0.w * dq.real.w;
            let s = if dot < 0.0 { -w } else { w };
            rx += dq.real.x * s;
            ry += dq.real.y * s;
            rz += dq.real.z * s;
            rw += dq.real.w * s;
            dx += dq.dual.x * s;
            dy += dq.dual.y * s;
            dz += dq.dual.z * s;
            dw += dq.dual.w * s;
        }
        let norm = (rx * rx + ry * ry + rz * rz + rw * rw).sqrt();
        if norm < 1e-8 {
            return Self::IDENTITY;
        }
        let inv = 1.0 / norm;
        Self {
            real: Quat::new(rx * inv, ry * inv, rz * inv, rw * inv),
            dual: Quat::new(dx * inv, dy * inv, dz * inv, dw * inv),
        }
    }

    #[inline]
    pub fn translation(&self) -> Vec3 {
        let (r, d) = (self.real, self.dual);
        Vec3::new(
            2.0 * (-d.w * r.x + d.x * r.w - d.y * r.z + d.z * r.y),
            2.0 * (-d.w * r.y + d.x * r.z + d.y * r.w - d.z * r.x),
            2.0 * (-d.w * r.z - d.x * r.y + d.y * r.x + d.z * r.w),
        )
    }

    #[inline]
    pub fn transform_point(&self, p: Vec3) -> Vec3 {
        self.real * p + self.translation()
    }

    #[inline]
    pub fn transform_normal(&self, n: Vec3) -> Vec3 {
        (self.real * n).normalize_or(Vec3::Y)
    }
}

/// Computes signed volume of an indexed triangle mesh.
pub fn mesh_signed_volume(positions: &[Vec3], indices: &[[u32; 3]]) -> f64 {
    let mut vol = 0.0f64;
    for &[i0, i1, i2] in indices {
        let a = positions[i0 as usize];
        let b = positions[i1 as usize];
        let c = positions[i2 as usize];
        let (ax, ay, az) = (a.x as f64, a.y as f64, a.z as f64);
        let (bx, by, bz) = (b.x as f64, b.y as f64, b.z as f64);
        let (cx, cy, cz) = (c.x as f64, c.y as f64, c.z as f64);
        vol += (ax * (by * cz - bz * cy) + ay * (bz * cx - bx * cz) + az * (bx * cy - by * cx)) / 6.0;
    }
    vol.abs()
}

/// Applies Linear Blend Skinning (LBS) using full matrices into `out`.
pub fn skin_positions_lbs(
    positions: &[Vec3],
    joints: &[[u16; 4]],
    weights: &[[f32; 4]],
    bones: &[Mat4],
    out: &mut Vec<Vec3>,
) {
    out.clear();
    out.reserve(positions.len());
    for i in 0..positions.len() {
        let p = positions[i];
        let j = joints[i];
        let w = weights[i];
        let mut acc = Vec3::ZERO;
        for k in 0..4 {
            if w[k] > 1e-6 {
                acc += bones[j[k] as usize].point(p).xyz() * w[k];
            }
        }
        out.push(acc);
    }
}

/// Applies Dual Quaternion Skinning (DQS) into `out`, preserving joint volume under bends and twists.
pub fn skin_positions_dqs(
    positions: &[Vec3],
    joints: &[[u16; 4]],
    weights: &[[f32; 4]],
    dqs: &[DualQuat],
    out: &mut Vec<Vec3>,
) {
    out.clear();
    out.reserve(positions.len());
    for i in 0..positions.len() {
        let dq = DualQuat::blend(dqs, joints[i], weights[i]);
        out.push(dq.transform_point(positions[i]));
    }
}

/// Builds a closed two-bone joint cylinder mesh (for measuring elbow/knee/shoulder volume loss).
pub fn make_joint_tube(radius: f32, half_len: f32, rings: usize, segs: usize) -> (Vec<Vec3>, Vec<[u32; 3]>, Vec<[u16; 4]>, Vec<[f32; 4]>) {
    let mut pos = Vec::new();
    let mut tris = Vec::new();
    let mut joints = Vec::new();
    let mut weights = Vec::new();
    let tau = aero_math::TAU;

    let bot_c = pos.len() as u32;
    pos.push(Vec3::new(0.0, -half_len, 0.0));
    joints.push([0, 0, 0, 0]);
    weights.push([1.0, 0.0, 0.0, 0.0]);

    for r in 0..=rings {
        let t = r as f32 / rings as f32;
        let y = -half_len + 2.0 * half_len * t;
        // Smooth transition zone across the middle 40% of the limb.
        let u = ((t - 0.30) / 0.40).clamp(0.0, 1.0);
        let wb = u * u * (3.0 - 2.0 * u);
        let wa = 1.0 - wb;
        for s in 0..segs {
            let a = s as f32 / segs as f32 * tau;
            pos.push(Vec3::new(aero_math::cos(a) * radius, y, aero_math::sin(a) * radius));
            joints.push([0, 1, 0, 0]);
            weights.push([wa, wb, 0.0, 0.0]);
        }
    }
    let top_c = pos.len() as u32;
    pos.push(Vec3::new(0.0, half_len, 0.0));
    joints.push([1, 0, 0, 0]);
    weights.push([1.0, 0.0, 0.0, 0.0]);

    let sc = segs as u32;
    for s in 0..sc {
        let ns = (s + 1) % sc;
        tris.push([bot_c, 1 + s, 1 + ns]);
    }
    for r in 0..rings as u32 {
        let r0 = 1 + r * sc;
        let r1 = r0 + sc;
        for s in 0..sc {
            let ns = (s + 1) % sc;
            tris.push([r0 + s, r1 + s, r0 + ns]);
            tris.push([r0 + ns, r1 + s, r1 + ns]);
        }
    }
    let last = 1 + rings as u32 * sc;
    for s in 0..sc {
        let ns = (s + 1) % sc;
        tris.push([top_c, last + ns, last + s]);
    }
    (pos, tris, joints, weights)
}
