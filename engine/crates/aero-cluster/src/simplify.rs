//! Fast flat-array QEM edge-collapse loop with seam locking, volume preservation, and optimal placement.
use crate::simplify_math::{
    attr_col, attr_norm, attr_pos, attr_skin, attr_uv, blend_skin, partner, eval_edge_cost, pop_new_vert,
    GroupAttrs, GroupNewVerts, HeapItem, PlaceData, Planes, SimplifyOut,
};
use crate::types::{fold, Vertex};
use aero_math::Vec3;
use std::collections::BinaryHeap;

/// How much of the greatest distance counts, beside the mean of all.
const FARTHEST: f64 = 0.6;

/// Simplifies one group's triangles down toward `target`, locking `stays_places`. It stops where it would be
/// more than `limit` metres wrong. Hard edges, borders of
/// pictures and open borders move too, at a price.
pub(crate) fn simplify_group(
    triangles: &[[u32; 3]],
    target: usize,
    attrs: &GroupAttrs<'_>,
    stays_places: &[bool],
    new_vert_base: u32,
    limit: f32,
) -> SimplifyOut {
    let mut new_verts = GroupNewVerts::default();
    if triangles.is_empty() || target >= triangles.len() {
        return SimplifyOut { triangles: triangles.to_vec(), new_verts, error: 0.0, pasts: Vec::new() };
    }

    let mut used: Vec<u32> = Vec::with_capacity(triangles.len() * 3);
    for t in triangles {
        used.push(attrs.places[t[0] as usize]);
        used.push(attrs.places[t[1] as usize]);
        used.push(attrs.places[t[2] as usize]);
    }
    used.sort_unstable();
    used.dedup();
    let np = used.len();
    let find_local = |p: u32| used.binary_search(&p).unwrap_or(0) as u32;

    let has_colors = !attrs.colors.is_empty();
    let has_skin = !attrs.joints.is_empty();
    let mut places: Vec<PlaceData> = used
        .iter()
        .map(|&orig_p| PlaceData {
            past: attrs.pasts.of(orig_p, attrs.positions[orig_p as usize]),
            pos: attrs.positions[orig_p as usize],
            planes: Planes::default(),
            vol_grad: Vec3::ZERO,
            area: 0.0,
            locked: stays_places[orig_p as usize],
            seam: attrs.is_seam[orig_p as usize],
            version: 0,
        })
        .collect();

    let mut tris: Vec<[(u32, u32); 3]> = Vec::with_capacity(triangles.len());
    let mut alive = Vec::with_capacity(triangles.len());
    let mut adj: Vec<Vec<u32>> = vec![Vec::new(); np];
    let mut edge_cnt: Vec<(u32, u32)> = Vec::with_capacity(triangles.len() * 3);
    let mut total_area = 0.0f32;

    for t in triangles {
        let lp = [
            find_local(attrs.places[t[0] as usize]),
            find_local(attrs.places[t[1] as usize]),
            find_local(attrs.places[t[2] as usize]),
        ];
        if lp[0] == lp[1] || lp[1] == lp[2] || lp[2] == lp[0] {
            continue;
        }
        let ti = tris.len() as u32;
        tris.push([(t[0], lp[0]), (t[1], lp[1]), (t[2], lp[2])]);
        alive.push(true);
        let a = places[lp[0] as usize].pos;
        let b = places[lp[1] as usize].pos;
        let c = places[lp[2] as usize].pos;
        let n = (b - a).cross(c - a);
        let area2 = n.length();
        if area2 > 1e-12 && area2.is_finite() {
            let unit = n / area2;
            let tri_area = area2 * 0.5;
            total_area += tri_area;
            for &p in &lp {
                places[p as usize].planes.add(unit, a, tri_area);
                places[p as usize].area += tri_area;
            }
            places[lp[0] as usize].vol_grad += b.cross(c) * (1.0 / 6.0);
            places[lp[1] as usize].vol_grad += c.cross(a) * (1.0 / 6.0);
            places[lp[2] as usize].vol_grad += a.cross(b) * (1.0 / 6.0);
        }
        for k in 0..3 {
            let u = lp[k];
            let v = lp[(k + 1) % 3];
            adj[u as usize].push(ti);
            edge_cnt.push(if u < v { (u, v) } else { (v, u) });
        }
    }

    guard_borders(&mut edge_cnt, &mut places, &tris, &adj);
    for (pi, list) in adj.iter().enumerate() {
        if list.len() > 256 {
            places[pi].locked = true;
        }
    }

    let area_scale = total_area.max(1e-6);
    let mut heap: BinaryHeap<HeapItem> = BinaryHeap::with_capacity(np * 6);
    let mut seen_nbr: Vec<u32> = Vec::with_capacity(16);
    for p in 0..np as u32 {
        if places[p as usize].locked {
            continue;
        }
        seen_nbr.clear();
        for &ti in &adj[p as usize] {
            for c in &tris[ti as usize] {
                if c.1 != p && !seen_nbr.contains(&c.1) {
                    seen_nbr.push(c.1);
                }
            }
        }
        for &q in &seen_nbr {
            if let Some(cost) = eval_edge_cost(p, q, new_vert_base, area_scale, attrs, &new_verts, &places, &tris, &alive, &adj) {
                heap.push(HeapItem {
                    cost,
                    from: p,
                    to: q,
                    v_from: places[p as usize].version,
                    v_to: places[q as usize].version,
                    is_measured: false,
                });
            }
        }
    }

    let mut live_tris = tris.len();
    let mut worst_err2 = 0.0f64;
    let mut ring: Vec<[Vec3; 3]> = Vec::with_capacity(32);
    let mut pairs: Vec<(u32, u32)> = Vec::with_capacity(4);
    let mut moved_nbrs: Vec<u32> = Vec::with_capacity(16);

    while live_tris > target {
        let Some(item) = heap.pop() else { break };
        // All others are worse.
        if item.cost > f64::from(limit) * f64::from(limit) {
            break;
        }
        let (from, to) = (item.from, item.to);
        if from == to
            || places[from as usize].version != item.v_from
            || places[to as usize].version != item.v_to
            || places[from as usize].locked
        {
            continue;
        }
        pairs.clear();
        let mut gone = 0usize;
        for &ti in &adj[from as usize] {
            if !alive[ti as usize] {
                continue;
            }
            let t = tris[ti as usize];
            let Some(cf) = t.iter().find(|c| c.1 == from) else { continue };
            if let Some(ct) = t.iter().find(|c| c.1 == to) {
                gone += 1;
                if !pairs.iter().any(|p| p.0 == cf.0) {
                    pairs.push((cf.0, ct.0));
                }
            }
        }
        if gone == 0 {
            continue;
        }

        let mut opt_pos = places[to as usize].pos;
        let mut used_new_vert: Option<u32> = None;
        // Also try subset collapse to `from` when `to` is unlocked? Keep `to` for now; boost volume term.
        if !places[to as usize].locked
            && !places[from as usize].seam
            && !places[to as usize].seam
            && pairs.len() == 1
        {
            if let Some((proj, nid)) = try_optimal_vertex(
                from, to, pairs[0], new_vert_base, attrs, &mut new_verts, &places, has_colors, has_skin,
            ) {
                opt_pos = proj;
                used_new_vert = Some(nid);
            }
        }

        let mut valid = true;
        for &ti in &adj[from as usize] {
            if !alive[ti as usize] {
                continue;
            }
            let t = tris[ti as usize];
            let Some(cf) = t.iter().find(|c| c.1 == from) else { continue };
            if !pairs.iter().any(|p| p.0 == cf.0) {
                let Some(best) = partner(cf.0, from, to, new_vert_base, attrs, &new_verts, &tris, &alive, &adj) else {
                    valid = false;
                    break;
                };
                pairs.push((cf.0, best.0));
            }
            if !t.iter().any(|c| c.1 == to) && !tri_ok(t, from, to, opt_pos, &places) {
                valid = false;
                break;
            }
        }
        if valid && used_new_vert.is_some() {
            for &ti in &adj[to as usize] {
                if !alive[ti as usize] {
                    continue;
                }
                let t = tris[ti as usize];
                if !t.iter().any(|c| c.1 == from) && !tri_ok(t, from, to, opt_pos, &places) {
                    valid = false;
                    break;
                }
            }
        }
        if !valid {
            if used_new_vert.is_some() {
                pop_new_vert(&mut new_verts, has_colors, has_skin);
            }
            continue;
        }

        ring.clear();
        for &ti in adj[from as usize].iter().chain(&adj[to as usize]).filter(|t| alive[**t as usize]) {
            let t = tris[ti as usize];
            if !(t.iter().any(|c| c.1 == from) && t.iter().any(|c| c.1 == to)) {
                ring.push(t.map(|c| if c.1 == from || c.1 == to { opt_pos } else { places[c.1 as usize].pos }));
            }
        }
        if !item.is_measured {
            // The mean is known. What went farthest may cost more, and then others come first.
            let far = places[from as usize].past.away2(&ring, opt_pos).max(places[to as usize].past.away2(&ring, opt_pos));
            let cost = f64::from(far) * FARTHEST * FARTHEST;
            if cost > item.cost {
                if used_new_vert.is_some() {
                    pop_new_vert(&mut new_verts, has_colors, has_skin);
                }
                heap.push(HeapItem { cost, is_measured: true, ..item });
                continue;
            }
        }
        places[to as usize].past = places[to as usize].past.with(&places[from as usize].past, &ring, opt_pos);

        let mut to_adj = std::mem::take(&mut adj[to as usize]);
        let from_adj = std::mem::take(&mut adj[from as usize]);
        for &ti in &from_adj {
            if !alive[ti as usize] {
                continue;
            }
            let t = &mut tris[ti as usize];
            if t.iter().any(|c| c.1 == to) {
                alive[ti as usize] = false;
                live_tris -= 1;
                continue;
            }
            for c in t.iter_mut() {
                if c.1 == from {
                    let nid = used_new_vert.unwrap_or_else(|| {
                        pairs.iter().find(|p| p.0 == c.0).map_or(c.0, |p| p.1)
                    });
                    *c = (nid, to);
                }
            }
            to_adj.push(ti);
        }
        if let Some(nid) = used_new_vert {
            for &ti in &to_adj {
                if !alive[ti as usize] {
                    continue;
                }
                for c in &mut tris[ti as usize] {
                    if c.1 == to {
                        c.0 = nid;
                    }
                }
            }
            places[to as usize].pos = opt_pos;
        }
        adj[to as usize] = to_adj;
        let mp = places[to as usize].planes.with(places[from as usize].planes);
        let mg = places[to as usize].vol_grad + places[from as usize].vol_grad;
        let ma = places[to as usize].area + places[from as usize].area;
        places[to as usize].planes = mp;
        places[to as usize].vol_grad = mg;
        places[to as usize].area = ma;
        places[from as usize].version = places[from as usize].version.wrapping_add(1);
        places[to as usize].version = places[to as usize].version.wrapping_add(1);
        worst_err2 = worst_err2.max(item.cost);

        moved_nbrs.clear();
        for &ti in &adj[to as usize] {
            if !alive[ti as usize] {
                continue;
            }
            for c in &tris[ti as usize] {
                if c.1 != to && !moved_nbrs.contains(&c.1) {
                    moved_nbrs.push(c.1);
                }
            }
        }
        if adj[to as usize].len() > 256 {
            places[to as usize].locked = true;
            continue;
        }
        for &nb in &moved_nbrs {
            // Also try subset collapse to `from` when `to` is unlocked? Keep `to` for now; boost volume term.
        if !places[to as usize].locked {
                if let Some(c) = eval_edge_cost(to, nb, new_vert_base, area_scale, attrs, &new_verts, &places, &tris, &alive, &adj) {
                    heap.push(HeapItem {
                        cost: c,
                        from: to,
                        to: nb,
                        v_from: places[to as usize].version,
                        v_to: places[nb as usize].version,
                        is_measured: false,
                    });
                }
            }
            if !places[nb as usize].locked {
                if let Some(c) = eval_edge_cost(nb, to, new_vert_base, area_scale, attrs, &new_verts, &places, &tris, &alive, &adj) {
                    heap.push(HeapItem {
                        cost: c,
                        from: nb,
                        to,
                        v_from: places[nb as usize].version,
                        v_to: places[to as usize].version,
                        is_measured: false,
                    });
                }
            }
        }
    }

    let mut out_tris = Vec::with_capacity(live_tris);
    for (ti, &is_alive) in alive.iter().enumerate() {
        if is_alive {
            let t = tris[ti];
            out_tris.push([t[0].0, t[1].0, t[2].0]);
        }
    }
    let mut ends: Vec<(u32, u32)> = alive.iter().zip(&tris).filter(|(a, _)| **a).flat_map(|(_, t)| *t).filter(|c| places[c.1 as usize].past.count > 1).collect();
    ends.sort_unstable_by_key(|c| c.1);
    ends.dedup_by_key(|c| c.1);
    let global = |v: u32| if v >= new_vert_base { v } else { attrs.places[v as usize] };
    let pasts = ends.iter().map(|(v, p)| (global(*v), places[*p as usize].past)).collect();
    SimplifyOut { triangles: out_tris, new_verts, error: worst_err2.sqrt() as f32, pasts }
}

/// Borders of a surface may only move along themselves.
fn guard_borders(
    edge_cnt: &mut [(u32, u32)],
    places: &mut [PlaceData],
    tris: &[[(u32, u32); 3]],
    adj: &[Vec<u32>],
) {
    edge_cnt.sort_unstable();
    let mut i = 0usize;
    while i < edge_cnt.len() {
        let (u, v) = edge_cnt[i];
        let mut j = i + 1;
        while j < edge_cnt.len() && edge_cnt[j] == (u, v) {
            j += 1;
        }
        let mult = j - i;
        if mult == 1 {
            let pa = places[u as usize].pos;
            let pb = places[v as usize].pos;
            let edge = pb - pa;
            let mut side = Vec3::ZERO;
            for &ti in &adj[u as usize] {
                let t = tris[ti as usize];
                if t.iter().any(|c| c.1 == v) {
                    if let Some(c) = t.iter().find(|c| c.1 != u && c.1 != v) {
                        let pc = places[c.1 as usize].pos;
                        side = edge.cross(edge.cross(pc - pa)).normalize_or(Vec3::ZERO);
                    }
                    break;
                }
            }
            let w = edge.length_squared() * 64.0;
            places[u as usize].planes.add(side, pa, w);
            places[v as usize].planes.add(side, pa, w);
        }
        i = j;
    }
}

#[allow(clippy::too_many_arguments)]
fn try_optimal_vertex(
    from: u32,
    to: u32,
    pair: (u32, u32),
    base: u32,
    attrs: &GroupAttrs<'_>,
    nv: &mut GroupNewVerts,
    places: &[PlaceData],
    has_colors: bool,
    has_skin: bool,
) -> Option<(Vec3, u32)> {
    let mid = (places[from as usize].pos + places[to as usize].pos) * 0.5;
    let q = places[from as usize].planes.with(places[to as usize].planes);
    let cand = q.solve_optimal(mid)?;
    let edge_len = places[from as usize].pos.distance(places[to as usize].pos);
    let g = places[from as usize].vol_grad + places[to as usize].vol_grad;
    let g2 = g.length_squared();
    let pf_pos = places[from as usize].pos;
    let pt_pos = places[to as usize].pos;
    let dv = (cand - pf_pos).dot(places[from as usize].vol_grad)
        + (cand - pt_pos).dot(places[to as usize].vol_grad);
    let proj = if g2 > 1e-12 { cand - g * (dv / g2) } else { cand };
    if !proj.is_finite()
        || proj.distance(mid) > edge_len * 1.25
        || q.dist2(proj) > q.dist2(pt_pos) * 1.5 + 1e-8
    {
        return None;
    }
    let (vf, vt) = pair;
    let pf = attr_pos(vf, base, attrs, nv);
    let pt = attr_pos(vt, base, attrs, nv);
    let dft = (pt - pf).length_squared();
    let w_to = if dft > 1e-12 { ((proj - pf).dot(pt - pf) / dft).clamp(0.0, 1.0) } else { 0.5 };
    let n = (attr_norm(vf, base, attrs, nv) * (1.0 - w_to) + attr_norm(vt, base, attrs, nv) * w_to)
        .normalize_or(Vec3::Y);
    let uv = attr_uv(vf, base, attrs, nv) * (1.0 - w_to) + attr_uv(vt, base, attrs, nv) * w_to;
    let nid = base + nv.vertices.len() as u32;
    nv.vertices.push(Vertex { position: proj, normal: fold(n), uv });
    nv.positions.push(proj);
    nv.normals.push(n);
    nv.uvs.push(uv);
    nv.places.push(nid);
    nv.is_seam.push(false);
    if has_colors {
        nv.colors.push(attr_col(vf, base, attrs, nv) * (1.0 - w_to) + attr_col(vt, base, attrs, nv) * w_to);
    }
    if has_skin {
        let (ja, wa) = attr_skin(vf, base, attrs, nv);
        let (jb, wb) = attr_skin(vt, base, attrs, nv);
        let (jm, wm) = blend_skin(ja, wa, jb, wb, w_to);
        nv.joints.push(jm);
        nv.weights.push(wm);
    }
    Some((proj, nid))
}

#[inline]
fn tri_ok(t: [(u32, u32); 3], from: u32, to: u32, opt_pos: Vec3, pl: &[PlaceData]) -> bool {
    let p_old = [pl[t[0].1 as usize].pos, pl[t[1].1 as usize].pos, pl[t[2].1 as usize].pos];
    let p_new = [
        if t[0].1 == from || t[0].1 == to { opt_pos } else { p_old[0] },
        if t[1].1 == from || t[1].1 == to { opt_pos } else { p_old[1] },
        if t[2].1 == from || t[2].1 == to { opt_pos } else { p_old[2] },
    ];
    let old_n = (p_old[1] - p_old[0]).cross(p_old[2] - p_old[0]);
    let new_n = (p_new[1] - p_new[0]).cross(p_new[2] - p_new[0]);
    let denom = new_n.length() * old_n.length();
    denom > 0.0 && new_n.dot(old_n) > 0.25 * denom
}
