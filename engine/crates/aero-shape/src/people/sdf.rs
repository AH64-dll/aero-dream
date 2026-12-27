//! Signed distance primitives, smooth booleans, and watertight non-uniform Marching Tetrahedra.
use crate::mesh::ShapeMesh;
use std::collections::BTreeMap;
use aero_math::{Vec2, Vec3, Vec4};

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

// Kuhn 6-tetrahedra decomposition of cube corners (all positive signed volume).
const TETS: [[usize; 4]; 6] = [
    [0, 5, 1, 6],
    [0, 1, 2, 6],
    [0, 2, 3, 6],
    [0, 3, 7, 6],
    [0, 7, 4, 6],
    [0, 4, 5, 6],
];

// Cube corner offsets matching `TETS`: 0:(0,0,0) 1:(1,0,0) 2:(1,1,0) 3:(0,1,0) 4..7 same with z=1.
const CORNER_OFF: [[usize; 3]; 8] = [
    [0, 0, 0], [1, 0, 0], [1, 1, 0], [0, 1, 0],
    [0, 0, 1], [1, 0, 1], [1, 1, 1], [0, 1, 1],
];

/// Edge direction slot (0..7) at origin corner `(i,j,k)` for guaranteed O(1) watertight sharing.
#[inline]
fn edge_key(a: usize, b: usize, base: [usize; 3], ny: usize, nx: usize) -> usize {
    let (ca, cb) = (CORNER_OFF[a], CORNER_OFF[b]);
    let (p, q) = if ca < cb { (ca, cb) } else { (cb, ca) };
    let ox = base[0] + p[0];
    let oy = base[1] + p[1];
    let oz = base[2] + p[2];
    let dir = (q[0] - p[0]) | ((q[1] - p[1]) << 1) | ((q[2] - p[2]) << 2);
    // dir is in 1..=7
    (((oz * ny + oy) * nx) + ox) * 7 + (dir - 1)
}

#[inline]
fn interp(p0: Vec3, p1: Vec3, d0: f32, d1: f32) -> Vec3 {
    let denom = d1 - d0;
    let t = if denom.abs() > 1e-7 { (-d0 / denom).clamp(0.02, 0.98) } else { 0.5 };
    p0 + (p1 - p0) * t
}

/// Extracts a strictly watertight, outward-wound closed manifold triangle mesh from `sdf`.
/// The caller must guarantee `sdf(p) > 0` on the outer grid boundary.
pub fn polygonize_mt(grid: &SdfGrid, sdf: impl Fn(Vec3) -> f32) -> ShapeMesh {
    let (nx, ny, nz) = (grid.xs.len(), grid.ys.len(), grid.zs.len());
    let total = nx * ny * nz;
    let mut vals = vec![1.0f32; total];
    let mut visited = vec![false; total];
    let idx = |i: usize, j: usize, k: usize| (k * ny + j) * nx + i;

    // 4x4x4 coarse block skipping avoids evaluating SDF deep in empty air or deep interior.
    let blk = 4usize;
    let mut cell_active = Vec::with_capacity(total / 8);
    let mut kc = 0usize;
    while kc + 1 < nz {
        let k_end = (kc + blk).min(nz - 1);
        let z_mid = 0.5 * (grid.zs[kc] + grid.zs[k_end]);
        let dz = grid.zs[k_end] - grid.zs[kc];
        let mut jc = 0usize;
        while jc + 1 < ny {
            let j_end = (jc + blk).min(ny - 1);
            let y_mid = 0.5 * (grid.ys[jc] + grid.ys[j_end]);
            let dy = grid.ys[j_end] - grid.ys[jc];
            let mut ic = 0usize;
            while ic + 1 < nx {
                let i_end = (ic + blk).min(nx - 1);
                let x_mid = 0.5 * (grid.xs[ic] + grid.xs[i_end]);
                let dx = grid.xs[i_end] - grid.xs[ic];
                let rad = (dx * dx + dy * dy + dz * dz).sqrt() * 0.56 + 0.015;
                if sdf(Vec3::new(x_mid, y_mid, z_mid)).abs() <= rad {
                    for k in kc..=k_end {
                        for j in jc..=j_end {
                            for i in ic..=i_end {
                                let id = idx(i, j, k);
                                if !visited[id] {
                                    visited[id] = true;
                                    let d = sdf(Vec3::new(grid.xs[i], grid.ys[j], grid.zs[k]));
                                    vals[id] = if d.abs() < 1e-5 { 1e-5 } else { d };
                                }
                            }
                        }
                    }
                    for k in kc..k_end {
                        for j in jc..j_end {
                            for i in ic..i_end {
                                cell_active.push((i, j, k));
                            }
                        }
                    }
                }
                ic = i_end;
            }
            jc = j_end;
        }
        kc = k_end;
    }

    let mut edge_vert = vec![u32::MAX; total * 7];
    let mut positions = Vec::with_capacity(cell_active.len() / 2);
    let mut indices = Vec::with_capacity(cell_active.len() * 2);

    fn get_v(
        edge_vert: &mut [u32],
        positions: &mut Vec<Vec3>,
        a: usize,
        b: usize,
        base: [usize; 3],
        ny: usize,
        nx: usize,
        cp: &[Vec3; 8],
        cd: &[f32; 8],
    ) -> u32 {
        let ek = edge_key(a, b, base, ny, nx);
        let existing = edge_vert[ek];
        if existing != u32::MAX {
            return existing;
        }
        let id = positions.len() as u32;
        positions.push(interp(cp[a], cp[b], cd[a], cd[b]));
        edge_vert[ek] = id;
        id
    }

    let push_tri = |idx_buf: &mut Vec<u32>, pos: &[Vec3], v0: u32, v1: u32, v2: u32, out_dir: Vec3| {
        if v0 == v1 || v1 == v2 || v2 == v0 {
            return;
        }
        let n = (pos[v1 as usize] - pos[v0 as usize]).cross(pos[v2 as usize] - pos[v0 as usize]);
        if n.dot(out_dir) >= 0.0 {
            idx_buf.extend_from_slice(&[v0, v1, v2]);
        } else {
            idx_buf.extend_from_slice(&[v0, v2, v1]);
        }
    };

    for (i, j, k) in cell_active {
        let mut cd = [0.0f32; 8];
        let mut has_neg = false;
        let mut has_pos = false;
        for c in 0..8 {
            let d = vals[idx(i + CORNER_OFF[c][0], j + CORNER_OFF[c][1], k + CORNER_OFF[c][2])];
            cd[c] = d;
            if d < 0.0 {
                has_neg = true;
            } else {
                has_pos = true;
            }
        }
        if !has_neg || !has_pos {
            continue;
        }
        let mut cp = [Vec3::ZERO; 8];
        for c in 0..8 {
            cp[c] = Vec3::new(
                grid.xs[i + CORNER_OFF[c][0]],
                grid.ys[j + CORNER_OFF[c][1]],
                grid.zs[k + CORNER_OFF[c][2]],
            );
        }
        let base = [i, j, k];
        for tet in TETS {
            let mut inside = [0usize; 4];
            let mut outside = [0usize; 4];
            let (mut ni, mut no) = (0usize, 0usize);
            for &ci in &tet {
                if cd[ci] < 0.0 {
                    inside[ni] = ci;
                    ni += 1;
                } else {
                    outside[no] = ci;
                    no += 1;
                }
            }
            if ni == 0 || ni == 4 {
                continue;
            }
            // Outward gradient orientation points from inside corners toward outside corners.
            let mut in_c = Vec3::ZERO;
            let mut out_c = Vec3::ZERO;
            for t in 0..ni {
                in_c += cp[inside[t]];
            }
            for t in 0..no {
                out_c += cp[outside[t]];
            }
            let out_dir = out_c * (1.0 / no as f32) - in_c * (1.0 / ni as f32);
            if ni == 1 {
                let a = inside[0];
                let v0 = get_v(&mut edge_vert, &mut positions, a, outside[0], base, ny, nx, &cp, &cd);
                let v1 = get_v(&mut edge_vert, &mut positions, a, outside[1], base, ny, nx, &cp, &cd);
                let v2 = get_v(&mut edge_vert, &mut positions, a, outside[2], base, ny, nx, &cp, &cd);
                push_tri(&mut indices, &positions, v0, v1, v2, out_dir);
            } else if ni == 3 {
                let a = outside[0];
                let v0 = get_v(&mut edge_vert, &mut positions, a, inside[0], base, ny, nx, &cp, &cd);
                let v1 = get_v(&mut edge_vert, &mut positions, a, inside[1], base, ny, nx, &cp, &cd);
                let v2 = get_v(&mut edge_vert, &mut positions, a, inside[2], base, ny, nx, &cp, &cd);
                push_tri(&mut indices, &positions, v0, v1, v2, out_dir);
            } else {
                let (a, b) = (inside[0], inside[1]);
                let (c, d) = (outside[0], outside[1]);
                let v0 = get_v(&mut edge_vert, &mut positions, a, c, base, ny, nx, &cp, &cd);
                let v1 = get_v(&mut edge_vert, &mut positions, a, d, base, ny, nx, &cp, &cd);
                let v2 = get_v(&mut edge_vert, &mut positions, b, d, base, ny, nx, &cp, &cd);
                let v3 = get_v(&mut edge_vert, &mut positions, b, c, base, ny, nx, &cp, &cd);
                push_tri(&mut indices, &positions, v0, v1, v2, out_dir);
                push_tri(&mut indices, &positions, v0, v2, v3, out_dir);
            }
        }
    }

    let n = positions.len();
    ShapeMesh {
        positions,
        normals: vec![Vec3::Y; n],
        tangents: vec![Vec4::new(1.0, 0.0, 0.0, 1.0); n],
        uvs: vec![Vec2::ZERO; n],
        indices,
        shades: Vec::new(),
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

/// A closed mesh with one corner in each cell that the surface goes through: a third of the triangles of
/// `polygonize_mt`, and all of about the same size. `sdf` has to be above 0 on the border of the grid.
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
