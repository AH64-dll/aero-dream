//! Foliage card thinning and area-preserving widening so cards never vanish at coarse levels.
use crate::simplify_math::{GroupAttrs, GroupNewVerts, SimplifyOut};
use crate::types::{fold, Vertex};
use aero_math::{Aabb, Vec3};

/// Reduces a group of foliage card triangles by ~50% while widening kept cards to retain area.
pub(crate) fn simplify_foliage_group(
    triangles: &[[u32; 3]],
    attrs: &GroupAttrs<'_>,
    new_vert_base: u32,
) -> SimplifyOut {
    let mut new_verts = GroupNewVerts::default();
    if triangles.len() <= 2 {
        return SimplifyOut { triangles: triangles.to_vec(), new_verts, error: 0.0, is_stuck: true, pasts: Vec::new() };
    }

    // Group triangles into connected card components (by shared exact position place).
    let mut comps = find_card_components(triangles, attrs.places);
    if comps.len() <= 1 {
        return SimplifyOut { triangles: triangles.to_vec(), new_verts, error: 0.0, is_stuck: true, pasts: Vec::new() };
    }

    let mut total_area = 0.0f32;
    let mut comp_info: Vec<(Vec3, f32, usize)> = Vec::with_capacity(comps.len());
    for (ci, comp) in comps.iter().enumerate() {
        let mut bb = Aabb::EMPTY;
        let mut area = 0.0f32;
        for &ti in comp {
            let t = triangles[ti];
            let a = attrs.positions[t[0] as usize];
            let b = attrs.positions[t[1] as usize];
            let c = attrs.positions[t[2] as usize];
            bb.min = bb.min.min(a).min(b).min(c);
            bb.max = bb.max.max(a).max(b).max(c);
            area += (b - a).cross(c - a).length() * 0.5;
        }
        total_area += area;
        comp_info.push((bb.center(), area, ci));
    }

    // Deterministic spatial thinning: sort cards by Morton centroid and keep every even entry.
    let mut all_bb = Aabb::EMPTY;
    for &(c, _, _) in &comp_info {
        all_bb.min = all_bb.min.min(c);
        all_bb.max = all_bb.max.max(c);
    }
    let inv = 1.0 / (all_bb.half().max_element().max(1e-6) * 2.0);
    comp_info.sort_by_key(|&(c, _, ci)| {
        let m = (c - all_bb.min) * inv;
        (spread10(m.x) | (spread10(m.y) << 1) | (spread10(m.z) << 2), ci)
    });

    let mut kept_area = 0.0f32;
    let mut kept_comps: Vec<usize> = Vec::new();
    for (idx, &(_, area, ci)) in comp_info.iter().enumerate() {
        if idx % 2 == 0 || (kept_comps.is_empty() && idx + 1 == comp_info.len()) {
            kept_comps.push(ci);
            kept_area += area;
        }
    }
    if kept_comps.len() >= comps.len() {
        return SimplifyOut { triangles: triangles.to_vec(), new_verts, error: 0.0, is_stuck: true, pasts: Vec::new() };
    }

    // Widen surviving cards around their centroid to preserve total covered area.
    let scale = if kept_area > 1e-9 {
        (total_area / kept_area).sqrt().clamp(1.0, 2.5)
    } else {
        1.0
    };
    let has_colors = !attrs.colors.is_empty();
    let has_skin = !attrs.joints.is_empty();
    let mut out_tris = Vec::new();
    let mut max_move = 0.0f32;

    for ci in kept_comps {
        let comp = std::mem::take(&mut comps[ci]);
        let mut bb = Aabb::EMPTY;
        for &ti in &comp {
            for &v in &triangles[ti] {
                let p = attrs.positions[v as usize];
                bb.min = bb.min.min(p);
                bb.max = bb.max.max(p);
            }
        }
        let center = bb.center();
        let mut local_map: Vec<(u32, u32)> = Vec::new();
        for ti in comp {
            let t = triangles[ti];
            let mut nt = [0u32; 3];
            for k in 0..3 {
                let v = t[k];
                let mapped = if let Some(&(_, nv)) = local_map.iter().find(|&&(ov, _)| ov == v) {
                    nv
                } else {
                    let p0 = attrs.positions[v as usize];
                    let p1 = center + (p0 - center) * scale;
                    max_move = max_move.max(p1.distance(p0));
                    let n = attrs.normals[v as usize];
                    let uv = attrs.uvs[v as usize];
                    let nv = new_vert_base + new_verts.vertices.len() as u32;
                    new_verts.vertices.push(Vertex { position: p1, normal: fold(n), uv });
                    new_verts.positions.push(p1);
                    new_verts.normals.push(n);
                    new_verts.uvs.push(uv);
                    new_verts.places.push(nv);
                    new_verts.is_seam.push(false);
                    if has_colors {
                        new_verts.colors.push(attrs.colors[v as usize]);
                    }
                    if has_skin {
                        new_verts.joints.push(attrs.joints[v as usize]);
                        new_verts.weights.push(attrs.weights[v as usize]);
                    }
                    local_map.push((v, nv));
                    nv
                };
                nt[k] = mapped;
            }
            out_tris.push(nt);
        }
    }
    let err = max_move.max(all_bb.half().length() * 0.05);
    SimplifyOut { triangles: out_tris, new_verts, error: err, is_stuck: true, pasts: Vec::new() }
}

fn find_card_components(triangles: &[[u32; 3]], places: &[u32]) -> Vec<Vec<usize>> {
    let n = triangles.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }
    let mut by_place: Vec<(u32, usize)> = Vec::with_capacity(n * 3);
    for (ti, t) in triangles.iter().enumerate() {
        for &v in t {
            by_place.push((places[v as usize], ti));
        }
    }
    by_place.sort_unstable();
    for pair in by_place.windows(2) {
        if pair[0].0 == pair[1].0 {
            let a = find(&mut parent, pair[0].1);
            let b = find(&mut parent, pair[1].1);
            if a != b {
                parent[b] = a;
            }
        }
    }
    let mut tagged: Vec<(usize, usize)> = (0..n).map(|i| (find(&mut parent, i), i)).collect();
    tagged.sort_unstable();
    let mut out = Vec::new();
    let mut cur = usize::MAX;
    for (root, ti) in tagged {
        if root != cur {
            cur = root;
            out.push(Vec::new());
        }
        out.last_mut().unwrap().push(ti);
    }
    out
}

#[inline]
fn spread10(v: f32) -> u32 {
    let mut n = (v.clamp(0.0, 1.0) * 1023.0) as u32;
    n = (n | (n << 16)) & 0x0300_00ff;
    n = (n | (n << 8)) & 0x0300_f00f;
    n = (n | (n << 4)) & 0x030c_30c3;
    (n | (n << 2)) & 0x0924_9249
}
