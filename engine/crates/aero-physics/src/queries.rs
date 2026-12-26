//! Thread-safe read-only scene queries (ray, shape cast, overlap, closest point) and batches.

use crate::shape::Shape;
use crate::tree::safe_inv_dir;
use crate::types::{BodyId, BodyKind, QueryFilter};
use crate::world::World;
use aero_jobs::Pool;
use aero_math::{Aabb, Quat, Ray, Vec3};

pub use crate::queries_geom::{raycast_shape, shape_cast_against};
use crate::queries_geom::{closest_point_shape, ray_box_inv, ray_sphere};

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

#[inline]
fn is_default_filter(f: &QueryFilter) -> bool {
    f.mask == u32::MAX
        && f.include_static
        && f.include_kinematic
        && f.include_dynamic
        && !f.include_sensors
        && !f.ignore_body.is_valid()
        && f.ignore_group == 0
}

impl World {
    #[inline]
    pub(crate) fn passes_filter(&self, i: usize, filter: &QueryFilter) -> bool {
        if !self.bodies.alive[i] { return false; }
        if filter.ignore_body.index == i as u32 && filter.ignore_body.gen == self.bodies.gen[i] {
            return false;
        }
        if filter.ignore_group != 0 && filter.ignore_group == self.bodies.ignore_group[i] { return false; }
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
    #[inline]
    pub fn raycast(&self, ray: &Ray, max_t: f32, filter: &QueryFilter) -> Option<CastHit> {
        if !ray.origin.is_finite() || !ray.direction.is_finite()
            || !max_t.is_finite() || max_t < 0.0
        {
            return None;
        }
        let dir2 = ray.direction.length_squared();
        if dir2 < 1e-20 {
            return None;
        }
        let default_f = is_default_filter(filter);
        let mut best_t = max_t;
        let mut best_bi = u32::MAX;
        let mut best_n = Vec3::Y;
        let bodies = &self.bodies;
        let shapes = &self.shapes;

        self.tree.query_ray(ray, max_t, |bi, _enter_t| {
            let i = bi as usize;
            if default_f {
                if !bodies.alive[i] || bodies.is_sensor(i) {
                    return best_t;
                }
            } else if !self.passes_filter(i, filter) {
                return best_t;
            }
            let si = bodies.shape[i];
            let Some(shape) = shapes.get(si.index as usize)
                .filter(|s| s.gen == si.gen)
                .and_then(|s| s.shape.as_ref())
            else {
                return best_t;
            };
            let pos = bodies.pos(i);
            let rot = bodies.rot(i);
            // Inline hot Box/Sphere paths to skip indirect dispatch and redundant normal work.
            let hit = match *shape {
                Shape::Box { half } => {
                    let inv_r = rot.conjugate();
                    let lo = inv_r * (ray.origin - pos);
                    let ld = inv_r * ray.direction;
                    let inv_d = Vec3::new(safe_inv_dir(ld.x), safe_inv_dir(ld.y), safe_inv_dir(ld.z));
                    ray_box_inv(lo, inv_d, half, best_t).map(|(t, ln)| (t, rot * ln))
                }
                Shape::Sphere { radius } => {
                    let lo = ray.origin - pos;
                    let local_ray = Ray { origin: lo, direction: ray.direction };
                    ray_sphere(&local_ray, radius, best_t)
                }
                _ => raycast_shape(shape, pos, rot, ray, best_t),
            };
            if let Some((t, normal)) = hit {
                if t < best_t || (t == best_t && bi < best_bi) {
                    best_t = t;
                    best_bi = bi;
                    best_n = normal;
                }
            }
            best_t
        });
        if best_bi == u32::MAX {
            None
        } else {
            Some(CastHit {
                body: BodyId { index: best_bi, gen: bodies.gen[best_bi as usize] },
                t: best_t,
                point: ray.at(best_t),
                normal: best_n.normalize_or(Vec3::Y),
            })
        }
    }
    /// Whether anything is in the way. Quicker than `raycast`, since any hit will do.
    pub fn is_blocked(&self, ray: &Ray, max_t: f32, filter: &QueryFilter) -> bool {
        if !ray.origin.is_finite() || !(ray.direction.length_squared() > 1e-20) || !(max_t >= 0.0) {
            return false;
        }
        let mut found = false;
        self.tree.query_ray(ray, max_t, |bi, _| {
            let i = bi as usize;
            if !found && self.passes_filter(i, filter) {
                let shape = self.shape(self.bodies.shape[i]);
                found = shape.is_some_and(|s| raycast_shape(s, self.bodies.pos(i), self.bodies.rot(i), ray, max_t).is_some());
            }
            // Nothing is nearer than this, which ends the search.
            if found { -1.0 } else { max_t }
        });
        found
    }


    /// Collects all bodies hit by `ray` up to `max_t`, sorted deterministically by `(t, body.index)`.
    pub fn raycast_all(&self, ray: &Ray, max_t: f32, filter: &QueryFilter, out: &mut Vec<CastHit>) {
        out.clear();
        if !ray.origin.is_finite() || !ray.direction.is_finite()
            || !max_t.is_finite() || max_t < 0.0
        {
            return;
        }
        self.tree.query_ray(ray, max_t, |bi, _t| {
            let i = bi as usize;
            if !self.passes_filter(i, filter) { return max_t; }
            let si = self.bodies.shape[i];
            let Some(shape) = self.shapes.get(si.index as usize)
                .filter(|s| s.gen == si.gen)
                .and_then(|s| s.shape.as_ref())
            else { return max_t };
            if let Some((t, normal)) = raycast_shape(
                shape, self.bodies.pos(i), self.bodies.rot(i), ray, max_t,
            ) {
                out.push(CastHit {
                    body: BodyId { index: bi, gen: self.bodies.gen[i] },
                    t, point: ray.at(t), normal,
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
            // The tree has room around everything that moves, and how much depends on the past.
            let shape = self.shape(self.bodies.shape[i]);
            if self.passes_filter(i, filter) && shape.is_some_and(|s| s.world_bounds(self.bodies.pos(i), self.bodies.rot(i)).overlaps(aabb)) {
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
            if let Some((pt, n, d)) = closest_point_shape(
                sb, self.bodies.pos(i), self.bodies.rot(i), p, best_d,
            ) {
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
        if is_default_filter(filter) {
            if rays.len() >= 1024 && self.bodies.len() >= 64 {
                let bvh = crate::ray_bvh::RayBvh::build(&self.bodies, &self.shapes);
                pool.slices(out, 128, |start, chunk| {
                    for (k, dst) in chunk.iter_mut().enumerate() {
                        let (ref ray, max_t) = rays[start + k];
                        *dst = bvh.raycast(&self.bodies, &self.shapes, ray, max_t);
                    }
                });
                return;
            }
            pool.slices(out, 64, |start, chunk| {
                for (k, dst) in chunk.iter_mut().enumerate() {
                    let (ref ray, max_t) = rays[start + k];
                    *dst = self.raycast_default(ray, max_t);
                }
            });
        } else {
            pool.slices(out, 64, |start, chunk| {
                for (k, dst) in chunk.iter_mut().enumerate() {
                    let (ref ray, max_t) = rays[start + k];
                    *dst = self.raycast(ray, max_t, filter);
                }
            });
        }
    }

    #[inline]
    fn raycast_default(&self, ray: &Ray, max_t: f32) -> Option<CastHit> {
        if !ray.origin.is_finite() || !ray.direction.is_finite()
            || !max_t.is_finite() || max_t < 0.0
            || ray.direction.length_squared() < 1e-20
        {
            return None;
        }
        let mut best_t = max_t;
        let mut best_bi = u32::MAX;
        let mut best_n = Vec3::Y;
        let bodies = &self.bodies;
        let shapes = &self.shapes;
        let ro = ray.origin;
        let rd = ray.direction;

        self.tree.query_ray(ray, max_t, |bi, _enter_t| {
            let i = bi as usize;
            if !bodies.alive[i] || bodies.is_sensor(i) {
                return best_t;
            }
            let si = bodies.shape[i];
            let Some(shape) = shapes[si.index as usize].shape.as_ref() else {
                return best_t;
            };
            let pos = bodies.pos(i);
            let rot = bodies.rot(i);
            let hit = match *shape {
                Shape::Box { half } => {
                    let inv_r = rot.conjugate();
                    let lo = inv_r * (ro - pos);
                    let ld = inv_r * rd;
                    let inv_d = Vec3::new(safe_inv_dir(ld.x), safe_inv_dir(ld.y), safe_inv_dir(ld.z));
                    ray_box_inv(lo, inv_d, half, best_t).map(|(t, ln)| (t, rot * ln))
                }
                Shape::Sphere { radius } => {
                    ray_sphere(&Ray { origin: ro - pos, direction: rd }, radius, best_t)
                }
                _ => raycast_shape(shape, pos, rot, ray, best_t),
            };
            if let Some((t, normal)) = hit {
                if t < best_t || (t == best_t && bi < best_bi) {
                    best_t = t;
                    best_bi = bi;
                    best_n = normal;
                }
            }
            best_t
        });
        if best_bi == u32::MAX {
            None
        } else {
            Some(CastHit {
                body: BodyId { index: best_bi, gen: bodies.gen[best_bi as usize] },
                t: best_t,
                point: ray.at(best_t),
                normal: best_n.normalize_or(Vec3::Y),
            })
        }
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
