//! What is brighter than a screen can be shines over its borders. Taken from one picture for the next, in blocks of
//! four pixels, and only where there is something.
use crate::paint_fill::Told;
use crate::paint_tile::{APRON, STRIDE, TILE};
use crate::wide::{Wide, LANES};

/// Pixels along a side of a block.
pub(crate) const BLOCK: usize = 4;
const SIDE: usize = TILE / BLOCK;
/// Light of one lamp isn't spread as if it were the sun's.
const MOST: f32 = 6.0;

/// The light in each block of a tile that is above `from`.
pub(crate) fn blocks(color: &[Vec<f32>; 3], size: [usize; 2], from: f32) -> Box<[[f32; 3]; SIDE * SIDE]> {
    let mut out = Box::new([[0.0; 3]; SIDE * SIDE]);
    for (n, out) in out.iter_mut().enumerate() {
        let (left, top) = (n % SIDE * BLOCK, n / SIDE * BLOCK);
        if left >= size[0] || top >= size[1] {
            continue;
        }
        for y in top..(top + BLOCK).min(size[1]) {
            let row = (y + APRON) * STRIDE + APRON;
            for x in left..(left + BLOCK).min(size[0]) {
                let c = [color[0][row + x], color[1][row + x], color[2][row + x]];
                let bright = c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722;
                let part = ((bright - from) / bright.max(1e-6)).max(0.0) * (from * MOST / bright.max(1e-6)).min(1.0);
                for i in 0..3 {
                    out[i] += c[i] * part * (1.0 / (BLOCK * BLOCK) as f32);
                }
            }
        }
    }
    out
}

/// Soft light around bright things.
#[derive(Default)]
pub(crate) struct Glow {
    size: [usize; 2],
    /// Red, green and blue one after the other, or nothing if nothing shines.
    seen: Vec<f32>,
    /// How much of it is seen.
    pub much: f32,
}

impl Glow {
    pub fn new(much: f32) -> Glow {
        Glow { much, ..Glow::default() }
    }

    pub fn is_seen(&self, size: [usize; 2]) -> bool {
        !self.seen.is_empty() && self.much > 0.0 && self.size == size.map(|n| n.div_ceil(BLOCK))
    }

    /// Takes in what the tiles of a picture have found, and spreads it.
    pub fn take(&mut self, size: [usize; 2], told: &[Told]) {
        self.seen.clear();
        if self.much <= 0.0 || told.iter().all(|t| t.glow.is_none()) {
            return;
        }
        self.size = size.map(|n| n.div_ceil(BLOCK));
        let [w, h] = self.size;
        self.seen.resize(w * h * 3, 0.0);
        let wide = size[0].div_ceil(TILE);
        for (n, tile) in told.iter().enumerate() {
            let Some(blocks) = &tile.glow else { continue };
            for (k, c) in blocks.iter().enumerate() {
                let (x, y) = (n % wide * SIDE + k % SIDE, n / wide * SIDE + k / SIDE);
                if x < w && y < h {
                    (0..3).for_each(|i| self.seen[i * w * h + y * w + x] = c[i]);
                }
            }
        }
        let mut other = vec![0.0; w.max(h)];
        for plane in self.seen.chunks_exact_mut(w * h) {
            // Means of means of means come close to a bell. The narrow one stays strongest in the middle.
            for reach in [1, 3, 5] {
                (0..h).for_each(|y| spread(plane, y * w, 1, w, reach, &mut other));
                (0..w).for_each(|x| spread(plane, x, w, h, reach, &mut other));
            }
        }
    }

    /// What to add to a row of a tile: red, green and blue in blocks, from the one left of the tile on.
    pub fn row(&self, tile: usize, y: usize) -> Lit {
        let [w, h] = self.size;
        let v = ((y as f32 + 0.5) / BLOCK as f32 - 0.5).clamp(0.0, (h - 1) as f32);
        let (top, low, part) = (v as usize, (v as usize + 1).min(h - 1), v.fract());
        let mut out = Lit { blocks: [[0.0; SIDE + 6]; 3], is_seen: false };
        for (i, out_i) in out.blocks.iter_mut().enumerate() {
            let (above, below) = (&self.seen[(i * h + top) * w..][..w], &self.seen[(i * h + low) * w..][..w]);
            for (k, out) in out_i.iter_mut().enumerate() {
                let x = (tile * SIDE + k).saturating_sub(1).min(w - 1);
                *out = (above[x] + (below[x] - above[x]) * part) * self.much;
            }
        }
        out.is_seen = out.blocks.iter().flatten().any(|v| *v > 1e-4);
        out
    }
}

/// A row of it.
pub(crate) struct Lit {
    blocks: [[f32; SIDE + 6]; 3],
    pub is_seen: bool,
}

impl Lit {
    /// Adds it to eight pixels from `x` on, which is a multiple of eight.
    #[inline(always)]
    pub fn add<W: Wide>(&self, light: &mut [W; 3], x: usize) {
        // The middles of the pixels lie in eighths between those of the blocks, everywhere in the same way.
        let part = W::from([0.625, 0.875, 0.125, 0.375, 0.625, 0.875, 0.125, 0.375]);
        for (light, b) in light.iter_mut().zip(&self.blocks) {
            let b = &b[x / BLOCK..x / BLOCK + 4];
            let (from, to) = (W::from([b[0], b[0], b[1], b[1], b[1], b[1], b[2], b[2]]), W::from([b[1], b[1], b[2], b[2], b[2], b[2], b[3], b[3]]));
            *light = *light + from.mix(to, part);
        }
    }
}

/// Each number becomes the mean of itself and `reach` neighbours to both sides.
fn spread(list: &mut [f32], first: usize, step: usize, count: usize, reach: usize, other: &mut [f32]) {
    (0..count).for_each(|i| other[i] = list[first + i * step]);
    let mut sum: f32 = other[..reach.min(count)].iter().sum();
    let over = 1.0 / (2 * reach + 1) as f32;
    for i in 0..count {
        sum += if i + reach < count { other[i + reach] } else { 0.0 };
        list[first + i * step] = (sum * over).max(0.0);
        sum -= if i >= reach { other[i - reach] } else { 0.0 };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_spreads_evenly_and_none_is_made() {
        let mut list = vec![0.0; 21];
        list[10] = 1.0;
        let mut other = vec![0.0; 21];
        spread(&mut list, 0, 1, 21, 3, &mut other);
        assert!((list.iter().sum::<f32>() - 1.0).abs() < 1e-5);
        assert!((list[7] - 1.0 / 7.0).abs() < 1e-5 && list[6].abs() < 1e-5 && (list[13] - list[7]).abs() < 1e-5);
    }

    #[test]
    fn only_what_is_too_bright_shines() {
        let mut color = [vec![0.5; STRIDE * (TILE + 2 * APRON)], vec![0.5; STRIDE * (TILE + 2 * APRON)], vec![0.5; STRIDE * (TILE + 2 * APRON)]];
        assert!(blocks(&color, [TILE; 2], 1.0).iter().all(|c| c[0] == 0.0));
        color.iter_mut().for_each(|c| c[(5 + APRON) * STRIDE + APRON + 9] = 3.0);
        let made = blocks(&color, [TILE; 2], 1.0);
        assert!((made[SIDE + 2][0] - 2.0 / 16.0).abs() < 1e-5 && made[0][0] == 0.0);
    }
}
