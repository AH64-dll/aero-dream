//! Narrowphase collision producing stable contact manifolds (up to 4 points) with feature IDs.

use crate::gjk::gjk_epa;
use crate::shape::Shape;
use crate::solids::{solid_solid, Solid};
use aero_math::{Mat3, Quat, Vec3};

pub(crate) use crate::collide_extra::{capsule_box, closest_point_triangle};
use crate::collide_extra::{clip_poly_buf, PolyBuf};
use crate::collide_mesh::{collide_convex_hf, collide_convex_mesh, reduce_to_four};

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
    let before = out.len();
    collide_inner(sa, pa, ra, 0, sb, pb, rb, 0, speculative, out);
    if out.len() - before > MOST_MANIFOLDS && (matches!(sa, Shape::Compound(_)) || matches!(sb, Shape::Compound(_))) {
        keep_supporting(out, before);
    }
}

/// Two bodies made of many parts need no more contacts than this to rest on each other.
const MOST_MANIFOLDS: usize = 8;

/// Keeps the deepest manifold, and then always the one that is furthest from those kept.
fn keep_supporting(out: &mut Vec<Manifold>, first: usize) {
    let all = &mut out[first..];
    let middle = |m: &Manifold| m.points[..m.count].iter().fold(Vec3::ZERO, |s, p| s + p.point_a) / m.count.max(1) as f32;
    let depth = |m: &Manifold| m.points[..m.count].iter().fold(f32::MAX, |s, p| s.min(p.separation));
    let mut far = vec![f32::MAX; all.len()];
    for kept in 0..MOST_MANIFOLDS {
        let mut best = (kept, f32::MIN);
        for i in kept..all.len() {
            // Deep ones count as if they were further away, so that nothing sinks in.
            let score = if kept == 0 { -depth(&all[i]) } else { far[i] * (1.0 - 50.0 * depth(&all[i]).min(0.0)) };
            if score > best.1 {
                best = (i, score);
            }
        }
        all.swap(kept, best.0);
        far.swap(kept, best.0);
        let at = middle(&all[kept]);
        for i in kept + 1..all.len() {
            far[i] = far[i].min((middle(&all[i]) - at).length_squared());
        }
    }
    out.truncate(first + MOST_MANIFOLDS);
}

fn collide_inner(
    sa: &Shape, pa: Vec3, ra: Quat, id_a: u32,
    sb: &Shape, pb: Vec3, rb: Quat, id_b: u32,
    spec: f32,
    out: &mut Vec<Manifold>,
) {
    if let Shape::Compound(ref children) = *sa {
        let other = sb.world_bounds(pb, rb).grow(spec);
        for (i, c) in children.iter().enumerate() {
            let wp = pa + ra * c.offset;
            let wr = (ra * c.rotation).normalize();
            if !c.shape.world_bounds(wp, wr).overlaps(&other) {
                continue;
            }
            collide_inner(&c.shape, wp, wr, (id_a << 5) ^ (i as u32 + 1), sb, pb, rb, id_b, spec, out);
        }
        return;
    }
    if let Shape::Compound(ref children) = *sb {
        let other = sa.world_bounds(pa, ra).grow(spec);
        for (i, c) in children.iter().enumerate() {
            let wp = pb + rb * c.offset;
            let wr = (rb * c.rotation).normalize();
            if !c.shape.world_bounds(wp, wr).overlaps(&other) {
                continue;
            }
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
        (Shape::Capsule { half_height, radius }, Shape::Box { half }) => {
            if let Some(m) = capsule_box(pa, ra, *half_height, *radius, pb, rb, *half, spec) {
                return m;
            }
            let g = gjk_epa(sa, pa, ra, sb, pb, rb);
            if g.distance > spec { return None; }
            let mut m = Manifold::empty();
            m.normal = g.normal;
            m.push(ContactPoint { point_a: g.point_a, point_b: g.point_b, separation: g.distance, id: 1 });
            Some(m)
        }
        (Shape::Box { half }, Shape::Capsule { half_height, radius }) => {
            if let Some(m) = capsule_box(pb, rb, *half_height, *radius, pa, ra, *half, spec) {
                return m.map(|mut m| {
                    flip_manifold(&mut m);
                    m
                });
            }
            let g = gjk_epa(sa, pa, ra, sb, pb, rb);
            if g.distance > spec { return None; }
            let mut m = Manifold::empty();
            m.normal = g.normal;
            m.push(ContactPoint { point_a: g.point_a, point_b: g.point_b, separation: g.distance, id: 1 });
            Some(m)
        }
        (Shape::Box { half: h1 }, Shape::Box { half: h2 }) => {
            box_box(pa, ra, *h1, pb, rb, *h2, spec)
        }
        (Shape::ConvexHull(a), Shape::ConvexHull(b)) => {
            solid_solid(&Solid::Hull(a), pa, ra, &Solid::Hull(b), pb, rb, spec)
        }
        (Shape::ConvexHull(a), Shape::Box { half }) => {
            solid_solid(&Solid::Hull(a), pa, ra, &Solid::Box(*half), pb, rb, spec)
        }
        (Shape::Box { half }, Shape::ConvexHull(b)) => {
            solid_solid(&Solid::Box(*half), pa, ra, &Solid::Hull(b), pb, rb, spec)
        }
        _ => {
            let g = gjk_epa(sa, pa, ra, sb, pb, rb);
            if g.distance > spec {
                return None;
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

pub(crate) fn closest_points_segments(p1: Vec3, q1: Vec3, p2: Vec3, q2: Vec3) -> (Vec3, Vec3) {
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
            let r_a = ea[0] * n.dot(ax_a[0]).abs()
                + ea[1] * n.dot(ax_a[1]).abs()
                + ea[2] * n.dot(ax_a[2]).abs();
            let r_b = eb[0] * n.dot(ax_b[0]).abs()
                + eb[1] * n.dot(ax_b[1]).abs()
                + eb[2] * n.dot(ax_b[2]).abs();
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
