//! Narrowphase collision producing stable contact manifolds (up to 4 points) with feature IDs.

use crate::gjk::gjk_epa;
use crate::hull::ConvexHull;
use crate::shape::Shape;
use crate::types::{fmax, fmin};
use aero_math::{Aabb, Mat3, Quat, Vec3};

/// One contact point in world space belonging to a pair manifold.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContactPoint {
    pub point_a: Vec3,
    pub point_b: Vec3,
    /// Signed distance along normal: negative means penetration, positive means speculative gap.
    pub separation: f32,
    /// Stable feature identifier for warm-starting across ticks.
    pub id: u32,
}

/// Up to 4 contact points sharing a single world normal (pointing from body A toward body B).
#[derive(Clone, Copy, Debug)]
pub struct Manifold {
    pub normal: Vec3,
    pub count: usize,
    pub points: [ContactPoint; 4],
}

impl Manifold {
    pub fn empty() -> Self {
        let zero = ContactPoint { point_a: Vec3::ZERO, point_b: Vec3::ZERO, separation: 0.0, id: 0 };
        Self { normal: Vec3::Y, count: 0, points: [zero; 4] }
    }

    pub fn push(&mut self, pt: ContactPoint) {
        if self.count < 4 {
            self.points[self.count] = pt;
            self.count += 1;
        }
    }
}

/// Generates contact points between two shapes within `speculative` margin distance.
pub fn collide_shapes(
    sa: &Shape, pa: Vec3, ra: Quat,
    sb: &Shape, pb: Vec3, rb: Quat,
    speculative: f32,
    out: &mut Vec<Manifold>,
) {
    collide_inner(sa, pa, ra, 0, sb, pb, rb, 0, speculative, out);
}

fn collide_inner(
    sa: &Shape, pa: Vec3, ra: Quat, id_a: u32,
    sb: &Shape, pb: Vec3, rb: Quat, id_b: u32,
    spec: f32,
    out: &mut Vec<Manifold>,
) {
    if let Shape::Compound(ref children) = *sa {
        for (i, c) in children.iter().enumerate() {
            let wp = pa + ra * c.offset;
            let wr = (ra * c.rotation).normalize();
            collide_inner(&c.shape, wp, wr, (id_a << 5) ^ (i as u32 + 1), sb, pb, rb, id_b, spec, out);
        }
        return;
    }
    if let Shape::Compound(ref children) = *sb {
        for (i, c) in children.iter().enumerate() {
            let wp = pb + rb * c.offset;
            let wr = (rb * c.rotation).normalize();
            collide_inner(sa, pa, ra, id_a, &c.shape, wp, wr, (id_b << 5) ^ (i as u32 + 1), spec, out);
        }
        return;
    }
    match (sa, sb) {
        (Shape::TriMesh(_), _) if sb.is_convex() => {
            let before = out.len();
            collide_convex_mesh(sb, pb, rb, sa, pa, ra, spec, out);
            for m in &mut out[before..] { flip_manifold(m); }
        }
        (_, Shape::TriMesh(_)) if sa.is_convex() => {
            collide_convex_mesh(sa, pa, ra, sb, pb, rb, spec, out);
        }
        (Shape::HeightField(_), _) if sb.is_convex() => {
            let before = out.len();
            collide_convex_hf(sb, pb, rb, sa, pa, ra, spec, out);
            for m in &mut out[before..] { flip_manifold(m); }
        }
        (_, Shape::HeightField(_)) if sa.is_convex() => {
            collide_convex_hf(sa, pa, ra, sb, pb, rb, spec, out);
        }
        _ if sa.is_convex() && sb.is_convex() => {
            if let Some(mut m) = collide_convex_pair(sa, pa, ra, sb, pb, rb, spec) {
                let tag = (id_a.wrapping_mul(73856093)) ^ (id_b.wrapping_mul(19349663));
                for p in &mut m.points[..m.count] {
                    p.id ^= tag;
                }
                out.push(m);
            }
        }
        _ => {}
    }
}

fn flip_manifold(m: &mut Manifold) {
    m.normal = -m.normal;
    for p in &mut m.points[..m.count] {
        std::mem::swap(&mut p.point_a, &mut p.point_b);
    }
}

fn collide_convex_pair(
    sa: &Shape, pa: Vec3, ra: Quat,
    sb: &Shape, pb: Vec3, rb: Quat,
    spec: f32,
) -> Option<Manifold> {
    match (sa, sb) {
        (Shape::Sphere { radius: r1 }, Shape::Sphere { radius: r2 }) => {
            sphere_sphere(pa, *r1, pb, *r2, spec)
        }
        (Shape::Sphere { radius }, Shape::Box { half }) => {
            sphere_box(pa, *radius, pb, rb, *half, spec)
        }
        (Shape::Box { half }, Shape::Sphere { radius }) => {
            sphere_box(pb, *radius, pa, ra, *half, spec).map(|mut m| { flip_manifold(&mut m); m })
        }
        (Shape::Sphere { radius }, Shape::Capsule { half_height, radius: cr }) => {
            sphere_capsule(pa, *radius, pb, rb, *half_height, *cr, spec)
        }
        (Shape::Capsule { half_height, radius: cr }, Shape::Sphere { radius }) => {
            sphere_capsule(pb, *radius, pa, ra, *half_height, *cr, spec)
                .map(|mut m| { flip_manifold(&mut m); m })
        }
        (Shape::Capsule { half_height: h1, radius: r1 }, Shape::Capsule { half_height: h2, radius: r2 }) => {
            capsule_capsule(pa, ra, *h1, *r1, pb, rb, *h2, *r2, spec)
        }
        (Shape::Box { half: h1 }, Shape::Box { half: h2 }) => {
            box_box(pa, ra, *h1, pb, rb, *h2, spec)
        }
        _ => {
            let g = gjk_epa(sa, pa, ra, sb, pb, rb);
            if g.distance > spec {
                return None;
            }
            if let (Shape::ConvexHull(ha), Shape::ConvexHull(hb)) = (sa, sb) {
                if let Some(m) = hull_hull_manifold(ha, pa, ra, hb, pb, rb, g.normal, spec) {
                    return Some(m);
                }
            }
            let mut m = Manifold::empty();
            m.normal = g.normal;
            m.push(ContactPoint { point_a: g.point_a, point_b: g.point_b, separation: g.distance, id: 1 });
            Some(m)
        }
    }
}

fn sphere_sphere(pa: Vec3, r1: f32, pb: Vec3, r2: f32, spec: f32) -> Option<Manifold> {
    let d = pb - pa;
    let dist2 = d.length_squared();
    let sum = r1 + r2;
    let max_d = sum + spec;
    if dist2 > max_d * max_d {
        return None;
    }
    let dist = dist2.sqrt();
    let normal = if dist > 1e-8 { d / dist } else { Vec3::Y };
    let mut m = Manifold::empty();
    m.normal = normal;
    m.push(ContactPoint {
        point_a: pa + normal * r1,
        point_b: pb - normal * r2,
        separation: dist - sum,
        id: 100,
    });
    Some(m)
}

fn sphere_box(ps: Vec3, rs: f32, pb: Vec3, rb: Quat, half: Vec3, spec: f32) -> Option<Manifold> {
    let local = rb.conjugate() * (ps - pb);
    let clamped = Vec3::new(
        local.x.clamp(-half.x, half.x),
        local.y.clamp(-half.y, half.y),
        local.z.clamp(-half.z, half.z),
    );
    let diff = local - clamped;
    let dist2 = diff.length_squared();
    let max_d = rs + spec;
    if dist2 > max_d * max_d {
        return None;
    }
    let (local_n, point_b_local, sep) = if dist2 > 1e-10 {
        let dist = dist2.sqrt();
        // Normal points from sphere A to box B.
        (-diff / dist, clamped, dist - rs)
    } else {
        // Sphere center lies inside the box; push out along closest face.
        let dx = half.x - local.x.abs();
        let dy = half.y - local.y.abs();
        let dz = half.z - local.z.abs();
        if dx <= dy && dx <= dz {
            let s = if local.x >= 0.0 { 1.0 } else { -1.0 };
            (Vec3::new(-s, 0.0, 0.0), Vec3::new(s * half.x, local.y, local.z), -(dx + rs))
        } else if dy <= dz {
            let s = if local.y >= 0.0 { 1.0 } else { -1.0 };
            (Vec3::new(0.0, -s, 0.0), Vec3::new(local.x, s * half.y, local.z), -(dy + rs))
        } else {
            let s = if local.z >= 0.0 { 1.0 } else { -1.0 };
            (Vec3::new(0.0, 0.0, -s), Vec3::new(local.x, local.y, s * half.z), -(dz + rs))
        }
    };
    let normal = rb * local_n;
    let point_b = pb + rb * point_b_local;
    let mut m = Manifold::empty();
    m.normal = normal;
    m.push(ContactPoint { point_a: ps + normal * rs, point_b, separation: sep, id: 200 });
    Some(m)
}

fn sphere_capsule(
    ps: Vec3, rs: f32, pc: Vec3, rc: Quat, half_h: f32, cr: f32, spec: f32,
) -> Option<Manifold> {
    let up = rc * Vec3::Y;
    let a = pc - up * half_h;
    let b = pc + up * half_h;
    let q = closest_point_segment(ps, a, b);
    sphere_sphere(ps, rs, q, cr, spec)
}

fn capsule_capsule(
    pa: Vec3, ra: Quat, ha: f32, rca: f32,
    pb: Vec3, rb: Quat, hb: f32, rcb: f32,
    spec: f32,
) -> Option<Manifold> {
    let ua = ra * Vec3::Y;
    let ub = rb * Vec3::Y;
    let (p1, p2) = closest_points_segments(pa - ua * ha, pa + ua * ha, pb - ub * hb, pb + ub * hb);
    sphere_sphere(p1, rca, p2, rcb, spec)
}

#[inline]
pub(crate) fn closest_point_segment(p: Vec3, a: Vec3, b: Vec3) -> Vec3 {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 < 1e-12 {
        return a;
    }
    a + ab * ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
}

fn closest_points_segments(p1: Vec3, q1: Vec3, p2: Vec3, q2: Vec3) -> (Vec3, Vec3) {
    let d1 = q1 - p1;
    let d2 = q2 - p2;
    let r = p1 - p2;
    let a = d1.dot(d1);
    let e = d2.dot(d2);
    let f = d2.dot(r);
    if a <= 1e-12 && e <= 1e-12 {
        return (p1, p2);
    }
    let (s, t) = if a <= 1e-12 {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = d1.dot(r);
        if e <= 1e-12 {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = d1.dot(d2);
            let denom = a * e - b * b;
            let mut s = if denom > 1e-12 { ((b * f - c * e) / denom).clamp(0.0, 1.0) } else { 0.0 };
            let mut t = (b * s + f) / e;
            if t < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            }
            (s, t)
        }
    };
    (p1 + d1 * s, p2 + d2 * t)
}

/// SAT box-box with Sutherland-Hodgman face clipping yielding up to 4 stable points.
fn box_box(pa: Vec3, ra: Quat, ha: Vec3, pb: Vec3, rb: Quat, hb: Vec3, spec: f32) -> Option<Manifold> {
    let ma = Mat3::from_quat(ra);
    let mb = Mat3::from_quat(rb);
    let ax_a = [ma.x, ma.y, ma.z];
    let ax_b = [mb.x, mb.y, mb.z];
    let ea = [ha.x, ha.y, ha.z];
    let eb = [hb.x, hb.y, hb.z];
    let d = pb - pa;

    let mut min_sep = f32::MIN;
    let mut best_axis = Vec3::Y;
    let mut best_code = 0u32;

    // 3 face normals from A.
    for i in 0..3 {
        let n = ax_a[i];
        let proj = d.dot(n);
        let r_a = ea[i];
        let r_b = eb[0] * n.dot(ax_b[0]).abs() + eb[1] * n.dot(ax_b[1]).abs() + eb[2] * n.dot(ax_b[2]).abs();
        let sep = proj.abs() - (r_a + r_b);
        if sep > spec { return None; }
        if sep > min_sep {
            min_sep = sep;
            best_axis = if proj >= 0.0 { n } else { -n };
            best_code = i as u32;
        }
    }
    // 3 face normals from B. Bias slightly toward face axes over edge-edge for stability.
    for i in 0..3 {
        let n = ax_b[i];
        let proj = d.dot(n);
        let r_a = ea[0] * n.dot(ax_a[0]).abs() + ea[1] * n.dot(ax_a[1]).abs() + ea[2] * n.dot(ax_a[2]).abs();
        let r_b = eb[i];
        let sep = proj.abs() - (r_a + r_b);
        if sep > spec { return None; }
        if sep > min_sep + 1e-4 {
            min_sep = sep;
            best_axis = if proj >= 0.0 { n } else { -n };
            best_code = 3 + i as u32;
        }
    }
    // 9 edge-edge cross axes.
    let mut best_edge_sep = f32::MIN;
    let mut best_edge_axis = Vec3::Y;
    let mut best_edge_code = 6u32;
    let mut best_i = 0usize;
    let mut best_j = 0usize;
    for i in 0..3 {
        for j in 0..3 {
            let raw = ax_a[i].cross(ax_b[j]);
            let l2 = raw.length_squared();
            if l2 < 1e-6 { continue; }
            let n = raw / l2.sqrt();
            let proj = d.dot(n);
            let r_a = ea[0] * n.dot(ax_a[0]).abs() + ea[1] * n.dot(ax_a[1]).abs() + ea[2] * n.dot(ax_a[2]).abs();
            let r_b = eb[0] * n.dot(ax_b[0]).abs() + eb[1] * n.dot(ax_b[1]).abs() + eb[2] * n.dot(ax_b[2]).abs();
            let sep = proj.abs() - (r_a + r_b);
            if sep > spec { return None; }
            if sep > best_edge_sep {
                best_edge_sep = sep;
                best_edge_axis = if proj >= 0.0 { n } else { -n };
                best_edge_code = 6 + (i * 3 + j) as u32;
                best_i = i;
                best_j = j;
            }
        }
    }
    if best_edge_sep > min_sep + 0.005 {
        // Edge-edge contact: find closest points between the two supporting edges.
        let mut p_a = pa;
        let mut p_b = pb;
        for k in 0..3 {
            if k != best_i {
                let s = if best_edge_axis.dot(ax_a[k]) > 0.0 { ea[k] } else { -ea[k] };
                p_a += ax_a[k] * s;
            }
            if k != best_j {
                let s = if best_edge_axis.dot(ax_b[k]) > 0.0 { -eb[k] } else { eb[k] };
                p_b += ax_b[k] * s;
            }
        }
        let (ca, cb) = closest_points_segments(
            p_a - ax_a[best_i] * ea[best_i], p_a + ax_a[best_i] * ea[best_i],
            p_b - ax_b[best_j] * eb[best_j], p_b + ax_b[best_j] * eb[best_j],
        );
        let mut m = Manifold::empty();
        m.normal = best_edge_axis;
        m.push(ContactPoint {
            point_a: ca, point_b: cb, separation: best_edge_sep, id: 1000 + best_edge_code,
        });
        return Some(m);
    }

    // Face-face clipping: pick reference face from winning box and clip incident face.
    let ref_is_a = best_code < 3;
    let ref_axis = if ref_is_a { best_code as usize } else { (best_code - 3) as usize };
    let (rp, r_ax, r_e, ip, i_ax, i_e, ref_n) = if ref_is_a {
        (pa, &ax_a, &ea, pb, &ax_b, &eb, best_axis)
    } else {
        (pb, &ax_b, &eb, pa, &ax_a, &ea, -best_axis)
    };
    let ref_center = rp + ref_n * r_e[ref_axis];
    let ref_offset = ref_n.dot(ref_center);
    let u_i = (ref_axis + 1) % 3;
    let v_i = (ref_axis + 2) % 3;

    // Incident face is the one whose normal is most anti-parallel to `ref_n`.
    let mut inc_axis = 0usize;
    let mut inc_sign = 1.0f32;
    let mut min_dot = f32::MAX;
    for k in 0..3 {
        let dk = i_ax[k].dot(ref_n);
        if dk < min_dot { min_dot = dk; inc_axis = k; inc_sign = 1.0; }
        if -dk < min_dot { min_dot = -dk; inc_axis = k; inc_sign = -1.0; }
    }
    let iu = (inc_axis + 1) % 3;
    let iv = (inc_axis + 2) % 3;
    let ic = ip + i_ax[inc_axis] * (inc_sign * i_e[inc_axis]);
    let du = i_ax[iu] * i_e[iu];
    let dv = i_ax[iv] * i_e[iv];
    let mut poly = PolyBuf::new();
    poly.push(ic - du - dv, 0);
    poly.push(ic + du - dv, 1);
    poly.push(ic + du + dv, 2);
    poly.push(ic - du + dv, 3);

    // Clip incident quad against the 4 side planes of the reference face (zero heap alloc).
    let sides = [
        (r_ax[u_i], r_e[u_i], 10u32),
        (-r_ax[u_i], r_e[u_i], 20u32),
        (r_ax[v_i], r_e[v_i], 30u32),
        (-r_ax[v_i], r_e[v_i], 40u32),
    ];
    for &(axis_v, extent, tag) in &sides {
        poly = clip_poly_buf(&poly, axis_v, axis_v.dot(rp) + extent, tag);
        if poly.len == 0 { return None; }
    }

    let mut m = Manifold::empty();
    m.normal = best_axis;
    let zero_cp = ContactPoint { point_a: Vec3::ZERO, point_b: Vec3::ZERO, separation: 0.0, id: 0 };
    let mut candidates = [zero_cp; 16];
    let mut cand_len = 0usize;
    let inc_tag = (inc_axis as u32 + if inc_sign > 0.0 { 0 } else { 4 }) << 8;
    for &(p, pid) in &poly.pts[..poly.len] {
        let sep = ref_n.dot(p) - ref_offset;
        if sep <= spec && cand_len < 16 {
            let p_ref = p - ref_n * sep;
            let (point_a, point_b) = if ref_is_a { (p_ref, p) } else { (p, p_ref) };
            let id = (best_code << 16) ^ inc_tag ^ pid;
            candidates[cand_len] = ContactPoint { point_a, point_b, separation: sep, id };
            cand_len += 1;
        }
    }
    reduce_to_four(&mut candidates[..cand_len], best_axis, &mut m);
    if m.count == 0 { None } else { Some(m) }
}

fn hull_hull_manifold(
    ha: &ConvexHull, pa: Vec3, ra: Quat,
    hb: &ConvexHull, pb: Vec3, rb: Quat,
    normal: Vec3, spec: f32,
) -> Option<Manifold> {
    // Pick reference polygon most aligned with `normal` on A or `-normal` on B.
    let na_local = ra.conjugate() * normal;
    let nb_local = rb.conjugate() * -normal;
    let (mut best_a, mut dot_a) = (0usize, -f32::MAX);
    for (i, p) in ha.polygons.iter().enumerate() {
        let d = p.normal.dot(na_local);
        if d > dot_a { dot_a = d; best_a = i; }
    }
    let (mut best_b, mut dot_b) = (0usize, -f32::MAX);
    for (i, p) in hb.polygons.iter().enumerate() {
        let d = p.normal.dot(nb_local);
        if d > dot_b { dot_b = d; best_b = i; }
    }
    if dot_a < 0.9 && dot_b < 0.9 {
        return None;
    }
    let ref_is_a = dot_a >= dot_b;
    let (rh, rp, rr, ri, ih, ip, ir, ii) = if ref_is_a {
        (ha, pa, ra, best_a, hb, pb, rb, best_b)
    } else {
        (hb, pb, rb, best_b, ha, pa, ra, best_a)
    };
    let rpoly = &rh.polygons[ri];
    let ipoly = &ih.polygons[ii];
    let ref_n = rr * rpoly.normal;
    let ref_off = ref_n.dot(rp + rr * (rpoly.normal * rpoly.offset));

    let mut poly: Vec<(Vec3, u32)> = ipoly.verts.iter().enumerate()
        .map(|(k, &vi)| (ip + ir * ih.vertices[vi as usize], k as u32))
        .collect();
    let nv = rpoly.verts.len();
    for k in 0..nv {
        let a = rp + rr * rh.vertices[rpoly.verts[k] as usize];
        let b = rp + rr * rh.vertices[rpoly.verts[(k + 1) % nv] as usize];
        let side_n = (b - a).cross(ref_n).normalize_or(Vec3::ZERO);
        if side_n.length_squared() < 0.5 { continue; }
        poly = clip_poly_plane(&poly, side_n, side_n.dot(a), k as u32 * 7 + 1);
        if poly.is_empty() { return None; }
    }
    let mut m = Manifold::empty();
    m.normal = if ref_is_a { ref_n } else { -ref_n };
    let mut cands = Vec::with_capacity(poly.len());
    for (p, pid) in poly {
        let sep = ref_n.dot(p) - ref_off;
        if sep <= spec {
            let p_ref = p - ref_n * sep;
            let (point_a, point_b) = if ref_is_a { (p_ref, p) } else { (p, p_ref) };
            cands.push(ContactPoint { point_a, point_b, separation: sep, id: 5000 + pid });
        }
    }
    reduce_to_four(&mut cands, m.normal, &mut m);
    if m.count == 0 { None } else { Some(m) }
}

#[derive(Clone, Copy)]
struct PolyBuf {
    pts: [(Vec3, u32); 16],
    len: usize,
}

impl PolyBuf {
    fn new() -> Self { Self { pts: [(Vec3::ZERO, 0); 16], len: 0 } }
    fn push(&mut self, p: Vec3, id: u32) {
        if self.len < 16 { self.pts[self.len] = (p, id); self.len += 1; }
    }
}

fn clip_poly_buf(poly: &PolyBuf, n: Vec3, offset: f32, tag: u32) -> PolyBuf {
    let mut out = PolyBuf::new();
    let len = poly.len;
    for i in 0..len {
        let (a, ida) = poly.pts[i];
        let (b, idb) = poly.pts[(i + 1) % len];
        let da = n.dot(a) - offset;
        let db = n.dot(b) - offset;
        if da <= 0.0 { out.push(a, ida); }
        if (da < 0.0 && db > 0.0) || (da > 0.0 && db < 0.0) {
            let t = da / (da - db);
            out.push(a + (b - a) * t, (tag << 4) ^ ida ^ (idb << 2));
        }
    }
    out
}

fn clip_poly_plane(poly: &[(Vec3, u32)], n: Vec3, offset: f32, tag: u32) -> Vec<(Vec3, u32)> {
    let mut out = Vec::with_capacity(poly.len() + 1);
    let len = poly.len();
    for i in 0..len {
        let (a, ida) = poly[i];
        let (b, idb) = poly[(i + 1) % len];
        let da = n.dot(a) - offset;
        let db = n.dot(b) - offset;
        if da <= 0.0 {
            out.push((a, ida));
        }
        if (da < 0.0 && db > 0.0) || (da > 0.0 && db < 0.0) {
            let t = da / (da - db);
            out.push((a + (b - a) * t, (tag << 4) ^ ida ^ (idb << 2)));
        }
    }
    out
}

/// Reduces >4 contacts to the 4 maximizing area (deepest + furthest spread).
fn reduce_to_four(cands: &mut [ContactPoint], normal: Vec3, out: &mut Manifold) {
    if cands.len() <= 4 {
        for c in cands.iter() {
            out.push(*c);
        }
        return;
    }
    // 1. Deepest point.
    let mut i0 = 0usize;
    for i in 1..cands.len() {
        if cands[i].separation < cands[i0].separation { i0 = i; }
    }
    // 2. Furthest from i0.
    let mut i1 = i0;
    let mut d2_max = -1.0f32;
    for i in 0..cands.len() {
        let d2 = (cands[i].point_a - cands[i0].point_a).length_squared();
        if d2 > d2_max { d2_max = d2; i1 = i; }
    }
    // 3. Maximizing triangle area with i0, i1.
    let mut i2 = i0;
    let mut area_max = -1.0f32;
    let e01 = cands[i1].point_a - cands[i0].point_a;
    for i in 0..cands.len() {
        let a = e01.cross(cands[i].point_a - cands[i0].point_a).dot(normal).abs();
        if a > area_max { area_max = a; i2 = i; }
    }
    // 4. Furthest on opposite side completing quad.
    let mut i3 = i0;
    let mut score_max = -1.0f32;
    for i in 0..cands.len() {
        if i == i0 || i == i1 || i == i2 { continue; }
        let d = (cands[i].point_a - cands[i0].point_a).length_squared()
            + (cands[i].point_a - cands[i1].point_a).length_squared()
            + (cands[i].point_a - cands[i2].point_a).length_squared();
        if d > score_max { score_max = d; i3 = i; }
    }
    for &idx in &[i0, i1, i2, i3] {
        out.push(cands[idx]);
    }
}

fn collide_convex_mesh(
    sa: &Shape, pa: Vec3, ra: Quat,
    sb: &Shape, pb: Vec3, rb: Quat,
    spec: f32,
    out: &mut Vec<Manifold>,
) {
    let Shape::TriMesh(ref mesh) = *sb else { return };
    let world_a = sa.world_bounds(pa, ra).grow(spec);
    let inv_rb = rb.conjugate();
    let mut local_bb = Aabb::EMPTY;
    for ix in 0..2 {
        for iy in 0..2 {
            for iz in 0..2 {
                let c = Vec3::new(
                    if ix == 0 { world_a.min.x } else { world_a.max.x },
                    if iy == 0 { world_a.min.y } else { world_a.max.y },
                    if iz == 0 { world_a.min.z } else { world_a.max.z },
                );
                local_bb = local_bb.join(Aabb { min: inv_rb * (c - pb), max: inv_rb * (c - pb) });
            }
        }
    }
    let local_pa = inv_rb * (pa - pb);
    let local_ra = (inv_rb * ra).normalize();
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
            out.push(m);
        }
    });
}

fn collide_convex_hf(
    sa: &Shape, pa: Vec3, ra: Quat,
    sb: &Shape, pb: Vec3, rb: Quat,
    spec: f32,
    out: &mut Vec<Manifold>,
) {
    let Shape::HeightField(ref hf) = *sb else { return };
    let world_a = sa.world_bounds(pa, ra).grow(spec);
    let inv_rb = rb.conjugate();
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
    let local_pa = inv_rb * (pa - pb);
    let local_ra = (inv_rb * ra).normalize();
    let mut idx = 0u32;
    hf.query_triangles(&local_bb, &mut |v0, v1, v2, tri_n| {
        idx += 1;
        if let Some(mut m) = convex_triangle(sa, local_pa, local_ra, v0, v1, v2, tri_n, spec, idx) {
            // Smooth height-field seams: force near-face normal if contacting flat/gentle edge.
            if (-m.normal).dot(tri_n) > 0.7 {
                m.normal = -tri_n;
            }
            m.normal = rb * m.normal;
            for p in &mut m.points[..m.count] {
                p.point_a = pb + rb * p.point_a;
                p.point_b = pb + rb * p.point_b;
            }
            out.push(m);
        }
    });
}

fn convex_triangle(
    sa: &Shape, pa: Vec3, ra: Quat,
    v0: Vec3, v1: Vec3, v2: Vec3, tri_n: Vec3,
    spec: f32, tri_id: u32,
) -> Option<Manifold> {
    match *sa {
        Shape::Sphere { radius } => {
            let c = closest_point_triangle(pa, v0, v1, v2);
            let d = c - pa;
            let dist2 = d.length_squared();
            let max_d = radius + spec;
            if dist2 > max_d * max_d { return None; }
            let dist = dist2.sqrt();
            let normal = if dist > 1e-8 { d / dist } else { -tri_n };
            let mut m = Manifold::empty();
            m.normal = normal;
            m.push(ContactPoint {
                point_a: pa + normal * radius,
                point_b: c,
                separation: dist - radius,
                id: 9000 + tri_id,
            });
            Some(m)
        }
        Shape::Box { half } => box_triangle(pa, ra, half, v0, v1, v2, tri_n, spec, tri_id),
        _ => {
            let center = (v0 + v1 + v2) * (1.0 / 3.0);
            let hull = ConvexHull::from_points(&[v0, v1, v2, center - tri_n * 0.05]).ok()?;
            let g = gjk_epa(sa, pa, ra, &Shape::ConvexHull(hull), Vec3::ZERO, Quat::IDENTITY);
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

fn box_triangle(
    pa: Vec3, ra: Quat, half: Vec3,
    v0: Vec3, v1: Vec3, v2: Vec3, tri_n: Vec3,
    spec: f32, tri_id: u32,
) -> Option<Manifold> {
    // Reject quickly if box is strictly above the triangle plane beyond spec margin.
    let ma = Mat3::from_quat(ra);
    let r_box = half.x * tri_n.dot(ma.x).abs()
        + half.y * tri_n.dot(ma.y).abs()
        + half.z * tri_n.dot(ma.z).abs();
    let d_center = tri_n.dot(pa - v0);
    if d_center > r_box + spec || d_center < -r_box - 0.5 {
        return None;
    }
    // Check overlap of each box corner against the triangle footprint in local space.
    let inv_r = ra.conjugate();
    let tv = [inv_r * (v0 - pa), inv_r * (v1 - pa), inv_r * (v2 - pa)];
    let tn = inv_r * tri_n;
    // Triangle AABB check in box local space.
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
    // Clip triangle polygon against the 6 box planes to find stable face contacts.
    let mut poly = vec![(tv[0], 0u32), (tv[1], 1u32), (tv[2], 2u32)];
    let side_axes = [
        (Vec3::X, half.x, 1u32), (-Vec3::X, half.x, 2u32),
        (Vec3::Y, half.y, 3u32), (-Vec3::Y, half.y, 4u32),
        (Vec3::Z, half.z, 5u32), (-Vec3::Z, half.z, 6u32),
    ];
    for &(n, off, tag) in &side_axes {
        poly = clip_poly_plane(&poly, n, off, tag);
        if poly.is_empty() { break; }
    }
    let mut cands = Vec::with_capacity(4);
    for (p, pid) in &poly {
        let local_proj = *p;
        let sep = -(tn.dot(local_proj) + (if tn.x > 0.0 { half.x * tn.x } else { -half.x * tn.x }
            + if tn.y > 0.0 { half.y * tn.y } else { -half.y * tn.y }
            + if tn.z > 0.0 { half.z * tn.z } else { -half.z * tn.z }));
        if sep <= spec {
            let wp = pa + ra * local_proj;
            cands.push(ContactPoint {
                point_a: wp - tri_n * sep, point_b: wp, separation: sep, id: 12000 + tri_id * 8 + pid,
            });
        }
    }
    // Also test the 8 box corners projected onto the triangle.
    let t_off = tri_n.dot(v0);
    let mut corner_id = 0u32;
    for sx in [-half.x, half.x] {
        for sy in [-half.y, half.y] {
            for sz in [-half.z, half.z] {
                let lc = Vec3::new(sx, sy, sz);
                let wc = pa + ra * lc;
                let dist = tri_n.dot(wc) - t_off;
                if dist <= spec && dist >= -0.5 {
                    let proj = wc - tri_n * dist;
                    if point_in_triangle(proj, v0, v1, v2) {
                        cands.push(ContactPoint {
                            point_a: wc, point_b: proj, separation: dist, id: 20000 + tri_id * 8 + corner_id,
                        });
                    }
                }
                corner_id += 1;
            }
        }
    }
    if cands.is_empty() {
        return None;
    }
    let mut m = Manifold::empty();
    m.normal = -tri_n;
    reduce_to_four(&mut cands, m.normal, &mut m);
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

pub(crate) fn closest_point_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 { return a; }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 { return b; }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a + ab * (d1 / (d1 - d3));
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 { return c; }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    a + ab * v + ac * w
}
