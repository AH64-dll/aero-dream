//! Triangle mesh, heightfield, and polygon-clipping helpers for narrowphase collision.

use crate::collide::{ContactPoint, Manifold};
use crate::collide_extra::{clip_poly_buf, PolyBuf};
use crate::collide_round::{cylinder_triangle, round_triangle, Triangle};
use crate::gjk::gjk_epa;
use crate::hull::ConvexHull;
use crate::shape::Shape;
use crate::solids::{solid_solid, Solid};
use crate::types::{fmax, fmin};
use aero_math::{Aabb, Mat3, Quat, Vec3};

const MAX_GROUP_CANDS: usize = 32;

struct MergedGroup {
    normal: Vec3,
    weight: f32,
    cands: [ContactPoint; MAX_GROUP_CANDS],
    count: usize,
}

impl MergedGroup {
    fn new(normal: Vec3) -> Self {
        let blank = ContactPoint { point_a: Vec3::ZERO, point_b: Vec3::ZERO, separation: 0.0, id: 0 };
        Self { normal, weight: 1.0, cands: [blank; MAX_GROUP_CANDS], count: 0 }
    }

    fn push_manifold(&mut self, m: &Manifold, w: f32) {
        self.normal = (self.normal * self.weight + m.normal * w).normalize_or(self.normal);
        self.weight += w;
        for &cp in &m.points[..m.count] {
            if self.count < MAX_GROUP_CANDS {
                self.cands[self.count] = cp;
                self.count += 1;
            } else {
                // Replace shallowest existing candidate if the new one is deeper.
                let mut shallow = 0usize;
                for i in 1..MAX_GROUP_CANDS {
                    if self.cands[i].separation > self.cands[shallow].separation {
                        shallow = i;
                    }
                }
                if cp.separation < self.cands[shallow].separation {
                    self.cands[shallow] = cp;
                }
            }
        }
    }

    fn finish(mut self) -> Manifold {
        let mut out = Manifold::empty();
        out.normal = self.normal;
        reduce_to_four(&mut self.cands[..self.count], out.normal, &mut out);
        out
    }
}

fn push_merged(groups: &mut Vec<MergedGroup>, m: Manifold) {
    if m.count == 0 {
        return;
    }
    let w = (1.0 + (-m.points[0].separation).max(0.0) * 10.0) * m.count as f32;
    if let Some(g) = groups.iter_mut().find(|g| g.normal.dot(m.normal) > 0.7) {
        g.push_manifold(&m, w);
    } else if groups.len() < 4 {
        let mut g = MergedGroup::new(m.normal);
        g.push_manifold(&m, w);
        groups.push(g);
    } else if let Some(best) = groups.iter_mut().max_by(|a, b| a.normal.dot(m.normal).total_cmp(&b.normal.dot(m.normal))) {
        best.push_manifold(&m, w);
    }
}

/// Reduces >4 contacts to the 4 maximizing area (deepest + furthest spread).
pub(crate) fn reduce_to_four(cands: &mut [ContactPoint], normal: Vec3, out: &mut Manifold) {
    if cands.len() <= 4 {
        for c in cands.iter() { out.push(*c); }
        return;
    }
    let mut i0 = 0usize;
    for i in 1..cands.len() {
        if cands[i].separation < cands[i0].separation { i0 = i; }
    }
    let mut i1 = i0;
    let mut d2_max = -1.0f32;
    for i in 0..cands.len() {
        let d2 = (cands[i].point_a - cands[i0].point_a).length_squared();
        if d2 > d2_max { d2_max = d2; i1 = i; }
    }
    let mut i2 = i0;
    let mut area_max = -1.0f32;
    let e01 = cands[i1].point_a - cands[i0].point_a;
    for i in 0..cands.len() {
        let a = e01.cross(cands[i].point_a - cands[i0].point_a).dot(normal).abs();
        if a > area_max { area_max = a; i2 = i; }
    }
    let mut i3 = i0;
    let mut score_max = -1.0f32;
    for i in 0..cands.len() {
        if i == i0 || i == i1 || i == i2 { continue; }
        let d = (cands[i].point_a - cands[i0].point_a).length_squared()
            + (cands[i].point_a - cands[i1].point_a).length_squared()
            + (cands[i].point_a - cands[i2].point_a).length_squared();
        if d > score_max { score_max = d; i3 = i; }
    }
    let kept = [i0, i1, i2, i3];
    for (k, &idx) in kept.iter().enumerate() {
        if !kept[..k].contains(&idx) { out.push(cands[idx]); }
    }
}

pub(crate) fn collide_convex_mesh(
    sa: &Shape, pa: Vec3, ra: Quat,
    sb: &Shape, pb: Vec3, rb: Quat,
    spec: f32,
    out: &mut Vec<Manifold>,
) {
    let Shape::TriMesh(ref mesh) = *sb else { return };
    let world_a = sa.world_bounds(pa, ra).grow(spec);
    let inv_rb = rb.conjugate();
    let local_bb = transform_bounds(&world_a, pb, inv_rb);
    let local_pa = inv_rb * (pa - pb);
    let local_ra = (inv_rb * ra).normalize();
    let mut groups: Vec<MergedGroup> = Vec::with_capacity(2);
    mesh.query_aabb(&local_bb, &mut |tri_idx| {
        let (v0, v1, v2) = mesh.triangle(tri_idx);
        let tri_n = mesh.meta[tri_idx as usize].normal;
        if let Some(mut m) = convex_triangle(sa, local_pa, local_ra, v0, v1, v2, tri_n, spec, tri_idx) {
            let fixed_local_n = mesh.fix_contact_normal(tri_idx, m.points[0].point_b, -m.normal);
            m.normal = -(rb * fixed_local_n);
            for p in &mut m.points[..m.count] {
                p.point_a = pb + rb * p.point_a;
                p.point_b = pb + rb * p.point_b;
            }
            push_merged(&mut groups, m);
        }
    });
    for g in groups {
        out.push(g.finish());
    }
}

pub(crate) fn collide_convex_hf(
    sa: &Shape, pa: Vec3, ra: Quat,
    sb: &Shape, pb: Vec3, rb: Quat,
    spec: f32,
    out: &mut Vec<Manifold>,
) {
    let Shape::HeightField(ref hf) = *sb else { return };
    let world_a = sa.world_bounds(pa, ra).grow(spec);
    let inv_rb = rb.conjugate();
    let local_bb = transform_bounds(&world_a, pb, inv_rb);
    let local_pa = inv_rb * (pa - pb);
    let local_ra = (inv_rb * ra).normalize();
    let (middle, low) = under(sa, local_pa, local_ra, &local_bb, spec);
    if let Some((height, up)) = hf.sample(middle.x, middle.z).filter(|s| s.0 > middle.y) {
        // Triangles alone would push it down: their nearest points are above it.
        let mut m = Manifold::empty();
        m.normal = -(rb * up);
        let deep = (height - middle.y) * up.y + low;
        let at = pb + rb * (middle - up * low);
        m.push(ContactPoint { point_a: at, point_b: at - m.normal * deep, separation: -deep, id: 8999 });
        out.push(m);
        return;
    }
    let mut idx = 0u32;
    let mut groups: Vec<MergedGroup> = Vec::with_capacity(2);
    hf.query_coarse(&local_bb, 24, &mut |v0, v1, v2, tri_n| {
        idx += 1;
        if let Some(mut m) = convex_triangle(sa, local_pa, local_ra, v0, v1, v2, tri_n, spec, idx) {
            if (-m.normal).dot(tri_n) > 0.65 {
                m.normal = -tri_n;
            }
            m.normal = rb * m.normal;
            for p in &mut m.points[..m.count] {
                p.point_a = pb + rb * p.point_a;
                p.point_b = pb + rb * p.point_b;
            }
            push_merged(&mut groups, m);
        }
    });
    // Emit one merged manifold per body + ground square for smooth terrain (no inner-edge bumps).
    if groups.len() <= 1 {
        for g in groups {
            out.push(g.finish());
        }
    } else if groups.iter().all(|g| g.normal.dot(groups[0].normal) > 0.5) {
        let mut all = MergedGroup::new(groups[0].normal);
        for g in groups {
            let weight = g.weight;
            all.push_manifold(&g.finish(), weight);
        }
        out.push(all.finish());
    } else {
        for g in groups {
            out.push(g.finish());
        }
    }
}

/// The point of a shape that has to be above the ground, and how far the shape goes on below it.
fn under(shape: &Shape, at: Vec3, turn: Quat, bounds: &Aabb, spec: f32) -> (Vec3, f32) {
    match *shape {
        Shape::Sphere { radius } => (at, radius),
        Shape::Capsule { half_height, radius } => {
            let up = turn * Vec3::Y * half_height;
            (if up.y > 0.0 { at - up } else { at + up }, radius)
        }
        _ => (at, (at.y - bounds.min.y - spec).max(0.0)),
    }
}

fn transform_bounds(world_a: &Aabb, pb: Vec3, inv_rb: Quat) -> Aabb {
    let mut local_bb = Aabb::EMPTY;
    for ix in 0..2 {
        for iy in 0..2 {
            for iz in 0..2 {
                let c = Vec3::new(
                    if ix == 0 { world_a.min.x } else { world_a.max.x },
                    if iy == 0 { world_a.min.y } else { world_a.max.y },
                    if iz == 0 { world_a.min.z } else { world_a.max.z },
                );
                let lc = inv_rb * (c - pb);
                local_bb = local_bb.join(Aabb { min: lc, max: lc });
            }
        }
    }
    local_bb
}

#[allow(clippy::too_many_arguments)]
fn convex_triangle(
    sa: &Shape, pa: Vec3, ra: Quat,
    v0: Vec3, v1: Vec3, v2: Vec3, tri_n: Vec3,
    spec: f32, tri_id: u32,
) -> Option<Manifold> {
    match *sa {
        Shape::Sphere { radius } => round_triangle(pa, pa, radius, &Triangle { corners: [v0, v1, v2], normal: tri_n }, spec, tri_id),
        Shape::Capsule { half_height, radius } => {
            let up = ra * Vec3::Y * half_height;
            round_triangle(pa - up, pa + up, radius, &Triangle { corners: [v0, v1, v2], normal: tri_n }, spec, tri_id)
        }
        Shape::Cylinder { half_height, radius } => {
            cylinder_triangle(pa, ra, half_height, radius, &Triangle { corners: [v0, v1, v2], normal: tri_n }, spec, tri_id)
        }
        Shape::Box { half } => box_triangle(pa, ra, half, v0, v1, v2, tri_n, spec, tri_id),
        Shape::ConvexHull(ref hull) => {
            if tri_n.dot(pa + ra * hull.center - v0) < -0.5 { return None; }
            let ground = Solid::Triangle([v0, v1, v2], tri_n);
            let mut m = solid_solid(&Solid::Hull(hull), pa, ra, &ground, Vec3::ZERO, Quat::IDENTITY, spec)?;
            for p in &mut m.points[..m.count] { p.id ^= tri_id.wrapping_mul(0x9e37_79b1); }
            Some(m)
        }
        _ => {
            let center = (v0 + v1 + v2) * (1.0 / 3.0);
            let hull = ConvexHull::from_points(&[v0, v1, v2, center - tri_n * 0.05]).ok()?;
            let g = gjk_epa(sa, pa, ra, &Shape::ConvexHull(hull.into()), Vec3::ZERO, Quat::IDENTITY);
            if g.distance > spec { return None; }
            let mut m = Manifold::empty();
            m.normal = if g.normal.dot(tri_n) < 0.0 { g.normal } else { -tri_n };
            m.push(ContactPoint {
                point_a: g.point_a, point_b: g.point_b, separation: g.distance, id: 9000 + tri_id,
            });
            Some(m)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn box_triangle(
    pa: Vec3, ra: Quat, half: Vec3,
    v0: Vec3, v1: Vec3, v2: Vec3, tri_n: Vec3,
    spec: f32, tri_id: u32,
) -> Option<Manifold> {
    let ma = Mat3::from_quat(ra);
    let r_box = half.x * tri_n.dot(ma.x).abs()
        + half.y * tri_n.dot(ma.y).abs()
        + half.z * tri_n.dot(ma.z).abs();
    let d_center = tri_n.dot(pa - v0);
    if d_center > r_box + spec || d_center < -r_box - 0.5 { return None; }
    let inv_r = ra.conjugate();
    let tv = [inv_r * (v0 - pa), inv_r * (v1 - pa), inv_r * (v2 - pa)];
    let tn = inv_r * tri_n;
    let min_x = fmin(fmin(tv[0].x, tv[1].x), tv[2].x);
    let max_x = fmax(fmax(tv[0].x, tv[1].x), tv[2].x);
    let min_y = fmin(fmin(tv[0].y, tv[1].y), tv[2].y);
    let max_y = fmax(fmax(tv[0].y, tv[1].y), tv[2].y);
    let min_z = fmin(fmin(tv[0].z, tv[1].z), tv[2].z);
    let max_z = fmax(fmax(tv[0].z, tv[1].z), tv[2].z);
    if max_x < -half.x - spec || min_x > half.x + spec
        || max_y < -half.y - spec || min_y > half.y + spec
        || max_z < -half.z - spec || min_z > half.z + spec
    {
        return None;
    }
    let mut poly = PolyBuf::new();
    poly.push(tv[0], 0);
    poly.push(tv[1], 1);
    poly.push(tv[2], 2);
    let side_axes = [
        (Vec3::X, half.x, 1u32), (-Vec3::X, half.x, 2u32),
        (Vec3::Y, half.y, 3u32), (-Vec3::Y, half.y, 4u32),
        (Vec3::Z, half.z, 5u32), (-Vec3::Z, half.z, 6u32),
    ];
    for &(n, off, tag) in &side_axes {
        poly = clip_poly_buf(&poly, n, off, tag);
        if poly.len == 0 { break; }
    }
    let blank = ContactPoint { point_a: Vec3::ZERO, point_b: Vec3::ZERO, separation: 0.0, id: 0 };
    let mut cands = [blank; PolyBuf::MOST + 8];
    let mut cnt = 0usize;
    let ext_t = if tn.x > 0.0 { half.x * tn.x } else { -half.x * tn.x }
        + if tn.y > 0.0 { half.y * tn.y } else { -half.y * tn.y }
        + if tn.z > 0.0 { half.z * tn.z } else { -half.z * tn.z };
    for &(p, pid) in &poly.pts[..poly.len] {
        let sep = -(tn.dot(p) + ext_t);
        if sep <= spec && cnt < cands.len() {
            let wp = pa + ra * p;
            cands[cnt] = ContactPoint {
                point_a: wp + tri_n * sep, point_b: wp, separation: sep, id: 12000 + tri_id * 8 + pid,
            };
            cnt += 1;
        }
    }
    let t_off = tri_n.dot(v0);
    let mut corner_id = 0u32;
    for sx in [-half.x, half.x] {
        for sy in [-half.y, half.y] {
            for sz in [-half.z, half.z] {
                let wc = pa + ra * Vec3::new(sx, sy, sz);
                let dist = tri_n.dot(wc) - t_off;
                if dist <= spec && dist >= -0.5 {
                    let proj = wc - tri_n * dist;
                    if point_in_triangle(proj, v0, v1, v2) && cnt < cands.len() {
                        cands[cnt] = ContactPoint {
                            point_a: wc,
                            point_b: proj,
                            separation: dist,
                            id: 20000 + tri_id * 8 + corner_id,
                        };
                        cnt += 1;
                    }
                }
                corner_id += 1;
            }
        }
    }
    if cnt == 0 { return None; }
    let mut m = Manifold::empty();
    m.normal = -tri_n;
    reduce_to_four(&mut cands[..cnt], m.normal, &mut m);
    if m.count == 0 { None } else { Some(m) }
}

fn point_in_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> bool {
    let e0 = b - a;
    let e1 = c - b;
    let e2 = a - c;
    let n = e0.cross(c - a);
    let eps = -1e-4 * n.length();
    e0.cross(p - a).dot(n) >= eps && e1.cross(p - b).dot(n) >= eps && e2.cross(p - c).dot(n) >= eps
}

