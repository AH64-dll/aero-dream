//! Region partitioning, boundary contour tracing, DP simplification, ear clipping, convex merge.
use crate::navmesh::{NavPoly, MAX_VERTS_PER_POLY};
use crate::voxel::{CompactHeightfield, NavConfig, NO_SPAN, SPAN_ERODED};
use aero_math::{Vec2, Vec3};
use std::collections::VecDeque;

/// Builds convex polygons with per-polygon height detail from a multi-layer `CompactHeightfield`.
/// Each floor layer is partitioned independently inside the tile's inner `(pad..pad+inner)` bounds.
pub fn extract_region_polys(
    chf: &mut CompactHeightfield,
    pad: usize,
    inner: usize,
    cfg: &NavConfig,
) -> Vec<NavPoly> {
    let max_step = (cfg.max_climb / cfg.cell_height).floor().max(0.0) as i32;
    let x_lo = pad as u16;
    let x_hi = (pad + inner) as u16;
    let z_lo = pad as u16;
    let z_hi = (pad + inner) as u16;
    let inside = |s_x: u16, s_z: u16| s_x >= x_lo && s_x < x_hi && s_z >= z_lo && s_z < z_hi;

    // 1. Deterministic flood-fill regions grouped by area, slope continuity, and vertical layer.
    let mut regions: Vec<Vec<u32>> = Vec::new();
    let mut queue = VecDeque::new();
    for si in 0..chf.spans.len() {
        let s = chf.spans[si];
        if s.region != 0 || (s.flags & SPAN_ERODED) != 0 || !inside(s.x, s.z) { continue; }
        let rid = regions.len() as u32 + 1;
        let area = s.area;
        let base_y = s.y;
        chf.spans[si].region = rid;
        queue.push_back(si as u32);
        let mut members = Vec::new();
        while let Some(u) = queue.pop_front() {
            members.push(u);
            let us = chf.spans[u as usize];
            for &nb in &us.neighbors {
                if nb == NO_SPAN { continue; }
                let ns = chf.spans[nb as usize];
                if ns.region != 0 || (ns.flags & SPAN_ERODED) != 0 || !inside(ns.x, ns.z) { continue; }
                if ns.area == area && (ns.y - base_y).abs() <= max_step {
                    chf.spans[nb as usize].region = rid;
                    queue.push_back(nb);
                }
            }
        }
        regions.push(members);
    }

    // 2. For each region, trace outer contour, simplify with Douglas-Peucker, triangulate & merge.
    let mut polys: Vec<NavPoly> = Vec::new();
    for (r_idx, members) in regions.iter().enumerate() {
        if members.len() < cfg.min_region_area.max(1) { continue; }
        let rid = r_idx as u32 + 1;
        let area = chf.spans[members[0] as usize].area;
        let detail_pts: Vec<Vec3> = members
            .iter()
            .map(|&si| {
                let s = chf.spans[si as usize];
                Vec3::new(
                    chf.origin_x + (s.x as f32 + 0.5) * chf.cell_size,
                    s.y as f32 * chf.cell_height,
                    chf.origin_z + (s.z as f32 + 0.5) * chf.cell_height,
                )
            })
            .collect();

        let contour = trace_region_contour(chf, members, rid, inside);
        if contour.len() < 3 {
            // Single-span or degenerate thin region falls back to its span quad.
            emit_span_quads(chf, members, area, &mut polys);
            continue;
        }
        let simplified = simplify_contour(&contour, cfg.max_contour_error.max(0.02));
        if simplified.len() < 3 {
            emit_span_quads(chf, members, area, &mut polys);
            continue;
        }
        let tris = ear_clip_xz(&simplified);
        if tris.is_empty() {
            emit_span_quads(chf, members, area, &mut polys);
            continue;
        }
        let merged = merge_convex_polys(&simplified, tris, MAX_VERTS_PER_POLY);
        for ring in merged {
            let mut poly = NavPoly::new(ring, area);
            // Attach height detail samples lying inside this polygon for exact ramp/terrain elevation.
            for &dp in &detail_pts {
                if poly.contains_xz(dp.xz()) {
                    poly.detail_points.push(dp);
                }
            }
            polys.push(poly);
        }
    }
    polys
}

#[derive(Clone, Copy, Debug)]
struct GridEdge {
    x0: i32,
    z0: i32,
    x1: i32,
    z1: i32,
    y: i32,
    nb_reg: u32,
}

/// Walks directed CCW boundary edges around a connected region of grid spans.
fn trace_region_contour(
    chf: &CompactHeightfield,
    members: &[u32],
    rid: u32,
    inside: impl Fn(u16, u16) -> bool,
) -> Vec<(Vec3, u32)> {
    let mut edges: Vec<GridEdge> = Vec::new();
    // Directions: 0:+X, 1:+Z, 2:-X, 3:-Z. Directed edges keep interior on the left (CCW from +Y).
    for &si in members {
        let s = chf.spans[si as usize];
        let (x, z) = (s.x as i32, s.z as i32);
        let specs = [
            (0usize, x + 1, z + 1, x + 1, z),
            (1usize, x, z + 1, x + 1, z + 1),
            (2usize, x, z, x, z + 1),
            (3usize, x + 1, z, x, z),
        ];
        for (d, x0, z0, x1, z1) in specs {
            let nb = s.neighbors[d];
            let nb_reg = if nb == NO_SPAN {
                0
            } else {
                let ns = chf.spans[nb as usize];
                if !inside(ns.x, ns.z) || (ns.flags & SPAN_ERODED) != 0 { 0 } else { ns.region }
            };
            if nb_reg != rid {
                edges.push(GridEdge { x0, z0, x1, z1, y: s.y, nb_reg });
            }
        }
    }
    if edges.is_empty() { return Vec::new(); }
    // Pick the lexicographically smallest start edge for deterministic winding.
    let mut best_start = 0usize;
    for i in 1..edges.len() {
        if (edges[i].z0, edges[i].x0) < (edges[best_start].z0, edges[best_start].x0) {
            best_start = i;
        }
    }
    let mut used = vec![false; edges.len()];
    let mut loop_pts: Vec<(Vec3, u32)> = Vec::new();
    let mut cur = best_start;
    for _ in 0..edges.len() {
        used[cur] = true;
        let e = edges[cur];
        let world_p = Vec3::new(
            chf.origin_x + e.x0 as f32 * chf.cell_size,
            e.y as f32 * chf.cell_height,
            chf.origin_z + e.z0 as f32 * chf.cell_size,
        );
        loop_pts.push((world_p, e.nb_reg));
        // Find next unused edge starting at `(e.x1, e.z1)`.
        let mut next = None;
        for (i, cand) in edges.iter().enumerate() {
            if !used[i] && cand.x0 == e.x1 && cand.z0 == e.z1 {
                next = Some(i);
                break;
            }
        }
        match next {
            Some(ni) => cur = ni,
            None => break,
        }
    }
    loop_pts
}

/// Simplifies a closed contour with Douglas-Peucker while keeping vertices where neighbor region changes.
fn simplify_contour(pts: &[(Vec3, u32)], max_err: f32) -> Vec<Vec3> {
    let n = pts.len();
    if n <= 3 { return pts.iter().map(|&(p, _)| p).collect(); }
    let mut keep = vec![false; n];
    // Always preserve portal transition corners and four extremal points.
    for i in 0..n {
        let prev_r = pts[(i + n - 1) % n].1;
        if pts[i].1 != prev_r { keep[i] = true; }
    }
    let mut kept_indices: Vec<usize> = (0..n).filter(|&i| keep[i]).collect();
    if kept_indices.len() < 3 {
        for &k in &[0, n / 3, (2 * n) / 3] { keep[k] = true; }
        kept_indices = (0..n).filter(|&i| keep[i]).collect();
    }
    for w in 0..kept_indices.len() {
        let start = kept_indices[w];
        let end = kept_indices[(w + 1) % kept_indices.len()];
        dp_cyclic(pts, start, end, max_err, &mut keep);
    }
    let out: Vec<Vec3> = (0..n).filter(|&i| keep[i]).map(|i| pts[i].0).collect();
    if out.len() >= 3 { out } else { pts.iter().map(|&(p, _)| p).collect() }
}

fn dp_cyclic(pts: &[(Vec3, u32)], start: usize, end: usize, max_err: f32, keep: &mut [bool]) {
    let n = pts.len();
    let span = (end + n - start) % n;
    if span <= 1 { return; }
    let (a, b) = (pts[start].0.xz(), pts[end].0.xz());
    let mut best_off = 0usize;
    let mut best_d = max_err;
    for off in 1..span {
        let idx = (start + off) % n;
        let d = point_seg_dist(pts[idx].0.xz(), a, b);
        if d > best_d {
            best_d = d;
            best_off = off;
        }
    }
    if best_off != 0 {
        let mid = (start + best_off) % n;
        keep[mid] = true;
        dp_cyclic(pts, start, mid, max_err, keep);
        dp_cyclic(pts, mid, end, max_err, keep);
    }
}

fn point_seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let len2 = ab.length_squared();
    let t = if len2 > 1e-10 { ((p - a).dot(ab) / len2).clamp(0.0, 1.0) } else { 0.0 };
    (p - (a + ab * t)).length()
}

/// Ear-clipping triangulation for a simple polygon in XZ.
fn ear_clip_xz(verts: &[Vec3]) -> Vec<[usize; 3]> {
    let n = verts.len();
    if n < 3 { return Vec::new(); }
    let mut area2 = 0.0f32;
    for i in 0..n {
        let (a, b) = (verts[i].xz(), verts[(i + 1) % n].xz());
        area2 += a.x * b.y - b.x * a.y;
    }
    let mut idx: Vec<usize> = if area2 >= 0.0 {
        (0..n).collect()
    } else {
        (0..n).rev().collect()
    };
    let mut tris = Vec::with_capacity(n - 2);
    let mut guard = n * n + 16;
    while idx.len() > 3 && guard > 0 {
        guard -= 1;
        let m = idx.len();
        let mut clipped = false;
        for i in 0..m {
            let (ia, ib, ic) = (idx[(i + m - 1) % m], idx[i], idx[(i + 1) % m]);
            let (a, b, c) = (verts[ia].xz(), verts[ib].xz(), verts[ic].xz());
            if (b - a).cross(c - a) <= 1e-6 { continue; }
            let mut inside = false;
            for (k, &ik) in idx.iter().enumerate() {
                if k == i || k == (i + m - 1) % m || k == (i + 1) % m { continue; }
                if point_in_tri(verts[ik].xz(), a, b, c) { inside = true; break; }
            }
            if !inside {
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
    c1 >= -1e-5 && c2 >= -1e-5 && c3 >= -1e-5
}

/// Greedily merges adjacent convex triangles into polygons of at most `max_verts`.
fn merge_convex_polys(verts: &[Vec3], tris: Vec<[usize; 3]>, max_verts: usize) -> Vec<Vec<Vec3>> {
    let mut polys: Vec<Vec<usize>> = tris.into_iter().map(|t| t.to_vec()).collect();
    let mut merged = true;
    while merged {
        merged = false;
        'outer: for i in 0..polys.len() {
            for j in (i + 1)..polys.len() {
                if polys[i].len() + polys[j].len() - 2 > max_verts { continue; }
                if let Some(combined) = try_merge_pair(verts, &polys[i], &polys[j]) {
                    polys[i] = combined;
                    polys.remove(j);
                    merged = true;
                    break 'outer;
                }
            }
        }
    }
    polys.into_iter().map(|r| r.into_iter().map(|vi| verts[vi]).collect()).collect()
}

fn try_merge_pair(verts: &[Vec3], a: &[usize], b: &[usize]) -> Option<Vec<usize>> {
    let (na, nb) = (a.len(), b.len());
    for ea in 0..na {
        let (u, v) = (a[ea], a[(ea + 1) % na]);
        for eb in 0..nb {
            if b[eb] == v && b[(eb + 1) % nb] == u {
                let mut ring = Vec::with_capacity(na + nb - 2);
                for k in 1..na { ring.push(a[(ea + k) % na]); }
                for k in 1..nb { ring.push(b[(eb + k) % nb]); }
                if is_convex_ccw(verts, &ring) { return Some(ring); }
            }
        }
    }
    None
}

fn is_convex_ccw(verts: &[Vec3], ring: &[usize]) -> bool {
    let n = ring.len();
    if n < 3 { return false; }
    for i in 0..n {
        let a = verts[ring[(i + n - 1) % n]].xz();
        let b = verts[ring[i]].xz();
        let c = verts[ring[(i + 1) % n]].xz();
        if (b - a).cross(c - b) < -1e-5 { return false; }
    }
    true
}

fn emit_span_quads(chf: &CompactHeightfield, members: &[u32], area: u8, out: &mut Vec<NavPoly>) {
    for &si in members {
        let s = chf.spans[si as usize];
        let x0 = chf.origin_x + s.x as f32 * chf.cell_size;
        let x1 = x0 + chf.cell_size;
        let z0 = chf.origin_z + s.z as f32 * chf.cell_size;
        let z1 = z0 + chf.cell_size;
        let y = s.y as f32 * chf.cell_height;
        out.push(NavPoly::new(
            vec![Vec3::new(x0, y, z0), Vec3::new(x0, y, z1), Vec3::new(x1, y, z1), Vec3::new(x1, y, z0)],
            area,
        ));
    }
}
