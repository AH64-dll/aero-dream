//! Smooths the steps along edges. Whoever fills triangles knows exactly where each edge goes through a pixel, so no
//! pixel has to be looked at twice, and nothing inside of a surface gets blurred. After Emil Persson's GBAA.
use crate::paint::Shard;
use crate::paint_setup::{Tri, GRID};
use crate::paint_tile::{Tile, APRON, STRIDE, TILE};
use aero_gpu::Slice;
use aero_jobs::Pool;

/// For each pixel of a tile which neighbour it takes some colour from, and how much: two bits and six bits.
pub(crate) type Mixes = [u8; TILE * TILE];

const LEFT: u8 = 0;
const RIGHT: u8 = 1;
const ABOVE: u8 = 2;
const BELOW: u8 = 3;
/// All of a neighbour's colour. A pixel never takes more than half.
const WHOLE: f32 = 126.0;

/// Where the border of `tri` crosses the way from a pixel inside to its neighbour outside, from 0 to 1. Nothing if that
/// edge goes more along this way than across it: then the other two neighbours tell more.
#[inline(always)]
fn crossing(tri: &Tri, [x, y]: [i32; 2], [dx, dy]: [i32; 2]) -> Option<f32> {
    let (gx, gy) = ((x * GRID + GRID / 2) as i64, (y * GRID + GRID / 2) as i64);
    let mut nearest: Option<f32> = None;
    for e in &tri.edges {
        let here = e.a as i64 * gx + e.b as i64 * gy + e.c;
        let step = (e.a * dx + e.b * dy) as i64 * GRID as i64;
        if here + step >= 0 || here < 0 {
            continue;
        }
        let t = here as f32 / -(step as f32);
        if nearest.is_none_or(|n| t < n) {
            let across = if dx != 0 { e.b.abs() > e.a.abs() } else { e.a.abs() >= e.b.abs() };
            if across {
                return None;
            }
            nearest = Some(t);
        }
    }
    nearest
}

/// Finds the edges of a tile whose first pixel on the screen is `origin`.
#[inline(always)]
pub(crate) fn find(tile: &Tile, color: &[Vec<f32>; 3], shards: &[&Shard], origin: [i32; 2], [w, h]: [usize; 2], screen: [usize; 2], out: &mut Mixes) {
    out.fill(0);
    let of_id = |id: u32| &shards[(id >> 28) as usize].tris[((id & 0xfff_ffff) - 1) as usize];
    let mut put = |x: i32, y: i32, side: u8, much: f32| {
        if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
            let to = &mut out[y as usize * TILE + x as usize];
            let much = (much * WHOLE) as u8;
            if much > *to >> 2 {
                *to = much << 2 | side;
            }
        }
    };
    // Each pixel with the one to its right and the one below, from the ones that belong to the tiles before.
    for y in -1..h as i32 {
        let row = (y + APRON as i32) as usize * STRIDE;
        // Most of the picture lies inside of triangles, and eight pixels are asked as fast as one.
        let (mut asked, mut same) = (-1, -1);
        for x in -1..w as i32 {
            let at = row + (x + APRON as i32) as usize;
            if x == asked {
                let near: &[u32; 9] = tile.ids[at..at + 9].try_into().unwrap();
                let below: &[u32; 8] = tile.ids[at + STRIDE..at + STRIDE + 8].try_into().unwrap();
                asked = x + 8;
                if (0..8).fold(0, |all, i| all | (near[i] ^ near[i + 1]) | (near[i] ^ below[i])) == 0 {
                    same = asked;
                }
            }
            if x < same {
                continue;
            }
            let id = tile.ids[at];
            let (right, below) = (tile.ids[at + 1], tile.ids[at + STRIDE]);
            if id == right && id == below {
                continue;
            }
            let is_inside = x >= 0 && y >= 0 && x + 1 < w as i32 && y + 1 < h as i32;
            for (other, off, way, sides) in [(right, 1, [1, 0], [RIGHT, LEFT]), (below, STRIDE, [0, 1], [BELOW, ABOVE])] {
                if other == id {
                    continue;
                }
                if is_inside {
                    // Neighbours that look the same need no work. Most triangles of a smooth thing do.
                    let (mut off_by, mut sum) = (0.0, 1e-4);
                    for c in color {
                        off_by += (c[at] - c[at + off]).abs();
                        sum += c[at] + c[at + off];
                    }
                    if off_by < sum * 0.04 {
                        continue;
                    }
                }
                let place = [origin[0] + x, origin[1] + y];
                let beyond = [place[0] + way[0], place[1] + way[1]];
                if place[0] < 0 || place[1] < 0 || beyond[0] as usize >= screen[0] || beyond[1] as usize >= screen[1] {
                    continue;
                }
                // The nearer one has the edge.
                if tile.depth[at] >= tile.depth[at + off] {
                    let Some(t) = crossing(of_id(id), place, way) else { continue };
                    if t < 0.5 {
                        put(x, y, sides[0], 0.5 - t);
                    } else {
                        put(x + way[0], y + way[1], sides[1], t - 0.5);
                    }
                } else {
                    let Some(t) = crossing(of_id(other), beyond, way.map(|v| -v)) else { continue };
                    if t < 0.5 {
                        put(x + way[0], y + way[1], sides[1], 0.5 - t);
                    } else {
                        put(x, y, sides[0], t - 0.5);
                    }
                }
            }
        }
    }
}

/// Copies a finished picture and mixes its pixels as `find` has said.
pub(crate) fn smooth(pool: &Pool, from: &Slice, mixes: &Slice, to: &Slice, [w, h]: [usize; 2]) {
    pool.run(h, 24, &|rows| {
        let (first, last) = (rows.start.saturating_sub(1), (rows.end + 1).min(h));
        let (mut all, mut ways) = (vec![0u32; (last - first) * w], vec![0u8; w]);
        from.read((first * w * 4) as u64, &mut all);
        let mut out = vec![0u32; w];
        for y in rows {
            mixes.read((y * w) as u64, &mut ways);
            mix_row(&all, w, (y - first) * w, &ways, &mut out);
            to.write((y * w * 4) as u64, &out);
        }
    });
}

fn mix_row(all: &[u32], w: usize, start: usize, ways: &[u8], out: &mut [u32]) {
    out.copy_from_slice(&all[start..start + w]);
    for (block, some) in ways.chunks(8).enumerate() {
        if some.iter().fold(0, |a, b| a | b) == 0 {
            continue;
        }
        for (k, way) in some.iter().enumerate().filter(|(_, w)| **w > 3) {
            let x = block * 8 + k;
            let at = start + x;
            let from = match way & 3 {
                LEFT => at.wrapping_sub(1),
                RIGHT => at + 1,
                ABOVE => at.wrapping_sub(w),
                _ => at + w,
            };
            if let Some(other) = all.get(from) {
                out[x] = crate::plain_paint::mixed(all[at], *other, ((way >> 2) as u32 * 256) / WHOLE as u32);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint_setup::place;

    #[test]
    fn edges_are_found_where_they_are() {
        // Its right border falls by a pixel in eight, and is at 10.0 in the row at 0.
        let tri = place([[-20.0, -20.0, 0.5], [7.5, -20.0, 0.5], [12.5, 20.0, 0.5]], [64; 2], true, false).unwrap();
        for y in 0..12 {
            let border = 10.0 + (y as f32 + 0.5) / 8.0;
            let x = (border - 0.5) as i32;
            let t = crossing(&tri, [x, y], [1, 0]).unwrap();
            assert!((x as f32 + 0.5 + t - border).abs() < 0.02, "row {y}: {t} from {x}, not at {border}");
        }
        assert!(crossing(&tri, [2, 3], [1, 0]).is_none(), "far inside");
    }

    #[test]
    fn pixels_take_from_the_neighbour_that_was_named() {
        let all = [10u32, 20, 30, 110, 120, 130, 210, 220, 230];
        let half = (WHOLE * 0.5) as u8;
        let row = |way: u8| {
            let mut out = [0; 3];
            mix_row(&all, 3, 3, &[0, half << 2 | way, 0], &mut out);
            out
        };
        assert_eq!((row(LEFT), row(RIGHT)), ([110, 115, 130], [110, 125, 130]));
        assert_eq!((row(ABOVE), row(BELOW)), ([110, 70, 130], [110, 170, 130]));
    }
}
