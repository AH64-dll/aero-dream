//! Fills triangles into one small square of the picture, so that all of it stays in the processor's nearest memory.
use crate::paint_setup::{Edge, Tri, GRID};
use crate::wide::{Wide, LANES};

/// Pixels along a side, and how many more there are around it: lines look at their neighbours.
pub(crate) const TILE: usize = 64;
pub(crate) const APRON: usize = 2;
/// Numbers in a row: whole groups of lanes may start at its last pixel.
pub(crate) const STRIDE: usize = TILE + 2 * APRON + LANES;
pub(crate) const ROWS: usize = TILE + 2 * APRON;

/// Depth, and the triangle that is nearest at each pixel: 0 for none.
pub(crate) struct Tile {
    pub depth: [f32; STRIDE * ROWS],
    pub ids: [u32; STRIDE * ROWS],
}

impl Default for Tile {
    fn default() -> Self {
        Tile { depth: [0.0; STRIDE * ROWS], ids: [0; STRIDE * ROWS] }
    }
}

/// What an edge is at the middle of a pixel, and how it changes from one to the next, right and down.
#[inline(always)]
fn walk(edge: &Edge, [x, y]: [i32; 2]) -> [i32; 3] {
    let at = edge.a as i64 * (x * GRID + GRID / 2) as i64 + edge.b as i64 * (y * GRID + GRID / 2) as i64 + edge.c;
    // Beyond this it can't change its sign within a tile.
    const MOST: i64 = 1 << 30;
    [at.clamp(-MOST, MOST) as i32, edge.a * GRID, edge.b * GRID]
}

/// Fills one triangle. `corner` is the picture's pixel at the start of the lists, `size` how many pixels they hold.
/// Where it is at least as near as what is there it leaves its depth, and `id` if there are `ids`.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn fill<W: Wide>(t: &Tri, id: u32, depth: &mut [f32], mut ids: Option<&mut [u32]>, stride: usize, corner: [i32; 2], size: [i32; 2], lift: f32) {
    let [left, top, right, bottom] = t.bounds;
    let (x0, x1) = ((left as i32 - corner[0]).max(0), (right as i32 - corner[0]).min(size[0] - 1));
    let (y0, y1) = ((top as i32 - corner[1]).max(0), (bottom as i32 - corner[1]).min(size[1] - 1));
    if x0 > x1 || y0 > y1 {
        return;
    }
    let start = [corner[0] + x0, corner[1] + y0];
    let [e0, e1, e2] = [walk(&t.edges[0], start), walk(&t.edges[1], start), walk(&t.edges[2], start)];
    let from = |e: &[i32; 3]| W::whole_add(W::whole_all(e[0]), W::whole_mul(W::whole_all(e[1]), W::whole_from([0, 1, 2, 3, 4, 5, 6, 7])));
    // Each lane is a pixel further right, each group eight, and each row one further down.
    let (mut a0, mut b0, mut c0) = (from(&e0), from(&e1), from(&e2));
    let right = [W::whole_all(e0[1] << 3), W::whole_all(e1[1] << 3), W::whole_all(e2[1] << 3)];
    let down = [W::whole_all(e0[2]), W::whole_all(e1[2]), W::whole_all(e2[2])];
    let mut z0 = W::count().times_plus(W::all(t.depth[1]), W::all(t.depth[0] + t.depth[1] * start[0] as f32 + t.depth[2] * start[1] as f32 + lift));
    let (z_right, z_down, id) = (W::all(t.depth[1] * LANES as f32), W::all(t.depth[2]), W::whole_all(id as i32));
    let groups = ((x1 - x0) as usize) / LANES + 1;
    let mut row = y0 as usize * stride + x0 as usize;
    for _ in y0..=y1 {
        let (mut a, mut b, mut c, mut z) = (a0, b0, c0, z0);
        // The last group may end beyond the picture's edge, where nobody looks.
        for at in (row..).step_by(LANES).take(groups) {
            let inside = W::not_below(W::whole_or(W::whole_or(a, b), c));
            if W::any(inside) {
                let there = W::load(&depth[at..]);
                let wins = W::both(inside, z.at_least(there));
                W::pick(wins, z, there).store(&mut depth[at..]);
                if let Some(ids) = &mut ids {
                    W::store_whole(wins, id, &mut ids[at..]);
                }
            }
            (a, b, c) = (W::whole_add(a, right[0]), W::whole_add(b, right[1]), W::whole_add(c, right[2]));
            z = z + z_right;
        }
        (a0, b0, c0) = (W::whole_add(a0, down[0]), W::whole_add(b0, down[1]), W::whole_add(c0, down[2]));
        z0 = z0 + z_down;
        row += stride;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint_setup::place;

    #[test]
    fn tiles_together_show_the_same_as_one_large_picture() {
        let mut random = aero_math::Rng::new(9);
        const SIZE: i32 = 128;
        let mut near = vec![0.0f32; (SIZE * SIZE) as usize];
        let mut who = vec![0u32; (SIZE * SIZE) as usize];
        let mut tiles: Vec<Tile> = (0..4).map(|_| Tile::default()).collect();
        for id in 1..200u32 {
            let mut p = || [random.range(-300.0, 400.0), random.range(-300.0, 400.0), random.range(0.01, 1.0)];
            // Large ones, and small ones near each other.
            let a = p();
            let three = if id % 3 == 0 { [a, p(), p()] } else { [a.map(|v| v * 0.3), [a[0] * 0.3 + 5.0, a[1] * 0.3 + 1.0, a[2] * 0.3], [a[0] * 0.3 + 1.0, a[1] * 0.3 + 7.0, a[2] * 0.3]] };
            let Some(t) = place(three, [SIZE; 2], true, false) else { continue };
            for y in 0..SIZE {
                for x in 0..SIZE {
                    let (gx, gy) = ((x * GRID + 8) as i64, (y * GRID + 8) as i64);
                    let at = (y * SIZE + x) as usize;
                    let z = t.depth[0] + t.depth[1] * x as f32 + t.depth[2] * y as f32;
                    if t.edges.iter().all(|e| e.a as i64 * gx + e.b as i64 * gy + e.c >= 0) && z >= near[at] {
                        (near[at], who[at]) = (z, id);
                    }
                }
            }
            for (n, tile) in tiles.iter_mut().enumerate() {
                let corner = [(n as i32 % 2) * 64 - APRON as i32, (n as i32 / 2) * 64 - APRON as i32];
                fill::<crate::wide::Plain8>(&t, id, &mut tile.depth, Some(&mut tile.ids), STRIDE, corner, [ROWS as i32; 2], 0.0);
            }
        }
        let mut other = 0;
        for y in 0..SIZE as usize {
            for x in 0..SIZE as usize {
                let tile = &tiles[y / 64 * 2 + x / 64];
                let at = (y % 64 + APRON) * STRIDE + x % 64 + APRON;
                // Where two are as far away as rounding can tell, either may win.
                if tile.ids[at] != who[y * SIZE as usize + x] {
                    assert!((tile.depth[at] - near[y * SIZE as usize + x]).abs() < 1e-4, "{x} {y}");
                    other += 1;
                }
            }
        }
        assert!(other < 40, "{other} pixels differ");
    }
}
