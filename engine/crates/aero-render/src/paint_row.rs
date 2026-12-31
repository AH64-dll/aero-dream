//! Lights rows of pixels: some that belong to one triangle, or to the sky.
use crate::paint::{How, Paint, Scenery, Shard};
use crate::paint_light::{each_of, three, Surface};
use crate::paint_marks::Marked;
use crate::paint_pictures::Pictures;
use crate::paint_setup::{Tri, Vert, GRID};
use crate::paint_sky::spot;
use crate::paint_tile::{Tile, APRON, STRIDE, TILE};
use crate::surfaces::Slopes;
use crate::wide::{Wide, LANES};
use aero_math::{Vec2, Vec3};

const NUMBERS: usize = 14;
/// Triangles that a tile remembers while it goes on to its next row.
const KNOWN: usize = 256;
/// Numbers of a plane in a row of a tile, with room for lanes that start at its end.
const WIDE: usize = TILE + 2 * LANES;

/// A triangle in a tile: how its numbers change over it, and what its corners count at each pixel.
#[derive(Clone, Copy)]
struct Known {
    id: u32,
    /// The first corner's numbers, and the ways from there to the other two.
    first: [f32; NUMBERS],
    ways: [[f32; NUMBERS]; 2],
    /// How much each corner counts at the tile's first pixel, times a number that all three share, and how that
    /// changes to the right and down.
    start: [f32; 3],
    right: [f32; 3],
    down: [f32; 3],
    mean: Vec3,
    sheet: u32,
}

#[inline(always)]
fn numbers(v: &Vert) -> [f32; NUMBERS] {
    let ([a, b, c], [d, e, f], [g, h, i], [j, k, l], [m, n]) = (v.at, v.normal, v.tone, v.lamp, v.uv);
    [a, b, c, d, e, f, g, h, i, j, k, l, m, n]
}

impl Known {
    const NONE: Known = Known { id: 0, first: [0.0; NUMBERS], ways: [[0.0; NUMBERS]; 2], start: [0.0; 3], right: [0.0; 3], down: [0.0; 3], mean: Vec3::ZERO, sheet: 0 };

    #[inline(always)]
    fn new(id: u32, shard: &Shard, t: &Tri, origin: [i32; 2], eye: Vec3) -> Known {
        let v = [&shard.verts[t.corners[0] as usize], &shard.verts[t.corners[1] as usize], &shard.verts[t.corners[2] as usize]];
        let (mut a, mut b, mut c) = (numbers(v[0]), numbers(v[1]), numbers(v[2]));
        let from = Vec3::from_array;
        let flat = (from(v[1].at) - from(v[0].at)).cross(from(v[2].at) - from(v[0].at));
        let mut mean = from(v[0].normal) + from(v[1].normal) + from(v[2].normal);
        // From behind, a sheet has its other normal: the side of the flat triangle that its normals are on, against
        // the side that the eye is on.
        if flat.dot(mean) * flat.dot(eye - from(v[0].at)) < 0.0 {
            mean = -mean;
            [&mut a, &mut b, &mut c].into_iter().for_each(|n| n[3..6].iter_mut().for_each(|n| *n = -*n));
        }
        for i in 0..NUMBERS {
            b[i] -= a[i];
            c[i] -= a[i];
        }
        let (mut start, mut right, mut down) = ([0.0; 3], [0.0; 3], [0.0; 3]);
        for i in 0..3 {
            let (e, over) = (&t.edges[i], t.over_area / v[i].clip[3]);
            let at = e.a as i64 * (origin[0] * GRID + GRID / 2) as i64 + e.b as i64 * (origin[1] * GRID + GRID / 2) as i64 + e.c;
            (start[i], right[i], down[i]) = (at as f32 * over, (e.a * GRID) as f32 * over, (e.b * GRID) as f32 * over);
        }
        Known { id, first: a, ways: [b, c], start, right, down, mean, sheet: v[0].sheet }
    }

    /// How much the second and the third corner count at eight pixels.
    #[inline(always)]
    fn shares<W: Wide>(&self, x: usize, y: usize) -> (W, W) {
        let (x, y) = (W::count() + W::all(x as f32), y as f32);
        let [a, b, c]: [W; 3] = each_of!(i => x.times_plus(W::all(self.right[i]), W::all(self.start[i] + self.down[i] * y)));
        let over = W::all(1.0) / (a + b + c);
        (b * over, c * over)
    }

    #[inline(always)]
    fn at<W: Wide>(&self, i: usize, (p, q): (W, W)) -> W {
        p.times_plus(W::all(self.ways[0][i]), q.times_plus(W::all(self.ways[1][i]), W::all(self.first[i])))
    }

    /// How its place on a picture changes from pixel to pixel around one of them: to the right, and down.
    #[inline(always)]
    fn slopes(&self, x: f32, y: f32, much: f32) -> Slopes {
        let [a, b, c]: [f32; 3] = each_of!(i => self.start[i] + self.right[i] * x + self.down[i] * y);
        let over = 1.0 / (a + b + c);
        let (p, q) = (b * over, c * over);
        let along = |way: &[f32; 3]| {
            let sum = way[0] + way[1] + way[2];
            let (p, q) = ((way[1] - p * sum) * over * much, (way[2] - q * sum) * over * much);
            [p * self.ways[0][12] + q * self.ways[1][12], p * self.ways[0][13] + q * self.ways[1][13]]
        };
        [along(&self.right), along(&self.down)]
    }

    #[inline(always)]
    fn three<W: Wide>(&self, i: usize, at: (W, W)) -> [W; 3] {
        [self.at(i, at), self.at(i + 1, at), self.at(i + 2, at)]
    }
}

/// The triangles of the last rows. Neighbouring rows show nearly the same ones.
pub(crate) struct Memory {
    known: Box<[Known; KNOWN]>,
}

impl Default for Memory {
    fn default() -> Self {
        Memory { known: Box::new([Known::NONE; KNOWN]) }
    }
}

impl Memory {
    /// Another tile, or another picture.
    pub fn clear(&mut self) {
        self.known.iter_mut().for_each(|k| k.id = 0);
    }

    #[inline(always)]
    fn of(&mut self, r: &Run, origin: [i32; 2], eye: Vec3) -> &Known {
        let known = &mut self.known[(r.id ^ r.id >> 20) as usize % KNOWN];
        if known.id != r.id {
            *known = Known::new(r.id, r.shard, r.tri, origin, eye);
        }
        known
    }
}

/// Some neighbours in a row that show one triangle.
pub(crate) struct Run<'a> {
    pub id: u32,
    pub shard: &'a Shard,
    pub tri: &'a Tri,
    /// In the tile.
    pub at: [usize; 2],
    pub count: usize,
}

/// All that light needs to know about a row of pixels: place, normal, colour, light of lamps, how smooth it is and how
/// much it shines. Runs are often shorter than the lanes, so that it pays to light them together.
#[repr(align(32))]
pub(crate) struct Row {
    planes: [[f32; WIDE]; 14],
}

impl Default for Row {
    fn default() -> Self {
        Row { planes: [[0.0; WIDE]; 14] }
    }
}

impl Row {
    /// Writes down what a run shows. Gives how solid it is, eight by eight, which nobody needs to know of solid things.
    #[inline(always)]
    pub fn take<W: Wide>(&mut self, r: &Run, memory: &mut Memory, paint: &Paint, s: &Scenery, pictures: &Pictures, marks: &[&Marked], origin: [i32; 2], mut solid_at: impl FnMut(usize, W)) {
        let known = memory.of(r, origin, Vec3::from_array(s.lights.eye));
        let picture = if paint.image == 0 { None } else { pictures.get(&paint.image) };
        let sheet = if known.sheet == 0 { None } else { s.surfaces.get(known.sheet as usize).and_then(|s| s.as_ref()) };
        let place = [origin[0] + r.at[0] as i32, origin[1] + r.at[1] as i32];
        let is_marked = |m: &&&Marked| m.is_on(paint, place, r.count);
        let has_marks = marks.iter().any(|m| is_marked(&m));
        for off in (0..r.count).step_by(LANES) {
            let x = r.at[0] + off;
            let at = known.shares::<W>(x, r.at[1]);
            let mut surface = Surface { at: known.three(0, at), normal: known.three(3, at), tone: known.three(6, at), lamp: known.three(9, at), smooth: W::all(paint.smooth), shine: W::all(paint.glow) };
            if let Some(picture) = &picture {
                let (c, a) = picture.eight(known.at(12, at), known.at(13, at));
                surface.tone = each_of!(i => surface.tone[i] * c[i]);
                solid_at(off, a * W::all(paint.solid));
            } else if paint.solid < 1.0 {
                solid_at(off, W::all(paint.solid));
            }
            if let Some(sheet) = sheet {
                let middle = (r.count - off).min(LANES) as f32 * 0.5 - 0.5;
                let look = sheet.look(known.slopes(x as f32 + middle, r.at[1] as f32, sheet.over));
                let c = sheet.eight(known.at(12, at) * W::all(sheet.over), known.at(13, at) * W::all(sheet.over), &look);
                surface.tone = each_of!(i => surface.tone[i] * c[i]);
            }
            if has_marks {
                for m in marks.iter().filter(is_marked) {
                    m.put_on(&mut surface, known.mean);
                }
            }
            for l in paint.lamps() {
                s.lamps[l as usize].add(&mut surface, &s.lights.eye, s.lights.bands > 0.0);
            }
            let Surface { at: [a, b, c], normal: [d, e, f], tone: [g, h, i], lamp: [j, k, l], smooth, shine } = surface;
            for (plane, v) in self.planes.iter_mut().zip([a, b, c, d, e, f, g, h, i, j, k, l, smooth, shine]) {
                v.store(&mut plane[x..x + LANES]);
            }
        }
    }

    /// The light of eight pixels from `x` on.
    #[inline(always)]
    pub fn light<W: Wide>(&self, x: usize, s: &Scenery) -> [W; 3] {
        let get = |i: usize| W::load(&self.planes[i][x..x + LANES]);
        let three = |i: usize| [get(i), get(i + 1), get(i + 2)];
        let surface = Surface { at: three(0), normal: three(3), tone: three(6), lamp: three(9), smooth: get(12), shine: get(13) };
        let (c, far, way) = s.lights.lit(&surface, &s.steps);
        s.lights.in_fog(c, surface.at[1], way, far)
    }
}

/// Pictures, words and bands: `surface_row` for what no light falls on. How solid it is comes with the lamps' light.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn sheet_row<W: Wide>(r: &Run, memory: &mut Memory, paint: &Paint, s: &Scenery, pictures: &Pictures, origin: [i32; 2], mut put: impl FnMut(usize, [W; 3], W)) {
    let known = memory.of(r, origin, Vec3::from_array(s.lights.eye));
    let (one, none) = (W::all(1.0), W::all(0.0));
    let is_word = paint.how == How::Letter;
    let picture = if is_word { s.pages.get(&paint.image) } else { pictures.get(&paint.image) };
    for off in (0..r.count).step_by(LANES) {
        let at = known.shares::<W>(r.at[0] + off, r.at[1]);
        let get = |i: usize| known.at(i, at);
        let uv = [get(12), get(13)];
        let (mut c, mut solid, mut glow): ([W; 3], W, W) = (known.three(6, at), get(9), W::all(paint.glow));
        match (paint.how, picture) {
            (How::Letter, Some(page)) => {
                let far = page.eight_at(uv[0], uv[1], 0).1;
                // How fast it changes from pixel to pixel says how soft the border of a letter is.
                let beside = known.shares::<W>(r.at[0] + off + 1, r.at[1]);
                let next = page.eight_at(known.at(12, beside), known.at(13, beside), 0).1;
                let blur = ((next - far).size() * W::all(1.2)).more(W::all(0.03));
                let above = |from: f32| ((far - W::all(from)) / (blur + blur) + W::all(0.5)).more(none).less(one);
                let inside = above(0.5);
                let around = if paint.soft > 0.0 { above(0.5 - paint.soft) * W::all(paint.around[3]) } else { none };
                let a = inside.more(around);
                let part = inside / a.more(W::all(1e-4));
                c = each_of!(i => W::all(paint.around[i]).mix(c[i], part));
                solid = solid * a;
            }
            (How::Band, _) => {
                let left = (one - uv[1]).more(none).less(one);
                let border = uv[0].less(one - uv[0]) * W::all(2.0);
                solid = solid * left * left.root() * border.step(0.0, 0.7);
                glow = one.mix(glow, left * left);
            }
            (_, Some(picture)) => {
                let (own, a) = picture.eight(uv[0], uv[1]);
                c = each_of!(i => c[i] * own[i]);
                solid = solid * a;
            }
            _ => {}
        }
        if paint.how != How::Flat {
            c = s.tone.behind(c);
        }
        c = each_of!(i => c[i] * glow);
        if !is_word {
            let at: [W; 3] = known.three(0, at);
            let to = each_of!(i => at[i] - W::all(s.lights.eye[i]));
            let far = (W::dot(to, to) + W::all(1e-9)).root();
            let over = one / far;
            c = s.lights.in_fog(c, at[1], each_of!(i => to[i] * over), far);
        }
        put(off, c, solid);
    }
}

/// Some neighbours in a row that show nothing but the sky.
#[inline(always)]
pub(crate) fn sky_row<W: Wide>(s: &Scenery, [x, y]: [i32; 2], count: usize, mut put: impl FnMut(usize, [W; 3])) {
    let Some(sky) = s.sky else {
        for off in (0..count).step_by(LANES) {
            put(off, three(s.lights.fog_own));
        }
        return;
    };
    let way_at = |x: usize| (s.ways[0] + s.ways[1] * x as f32 + s.ways[2] * y as f32).normalize();
    let parts = W::count() * W::all(1.0 / LANES as f32);
    let mut here = way_at(x as usize);
    let mut from = spot(here);
    for off in (0..count).step_by(LANES) {
        // The places on the map that eight pixels lead to lie on a line, nearly.
        let next = way_at(x as usize + off + LANES);
        let mut end = spot(next);
        if end.x - from.x > 0.5 {
            end.x -= 1.0
        } else if end.x - from.x < -0.5 {
            end.x += 1.0
        }
        let (a, b) = (here.to_array(), next.to_array());
        let way: [W; 3] = each_of!(i => parts.times_plus(W::all(b[i] - a[i]), W::all(a[i])));
        let mut seen = [[0.0; LANES]; 4];
        for k in 0..LANES.min(count - off) {
            let part = k as f32 / LANES as f32;
            let c = sky.at(from.x + (end.x - from.x) * part, from.y + (end.y - from.y) * part);
            (seen[0][k], seen[1][k], seen[2][k], seen[3][k]) = (c[0], c[1], c[2], c[3]);
        }
        let near = W::dot(way, three(s.lights.sun));
        let disc = W::pick(near.above(W::all(s.sun_edge)), W::from(seen[3]) * W::all(12.0 * std::f32::consts::PI), W::all(0.0));
        let c = each_of!(i => W::from(seen[i]).times_plus(W::all(s.sky_light), disc * W::all(s.lights.sun_color[i])));
        let height = way[1].more(W::all(0.0)).times_plus(W::all(4000.0), W::all(s.lights.eye[1]));
        put(off, s.lights.in_fog(c, height, way, W::all(4000.0)));
        (here, from) = (next, if end.x < 0.0 { Vec2::new(end.x + 1.0, end.y) } else { end });
    }
}

/// Dark lines along borders and creases. Depth is even over any flat face, so what differs from the mean of two
/// neighbours is one or the other.
#[inline(always)]
pub(crate) fn lines<W: Wide>(s: &Scenery, tile: &Tile, color: &mut [Vec<f32>; 3], size: [usize; 2]) {
    let o = (s.line + 0.5).max(1.0).min(APRON as f32) as usize;
    let (none, one, two) = (W::all(0.0), W::all(1.0), W::all(2.0));
    let thin = W::all(s.line.min(1.0));
    for y in 0..size[1] {
        let row = (y + APRON) * STRIDE + APRON;
        for at in (row..row + size[0]).step_by(LANES) {
            let get = |at: usize| W::load(&tile.depth[at..]);
            let here = get(at) * two;
            // On the thing in front only, or every line would be there twice.
            let off = (here - get(at - o) - get(at + o)).more(here - get(at - o * STRIDE) - get(at + o * STRIDE));
            let off = off / (here * W::all(0.5)).more(W::all(1e-7)) - W::all(0.02);
            if !W::any(off.above(none)) {
                continue;
            }
            let t = (off * W::all(25.0)).more(none).less(one);
            // Far ones would be a black net.
            let near = (here * W::all(30.0 / s.near)).less(one);
            let much = t * t * (W::all(3.0) - two * t) * near * thin;
            for i in 0..3 {
                let to = &mut color[i][at..at + LANES];
                let v = W::load(to);
                (v + (W::all(s.ink[i]) + v * W::all(s.ink[i] * 0.15) - v) * much).store(to);
            }
        }
    }
}
