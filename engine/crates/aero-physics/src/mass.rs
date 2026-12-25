//! Rigid body mass properties and analytical/mesh inertia integration.

use aero_math::{Mat3, Vec3};

/// Mass, center of mass in local space, and principal inverse inertia tensor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MassProps {
    pub mass: f32,
    pub inv_mass: f32,
    pub center: Vec3,
    /// Diagonal inertia tensor about `center` in local principal coordinates.
    pub inertia: Vec3,
    pub inv_inertia: Vec3,
}

impl MassProps {
    /// Infinite mass and inertia (static/kinematic).
    pub const ZERO: Self = Self {
        mass: 0.0,
        inv_mass: 0.0,
        center: Vec3::ZERO,
        inertia: Vec3::ZERO,
        inv_inertia: Vec3::ZERO,
    };

    pub fn from_mass_inertia(mass: f32, center: Vec3, inertia: Vec3) -> Self {
        if !mass.is_finite() || mass <= 0.0 {
            return Self::ZERO;
        }
        let inv_i = |v: f32| if v.is_finite() && v > 1e-12 { 1.0 / v } else { 0.0 };
        Self {
            mass,
            inv_mass: 1.0 / mass,
            center: if center.is_finite() { center } else { Vec3::ZERO },
            inertia: Vec3::new(inertia.x.max(0.0), inertia.y.max(0.0), inertia.z.max(0.0)),
            inv_inertia: Vec3::new(inv_i(inertia.x), inv_i(inertia.y), inv_i(inertia.z)),
        }
    }

    pub fn sphere(radius: f32, density: f32) -> Self {
        let r = radius.max(0.0);
        let mass = (4.0 / 3.0) * aero_math::PI * r * r * r * density.max(0.0);
        let i = 0.4 * mass * r * r;
        Self::from_mass_inertia(mass, Vec3::ZERO, Vec3::splat(i))
    }

    pub fn box_shape(half: Vec3, density: f32) -> Self {
        let sx = (half.x.max(0.0)) * 2.0;
        let sy = (half.y.max(0.0)) * 2.0;
        let sz = (half.z.max(0.0)) * 2.0;
        let mass = sx * sy * sz * density.max(0.0);
        let k = mass / 12.0;
        Self::from_mass_inertia(
            mass,
            Vec3::ZERO,
            Vec3::new(k * (sy * sy + sz * sz), k * (sx * sx + sz * sz), k * (sx * sx + sy * sy)),
        )
    }

    /// Y-aligned capsule made of a central cylinder plus two hemispherical caps.
    pub fn capsule(half_height: f32, radius: f32, density: f32) -> Self {
        let h = half_height.max(0.0) * 2.0;
        let r = radius.max(0.0);
        let d = density.max(0.0);
        let cyl_m = aero_math::PI * r * r * h * d;
        let hemi_m = (2.0 / 3.0) * aero_math::PI * r * r * r * d;
        let total = cyl_m + 2.0 * hemi_m;
        let iy = cyl_m * 0.5 * r * r + 2.0 * hemi_m * 0.4 * r * r;
        let cyl_ix = cyl_m * (3.0 * r * r + h * h) / 12.0;
        let hemi_com_y = h * 0.5 + 0.375 * r;
        let hemi_ix_base = hemi_m * (83.0 / 320.0) * r * r;
        let hemi_ix = hemi_ix_base + hemi_m * hemi_com_y * hemi_com_y;
        let ix = cyl_ix + 2.0 * hemi_ix;
        Self::from_mass_inertia(total, Vec3::ZERO, Vec3::new(ix, iy, ix))
    }

    /// Y-aligned solid cylinder.
    pub fn cylinder(half_height: f32, radius: f32, density: f32) -> Self {
        let h = half_height.max(0.0) * 2.0;
        let r = radius.max(0.0);
        let mass = aero_math::PI * r * r * h * density.max(0.0);
        let iy = 0.5 * mass * r * r;
        let ix = mass * (3.0 * r * r + h * h) / 12.0;
        Self::from_mass_inertia(mass, Vec3::ZERO, Vec3::new(ix, iy, ix))
    }

    /// Exact signed-tetrahedron mass and inertia diagonal for a closed CCW triangle mesh.
    pub fn from_closed_mesh(vertices: &[Vec3], indices: &[[u32; 3]], density: f32) -> Self {
        if indices.is_empty() || density <= 0.0 || !density.is_finite() {
            return Self::ZERO;
        }
        let mut ref_p = Vec3::ZERO;
        for v in vertices {
            ref_p += *v;
        }
        if !vertices.is_empty() {
            ref_p /= vertices.len() as f32;
        }
        let mut vol6 = 0.0f64;
        let mut com = [0.0f64; 3];
        let mut cov = [[0.0f64; 3]; 3];
        for tri in indices {
            let (a, b, c) = (
                vertices[tri[0] as usize] - ref_p,
                vertices[tri[1] as usize] - ref_p,
                vertices[tri[2] as usize] - ref_p,
            );
            let ax = [a.x as f64, a.y as f64, a.z as f64];
            let bx = [b.x as f64, b.y as f64, b.z as f64];
            let cx = [c.x as f64, c.y as f64, c.z as f64];
            let det = ax[0] * (bx[1] * cx[2] - bx[2] * cx[1])
                - ax[1] * (bx[0] * cx[2] - bx[2] * cx[0])
                + ax[2] * (bx[0] * cx[1] - bx[1] * cx[0]);
            vol6 += det;
            for k in 0..3 {
                com[k] += det * (ax[k] + bx[k] + cx[k]) * 0.25;
                for j in 0..3 {
                    let s = ax[k] * ax[j]
                        + bx[k] * bx[j]
                        + cx[k] * cx[j]
                        + 0.5 * (ax[k] * bx[j] + bx[k] * ax[j])
                        + 0.5 * (ax[k] * cx[j] + cx[k] * ax[j])
                        + 0.5 * (bx[k] * cx[j] + cx[k] * bx[j]);
                    cov[k][j] += det * s / 60.0;
                }
            }
        }
        if vol6 <= 1e-12 {
            return Self::ZERO;
        }
        let vol = vol6 / 6.0;
        let mass = vol * density as f64;
        let c = [com[0] / vol6, com[1] / vol6, com[2] / vol6];
        // Shift covariance to center of mass using parallel axis theorem.
        for k in 0..3 {
            for j in 0..3 {
                cov[k][j] = (cov[k][j] - vol * c[k] * c[j]) * density as f64;
            }
        }
        let diag = Vec3::new(
            (cov[1][1] + cov[2][2]) as f32,
            (cov[0][0] + cov[2][2]) as f32,
            (cov[0][0] + cov[1][1]) as f32,
        );
        let center = ref_p + Vec3::new(c[0] as f32, c[1] as f32, c[2] as f32);
        Self::from_mass_inertia(mass as f32, center, diag)
    }

    /// Combines transformed child mass properties using the parallel axis theorem.
    pub fn combine(children: &[(MassProps, aero_math::Affine)]) -> Self {
        let mut total_m = 0.0f32;
        let mut weighted_c = Vec3::ZERO;
        for (mp, tf) in children {
            total_m += mp.mass;
            weighted_c += tf.point(mp.center) * mp.mass;
        }
        if total_m <= 1e-12 || !total_m.is_finite() {
            return Self::ZERO;
        }
        let com = weighted_c / total_m;
        let mut inertia = Vec3::ZERO;
        for (mp, tf) in children {
            if mp.mass <= 0.0 {
                continue;
            }
            let r = Mat3::from_quat(tf.rotation);
            let local_i = Mat3 {
                x: r.x * mp.inertia.x,
                y: r.y * mp.inertia.y,
                z: r.z * mp.inertia.z,
            } * r.transpose();
            let d = tf.point(mp.center) - com;
            let d2 = d.length_squared();
            inertia.x += local_i.x.x + mp.mass * (d2 - d.x * d.x);
            inertia.y += local_i.y.y + mp.mass * (d2 - d.y * d.y);
            inertia.z += local_i.z.z + mp.mass * (d2 - d.z * d.z);
        }
        Self::from_mass_inertia(total_m, com, inertia)
    }
}
