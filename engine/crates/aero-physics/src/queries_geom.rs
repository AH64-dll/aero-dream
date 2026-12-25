//! Per-shape analytic raycast, shape cast, and closest-point geometry kernels.

use crate::collide_round::{round_cast, Triangle};
use crate::collide::closest_point_triangle;
use crate::gjk::{gjk_cast, gjk_distance, gjk_epa};
use crate::shape::Shape;
use crate::tree::safe_inv_dir;
use aero_math::{Aabb, Quat, Ray, Vec3};

/// Raycasts a single shape at `(pos, rot)`, returning `(t, world_normal)` within `max_t`.
pub fn raycast_shape(shape: &Shape, pos: Vec3, rot: Quat, ray: &Ray, max_t: f32) -> Option<(f32, Vec3)> {
    let inv_r = rot.conjugate();
    let local_ray = Ray { origin: inv_r * (ray.origin - pos), direction: inv_r * ray.direction };
    let hit = match *shape {
        Shape::Sphere { radius } => ray_sphere(&local_ray, radius, max_t),
        Shape::Box { half } => {
            let inv_d = Vec3::new(
                safe_inv_dir(local_ray.direction.x),
                safe_inv_dir(local_ray.direction.y),
                safe_inv_dir(local_ray.direction.z),
            );
            ray_box_inv(local_ray.origin, inv_d, half, max_t)
        }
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

#[inline(always)]
pub(crate) fn ray_sphere(ray: &Ray, r: f32, max_t: f32) -> Option<(f32, Vec3)> {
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

/// Branchless slab ray-box test using precomputed safe inverse direction.
#[inline(always)]
pub(crate) fn ray_box_inv(o: Vec3, inv_d: Vec3, half: Vec3, max_t: f32) -> Option<(f32, Vec3)> {
    let tx1 = (-half.x - o.x) * inv_d.x;
    let tx2 = (half.x - o.x) * inv_d.x;
    let tx_min = tx1.min(tx2);
    let tx_max = tx1.max(tx2);

    let ty1 = (-half.y - o.y) * inv_d.y;
    let ty2 = (half.y - o.y) * inv_d.y;
    let ty_min = ty1.min(ty2);
    let ty_max = ty1.max(ty2);

    let tz1 = (-half.z - o.z) * inv_d.z;
    let tz2 = (half.z - o.z) * inv_d.z;
    let tz_min = tz1.min(tz2);
    let tz_max = tz1.max(tz2);

    let tmin = tx_min.max(ty_min).max(tz_min).max(0.0);
    let tmax = tx_max.min(ty_max).min(tz_max).min(max_t);
    if tmin > tmax {
        return None;
    }
    let n = if tx_min >= ty_min && tx_min >= tz_min {
        Vec3::new(if inv_d.x < 0.0 { 1.0 } else { -1.0 }, 0.0, 0.0)
    } else if ty_min >= tz_min {
        Vec3::new(0.0, if inv_d.y < 0.0 { 1.0 } else { -1.0 }, 0.0)
    } else {
        Vec3::new(0.0, 0.0, if inv_d.z < 0.0 { 1.0 } else { -1.0 })
    };
    Some((tmin, n))
}

fn ray_capsule(ray: &Ray, hh: f32, r: f32, max_t: f32) -> Option<(f32, Vec3)> {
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
#[allow(clippy::too_many_arguments)]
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
            let local_bb = transform_aabb(&sweep_w, pb, inv_rb);
            let (l_pa, l_ra, l_disp) = (inv_rb * (pa - pb), (inv_rb * ra).normalize(), inv_rb * disp);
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
            let local_bb = transform_aabb(&sweep_w, pb, inv_rb);
            let (l_pa, l_ra, l_disp) = (inv_rb * (pa - pb), (inv_rb * ra).normalize(), inv_rb * disp);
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

fn transform_aabb(bb: &Aabb, pb: Vec3, inv_rb: Quat) -> Aabb {
    let mut local_bb = Aabb::EMPTY;
    for ix in 0..2 {
        for iy in 0..2 {
            for iz in 0..2 {
                let c = Vec3::new(
                    if ix == 0 { bb.min.x } else { bb.max.x },
                    if iy == 0 { bb.min.y } else { bb.max.y },
                    if iz == 0 { bb.min.z } else { bb.max.z },
                );
                let lc = inv_rb * (c - pb);
                local_bb = local_bb.join(Aabb { min: lc, max: lc });
            }
        }
    }
    local_bb
}

#[allow(clippy::too_many_arguments)]
fn cast_convex_tri(
    sa: &Shape, pa: Vec3, ra: Quat, disp: Vec3,
    a: Vec3, b: Vec3, c: Vec3, tri_n: Vec3, max_t: f32,
) -> Option<(f32, Vec3, Vec3)> {
    let (line, radius) = match *sa {
        Shape::Sphere { radius } => (Vec3::ZERO, radius),
        Shape::Capsule { half_height, radius } => (ra * Vec3::Y * half_height, radius),
        _ => (Vec3::ZERO, 0.0),
    };
    if radius > 0.0 {
        return round_cast(pa - line, pa + line, radius, disp, &Triangle { corners: [a, b, c], normal: tri_n }, max_t);
    }
    let center = (a + b + c) * (1.0 / 3.0);
    let hull = crate::hull::ConvexHull::from_points(&[a, b, c, center - tri_n * 0.02]).ok()?;
    gjk_cast(sa, pa, ra, disp, &Shape::ConvexHull(hull.into()), Vec3::ZERO, Quat::IDENTITY, max_t)
}

pub(crate) fn closest_point_shape(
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
            let (mut best_d2, mut best_c) = (max_dist * max_dist, Vec3::ZERO);
            let (mut best_n, mut found) = (Vec3::Y, false);
            mesh.query_aabb(&bb, &mut |ti| {
                let (a, b, c) = mesh.triangle(ti);
                let q = closest_point_triangle(lp, a, b, c);
                let d2 = (lp - q).length_squared();
                if d2 <= best_d2 {
                    best_d2 = d2; best_c = q;
                    best_n = (lp - q).normalize_or(mesh.meta[ti as usize].normal);
                    found = true;
                }
            });
            found.then(|| (pb + rb * best_c, rb * best_n, best_d2.sqrt()))
        }
        Shape::HeightField(ref hf) => {
            let lp = rb.conjugate() * (p - pb);
            let bb = Aabb::around(lp, Vec3::splat(max_dist));
            let (mut best_d2, mut best_c) = (max_dist * max_dist, Vec3::ZERO);
            let (mut best_n, mut found) = (Vec3::Y, false);
            hf.query_triangles(&bb, &mut |a, b, c, n| {
                let q = closest_point_triangle(lp, a, b, c);
                let d2 = (lp - q).length_squared();
                if d2 <= best_d2 {
                    best_d2 = d2; best_c = q;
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
                let (dx, dy, dz) = (half.x - lp.x.abs(), half.y - lp.y.abs(), half.z - lp.z.abs());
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
