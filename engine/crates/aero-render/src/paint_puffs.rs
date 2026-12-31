//! Paints particles over a tile: small ones pixel by pixel, large ones with half as many pixels each way.
use super::*;

impl PaintAir {
    /// Mixes the particles of one tile into its light. Large ones are soft, so that every other pixel is enough.
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    pub fn puffs<W: Wide>(&self, own: usize, s: &Scenery, half: &mut Half, depth: &[f32], color: &mut [Vec<f32>; 3], origin: [i32; 2], size: [usize; 2]) {
        let is_large = |n: &&u32| self.puffs[**n as usize].is_large();
        let mut is_begun = false;
        for n in self.bins[own].iter().filter(is_large) {
            if !is_begun {
                half.begin(depth);
                is_begun = true;
            }
            let from = [origin[0] - 2, origin[1] - 2];
            self.one::<W>(&self.puffs[*n as usize], s, Onto { depth: &half.depth, planes: &mut half.planes, stride: HALF_STRIDE, from, size: [HALF; 2], step: 2.0 });
        }
        if is_begun {
            half.join::<W>(color, size);
        }
        let [red, green, blue] = color;
        let mut planes = [&mut red[..], &mut green[..], &mut blue[..]];
        for n in self.bins[own].iter().filter(|n| !is_large(n)) {
            self.small::<W>(&self.puffs[*n as usize], s, &depth[APRON * STRIDE + APRON..], &mut planes, origin, size);
        }
    }

    /// A small one goes right into the light.
    #[inline(always)]
    fn small<W: Wide>(&self, p: &Puff, s: &Scenery, depth: &[f32], planes: &mut [&mut [f32]; 3], origin: [i32; 2], size: [usize; 2]) {
        self.each::<W>(p, s, depth, STRIDE, origin, size, 1.0, |at, c, stays| {
            for i in 0..3 {
                let to = &mut planes[i][APRON * STRIDE + APRON + at..][..LANES];
                W::load(to).times_plus(stays, c[i]).store(to);
            }
        });
    }

    #[inline(always)]
    fn one<W: Wide>(&self, p: &Puff, s: &Scenery, onto: Onto) {
        let Onto { depth, planes, stride, from, size, step } = onto;
        self.each::<W>(p, s, depth, stride, from, size, step, |at, c, stays| {
            for i in 0..3 {
                let to = &mut planes[i][at..at + LANES];
                W::load(to).times_plus(stays, c[i]).store(to);
            }
            let to = &mut planes[3][at..at + LANES];
            (W::load(to) * stays).store(to);
        });
    }

    /// Works out a particle at pixels that are `step` apart: where, its light, and how much of what is behind stays.
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    fn each<W: Wide>(&self, p: &Puff, s: &Scenery, depth: &[f32], stride: usize, from: [i32; 2], size: [usize; 2], step: f32, mut put: impl FnMut(usize, [W; 3], W)) {
        let Some(book) = &self.books[p.book as usize] else { return };
        let (none, one) = (W::all(0.0), W::all(1.0));
        let part = |i: usize| {
            let (low, high) = ((p.at[i] - p.half[i] - from[i] as f32) / step, (p.at[i] + p.half[i] - from[i] as f32) / step);
            low.max(0.0) as usize..((high.max(0.0) + 1.0) as usize).min(size[i])
        };
        let (rows, columns) = (part(1), part(0));
        // Not up to the border of its cell, where the next one would be mixed in.
        let side = 0.125 - 0.6 / (4.0 * (CELL >> p.level) as f32);
        let cell = [(p.frame % 4) as f32 * 0.25 + 0.125, (p.frame / 4) as f32 * 0.25 + 0.125];
        let over = W::all(1.0 / p.thick);
        for y in rows {
            let dy = from[1] as f32 + (y as f32 + 0.5) * step - p.at[1];
            for x in columns.clone().step_by(LANES) {
                let dx = W::count().times_plus(W::all(step), W::all(from[0] as f32 + (x as f32 + 0.5) * step - p.at[0]));
                let (u, v) = (dx.times_plus(W::all(p.turn[0]), W::all(dy * p.turn[1])), dx.times_plus(W::all(p.turn[2]), W::all(dy * p.turn[3])));
                let at = y * stride + x;
                let solid = W::load(&depth[at..]);
                // It ends softly in front of what is behind it.
                let room = (W::all(s.near) / solid.more(W::all(1e-9)) - W::all(p.far)).times_plus(over, W::all(0.6)).more(none).less(one);
                let is_in = W::both(one.at_least(u.size().more(v.size())), room.above(none));
                if !W::any(is_in) {
                    continue;
                }
                let (c, a) = book.eight_at(u.times_plus(W::all(side), W::all(cell[0])), v.times_plus(W::all(side), W::all(cell[1])), p.level as usize);
                let a = W::pick(is_in, a * room * W::all(p.solid), none);
                put(at, each_of!(i => c[i] * W::all(p.color[i]) * a), one - a * W::all(1.0 - p.adds));
            }
        }
    }
}

/// Where particles are drawn.
struct Onto<'a> {
    depth: &'a [f32],
    planes: &'a mut [Vec<f32>; 4],
    stride: usize,
    /// The first pixel on the screen, and how far they are apart.
    from: [i32; 2],
    size: [usize; 2],
    step: f32,
}

/// Places in a row of a half tile, with one more on each side, and numbers in a row of the list.
const HALF: usize = TILE / 2 + 2;
const HALF_STRIDE: usize = HALF + LANES;

/// Room for the large particles of a tile: their light, and how much of what is behind them stays.
#[derive(Default)]
pub(crate) struct Half {
    planes: [Vec<f32>; 4],
    depth: Vec<f32>,
}

impl Half {
    fn begin(&mut self, depth: &[f32]) {
        for (n, plane) in self.planes.iter_mut().enumerate() {
            plane.clear();
            plane.resize(HALF_STRIDE * (HALF + 1), if n == 3 { 1.0 } else { 0.0 });
        }
        self.depth.resize(HALF_STRIDE * HALF, 0.0);
        for y in 0..HALF {
            let (above, below) = (&depth[y * 2 * STRIDE..], &depth[(y * 2 + 1) * STRIDE..]);
            for (x, to) in self.depth[y * HALF_STRIDE..][..HALF].iter_mut().enumerate() {
                // The farthest: smoke that reaches a pixel too far is seen less than a border without any.
                *to = above[x * 2].min(above[x * 2 + 1]).min(below[x * 2].min(below[x * 2 + 1]));
            }
        }
    }

    /// Puts it over the light of a tile, mixed between its places.
    #[inline(always)]
    fn join<W: Wide>(&self, color: &mut [Vec<f32>; 3], size: [usize; 2]) {
        let right = W::from([0.75, 0.25, 0.75, 0.25, 0.75, 0.25, 0.75, 0.25]);
        let mut rows = [[0.0; HALF_STRIDE]; 4];
        for y in 0..size[1] {
            // Pixels lie a quarter of a step off the places, to the one side or the other.
            let (first, down) = ((y + 1) / 2, if y % 2 == 0 { 0.75 } else { 0.25 });
            for (row, plane) in rows.iter_mut().zip(&self.planes) {
                for x in (0..HALF).step_by(LANES) {
                    let get = |y: usize| W::load(&plane[y * HALF_STRIDE + x..]);
                    get(first).mix(get(first + 1), W::all(down)).store(&mut row[x..]);
                }
            }
            let start = (y + APRON) * STRIDE + APRON;
            for x in (0..size[0]).step_by(LANES) {
                let get = |row: &[f32; HALF_STRIDE]| {
                    let r = &row[x / 2..x / 2 + 6];
                    W::from([r[0], r[1], r[1], r[2], r[2], r[3], r[3], r[4]]).mix(W::from([r[1], r[2], r[2], r[3], r[3], r[4], r[4], r[5]]), right)
                };
                let stays = get(&rows[3]);
                if !W::any(W::all(0.9995).above(stays)) && !W::any(get(&rows[0]).above(W::all(1e-4))) {
                    continue;
                }
                for i in 0..3 {
                    let to = &mut color[i][start + x..start + x + LANES];
                    W::load(to).times_plus(stays, get(&rows[i])).store(to);
                }
            }
        }
    }
}
