//! Thread-safe read-only scene queries (ray, shape cast, overlap, closest point) and batch APIs.

use crate::collide::closest_point_triangle;
use crate::gjk::{gjk_cast, gjk_distance, gjk_epa};
use crate::shape::Shape;
use crate::types::{fmin, BodyId, BodyKind, QueryFilter};
use crate::world::World;
use aero_jobs::Pool;
use aero_math::{Aabb, Quat, Ray, Vec3};

/// Result of a raycast or shape cast hit against a body in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CastHit {
    pub body: BodyId,
    /// Distance or fraction along the cast direction (units match `max_dist` / `dir`).
    pub t: f32,
    pub point: Vec3,
    pub normal: Vec3,
}

/// Closest surface point on a body to a queried point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClosestPointHit {
    pub body: BodyId,
    pub point: Vec3,
    pub normal: Vec3,
    /// Signed distance (`<= 0` when the query point is inside the shape).
    pub distance: f32,
}

impl World {
    pub(crate) fn passes_filter(&self, i: usize, filter: &QueryFilter) -> bool {
        if !self.bodies.alive[i] { return false; }
        if filter.ignore_body.index == i as u32 && filter.ignore_body.gen == self.bodies.gen[i] {
            return false;
        }
        if (self.bodies.layer[i] & filter.mask) == 0 { return false; }
        if self.bodies.is_sensor(i) && !filter.include_sensors { return false; }
        match BodyKind::from_u8(self.bodies.kind[i]) {
            Some(BodyKind::Static) => filter.include_static,
            Some(BodyKind::Kinematic) => filter.include_kinematic,
            Some(BodyKind::Dynamic) => filter.include_dynamic,
            None => false,
        }
    }

    /// Finds the closest hit of `ray` (up to `max_t`). Safe to call concurrently from many threads.
    pub fn raycast(&self, ray: &Ray, max_t: f32, filter: &QueryFilter) -> Option<CastHit> {
        if !ray.origin.is_finite() || !ray.direction.is_finite()
            || !max_t.is_finite() || max_t < 0.0
        {
            return None;
        }
        let dir_len = ray.direction.length();
        if dir_len < 1e-10 {
            return None;
        }
        let mut best_t = max_t;
        let mut best_hit: Option<CastHit> = None;
        self.tree.query_ray(ray, max_t, &mut |bi, _enter_t| {
            let i = bi as usize;
            if !self.passes_filter(i, filter) {
                return best_t;
            }
            let si = self.bodies.shape[i];
            let Some(shape) = self.shapes.get(si.index as usize)
                .filter(|s| s.gen == si.gen)
                .and_then(|s| s.shape.as_ref())
            else {
                return best_t;
            };
            let pos = self.bodies.pos(i);
            let rot = self.bodies.rot(i);
            if let Some((t, normal)) = raycast_shape(shape, pos, rot, ray, best_t) {
                if t < best_t || (t == best_t && best_hit.map(|h| bi < h.body.index).unwrap_or(true)) {
                    best_t = t;
                    best_hit = Some(CastHit {
                        body: BodyId { index: bi, gen: self.bodies.gen[i] },
                        t,
                        point: ray.at(t),
                        normal,
                    });
                }
            }
            best_t
        });
        best_hit
    }

    /// Collects all bodies hit by `ray` up to `max_t`, sorted deterministically by `(t, body.index)`.
    pub fn raycast_all(&self, ray: &Ray, max_t: f32, filter: &QueryFilter, out: &mut Vec<CastHit>) {
        out.clear();
        if !ray.origin.is_finite() || !ray.direction.is_finite()
            || !max_t.is_finite() || max_t < 0.0
        {
            return;
        }
        self.tree.query_ray(ray, max_t, &mut |bi, _t| {
            let i = bi as usize;
            if !self.passes_filter(i, filter) { return max_t; }
            let si = self.bodies.shape[i];
            let Some(shape) = self.shapes.get(si.index as usize)
                .filter(|s| s.gen == si.gen)
                .and_then(|s| s.shape.as_ref())
            else { return max_t };
            if let Some((t, normal)) = raycast_shape(shape, self.bodies.pos(i), self.bodies.rot(i), ray, max_t) {
                out.push(CastHit {
                    body: BodyId { index: bi, gen: self.bodies.gen[i] },
                    t,
                    point: ray.at(t),
                    normal,
                });
            }
            max_t
        });
        out.sort_by(|a, b| a.t.total_cmp(&b.t).then_with(|| a.body.index.cmp(&b.body.index)));
    }

    /// Linearly sweeps a convex `shape` starting at `(start, rot)` by `disp` (fraction `0..=1`).
    pub fn shape_cast(
        &self,
        shape: &Shape,
        start: Vec3,
        rot: Quat,
        disp: Vec3,
        filter: &QueryFilter,
    ) -> Option<CastHit> {
        if !shape.is_convex() || !start.is_finite() || !disp.is_finite() {
            return None;
        }
        let sweep_bb = shape.world_bounds(start, rot)
            .join(shape.world_bounds(start + disp, rot))
            .grow(0.02);
        let mut best_t = 1.0f32;
        let mut best: Option<CastHit> = None;
        self.tree.query_aabb(&sweep_bb, &mut |bi| {
            let i = bi as usize;
            if !self.passes_filter(i, filter) { return; }
            let si = self.bodies.shape[i];
            let Some(sb) = self.shapes.get(si.index as usize)
                .filter(|s| s.gen == si.gen)
                .and_then(|s| s.shape.as_ref())
            else { return };
            if let Some((t, point, normal)) = shape_cast_against(
                shape, start, rot, disp,
                sb, self.bodies.pos(i), self.bodies.rot(i),
                best_t,
            ) {
                if t < best_t || (t == best_t && best.map(|h| bi < h.body.index).unwrap_or(true)) {
                    best_t = t;
                    best = Some(CastHit {
                        body: BodyId { index: bi, gen: self.bodies.gen[i] },
                        t, point, normal,
                    });
                }
            }
        });
        best
    }

    /// Finds all bodies whose bounding box overlaps `aabb`, sorted by body index.
    pub fn overlap_aabb(&self, aabb: &Aabb, filter: &QueryFilter, out: &mut Vec<BodyId>) {
        out.clear();
        self.tree.query_aabb(aabb, &mut |bi| {
            let i = bi as usize;
            if self.passes_filter(i, filter) {
                out.push(BodyId { index: bi, gen: self.bodies.gen[i] });
            }
        });
        out.sort_unstable_by_key(|b| b.index);
    }

    /// Finds all bodies overlapping a convex `shape` placed at `(pos, rot)`, sorted by body index.
    pub fn overlap_shape(
        &self, shape: &Shape, pos: Vec3, rot: Quat, filter: &QueryFilter, out: &mut Vec<BodyId>,
    ) {
        out.clear();
        if !shape.is_convex() || !pos.is_finite() { return; }
        let bb = shape.world_bounds(pos, rot);
        let mut manifolds = Vec::new();
        self.tree.query_aabb(&bb, &mut |bi| {
            let i = bi as usize;
            if !self.passes_filter(i, filter) { return; }
            let si = self.bodies.shape[i];
            let Some(sb) = self.shapes.get(si.index as usize)
                .filter(|s| s.gen == si.gen)
                .and_then(|s| s.shape.as_ref())
            else { return };
            manifolds.clear();
            crate::collide::collide_shapes(
                shape, pos, rot,
                sb, self.bodies.pos(i), self.bodies.rot(i),
                0.0,
                &mut manifolds,
            );
            if manifolds.iter().any(|m| m.points[..m.count].iter().any(|p| p.separation <= 0.0)) {
                out.push(BodyId { index: bi, gen: self.bodies.gen[i] });
            }
        });
        out.sort_unstable_by_key(|b| b.index);
    }

    /// Finds the closest surface point among all matching bodies within `max_dist`.
    pub fn closest_point(&self, p: Vec3, max_dist: f32, filter: &QueryFilter) -> Option<ClosestPointHit> {
        if !p.is_finite() || !max_dist.is_finite() || max_dist < 0.0 { return None; }
        let bb = Aabb::around(p, Vec3::splat(max_dist));
        let mut best_d = max_dist;
        let mut best: Option<ClosestPointHit> = None;
        self.tree.query_aabb(&bb, &mut |bi| {
            let i = bi as usize;
            if !self.passes_filter(i, filter) { return; }
            let si = self.bodies.shape[i];
            let Some(sb) = self.shapes.get(si.index as usize)
                .filter(|s| s.gen == si.gen)
                .and_then(|s| s.shape.as_ref())
            else { return };
            if let Some((pt, n, d)) = closest_point_shape(sb, self.bodies.pos(i), self.bodies.rot(i), p, best_d) {
                if d < best_d || (d == best_d && best.map(|h| bi < h.body.index).unwrap_or(true)) {
                    best_d = d.max(0.0);
                    best = Some(ClosestPointHit {
                        body: BodyId { index: bi, gen: self.bodies.gen[i] },
                        point: pt, normal: n, distance: d,
                    });
                }
            }
        });
        best
    }

    /// Runs a batch of raycasts in parallel over `pool`. Results match index-for-index.
    pub fn raycast_batch(
        &self, pool: &Pool, rays: &[(Ray, f32)], filter: &QueryFilter, out: &mut Vec<Option<CastHit>>,
    ) {
        out.resize(rays.len(), None);
        pool.slices(out, 64, |start, chunk| {
            for (k, dst) in chunk.iter_mut().enumerate() {
                let (ref ray, max_t) = rays[start + k];
                *dst = self.raycast(ray, max_t, filter);
            }
        });
    }

    /// Runs a batch of convex shape casts in parallel over `pool`.
    pub fn shape_cast_batch(
        &self, pool: &Pool, casts: &[(&Shape, Vec3, Quat, Vec3)], filter: &QueryFilter,
        out: &mut Vec<Option<CastHit>>,
    ) {
        out.resize(casts.len(), None);
        pool.slices(out, 16, |start, chunk| {
            for (k, dst) in chunk.iter_mut().enumerate() {
                let (shape, pos, rot, disp) = casts[start + k];
                *dst = self.shape_cast(shape, pos, rot, disp, filter);
            }
        });
    }

    /// Runs a batch of AABB overlap queries in parallel over `pool`.
    pub fn overlap_batch(
        &self, pool: &Pool, boxes: &[Aabb], filter: &QueryFilter, out: &mut Vec<Vec<BodyId>>,
    ) {
        out.resize_with(boxes.len(), Vec::new);
        pool.slices(out, 32, |start, chunk| {
            for (k, dst) in chunk.iter_mut().enumerate() {
                self.overlap_aabb(&boxes[start + k], filter, dst);
            }
        });
    }

    /// Runs a batch of closest-point queries in parallel over `pool`.
    pub fn closest_point_batch(
        &self, pool: &Pool, points: &[(Vec3, f32)], filter: &QueryFilter,
        out: &mut Vec<Option<ClosestPointHit>>,
    ) {
        out.resize(points.len(), None);
        pool.slices(out, 32, |start, chunk| {
            for (k, dst) in chunk.iter_mut().enumerate() {
                let (p, md) = points[start + k];
                *dst = self.closest_point(p, md, filter);
            }
        });
    }
}

/// Raycasts a single shape at `(pos, rot)`, returning `(t, world_normal)` within `max_t`.
pub fn raycast_shape(shape: &Shape, pos: Vec3, rot: Quat, ray: &Ray, max_t: f32) -> Option<(f32, Vec3)> {
    let inv_r = rot.conjugate();
    let local_ray = Ray { origin: inv_r * (ray.origin - pos), direction: inv_r * ray.direction };
    let hit = match *shape {
        Shape::Sphere { radius } => ray_sphere(&local_ray, radius, max_t),
        Shape::Box { half } => ray_box(&local_ray, half, max_t),
        Shape::Capsule { half_height, radius } => ray_capsule(&local_ray, half_height, radius, max_t),
        Shape::Cylinder { half_height, radius } => ray_cylinder(&local_ray, half_height, radius, max_t),
        Shape::ConvexHull(ref h) => ray_hull(&local_ray, h, max_t),
        Shape::TriMesh(ref m) => m.raycast(&local_ray, max_t).map(|(t, n, _)| (t, n)),
        Shape::HeightField(ref hf) => hf.raycast(&local_ray, max_t),
        Shape::Compound(ref children) => {
            let mut best = max_t;
            let mut res = None;
            for c in children {
                if let Some((t, n)) = raycast_shape(&c.shape, c.offset, c.rotation, &local_ray, best) {
                    best = t;
                    res = Some((t, n));
                }
            }
            res
        }
    };
    hit.map(|(t, n)| (t, (rot * n).normalize_or(Vec3::Y)))
}

fn ray_sphere(ray: &Ray, r: f32, max_t: f32) -> Option<(f32, Vec3)> {
    let a = ray.direction.length_squared();
    let b = ray.origin.dot(ray.direction);
    let c = ray.origin.length_squared() - r * r;
    if c <= 0.0 {
        return Some((0.0, ray.origin.normalize_or(-ray.direction.normalize_or(Vec3::Y))));
    }
    let disc = b * b - a * c;
    if disc < 0.0 { return None; }
    let t = (-b - disc.sqrt()) / a;
    if t >= 0.0 && t <= max_t {
        Some((t, ray.at(t).normalize_or(Vec3::Y)))
    } else {
        None
    }
}

fn ray_box(ray: &Ray, half: Vec3, max_t: f32) -> Option<(f32, Vec3)> {
    let (mut tmin, mut tmax) = (0.0f32, max_t);
    let mut hit_n = Vec3::Y;
    for axis in 0..3 {
        let o = ray.origin[axis];
        let d = ray.direction[axis];
        if d.abs() < 1e-10 {
            if o < -half[axis] || o > half[axis] { return None; }
            continue;
        }
        let inv = 1.0 / d;
        let mut t1 = (-half[axis] - o) * inv;
        let mut t2 = (half[axis] - o) * inv;
        let mut n = Vec3::ZERO;
        n[axis] = -1.0;
        if t1 > t2 {
            std::mem::swap(&mut t1, &mut t2);
            n[axis] = 1.0;
        }
        if t1 > tmin {
            tmin = t1;
            hit_n = n;
        }
        tmax = fmin(tmax, t2);
        if tmin > tmax { return None; }
    }
    Some((tmin, hit_n))
}

fn ray_capsule(ray: &Ray, hh: f32, r: f32, max_t: f32) -> Option<(f32, Vec3)> {
    let mut best_t = max_t;
    let mut best_n = Vec3::Y;
    let mut found = false;
    // Cylinder barrel along Y in [-hh, hh].
    let a = ray.direction.x * ray.direction.x + ray.direction.z * ray.direction.z;
    if a > 1e-10 {
        let b = ray.origin.x * ray.direction.x + ray.origin.z * ray.direction.z;
        let c = ray.origin.x * ray.origin.x + ray.origin.z * ray.origin.z - r * r;
        let disc = b * b - a * c;
        if disc >= 0.0 {
            let t = (-b - disc.sqrt()) / a;
            if t >= 0.0 && t <= best_t {
                let p = ray.at(t);
                if p.y >= -hh && p.y <= hh {
                    best_t = t;
                    best_n = Vec3::new(p.x, 0.0, p.z).normalize_or(Vec3::X);
                    found = true;
                }
            }
        }
    }
    for cap_y in [-hh, hh] {
        let sub = Ray { origin: ray.origin - Vec3::new(0.0, cap_y, 0.0), direction: ray.direction };
        if let Some((t, n)) = ray_sphere(&sub, r, best_t) {
            best_t = t;
            best_n = n;
            found = true;
        }
    }
    if found { Some((best_t, best_n)) } else { None }
}

fn ray_cylinder(ray: &Ray, hh: f32, r: f32, max_t: f32) -> Option<(f32, Vec3)> {
    let mut best_t = max_t;
    let mut best_n = Vec3::Y;
    let mut found = false;
    let a = ray.direction.x * ray.direction.x + ray.direction.z * ray.direction.z;
    if a > 1e-10 {
        let b = ray.origin.x * ray.direction.x + ray.origin.z * ray.direction.z;
        let c = ray.origin.x * ray.origin.x + ray.origin.z * ray.origin.z - r * r;
        let disc = b * b - a * c;
        if disc >= 0.0 {
            let t = (-b - disc.sqrt()) / a;
            if t >= 0.0 && t <= best_t {
                let p = ray.at(t);
                if p.y >= -hh && p.y <= hh {
                    best_t = t;
                    best_n = Vec3::new(p.x, 0.0, p.z).normalize_or(Vec3::X);
                    found = true;
                }
            }
        }
    }
    if ray.direction.y.abs() > 1e-10 {
        for (cap_y, ny) in [(-hh, -1.0), (hh, 1.0)] {
            let t = (cap_y - ray.origin.y) / ray.direction.y;
            if t >= 0.0 && t <= best_t {
                let p = ray.at(t);
                if p.x * p.x + p.z * p.z <= r * r {
                    best_t = t;
                    best_n = Vec3::new(0.0, ny, 0.0);
                    found = true;
                }
            }
        }
    }
    if found { Some((best_t, best_n)) } else { None }
}

fn ray_hull(ray: &Ray, hull: &crate::hull::ConvexHull, max_t: f32) -> Option<(f32, Vec3)> {
    let mut tmin = 0.0f32;
    let mut tmax = max_t;
    let mut hit_n = Vec3::Y;
    for i in 0..hull.normals.len() {
        let n = hull.normals[i];
        let off = hull.offsets[i];
        let num = off - n.dot(ray.origin);
        let den = n.dot(ray.direction);
        if den.abs() < 1e-10 {
            if num < 0.0 { return None; }
        } else {
            let t = num / den;
            if den < 0.0 {
                if t > tmin { tmin = t; hit_n = n; }
            } else if t < tmax {
                tmax = t;
            }
            if tmin > tmax { return None; }
        }
    }
    Some((tmin, hit_n))
}

/// Sweeps convex shape `sa` against any target shape `sb` (including meshes, height fields, compounds).
pub fn shape_cast_against(
    sa: &Shape, pa: Vec3, ra: Quat, disp: Vec3,
    sb: &Shape, pb: Vec3, rb: Quat,
    max_t: f32,
) -> Option<(f32, Vec3, Vec3)> {
    match *sb {
        Shape::Compound(ref children) => {
            let mut best = max_t;
            let mut hit = None;
            for c in children {
                let wp = pb + rb * c.offset;
                let wr = (rb * c.rotation).normalize();
                if let Some((t, p, n)) = shape_cast_against(sa, pa, ra, disp, &c.shape, wp, wr, best) {
                    best = t;
                    hit = Some((t, p, n));
                }
            }
            hit
        }
        Shape::TriMesh(ref mesh) => {
            let inv_rb = rb.conjugate();
            let sweep_w = sa.world_bounds(pa, ra).join(sa.world_bounds(pa + disp, ra)).grow(0.02);
            let mut local_bb = Aabb::EMPTY;
            for ix in 0..2 { for iy in 0..2 { for iz in 0..2 {
                let c = Vec3::new(
                    if ix == 0 { sweep_w.min.x } else { sweep_w.max.x },
                    if iy == 0 { sweep_w.min.y } else { sweep_w.max.y },
                    if iz == 0 { sweep_w.min.z } else { sweep_w.max.z },
                );
                let lc = inv_rb * (c - pb);
                local_bb = local_bb.join(Aabb { min: lc, max: lc });
            }}}
            let l_pa = inv_rb * (pa - pb);
            let l_ra = (inv_rb * ra).normalize();
            let l_disp = inv_rb * disp;
            let mut best_t = max_t;
            let mut hit = None;
            mesh.query_aabb(&local_bb, &mut |ti| {
                let (a, b, c) = mesh.triangle(ti);
                let tn = mesh.meta[ti as usize].normal;
                if let Some((t, p, n)) = cast_convex_tri(sa, l_pa, l_ra, l_disp, a, b, c, tn, best_t) {
                    best_t = t;
                    hit = Some((t, pb + rb * p, rb * n));
                }
            });
            hit
        }
        Shape::HeightField(ref hf) => {
            let inv_rb = rb.conjugate();
            let sweep_w = sa.world_bounds(pa, ra).join(sa.world_bounds(pa + disp, ra)).grow(0.02);
            let mut local_bb = Aabb::EMPTY;
            for ix in 0..2 { for iy in 0..2 { for iz in 0..2 {
                let c = Vec3::new(
                    if ix == 0 { sweep_w.min.x } else { sweep_w.max.x },
                    if iy == 0 { sweep_w.min.y } else { sweep_w.max.y },
                    if iz == 0 { sweep_w.min.z } else { sweep_w.max.z },
                );
                let lc = inv_rb * (c - pb);
                local_bb = local_bb.join(Aabb { min: lc, max: lc });
            }}}
            let l_pa = inv_rb * (pa - pb);
            let l_ra = (inv_rb * ra).normalize();
            let l_disp = inv_rb * disp;
            let mut best_t = max_t;
            let mut hit = None;
            hf.query_triangles(&local_bb, &mut |a, b, c, tn| {
                if let Some((t, p, n)) = cast_convex_tri(sa, l_pa, l_ra, l_disp, a, b, c, tn, best_t) {
                    best_t = t;
                    hit = Some((t, pb + rb * p, rb * n));
                }
            });
            hit
        }
        _ if sb.is_convex() => gjk_cast(sa, pa, ra, disp, sb, pb, rb, max_t),
        _ => None,
    }
}

fn cast_convex_tri(
    sa: &Shape, pa: Vec3, ra: Quat, disp: Vec3,
    a: Vec3, b: Vec3, c: Vec3, tri_n: Vec3, max_t: f32,
) -> Option<(f32, Vec3, Vec3)> {
    let center = (a + b + c) * (1.0 / 3.0);
    let hull = crate::hull::ConvexHull::from_points(&[a, b, c, center - tri_n * 0.02]).ok()?;
    gjk_cast(sa, pa, ra, disp, &Shape::ConvexHull(hull), Vec3::ZERO, Quat::IDENTITY, max_t)
}

fn closest_point_shape(
    sb: &Shape, pb: Vec3, rb: Quat, p: Vec3, max_dist: f32,
) -> Option<(Vec3, Vec3, f32)> {
    match *sb {
        Shape::Compound(ref children) => {
            let mut best_d = max_dist;
            let mut best = None;
            for c in children {
                let wp = pb + rb * c.offset;
                let wr = (rb * c.rotation).normalize();
                if let Some((pt, n, d)) = closest_point_shape(&c.shape, wp, wr, p, best_d) {
                    best_d = d.max(0.0);
                    best = Some((pt, n, d));
                }
            }
            best
        }
        Shape::TriMesh(ref mesh) => {
            let lp = rb.conjugate() * (p - pb);
            let bb = Aabb::around(lp, Vec3::splat(max_dist));
            let mut best_d2 = max_dist * max_dist;
            let mut best_c = Vec3::ZERO;
            let mut best_n = Vec3::Y;
            let mut found = false;
            mesh.query_aabb(&bb, &mut |ti| {
                let (a, b, c) = mesh.triangle(ti);
                let q = closest_point_triangle(lp, a, b, c);
                let d2 = (lp - q).length_squared();
                if d2 <= best_d2 {
                    best_d2 = d2;
                    best_c = q;
                    best_n = (lp - q).normalize_or(mesh.meta[ti as usize].normal);
                    found = true;
                }
            });
            found.then(|| (pb + rb * best_c, rb * best_n, best_d2.sqrt()))
        }
        Shape::HeightField(ref hf) => {
            let lp = rb.conjugate() * (p - pb);
            let bb = Aabb::around(lp, Vec3::splat(max_dist));
            let mut best_d2 = max_dist * max_dist;
            let mut best_c = Vec3::ZERO;
            let mut best_n = Vec3::Y;
            let mut found = false;
            hf.query_triangles(&bb, &mut |a, b, c, n| {
                let q = closest_point_triangle(lp, a, b, c);
                let d2 = (lp - q).length_squared();
                if d2 <= best_d2 {
                    best_d2 = d2;
                    best_c = q;
                    best_n = (lp - q).normalize_or(n);
                    found = true;
                }
            });
            found.then(|| (pb + rb * best_c, rb * best_n, best_d2.sqrt()))
        }
        Shape::Sphere { radius } => {
            let d = p - pb;
            let len = d.length();
            let n = if len > 1e-8 { d / len } else { Vec3::Y };
            let dist = len - radius;
            (dist <= max_dist).then_some((pb + n * radius, n, dist))
        }
        Shape::Box { half } => {
            let lp = rb.conjugate() * (p - pb);
            let clamped = Vec3::new(
                lp.x.clamp(-half.x, half.x),
                lp.y.clamp(-half.y, half.y),
                lp.z.clamp(-half.z, half.z),
            );
            let diff = lp - clamped;
            let d2 = diff.length_squared();
            if d2 > 1e-12 {
                let dist = d2.sqrt();
                (dist <= max_dist).then_some((pb + rb * clamped, rb * (diff / dist), dist))
            } else {
                // Inside box: push out through the nearest face.
                let dx = half.x - lp.x.abs();
                let dy = half.y - lp.y.abs();
                let dz = half.z - lp.z.abs();
                let (ln, face_p, dist) = if dx <= dy && dx <= dz {
                    let s = if lp.x >= 0.0 { 1.0 } else { -1.0 };
                    (Vec3::new(s, 0.0, 0.0), Vec3::new(s * half.x, lp.y, lp.z), -dx)
                } else if dy <= dz {
                    let s = if lp.y >= 0.0 { 1.0 } else { -1.0 };
                    (Vec3::new(0.0, s, 0.0), Vec3::new(lp.x, s * half.y, lp.z), -dy)
                } else {
                    let s = if lp.z >= 0.0 { 1.0 } else { -1.0 };
                    (Vec3::new(0.0, 0.0, s), Vec3::new(lp.x, lp.y, s * half.z), -dz)
                };
                Some((pb + rb * face_p, rb * ln, dist))
            }
        }
        _ if sb.is_convex() => {
            let probe = Shape::Sphere { radius: 0.0001 };
            let g = gjk_distance(&probe, p, Quat::IDENTITY, sb, pb, rb);
            if g.overlapping {
                let ge = gjk_epa(&probe, p, Quat::IDENTITY, sb, pb, rb);
                Some((ge.point_b, -ge.normal, ge.distance))
            } else if g.distance <= max_dist {
                Some((g.point_b, -g.normal, g.distance))
            } else {
                None
            }
        }
        _ => None,
    }
}
