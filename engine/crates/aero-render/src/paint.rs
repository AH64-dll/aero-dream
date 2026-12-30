//! Draws the plain way without any graphics card or driver: the processor's own cores fill and light every pixel.
//!
//! A driver that plays a graphics card on the processor prepares triangles on one core and moves every number through
//! memory many times; for a street at 640x360 that took five times as long as all of this (see notes/plain.md).
//! Here each core takes a part of the things, and then a tile of the picture, from the first triangle to its last byte.
use crate::data::{Instance, STILL};
use crate::paint_air::PaintAir;
use crate::paint_glow::Glow;
use crate::paint_light::{Lamp, Lights, Steps};
use crate::paint_pictures::Pictures;
use crate::paint_setup::{cut, glare, on_screen, place, Tri, Vert};
use crate::paint_sheets::Sheet;
use crate::paint_sky::PaintSky;
use crate::paint_tile::{APRON, TILE};
use crate::surfaces::Surface;
use crate::paint_tone::Tone;
use crate::plain_turn::{Turned, View, NEAR, WIDE};
use crate::plain_work::{Item, Kind, Things};
use aero_jobs::Pool;
use aero_math::Vec3;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// What one core has prepared.
#[derive(Default)]
pub(crate) struct Shard {
    pub verts: Vec<Vert>,
    pub tris: Vec<Tri>,
    /// For each tile, the triangles that touch it, and behind all tiles the same for what one sees through.
    pub bins: Vec<Vec<u32>>,
    turned: Turned,
    /// Which of the vertices of a mesh are in `verts` already.
    known: Vec<u32>,
}

/// What kind of surface it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum How {
    /// A thing that light falls on.
    Lit,
    /// A flat picture whose colours are light already.
    Flat,
    /// The same, but its colours are what the screen shall show.
    Shown,
    /// Words: the picture tells how far their borders are.
    Letter,
    /// What something fast leaves behind. It fades to both sides.
    Band,
}

/// How one item is painted.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Paint {
    pub how: How,
    pub glow: f32,
    pub smooth: f32,
    pub solid: f32,
    pub image: u32,
    pub instance: u32,
    pub entity: u32,
    /// It never moves, so marks in the world are on it.
    pub is_still: bool,
    /// Metres from the eye, for what one sees through.
    pub far: f32,
    pub lamps: [u8; 4],
    pub lamp_count: u8,
    /// Of words: the colour of the line around them, and how wide it is.
    pub around: [f32; 4],
    pub soft: f32,
}

impl Paint {
    pub const PLAIN: Paint = Paint {
        how: How::Lit, glow: 0.0, smooth: 0.0, solid: 1.0, image: 0, instance: u32::MAX, entity: u32::MAX, is_still: false, far: 0.0, lamps: [0; 4], lamp_count: 0,
        around: [0.0; 4], soft: 0.0,
    };

    fn of(item: &Item, things: &Things) -> Paint {
        let instance = &things.instances[item.instance as usize];
        let (lamps, lamp_count) = if item.has_lit_pixels { (item.lamps, item.lamp_count) } else { ([0; 4], 0) };
        Paint {
            glow: item.look.glow,
            smooth: item.look.smooth,
            solid: item.look.solid,
            image: item.look.image,
            instance: item.instance,
            entity: instance.entity,
            is_still: instance.flags & STILL != 0,
            far: item.far,
            lamps,
            lamp_count,
            ..Paint::PLAIN
        }
    }

    /// Those that are worked out for each pixel.
    #[inline(always)]
    pub fn lamps(&self) -> impl Iterator<Item = u8> + '_ {
        self.lamps[..self.lamp_count as usize].iter().copied()
    }
}

/// All that is needed to paint a picture whose triangles are prepared.
pub(crate) struct Scenery<'a> {
    pub size: [usize; 2],
    pub lights: Lights<'a>,
    pub lamps: &'a [Lamp],
    pub steps: Steps,
    pub tone: Tone,
    pub sky: Option<&'a PaintSky>,
    pub air: Option<&'a PaintAir>,
    pub glow: Option<&'a Glow>,
    /// Pages of letters by their numbers.
    pub pages: &'a Pictures,
    /// The game's surfaces by their numbers, or none if they are switched off.
    pub surfaces: &'a [Option<Surface>],
    /// From the middle of pixel 0,0 into the world, and from one pixel to the next: right and down.
    pub ways: [Vec3; 3],
    pub near: f32,
    /// Pixels between a line and what it is a border of, or 0.
    pub line: f32,
    pub ink: [f32; 3],
    pub sun_edge: f32,
    pub sky_light: f32,
}

#[derive(Default)]
pub(crate) struct Painter {
    pub shards: Vec<Mutex<Shard>>,
    pub paints: Vec<Paint>,
    pub sky: PaintSky,
}

pub(crate) fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How many tiles a picture has, each way.
pub(crate) fn tiles(size: [usize; 2]) -> [usize; 2] {
    size.map(|n| n.div_ceil(TILE))
}

impl Shard {
    fn clear(&mut self, bins: usize) {
        self.verts.clear();
        self.tris.clear();
        self.bins.resize_with(bins, Vec::new);
        self.bins.iter_mut().for_each(Vec::clear);
    }

    /// Writes a triangle into the lists of all tiles that it may touch.
    fn sort_in(&mut self, tri: Tri, [wide, high]: [usize; 2], is_clear: bool) {
        let number = self.tris.len() as u32;
        let apron = APRON as i32;
        let [l, t, r, b] = tri.bounds.map(|v| v as i32);
        let of = |v: i32, most: usize| (v.max(0) as usize / TILE).min(most - 1);
        let (left, right) = (of(l - apron, wide), of(r + apron, wide));
        let (top, bottom) = (of(t - apron, high), of(b + apron, high));
        let first = if is_clear { wide * high } else { 0 };
        let is_large = (right - left + 1) * (bottom - top + 1) > 4;
        for y in top..=bottom {
            for x in left..=right {
                if is_large && misses(&tri, x, y) {
                    continue;
                }
                self.bins[first + y * wide + x].push(number);
            }
        }
        self.tris.push(tri);
    }
}

/// Whether a tile is wholly beyond one of the edges.
fn misses(tri: &Tri, x: usize, y: usize) -> bool {
    use crate::paint_setup::GRID;
    let from = |n: usize| ((n * TILE) as i64 - APRON as i64) * GRID as i64;
    let to = |n: usize| ((n * TILE + TILE) as i64 + APRON as i64) * GRID as i64;
    tri.edges.iter().any(|e| {
        let gx = if e.a > 0 { to(x) } else { from(x) };
        let gy = if e.b > 0 { to(y) } else { from(y) };
        e.a as i64 * gx + e.b as i64 * gy + e.c < 0
    })
}

impl Painter {
    /// Turns the items' triangles into the picture and sorts them into tiles. Gives how many there are.
    pub fn prepare(&mut self, pool: &Pool, things: &Things, items: &[Item], sheets: &[Sheet], view: &View) -> u32 {
        let size = view.size.map(|n| n as usize);
        let across = tiles(size);
        self.shards.resize_with(pool.threads(), Mutex::default);
        self.paints.clear();
        self.paints.extend(items.iter().map(|item| Paint::of(item, things)));
        self.paints.extend(sheets.iter().map(|s| s.paint));
        let next = AtomicUsize::new(0);
        let shared = crate::plain_work::Shared(things);
        pool.run(self.shards.len(), 1, &|range| {
            for shard in &self.shards[range] {
                let mut shard = locked(shard);
                shard.clear(across[0] * across[1] * 2);
                loop {
                    // Neighbours in the list are about as far away, so that near ones still come first.
                    let first = next.fetch_add(4, Ordering::Relaxed);
                    let Some(some) = items.get(first..(first + 4).min(items.len())).filter(|s| !s.is_empty()) else { break };
                    for (number, item) in (first..).zip(some) {
                        shard.add(shared.get(), item, number as u32, view, across);
                    }
                }
            }
        });
        if let Some(shard) = self.shards.first() {
            let mut shard = locked(shard);
            for (number, sheet) in (items.len() as u32..).zip(sheets) {
                for t in [[0, 1, 2], [2, 1, 3]] {
                    shard.add_cut(t.map(|i| sheet.corners[i]), number, view, across, [true, false, true]);
                }
            }
        }
        self.shards.iter().map(|s| locked(s).tris.len() as u32).sum()
    }
}

impl Shard {
    fn add(&mut self, things: &Things, item: &Item, number: u32, view: &View, across: [usize; 2]) {
        let instance: &Instance = &things.instances[item.instance as usize];
        let shape = &things.leans[instance.mesh as usize];
        let version = &shape.lean.versions[item.version as usize];
        let count = version.vertices as usize;
        let mut turned = std::mem::take(&mut self.turned);
        turned.turn(shape.at(), Some(shape.normal()), count, &instance.rows, view);
        self.known.clear();
        // Corners of a sheet that lamps light are there twice, once for each side.
        self.known.resize(count * 2, u32::MAX);
        let has_sides = item.lamp_count > 0 && !item.has_lit_pixels;
        let (is_mirrored, is_clear) = (crate::plain_work::is_mirrored(&instance.rows), item.look.kind == Kind::Clear);
        let size = view.size.map(|n| n as i32);
        let make = |i: usize, is_back: bool| glare(&turned, things, item, i, is_back);
        for (n, t) in version.corners.chunks_exact(3).enumerate() {
            let t = [t[0] as usize, t[1] as usize, t[2] as usize];
            let o = t.map(|i| turned.outside[i]);
            if o[0] & o[1] & o[2] & !WIDE != 0 {
                continue;
            }
            let keeps_backs = is_clear || n * 3 >= version.closed as usize;
            if (o[0] | o[1] | o[2]) & (NEAR | WIDE) == 0 {
                let spots = t.map(|i| turned.spot(i));
                let Some(mut tri) = place(spots, size, keeps_backs, is_mirrored) else { continue };
                let [a, b, c] = spots;
                let is_back = has_sides && keeps_backs && ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]) > 0.0) != is_mirrored;
                let side = if is_back { count } else { 0 };
                tri.corners = tri.corners.map(|k| {
                    let i = t[k as usize];
                    if self.known[i + side] == u32::MAX {
                        self.known[i + side] = self.verts.len() as u32;
                        self.verts.push(make(i, is_back));
                    }
                    self.known[i + side]
                });
                tri.paint = number;
                self.sort_in(tri, across, is_clear);
            } else {
                self.add_cut(t.map(|i| make(i, false)), number, view, across, [keeps_backs, is_mirrored, is_clear]);
            }
        }
        self.turned = turned;
    }

    /// A triangle that may reach past the eye.
    fn add_cut(&mut self, t: [Vert; 3], number: u32, view: &View, across: [usize; 2], [keeps_backs, is_mirrored, is_clear]: [bool; 3]) {
        let size = view.size.map(|n| n as i32);
        let all = cut(t, view);
        let first = self.verts.len() as u32;
        self.verts.extend_from_slice(&all);
        for k in 1..all.len().saturating_sub(1) {
            let own = [0, k, k + 1];
            let Some(mut tri) = place(own.map(|i| on_screen(&all[i].clip, view)), size, keeps_backs, is_mirrored) else { continue };
            tri.corners = tri.corners.map(|i| first + own[i as usize] as u32);
            tri.paint = number;
            self.sort_in(tri, across, is_clear);
        }
    }
}
