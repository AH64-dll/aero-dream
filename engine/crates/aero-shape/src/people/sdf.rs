//! Signed distance primitives, smooth booleans, and watertight non-uniform Marching Tetrahedra.
use crate::mesh::ShapeMesh;
use std::collections::BTreeMap;
use aero_math::Vec3;

#[inline]
pub fn smin(a: f32, b: f32, k: f32) -> f32 {
    if k <= 1e-6 {
        return a.min(b);
    }
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

#[inline]
pub fn smin_t(a: f32, b: f32, k: f32) -> (f32, f32) {
    if k <= 1e-6 {
        return if a <= b { (a, 0.0) } else { (b, 1.0) };
    }
    let h = (0.5 + 0.5 * (b - a) / k).clamp(0.0, 1.0);
    let d = b + (a - b) * h - k * h * (1.0 - h);
    (d, 1.0 - h)
}

#[inline]
pub fn smax(a: f32, b: f32, k: f32) -> f32 {
    -smin(-a, -b, k)
}

#[inline]
pub fn sd_sphere(p: Vec3, c: Vec3, r: f32) -> f32 {
    (p - c).length() - r
}

#[inline]
pub fn sd_ellipsoid(p: Vec3, c: Vec3, r: Vec3) -> f32 {
    let q = p - c;
    let k0 = Vec3::new(q.x / r.x, q.y / r.y, q.z / r.z).length();
    if k0 < 1e-6 {
        return -r.x.min(r.y).min(r.z);
    }
    let k1 = Vec3::new(q.x / (r.x * r.x), q.y / (r.y * r.y), q.z / (r.z * r.z)).length();
    k0 * (k0 - 1.0) / k1.max(1e-6)
}

#[inline]
pub fn sd_capsule(p: Vec3, a: Vec3, b: Vec3, r: f32) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let denom = ba.dot(ba);
    let h = if denom > 1e-10 { (pa.dot(ba) / denom).clamp(0.0, 1.0) } else { 0.0 };
    (pa - ba * h).length() - r
}

#[inline]
pub fn sd_round_cone(p: Vec3, a: Vec3, b: Vec3, r1: f32, r2: f32) -> f32 {
    let ba = b - a;
    let l2 = ba.dot(ba);
    if l2 < 1e-10 {
        return (p - a).length() - r1.max(r2);
    }
    let rr = r1 - r2;
    let a2 = l2 - rr * rr;
    if a2 <= 1e-10 {
        return sd_capsule(p, a, b, (r1 + r2) * 0.5);
    }
    let il2 = 1.0 / l2;
    let pa = p - a;
    let y = pa.dot(ba);
    let z = y - l2;
    let x = pa * l2 - ba * y;
    let x2 = x.dot(x);
    let y2 = y * y * l2;
    let z2 = z * z * l2;
    let k = (if rr >= 0.0 { 1.0 } else { -1.0 }) * rr * rr * x2;
    if (if z >= 0.0 { 1.0 } else { -1.0 }) * a2 * z2 > k {
        return (x2 + z2).sqrt() * il2 - r2;
    }
    if (if y >= 0.0 { 1.0 } else { -1.0 }) * a2 * y2 < k {
        return (x2 + y2).sqrt() * il2 - r1;
    }
    ((x2 * a2 * il2).sqrt() + y * rr) * il2 - r1
}

#[inline]
pub fn sd_round_box(p: Vec3, c: Vec3, half: Vec3, r: f32) -> f32 {
    let q = (p - c).abs() - half + Vec3::splat(r);
    q.max(Vec3::ZERO).length() + q.x.max(q.y.max(q.z)).min(0.0) - r
}

#[inline]
pub fn sd_ellipse_cylinder(p: Vec3, y0: f32, y1: f32, cx: f32, cz: f32, rx: f32, rz: f32, r: f32) -> f32 {
    let q = Vec3::new(p.x - cx, p.y - 0.5 * (y0 + y1), p.z - cz);
    let hh = 0.5 * (y1 - y0).max(0.001);
    let k0 = (q.x * q.x / (rx * rx) + q.z * q.z / (rz * rz)).sqrt();
    let d_xz = if k0 > 1e-6 {
        let k1 = (q.x * q.x / (rx * rx * rx * rx) + q.z * q.z / (rz * rz * rz * rz)).sqrt();
        k0 * (k0 - 1.0) / k1.max(1e-6)
    } else {
        -rx.min(rz)
    };
    let d_y = q.y.abs() - hh;
    let dx = d_xz.max(0.0);
    let dy = d_y.max(0.0);
    (dx * dx + dy * dy).sqrt() + d_xz.max(d_y).min(0.0) - r
}

/// Elliptical section swept vertically across `(y, z_center, rx, rz)` stations.
#[inline]
pub fn sd_vertical_loft(p: Vec3, stations: &[(f32, f32, f32, f32)], r_bevel: f32) -> f32 {
    let n = stations.len();
    if n == 0 {
        return 1e3;
    }
    let y0 = stations[0].0;
    let y1 = stations[n - 1].0;
    let yc = p.y.clamp(y0, y1);
    let mut zc = stations[n - 1].1;
    let mut rx = stations[n - 1].2;
    let mut rz = stations[n - 1].3;
    for i in 0..(n - 1) {
        let (a_y, a_z, a_rx, a_rz) = stations[i];
        let (b_y, b_z, b_rx, b_rz) = stations[i + 1];
        if yc <= b_y {
            let t = if b_y - a_y > 1e-5 { ((yc - a_y) / (b_y - a_y)).clamp(0.0, 1.0) } else { 0.0 };
            let st = t * t * (3.0 - 2.0 * t);
            zc = a_z + (b_z - a_z) * st;
            rx = a_rx + (b_rx - a_rx) * st;
            rz = a_rz + (b_rz - a_rz) * st;
            break;
        }
    }
    let dx = p.x / rx.max(1e-4);
    let dz = (p.z - zc) / rz.max(1e-4);
    let k0 = (dx * dx + dz * dz).sqrt();
    let d_xz = if k0 > 1e-6 {
        let ix = dx / rx.max(1e-4);
        let iz = dz / rz.max(1e-4);
        k0 * (k0 - 1.0) / (ix * ix + iz * iz).sqrt().max(1e-6)
    } else {
        -rx.min(rz)
    };
    let d_y = (y0 - p.y).max(p.y - y1);
    let ex = d_xz.max(0.0);
    let ey = d_y.max(0.0);
    (ex * ex + ey * ey).sqrt() + d_xz.max(d_y).min(0.0) - r_bevel
}

/// Non-uniform rectilinear coordinate grid keeping Marching Tetrahedra strictly watertight.
pub struct SdfGrid {
    pub xs: Vec<f32>,
    pub ys: Vec<f32>,
    pub zs: Vec<f32>,
}

impl SdfGrid {
    pub fn uniform(lo: Vec3, hi: Vec3, step: f32) -> Self {
        let build = |a: f32, b: f32| {
            let count = (((b - a) / step.max(1e-3)).ceil() as usize).max(2);
            (0..=count).map(|i| a + (b - a) * (i as f32 / count as f32)).collect()
        };
        Self { xs: build(lo.x, hi.x), ys: build(lo.y, hi.y), zs: build(lo.z, hi.z) }
    }

    /// Piecewise-constant-density axis coordinates placing finer cells over given `[lo, hi]` spans.
    pub fn adaptive_axis(lo: f32, hi: f32, base_step: f32, fine: &[(f32, f32, f32)]) -> Vec<f32> {
        let mut pts = Vec::with_capacity(64);
        let mut cur = lo;
        pts.push(cur);
        while cur < hi - 1e-5 {
            let mut step = base_step;
            for &(a, b, s) in fine {
                if cur + step * 0.5 >= a && cur <= b && s < step {
                    step = s;
                }
            }
            cur = (cur + step).min(hi);
            pts.push(cur);
        }
        pts
    }
}

/// Projects vertices onto the zero isosurface using finite-difference SDF gradients.
pub fn project_to_sdf(mesh: &mut ShapeMesh, sdf: impl Fn(Vec3) -> f32, eps: f32, iters: usize) {
    let h = eps.max(1e-4);
    for _ in 0..iters {
        for p in &mut mesh.positions {
            let d = sdf(*p);
            let g = Vec3::new(
                sdf(*p + Vec3::X * h) - sdf(*p - Vec3::X * h),
                sdf(*p + Vec3::Y * h) - sdf(*p - Vec3::Y * h),
                sdf(*p + Vec3::Z * h) - sdf(*p - Vec3::Z * h),
            );
            let len = g.length();
            if len > 1e-6 {
                let step = (d / (len / (2.0 * h))).clamp(-h * 2.5, h * 2.5);
                *p -= g * (step / len);
            }
        }
    }
}

/// Shrink-free Taubin smoothing eliminating Marching Tetrahedra diagonal ripples.
pub fn taubin_smooth(mesh: &mut ShapeMesh, iters: usize, lambda: f32, mu: f32) {
    let n = mesh.positions.len();
    if n == 0 || iters == 0 {
        return;
    }
    let mut adj: Vec<Vec<u32>> = vec![Vec::new(); n];
    for t in 0..(mesh.indices.len() / 3) {
        let tri = [mesh.indices[t * 3], mesh.indices[t * 3 + 1], mesh.indices[t * 3 + 2]];
        for k in 0..3 {
            let (a, b) = (tri[k] as usize, tri[(k + 1) % 3]);
            adj[a].push(b);
            adj[b as usize].push(tri[k]);
        }
    }
    let mut scratch = vec![Vec3::ZERO; n];
    for _ in 0..iters {
        for &w in &[lambda, mu] {
            for i in 0..n {
                let list = &adj[i];
                if list.is_empty() {
                    scratch[i] = mesh.positions[i];
                    continue;
                }
                let mut sum = Vec3::ZERO;
                for &j in list {
                    sum += mesh.positions[j as usize];
                }
                let avg = sum * (1.0 / list.len() as f32);
                scratch[i] = mesh.positions[i] + (avg - mesh.positions[i]) * w;
            }
            mesh.positions.copy_from_slice(&scratch);
        }
    }
}

/// Evaluates normalized analytical SDF gradient normals at every vertex.
pub fn assign_sdf_normals(mesh: &mut ShapeMesh, sdf: impl Fn(Vec3) -> f32, eps: f32) {
    let h = eps.max(1e-4);
    mesh.normals.resize(mesh.positions.len(), Vec3::Y);
    for (p, n) in mesh.positions.iter().zip(mesh.normals.iter_mut()) {
        let g = Vec3::new(
            sdf(*p + Vec3::X * h) - sdf(*p - Vec3::X * h),
            sdf(*p + Vec3::Y * h) - sdf(*p - Vec3::Y * h),
            sdf(*p + Vec3::Z * h) - sdf(*p - Vec3::Z * h),
        );
        *n = g.normalize_or(Vec3::Y);
    }
}

/// A closed mesh with one corner in each cell that the surface goes through: triangles all of
/// about the same size. `sdf` has to be above 0 on the border of the grid.
pub fn surface_nets(grid: &SdfGrid, sdf: impl Fn(Vec3) -> f32) -> ShapeMesh {
    let n = [grid.xs.len(), grid.ys.len(), grid.zs.len()];
    let at = |c: [usize; 3]| Vec3::new(grid.xs[c[0]], grid.ys[c[1]], grid.zs[c[2]]);
    let number = |c: [usize; 3]| (c[2] * n[1] + c[1]) * n[0] + c[0];
    let mut values = vec![f32::NAN; n[0] * n[1] * n[2]];
    // Blocks of cells that are surely far from the surface aren't looked at.
    const BLOCK: usize = 4;
    let mut near = Vec::new();
    for z in (0..n[2] - 1).step_by(BLOCK) {
        for y in (0..n[1] - 1).step_by(BLOCK) {
            for x in (0..n[0] - 1).step_by(BLOCK) {
                let end = [(x + BLOCK).min(n[0] - 1), (y + BLOCK).min(n[1] - 1), (z + BLOCK).min(n[2] - 1)];
                let (a, b) = (at([x, y, z]), at(end));
                if sdf((a + b) * 0.5).abs() <= (b - a).length() * 0.62 {
                    near.push(([x, y, z], end));
                }
            }
        }
    }
    let mut value = |c: [usize; 3]| {
        let v = &mut values[number(c)];
        if v.is_nan() {
            *v = sdf(at(c));
        }
        *v
    };
    let mut corners: BTreeMap<usize, u32> = BTreeMap::new();
    let mut mesh = ShapeMesh::new();
    let mut corner = |c: [usize; 3], positions: &mut Vec<Vec3>, value: &mut dyn FnMut([usize; 3]) -> f32| {
        *corners.entry(number(c)).or_insert_with(|| {
            let of = |i: usize| [c[0] + (i & 1), c[1] + (i >> 1 & 1), c[2] + (i >> 2)];
            let all: [f32; 8] = std::array::from_fn(|i| value(of(i)));
            let (mut sum, mut count) = (Vec3::ZERO, 0.0);
            for i in 0..8 {
                for bit in [1, 2, 4] {
                    let j = i | bit;
                    if j != i && (all[i] < 0.0) != (all[j] < 0.0) {
                        sum += at(of(i)).lerp(at(of(j)), all[i] / (all[i] - all[j]));
                        count += 1.0;
                    }
                }
            }
            positions.push(sum / f32::max(count, 1.0));
            positions.len() as u32 - 1
        })
    };
    for (from, end) in near {
        for z in from[2]..end[2] {
            for y in from[1]..end[1] {
                for x in from[0]..end[0] {
                    let here = [x, y, z];
                    let v = value(here);
                    for axis in 0..3 {
                        let (u, w) = ((axis + 1) % 3, (axis + 2) % 3);
                        let mut next = here;
                        next[axis] += 1;
                        let is_in = v < 0.0;
                        if here[u] == 0 || here[w] == 0 || is_in == (value(next) < 0.0) {
                            continue;
                        }
                        let quad = [(1, 1), (0, 1), (0, 0), (1, 0)].map(|(a, b)| {
                            let mut cell = here;
                            cell[u] -= a;
                            cell[w] -= b;
                            corner(cell, &mut mesh.positions, &mut value)
                        });
                        let [a, b, c, d] = if is_in { quad } else { [quad[3], quad[2], quad[1], quad[0]] };
                        let p = |i: u32| mesh.positions[i as usize];
                        if (p(a) - p(c)).length_squared() <= (p(b) - p(d)).length_squared() {
                            mesh.indices.extend([a, b, c, a, c, d]);
                        } else {
                            mesh.indices.extend([a, b, d, b, c, d]);
                        }
                    }
                }
            }
        }
    }
    mesh
}

/// The way out of a surface and how far it is, from four looks around `p`.
pub fn slope(sdf: &impl Fn(Vec3) -> f32, p: Vec3, far: f32) -> (Vec3, f32) {
    let mut out = (Vec3::ZERO, 0.0);
    for way in [Vec3::new(1.0, -1.0, -1.0), Vec3::new(-1.0, -1.0, 1.0), Vec3::new(-1.0, 1.0, -1.0), Vec3::ONE] {
        let d = sdf(p + way * far);
        out = (out.0 + way * d, out.1 + d * 0.25);
    }
    (out.0 / (4.0 * far), out.1)
}
