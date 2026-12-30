//! Meshes as the plain way of drawing needs them: numbers beside each other that the processor turns and tests many at
//! a time, and a list of corners for each of a few versions, from fine to coarse.
use crate::library::Loaded;
use aero_assets::{CookedModelData, CookedPart};
use aero_cluster::{unfold, Cluster};
use aero_math::{Aabb, Vec2, Vec3, Vec4};
use std::collections::HashMap;

/// So many numbers are worked on at once. The lists have a whole number of them.
pub(crate) const LANES: usize = 8;

/// The triangles of one version.
pub(crate) struct Version {
    /// How far it is from the finest one, in the model's own units.
    pub error: f32,
    /// How many of the first vertices it uses.
    pub vertices: u32,
    /// Three for each triangle. Those that belong to something closed come first: their backs are never seen.
    pub corners: Vec<u32>,
    /// How many of the corners are of closed things.
    pub closed: u32,
}

/// One mesh of a model.
#[derive(Default)]
pub(crate) struct Lean {
    pub at: [Vec<f32>; 3],
    pub normal: [Vec<f32>; 3],
    /// Four bytes for each vertex, or nothing.
    pub tones: Vec<[u8; 4]>,
    pub uv: Vec<Vec2>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub versions: Vec<Version>,
    pub sphere: Vec4,
    /// Each side shows a picture exactly once, as on a box.
    pub is_sided: bool,
}

/// Parts of the finest version's triangles that the coarser ones have, at most.
const SHARES: [f32; 5] = [1.0, 0.55, 0.28, 0.13, 0.05];

fn clusters<'a>(m: &'a CookedModelData, part: &CookedPart) -> &'a [Cluster] {
    &m.clusters()[part.cluster_first as usize..(part.cluster_first + part.cluster_count) as usize]
}

/// The triangles for one mistake. Clusters are made so that these always fit together.
fn triangles(m: &CookedModelData, part: &CookedPart, error: f32) -> Vec<[u32; 3]> {
    let mut out = Vec::new();
    for c in clusters(m, part).iter().filter(|c| c.own_error <= error && c.above_error > error) {
        for t in 0..c.triangles {
            let packed = m.triangles()[(c.first_triangle + t) as usize];
            out.push([0, 8, 16].map(|shift| m.corners()[(c.first_vertex + (packed >> shift & 255)) as usize] - part.vertex_first));
        }
    }
    out
}

/// Sorts triangles of closed things to the front, and says how many those are. A thing is closed if each of its edges is
/// between two triangles that run along it in opposite ways.
fn sort_closed(all: &mut Vec<[u32; 3]>, place: impl Fn(u32) -> Vec3) -> usize {
    // Vertices in one place are one, whatever their normals and pictures are.
    let mut known: HashMap<[u32; 3], u32> = HashMap::new();
    let mut spot = |i: u32| {
        let next = known.len() as u32;
        // Zero has two signs.
        *known.entry(place(i).to_array().map(|v| (v + 0.0).to_bits())).or_insert(next)
    };
    let spots: Vec<[u32; 3]> = all.iter().map(|t| t.map(&mut spot)).collect();
    let mut above: Vec<u32> = (0..known.len() as u32).collect();
    fn top(above: &mut [u32], mut i: u32) -> u32 {
        while above[i as usize] != i {
            above[i as usize] = above[above[i as usize] as usize];
            i = above[i as usize];
        }
        i
    }
    let mut edges: HashMap<(u32, u32), i32> = HashMap::new();
    for t in &spots {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            if a != b {
                *edges.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
                let (a, b) = (top(&mut above, a), top(&mut above, b));
                above[a as usize] = b;
            }
        }
    }
    let mut is_open = vec![false; known.len()];
    for ((a, _), _) in edges.iter().filter(|e| *e.1 != 0) {
        is_open[top(&mut above, *a) as usize] = true;
    }
    let mut both: [Vec<[u32; 3]>; 2] = Default::default();
    for (t, s) in all.iter().zip(&spots) {
        both[is_open[top(&mut above, s[0]) as usize] as usize].push(*t);
    }
    let [mut closed, open] = both;
    let count = closed.len();
    closed.extend(open);
    *all = closed;
    count
}

impl Lean {
    pub fn new(model: &Loaded, part: &CookedPart) -> Lean {
        let m = &model.cooked;
        let own = part.vertex_first as usize..(part.vertex_first + part.vertex_count) as usize;
        let all = &m.vertices()[own.clone()];
        let room = all.len().next_multiple_of(LANES);
        let list = |get: &dyn Fn(usize) -> f32| {
            let mut out: Vec<f32> = (0..all.len()).map(get).collect();
            out.resize(room, out.last().copied().unwrap_or(0.0));
            out
        };
        let normals: Vec<Vec3> = all.iter().map(|v| unfold(v.normal)).collect();
        let axis = |v: Vec3, k: usize| v.to_array()[k];
        let of = |all: &[[u8; 4]]| if all.is_empty() { Vec::new() } else { all[own.clone()].to_vec() };
        let mut out = Lean {
            at: std::array::from_fn(|k| list(&|i| axis(all[i].position, k))),
            normal: std::array::from_fn(|k| list(&|i| axis(normals[i], k))),
            tones: of(m.colors()),
            uv: all.iter().map(|v| v.uv).collect(),
            is_sided: all.iter().all(|v| [v.uv.x, v.uv.y].iter().all(|u| *u == 0.0 || *u == 1.0)),
            ..Lean::default()
        };
        if part.skin_index != aero_assets::NONE_U32 && !m.joints().is_empty() {
            out.joints = m.joints()[own.clone()].to_vec();
            out.weights = m.weights()[own].iter().map(crate::plain_bend::weights_of).collect();
        }
        let bounds = all.iter().fold(Aabb::EMPTY, |b, v| Aabb { min: b.min.min(v.position), max: b.max.max(v.position) });
        out.sphere = if all.is_empty() { Vec4::ZERO } else { bounds.center().extend(bounds.half().length()) };
        out.versions = versions(m, part, |i| all[i as usize].position);
        out
    }

    /// The coarsest version that is no more than `error` wrong.
    pub fn version(&self, error: f32) -> usize {
        self.versions.iter().rposition(|v| v.error <= error).unwrap_or(0)
    }
}

fn versions(m: &CookedModelData, part: &CookedPart, place: impl Fn(u32) -> Vec3) -> Vec<Version> {
    let mut errors: Vec<f32> = clusters(m, part).iter().map(|c| c.own_error).collect();
    errors.sort_unstable_by(f32::total_cmp);
    errors.dedup();
    let count = |e: f32| clusters(m, part).iter().filter(|c| c.own_error <= e && c.above_error > e).map(|c| c.triangles).sum::<u32>();
    let finest = errors.first().map_or(0, |e| count(*e));
    let mut out: Vec<Version> = Vec::new();
    for share in SHARES {
        let most = (finest as f32 * share) as u32;
        let Some(error) = errors.iter().copied().find(|e| count(*e) <= most) else { break };
        let mut list = triangles(m, part, error);
        // One that saves little is worth no memory.
        if out.last().is_some_and(|v| list.len() * 3 * 5 > v.corners.len() * 4) {
            continue;
        }
        let closed = sort_closed(&mut list, &place) as u32 * 3;
        let corners: Vec<u32> = list.into_iter().flatten().collect();
        let vertices = corners.iter().max().map_or(0, |v| v + 1);
        out.push(Version { error, vertices, corners, closed });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube(open: bool) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let corners = (0..8).map(|i| Vec3::new((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2) as f32)).collect();
        let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        let count = if open { 5 } else { 6 };
        (corners, quads[..count].iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).collect())
    }

    #[test]
    fn only_what_is_closed_all_around_hides_its_back() {
        let (at, mut all) = cube(false);
        assert_eq!(sort_closed(&mut all, |i| at[i as usize]), 12);
        let (at, mut all) = cube(true);
        assert_eq!(sort_closed(&mut all, |i| at[i as usize]), 0);
        // One of each: the closed one comes first, although it was behind.
        let (mut at, mut both) = cube(true);
        let (more, whole) = cube(false);
        both.extend(whole.iter().map(|t| t.map(|i| i + 8)));
        at.extend(more.iter().map(|p| *p + Vec3::X * 5.0));
        assert_eq!(sort_closed(&mut both, |i| at[i as usize]), 12);
        assert!(both[..12].iter().flatten().all(|i| *i >= 8));
    }
}
