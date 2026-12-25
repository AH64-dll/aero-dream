//! Triangles of still things that a box says nothing about, such as hills, stairs and arches.
use aero_math::{Aabb, Quat, Vec3};
use std::collections::BTreeMap;
use std::sync::Arc;

/// A shape as it looks, in its own space.
pub struct Solid {
    pub bounds: Aabb,
    pub positions: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
    /// Bodies of the shape 0 are solid as it looks, and not as its box.
    pub is_exact: bool,
}

/// Gives the shape with a name, as it is for physics.
pub type Solids = Box<dyn FnMut(&str) -> Option<Arc<Solid>>>;

/// One thing in the world, with its triangles sorted by the tiles that they touch.
pub(crate) struct Ground {
    /// Of its shape and its place. Another number is another ground.
    pub key: u64,
    pub bounds: Aabb,
    corners: Vec<Vec3>,
    triangles: Vec<[u32; 3]>,
    tiles: BTreeMap<(i32, i32), Vec<u32>>,
}

/// So many tiles on a side at most, for one triangle. A larger one is in the list of all tiles.
const MOST_TILES: i32 = 40;
const EVERYWHERE: (i32, i32) = (i32::MIN, i32::MIN);

impl Ground {
    /// `pad` is how far around a tile its walls still matter.
    pub fn new(solid: &Solid, key: u64, at: (Vec3, Quat, Vec3), tile: f32, pad: f32) -> Ground {
        let (position, rotation, scale) = at;
        let corners: Vec<Vec3> = solid.positions.iter().map(|p| position + rotation * (*p * scale)).collect();
        // Turned inside out, what was up would be down.
        let flips = scale.x * scale.y * scale.z < 0.0;
        let is_whole = |t: &&[u32; 3]| t.iter().all(|i| corners.get(*i as usize).is_some_and(|p| p.is_finite()));
        let triangles: Vec<[u32; 3]> =
            solid.triangles.iter().filter(is_whole).map(|&[a, b, c]| if flips { [a, c, b] } else { [a, b, c] }).collect();
        let mut tiles: BTreeMap<(i32, i32), Vec<u32>> = BTreeMap::new();
        let number = |v: f32| (v / tile).floor() as i32;
        for (i, t) in triangles.iter().enumerate() {
            let [a, b, c] = t.map(|i| corners[i as usize]);
            let (low, high) = (a.min(b).min(c), a.max(b).max(c));
            let (x0, x1) = (number(low.x - pad), number(high.x + pad));
            let (z0, z1) = (number(low.z - pad), number(high.z + pad));
            if x1.saturating_sub(x0) > MOST_TILES || z1.saturating_sub(z0) > MOST_TILES {
                tiles.entry(EVERYWHERE).or_default().push(i as u32);
                continue;
            }
            for z in z0..=z1 {
                for x in x0..=x1 {
                    tiles.entry((x, z)).or_default().push(i as u32);
                }
            }
        }
        Ground { key, bounds: Aabb::of(&corners), corners, triangles, tiles }
    }

    /// Adds what matters for one tile.
    pub fn put(&self, tile: (i32, i32), corners: &mut Vec<Vec3>, indices: &mut Vec<u32>, areas: &mut Vec<u8>) {
        for i in [tile, EVERYWHERE].iter().filter_map(|t| self.tiles.get(t)).flatten() {
            let base = corners.len() as u32;
            corners.extend(self.triangles[*i as usize].map(|c| self.corners[c as usize]));
            indices.extend([base, base + 1, base + 2]);
            areas.push(0);
        }
    }

    /// Whether something of it is between the two points.
    pub fn blocks(&self, from: Vec3, to: Vec3) -> bool {
        let way = to - from;
        self.triangles.iter().any(|t| {
            let [a, b, c] = t.map(|i| self.corners[i as usize]);
            let (e1, e2) = (b - a, c - a);
            let p = way.cross(e2);
            let det = e1.dot(p);
            if det.abs() < 1e-9 {
                return false;
            }
            let s = (from - a) / det;
            let u = s.dot(p);
            let q = s.cross(e1);
            let (v, far) = (way.dot(q), e2.dot(q));
            u >= 0.0 && v >= 0.0 && u + v <= 1.0 && (0.001..0.999).contains(&far)
        })
    }
}
