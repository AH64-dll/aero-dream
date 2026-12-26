//! GJK closest-point/overlap query, EPA penetration solver, and linear GJK shape cast.

use crate::shape::Shape;
use aero_math::{Quat, Vec3};

/// One Minkowski-difference support vertex tracking witness points on A and B.
#[derive(Clone, Copy, Debug)]
struct Support {
    p: Vec3,
    a: Vec3,
    b: Vec3,
}

/// Closest-point or penetration result between two convex shapes.
#[derive(Clone, Copy, Debug)]
pub struct GjkResult {
    pub overlapping: bool,
    /// Unit normal pointing from shape A toward shape B.
    pub normal: Vec3,
    /// Positive for separation, negative for penetration (from EPA when overlapping).
    pub distance: f32,
    pub point_a: Vec3,
    pub point_b: Vec3,
}

/// World-space support point of the Minkowski difference `A - B`.
#[inline]
fn support_diff(
    sa: &Shape, pa: Vec3, ra: Quat,
    sb: &Shape, pb: Vec3, rb: Quat,
    dir: Vec3,
) -> Support {
    let a = sa.support_world(pa, ra, dir);
    let b = sb.support_world(pb, rb, -dir);
    Support { p: a - b, a, b }
}

/// A box so much larger than the other shape that its far corners would cost precision.
const LARGE: f32 = 8.0;

/// Runs GJK between two convex shapes and calls EPA if they overlap.
pub fn gjk_epa(
    sa: &Shape, pa: Vec3, ra: Quat,
    sb: &Shape, pb: Vec3, rb: Quat,
) -> GjkResult {
    // Of a floor of kilometres only the near part matters. With all of it, rounding invents contacts below it.
    let part = |small: &Shape, ps: Vec3, rs: Quat, large: &Shape, pl: Vec3, rl: Quat| match *large {
        Shape::Box { half } if half.x.max(half.y).max(half.z) > LARGE => {
            nearby(small, ps, rs, Vec3::ZERO, half, pl, rl).filter(|p| p.0 != half).map(|p| (Shape::Box { half: p.0 }, p.1))
        }
        _ => None,
    };
    if let Some((near, at)) = part(sa, pa, ra, sb, pb, rb) {
        return gjk_epa_near(sa, pa, ra, &near, at, rb);
    }
    if let Some((near, at)) = part(sb, pb, rb, sa, pa, ra) {
        return gjk_epa_near(&near, at, ra, sb, pb, rb);
    }
    gjk_epa_near(sa, pa, ra, sb, pb, rb)
}

fn gjk_epa_near(
    sa: &Shape, pa: Vec3, ra: Quat,
    sb: &Shape, pb: Vec3, rb: Quat,
) -> GjkResult {
    let mut dir = pb - pa;
    if dir.length_squared() < 1e-12 {
        dir = Vec3::X;
    }
    let mut simp = [support_diff(sa, pa, ra, sb, pb, rb, dir); 4];
    let mut count = 1usize;
    dir = -simp[0].p;
    if dir.length_squared() < 1e-12 {
        return epa(sa, pa, ra, sb, pb, rb, &simp, count);
    }

    for _ in 0..32 {
        let len2 = dir.length_squared();
        if len2 < 1e-12 {
            return epa(sa, pa, ra, sb, pb, rb, &simp, count);
        }
        let s = support_diff(sa, pa, ra, sb, pb, rb, dir);
        if s.p.dot(dir) <= 0.0 {
            // Origin is definitely outside; run closest-point GJK to obtain witness points.
            return gjk_distance(sa, pa, ra, sb, pb, rb);
        }
        simp[count] = s;
        count += 1;
        if do_simplex(&mut simp, &mut count, &mut dir) {
            return epa(sa, pa, ra, sb, pb, rb, &simp, count);
        }
    }
    gjk_distance(sa, pa, ra, sb, pb, rb)
}

/// Finds closest points and separation distance between two disjoint convex shapes.
pub fn gjk_distance(
    sa: &Shape, pa: Vec3, ra: Quat,
    sb: &Shape, pb: Vec3, rb: Quat,
) -> GjkResult {
    let mut init = pb - pa;
    if init.length_squared() < 1e-12 {
        init = Vec3::X;
    }
    let mut simp = [support_diff(sa, pa, ra, sb, pb, rb, init); 4];
    let mut count = 1usize;
    let mut best_p = simp[0].p;
    let mut best_d2 = best_p.length_squared();
    let mut bary = [1.0f32, 0.0, 0.0, 0.0];

    for _ in 0..32 {
        if best_d2 < 1e-12 {
            return epa(sa, pa, ra, sb, pb, rb, &simp, count);
        }
        let dir = -best_p;
        let s = support_diff(sa, pa, ra, sb, pb, rb, dir);
        let dup = (0..count).any(|i| (simp[i].p - s.p).length_squared() < 1e-10);
        if dup || (best_p.dot(dir) - s.p.dot(dir)).abs() < 1e-5 * best_d2 + 1e-9 {
            break;
        }
        if count < 4 {
            simp[count] = s;
            count += 1;
        } else {
            break;
        }
        let (nb, new_count, new_simp) = closest_on_simplex(&simp, count);
        simp = new_simp;
        count = new_count;
        bary = nb;
        best_p = Vec3::ZERO;
        for i in 0..count {
            best_p += simp[i].p * bary[i];
        }
        best_d2 = best_p.length_squared();
        if count == 4 || best_d2 < 1e-10 {
            return epa(sa, pa, ra, sb, pb, rb, &simp, count);
        }
    }

    let mut point_a = Vec3::ZERO;
    let mut point_b = Vec3::ZERO;
    for i in 0..count {
        point_a += simp[i].a * bary[i];
        point_b += simp[i].b * bary[i];
    }
    let dist = best_d2.sqrt();
    let normal = if dist > 1e-8 { -best_p / dist } else { (pb - pa).normalize_or(Vec3::Y) };
    GjkResult { overlapping: false, normal, distance: dist, point_a, point_b }
}

/// Linear sweep of shape A moving by `disp` against stationary shape B using GJK raycast.
/// Returns `(toi, world_point, world_normal)` pointing from B toward A (or A toward B normalized).
pub fn gjk_cast(
    sa: &Shape, pa: Vec3, ra: Quat, disp: Vec3,
    sb: &Shape, pb: Vec3, rb: Quat,
    max_t: f32,
) -> Option<(f32, Vec3, Vec3)> {
    // Conservative advancement with GJK closest points; exact for all convex pairs.
    // Far corners of a large box only cost precision, so it becomes the part of it that is near.
    let near;
    let (sb, pb) = match *sb {
        Shape::Box { half } => match nearby(sa, pa, ra, disp, half, pb, rb) {
            Some((half, at)) => {
                near = Shape::Box { half };
                (&near, at)
            }
            None => return None,
        },
        _ => (sb, pb),
    };
    // Round shapes are a point or a line with a distance around it. Their inside is far from touching, which
    // gives a clear direction where the surfaces themselves almost meet.
    let (core_a, round_a) = core(sa);
    let (core_b, round_b) = core(sb);
    let round = round_a + round_b;
    let mut t = 0.0f32;
    let r_len = disp.length();
    if r_len < 1e-8 || !r_len.is_finite() {
        let g = gjk_epa(sa, pa, ra, sb, pb, rb);
        if g.overlapping {
            return Some((0.0, g.point_b, -g.normal));
        }
        return None;
    }
    let tol = 1e-4;
    for _ in 0..48 {
        let cur_pa = pa + disp * t;
        let mut g = gjk_distance(core_a.as_ref().unwrap_or(sa), cur_pa, ra, core_b.as_ref().unwrap_or(sb), pb, rb);
        let is_deep = g.overlapping;
        if is_deep && round > 0.0 {
            g = gjk_epa(sa, cur_pa, ra, sb, pb, rb);
        }
        if is_deep || g.distance - round <= tol {
            let n = if g.normal.length_squared() > 0.5 { -g.normal } else { (-disp).normalize_or(Vec3::Y) };
            let point = if is_deep { g.point_b } else { g.point_b + n * round_b };
            return Some((t, point, n));
        }
        let closing = disp.dot(g.normal);
        if closing <= 1e-6 {
            return None;
        }
        let dt = (g.distance - round) / closing;
        t += dt;
        if t > max_t {
            return None;
        }
    }
    None
}

/// The line or point inside a round shape, and the radius around it.
fn core(shape: &Shape) -> (Option<Shape>, f32) {
    match *shape {
        Shape::Sphere { radius } => (Some(Shape::Sphere { radius: 0.0 }), radius),
        Shape::Capsule { half_height, radius } => (Some(Shape::Capsule { half_height, radius: 0.0 }), radius),
        _ => (None, 0.0),
    }
}

/// The part of a box that something moving past can touch, with so much around it that its new sides can't matter.
fn nearby(sa: &Shape, pa: Vec3, ra: Quat, disp: Vec3, half: Vec3, pb: Vec3, rb: Quat) -> Option<(Vec3, Vec3)> {
    let back = rb.conjugate();
    let (from, turn, way) = (back * (pa - pb), (back * ra).normalize(), back * disp);
    let swept = sa.world_bounds(from, turn).join(sa.world_bounds(from + way, turn));
    let margin = (swept.max - swept.min).length() * 2.0 + 0.5;
    let low = (swept.min - Vec3::splat(margin)).max(-half);
    let high = (swept.max + Vec3::splat(margin)).min(half);
    if low.x > high.x || low.y > high.y || low.z > high.z {
        return None;
    }
    Some(((high - low) * 0.5, pb + rb * ((low + high) * 0.5)))
}

fn do_simplex(s: &mut [Support; 4], count: &mut usize, dir: &mut Vec3) -> bool {
    match *count {
        2 => {
            let ab = s[0].p - s[1].p;
            let ao = -s[1].p;
            if ab.dot(ao) > 0.0 {
                *dir = ab.cross(ao).cross(ab);
            } else {
                s[0] = s[1];
                *count = 1;
                *dir = ao;
            }
            false
        }
        3 => {
            let (a, b, c) = (s[2], s[1], s[0]);
            let ab = b.p - a.p;
            let ac = c.p - a.p;
            let ao = -a.p;
            let abc = ab.cross(ac);
            if abc.cross(ac).dot(ao) > 0.0 {
                if ac.dot(ao) > 0.0 {
                    s[0] = c; s[1] = a; *count = 2; *dir = ac.cross(ao).cross(ac);
                } else {
                    s[0] = b; s[1] = a; *count = 2; return do_simplex(s, count, dir);
                }
            } else if ab.cross(abc).dot(ao) > 0.0 {
                s[0] = b; s[1] = a; *count = 2; return do_simplex(s, count, dir);
            } else if abc.dot(ao) > 0.0 {
                *dir = abc;
            } else {
                s[0] = b; s[1] = c; s[2] = a; *dir = -abc;
            }
            false
        }
        4 => {
            let (a, b, c, d) = (s[3], s[2], s[1], s[0]);
            let ao = -a.p;
            let ab = b.p - a.p;
            let ac = c.p - a.p;
            let ad = d.p - a.p;
            let abc = ab.cross(ac);
            let acd = ac.cross(ad);
            let adb = ad.cross(ab);
            if abc.dot(ao) > 0.0 {
                s[0] = c; s[1] = b; s[2] = a; *count = 3; return do_simplex(s, count, dir);
            }
            if acd.dot(ao) > 0.0 {
                s[0] = d; s[1] = c; s[2] = a; *count = 3; return do_simplex(s, count, dir);
            }
            if adb.dot(ao) > 0.0 {
                s[0] = b; s[1] = d; s[2] = a; *count = 3; return do_simplex(s, count, dir);
            }
            true
        }
        _ => false,
    }
}

fn closest_on_simplex(simp: &[Support; 4], count: usize) -> ([f32; 4], usize, [Support; 4]) {
    if count == 4 && is_inside(simp) {
        return ([0.25; 4], 4, *simp);
    }
    let mut best_d2 = f32::MAX;
    let mut best_b = [1.0, 0.0, 0.0, 0.0];
    let mut best_n = 1usize;
    let mut best_s = *simp;

    // Evaluate all non-empty subsets of size 1..=count.
    let total = 1usize << count;
    for mask in 1..total {
        let mut idx = [0usize; 4];
        let mut k = 0usize;
        for i in 0..count {
            if (mask & (1 << i)) != 0 {
                idx[k] = i;
                k += 1;
            }
        }
        let mut b = [0.0f32; 4];
        let valid = match k {
            1 => { b[0] = 1.0; true }
            2 => {
                let (a, c) = (simp[idx[0]].p, simp[idx[1]].p);
                let ab = c - a;
                let len2 = ab.length_squared();
                let t = if len2 > 1e-14 { (-a.dot(ab) / len2).clamp(0.0, 1.0) } else { 0.0 };
                b[0] = 1.0 - t;
                b[1] = t;
                true
            }
            3 => {
                if let Some(uv) = tri_bary_origin(simp[idx[0]].p, simp[idx[1]].p, simp[idx[2]].p) {
                    b[0] = uv.0; b[1] = uv.1; b[2] = uv.2; true
                } else {
                    false
                }
            }
            _ => false,
        };
        if !valid {
            continue;
        }
        let mut p = Vec3::ZERO;
        for i in 0..k {
            p += simp[idx[i]].p * b[i];
        }
        let d2 = p.length_squared();
        if d2 < best_d2 {
            best_d2 = d2;
            best_b = b;
            best_n = k;
            for i in 0..k {
                best_s[i] = simp[idx[i]];
            }
        }
    }
    (best_b, best_n, best_s)
}

/// Whether the origin is within a tetrahedron that isn't flat.
fn is_inside(simp: &[Support; 4]) -> bool {
    let faces = [(0, 1, 2, 3), (0, 1, 3, 2), (0, 2, 3, 1), (1, 2, 3, 0)];
    faces.iter().all(|&(a, b, c, other)| {
        let (a, b, c, other) = (simp[a].p, simp[b].p, simp[c].p, simp[other].p);
        let normal = (b - a).cross(c - a);
        let (here, there) = (normal.dot(-a), normal.dot(other - a));
        there.abs() > 1e-9 && here * there >= 0.0
    })
}

fn tri_bary_origin(a: Vec3, b: Vec3, c: Vec3) -> Option<(f32, f32, f32)> {
    let ab = b - a;
    let ac = c - a;
    let n = ab.cross(ac);
    let area2 = n.length_squared();
    if area2 < 1e-14 {
        return None;
    }
    let q = n * (-a.dot(n) / area2);
    let u = (b - q).cross(c - q).dot(n) / area2;
    let v = (c - q).cross(a - q).dot(n) / area2;
    let w = 1.0 - u - v;
    if u >= -1e-5 && v >= -1e-5 && w >= -1e-5 {
        Some((u.max(0.0), v.max(0.0), w.max(0.0)))
    } else {
        None
    }
}

#[derive(Clone, Copy)]
struct EpaFace {
    v: [usize; 3],
    n: Vec3,
    d: f32,
}

fn epa(
    sa: &Shape, pa: Vec3, ra: Quat,
    sb: &Shape, pb: Vec3, rb: Quat,
    initial: &[Support; 4], init_count: usize,
) -> GjkResult {
    let mut verts: Vec<Support> = Vec::with_capacity(64);
    for i in 0..init_count {
        verts.push(initial[i]);
    }
    // Expand degenerate simplices into a valid tetrahedron around origin.
    let axes = [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z];
    let mut ai = 0usize;
    while verts.len() < 4 && ai < axes.len() {
        let s = support_diff(sa, pa, ra, sb, pb, rb, axes[ai]);
        ai += 1;
        if !verts.iter().any(|v| (v.p - s.p).length_squared() < 1e-8) {
            verts.push(s);
        }
    }
    if verts.len() < 4 {
        let n = (pb - pa).normalize_or(Vec3::Y);
        return GjkResult { overlapping: true, normal: n, distance: -0.001, point_a: pa, point_b: pb };
    }
    let interior = (verts[0].p + verts[1].p + verts[2].p + verts[3].p) * 0.25;
    let mut faces = Vec::with_capacity(64);
    for &(i0, i1, i2) in &[(0, 1, 2), (0, 2, 3), (0, 3, 1), (1, 3, 2)] {
        if let Some(f) = make_epa_face(&verts, i0, i1, i2, interior) {
            faces.push(f);
        }
    }
    if faces.is_empty() {
        let n = (pb - pa).normalize_or(Vec3::Y);
        return GjkResult { overlapping: true, normal: n, distance: -0.001, point_a: pa, point_b: pb };
    }

    let mut best_face = 0usize;
    for _ in 0..40 {
        let mut best_d = f32::MAX;
        best_face = 0;
        for (i, f) in faces.iter().enumerate() {
            if f.d < best_d {
                best_d = f.d;
                best_face = i;
            }
        }
        let bf = faces[best_face];
        let s = support_diff(sa, pa, ra, sb, pb, rb, bf.n);
        let s_dist = s.p.dot(bf.n);
        if (s_dist - bf.d) < 1e-4 || verts.len() >= 96 {
            break;
        }
        let ni = verts.len();
        verts.push(s);

        let mut edges: Vec<(usize, usize)> = Vec::new();
        let mut kept: Vec<EpaFace> = Vec::with_capacity(faces.len() + 8);
        for f in &faces {
            if f.n.dot(s.p - verts[f.v[0]].p) > 0.0 {
                for &(a, b) in &[(f.v[0], f.v[1]), (f.v[1], f.v[2]), (f.v[2], f.v[0])] {
                    if let Some(pos) = edges.iter().position(|&e| e == (b, a) || e == (a, b)) {
                        edges.swap_remove(pos);
                    } else {
                        edges.push((a, b));
                    }
                }
            } else {
                kept.push(*f);
            }
        }
        for (a, b) in edges {
            if let Some(f) = make_epa_face(&verts, a, b, ni, interior) {
                kept.push(f);
            }
        }
        // A closed hull of V points has 2V - 4 faces. With more, rounding has torn it, and they would only multiply.
        if kept.is_empty() || kept.len() > verts.len() * 2 {
            break;
        }
        faces = kept;
    }

    let bf = faces[best_face.min(faces.len() - 1)];
    let (a, b, c) = (verts[bf.v[0]], verts[bf.v[1]], verts[bf.v[2]]);
    let (u, v, w) = tri_bary_origin(a.p, b.p, c.p).unwrap_or((1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0));
    GjkResult {
        overlapping: true,
        normal: bf.n,
        distance: -bf.d.max(0.0),
        point_a: a.a * u + b.a * v + c.a * w,
        point_b: a.b * u + b.b * v + c.b * w,
    }
}

fn make_epa_face(verts: &[Support], i0: usize, i1: usize, i2: usize, interior: Vec3) -> Option<EpaFace> {
    let p0 = verts[i0].p;
    let raw = (verts[i1].p - p0).cross(verts[i2].p - p0);
    let len = raw.length();
    if len < 1e-10 {
        return None;
    }
    let mut n = raw / len;
    let mut v = [i0, i1, i2];
    if n.dot(p0 - interior) < 0.0 {
        n = -n;
        v.swap(1, 2);
    }
    let d = n.dot(p0);
    if d < -1e-4 {
        return None;
    }
    Some(EpaFace { v, n, d: d.max(0.0) })
}
