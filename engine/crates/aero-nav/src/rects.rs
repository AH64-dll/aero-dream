//! Splits what can be walked into rectangles. Whatever stands in the middle is left out by itself.
use crate::poly::NavPoly;
use crate::voxel::{CompactHeightfield, NavConfig, NO_SPAN, SPAN_ERODED};

/// The rectangles of a tile whose own cells start after `pad` cells and are `inner` wide; `first` is the number of
/// its first own cell in the world.
pub fn walkable_rects(chf: &CompactHeightfield, pad: usize, inner: usize, first: [i32; 2], cfg: &NavConfig) -> Vec<NavPoly> {
    let (low, high) = (pad as u16, (pad + inner) as u16);
    let mut is_free: Vec<bool> = chf.spans.iter()
        .map(|s| (s.flags & SPAN_ERODED) == 0 && s.x >= low && s.x < high && s.z >= low && s.z < high)
        .collect();
    drop_small_islands(chf, &mut is_free, low, high, cfg.min_region_area);
    let mut out = Vec::new();
    for start in 0..chf.spans.len() {
        if !is_free[start] {
            continue;
        }
        // One of the three ways to grow finds long passages, one finds wide squares.
        let mut best = grow(chf, &is_free, start as u32, [true, false]);
        for order in [[false, true], [true, true]] {
            let other = grow(chf, &is_free, start as u32, order);
            if other.spans.len() > best.spans.len() {
                best = other;
            }
        }
        for &s in &best.spans {
            is_free[s as usize] = false;
        }
        let s = chf.spans[start];
        let deep = best.spans.len() / best.wide;
        out.push(NavPoly::new(
            [first[0] + (s.x - low) as i32, first[1] + (s.z - low) as i32],
            [best.wide as u32, deep as u32],
            chf.cell_size,
            best.spans.iter().map(|&i| chf.spans[i as usize].y as f32 * chf.cell_height).collect(),
            s.area,
        ));
    }
    out
}

/// The top of a post is no place to be. What reaches the border of the tile may go on behind it.
fn drop_small_islands(chf: &CompactHeightfield, is_free: &mut [bool], low: u16, high: u16, least: usize) {
    let mut seen = vec![false; is_free.len()];
    let mut island: Vec<u32> = Vec::new();
    for start in 0..is_free.len() {
        if !is_free[start] || seen[start] {
            continue;
        }
        island.clear();
        island.push(start as u32);
        seen[start] = true;
        let mut goes_on = false;
        let mut i = 0;
        while i < island.len() {
            let s = &chf.spans[island[i] as usize];
            goes_on |= s.x == low || s.x + 1 == high || s.z == low || s.z + 1 == high;
            for &next in &s.neighbors {
                if next != NO_SPAN && is_free[next as usize] && !seen[next as usize] {
                    seen[next as usize] = true;
                    island.push(next);
                }
            }
            i += 1;
        }
        if island.len() < least && !goes_on {
            for &s in &island {
                is_free[s as usize] = false;
            }
        }
    }
}

/// Spans of a rectangle, row after row.
struct Grown {
    wide: usize,
    spans: Vec<u32>,
}

/// Grows from the corner `start` along x, along z, or in turns. First along the first of them as far as it goes.
fn grow(chf: &CompactHeightfield, is_free: &[bool], start: u32, order: [bool; 2]) -> Grown {
    let area = chf.spans[start as usize].area;
    let step = |from: u32, way: usize| {
        let next = chf.spans[from as usize].neighbors[way];
        (next != NO_SPAN && is_free[next as usize] && chf.spans[next as usize].area == area).then_some(next)
    };
    let mut rows: Vec<Vec<u32>> = vec![vec![start]];
    let mut may = [true, true];
    let mut line: Vec<u32> = Vec::new();
    let mut along_x = order[0];
    while may[0] || may[1] {
        if !may[if along_x { 0 } else { 1 }] {
            along_x = !along_x;
        }
        line.clear();
        if along_x {
            // One more cell for every row, each of them linked with the one above.
            for (r, row) in rows.iter().enumerate() {
                let Some(next) = step(row[row.len() - 1], 0) else { break };
                if r > 0 && step(line[r - 1], 1) != Some(next) {
                    break;
                }
                line.push(next);
            }
            may[0] = line.len() == rows.len();
            if may[0] {
                for (row, &next) in rows.iter_mut().zip(&line) {
                    row.push(next);
                }
            }
        } else {
            let last = &rows[rows.len() - 1];
            for (i, &above) in last.iter().enumerate() {
                let Some(next) = step(above, 1) else { break };
                if i > 0 && step(line[i - 1], 0) != Some(next) {
                    break;
                }
                line.push(next);
            }
            may[1] = line.len() == last.len();
            if may[1] {
                rows.push(line.clone());
            }
        }
        if order == [true, true] {
            along_x = !along_x;
        }
    }
    Grown { wide: rows[0].len(), spans: rows.concat() }
}
