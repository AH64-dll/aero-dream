//! Capsule-box, convex-hull clipping, and triangle closest-point collision helpers.

use crate::collide::{ContactPoint, Manifold};
use crate::collide_mesh::{clip_poly_plane, reduce_to_four};
use crate::hull::ConvexHull;
use aero_math::{Quat, Vec3};

#[derive(Clone, Copy)]
pub(crate) struct PolyBuf {
    pub pts: [(Vec3, u32); 16],
    pub len: usize,
}

impl PolyBuf {
    pub fn new() -> Self { Self { pts: [(Vec3::ZERO, 0); 16], len: 0 } }
    pub fn push(&mut self, p: Vec3, id: u32) {
        if self.len < 16 { self.pts[self.len] = (p, id); self.len += 1; }
    }
}

pub(crate) fn clip_poly_buf(poly: &PolyBuf, n: Vec3, offset: f32, tag: u32) -> PolyBuf {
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

/// Analytic capsule-vs-box manifold producing up to 2 stable points for flat resting limbs.
/// Avoids EPA precision breakdown on extreme size ratios (e.g. ragdoll arm on an 80 m floor).
#[allow(clippy::too_many_arguments)]
pub(crate) fn capsule_box(
    pc: Vec3, rc: Quat, hh: f32, r: f32,
    pb: Vec3, rb: Quat, half: Vec3, spec: f32,
) -> Option<Manifold> {
    let inv_rb = rb.conjugate();
    let lc = inv_rb * (pc - pb);
    let lu = inv_rb * (rc * Vec3::Y);
    let p0 = lc - lu * hh;
    let p1 = lc + lu * hh;
    let d_seg = p1 - p0;
    // If the capsule centerline enters the box interior, let caller fall back to exact GJK/EPA.
    let (mut t_en, mut t_ex) = (0.0f32, 1.0f32);
    for ax in 0..3 {
        let (o, d, h) = (p0[ax], d_seg[ax], half[ax]);
        if d.abs() < 1e-10 {
            if o < -h || o > h { t_en = 2.0; break; }
        } else {
            let inv = 1.0 / d;
            let t1 = (-h - o) * inv;
            let t2 = (h - o) * inv;
            t_en = t_en.max(t1.min(t2));
            t_ex = t_ex.min(t1.max(t2));
            if t_en > t_ex { break; }
        }
    }
    if t_en <= t_ex {
        return None;
    }
    let max_d = r + spec;

    // Helper: signed distance & outward normal from box surface to a point in box local space.
    let box_query = |p: Vec3| -> (Vec3, Vec3, f32) {
        let cl = Vec3::new(
            p.x.clamp(-half.x, half.x),
            p.y.clamp(-half.y, half.y),
            p.z.clamp(-half.z, half.z),
        );
        let diff = p - cl;
        let d2 = diff.length_squared();
        if d2 > 1e-12 {
            let d = d2.sqrt();
            (cl, diff / d, d - r)
        } else {
            let dx = half.x - p.x.abs();
            let dy = half.y - p.y.abs();
            let dz = half.z - p.z.abs();
            if dx <= dy && dx <= dz {
                let s = if p.x >= 0.0 { 1.0 } else { -1.0 };
                (Vec3::new(s * half.x, p.y, p.z), Vec3::new(s, 0.0, 0.0), -(dx + r))
            } else if dy <= dz {
                let s = if p.y >= 0.0 { 1.0 } else { -1.0 };
                (Vec3::new(p.x, s * half.y, p.z), Vec3::new(0.0, s, 0.0), -(dy + r))
            } else {
                let s = if p.z >= 0.0 { 1.0 } else { -1.0 };
                (Vec3::new(p.x, p.y, s * half.z), Vec3::new(0.0, 0.0, s), -(dz + r))
            }
        }
    };

    // Sample endpoints and minimize distance along segment against clamped box (coarse scan + refine).
    let (cl0, out0, sep0) = box_query(p0);
    let (cl1, out1, sep1) = box_query(p1);
    let ab = p1 - p0;
    let l2 = ab.length_squared();
    let mut best_t = 0.5f32;
    let mut scan_sep = f32::MAX;
    for k in 1..8 {
        let t = k as f32 * 0.125;
        let (_, _, s) = box_query(p0 + ab * t);
        if s < scan_sep {
            scan_sep = s;
            best_t = t;
        }
    }
    let mut cur_sep = scan_sep;
    for _ in 0..4 {
        let sp = p0 + ab * best_t;
        let (cl, _, _) = box_query(sp);
        let nt = if l2 > 1e-12 { ((cl - p0).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.5 };
        let (_, _, ns) = box_query(p0 + ab * nt);
        if ns < cur_sep {
            cur_sep = ns;
            best_t = nt;
        } else {
            break;
        }
    }
    let pm = p0 + ab * best_t;
    let (clm, outm, sepm) = box_query(pm);

    // Choose the deepest feature normal (pointing from capsule A toward box B = -out).
    let (mut best_sep, mut best_out) = (sep0, out0);
    if sep1 < best_sep { best_sep = sep1; best_out = out1; }
    if sepm < best_sep { best_sep = sepm; best_out = outm; }
    if best_sep > max_d - r {
        return None;
    }
    let ln = -best_out;
    let wn = rb * ln;
    let mut m = Manifold::empty();
    m.normal = wn;

    // Collect up to 2 contacts aligned with `best_out`, always keeping the deepest feature.
    let mid_is_deepest = sepm < sep0.min(sep1) - 1e-3;
    if mid_is_deepest && sepm <= spec {
        m.push(ContactPoint {
            point_a: pb + rb * (pm + ln * r),
            point_b: pb + rb * clm,
            separation: sepm,
            id: 302,
        });
        if sep0 <= sep1 && sep0 <= spec && out0.dot(best_out) > 0.75 {
            m.push(ContactPoint {
                point_a: pb + rb * (p0 + ln * r),
                point_b: pb + rb * cl0,
                separation: sep0,
                id: 300,
            });
        } else if sep1 <= spec && out1.dot(best_out) > 0.75 {
            m.push(ContactPoint {
                point_a: pb + rb * (p1 + ln * r),
                point_b: pb + rb * cl1,
                separation: sep1,
                id: 301,
            });
        }
    } else {
        let mut added = false;
        if sep0 <= spec && out0.dot(best_out) > 0.75 {
            m.push(ContactPoint {
                point_a: pb + rb * (p0 + ln * r),
                point_b: pb + rb * cl0,
                separation: sep0,
                id: 300,
            });
            added = true;
        }
        if sep1 <= spec && out1.dot(best_out) > 0.75 {
            m.push(ContactPoint {
                point_a: pb + rb * (p1 + ln * r),
                point_b: pb + rb * cl1,
                separation: sep1,
                id: 301,
            });
            added = true;
        }
        if !added && sepm <= spec {
            m.push(ContactPoint {
                point_a: pb + rb * (pm + ln * r),
                point_b: pb + rb * clm,
                separation: sepm,
                id: 302,
            });
        }
    }
    if m.count == 0 { None } else { Some(m) }
}

pub(crate) fn hull_hull_manifold(
    ha: &ConvexHull, pa: Vec3, ra: Quat,
    hb: &ConvexHull, pb: Vec3, rb: Quat,
    normal: Vec3, spec: f32,
) -> Option<Manifold> {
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
    if dot_a < 0.9 && dot_b < 0.9 { return None; }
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

/// Closest point on triangle `(a, b, c)` to query point `p`.
pub(crate) fn closest_point_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 { return a; }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 { return b; }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 { return a + ab * (d1 / (d1 - d3)); }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 { return c; }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 { return a + ac * (d2 / (d2 - d6)); }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let denom = 1.0 / (va + vb + vc);
    a + ab * (vb * denom) + ac * (vc * denom)
}
