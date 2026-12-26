//! Capsule-box, convex-hull clipping, and triangle closest-point collision helpers.

use crate::collide::{ContactPoint, Manifold};
use aero_math::{Quat, Vec3};

#[derive(Clone, Copy)]
pub(crate) struct PolyBuf {
    pub pts: [(Vec3, u32); PolyBuf::MOST],
    pub len: usize,
}

impl PolyBuf {
    pub const MOST: usize = 24;

    pub fn new() -> Self { Self { pts: [(Vec3::ZERO, 0); Self::MOST], len: 0 } }
    pub fn push(&mut self, p: Vec3, id: u32) {
        if self.len < Self::MOST { self.pts[self.len] = (p, id); self.len += 1; }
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
/// The outer `None` means that the middle line cuts an edge of the box, which only the general way can solve.
#[allow(clippy::too_many_arguments)]
pub(crate) fn capsule_box(
    pc: Vec3, rc: Quat, hh: f32, r: f32,
    pb: Vec3, rb: Quat, half: Vec3, spec: f32,
) -> Option<Option<Manifold>> {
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
        return buried(p0, p1, r, half, spec).map(|m| Some(turned(m, pb, rb)));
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
        return Some(None);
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
    Some(if m.count == 0 { None } else { Some(m) })
}

/// A capsule from `p0` to `p1` whose middle line is inside a box: out through the nearest side, held at both ends.
/// In the box's space. `None` if it lies across an edge, where the way out is none of the sides.
fn buried(p0: Vec3, p1: Vec3, r: f32, half: Vec3, spec: f32) -> Option<Manifold> {
    let (mut depth, mut side, mut sign) = (f32::MAX, 0, 1.0f32);
    for ax in 0..3 {
        for s in [1.0, -1.0] {
            // The end that is deepest has the longest way.
            let out = half[ax] - (s * p0[ax]).min(s * p1[ax]);
            if out < depth {
                (depth, side, sign) = (out, ax, s);
            }
        }
    }
    let way = p1 - p0;
    for e in [Vec3::X, Vec3::Y, Vec3::Z] {
        let n = way.cross(e).normalize_or(Vec3::ZERO);
        if n == Vec3::ZERO {
            continue;
        }
        let reach = n.x.abs() * half.x + n.y.abs() * half.y + n.z.abs() * half.z;
        if reach - n.dot(p0).abs() < depth * 0.95 - 1e-4 {
            return None;
        }
    }
    // Only the part over the side can rest on it.
    let (mut from, mut to) = (0.0f32, 1.0f32);
    for ax in (0..3).filter(|ax| *ax != side && way[*ax].abs() > 1e-9) {
        let ends = [(-half[ax] - p0[ax]) / way[ax], (half[ax] - p0[ax]) / way[ax]];
        from = from.max(ends[0].min(ends[1]));
        to = to.min(ends[0].max(ends[1]));
    }
    let out = [Vec3::X, Vec3::Y, Vec3::Z][side] * sign;
    let mut m = Manifold::empty();
    m.normal = -out;
    for (t, id) in [(from, 300), (to.max(from), 301)] {
        let at = p0 + way * t;
        let over = at.dot(out) - half[side];
        if over - r <= spec {
            m.push(ContactPoint { point_a: at - out * r, point_b: at - out * over, separation: over - r, id });
        }
    }
    Some(m)
}

/// From a box's space into the world's.
fn turned(mut m: Manifold, at: Vec3, turn: Quat) -> Manifold {
    m.normal = turn * m.normal;
    for p in &mut m.points[..m.count] {
        p.point_a = at + turn * p.point_a;
        p.point_b = at + turn * p.point_b;
    }
    m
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
