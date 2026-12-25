//! Thread-safe 2D scene queries (ray, shape cast, overlap, closest point) and batch APIs.

use crate::collide::collide_shapes_2d;
use crate::collide_seg::closest_pt_seg;
use crate::shape::Shape2D;
use crate::types::{inv_rot2, rot2, Aabb2, BodyId2D, BodyKind2D, QueryFilter2D};
use crate::world::World2D;
use aero_jobs::Pool;
use aero_math::{sin_cos, Vec2};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CastHit2D {
    pub body: BodyId2D,
    pub t: f32,
    pub point: Vec2,
    pub normal: Vec2,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClosestPointHit2D {
    pub body: BodyId2D,
    pub point: Vec2,
    pub normal: Vec2,
    pub distance: f32,
}

impl World2D {
    pub(crate) fn passes_filter(&self, i: usize, f: &QueryFilter2D) -> bool {
        if !self.bodies.alive[i] { return false; }
        if f.ignore_body.index == i as u32 && f.ignore_body.gen == self.bodies.gen[i] { return false; }
        if (self.bodies.layer[i] & f.mask) == 0 { return false; }
        if self.bodies.is_sensor(i) && !f.include_sensors { return false; }
        if !f.include_one_way {
            if let Some(sh) = self.shape(self.bodies.shape[i]) {
                if sh.is_one_way() { return false; }
            }
        }
        match BodyKind2D::from_u8(self.bodies.kind[i]) {
            Some(BodyKind2D::Static) => f.include_static,
            Some(BodyKind2D::Kinematic) => f.include_kinematic,
            Some(BodyKind2D::Dynamic) => f.include_dynamic,
            None => false,
        }
    }

    pub fn raycast(&self, origin: Vec2, dir: Vec2, max_t: f32, f: &QueryFilter2D) -> Option<CastHit2D> {
        if !origin.is_finite() || !dir.is_finite() || !max_t.is_finite() || max_t < 0.0 { return None; }
        if dir.length_squared() < 1e-12 { return None; }
        let mut best_t = max_t;
        let mut best: Option<CastHit2D> = None;
        self.tree.query_ray(origin, dir, max_t, &mut |bi| {
            let i = bi as usize;
            if !self.passes_filter(i, f) { return best_t; }
            let Some(sh) = self.shape(self.bodies.shape[i]) else { return best_t };
            let hit = raycast_shape_2d(
                sh, self.bodies.pos(i), self.bodies.cos[i], self.bodies.sin[i],
                origin, dir, best_t,
            );
            if let Some((t, n)) = hit {
                if t < best_t || (t == best_t && best.map(|h| bi < h.body.index).unwrap_or(true)) {
                    best_t = t;
                    best = Some(CastHit2D {
                        body: BodyId2D { index: bi, gen: self.bodies.gen[i] },
                        t, point: origin + dir * t, normal: n,
                    });
                }
            }
            best_t
        });
        best
    }

    /// Sweeps a convex shape along `disp` using iterative collision bisection (fraction `0..=1`).
    pub fn shape_cast(
        &self, shape: &Shape2D, start: Vec2, angle: f32, disp: Vec2, f: &QueryFilter2D,
    ) -> Option<CastHit2D> {
        if !shape.is_convex() || !start.is_finite() || !disp.is_finite() { return None; }
        let (s, c) = sin_cos(angle);
        let bb = shape.world_bounds(start, c, s).join(shape.world_bounds(start + disp, c, s)).grow(0.02);
        let mut best_t = 1.0f32;
        let mut best: Option<CastHit2D> = None;
        let mut manifolds = Vec::new();
        self.tree.query_aabb(&bb, &mut |bi| {
            let i = bi as usize;
            if !self.passes_filter(i, f) { return; }
            let Some(sb) = self.shape(self.bodies.shape[i]) else { return };
            // Coarse check via sampled steps then binary refine.
            let steps = ((disp.length() / 0.15).ceil() as usize).clamp(4, 32);
            let mut hit_hi = None;
            let mut lo = 0.0f32;
            for step in 0..=steps {
                let t = step as f32 / steps as f32 * best_t;
                manifolds.clear();
                collide_shapes_2d(
                    shape, start + disp * t, c, s,
                    sb, self.bodies.pos(i), self.bodies.cos[i], self.bodies.sin[i],
                    0.0, &mut manifolds,
                );
                if manifolds.iter().any(|m| m.points[..m.count].iter().any(|p| p.separation <= 0.0)) {
                    hit_hi = Some(t);
                    break;
                }
                lo = t;
            }
            let Some(mut hi) = hit_hi else { return };
            for _ in 0..10 {
                let mid = (lo + hi) * 0.5;
                manifolds.clear();
                collide_shapes_2d(
                    shape, start + disp * mid, c, s,
                    sb, self.bodies.pos(i), self.bodies.cos[i], self.bodies.sin[i],
                    0.0, &mut manifolds,
                );
                let hit = manifolds.iter()
                    .any(|m| m.points[..m.count].iter().any(|p| p.separation <= 0.0));
                if hit { hi = mid; } else { lo = mid; }
            }
            manifolds.clear();
            collide_shapes_2d(
                shape, start + disp * hi, c, s,
                sb, self.bodies.pos(i), self.bodies.cos[i], self.bodies.sin[i],
                0.005, &mut manifolds,
            );
            if let Some(m) = manifolds.first() {
                if hi < best_t || (hi == best_t && best.map(|h| bi < h.body.index).unwrap_or(true)) {
                    best_t = hi;
                    best = Some(CastHit2D {
                        body: BodyId2D { index: bi, gen: self.bodies.gen[i] },
                        t: hi, point: m.points[0].point_b, normal: -m.normal,
                    });
                }
            }
        });
        best
    }

    pub fn overlap_aabb(&self, bb: &Aabb2, f: &QueryFilter2D, out: &mut Vec<BodyId2D>) {
        out.clear();
        self.tree.query_aabb(bb, &mut |bi| {
            if self.passes_filter(bi as usize, f) {
                out.push(BodyId2D { index: bi, gen: self.bodies.gen[bi as usize] });
            }
        });
        out.sort_unstable_by_key(|b| b.index);
    }

    pub fn overlap_shape(
        &self, shape: &Shape2D, pos: Vec2, angle: f32, f: &QueryFilter2D, out: &mut Vec<BodyId2D>,
    ) {
        out.clear();
        if !shape.is_convex() || !pos.is_finite() { return; }
        let (s, c) = sin_cos(angle);
        let bb = shape.world_bounds(pos, c, s);
        let mut ms = Vec::new();
        self.tree.query_aabb(&bb, &mut |bi| {
            let i = bi as usize;
            if !self.passes_filter(i, f) { return; }
            let Some(sb) = self.shape(self.bodies.shape[i]) else { return };
            ms.clear();
            collide_shapes_2d(
                shape, pos, c, s,
                sb, self.bodies.pos(i), self.bodies.cos[i], self.bodies.sin[i],
                0.0, &mut ms,
            );
            if ms.iter().any(|m| m.points[..m.count].iter().any(|p| p.separation <= 0.0)) {
                out.push(BodyId2D { index: bi, gen: self.bodies.gen[i] });
            }
        });
        out.sort_unstable_by_key(|b| b.index);
    }

    pub fn closest_point(&self, p: Vec2, max_d: f32, f: &QueryFilter2D) -> Option<ClosestPointHit2D> {
        if !p.is_finite() || !max_d.is_finite() || max_d < 0.0 { return None; }
        let bb = Aabb2 { min: p - Vec2::splat(max_d), max: p + Vec2::splat(max_d) };
        let mut best_d = max_d;
        let mut best: Option<ClosestPointHit2D> = None;
        let mut ms = Vec::new();
        let probe = Shape2D::Circle { radius: 0.001 };
        self.tree.query_aabb(&bb, &mut |bi| {
            let i = bi as usize;
            if !self.passes_filter(i, f) { return; }
            let Some(sb) = self.shape(self.bodies.shape[i]) else { return };
            ms.clear();
            collide_shapes_2d(
                &probe, p, 1.0, 0.0,
                sb, self.bodies.pos(i), self.bodies.cos[i], self.bodies.sin[i],
                best_d, &mut ms,
            );
            for m in &ms {
                for cp in &m.points[..m.count] {
                    if cp.separation < best_d {
                        best_d = cp.separation.max(0.0);
                        best = Some(ClosestPointHit2D {
                            body: BodyId2D { index: bi, gen: self.bodies.gen[i] },
                            point: cp.point_b, normal: -m.normal, distance: cp.separation,
                        });
                    }
                }
            }
        });
        best
    }

    pub fn raycast_batch(
        &self, pool: &Pool, rays: &[(Vec2, Vec2, f32)], f: &QueryFilter2D,
        out: &mut Vec<Option<CastHit2D>>,
    ) {
        out.resize(rays.len(), None);
        pool.slices(out, 64, |start, chunk| {
            for (k, dst) in chunk.iter_mut().enumerate() {
                let (o, d, m) = rays[start + k];
                *dst = self.raycast(o, d, m, f);
            }
        });
    }
}

pub fn raycast_shape_2d(
    sh: &Shape2D, pos: Vec2, c: f32, s: f32, origin: Vec2, dir: Vec2, max_t: f32,
) -> Option<(f32, Vec2)> {
    let lo = inv_rot2(origin - pos, c, s);
    let ld = inv_rot2(dir, c, s);
    let hit = match *sh {
        Shape2D::Circle { radius } => ray_circle(lo, ld, radius, max_t),
        Shape2D::Capsule { half_height, radius } => {
            let mut bt = max_t; let mut bn = Vec2::Y; let mut ok = false;
            for cy in [-half_height, half_height] {
                if let Some((t, n)) = ray_circle(lo - Vec2::new(0.0, cy), ld, radius, bt) {
                    bt = t; bn = n; ok = true;
                }
            }
            if ld.x.abs() > 1e-8 {
                for sx in [-radius, radius] {
                    let t = (sx - lo.x) / ld.x;
                    if t >= 0.0 && t <= bt {
                        let y = lo.y + ld.y * t;
                        if y >= -half_height && y <= half_height {
                            bt = t; bn = Vec2::new(if sx > 0.0 { 1.0 } else { -1.0 }, 0.0); ok = true;
                        }
                    }
                }
            }
            ok.then_some((bt, bn))
        }
        Shape2D::Polygon(ref p) => {
            let (mut t0, mut t1, mut hn) = (0.0f32, max_t, Vec2::Y);
            for i in 0..p.normals.len() {
                let n = p.normals[i];
                let num = n.dot(p.vertices[i] - lo);
                let den = n.dot(ld);
                if den.abs() < 1e-10 { if num < 0.0 { return None; } }
                else {
                    let t = num / den;
                    if den < 0.0 { if t > t0 { t0 = t; hn = n; } }
                    else if t < t1 { t1 = t; }
                    if t0 > t1 { return None; }
                }
            }
            Some((t0, hn))
        }
        Shape2D::Segment { a, b } | Shape2D::OneWayPlatform { a, b, .. } => ray_seg(lo, ld, a, b, max_t),
        Shape2D::Chain { ref segments, .. } => {
            let mut bt = max_t; let mut bn = Vec2::Y; let mut ok = false;
            for sg in segments {
                if let Some((t, n)) = ray_seg(lo, ld, sg.p1, sg.p2, bt) { bt = t; bn = n; ok = true; }
            }
            ok.then_some((bt, bn))
        }
        Shape2D::Compound(ref ch) => {
            let mut bt = max_t; let mut bn = Vec2::Y; let mut ok = false;
            for child in ch {
                let (cs, cc) = sin_cos(child.angle);
                if let Some((t, n)) = raycast_shape_2d(&child.shape, child.offset, cc, cs, lo, ld, bt) {
                    bt = t; bn = n; ok = true;
                }
            }
            ok.then_some((bt, bn))
        }
    };
    let _ = closest_pt_seg;
    hit.map(|(t, n)| (t, rot2(n, c, s).normalize_or(Vec2::Y)))
}

fn ray_circle(o: Vec2, d: Vec2, r: f32, max_t: f32) -> Option<(f32, Vec2)> {
    let a = d.length_squared(); let b = o.dot(d); let c = o.length_squared() - r * r;
    if c <= 0.0 { return Some((0.0, o.normalize_or(-d.normalize_or(Vec2::Y)))); }
    let disc = b * b - a * c;
    if disc < 0.0 { return None; }
    let t = (-b - disc.sqrt()) / a;
    (t >= 0.0 && t <= max_t).then(|| (t, (o + d * t).normalize_or(Vec2::Y)))
}

fn ray_seg(o: Vec2, d: Vec2, a: Vec2, b: Vec2, max_t: f32) -> Option<(f32, Vec2)> {
    let e = b - a;
    let denom = d.cross(e);
    if denom.abs() < 1e-10 { return None; }
    let ao = a - o;
    let t = ao.cross(e) / denom;
    let u = ao.cross(d) / denom;
    if t >= 0.0 && t <= max_t && u >= 0.0 && u <= 1.0 {
        let mut n = e.perp().normalize_or(Vec2::Y);
        if n.dot(d) > 0.0 { n = -n; }
        Some((t, n))
    } else { None }
}
