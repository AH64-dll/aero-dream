//! Maps of what the sun sees, filled by the processor. One for what never moves, drawn again when the player has gone
//! some way, and a smaller one for everything else.
use crate::camera::Eye;
use crate::data::{Instance, STILL};
use crate::paint::locked;
use crate::paint_light::Map;
use crate::paint_setup::{cut, on_screen, place, Tri, Vert};
use crate::paint_tile::fill;
use crate::plain_shade::{ahead_of, Square, MOVING_SIDE, MOVING_WIDE, SLACK, STILL_SIDE, STILL_WIDE};
use crate::plain_turn::{Turned, View, NEAR, WIDE};
use crate::plain_work::{is_mirrored, Item, Shared, Things, Work};
use crate::scene::Sun;
use crate::wide::{run, Job, Wide, LANES};
use aero_jobs::Pool;
use aero_math::{Frustum, Vec3};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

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
}

impl One {
    fn new(side: u32) -> One {
        let side = side as usize;
        One { depth: vec![0.0; side * (side + LANES)], side, square: None }
    }

    fn map(&self) -> Map<'_> {
        let nowhere = [[0.0, 0.0, 0.0, -9.0]; 3];
        let rows = self.square.as_ref().map_or(nowhere, |(s, _)| {
            let [x, y, z] = s.to_map().map(|r| r.to_array());
            let side = self.side as f32;
            let texels = |r: [f32; 4]| [r[0] * side, r[1] * side, r[2] * side, r[3] * side - 0.5];
            [texels(x), texels(y), z]
        });
        Map { depth: &self.depth, side: self.side, stride: self.side + LANES, rows }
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
        self.square = Some((square, sun));
        darks.iter().map(|d| locked(d).tris.len() as u32).sum()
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
                let lift = -(t.depth[1].abs() + t.depth[2].abs());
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
    darks: Vec<Mutex<Darks>>,
    /// Something still is new since the map was drawn, so many pictures ago.
    owes: bool,
    since: u32,
}

/// So many pictures a map of still things lasts at least.
const REST: u32 = 8;

impl Default for PaintShades {
    fn default() -> Self {
        PaintShades { still: One::new(STILL_SIDE), moving: One::new(MOVING_SIDE), darks: Vec::new(), owes: false, since: 0 }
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
            let items = work.dark_items(things, &planes(&square)[..4], square.texel, &stays);
            count += self.still.draw(pool, &self.darks, things, items, square, sun.way);
        }
        let square = Square::new(ahead_of(eye, MOVING_WIDE, 0.3), sun.way, MOVING_WIDE, MOVING_SIDE);
        let items = work.dark_items(things, &planes(&square)[..4], square.texel, &|i| !stays(i));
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

