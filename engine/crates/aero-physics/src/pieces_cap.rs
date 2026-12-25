//! Exact 2D cap triangulation with outer/hole classification, Eberly hole bridging, and ear-clipping.

use aero_math::{Vec2, Vec3};
use std::collections::BTreeMap;

/// Quantizes cut segments into closed 2D loops, bridges inner hole loops to their enclosing outer
/// contours, and ear-clips the resulting simple polygons in the plane's local `(u, v)` frame.
pub(crate) fn triangulate_cap_loops(
    segs: &[(Vec3, Vec3)],
    to_2d: impl Fn(Vec3) -> Vec2,
    eps: f32,
) -> Vec<[Vec3; 3]> {
    let q_scale = 1.0 / (eps.max(1e-5) * 4.0);
    let qkey = |p: Vec2| -> (i64, i64) {
        ((p.x * q_scale).round() as i64, (p.y * q_scale).round() as i64)
    };
    let mut nodes: Vec<(Vec3, Vec2)> = Vec::new();
    let mut map: BTreeMap<(i64, i64), u32> = BTreeMap::new();
    let mut intern = |p3: Vec3| -> u32 {
        let p2 = to_2d(p3);
        let k = qkey(p2);
        if let Some(&id) = map.get(&k) { return id; }
        let id = nodes.len() as u32;
        nodes.push((p3, p2));
        map.insert(k, id);
        id
    };
    let mut adj: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for &(a, b) in segs {
        let (ia, ib) = (intern(a), intern(b));
        if ia != ib { adj.entry(ia).or_default().push(ib); }
    }
    let mut loops: Vec<(Vec<u32>, f32)> = Vec::new();
    while let Some((&start, _)) = adj.iter().find(|(_, v)| !v.is_empty()) {
        let mut lp = vec![start];
        let mut cur = start;
        for _ in 0..nodes.len() + 2 {
            let Some(nexts) = adj.get_mut(&cur) else { break };
            let Some(nxt) = nexts.pop() else { break };
            if nxt == start { break; }
            lp.push(nxt);
            cur = nxt;
        }
        if lp.len() >= 3 {
            let area = signed_area_2d(&lp, &nodes);
            if area.abs() > 1e-9 {
                loops.push((lp, area));
            }
        }
    }
    if loops.is_empty() { return Vec::new(); }
    // Ensure the net signed area is positive so outer contours are CCW and holes are CW.
    let net_area: f32 = loops.iter().map(|(_, a)| *a).sum();
    if net_area < 0.0 {
        for (lp, a) in &mut loops {
            lp.reverse();
            *a = -*a;
        }
    }
    let mut outers: Vec<(Vec<u32>, f32)> = Vec::new();
    let mut holes: Vec<(Vec<u32>, f32, usize, f32)> = Vec::new();
    for (lp, area) in loops {
        if area > 0.0 {
            outers.push((lp, area));
        } else {
            let (ri, rx) = rightmost(&lp, &nodes);
            holes.push((lp, area, ri, rx));
        }
    }
    // Sort outers smallest-first so a hole inside nested islands attaches to its tightest shell.
    outers.sort_by(|a, b| a.1.total_cmp(&b.1));
    // Sort holes rightmost-vertex descending so bridges never intersect later holes.
    holes.sort_by(|a, b| b.3.total_cmp(&a.3));
    for (hole, _, h_ri, _) in holes {
        let h_pt = nodes[hole[h_ri] as usize].1;
        let target = outers.iter().position(|(o, _)| point_in_poly(h_pt, o, &nodes));
        if let Some(oi) = target {
            bridge_hole(&mut outers[oi].0, &hole, h_ri, &nodes);
        } else {
            // Unenclosed negative loop (e.g. open cut edge): emit as standalone CCW cap.
            let mut ccw = hole;
            ccw.reverse();
            outers.push((ccw, 1.0));
        }
    }
    let mut out = Vec::new();
    for (mut poly, _) in outers {
        ear_clip(&mut poly, &nodes, &mut out);
    }
    out
}

fn rightmost(lp: &[u32], nodes: &[(Vec3, Vec2)]) -> (usize, f32) {
    let mut best = (0usize, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for (i, &id) in lp.iter().enumerate() {
        let p = nodes[id as usize].1;
        if p.x > best.1 || (p.x == best.1 && p.y > best.2) {
            best = (i, p.x, p.y);
        }
    }
    (best.0, best.1)
}

fn point_in_poly(p: Vec2, poly: &[u32], nodes: &[(Vec3, Vec2)]) -> bool {
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let a = nodes[poly[i] as usize].1;
        let b = nodes[poly[(i + 1) % n] as usize].1;
        if (a.y > p.y) != (b.y > p.y) {
            let x_int = a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y);
            if p.x < x_int { inside = !inside; }
        }
    }
    inside
}

/// Splices a CW hole loop into its enclosing CCW outer loop along a mutually visible vertex.
fn bridge_hole(outer: &mut Vec<u32>, hole: &[u32], h_ri: usize, nodes: &[(Vec3, Vec2)]) {
    let m = nodes[hole[h_ri] as usize].1;
    let n = outer.len();
    let mut best_x = f32::INFINITY;
    let mut hit_edge = 0usize;
    let mut hit_pt = Vec2::ZERO;
    for i in 0..n {
        let a = nodes[outer[i] as usize].1;
        let b = nodes[outer[(i + 1) % n] as usize].1;
        if (a.y <= m.y && b.y >= m.y) || (b.y <= m.y && a.y >= m.y) {
            if (b.y - a.y).abs() < 1e-12 {
                if a.x >= m.x && a.x < best_x {
                    best_x = a.x; hit_edge = i; hit_pt = a;
                }
                continue;
            }
            let t = (m.y - a.y) / (b.y - a.y);
            let ix = a.x + t * (b.x - a.x);
            if ix >= m.x && ix < best_x {
                best_x = ix; hit_edge = i; hit_pt = Vec2::new(ix, m.y);
            }
        }
    }
    let a_id = outer[hit_edge];
    let b_id = outer[(hit_edge + 1) % n];
    let p_idx = if nodes[a_id as usize].1.x >= nodes[b_id as usize].1.x {
        hit_edge
    } else {
        (hit_edge + 1) % n
    };
    let p_pt = nodes[outer[p_idx] as usize].1;
    // Choose the reflex outer vertex inside triangle (m, hit_pt, p_pt) with smallest angle.
    let mut best_v = p_idx;
    let mut best_cos = -2.0f32;
    let mut found_reflex = false;
    let (ta, tb, tc) = if (hit_pt - m).cross(p_pt - m) >= 0.0 {
        (m, hit_pt, p_pt)
    } else {
        (m, p_pt, hit_pt)
    };
    for i in 0..n {
        if i == p_idx { continue; }
        let prev = nodes[outer[(i + n - 1) % n] as usize].1;
        let cur = nodes[outer[i] as usize].1;
        let next = nodes[outer[(i + 1) % n] as usize].1;
        if (cur - prev).cross(next - cur) >= 0.0 { continue; } // convex
        if !point_in_tri(cur, ta, tb, tc) { continue; }
        let d = (cur - m).normalize_or(Vec2::X);
        let c = d.x; // cos angle with +X ray
        if !found_reflex || c > best_cos {
            found_reflex = true;
            best_cos = c;
            best_v = i;
        }
    }
    // Splice: outer[0..=best_v] + hole[h_ri..] + hole[..=h_ri] + outer[best_v..]
    let mut merged = Vec::with_capacity(outer.len() + hole.len() + 2);
    merged.extend_from_slice(&outer[..=best_v]);
    for k in 0..hole.len() {
        merged.push(hole[(h_ri + k) % hole.len()]);
    }
    merged.push(hole[h_ri]);
    merged.push(outer[best_v]);
    merged.extend_from_slice(&outer[best_v + 1..]);
    *outer = merged;
}

fn signed_area_2d(lp: &[u32], nodes: &[(Vec3, Vec2)]) -> f32 {
    let mut a = 0.0f32;
    for i in 0..lp.len() {
        let p = nodes[lp[i] as usize].1;
        let q = nodes[lp[(i + 1) % lp.len()] as usize].1;
        a += p.x * q.y - q.x * p.y;
    }
    a * 0.5
}

fn ear_clip(poly: &mut Vec<u32>, nodes: &[(Vec3, Vec2)], out: &mut Vec<[Vec3; 3]>) {
    let mut guard = poly.len() * poly.len() + 8;
    while poly.len() > 3 && guard > 0 {
        guard -= 1;
        let n = poly.len();
        let mut clipped = false;
        for i in 0..n {
            let (ia, ib, ic) = (poly[(i + n - 1) % n], poly[i], poly[(i + 1) % n]);
            let (a, b, c) = (nodes[ia as usize].1, nodes[ib as usize].1, nodes[ic as usize].1);
            if (b - a).cross(c - a) <= 1e-9 { continue; }
            let empty = poly.iter().all(|&id| {
                if id == ia || id == ib || id == ic { return true; }
                !point_in_tri(nodes[id as usize].1, a, b, c)
            });
            if empty {
                let tri = [nodes[ia as usize].0, nodes[ib as usize].0, nodes[ic as usize].0];
                if (tri[1] - tri[0]).cross(tri[2] - tri[0]).length_squared() > 1e-16 {
                    out.push(tri);
                }
                poly.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped { break; }
    }
    if poly.len() == 3 {
        let tri = [nodes[poly[0] as usize].0, nodes[poly[1] as usize].0, nodes[poly[2] as usize].0];
        if (tri[1] - tri[0]).cross(tri[2] - tri[0]).length_squared() > 1e-16 {
            out.push(tri);
        }
    }
}

#[inline]
fn point_in_tri(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let c1 = (b - a).cross(p - a);
    let c2 = (c - b).cross(p - b);
    let c3 = (a - c).cross(p - c);
    c1 >= -1e-7 && c2 >= -1e-7 && c3 >= -1e-7
}
