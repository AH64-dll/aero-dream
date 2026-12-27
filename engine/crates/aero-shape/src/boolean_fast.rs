//! Fast BVH-localized CSG boolean clipping (`Union`, `Difference`, `Intersection`).
use crate::boolean::{split_poly_once, BoolOp, DVec3, Poly};
use crate::boolean_heal::{build_healed_mesh_fast, qkey, Int3Map};
use crate::bvh::{aabb_overlap, poly_bounds, PolyBvh};
use crate::mesh::ShapeMesh;

const COPLANAR_DOT: f64 = 0.9995;
const COPLANAR_DIST: f64 = 1e-5;

/// Classifies a single sub-polygon center against opposing mesh `b_polys` via `b_bvh`.
fn keep_piece(
    c: DVec3,
    n: DVec3,
    is_a: bool,
    op: BoolOp,
    other_polys: &[Poly],
    other_bvh: &PolyBvh,
    other_hits: &[u32],
) -> bool {
    // Coplanar check against local overlapping triangles of the opposing solid.
    for &oi in other_hits {
        let opoly = &other_polys[oi as usize];
        let dot = n.dot(opoly.plane.n);
        if dot.abs() > COPLANAR_DOT && opoly.plane.dist(c).abs() < COPLANAR_DIST {
            if point_in_tri(c, opoly.verts[0], opoly.verts[1], opoly.verts[2]) {
                let same_dir = dot > 0.0;
                return match (op, is_a, same_dir) {
                    (BoolOp::Union, true, true) => true,
                    (BoolOp::Union, false, true) => false,
                    (BoolOp::Union, _, false) => false,
                    (BoolOp::Difference, true, false) => true,
                    (BoolOp::Difference, _, _) => false,
                    (BoolOp::Intersection, true, true) => true,
                    (BoolOp::Intersection, _, _) => false,
                };
            }
        }
    }
    let inside = other_bvh.is_inside(c, other_polys);
    match (op, is_a) {
        (BoolOp::Union, _) => !inside,
        (BoolOp::Difference, true) => !inside,
        (BoolOp::Difference, false) => inside,
        (BoolOp::Intersection, _) => inside,
    }
}

fn point_in_tri(p: DVec3, a: DVec3, b: DVec3, c: DVec3) -> bool {
    let v0 = c.sub(a);
    let v1 = b.sub(a);
    let v2 = p.sub(a);
    let d00 = v0.dot(v0);
    let d01 = v0.dot(v1);
    let d02 = v0.dot(v2);
    let d11 = v1.dot(v1);
    let d12 = v1.dot(v2);
    let denom = d00 * d11 - d01 * d01;
    if denom.abs() < 1e-18 { return false; }
    let inv = 1.0 / denom;
    let u = (d11 * d02 - d01 * d12) * inv;
    let v = (d00 * d12 - d01 * d02) * inv;
    u >= -1e-5 && v >= -1e-5 && u + v <= 1.0 + 1e-5
}

fn poly_centroid(p: &Poly) -> DVec3 {
    let mut s = DVec3 { x: 0.0, y: 0.0, z: 0.0 };
    for &v in &p.verts { s = s.add(v); }
    s.mul(1.0 / p.verts.len() as f64)
}

/// Of one triangle. Each cut only goes through the pieces that it really meets, so there are hardly more than cuts.
const MOST_PIECES: usize = 20_000;

/// The line along which a triangle goes through the plane of a piece.
fn where_it_crosses(tri: &Poly, src: &Poly) -> Option<(DVec3, DVec3)> {
    let far: Vec<f64> = tri.verts.iter().map(|v| src.plane.dist(*v)).collect();
    if far.iter().all(|d| *d > 1e-6) || far.iter().all(|d| *d < -1e-6) {
        return None;
    }
    let mut ends: Vec<DVec3> = Vec::with_capacity(4);
    for i in 0..tri.verts.len() {
        let j = (i + 1) % tri.verts.len();
        if far[i].abs() <= 1e-6 {
            ends.push(tri.verts[i]);
        }
        if far[i].min(far[j]) < -1e-6 && far[i].max(far[j]) > 1e-6 {
            ends.push(tri.verts[i].add(tri.verts[j].sub(tri.verts[i]).mul(far[i] / (far[i] - far[j]))));
        }
    }
    let first = *ends.first()?;
    let last = ends.iter().copied().max_by(|a, b| a.sub(first).len_sq().total_cmp(&b.sub(first).len_sq()))?;
    Some((first, last))
}

/// Whether a part of the line is inside of the piece, and not only at its edge.
fn runs_through(from: DVec3, to: DVec3, piece: &Poly) -> bool {
    let (mut start, mut end) = (0.0f64, 1.0f64);
    for (i, v) in piece.verts.iter().enumerate() {
        let edge = piece.verts[(i + 1) % piece.verts.len()].sub(*v);
        // One this short points anywhere. Without it there is a cut too many at worst.
        if edge.len_sq() < 1e-10 {
            continue;
        }
        let inward = piece.plane.n.cross(edge).norm();
        let (a, b) = (inward.dot(from.sub(*v)) - 1e-6, inward.dot(to.sub(*v)) - 1e-6);
        if a < 0.0 && b < 0.0 {
            return false;
        }
        if a < 0.0 {
            start = start.max(a / (a - b));
        } else if b < 0.0 {
            end = end.min(a / (a - b));
        }
    }
    (end - start) * to.sub(from).len() > 1e-6
}

/// Clips one touching triangle against only its BVH-overlapping opposing triangle planes.
fn clip_touching_poly(
    src: &Poly,
    hits: &[u32],
    other_polys: &[Poly],
    other_bvh: &PolyBvh,
    is_a: bool,
    op: BoolOp,
    out: &mut Vec<Poly>,
    touch_flags: &mut Vec<bool>,
) {
    let mut pieces = vec![src.clone()];
    let mut next = Vec::with_capacity(8);
    for &oi in hits {
        let opoly = &other_polys[oi as usize];
        // Skip coplanar splitter planes — they don't cut `src`.
        if src.plane.n.dot(opoly.plane.n).abs() > COPLANAR_DOT { continue; }
        let Some((from, to)) = where_it_crosses(opoly, src) else { continue };
        let (omin, omax) = other_bvh.tri_bounds[oi as usize];
        next.clear();
        for piece in pieces.drain(..) {
            let (pmin, pmax) = poly_bounds(&piece);
            if !aabb_overlap(pmin, pmax, omin, omax, 1e-5) || !runs_through(from, to, &piece) {
                next.push(piece);
                continue;
            }
            let (f, b) = split_poly_once(opoly.plane, piece);
            if let Some(fp) = f { next.push(fp); }
            if let Some(bp) = b { next.push(bp); }
        }
        std::mem::swap(&mut pieces, &mut next);
        if pieces.len() > MOST_PIECES { break; }
    }
    for mut p in pieces {
        let c = poly_centroid(&p);
        if keep_piece(c, p.plane.n, is_a, op, other_polys, other_bvh, hits) {
            if matches!(op, BoolOp::Difference) && !is_a {
                p.flip();
            }
            out.push(p);
            touch_flags.push(true);
        }
    }
}

/// Classifies untouched faces in O(N) via connected-component flood-fill (1 raycast per patch).
fn emit_free_patches(
    polys: &[Poly],
    hits: &[Vec<u32>],
    other_polys: &[Poly],
    other_bvh: &PolyBvh,
    is_a: bool,
    op: BoolOp,
    out: &mut Vec<Poly>,
    touch_flags: &mut Vec<bool>,
) {
    let n = polys.len();
    let mut free_count = 0usize;
    let mut vmap = Int3Map::with_capacity(n + 16);
    let mut v_to_polys: Vec<Vec<u32>> = Vec::new();
    for i in 0..n {
        if !hits[i].is_empty() { continue; }
        free_count += 1;
        for &v in &polys[i].verts {
            let k = qkey(v);
            let vid = match vmap.get(k) {
                Some(id) => id,
                None => {
                    let nid = v_to_polys.len() as u32;
                    v_to_polys.push(Vec::new());
                    vmap.insert(k, nid);
                    nid
                }
            };
            v_to_polys[vid as usize].push(i as u32);
        }
    }
    if free_count == 0 { return; }
    let mut visited = vec![false; n];
    let mut queue = Vec::new();
    let mut comp = Vec::new();
    for start in 0..n {
        if !hits[start].is_empty() || visited[start] { continue; }
        visited[start] = true;
        queue.clear();
        comp.clear();
        queue.push(start as u32);
        while let Some(pi) = queue.pop() {
            comp.push(pi);
            for &v in &polys[pi as usize].verts {
                if let Some(vid) = vmap.get(qkey(v)) {
                    for &np in &v_to_polys[vid as usize] {
                        if !visited[np as usize] {
                            visited[np as usize] = true;
                            queue.push(np);
                        }
                    }
                }
            }
        }
        let sample = poly_centroid(&polys[comp[0] as usize]);
        let inside = other_bvh.is_inside(sample, other_polys);
        let keep = match (op, is_a) {
            (BoolOp::Union, _) => !inside,
            (BoolOp::Difference, true) => !inside,
            (BoolOp::Difference, false) => inside,
            (BoolOp::Intersection, _) => inside,
        };
        if keep {
            let flip = matches!(op, BoolOp::Difference) && !is_a;
            for &pi in &comp {
                let mut p = polys[pi as usize].clone();
                if flip { p.flip(); }
                out.push(p);
                touch_flags.push(false);
            }
        }
    }
}

/// Runs BVH-accelerated localized CSG clipping for large/curved meshes.
pub(crate) fn boolean_bvh(pa: Vec<Poly>, pb: Vec<Poly>, op: BoolOp) -> ShapeMesh {
    let bvh_a = PolyBvh::build(&pa);
    let bvh_b = PolyBvh::build(&pb);
    let mut a_hits = vec![Vec::<u32>::new(); pa.len()];
    let mut b_hits = vec![Vec::<u32>::new(); pb.len()];
    bvh_a.collect_overlaps(&bvh_b, &pa, &pb, &mut a_hits, &mut b_hits);

    let mut out_polys = Vec::with_capacity(pa.len() + pb.len());
    let mut touch_flags = Vec::with_capacity(pa.len() + pb.len());

    emit_free_patches(&pa, &a_hits, &pb, &bvh_b, true, op, &mut out_polys, &mut touch_flags);
    emit_free_patches(&pb, &b_hits, &pa, &bvh_a, false, op, &mut out_polys, &mut touch_flags);

    for (ia, hits) in a_hits.iter().enumerate() {
        if !hits.is_empty() {
            clip_touching_poly(&pa[ia], hits, &pb, &bvh_b, true, op, &mut out_polys, &mut touch_flags);
        }
    }
    for (ib, hits) in b_hits.iter().enumerate() {
        if !hits.is_empty() {
            clip_touching_poly(&pb[ib], hits, &pa, &bvh_a, false, op, &mut out_polys, &mut touch_flags);
        }
    }
    build_healed_mesh_fast(&out_polys, &touch_flags)
}
