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
    let near: Vec<[u32; 3]> = triangles.iter().map(|t| t.map(|v| used.binary_search(&attrs.places[v as usize]).unwrap_or(0) as u32)).collect();
    let at = |p: u32| attrs.positions[p as usize];
    let bounds = used.iter().fold(Aabb::EMPTY, |b, p| Aabb { min: b.min.min(at(*p)), max: b.max.max(at(*p)) });
    let longest = (bounds.max - bounds.min).max_element();
    let mut best = SimplifyOut { triangles: triangles.to_vec(), new_verts: GroupNewVerts::default(), error: 0.0, is_stuck: true, pasts: Vec::new() };
    if longest.is_nan() || longest <= 0.0 {
        return best;
    }
    let (mut least, mut most) = (1u32, 128u32);
    let mut found = None;
    while least < most {
        let cells = (least + most) / 2;
        let (goes, error) = snapped(&used, attrs, stays, bounds.min, longest / cells as f32);
        let left = near.iter().filter(|t| is_left(t.map(|i| goes[i as usize]))).count();
        if left > target {
            most = cells;
            continue;
        }
        least = cells + 1;
        if left > 0 {
            found = Some((goes, error));
        }
    }
    let Some((goes, error)) = found else { return best };
    best.error = error;
    best.triangles.clear();
    for (t, near) in triangles.iter().zip(&near) {
        let to = near.map(|i| goes[i as usize]);
        if is_left(to) {
            best.triangles.push([0, 1, 2].map(|k| alike(&ids, to[k], t[k], attrs)));
        }
    }
    // A leg that became a line is gone, and then its corners are far from all that is left. Only the farthest corner
    // counts, so the others need looking at only until something is nearer than that.
    let new: Vec<[Vec3; 3]> = best.triangles.iter().map(|t| t.map(|v| attrs.positions[v as usize])).collect();
    let balls: Vec<(Vec3, f32)> = new.iter().map(|t| {
        let middle = (t[0] + t[1] + t[2]) * (1.0 / 3.0);
        (middle, t.iter().map(|p| p.distance(middle)).fold(0.0, f32::max) * 1.0001)
    }).collect();
    let mut away = vec![0.0f32; new.len()];
    let mut far = 0.0f32;
    for p in used.iter().map(|p| at(*p)) {
        away.iter_mut().zip(&balls).for_each(|(d, b)| *d = (b.0 - p).length_squared());
        let first = away.iter().zip(0..).fold((f32::MAX, 0), |best, (d, i)| if *d < best.0 { (*d, i) } else { best }).1;
        let mut nearest = away2(p, &new[first]);
        for (i, ball) in balls.iter().enumerate() {
            if nearest <= far {
                break;
            }
            let reach = nearest.sqrt() + ball.1;
            if away[i] <= reach * reach {
                nearest = nearest.min(away2(p, &new[i]));
            }
        }
        far = far.max(nearest);
    }
    best.error = best.error.max(far.sqrt());
    best
}

fn is_left(t: [u32; 3]) -> bool {
    t[0] != t[1] && t[1] != t[2] && t[2] != t[0]
}

/// Where each of the places goes, and how far the farthest.
fn snapped(used: &[u32], attrs: &GroupAttrs<'_>, stays: &[bool], from: Vec3, cell: f32) -> (Vec<u32>, f32) {
    let at = |p: u32| attrs.positions[p as usize];
    // The places of each cell side by side. The first of them that stays, or else the one nearest to their middle, is
    // where the others go.
    let mut in_cells: Vec<([u32; 3], u32, u32)> = used.iter().zip(0..).map(|(p, i)| (((at(*p) - from) * (1.0 / cell)).to_array().map(|v| v as u32), *p, i)).collect();
    in_cells.sort_unstable();
    let mut goes = vec![0u32; used.len()];
    let mut error = 0.0f32;
    for group in in_cells.chunk_by(|a, b| a.0 == b.0) {
        let middle = group.iter().fold(Vec3::ZERO, |sum, (_, p, _)| sum + at(*p)) * (1.0 / group.len() as f32);
        let near = |p: u32| (at(p) - middle).length_squared();
        let to = group.iter().map(|(_, p, _)| *p).find(|p| stays[*p as usize]);
        let to = to.unwrap_or_else(|| group.iter().map(|(_, p, _)| *p).min_by(|a, b| near(*a).total_cmp(&near(*b))).unwrap_or(0));
        for (_, p, i) in group {
            let i = *i as usize;
            goes[i] = if stays[*p as usize] { *p } else { to };
            error = error.max(at(goes[i]).distance(at(*p)));
        }
    }
    (goes, error)
}

/// Of the vertices at a place, the one that looks most in the same direction as `like`.
fn alike(ids: &[(u32, u32)], place: u32, like: u32, attrs: &GroupAttrs<'_>) -> u32 {
    let first = ids.partition_point(|i| i.0 < place);
    let normal = attrs.normals[like as usize];
    let all = ids[first..].iter().take_while(|i| i.0 == place).map(|i| i.1);
    all.max_by(|a, b| attrs.normals[*a as usize].dot(normal).total_cmp(&attrs.normals[*b as usize].dot(normal))).unwrap_or(place)
}
