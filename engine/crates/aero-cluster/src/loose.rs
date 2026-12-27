//! Coarser versions of what the careful way leaves alone: crates, chairs and other things with hard edges or with
//! parts that only touch. All corners in one cell of a grid become one of them.
use crate::simplify_math::{away2, GroupAttrs, GroupNewVerts, SimplifyOut};
use aero_math::{Aabb, Vec3};

/// The finest grid that leaves at most `target` triangles. Places that `stays` names don't move, so that neighbours
/// still fit. How wrong it is, is how far the corner went that went farthest.
pub(crate) fn snap_group(triangles: &[[u32; 3]], target: usize, attrs: &GroupAttrs<'_>, stays: &[bool]) -> SimplifyOut {
    let mut used: Vec<u32> = triangles.iter().flatten().map(|v| attrs.places[*v as usize]).collect();
    used.sort_unstable();
    used.dedup();
    let mut ids: Vec<(u32, u32)> = triangles.iter().flatten().map(|v| (attrs.places[*v as usize], *v)).collect();
    ids.sort_unstable();
    ids.dedup();
    let at = |p: u32| attrs.positions[p as usize];
    let bounds = used.iter().fold(Aabb::EMPTY, |b, p| Aabb { min: b.min.min(at(*p)), max: b.max.max(at(*p)) });
    let longest = (bounds.max - bounds.min).max_element();
    let mut best = SimplifyOut { triangles: triangles.to_vec(), new_verts: GroupNewVerts::default(), error: 0.0, pasts: Vec::new() };
    if longest.is_nan() || longest <= 0.0 {
        return best;
    }
    let (mut least, mut most) = (1u32, 128u32);
    while least < most {
        let cells = (least + most) / 2;
        let (out, error) = snapped(triangles, &used, &ids, attrs, stays, bounds.min, longest / cells as f32);
        if out.len() > target {
            most = cells;
            continue;
        }
        least = cells + 1;
        if !out.is_empty() {
            (best.triangles, best.error) = (out, error);
        }
    }
    // A leg that became a line is gone, and then its corners are far from all that is left.
    let new: Vec<[Vec3; 3]> = best.triangles.iter().map(|t| t.map(|v| attrs.positions[v as usize])).collect();
    let far = used.iter().map(|p| new.iter().map(|t| away2(at(*p), t)).fold(f32::MAX, f32::min)).fold(0.0, f32::max);
    best.error = best.error.max(far.sqrt());
    best
}

fn snapped(triangles: &[[u32; 3]], used: &[u32], ids: &[(u32, u32)], attrs: &GroupAttrs<'_>, stays: &[bool], from: Vec3, cell: f32) -> (Vec<[u32; 3]>, f32) {
    let at = |p: u32| attrs.positions[p as usize];
    // The places of each cell side by side. The first of them that stays, or else the one nearest to their middle, is
    // where the others go.
    let mut in_cells: Vec<([u32; 3], u32)> = used.iter().map(|p| (((at(*p) - from) * (1.0 / cell)).to_array().map(|v| v as u32), *p)).collect();
    in_cells.sort_unstable();
    let mut goes = vec![0u32; used.len()];
    let mut error = 0.0f32;
    for group in in_cells.chunk_by(|a, b| a.0 == b.0) {
        let middle = group.iter().fold(Vec3::ZERO, |sum, (_, p)| sum + at(*p)) * (1.0 / group.len() as f32);
        let near = |p: u32| (at(p) - middle).length_squared();
        let to = group.iter().map(|(_, p)| *p).find(|p| stays[*p as usize]);
        let to = to.unwrap_or_else(|| group.iter().map(|(_, p)| *p).min_by(|a, b| near(*a).total_cmp(&near(*b))).unwrap_or(0));
        for (_, p) in group {
            let i = used.binary_search(p).unwrap_or(0);
            goes[i] = if stays[*p as usize] { *p } else { to };
            error = error.max(at(goes[i]).distance(at(*p)));
        }
    }
    let mut out = Vec::with_capacity(triangles.len() / 2);
    for t in triangles {
        let to = t.map(|v| goes[used.binary_search(&attrs.places[v as usize]).unwrap_or(0)]);
        if to[0] == to[1] || to[1] == to[2] || to[2] == to[0] {
            continue;
        }
        out.push([0, 1, 2].map(|k| alike(ids, to[k], t[k], attrs)));
    }
    (out, error)
}

/// Of the vertices at a place, the one that looks most in the same direction as `like`.
fn alike(ids: &[(u32, u32)], place: u32, like: u32, attrs: &GroupAttrs<'_>) -> u32 {
    let first = ids.partition_point(|i| i.0 < place);
    let normal = attrs.normals[like as usize];
    let all = ids[first..].iter().take_while(|i| i.0 == place).map(|i| i.1);
    all.max_by(|a, b| attrs.normals[*a as usize].dot(normal).total_cmp(&attrs.normals[*b as usize].dot(normal))).unwrap_or(place)
}
