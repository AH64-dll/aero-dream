//! Maps of what the sun sees, filled by the processor. One for what never moves, drawn again when the player has gone
//! some way, and a smaller one for everything else.
use crate::camera::Eye;
use crate::data::{Instance, STILL};
use crate::paint::locked;
use crate::paint_light::{Map, BLOCK};
use crate::paint_setup::{cut, on_screen, place, Tri, Vert};
use crate::paint_tile::fill;
use crate::plain_shade::{ahead_of, Square, MOVING_SIDE, MOVING_WIDE, SLACK, STILL_SIDE, STILL_WIDE, DEEP};
use crate::plain_turn::{Turned, View, NEAR, WIDE};
use crate::plain_work::{is_mirrored, Item, Shared, Things, Work};
use crate::scene::Sun;
use crate::wide::{run, Job, Wide, LANES};
use aero_jobs::Pool;
use aero_math::{Frustum, Vec3};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Metres that a model's version may be wrong in a shadow, of still things and of others. Finer ones don't show.
const FINE: [f32; 2] = [0.0625, 0.05];
/// Rows that one core fills at a time.
const BAND: usize = 64;

#[derive(Default)]
struct Darks {
    tris: Vec<Tri>,
    bins: Vec<Vec<u32>>,
    turned: Turned,
}

struct One {
    depth: Vec<f32>,
    side: usize,
    square: Option<(Square, Vec3)>,
    /// See `Map::ends`.
    ends: Vec<[f32; 2]>,
}

impl One {
    fn new(side: u32) -> One {
        let side = side as usize;
        One { depth: vec![0.0; side * (side + LANES)], side, square: None, ends: vec![[0.0; 2]; side.div_ceil(BLOCK).pow(2)] }
    }

    fn map(&self) -> Map<'_> {
        let nowhere = [[0.0, 0.0, 0.0, -9.0]; 3];
        let rows = self.square.as_ref().map_or(nowhere, |(s, _)| {
            let [x, y, z] = s.to_map().map(|r| r.to_array());
            let side = self.side as f32;
            let texels = |r: [f32; 4]| [r[0] * side, r[1] * side, r[2] * side, r[3] * side - 0.5];
            [texels(x), texels(y), z]
        });
        let texel = self.square.as_ref().map_or(1.0, |(s, _)| s.texel);
        Map { depth: &self.depth, side: self.side, stride: self.side + LANES, rows, ends: &self.ends, lean: self.square.as_ref().map_or([0.0; 2], |(s, sun)| lean(s, *sun)), texel, deep: texel / DEEP }
    }

    fn draw(&mut self, pool: &Pool, darks: &[Mutex<Darks>], things: &Things, items: &[Item], square: Square, sun: Vec3) -> u32 {
        let view = View { matrix: square.matrix, size: [self.side as f32; 2] };
        let (side, next) = (self.side, AtomicUsize::new(0));
        let shared = Shared(things);
        pool.run(darks.len(), 1, &|range| {
            for own in &darks[range] {
                let mut own = locked(own);
                own.tris.clear();
                own.bins.resize_with(side.div_ceil(BAND), Vec::new);
                own.bins.iter_mut().for_each(Vec::clear);
                loop {
                    let first = next.fetch_add(6, Ordering::Relaxed);
                    let Some(some) = items.get(first..(first + 6).min(items.len())).filter(|s| !s.is_empty()) else { break };
                    some.iter().for_each(|item| own.add(shared.get(), item, &view, side as i32));
                }
            }
        });
        pool.slices(&mut self.depth, (side + LANES) * BAND, |first, rows| {
            let band = first / ((side + LANES) * BAND);
            rows.fill(0.0);
            run(Fill { darks, band, rows, side });
        });
        let (depth, lean) = (&self.depth, lean(&square, sun));
        pool.slices(&mut self.ends, side.div_ceil(BLOCK), |first, row| run(Ends { depth, side, row: first / side.div_ceil(BLOCK), lean, to: row }));
        self.square = Some((square, sun));
        darks.iter().map(|d| locked(d).tris.len() as u32).sum()
    }
}

/// How depth on level ground changes from texel to texel. See `Map::ends`.
fn lean(square: &Square, sun: Vec3) -> [f32; 2] {
    let [x, y, _] = square.to_map();
    // Rows go over the whole width, from 0 to 1.
    let much = -square.texel / DEEP * STEEP_SUN.min(1.0 / sun.y.max(0.05));
    let axis = |r: aero_math::Vec4| r.y / r.xyz().length().max(1e-9);
    [axis(x) * much, axis(y) * much]
}

/// Level ground in a lower sun is told as if the sun was so many times as steep, at most.
const STEEP_SUN: f32 = 4.0;

/// Finds the least and the most depth in a row of blocks, each with one texel around it.
struct Ends<'a> {
    depth: &'a [f32],
    side: usize,
    row: usize,
    lean: [f32; 2],
    to: &'a mut [[f32; 2]],
}

/// What stands for the depth of places where nothing is.
const NOTHING: f32 = -9.0;

impl Job for Ends<'_> {
    type Out = ();
    #[inline(always)]
    fn run<W: Wide>(self) {
        let stride = self.side + LANES;
        let rows = (self.row * BLOCK).saturating_sub(1)..(self.row * BLOCK + BLOCK + 1).min(self.side);
        for (n, to) in self.to.iter_mut().enumerate() {
            let (mut least, mut most) = (W::all(f32::MAX), W::all(NOTHING));
            // Two looks that overlap are ten texels wide.
            for x in [(n * BLOCK).saturating_sub(1), (n * BLOCK + 1).min(self.side - LANES)] {
                let across = (W::count() + W::all(x as f32)) * W::all(self.lean[0]);
                for y in rows.clone() {
                    let v = W::load(&self.depth[y * stride + x..][..LANES]);
                    let v = W::pick(v.above(W::all(0.0)), v - across - W::all(self.lean[1] * y as f32), W::all(NOTHING));
                    (least, most) = (least.less(v), most.more(v));
                }
            }
            let (least, most) = (least.array(), most.array());
            *to = [least[1..].iter().fold(least[0], |a, b| if *b < a { *b } else { a }), most[1..].iter().fold(most[0], |a, b| if *b > a { *b } else { a })];
        }
    }
}

/// Fills the triangles of one band into its rows.
struct Fill<'a> {
    darks: &'a [Mutex<Darks>],
    band: usize,
    rows: &'a mut [f32],
    side: usize,
}

impl Job for Fill<'_> {
    type Out = ();
    #[inline(always)]
    fn run<W: Wide>(self) {
        let stride = self.side + LANES;
        let size = [self.side as i32, (self.rows.len() / stride) as i32];
        for own in self.darks {
            let own = locked(own);
            for n in &own.bins[self.band] {
                let t = &own.tris[*n as usize];
                // Steep ones are further back than a texel can tell.
                let lift = -0.5 * (t.depth[1].abs() + t.depth[2].abs());
                fill::<W>(t, 0, self.rows, None, stride, [0, (self.band * BAND) as i32], size, lift);
            }
        }
    }
}

impl Darks {
    fn add(&mut self, things: &Things, item: &Item, view: &View, side: i32) {
        let instance = &things.instances[item.instance as usize];
        let shape = &things.leans[instance.mesh as usize];
        let version = &shape.lean.versions[item.version as usize];
        self.turned.turn(shape.at(), None, version.vertices as usize, &instance.rows, view);
        let is_mirrored = is_mirrored(&instance.rows);
        for (n, t) in version.corners.chunks_exact(3).enumerate() {
            let t = [t[0] as usize, t[1] as usize, t[2] as usize];
            let o = t.map(|i| self.turned.outside[i]);
            // What is nearer to the sun than the square still throws its shadow into it.
            if o[0] & o[1] & o[2] & !(WIDE | NEAR) != 0 {
                continue;
            }
            let keeps_backs = n * 3 >= version.closed as usize;
            if (o[0] | o[1] | o[2]) & WIDE == 0 {
                if let Some(tri) = place(t.map(|i| self.turned.spot(i)), [side; 2], keeps_backs, is_mirrored) {
                    self.sort_in(tri);
                }
                continue;
            }
            let all = cut(t.map(|i| Vert { clip: std::array::from_fn(|k| self.turned.clip[k][i]), ..Vert::default() }), view);
            for k in 1..all.len().saturating_sub(1) {
                if let Some(tri) = place([0, k, k + 1].map(|i| on_screen(&all[i].clip, view)), [side; 2], keeps_backs, is_mirrored) {
                    self.sort_in(tri);
                }
            }
        }
    }

    fn sort_in(&mut self, tri: Tri) {
        let number = self.tris.len() as u32;
        for band in tri.bounds[1] as usize / BAND..=tri.bounds[3] as usize / BAND {
            self.bins[band].push(number);
        }
        self.tris.push(tri);
    }
}

pub(crate) struct PaintShades {
    still: One,
    moving: One,
    /// For a computer that is too slow for the fine one.
    pub is_coarse: bool,
    darks: Vec<Mutex<Darks>>,
    /// Something still is new since the map was drawn, so many pictures ago.
    owes: bool,
    since: u32,
}

/// So many pictures a map of still things lasts at least.
const REST: u32 = 8;

impl Default for PaintShades {
    fn default() -> Self {
        PaintShades { still: One::new(STILL_SIDE), moving: One::new(MOVING_SIDE), is_coarse: false, darks: Vec::new(), owes: false, since: 0 }
    }
}

impl PaintShades {
    /// See `Shades::draw`. Gives the number of triangles.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, pool: &Pool, work: &mut Work, things: &Things, restless: &[u64], eye: &Eye, sun: &Sun, has_new: bool, is_shot: bool) -> u32 {
        if sun.way.y < -0.05 {
            (self.still.square, self.moving.square) = (None, None);
            return 0;
        }
        self.darks.resize_with(pool.threads(), Mutex::default);
        let first = things.instances.as_ptr() as usize;
        let number = |i: &Instance| (i as *const Instance as usize - first) / std::mem::size_of::<Instance>();
        let stays = |i: &Instance| i.flags & STILL != 0 && restless.get(number(i)) == Some(&0);
        let middle = ahead_of(eye, STILL_WIDE, 0.36);
        // Something new nearly every picture is usual in a fight, so its shadow may come a moment later.
        self.owes |= has_new;
        self.since += 1;
        let has_new = self.owes && (is_shot || self.since >= REST);
        let fits = self.still.square.is_some_and(|(s, way)| !has_new && (s.middle - middle).length() < STILL_WIDE * SLACK && (way - sun.way).length() < 0.003);
        let planes = |square: &Square| Frustum::new(&square.matrix).planes.map(|p| p.normal.extend(-p.offset));
        let mut count = 0;
        if !fits {
            (self.owes, self.since) = (false, 0);
            let square = Square::new(middle, sun.way, STILL_WIDE, STILL_SIDE);
            let items = work.dark_items(things, &planes(&square)[..4], FINE[0], &stays);
            count += self.still.draw(pool, &self.darks, things, items, square, sun.way);
        }
        let side = if self.is_coarse { MOVING_SIDE * 3 / 4 } else { MOVING_SIDE };
        if self.moving.side != side as usize {
            self.moving = One::new(side);
        }
        let square = Square::new(ahead_of(eye, MOVING_WIDE, 0.3), sun.way, MOVING_WIDE, side);
        let items = work.dark_items(things, &planes(&square)[..4], FINE[1], &|i| !stays(i));
        count + self.moving.draw(pool, &self.darks, things, items, square, sun.way)
    }

    pub fn maps(&self) -> [Map<'_>; 2] {
        [self.still.map(), self.moving.map()]
    }

    /// Metres that a texel covers.
    pub fn texel(&self) -> f32 {
        STILL_WIDE / STILL_SIDE as f32
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::wide::Plain8;

    /// Hills of depth, with holes, and a map of them that hasn't been drawn.
    fn map() -> One {
        let mut one = One::new(64);
        let square = Square::new(Vec3::ZERO, Vec3::new(0.4, 0.7, 0.3).normalize(), 6.4, 64);
        let stride = 64 + LANES;
        for y in 0..64 {
            for x in 0..64 {
                let hill = ((x / 9 * 7 + y / 11 * 5) % 4) as f32;
                one.depth[y * stride + x] = if hill == 3.0 { 0.0 } else { 0.5 + (hill - 1.0) * 0.5 / DEEP };
            }
        }
        let sun = Vec3::new(0.4, 0.7, 0.3).normalize();
        for row in 0..8 {
            run(Ends { depth: &one.depth, side: 64, row, lean: lean(&square, sun), to: &mut one.ends[row * 8..row * 8 + 8] });
        }
        one.square = Some((square, sun));
        one
    }

    #[test]
    fn blocks_of_a_map_only_save_time() {
        let one = map();
        let quick = one.map();
        // With these ends every place is looked at closely.
        let all = vec![[f32::MIN, f32::MAX]; one.ends.len()];
        let slow = Map { ends: &all, ..quick };
        let sun = one.square.unwrap().1;
        let mut kinds = [0; 3];
        for n in 0..6000 {
            let part = |by: f32| (n as f32 * by).fract() - 0.5;
            let at = [part(0.618) * 7.0, part(0.7549) * 1.5, part(0.5698) * 7.0].map(Plain8::all);
            let normal = [Vec3::Y, sun, Vec3::new(1.0, 0.2, 0.1).normalize()][n % 3];
            let (way, faces) = (normal.to_array().map(Plain8::all), Plain8::all(normal.dot(sun)));
            let (a, b) = (quick.open(at, way, faces).array()[0], slow.open(at, way, faces).array()[0]);
            assert!((a - b).abs() < 1e-5, "{a} but {b} at {n}");
            kinds[if b <= 0.0 { 0 } else if b >= 1.0 { 1 } else { 2 }] += 1;
        }
        assert!(kinds.iter().all(|k| *k > 200), "dark, open and between: {kinds:?}");
    }

    #[test]
    fn level_ground_does_not_shade_itself() {
        let mut one = map();
        let (square, sun) = one.square.unwrap();
        // The ground as the sun sees it: depth at each texel's middle.
        let [x, y, z] = square.to_map();
        let back = |r: aero_math::Vec4| r.xyz() * (1.0 / r.xyz().length_squared());
        for v in 0..64 {
            for u in 0..64 {
                let p = back(x) * ((u as f32 + 0.5) / 64.0 - x.w) + back(y) * ((v as f32 + 0.5) / 64.0 - y.w);
                let p = p - sun * (p.y / sun.y);
                one.depth[v * (64 + LANES) + u] = z.xyz().dot(p) + z.w - square.texel * 0.6 / DEEP;
            }
        }
        let all = vec![[f32::MIN, f32::MAX]; one.ends.len()];
        let map = Map { ends: &all, ..one.map() };
        for n in 0..500 {
            let at = [(n as f32 * 0.618).fract() * 3.0 - 1.5, 0.0, (n as f32 * 0.7549).fract() * 3.0 - 1.5].map(Plain8::all);
            let open = map.open(at, [0.0, 1.0, 0.0].map(Plain8::all), Plain8::all(sun.y)).array()[0];
            assert!(open > 0.999, "{open} at {n}");
        }
    }
}
