//! Closed-mesh Voronoi/BSP fracture producing watertight pieces with marked interior faces.
//!
//! Splits the closed triangle soup recursively by exact planes (oriented to material grain,
//! radial impact points for glass, or balanced planes for stone/metal), caps every cut loop
//! using exact ear-clipping with hole bridging, and extracts exact inter-piece bond areas.

use crate::hull::ConvexHull;
use crate::pieces::{Cut, Pattern, PatternBond, PatternCell, PatternKind, PatternMesh};
use crate::shape::Shape;
use crate::types::PhysicsError;
use aero_math::{Aabb, Rng, Vec2, Vec3};
use std::collections::BTreeMap;

/// A single triangle with material flag (`inside = true` means exposed interior cut face)
/// and the id of the cut plane that created it (`u32::MAX` for original exterior faces).
#[derive(Clone, Copy)]
struct Tri {
    p: [Vec3; 3],
    n: Vec3,
    uv: [Vec2; 3],
    inside: bool,
    plane_id: u32,
}

#[derive(Clone, Copy)]
struct Plane {
    normal: Vec3,
    dist: f32,
    u: Vec3,
    v: Vec3,
}

impl Plane {
    fn new(normal: Vec3, point: Vec3) -> Self {
        let n = normal.normalize_or(Vec3::Y);
        let ref_a = if n.x.abs() < 0.6 { Vec3::X } else { Vec3::Y };
        let u = n.cross(ref_a).normalize();
        let v = n.cross(u);
        Self { normal: n, dist: n.dot(point), u, v }
    }
    #[inline] fn signed(&self, p: Vec3) -> f32 { p.dot(self.normal) - self.dist }
    #[inline] fn to_2d(&self, p: Vec3) -> Vec2 { Vec2::new(p.dot(self.u), p.dot(self.v)) }
}

/// Breaks any closed triangle mesh into `target_pieces` watertight pieces with marked cut faces.
/// Supports grain-aligned wood splinters, radial glass cracks around `impact`, and clean metal cuts.
pub fn fracture_closed_mesh(
    vertices: &[Vec3],
    indices: &[[u32; 3]],
    kind: PatternKind,
    target_pieces: usize,
    seed: u32,
    impact: Option<Vec3>,
) -> Result<Pattern, PhysicsError> {
    if vertices.len() < 4 || indices.len() < 4 {
        return Err(PhysicsError::new("mesh fracture needs at least 4 vertices and triangles"));
    }
    if indices.len() > 200_000 {
        return Err(PhysicsError::new("mesh fracture triangle limit exceeded"));
    }
    let mut bounds = Aabb::EMPTY;
    for &v in vertices {
        if !v.is_finite() {
            return Err(PhysicsError::new("mesh fracture received non-finite vertex"));
        }
        bounds = bounds.join(Aabb { min: v, max: v });
    }
    let ext = bounds.max - bounds.min;
    if ext.max_element() < 1e-4 {
        return Err(PhysicsError::new("mesh fracture extent is degenerate"));
    }
    let center = bounds.center();
    let half = ext * 0.5;
    let piece_count = target_pieces.clamp(2, crate::pieces::MOST_CELLS);
    let mut tris = Vec::with_capacity(indices.len());
    for &[i0, i1, i2] in indices {
        let (Some(&a), Some(&b), Some(&c)) = (
            vertices.get(i0 as usize),
            vertices.get(i1 as usize),
            vertices.get(i2 as usize),
        ) else {
            return Err(PhysicsError::new("mesh fracture triangle index out of bounds"));
        };
        let n = (b - a).cross(c - a);
        let len2 = n.length_squared();
        if len2 < 1e-16 { continue; }
        let n = n * (1.0 / len2.sqrt());
        let uva = proj_uv(a - center, n, half);
        let uvb = proj_uv(b - center, n, half);
        let uvc = proj_uv(c - center, n, half);
        tris.push(Tri {
            p: [a - center, b - center, c - center],
            n, uv: [uva, uvb, uvc], inside: false, plane_id: u32::MAX,
        });
    }
    if tris.len() < 4 {
        return Err(PhysicsError::new("mesh fracture has too few non-degenerate triangles"));
    }

    let eps = ext.max_element() * 1e-5;
    let mut rng = Rng::new(seed as u64 + 0x9E37_79B9);
    let mut planes: Vec<Plane> = Vec::new();
    let mut work: Vec<(Vec<Tri>, usize)> = vec![(tris, piece_count)];
    let mut leaves: Vec<Vec<Tri>> = Vec::new();
    let impact_local = impact.filter(|p| p.is_finite()).map(|p| p - center);

    while let Some((chunk, want)) = work.pop() {
        if want <= 1 || chunk.len() < 4 {
            leaves.push(chunk);
            continue;
        }
        let plane = pick_split_plane(&chunk, kind, impact_local, &mut rng, planes.len());
        let plane_id = planes.len() as u32;
        planes.push(plane);
        let (mut back, mut front) = split_closed(&chunk, &plane, plane_id, eps);
        if back.len() < 4 || front.len() < 4 {
            // Retry once with an orthogonal axis plane through centroid to guarantee progress.
            let c = mesh_centroid(&chunk);
            let alt = Plane::new(Vec3::new(plane.normal.y, plane.normal.z, plane.normal.x), c);
            let pid2 = planes.len() as u32;
            planes.push(alt);
            let (b2, f2) = split_closed(&chunk, &alt, pid2, eps);
            if b2.len() < 4 || f2.len() < 4 {
                leaves.push(chunk);
                continue;
            }
            back = b2;
            front = f2;
        }
        let w_back = want / 2;
        let w_front = want - w_back;
        work.push((back, w_back));
        work.push((front, w_front));
    }

    Ok(assemble_pattern(leaves, &planes, kind, half, center, piece_count, seed))
}

fn pick_split_plane(
    tris: &[Tri], kind: PatternKind, impact: Option<Vec3>, rng: &mut Rng, depth: usize,
) -> Plane {
    let mut bb = Aabb::EMPTY;
    let mut sum = Vec3::ZERO;
    for t in tris {
        for p in t.p {
            bb = bb.join(Aabb { min: p, max: p });
            sum += p;
        }
    }
    let avg = sum / (tris.len() * 3) as f32;
    let ext = bb.max - bb.min;
    if kind == PatternKind::Glass {
        if let Some(hit) = impact {
            let thinnest = ext.x.min(ext.y).min(ext.z);
            let pane_n = if ext.x == thinnest { Vec3::X }
                else if ext.y == thinnest { Vec3::Y } else { Vec3::Z };
            let (u, v) = pane_n.basis();
            let ang = rng.range(0.0, aero_math::TAU);
            let (s, c) = aero_math::sin_cos(ang);
            let radial = (u * c + v * s).normalize();
            let pt = if depth < 6 { hit } else { avg };
            return Plane::new(radial, pt);
        }
    }
    let (mut axis, jitter) = match kind {
        PatternKind::Wood => {
            // Split preferentially across the two shorter axes so wood forms long splinters.
            let longest = ext.x.max(ext.y).max(ext.z);
            let ax = if ext.x == longest {
                if ext.y >= ext.z { Vec3::Y } else { Vec3::Z }
            } else if ext.y == longest {
                if ext.x >= ext.z { Vec3::X } else { Vec3::Z }
            } else if ext.x >= ext.y { Vec3::X } else { Vec3::Y };
            // Cut along the grain once in a while so splinters aren't infinitely long.
            let ax = if depth % 4 == 3 {
                if ext.x == longest { Vec3::X } else if ext.y == longest { Vec3::Y } else { Vec3::Z }
            } else { ax };
            (ax, 0.1)
        }
        PatternKind::Metal => {
            let ax = if ext.x >= ext.y && ext.x >= ext.z { Vec3::X }
                else if ext.y >= ext.z { Vec3::Y } else { Vec3::Z };
            (ax, 0.08)
        }
        _ => {
            let ax = if ext.x >= ext.y && ext.x >= ext.z { Vec3::X }
                else if ext.y >= ext.z { Vec3::Y } else { Vec3::Z };
            (ax, 0.25)
        }
    };
    let n_jit = Vec3::new(rng.range(-jitter, jitter), rng.range(-jitter, jitter), rng.range(-jitter, jitter));
    axis = (axis + n_jit).normalize_or(Vec3::X);
    let shift = axis * (rng.range(-0.12, 0.12) * ext.min_element());
    Plane::new(axis, avg + shift)
}

fn mesh_centroid(tris: &[Tri]) -> Vec3 {
    let mut sum = Vec3::ZERO;
    for t in tris { sum += t.p[0] + t.p[1] + t.p[2]; }
    sum / (tris.len() * 3).max(1) as f32
}

/// Splits a closed triangle list into `(back, front)` halves and caps every cut loop cleanly.
fn split_closed(tris: &[Tri], plane: &Plane, plane_id: u32, eps: f32) -> (Vec<Tri>, Vec<Tri>) {
    let mut back = Vec::with_capacity(tris.len());
    let mut front = Vec::with_capacity(tris.len());
    let mut cut_segs: Vec<(Vec3, Vec3)> = Vec::new();
    for t in tris {
        let d = [plane.signed(t.p[0]), plane.signed(t.p[1]), plane.signed(t.p[2])];
        let b_cnt = d.iter().filter(|&&x| x <= eps).count();
        let f_cnt = d.iter().filter(|&&x| x >= -eps).count();
        if b_cnt == 3 {
            back.push(*t);
            continue;
        }
        if f_cnt == 3 {
            front.push(*t);
            continue;
        }
        let mut poly_b = [(Vec3::ZERO, Vec2::ZERO); 4];
        let mut poly_f = [(Vec3::ZERO, Vec2::ZERO); 4];
        let (mut nb, mut nf) = (0usize, 0usize);
        let mut cross_pts = [Vec3::ZERO; 2];
        let mut nc = 0usize;
        for k in 0..3 {
            let kn = (k + 1) % 3;
            let (pa, pb) = (t.p[k], t.p[kn]);
            let (uva, uvb) = (t.uv[k], t.uv[kn]);
            let (da, db) = (d[k], d[kn]);
            let a_back = da <= eps;
            let b_back = db <= eps;
            if a_back && nb < 4 { poly_b[nb] = (pa, uva); nb += 1; }
            if !a_back && nf < 4 { poly_f[nf] = (pa, uva); nf += 1; }
            if a_back != b_back && (da - db).abs() > 1e-12 {
                let s = (da / (da - db)).clamp(0.0, 1.0);
                let ip = pa + (pb - pa) * s;
                let iuv = uva + (uvb - uva) * s;
                if nb < 4 { poly_b[nb] = (ip, iuv); nb += 1; }
                if nf < 4 { poly_f[nf] = (ip, iuv); nf += 1; }
                if nc < 2 { cross_pts[nc] = ip; nc += 1; }
            }
        }
        push_fan(&mut back, &poly_b[..nb], t);
        push_fan(&mut front, &poly_f[..nf], t);
        if nc == 2 && (cross_pts[1] - cross_pts[0]).length_squared() > eps * eps * 0.01 {
            // Orient cut segment so the back-cap winding faces `+plane.normal`.
            let edge = cross_pts[1] - cross_pts[0];
            let keep_dir = edge.cross(plane.normal).dot(t.n) >= 0.0;
            let seg = if keep_dir { (cross_pts[0], cross_pts[1]) } else { (cross_pts[1], cross_pts[0]) };
            cut_segs.push(seg);
        }
    }
    if !cut_segs.is_empty() {
        let cap_tris = crate::pieces_cap::triangulate_cap_loops(&cut_segs, |p| plane.to_2d(p), eps);
        let scale = plane.normal.length().max(1.0);
        for [a, b, c] in cap_tris {
            let uva = plane.to_2d(a) * (0.5 / scale);
            let uvb = plane.to_2d(b) * (0.5 / scale);
            let uvc = plane.to_2d(c) * (0.5 / scale);
            back.push(Tri { p: [a, b, c], n: plane.normal, uv: [uva, uvb, uvc], inside: true, plane_id });
            front.push(Tri { p: [a, c, b], n: -plane.normal, uv: [uva, uvc, uvb], inside: true, plane_id });
        }
    }
    (back, front)
}

#[inline]
fn push_fan(out: &mut Vec<Tri>, poly: &[(Vec3, Vec2)], src: &Tri) {
    if poly.len() < 3 { return; }
    for k in 1..poly.len() - 1 {
        let (p0, uv0) = poly[0];
        let (p1, uv1) = poly[k];
        let (p2, uv2) = poly[k + 1];
        if (p1 - p0).cross(p2 - p0).length_squared() > 1e-16 {
            out.push(Tri {
                p: [p0, p1, p2], n: src.n, uv: [uv0, uv1, uv2],
                inside: src.inside, plane_id: src.plane_id,
            });
        }
    }
}

fn assemble_pattern(
    leaves: Vec<Vec<Tri>>,
    planes: &[Plane],
    kind: PatternKind,
    half: Vec3,
    _center: Vec3,
    _piece_count: usize,
    seed: u32,
) -> Pattern {
    let mut cells = Vec::with_capacity(leaves.len());
    let mut mesh = PatternMesh::default();
    let mut plane_faces: BTreeMap<u32, Vec<(u32, Vec3, f32)>> = BTreeMap::new();
    for leaf in leaves {
        let (vol, com) = signed_volume_centroid(&leaf);
        if vol <= 1e-7 { continue; }
        let mut pts = Vec::with_capacity(leaf.len());
        let mut face_area = 0.0f32;
        for t in &leaf {
            face_area += (t.p[1] - t.p[0]).cross(t.p[2] - t.p[0]).length() * 0.5;
            for p in t.p {
                let q = p - com;
                if pts.len() < 96 && !pts.iter().any(|&o: &Vec3| (o - q).length_squared() < 1e-8) {
                    pts.push(q);
                }
            }
        }
        if pts.len() < 4 { continue; }
        let bb = Aabb::of(&pts);
        let shape = match ConvexHull::from_points(&pts.iter().map(|&p| p * 0.985).collect::<Vec<_>>()) {
            Ok(h) => Shape::ConvexHull(h.into()),
            Err(_) => Shape::Box { half: (bb.half() * 0.985).max(Vec3::splat(0.005)) },
        };
        let cid = cells.len() as u32;
        let mut by_plane: BTreeMap<u32, (Vec3, f32)> = BTreeMap::new();
        for t in &leaf {
            let base = mesh.positions.len() as u32;
            for k in 0..3 {
                mesh.positions.push(t.p[k]);
                mesh.normals.push(t.n);
                mesh.uvs.push(t.uv[k]);
                mesh.cells.push((cid, t.inside));
            }
            mesh.triangles.push([base, base + 1, base + 2]);
            if t.plane_id != u32::MAX {
                let area = (t.p[1] - t.p[0]).cross(t.p[2] - t.p[0]).length() * 0.5;
                let mid = (t.p[0] + t.p[1] + t.p[2]) * (1.0 / 3.0);
                let e = by_plane.entry(t.plane_id).or_insert((Vec3::ZERO, 0.0));
                e.0 += mid * area;
                e.1 += area;
            }
        }
        for (pid, (sum_p, area)) in by_plane {
            if area > 1e-6 {
                plane_faces.entry(pid).or_default().push((cid, sum_p / area, area));
            }
        }
        cells.push(PatternCell { at: com, volume: vol, face: face_area * 0.25, shape, half: bb.half() });
    }
    let mut bonds = Vec::new();
    for (pid, list) in plane_faces {
        let Some(pl) = planes.get(pid as usize) else { continue };
        for i in 0..list.len() {
            for j in (i + 1)..list.len() {
                let (ca, pa, aa) = list[i];
                let (cb, pb, ab) = list[j];
                let d_ab = cells[cb as usize].at - cells[ca as usize].at;
                let max_span = cells[ca as usize].half.length() + cells[cb as usize].half.length();
                if (pa - pb).length() <= max_span * 1.1 && d_ab.length_squared() > 1e-10 {
                    let n = if pl.normal.dot(d_ab) >= 0.0 { pl.normal } else { -pl.normal };
                    bonds.push(PatternBond {
                        a: ca, b: cb, area: aa.min(ab), at: (pa + pb) * 0.5, normal: n,
                    });
                }
            }
        }
    }
    let mut starts = vec![0u32; cells.len() + 1];
    for b in &bonds {
        starts[b.a as usize + 1] += 1;
        starts[b.b as usize + 1] += 1;
    }
    for i in 1..starts.len() { starts[i] += starts[i - 1]; }
    let mut next = starts.clone();
    let mut links = vec![0u32; bonds.len() * 2];
    for (i, b) in bonds.iter().enumerate() {
        for c in [b.a, b.b] {
            links[next[c as usize] as usize] = i as u32;
            next[c as usize] += 1;
        }
    }
    let est_size = (half.x * half.y * half.z * 8.0 / cells.len().max(1) as f32).cbrt();
    Pattern {
        cut: Cut { kind, half, size: est_size.max(0.02), seed },
        cells, bonds, starts, links, mesh, is_plain: false,
    }
}

fn signed_volume_centroid(tris: &[Tri]) -> (f32, Vec3) {
    let mut vol = 0.0f32;
    let mut com = Vec3::ZERO;
    for t in tris {
        let [a, b, c] = t.p;
        let part = a.dot(b.cross(c)) / 6.0;
        vol += part;
        com += (a + b + c) * (part * 0.25);
    }
    let v = vol.abs();
    (v, if v > 1e-9 { com / vol } else { Vec3::ZERO })
}

#[inline]
fn proj_uv(p: Vec3, n: Vec3, half: Vec3) -> Vec2 {
    let h = half.max(Vec3::splat(1e-3));
    if n.x.abs() > n.y.abs() && n.x.abs() > n.z.abs() {
        Vec2::new(0.5 + p.z / (2.0 * h.z), 0.5 - p.y / (2.0 * h.y))
    } else if n.y.abs() > n.z.abs() {
        Vec2::new(0.5 + p.x / (2.0 * h.x), 0.5 + p.z / (2.0 * h.z))
    } else {
        Vec2::new(0.5 + p.x / (2.0 * h.x), 0.5 - p.y / (2.0 * h.y))
    }
}
