//! 2D polygon ear-clipping triangulation with multiple-hole bridge merging.
use aero_math::Vec2;

/// Signed area (`> 0` for counter-clockwise winding).
pub fn polygon_area2d(pts: &[Vec2]) -> f32 {
    let n = pts.len();
    if n < 3 { return 0.0; }
    let mut sum = 0.0f32;
    for i in 0..n {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        sum += a.x * b.y - b.x * a.y;
    }
    sum * 0.5
}

/// Triangulates a simple CCW outer ring with zero or more interior holes.
/// Returns `(combined_vertices, triangle_indices)`.
pub fn triangulate_with_holes(outer: &[Vec2], holes: &[&[Vec2]]) -> (Vec<Vec2>, Vec<[usize; 3]>) {
    if outer.len() < 3 { return (Vec::new(), Vec::new()); }
    let mut ring: Vec<Vec2> = if polygon_area2d(outer) >= 0.0 {
        outer.to_vec()
    } else {
        outer.iter().copied().rev().collect()
    };
    // Sort holes descending by rightmost X so bridge rays only intersect already-merged outer edges.
    let mut sorted_holes: Vec<Vec<Vec2>> = holes
        .iter()
        .filter(|h| h.len() >= 3)
        .map(|h| {
            if polygon_area2d(h) <= 0.0 { h.to_vec() } else { h.iter().copied().rev().collect() }
        })
        .collect();
    sorted_holes.sort_by(|a, b| {
        let ax = a.iter().map(|p| p.x).fold(f32::MIN, f32::max);
        let bx = b.iter().map(|p| p.x).fold(f32::MIN, f32::max);
        bx.partial_cmp(&ax).unwrap_or(std::cmp::Ordering::Equal)
    });

    for hole in sorted_holes {
        let (mut m_idx, mut mx) = (0usize, hole[0].x);
        for (i, p) in hole.iter().enumerate() {
            if p.x > mx { mx = p.x; m_idx = i; }
        }
        let m = hole[m_idx];
        let bridge = find_bridge_vertex(&ring, m);
        let mut combined = Vec::with_capacity(ring.len() + hole.len() + 2);
        for &p in &ring[..=bridge] { combined.push(p); }
        for k in 0..=hole.len() { combined.push(hole[(m_idx + k) % hole.len()]); }
        for &p in &ring[bridge..] { combined.push(p); }
        ring = combined;
    }
    let tris = ear_clip(&ring);
    (ring, tris)
}

fn find_bridge_vertex(outer: &[Vec2], m: Vec2) -> usize {
    let n = outer.len();
    let mut best_x = f32::MAX;
    let mut best_seg = 0usize;
    let mut hit_pt = outer[0];
    for i in 0..n {
        let (a, b) = (outer[i], outer[(i + 1) % n]);
        if (a.y <= m.y && b.y >= m.y) || (b.y <= m.y && a.y >= m.y) {
            if (b.y - a.y).abs() < 1e-8 { continue; }
            let t = (m.y - a.y) / (b.y - a.y);
            let x = a.x + (b.x - a.x) * t;
            if x >= m.x - 1e-6 && x < best_x {
                best_x = x;
                best_seg = i;
                hit_pt = Vec2::new(x, m.y);
            }
        }
    }
    let p_a = outer[best_seg];
    let p_b = outer[(best_seg + 1) % n];
    let mut cand = if p_a.x >= p_b.x { best_seg } else { (best_seg + 1) % n };
    let p_cand = outer[cand];
    let mut best_cos = -2.0f32;
    let mut picked = cand;
    for (i, &q) in outer.iter().enumerate() {
        if i == cand || q.x < m.x { continue; }
        if point_in_tri(q, m, hit_pt, p_cand) {
            let d = (q - m).normalize_or(Vec2::X);
            if d.x > best_cos {
                best_cos = d.x;
                picked = i;
            }
        }
    }
    cand = picked;
    cand
}

fn ear_clip(verts: &[Vec2]) -> Vec<[usize; 3]> {
    let n = verts.len();
    if n < 3 { return Vec::new(); }
    let mut idx: Vec<usize> = (0..n).collect();
    let mut tris = Vec::with_capacity(n.saturating_sub(2));
    let mut guard = n * n + 32;
    while idx.len() > 3 && guard > 0 {
        guard -= 1;
        let m = idx.len();
        let mut clipped = false;
        for i in 0..m {
            let (ia, ib, ic) = (idx[(i + m - 1) % m], idx[i], idx[(i + 1) % m]);
            let (a, b, c) = (verts[ia], verts[ib], verts[ic]);
            let cross = (b - a).cross(c - a);
            if cross <= 1e-7 { continue; }
            let mut has_inside = false;
            for (k, &ik) in idx.iter().enumerate() {
                if k == i || k == (i + m - 1) % m || k == (i + 1) % m { continue; }
                let q = verts[ik];
                if (q - a).length_squared() < 1e-10
                    || (q - b).length_squared() < 1e-10
                    || (q - c).length_squared() < 1e-10
                {
                    continue;
                }
                if point_in_tri(q, a, b, c) { has_inside = true; break; }
            }
            if !has_inside {
                tris.push([ia, ib, ic]);
                idx.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped { break; }
    }
    if idx.len() == 3 {
        tris.push([idx[0], idx[1], idx[2]]);
    }
    tris
}

fn point_in_tri(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let c1 = (b - a).cross(p - a);
    let c2 = (c - b).cross(p - b);
    let c3 = (a - c).cross(p - c);
    c1 >= -1e-6 && c2 >= -1e-6 && c3 >= -1e-6
}
