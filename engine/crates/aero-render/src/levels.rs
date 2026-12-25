//! Coarser and coarser versions of a shape's clusters, so that things far away cost little.
//!
//! Neighbouring clusters are joined into groups. Each group is made simpler as one piece while its border stays as it
//! is, and is cut into clusters again. Clusters of one group always change together, so there are never holes between
//! fine and coarse parts of one thing.
use crate::mesh::{Cut, Shape};
use aero_math::{Aabb, Vec3, Vec4};
use std::collections::BTreeMap;

/// Clusters that are made simpler together.
const GROUP: usize = 8;

impl Shape {
    pub(crate) fn add_levels(&self, cut: &mut Cut, places: &[u32], cone_works: bool) {
        // The triangles of each cluster, by the numbers of the shape's vertices.
        let mut own: Vec<Vec<[u32; 3]>> = Vec::with_capacity(cut.clusters.len());
        for c in &cut.clusters {
            let at = |i: u32| cut.corners[(c.first_vertex + i) as usize];
            let range = c.first_triangle as usize..(c.first_triangle + c.triangles) as usize;
            own.push(cut.triangles[range].iter().map(|t| [at(t & 255), at(t >> 8 & 255), at(t >> 16 & 255)]).collect());
        }
        let mut active: Vec<usize> = (0..own.len()).collect();
        while active.len() > 1 {
            let groups = self.groups(&active, &own, places);
            // Places that more than one group uses have to stay.
            let mut user = vec![u32::MAX; self.positions.len()];
            let mut stays = vec![false; self.positions.len()];
            for (g, group) in groups.iter().enumerate() {
                for v in group.iter().flat_map(|c| own[*c].iter().flatten()) {
                    let p = places[*v as usize] as usize;
                    stays[p] |= user[p] != u32::MAX && user[p] != g as u32;
                    user[p] = g as u32;
                }
            }
            let before = active.len();
            active.clear();
            for group in groups {
                let triangles: Vec<[u32; 3]> = group.iter().flat_map(|c| own[*c].iter().copied()).collect();
                let (simple, error) = self.simplify(&triangles, triangles.len() / 2, places, &stays);
                // Not worth it: with other neighbours, in the next round, it may be.
                if simple.len() * 10 > triangles.len() * 9 {
                    active.extend(group);
                    continue;
                }
                // Never smaller than what it replaces, in size and in error, or both could be drawn at once.
                let spheres: Vec<Vec4> = group.iter().map(|c| cut.clusters[*c].own).collect();
                let around = join(&spheres);
                let error = group.iter().map(|c| cut.clusters[*c].own_error).fold(error, f32::max);
                for c in &group {
                    cut.clusters[*c].above = around;
                    cut.clusters[*c].above_error = error;
                }
                let first = cut.clusters.len();
                self.cut_into(cut, &simple, cone_works);
                for i in first..cut.clusters.len() {
                    cut.clusters[i].own = around;
                    cut.clusters[i].own_error = error;
                    active.push(i);
                    let c = cut.clusters[i];
                    let at = |i: u32| cut.corners[(c.first_vertex + i) as usize];
                    let range = c.first_triangle as usize..(c.first_triangle + c.triangles) as usize;
                    own.push(
                        cut.triangles[range].iter().map(|t| [at(t & 255), at(t >> 8 & 255), at(t >> 16 & 255)]).collect(),
                    );
                }
            }
            if active.len() >= before {
                break;
            }
        }
    }

    /// Joins clusters that touch each other the most.
    fn groups(&self, active: &[usize], own: &[Vec<[u32; 3]>], places: &[u32]) -> Vec<Vec<usize>> {
        let mut users: Vec<(u32, u32)> = Vec::new();
        for (i, c) in active.iter().enumerate() {
            users.extend(own[*c].iter().flatten().map(|v| (places[*v as usize], i as u32)));
        }
        users.sort_unstable();
        users.dedup();
        let mut shared: BTreeMap<(u32, u32), u32> = BTreeMap::new();
        for same in users.chunk_by(|a, b| a.0 == b.0) {
            for a in same {
                for b in same.iter().filter(|b| b.1 != a.1) {
                    *shared.entry((a.1, b.1)).or_insert(0) += 1;
                }
            }
        }
        let mut is_free = vec![true; active.len()];
        let mut out = Vec::new();
        for start in 0..active.len() as u32 {
            if !is_free[start as usize] {
                continue;
            }
            let mut group = vec![start];
            is_free[start as usize] = false;
            let mut touch: BTreeMap<u32, u32> = BTreeMap::new();
            while group.len() < GROUP {
                let last = group[group.len() - 1];
                for ((_, other), n) in shared.range((last, 0)..=(last, u32::MAX)) {
                    *touch.entry(*other).or_insert(0) += n;
                }
                let best = touch.iter().filter(|t| is_free[*t.0 as usize]).max_by_key(|t| (*t.1, u32::MAX - *t.0));
                // Parts that touch nothing go together with their neighbours in the list.
                let next = match best {
                    Some((next, _)) => *next,
                    None => match (start..active.len() as u32).find(|i| is_free[*i as usize]) {
                        Some(next) => next,
                        None => break,
                    },
                };
                is_free[next as usize] = false;
                group.push(next);
            }
            out.push(group.into_iter().map(|i| active[i as usize]).collect());
        }
        out
    }

    /// Removes vertices one by one, those first whose loss is seen the least. Gives how far the surface moved.
    fn simplify(&self, triangles: &[[u32; 3]], target: usize, places: &[u32], stays: &[bool]) -> (Vec<[u32; 3]>, f32) {
        // Small numbers for the places that these triangles use.
        let mut used: Vec<u32> = triangles.iter().flatten().map(|v| places[*v as usize]).collect();
        used.sort_unstable();
        used.dedup();
        let local = |v: u32| used.binary_search(&places[v as usize]).unwrap_or(0) as u32;
        let at = |p: u32| self.positions[used[p as usize] as usize];
        let stays: Vec<bool> = used.iter().map(|p| stays[*p as usize]).collect();
        // Each corner is a vertex and its place.
        let mut all: Vec<[(u32, u32); 3]> = triangles.iter().map(|t| t.map(|v| (v, local(v)))).collect();
        all.retain(|t| t[0].1 != t[1].1 && t[1].1 != t[2].1 && t[2].1 != t[0].1);

        let mut planes = vec![Planes::default(); used.len()];
        let mut edges: BTreeMap<(u32, u32), i32> = BTreeMap::new();
        for t in &all {
            let [a, b, c] = t.map(|c| at(c.1));
            let n = (b - a).cross(c - a);
            let area = n.length();
            if area > 0.0 {
                t.iter().for_each(|c| planes[c.1 as usize].add(n / area, a, area));
            }
            for i in 0..3 {
                *edges.entry((t[i].1, t[(i + 1) % 3].1)).or_insert(0) += 1;
            }
        }
        // Along an open edge, moving sideways is as bad as moving away.
        for t in &all {
            for i in 0..3 {
                let (from, to) = (t[i].1, t[(i + 1) % 3].1);
                if !edges.contains_key(&(to, from)) {
                    let (a, b, c) = (at(from), at(to), at(t[(i + 2) % 3].1));
                    let side = (b - a).cross((b - a).cross(c - a)).normalize_or(Vec3::ZERO);
                    let weight = (b - a).length_squared() * 4.0;
                    planes[from as usize].add(side, a, weight);
                    planes[to as usize].add(side, a, weight);
                }
            }
        }

        let mut worst = 0.0f64;
        for _ in 0..24 {
            if all.len() <= target {
                break;
            }
            // Triangles around each place.
            let mut around: Vec<Vec<u32>> = vec![Vec::new(); used.len()];
            for (i, t) in all.iter().enumerate() {
                t.iter().for_each(|c| around[c.1 as usize].push(i as u32));
            }
            let mut moves: Vec<(f64, u32, u32)> = Vec::new();
            for t in &all {
                for (i, j) in [(0, 1), (1, 2), (2, 0), (1, 0), (2, 1), (0, 2)] {
                    let (from, to) = (t[i], t[j]);
                    if stays[from.1 as usize] {
                        continue;
                    }
                    let [a, b] = [from.0, to.0].map(|v| self.normals[v as usize]);
                    let bend = (at(from.1).distance(at(to.1)) * (1.0 - a.dot(b)).max(0.0) * 0.25) as f64;
                    let joined = planes[from.1 as usize].with(&planes[to.1 as usize]);
                    moves.push((joined.distance_squared(at(to.1)) + bend * bend, from.1, to.1));
                }
            }
            moves.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
            let mut is_touched = vec![false; used.len()];
            let mut goes: Vec<Option<(u32, Vec<(u32, u32)>)>> = vec![None; used.len()];
            let mut left = all.len();
            // One round does the better half, so that costs are never far out of date.
            let limit = moves.get(moves.len() / 2).map_or(f64::MAX, |m| m.0.max(1e-18));
            for (cost, from, to) in moves {
                if left <= target || cost > limit {
                    break;
                }
                if is_touched[from as usize] || is_touched[to as usize] {
                    continue;
                }
                let Some((pairs, gone)) = self.try_move(from, to, &all, &around[from as usize], &at) else { continue };
                // Everything next to it waits for the next round, since its costs have changed.
                for i in &around[from as usize] {
                    all[*i as usize].iter().for_each(|c| is_touched[c.1 as usize] = true);
                }
                goes[from as usize] = Some((to, pairs));
                planes[to as usize] = planes[to as usize].with(&planes[from as usize]);
                left -= gone;
                worst = worst.max(cost);
            }
            let before = all.len();
            for corner in all.iter_mut().flatten() {
                if let Some((to, pairs)) = &goes[corner.1 as usize] {
                    let vertex = pairs.iter().find(|p| p.0 == corner.0).map_or(corner.0, |p| p.1);
                    *corner = (vertex, *to);
                }
            }
            all.retain(|t| t[0].1 != t[1].1 && t[1].1 != t[2].1 && t[2].1 != t[0].1);
            if all.len() == before {
                break;
            }
        }
        (all.into_iter().map(|t| t.map(|c| c.0)).collect(), worst.sqrt() as f32)
    }

    /// Which vertex takes the place of each one that is moved, and how many triangles vanish. `None` if a triangle
    /// would turn over, or if a seam of the texture or a sharp edge would be torn.
    #[allow(clippy::type_complexity)]
    fn try_move(
        &self,
        from: u32,
        to: u32,
        all: &[[(u32, u32); 3]],
        around: &[u32],
        at: &dyn Fn(u32) -> Vec3,
    ) -> Option<(Vec<(u32, u32)>, usize)> {
        let mut pairs: Vec<(u32, u32)> = Vec::new();
        let mut gone = 0;
        for t in around.iter().map(|i| &all[*i as usize]) {
            let own = t.iter().find(|c| c.1 == from)?;
            if let Some(other) = t.iter().find(|c| c.1 == to) {
                gone += 1;
                if !pairs.iter().any(|p| p.0 == own.0) {
                    pairs.push((own.0, other.0));
                }
            }
        }
        for t in around.iter().map(|i| &all[*i as usize]) {
            let own = t.iter().find(|c| c.1 == from)?;
            if !pairs.iter().any(|p| p.0 == own.0) {
                return None;
            }
            if t.iter().any(|c| c.1 == to) {
                continue;
            }
            let normal = |p: [Vec3; 3]| (p[1] - p[0]).cross(p[2] - p[0]);
            let (old, new) = (normal(t.map(|c| at(c.1))), normal(t.map(|c| at(if c.1 == from { to } else { c.1 }))));
            if new.dot(old) <= 0.25 * new.length() * old.length() {
                return None;
            }
        }
        (gone > 0).then_some((pairs, gone))
    }
}

/// The sum of squared distances to many planes.
#[derive(Clone, Copy, Default)]
struct Planes {
    /// xx xy xz xd yy yz yd zz zd dd
    sums: [f64; 10],
    weight: f64,
}

impl Planes {
    fn add(&mut self, normal: Vec3, point: Vec3, weight: f32) {
        let [x, y, z] = [normal.x as f64, normal.y as f64, normal.z as f64];
        let d = -(x * point.x as f64 + y * point.y as f64 + z * point.z as f64);
        let w = weight as f64;
        for (sum, v) in self.sums.iter_mut().zip([x * x, x * y, x * z, x * d, y * y, y * z, y * d, z * z, z * d, d * d]) {
            *sum += v * w;
        }
        self.weight += w;
    }

    fn with(&self, other: &Planes) -> Planes {
        let mut out = *self;
        out.sums.iter_mut().zip(other.sums).for_each(|(a, b)| *a += b);
        out.weight += other.weight;
        out
    }

    fn distance_squared(&self, p: Vec3) -> f64 {
        let [x, y, z] = [p.x as f64, p.y as f64, p.z as f64];
        let s = &self.sums;
        let sum = s[0] * x * x + s[4] * y * y + s[7] * z * z + s[9]
            + 2.0 * (s[1] * x * y + s[2] * x * z + s[3] * x + s[5] * y * z + s[6] * y + s[8] * z);
        if self.weight > 0.0 { (sum / self.weight).max(0.0) } else { 0.0 }
    }
}

/// A sphere around spheres.
fn join(all: &[Vec4]) -> Vec4 {
    let centers: Vec<Vec3> = all.iter().map(|s| s.xyz()).collect();
    let center = Aabb::of(&centers).center();
    let radius = all.iter().map(|s| s.xyz().distance(center) + s.w).fold(0.0, f32::max);
    center.extend(radius * 1.00001)
}
