//! From turned vertices to triangles that a processor can fill: cut where they reach past the eye, on a grid of
//! sixteenths of a pixel, so that neighbours share every edge exactly, and sorted into the tiles that they touch.
use crate::plain_turn::{Turned, View};
use crate::plain_work::{lamp, Item, Things};
use aero_math::Vec3;

/// Steps of the grid for one pixel.
pub(crate) const GRID: i32 = 16;
/// Pixels from the middle that a corner may be away. Then all sums within a tile fit into 32 bits.
pub(crate) const FAR_OUT: f32 = 7000.0;

/// A corner with all that is mixed over a triangle.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Vert {
    pub clip: [f32; 4],
    pub at: [f32; 3],
    pub normal: [f32; 3],
    /// Its colour, and light of lamps.
    pub tone: [f32; 3],
    pub lamp: [f32; 3],
    pub uv: [f32; 2],
    /// Which of the game's surfaces it has, or 0.
    pub sheet: u32,
}

/// One corner for the processor's own painting. Lamps light the side that one sees: from behind, `is_back`, it is the
/// other one.
#[inline(always)]
pub(crate) fn glare(turned: &Turned, things: &Things, item: &Item, i: usize, is_back: bool) -> Vert {
    let instance = &things.instances[item.instance as usize];
    let lean = &things.leans[instance.mesh as usize].lean;
    let at = [turned.at[0][i], turned.at[1][i], turned.at[2][i]];
    let normal = [turned.normal[0][i], turned.normal[1][i], turned.normal[2][i]];
    let color = item.look.color.map(|c| c * c);
    let tone = match lean.tones.get(i) {
        Some(t) if item.is_raw && t[3] < 13 => [t[0], t[1], t[2]].map(|v| (v as f32 / 255.0) * (v as f32 / 255.0)),
        Some(t) => std::array::from_fn(|k| (t[k] as f32 * (1.0 / 255.0)) * (t[k] as f32 * (1.0 / 255.0)) * color[k]),
        None => color,
    };
    let lamps = &item.lamps[..if item.has_lit_pixels { 0 } else { item.lamp_count as usize }];
    let side = Vec3::from_array(normal) * if is_back { -1.0 } else { 1.0 };
    let lit = lamps.iter().fold(Vec3::ZERO, |sum, l| sum + lamp(&things.lights[*l as usize], Vec3::from_array(at), side));
    let uv = lean.uv[i];
    Vert {
        clip: [turned.clip[0][i], turned.clip[1][i], turned.clip[2][i], turned.clip[3][i]],
        at,
        normal,
        tone,
        lamp: lit.to_array(),
        uv: [uv.x * item.look.repeat.x, uv.y * item.look.repeat.y],
        sheet: lean.tones.get(i).filter(|_| !item.is_raw).map_or(0, |t| crate::surfaces::number_of(t[3])),
    }
}

impl Vert {
    fn mix(&self, other: &Vert, part: f32) -> Vert {
        let m = |a: f32, b: f32| a + (b - a) * part;
        Vert {
            clip: std::array::from_fn(|i| m(self.clip[i], other.clip[i])),
            at: std::array::from_fn(|i| m(self.at[i], other.at[i])),
            normal: std::array::from_fn(|i| m(self.normal[i], other.normal[i])),
            tone: std::array::from_fn(|i| m(self.tone[i], other.tone[i])),
            lamp: std::array::from_fn(|i| m(self.lamp[i], other.lamp[i])),
            uv: std::array::from_fn(|i| m(self.uv[i], other.uv[i])),
            sheet: self.sheet,
        }
    }
}

/// One border of a triangle: `a * x + b * y + c` isn't below 0 inside, for places on the grid.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Edge {
    pub a: i32,
    pub b: i32,
    pub c: i64,
}

/// A triangle on the screen.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Tri {
    pub edges: [Edge; 3],
    /// Depth at the middle of pixel 0,0, and how it changes from pixel to pixel to the right and down.
    pub depth: [f32; 3],
    /// Twice the area, over 1.
    pub over_area: f32,
    /// First and last pixels: left, top, right, bottom.
    pub bounds: [i16; 4],
    /// Numbers of its corners in the same shard, in the order of `edges`: each across from its edge.
    pub corners: [u32; 3],
    /// Which paint it has.
    pub paint: u32,
}

/// Places on the screen for three corners, or nothing if no middle of a pixel can be inside.
/// `keeps_backs` says that it is seen from both sides.
#[inline(always)]
pub(crate) fn place(p: [[f32; 3]; 3], size: [i32; 2], keeps_backs: bool, is_mirrored: bool) -> Option<Tri> {
    let grid = p.map(|p| [(p[0] * GRID as f32).round_ties_even() as i32, (p[1] * GRID as f32).round_ties_even() as i32]);
    let ([ax, ay], [bx, by], [cx, cy]) = (grid[0], grid[1], grid[2]);
    let area = (bx - ax) as i64 * (cy - ay) as i64 - (by - ay) as i64 * (cx - ax) as i64;
    // On a screen whose rows count downwards, fronts turn the other way round than in the world.
    if area == 0 || (area > 0) != is_mirrored && !keeps_backs {
        return None;
    }
    let floor = |v: i32| (v - GRID / 2 + GRID - 1).div_euclid(GRID);
    let ceil = |v: i32| (v - GRID / 2).div_euclid(GRID);
    let (left, right) = (floor(ax.min(bx).min(cx)).max(0), ceil(ax.max(bx).max(cx)).min(size[0] - 1));
    let (top, bottom) = (floor(ay.min(by).min(cy)).max(0), ceil(ay.max(by).max(cy)).min(size[1] - 1));
    if left > right || top > bottom {
        return None;
    }
    // All are walked around the same way.
    let order = if area > 0 { [0, 1, 2] } else { [0, 2, 1] };
    let q = order.map(|i| grid[i]);
    let edge = |i: usize| {
        let (from, to) = (q[(i + 1) % 3], q[(i + 2) % 3]);
        let (a, b) = (from[1] - to[1], to[0] - from[0]);
        // A pixel right on an edge belongs to one of the two triangles there, never to both or none.
        let own = a > 0 || a == 0 && b > 0;
        Edge { a, b, c: -(a as i64 * from[0] as i64 + b as i64 * from[1] as i64) - !own as i64 }
    };
    let edges = [edge(0), edge(1), edge(2)];
    let over_area = 1.0 / area.abs() as f32;
    let z = order.map(|i| p[i][2]);
    let slope = |of: fn(&Edge) -> i32| (0..3).map(|i| (z[i] - z[0]) as f64 * of(&edges[i]) as f64).sum::<f64>() * GRID as f64 * over_area as f64;
    let (across, down) = (slope(|e| e.a), slope(|e| e.b));
    let start = z[0] as f64 + across * (0.5 - q[0][0] as f64 / GRID as f64) + down * (0.5 - q[0][1] as f64 / GRID as f64);
    let corners = order.map(|i| i as u32);
    Some(Tri { edges, depth: [start as f32, across as f32, down as f32], over_area, bounds: [left as i16, top as i16, right as i16, bottom as i16], corners, paint: 0 })
}

/// The part of a triangle that is in front of the eye and not too far beside the picture: up to eight corners.
pub(crate) fn cut(three: [Vert; 3], view: &View) -> Vec<Vert> {
    let wide = view.size.map(|s| 2.0 * FAR_OUT * 0.9 / s);
    let planes: [[f32; 4]; 5] = [[0.0, 0.0, -1.0, 1.0], [1.0, 0.0, 0.0, wide[0]], [-1.0, 0.0, 0.0, wide[0]], [0.0, 1.0, 0.0, wide[1]], [0.0, -1.0, 0.0, wide[1]]];
    let mut all = three.to_vec();
    for plane in planes {
        let far = |v: &Vert| (0..4).map(|i| plane[i] * v.clip[i]).sum::<f32>();
        let old = std::mem::take(&mut all);
        for (i, v) in old.iter().enumerate() {
            let next = &old[(i + 1) % old.len()];
            let (here, there) = (far(v), far(next));
            if here >= 0.0 {
                all.push(*v);
            }
            if (here >= 0.0) != (there >= 0.0) {
                all.push(v.mix(next, here / (here - there)));
            }
        }
    }
    all
}

/// Where a corner is on the screen: pixels, and depth.
#[inline(always)]
pub(crate) fn on_screen(clip: &[f32; 4], view: &View) -> [f32; 3] {
    let over = 1.0 / clip[3].max(1e-9);
    [(clip[0] * over + 1.0) * 0.5 * view.size[0], (clip[1] * over + 1.0) * 0.5 * view.size[1], clip[2] * over]
}

impl Turned {
    /// Pixels and depth of a corner that is in front of the eye.
    #[inline(always)]
    pub fn spot(&self, i: usize) -> [f32; 3] {
        [self.pixel[0][i], self.pixel[1][i], self.depth[i]]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Which pixels of a small picture are inside, by the numbers themselves.
    fn covered(t: &Tri, size: i32, hits: &mut [u32]) {
        for y in 0..size {
            for x in 0..size {
                let (gx, gy) = ((x * GRID + GRID / 2) as i64, (y * GRID + GRID / 2) as i64);
                let is_inside = t.edges.iter().all(|e| e.a as i64 * gx + e.b as i64 * gy + e.c >= 0);
                let [l, u, r, b] = t.bounds.map(|v| v as i32);
                assert!(!is_inside || (l..=r).contains(&x) && (u..=b).contains(&y), "{t:?} covers {x} {y} outside of its bounds");
                hits[(y * size + x) as usize] += is_inside as u32;
            }
        }
    }

    #[test]
    fn neighbours_cover_each_pixel_once() {
        // A fan around a middle, with corners in odd places and some right on pixels.
        let mut random = aero_math::Rng::new(5);
        for _ in 0..300 {
            let size = 24;
            let mut at = |least: f32, most: f32| least + (most - least) * random.f32();
            let middle = [at(6.0, 18.0).round() + 0.5, at(6.0, 18.0), 0.5];
            let ring = [[0.5, 0.5, 0.5], [at(8.0, 16.0), 0.5, 0.5], [23.5, 0.5, 0.5], [23.5, at(8.0, 16.0), 0.5], [23.5, 23.5, 0.5], [0.5, 23.5, 0.5]];
            let mut hits = vec![0; (size * size) as usize];
            for i in 0..ring.len() {
                if let Some(t) = place([middle, ring[i], ring[(i + 1) % ring.len()]], [size; 2], true, false) {
                    covered(&t, size, &mut hits);
                }
            }
            for y in 1..23 {
                for x in 1..23 {
                    assert_eq!(hits[(y * size + x) as usize], 1, "pixel {x} {y} around {middle:?}");
                }
            }
        }
    }

    #[test]
    fn depth_is_right_at_the_corners() {
        let p = [[2.5, 3.5, 0.2], [30.5, 5.5, 0.6], [10.5, 28.5, 0.9]];
        let t = place(p, [40; 2], true, false).unwrap();
        for [x, y, z] in p {
            let got = t.depth[0] + t.depth[1] * (x - 0.5) + t.depth[2] * (y - 0.5);
            assert!((got - z).abs() < 1e-5, "{got} {z}");
        }
    }

    #[test]
    fn what_reaches_past_the_eye_is_cut() {
        let view = View { matrix: aero_math::Mat4::perspective(1.0, 1.0, 0.1), size: [100.0; 2] };
        let v = |clip| Vert { clip, ..Vert::default() };
        // One corner behind the eye makes two new ones.
        let all = cut([v([0.0, 0.0, 0.1, 2.0]), v([1.0, 0.0, 0.1, 2.0]), v([0.0, 1.0, 0.1, -1.0])], &view);
        assert_eq!(all.len(), 4);
        assert!(all.iter().all(|v| v.clip[3] >= v.clip[2] - 1e-5));
        assert!(cut([v([0.0, 0.0, 0.1, -2.0]), v([1.0, 0.0, 0.1, -2.0]), v([0.0, 1.0, 0.1, -1.0])], &view).is_empty());
    }
}
