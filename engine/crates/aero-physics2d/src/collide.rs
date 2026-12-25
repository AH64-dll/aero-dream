//! 2D narrowphase manifolds (up to 2 points) with ghost-vertex chain smoothing and one-way platforms.

use crate::shape::{ChainSegment2D, Polygon2D, Shape2D};
use crate::types::{inv_rot2, rot2};
use aero_math::Vec2;

#[derive(Clone, Copy, Debug)]
pub struct ContactPoint2D {
    pub point_a: Vec2,
    pub point_b: Vec2,
    pub separation: f32,
    pub id: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct Manifold2D {
    /// World normal pointing from shape A toward shape B.
    pub normal: Vec2,
    pub count: usize,
    pub points: [ContactPoint2D; 2],
}

impl Manifold2D {
    pub fn empty() -> Self {
        let z = ContactPoint2D { point_a: Vec2::ZERO, point_b: Vec2::ZERO, separation: 0.0, id: 0 };
        Self { normal: Vec2::Y, count: 0, points: [z; 2] }
    }
    pub fn push(&mut self, p: ContactPoint2D) {
        if self.count < 2 { self.points[self.count] = p; self.count += 1; }
    }
}

pub fn collide_shapes_2d(
    sa: &Shape2D, pa: Vec2, ca: f32, sa_sin: f32,
    sb: &Shape2D, pb: Vec2, cb: f32, sb_sin: f32,
    spec: f32, out: &mut Vec<Manifold2D>,
) {
    collide_inner(sa, pa, ca, sa_sin, 0, sb, pb, cb, sb_sin, 0, spec, out);
}

#[allow(clippy::too_many_arguments)]
fn collide_inner(
    sa: &Shape2D, pa: Vec2, ca: f32, ssa: f32, ida: u32,
    sb: &Shape2D, pb: Vec2, cb: f32, ssb: f32, idb: u32,
    spec: f32, out: &mut Vec<Manifold2D>,
) {
    if let Shape2D::Compound(ref ch) = *sa {
        for (i, c) in ch.iter().enumerate() {
            let (sc, ss) = aero_math::sin_cos(c.angle);
            let wc = ca * sc - ssa * ss;
            let ws = ssa * sc + ca * ss;
            collide_inner(&c.shape, pa + rot2(c.offset, ca, ssa), wc, ws, (ida << 5) ^ (i as u32 + 1),
                sb, pb, cb, ssb, idb, spec, out);
        }
        return;
    }
    if let Shape2D::Compound(ref ch) = *sb {
        for (i, c) in ch.iter().enumerate() {
            let (sc, ss) = aero_math::sin_cos(c.angle);
            let wc = cb * sc - ssb * ss;
            let ws = ssb * sc + cb * ss;
            collide_inner(sa, pa, ca, ssa, ida, &c.shape, pb + rot2(c.offset, cb, ssb), wc, ws,
                (idb << 5) ^ (i as u32 + 1), spec, out);
        }
        return;
    }
    match (sa, sb) {
        (Shape2D::Circle { radius: r1 }, Shape2D::Circle { radius: r2 }) => {
            if let Some(m) = circle_circle(pa, *r1, pb, *r2, spec) { out.push(tag(m, ida, idb)); }
        }
        (Shape2D::Circle { radius }, Shape2D::Capsule { half_height, radius: cr }) => {
            if let Some(m) = circle_capsule(pa, *radius, pb, cb, ssb, *half_height, *cr, spec) {
                out.push(tag(m, ida, idb));
            }
        }
        (Shape2D::Capsule { half_height, radius: cr }, Shape2D::Circle { radius }) => {
            if let Some(mut m) = circle_capsule(pb, *radius, pa, ca, ssa, *half_height, *cr, spec) {
                flip(&mut m); out.push(tag(m, ida, idb));
            }
        }
        (Shape2D::Capsule { half_height: h1, radius: r1 }, Shape2D::Capsule { half_height: h2, radius: r2 }) => {
            let u1 = rot2(Vec2::Y, ca, ssa) * *h1;
            let u2 = rot2(Vec2::Y, cb, ssb) * *h2;
            let (q1, q2) = closest_seg_seg(pa - u1, pa + u1, pb - u2, pb + u2);
            if let Some(m) = circle_circle(q1, *r1, q2, *r2, spec) { out.push(tag(m, ida, idb)); }
        }
        (Shape2D::Circle { radius }, Shape2D::Polygon(poly)) => {
            if let Some(m) = circle_polygon(pa, *radius, pb, cb, ssb, poly, spec) { out.push(tag(m, ida, idb)); }
        }
        (Shape2D::Polygon(poly), Shape2D::Circle { radius }) => {
            if let Some(mut m) = circle_polygon(pb, *radius, pa, ca, ssa, poly, spec) {
                flip(&mut m); out.push(tag(m, ida, idb));
            }
        }
        (Shape2D::Capsule { half_height, radius }, Shape2D::Polygon(poly)) => {
            if let Some(m) = capsule_polygon(pa, ca, ssa, *half_height, *radius, pb, cb, ssb, poly, spec) {
                out.push(tag(m, ida, idb));
            }
        }
        (Shape2D::Polygon(poly), Shape2D::Capsule { half_height, radius }) => {
            if let Some(mut m) = capsule_polygon(pb, cb, ssb, *half_height, *radius, pa, ca, ssa, poly, spec) {
                flip(&mut m); out.push(tag(m, ida, idb));
            }
        }
        (Shape2D::Polygon(pa_poly), Shape2D::Polygon(pb_poly)) => {
            if let Some(m) = poly_poly(pa, ca, ssa, pa_poly, pb, cb, ssb, pb_poly, spec) {
                out.push(tag(m, ida, idb));
            }
        }
        (_, Shape2D::Segment { a, b }) if sa.is_convex() => {
            let wa = pb + rot2(*a, cb, ssb);
            let wb = pb + rot2(*b, cb, ssb);
            if let Some(m) = convex_segment(sa, pa, ca, ssa, wa, wb, None, false, spec, 300) {
                out.push(tag(m, ida, idb));
            }
        }
        (Shape2D::Segment { .. }, _) if sb.is_convex() => {
            let before = out.len();
            collide_inner(sb, pb, cb, ssb, idb, sa, pa, ca, ssa, ida, spec, out);
            for m in &mut out[before..] { flip(m); }
        }
        (_, Shape2D::Chain { ref segments, one_sided }) if sa.is_convex() => {
            for (si, seg) in segments.iter().enumerate() {
                let w = ChainSegment2D {
                    ghost_prev: pb + rot2(seg.ghost_prev, cb, ssb),
                    p1: pb + rot2(seg.p1, cb, ssb),
                    p2: pb + rot2(seg.p2, cb, ssb),
                    ghost_next: pb + rot2(seg.ghost_next, cb, ssb),
                };
                if let Some(m) = convex_segment(sa, pa, ca, ssa, w.p1, w.p2, Some(&w), *one_sided, spec, si as u32 * 8) {
                    out.push(tag(m, ida, idb));
                }
            }
        }
        (Shape2D::Chain { .. }, _) if sb.is_convex() => {
            let before = out.len();
            collide_inner(sb, pb, cb, ssb, idb, sa, pa, ca, ssa, ida, spec, out);
            for m in &mut out[before..] { flip(m); }
        }
        (_, Shape2D::OneWayPlatform { a, b, normal }) if sa.is_convex() => {
            let wa = pb + rot2(*a, cb, ssb);
            let wb = pb + rot2(*b, cb, ssb);
            let wn = rot2(*normal, cb, ssb);
            if let Some(m) = convex_one_way(sa, pa, ca, ssa, wa, wb, wn, spec) {
                out.push(tag(m, ida, idb));
            }
        }
        (Shape2D::OneWayPlatform { .. }, _) if sb.is_convex() => {
            let before = out.len();
            collide_inner(sb, pb, cb, ssb, idb, sa, pa, ca, ssa, ida, spec, out);
            for m in &mut out[before..] { flip(m); }
        }
        _ => {}
    }
}

fn flip(m: &mut Manifold2D) {
    m.normal = -m.normal;
    for p in &mut m.points[..m.count] { std::mem::swap(&mut p.point_a, &mut p.point_b); }
}

fn tag(mut m: Manifold2D, a: u32, b: u32) -> Manifold2D {
    let t = a.wrapping_mul(73856093) ^ b.wrapping_mul(19349663);
    for p in &mut m.points[..m.count] { p.id ^= t; }
    m
}

fn circle_circle(pa: Vec2, r1: f32, pb: Vec2, r2: f32, spec: f32) -> Option<Manifold2D> {
    let d = pb - pa;
    let d2 = d.length_squared();
    let max_d = r1 + r2 + spec;
    if d2 > max_d * max_d { return None; }
    let dist = d2.sqrt();
    let n = if dist > 1e-8 { d / dist } else { Vec2::Y };
    let mut m = Manifold2D::empty();
    m.normal = n;
    m.push(ContactPoint2D { point_a: pa + n * r1, point_b: pb - n * r2, separation: dist - (r1 + r2), id: 1 });
    Some(m)
}

fn circle_capsule(pc: Vec2, rc: f32, pp: Vec2, c: f32, s: f32, hh: f32, rp: f32, spec: f32) -> Option<Manifold2D> {
    let u = rot2(Vec2::Y, c, s) * hh;
    let q = closest_pt_seg(pc, pp - u, pp + u);
    circle_circle(pc, rc, q, rp, spec)
}

fn circle_polygon(pc: Vec2, r: f32, pp: Vec2, c: f32, s: f32, poly: &Polygon2D, spec: f32) -> Option<Manifold2D> {
    let lp = inv_rot2(pc - pp, c, s);
    let n = poly.vertices.len();
    let mut best_sep = f32::MIN;
    let mut best_e = 0usize;
    for i in 0..n {
        let sep = poly.normals[i].dot(lp - poly.vertices[i]);
        if sep > r + spec { return None; }
        if sep > best_sep { best_sep = sep; best_e = i; }
    }
    let v1 = poly.vertices[best_e];
    let v2 = poly.vertices[(best_e + 1) % n];
    if best_sep < 1e-5 {
        let wn = -rot2(poly.normals[best_e], c, s);
        let mut m = Manifold2D::empty();
        m.normal = wn;
        let pb = pp + rot2(lp - poly.normals[best_e] * best_sep, c, s);
        m.push(ContactPoint2D { point_a: pc + wn * r, point_b: pb, separation: best_sep - r, id: 20 + best_e as u32 });
        return Some(m);
    }
    let q = closest_pt_seg(lp, v1, v2);
    let diff = q - lp;
    let d2 = diff.length_squared();
    let max_d = r + spec;
    if d2 > max_d * max_d { return None; }
    let dist = d2.sqrt();
    let ln = if dist > 1e-8 { diff / dist } else { -poly.normals[best_e] };
    let wn = rot2(ln, c, s);
    let mut m = Manifold2D::empty();
    m.normal = wn;
    m.push(ContactPoint2D { point_a: pc + wn * r, point_b: pp + rot2(q, c, s), separation: dist - r, id: 40 + best_e as u32 });
    Some(m)
}

#[allow(clippy::too_many_arguments)]
fn capsule_polygon(
    pa: Vec2, ca: f32, ssa: f32, hh: f32, r: f32,
    pb: Vec2, cb: f32, ssb: f32, poly: &Polygon2D, spec: f32,
) -> Option<Manifold2D> {
    let u = rot2(Vec2::Y, ca, ssa) * hh;
    let p1 = pa - u;
    let p2 = pa + u;
    let m1 = circle_polygon(p1, r, pb, cb, ssb, poly, spec);
    let m2 = circle_polygon(p2, r, pb, cb, ssb, poly, spec);
    match (m1, m2) {
        (None, None) => None,
        (Some(m), None) | (None, Some(m)) => Some(m),
        (Some(a), Some(b)) => {
            if (a.normal.dot(b.normal)) > 0.9 {
                let mut out = Manifold2D::empty();
                out.normal = if a.points[0].separation <= b.points[0].separation { a.normal } else { b.normal };
                out.push(a.points[0]);
                out.push(ContactPoint2D { id: b.points[0].id ^ 0x55, ..b.points[0] });
                Some(out)
            } else if a.points[0].separation <= b.points[0].separation {
                Some(a)
            } else {
                Some(b)
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn poly_poly(
    pa: Vec2, ca: f32, ssa: f32, a: &Polygon2D,
    pb: Vec2, cb: f32, ssb: f32, b: &Polygon2D,
    spec: f32,
) -> Option<Manifold2D> {
    let (sep_a, edge_a) = max_separation(a, pa, ca, ssa, b, pb, cb, ssb);
    if sep_a > spec { return None; }
    let (sep_b, edge_b) = max_separation(b, pb, cb, ssb, a, pa, ca, ssa);
    if sep_b > spec { return None; }

    let ref_is_a = sep_a >= sep_b - 1e-4;
    let (rp, rc, rs, r_poly, re, ip, ic, is_, i_poly) = if ref_is_a {
        (pa, ca, ssa, a, edge_a, pb, cb, ssb, b)
    } else {
        (pb, cb, ssb, b, edge_b, pa, ca, ssa, a)
    };
    let rn = rot2(r_poly.normals[re], rc, rs);
    let rv1 = rp + rot2(r_poly.vertices[re], rc, rs);
    let rv2 = rp + rot2(r_poly.vertices[(re + 1) % r_poly.vertices.len()], rc, rs);
    let tan = (rv2 - rv1).normalize_or(Vec2::X);

    // Find incident edge most anti-parallel to reference normal.
    let mut inc_e = 0usize;
    let mut min_dot = f32::MAX;
    for i in 0..i_poly.normals.len() {
        let d = rot2(i_poly.normals[i], ic, is_).dot(rn);
        if d < min_dot { min_dot = d; inc_e = i; }
    }
    let mut clip = [
        (ip + rot2(i_poly.vertices[inc_e], ic, is_), (inc_e as u32) << 2),
        (ip + rot2(i_poly.vertices[(inc_e + 1) % i_poly.vertices.len()], ic, is_), ((inc_e as u32) << 2) + 1),
    ];
    let mut count = clip_seg_plane(&mut clip, -tan, -tan.dot(rv1));
    if count < 2 { return None; }
    count = clip_seg_plane(&mut clip, tan, tan.dot(rv2));
    if count < 2 { return None; }

    let ref_off = rn.dot(rv1);
    let mut m = Manifold2D::empty();
    m.normal = if ref_is_a { rn } else { -rn };
    for &(pt, pid) in &clip[..count] {
        let sep = rn.dot(pt) - ref_off;
        if sep <= spec {
            let p_ref = pt - rn * sep;
            let (point_a, point_b) = if ref_is_a { (p_ref, pt) } else { (pt, p_ref) };
            m.push(ContactPoint2D { point_a, point_b, separation: sep, id: 500 + (re as u32) * 16 + pid });
        }
    }
    if m.count == 0 { None } else { Some(m) }
}

#[allow(clippy::too_many_arguments)]
fn max_separation(
    a: &Polygon2D, pa: Vec2, ca: f32, sa: f32,
    b: &Polygon2D, pb: Vec2, cb: f32, sb: f32,
) -> (f32, usize) {
    let mut best_sep = f32::MIN;
    let mut best_i = 0usize;
    for i in 0..a.normals.len() {
        let wn = rot2(a.normals[i], ca, sa);
        let wp = pa + rot2(a.vertices[i], ca, sa);
        let sup = b.support_world_poly(pb, cb, sb, -wn);
        let sep = wn.dot(sup - wp);
        if sep > best_sep { best_sep = sep; best_i = i; }
    }
    (best_sep, best_i)
}

trait PolySup { fn support_world_poly(&self, p: Vec2, c: f32, s: f32, d: Vec2) -> Vec2; }
impl PolySup for Polygon2D {
    fn support_world_poly(&self, p: Vec2, c: f32, s: f32, d: Vec2) -> Vec2 {
        p + rot2(self.support(inv_rot2(d, c, s)), c, s)
    }
}

fn clip_seg_plane(pts: &mut [(Vec2, u32); 2], n: Vec2, offset: f32) -> usize {
    let d0 = n.dot(pts[0].0) - offset;
    let d1 = n.dot(pts[1].0) - offset;
    let mut out = [(Vec2::ZERO, 0u32); 2];
    let mut k = 0usize;
    if d0 <= 0.0 { out[k] = pts[0]; k += 1; }
    if d1 <= 0.0 { out[k] = pts[1]; k += 1; }
    if d0 * d1 < 0.0 && k < 2 {
        let t = d0 / (d0 - d1);
        out[k] = (pts[0].0 + (pts[1].0 - pts[0].0) * t, pts[0].1 ^ (pts[1].1 << 4));
        k += 1;
    }
    *pts = out;
    k
}

/// Smooth segment collision applying Erin Catto's ghost-vertex Voronoi normal clamping.
#[allow(clippy::too_many_arguments)]
fn convex_segment(
    sa: &Shape2D, pa: Vec2, ca: f32, ssa: f32,
    p1: Vec2, p2: Vec2, chain: Option<&ChainSegment2D>, one_sided: bool,
    spec: f32, id_base: u32,
) -> Option<Manifold2D> {
    let edge = p2 - p1;
    let len = edge.length();
    if len < 1e-6 { return None; }
    let tan = edge / len;
    let seg_n = Vec2::new(-tan.y, tan.x); // Left-hand outward normal.
    match *sa {
        Shape2D::Circle { radius } => {
            let q = closest_pt_seg(pa, p1, p2);
            let diff = pa - q;
            let dist2 = diff.length_squared();
            let max_d = radius + spec;
            if dist2 > max_d * max_d { return None; }
            if one_sided && diff.dot(seg_n) < -0.05 { return None; }
            let dist = dist2.sqrt();
            let mut n = if dist > 1e-7 { diff / dist } else { seg_n };
            if let Some(ch) = chain {
                // Clamp contact normal into the smooth cone defined by neighbor ghost segments.
                if (q - p1).length_squared() < 1e-6 {
                    let prev_n = (p1 - ch.ghost_prev).perp().normalize_or(seg_n);
                    let avg = (prev_n + seg_n).normalize_or(seg_n);
                    if n.dot(tan) < 0.0 && prev_n.dot(seg_n) > 0.1 { n = avg; }
                } else if (q - p2).length_squared() < 1e-6 {
                    let next_n = (ch.ghost_next - p2).perp().normalize_or(seg_n);
                    let avg = (seg_n + next_n).normalize_or(seg_n);
                    if n.dot(tan) > 0.0 && next_n.dot(seg_n) > 0.1 { n = avg; }
                }
            }
            // Normal points from body A (circle) toward body B (segment).
            let mut m = Manifold2D::empty();
            m.normal = -n;
            m.push(ContactPoint2D { point_a: pa - n * radius, point_b: q, separation: dist - radius, id: 800 + id_base });
            Some(m)
        }
        Shape2D::Capsule { half_height, radius } => {
            let u = rot2(Vec2::Y, ca, ssa) * half_height;
            let a = convex_segment(&Shape2D::Circle { radius }, pa - u, ca, ssa, p1, p2, chain, one_sided, spec, id_base);
            let b = convex_segment(&Shape2D::Circle { radius }, pa + u, ca, ssa, p1, p2, chain, one_sided, spec, id_base + 1);
            match (a, b) {
                (None, None) => None,
                (Some(m), None) | (None, Some(m)) => Some(m),
                (Some(ma), Some(mb)) => {
                    let mut out = Manifold2D::empty();
                    out.normal = if ma.points[0].separation <= mb.points[0].separation { ma.normal } else { mb.normal };
                    out.push(ma.points[0]);
                    out.push(mb.points[0]);
                    Some(out)
                }
            }
        }
        Shape2D::Polygon(ref poly) => {
            let seg_off = seg_n.dot(p1);
            if one_sided && seg_n.dot(pa) - seg_off < -0.25 { return None; }
            let mut m = Manifold2D::empty();
            m.normal = -seg_n;
            let mut hits: Vec<(f32, Vec2, u32)> = Vec::new();
            for (vi, &lv) in poly.vertices.iter().enumerate() {
                let wv = pa + rot2(lv, ca, ssa);
                let proj_t = (wv - p1).dot(tan);
                if proj_t < -0.05 || proj_t > len + 0.05 { continue; }
                let sep = seg_n.dot(wv) - seg_off;
                if sep <= spec && sep >= -0.4 {
                    hits.push((sep, wv, vi as u32));
                }
            }
            if hits.is_empty() { return None; }
            hits.sort_by(|x, y| x.0.total_cmp(&y.0));
            for (sep, wv, vi) in hits.into_iter().take(2) {
                m.push(ContactPoint2D { point_a: wv, point_b: wv - seg_n * sep, separation: sep, id: 1200 + id_base + vi });
            }
            // Also keep ghost-edge clamping: polygon always gets flat `seg_n`, zero side snag!
            Some(m)
        }
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn convex_one_way(
    sa: &Shape2D, pa: Vec2, ca: f32, ssa: f32,
    a: Vec2, b: Vec2, wn: Vec2, spec: f32,
) -> Option<Manifold2D> {
    let m = convex_segment(sa, pa, ca, ssa, a, b, None, true, spec, 4000)?;
    // World normal points A -> B; one-way platform rejects contacts pointing away from `-wn`.
    if m.normal.dot(-wn) > 0.3 {
        let off = wn.dot(a);
        let lowest = sa.support_world(pa, ca, ssa, -wn);
        // Only activate if bottom of shape isn't deeply below the platform surface.
        if wn.dot(lowest) - off >= -0.15 {
            return Some(m);
        }
    }
    None
}

pub(crate) fn closest_pt_seg(p: Vec2, a: Vec2, b: Vec2) -> Vec2 {
    let ab = b - a;
    let l2 = ab.length_squared();
    if l2 < 1e-12 { return a; }
    a + ab * ((p - a).dot(ab) / l2).clamp(0.0, 1.0)
}

fn closest_seg_seg(p1: Vec2, q1: Vec2, p2: Vec2, q2: Vec2) -> (Vec2, Vec2) {
    let d1 = q1 - p1; let d2 = q2 - p2; let r = p1 - p2;
    let a = d1.dot(d1); let e = d2.dot(d2); let f = d2.dot(r);
    if a <= 1e-12 && e <= 1e-12 { return (p1, p2); }
    let (mut s, mut t) = if a <= 1e-12 {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = d1.dot(r);
        if e <= 1e-12 { ((-c / a).clamp(0.0, 1.0), 0.0) }
        else {
            let b = d1.dot(d2); let denom = a * e - b * b;
            let s0 = if denom > 1e-12 { ((b * f - c * e) / denom).clamp(0.0, 1.0) } else { 0.0 };
            let mut t0 = (b * s0 + f) / e;
            let mut s1 = s0;
            if t0 < 0.0 { t0 = 0.0; s1 = (-c / a).clamp(0.0, 1.0); }
            else if t0 > 1.0 { t0 = 1.0; s1 = ((b - c) / a).clamp(0.0, 1.0); }
            (s1, t0)
        }
    };
    s = s.clamp(0.0, 1.0);
    t = t.clamp(0.0, 1.0);
    (p1 + d1 * s, p2 + d2 * t)
}
