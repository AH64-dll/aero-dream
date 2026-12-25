//! Segment, smooth ghost-vertex chain, and one-way platform 2D narrowphase helpers.

use crate::collide::{ContactPoint2D, Manifold2D};
use crate::shape::{ChainSegment2D, Shape2D};
use crate::types::rot2;
use aero_math::Vec2;

/// Smooth segment collision applying Erin Catto's ghost-vertex Voronoi normal clamping.
#[allow(clippy::too_many_arguments)]
pub(crate) fn convex_segment(
    sa: &Shape2D,
    pa: Vec2,
    ca: f32,
    ssa: f32,
    p1: Vec2,
    p2: Vec2,
    chain: Option<&ChainSegment2D>,
    one_sided: bool,
    spec: f32,
    id_base: u32,
) -> Option<Manifold2D> {
    let edge = p2 - p1;
    let len = edge.length();
    if len < 1e-6 {
        return None;
    }
    let tan = edge / len;
    let seg_n = Vec2::new(-tan.y, tan.x); // Left-hand outward normal.
    match *sa {
        Shape2D::Circle { radius } => {
            let q = closest_pt_seg(pa, p1, p2);
            let diff = pa - q;
            let dist2 = diff.length_squared();
            let max_d = radius + spec;
            if dist2 > max_d * max_d {
                return None;
            }
            if one_sided && diff.dot(seg_n) < -0.05 {
                return None;
            }
            let dist = dist2.sqrt();
            let mut n = if dist > 1e-7 { diff / dist } else { seg_n };
            if let Some(ch) = chain {
                // Clamp contact normal into the smooth cone defined by neighbor ghost segments.
                if (q - p1).length_squared() < 1e-6 {
                    let prev_n = (p1 - ch.ghost_prev).perp().normalize_or(seg_n);
                    let avg = (prev_n + seg_n).normalize_or(seg_n);
                    if n.dot(tan) < 0.0 && prev_n.dot(seg_n) > 0.1 {
                        n = avg;
                    }
                } else if (q - p2).length_squared() < 1e-6 {
                    let next_n = (ch.ghost_next - p2).perp().normalize_or(seg_n);
                    let avg = (seg_n + next_n).normalize_or(seg_n);
                    if n.dot(tan) > 0.0 && next_n.dot(seg_n) > 0.1 {
                        n = avg;
                    }
                }
            }
            // Normal points from body A (circle) toward body B (segment).
            let mut m = Manifold2D::empty();
            m.normal = -n;
            m.push(ContactPoint2D {
                point_a: pa - n * radius,
                point_b: q,
                separation: dist - radius,
                id: 800 + id_base,
            });
            Some(m)
        }
        Shape2D::Capsule { half_height, radius } => {
            let u = rot2(Vec2::Y, ca, ssa) * half_height;
            let cap = Shape2D::Circle { radius };
            let a = convex_segment(&cap, pa - u, ca, ssa, p1, p2, chain, one_sided, spec, id_base);
            let b = convex_segment(
                &cap, pa + u, ca, ssa, p1, p2, chain, one_sided, spec, id_base + 1,
            );
            match (a, b) {
                (None, None) => None,
                (Some(m), None) | (None, Some(m)) => Some(m),
                (Some(ma), Some(mb)) => {
                    let mut out = Manifold2D::empty();
                    out.normal = if ma.points[0].separation <= mb.points[0].separation {
                        ma.normal
                    } else {
                        mb.normal
                    };
                    out.push(ma.points[0]);
                    out.push(mb.points[0]);
                    Some(out)
                }
            }
        }
        Shape2D::Polygon(ref poly) => {
            let seg_off = seg_n.dot(p1);
            if one_sided && seg_n.dot(pa) - seg_off < -0.25 {
                return None;
            }
            let mut m = Manifold2D::empty();
            m.normal = -seg_n;
            let mut hits: Vec<(f32, Vec2, u32)> = Vec::new();
            for (vi, &lv) in poly.vertices.iter().enumerate() {
                let wv = pa + rot2(lv, ca, ssa);
                let proj_t = (wv - p1).dot(tan);
                if proj_t < -0.05 || proj_t > len + 0.05 {
                    continue;
                }
                let sep = seg_n.dot(wv) - seg_off;
                if sep <= spec && sep >= -0.4 {
                    hits.push((sep, wv, vi as u32));
                }
            }
            if hits.is_empty() {
                return None;
            }
            hits.sort_by(|x, y| x.0.total_cmp(&y.0));
            for (sep, wv, vi) in hits.into_iter().take(2) {
                m.push(ContactPoint2D {
                    point_a: wv,
                    point_b: wv - seg_n * sep,
                    separation: sep,
                    id: 1200 + id_base + vi,
                });
            }
            Some(m)
        }
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn convex_one_way(
    sa: &Shape2D,
    pa: Vec2,
    ca: f32,
    ssa: f32,
    a: Vec2,
    b: Vec2,
    wn: Vec2,
    spec: f32,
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
    if l2 < 1e-12 {
        return a;
    }
    a + ab * ((p - a).dot(ab) / l2).clamp(0.0, 1.0)
}

pub(crate) fn closest_seg_seg(p1: Vec2, q1: Vec2, p2: Vec2, q2: Vec2) -> (Vec2, Vec2) {
    let d1 = q1 - p1;
    let d2 = q2 - p2;
    let r = p1 - p2;
    let a = d1.dot(d1);
    let e = d2.dot(d2);
    let f = d2.dot(r);
    if a <= 1e-12 && e <= 1e-12 {
        return (p1, p2);
    }
    let (mut s, mut t) = if a <= 1e-12 {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = d1.dot(r);
        if e <= 1e-12 {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = d1.dot(d2);
            let denom = a * e - b * b;
            let s0 = if denom > 1e-12 {
                ((b * f - c * e) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let mut t0 = (b * s0 + f) / e;
            let mut s1 = s0;
            if t0 < 0.0 {
                t0 = 0.0;
                s1 = (-c / a).clamp(0.0, 1.0);
            } else if t0 > 1.0 {
                t0 = 1.0;
                s1 = ((b - c) / a).clamp(0.0, 1.0);
            }
            (s1, t0)
        }
    };
    s = s.clamp(0.0, 1.0);
    t = t.clamp(0.0, 1.0);
    (p1 + d1 * s, p2 + d2 * t)
}
