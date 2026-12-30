//! One tile of the picture from the first triangle to its last byte.
use crate::paint::{locked, tiles, How, Painter, Scenery, Shard};
use crate::paint_air::Half;
use crate::paint_glow::{Glow, BLOCK};
use crate::paint_light::{bright, each_of};
use crate::paint_marks::Marked;
use crate::paint_pictures::Pictures;
use crate::paint_row::{lines, sheet_row, sky_row, Memory, Row, Run};
use crate::paint_setup::Tri;
use crate::paint_smooth::find;
use crate::paint_tile::{fill, Tile, APRON, ROWS, STRIDE, TILE};
use crate::wide::{run, Job, Wide, LANES};
use aero_gpu::Slice;
use aero_jobs::Pool;
use std::cell::RefCell;

/// Room for one tile.
#[derive(Default)]
struct Room {
    tile: Tile,
    /// A second one for what one sees through.
    clear: Tile,
    memory: Memory,
    row: Row,
    half: Half,
    /// Light. Rows end as in the tile, so that eight pixels can be written anywhere.
    color: [Vec<f32>; 3],
}

thread_local! {
    static ROOM: RefCell<Box<Room>> = RefCell::default();
}

/// What a tile says about itself for the next picture.
#[derive(Clone, Default)]
pub(crate) struct Told {
    /// Logarithms of light, summed up, and how much they count.
    pub light: [f32; 2],
    /// Where it is brighter than the screen can be, in blocks.
    pub glow: Option<Box<[[f32; 3]; (TILE / BLOCK) * (TILE / BLOCK)]>>,
}

/// Where the bytes go: the colours, and depth and owners if somebody wants them.
pub(crate) struct Pages<'a> {
    pub colors: &'a Slice,
    /// What `paint_smooth` has to do.
    pub mixes: &'a Slice,
    pub depth: Option<&'a Slice>,
    pub owners: Option<&'a Slice>,
}

/// All that the tiles share.
struct Whole<'a> {
    painter: &'a Painter,
    shards: &'a [&'a Shard],
    s: &'a Scenery<'a>,
    pictures: &'a Pictures,
    marks: &'a [Marked],
    to: &'a Pages<'a>,
}

struct OneTile<'a> {
    whole: &'a Whole<'a>,
    room: &'a mut Room,
    at: [usize; 2],
    told: &'a mut Told,
}

impl Painter {
    /// Paints everything that `prepare` has found. Gives how bright it is, for the next picture's exposure.
    pub fn paint(&self, pool: &Pool, s: &Scenery, pictures: &Pictures, marks: &[Marked], to: &Pages, glow: &mut Glow) -> f32 {
        let [wide, high] = tiles(s.size);
        let mut told = vec![Told::default(); wide * high];
        let shards: Vec<_> = self.shards.iter().map(|s| locked(s)).collect();
        let shards: Vec<&Shard> = shards.iter().map(|s| &**s).collect();
        let whole = Whole { painter: self, shards: &shards, s, pictures, marks, to };
        pool.slices(&mut told, 1, |first, some| {
            ROOM.with_borrow_mut(|room| {
                for (n, told) in (first..).zip(some) {
                    run(OneTile { whole: &whole, room: &mut *room, at: [n % wide, n / wide], told });
                }
            });
        });
        glow.take(s.size, &told);
        let [sum, all] = told.iter().fold([0.0, 0.0], |a, t| [a[0] + t.light[0], a[1] + t.light[1]]);
        if all > 0.0 { sum / all } else { 3.0 }
    }
}

impl<'a> Whole<'a> {
    #[inline(always)]
    fn of_id(&self, id: u32) -> (&'a Shard, &'a Tri) {
        let shard = self.shards[(id >> 28) as usize];
        (shard, &shard.tris[((id & 0xfff_ffff) - 1) as usize])
    }
}

impl Job for OneTile<'_> {
    type Out = ();

    #[inline(always)]
    fn run<W: Wide>(self) {
        let OneTile { whole, room, at, told } = self;
        let (s, shards) = (whole.s, whole.shards);
        let [wide, high] = tiles(s.size);
        let own = at[1] * wide + at[0];
        let origin = [(at[0] * TILE) as i32, (at[1] * TILE) as i32];
        let corner = [origin[0] - APRON as i32, origin[1] - APRON as i32];
        let size = [(s.size[0] - at[0] * TILE).min(TILE), (s.size[1] - at[1] * TILE).min(TILE)];
        let Room { tile, clear, memory, row, half, color } = room;
        color.iter_mut().for_each(|c| c.resize(STRIDE * ROWS, 0.0));
        tile.depth.fill(0.0);
        tile.ids.fill(0);
        for (n, shard) in shards.iter().enumerate() {
            for i in &shard.bins[own] {
                fill::<W>(&shard.tris[*i as usize], id_of(n, *i), &mut tile.depth, Some(&mut tile.ids), STRIDE, corner, [ROWS as i32; 2], 0.0);
            }
        }
        let marks: Vec<&Marked> = whole.marks.iter().filter(|m| m.is_in(origin, size)).collect();
        memory.clear();
        for y in 0..size[1] {
            let start = (y + APRON) * STRIDE + APRON;
            // Neighbours that belong to one triangle.
            let runs = |x: &mut usize| {
                let from = *x;
                let id = *tile.ids[start..start + size[0]].get(from)?;
                while *x < size[0] && tile.ids[start + *x] == id {
                    *x += 1;
                }
                Some((id, from, *x - from))
            };
            let (mut x, mut has_sky, mut last) = (0, false, 0);
            while let Some((id, from, count)) = runs(&mut x) {
                if id == 0 {
                    has_sky = true;
                    continue;
                }
                let (shard, tri) = whole.of_id(id);
                let run = Run { id, shard, tri, at: [from, y], count };
                row.take::<W>(&run, memory, &whole.painter.paints[tri.paint as usize], s, whole.pictures, &marks, origin, |_, _| {});
                last = from + count;
            }
            for x in (0..last).step_by(LANES).filter(|x| !has_sky || tile.ids[start + x..start + x + LANES].iter().any(|id| *id != 0)) {
                put(color, start + x, row.light::<W>(x, s));
            }
            let mut x = 0;
            while let Some((id, from, count)) = runs(&mut x).filter(|_| has_sky) {
                if id == 0 {
                    let place = [origin[0] + from as i32, origin[1] + y as i32];
                    // It may not paint over what comes next in the row.
                    sky_row::<W>(s, place, count, |k, c| mix(color, start + from + k, c, W::all(1.0), count - k));
                }
            }
        }
        let mut mixes = [0; TILE * TILE];
        find(tile, color, shards, origin, size, s.size, &mut mixes);
        for (y, row) in mixes.chunks_exact(TILE).enumerate().take(size[1]) {
            whole.to.mixes.write(((origin[1] as usize + y) * s.size[0] + origin[0] as usize) as u64, &row[..size[0]]);
        }
        if s.line > 0.0 {
            lines::<W>(s, tile, color, size);
        }
        // What one sees through, far ones first: things are sorted so, and each shard has whole things.
        let mut list: Vec<(i32, u32)> = Vec::new();
        for (n, shard) in shards.iter().enumerate() {
            // In centimetres.
            let far = |i: u32| (whole.painter.paints[shard.tris[i as usize].paint as usize].far * -100.0) as i32;
            list.extend(shard.bins[wide * high + own].iter().map(|i| (far(*i), id_of(n, *i))));
        }
        list.sort_unstable();
        for (_, id) in list {
            whole.see_through::<W>(id, tile, clear, (memory, row), color, origin, size);
        }
        if let Some(air) = s.air {
            air.puffs::<W>(own, s, half, &tile.depth, color, origin, size);
        }
        whole.write::<W>(tile, color, at, size, told);
    }
}

impl Whole<'_> {
    /// One triangle that lets one see what is behind it.
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    fn see_through<W: Wide>(&self, id: u32, tile: &Tile, clear: &mut Tile, (memory, own): (&mut Memory, &mut Row), color: &mut [Vec<f32>; 3], origin: [i32; 2], size: [usize; 2]) {
        let (shard, tri) = self.of_id(id);
        let [l, u, r, b] = tri.bounds.map(|v| v as i32);
        let part = |from: i32, to: i32, i: usize| (from - origin[i]).max(0) as usize..((to - origin[i] + 1).max(0) as usize).min(size[i]);
        let (rows, columns) = (part(u, b, 1), part(l, r, 0));
        for y in rows.clone() {
            let row = (y + APRON) * STRIDE;
            clear.depth[row..row + STRIDE].copy_from_slice(&tile.depth[row..row + STRIDE]);
            clear.ids[row..row + STRIDE].fill(0);
        }
        let corner = [origin[0] - APRON as i32, origin[1] - APRON as i32];
        fill::<W>(tri, id, &mut clear.depth, Some(&mut clear.ids), STRIDE, corner, [ROWS as i32; 2], 0.0);
        let paint = &self.painter.paints[tri.paint as usize];
        for y in rows {
            let row = (y + APRON) * STRIDE + APRON;
            let mut x = columns.start;
            while x < columns.end {
                if clear.ids[row + x] != id {
                    x += 1;
                    continue;
                }
                let start = x;
                while x < columns.end && clear.ids[row + x] == id {
                    x += 1;
                }
                let part = Run { id, shard, tri, at: [start, y], count: x - start };
                if paint.how != How::Lit {
                    let put = |k: usize, c: [W; 3], solid: W| mix(color, row + start + k, c, solid, x - start - k);
                    sheet_row::<W>(&part, memory, paint, self.s, self.pictures, origin, put);
                    continue;
                }
                let mut solid = [1.0; TILE + LANES];
                own.take::<W>(&part, memory, paint, self.s, self.pictures, &[], origin, |k, a| a.store(&mut solid[k..k + LANES]));
                for k in (0..x - start).step_by(LANES) {
                    mix(color, row + start + k, own.light::<W>(start + k, self.s), W::load(&solid[k..]), x - start - k);
                }
            }
        }
    }

    /// Turns light into bytes and writes them down.
    #[inline(always)]
    fn write<W: Wide>(&self, tile: &Tile, color: &[Vec<f32>; 3], at: [usize; 2], size: [usize; 2], told: &mut Told) {
        let (s, to) = (self.s, self.to);
        let mut bytes = [0u32; TILE + LANES];
        let [left, top] = [at[0] * TILE, at[1] * TILE];
        let most = W::all(s.tone.shines_from());
        let mut shines = false;
        for y in 0..size[1] {
            let row = (y + APRON) * STRIDE + APRON;
            let glow = s.glow.map(|g| g.row(at[0], top + y)).filter(|g| g.is_seen);
            for x in (0..size[0]).step_by(LANES) {
                let mut light: [W; 3] = each_of!(i => W::load(&color[i][row + x..]));
                shines |= W::any(bright(light).above(most));
                if let Some(glow) = &glow {
                    glow.add(&mut light, x);
                }
                let shown = W::whole_array(s.tone.shown(light, left + x, top + y));
                for (to, v) in bytes[x..x + LANES].iter_mut().zip(shown) {
                    *to = v as u32;
                }
            }
            let first = ((top + y) * s.size[0] + left) as u64;
            to.colors.write(first * 4, &bytes[..size[0]]);
            if let Some(depth) = to.depth {
                depth.write(first * 4, &tile.depth[row..row + size[0]]);
            }
            if let Some(owners) = to.owners {
                let mut whose = [[0u32; 2]; TILE];
                for (to, id) in whose.iter_mut().zip(&tile.ids[row..row + size[0]]).filter(|(_, id)| **id != 0) {
                    to[0] = self.painter.paints[self.of_id(*id).1.paint as usize].instance + 1;
                }
                owners.write(first * 8, &whose[..size[0]]);
            }
            if y % 16 == 7 {
                for x in (7..size[0]).step_by(16) {
                    let bright = color[0][row + x] * 0.2126 + color[1][row + x] * 0.7152 + color[2][row + x] * 0.0722;
                    let off = [(left + x) as f32 / s.size[0] as f32 - 0.5, (top + y) as f32 / s.size[1] as f32 - 0.5];
                    let w = (-3.0 * (off[0] * off[0] + off[1] * off[1])).exp();
                    told.light[0] += w * bright.max(1e-3).log2();
                    told.light[1] += w;
                }
            }
        }
        if shines {
            told.glow = Some(crate::paint_glow::blocks(color, size, s.tone.shines_from()));
        }
    }
}

fn id_of(shard: usize, tri: u32) -> u32 {
    (shard as u32) << 28 | (tri + 1)
}

/// Eight pixels. What is too much is painted over by what comes next in the row.
#[inline(always)]
fn put<W: Wide>(color: &mut [Vec<f32>; 3], at: usize, c: [W; 3]) {
    for i in 0..3 {
        c[i].store(&mut color[i][at..at + LANES]);
    }
}

/// The same, but only the first `count`, and not more than `solid`.
#[inline(always)]
fn mix<W: Wide>(color: &mut [Vec<f32>; 3], at: usize, c: [W; 3], solid: W, count: usize) {
    let solid = W::pick(W::all(count as f32).above(W::count()), solid, W::all(0.0));
    for i in 0..3 {
        let to = &mut color[i][at..at + LANES];
        W::load(to).mix(c[i], solid).store(to);
    }
}
