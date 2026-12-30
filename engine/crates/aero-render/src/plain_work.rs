//! From the list of things to one list of corners: which of them are seen, how finely, in which order. All cores share the
//! work, and the graphics card, if there is one, gets only triangles that are in the picture.
use crate::camera::Sight;
use crate::data::{Instance, LightData, MaterialData, Rows, HOLES, RAW, THIN};
use crate::paint_setup::Vert;
use crate::plain_mesh::Lean;
use crate::plain_turn::{Turned, View};
use crate::Result;
use aero_gpu::{Commands, Slice};
use aero_jobs::Pool;
use aero_math::{Vec2, Vec3, Vec4};
use std::cell::RefCell;
use std::rc::Rc;

/// A corner as the shaders get it. Matches `plain.glsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Corner {
    clip: [f32; 4],
    at: [f32; 3],
    /// Three 16-bit numbers, and how much of its own colour it shines: 256 is once.
    normal: [i16; 3],
    glow: u16,
    /// Roots of its colour, and how solid it is.
    tone: [u8; 4],
    /// Roots of the lamps' light, of which 1 is `LAMP_MOST`, and how smooth it is.
    lamp: [u8; 4],
    uv: Vec2,
    /// The number of the instance, plus 1.
    owner: u32,
    image: u32,
}

/// A corner that only throws a shadow.
type Dark = [f32; 3];

pub(crate) const LAMP_MOST: f32 = 16.0;
/// Metres between corners, about, from which on lamps are worked out for each pixel.
const LAMP_GAP: f32 = 0.3;

/// How things are drawn, in this order.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Kind {
    Solid,
    /// With a picture, perhaps with holes.
    Pictured,
    /// What lets one see through comes last, far ones first.
    Clear,
}

/// What the material and the mesh make of a corner.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Look {
    pub kind: Kind,
    /// Roots.
    color: [f32; 3],
    pub solid: f32,
    pub glow: f32,
    pub smooth: f32,
    pub image: u32,
    repeat: Vec2,
}

fn look_of(m: &MaterialData) -> Look {
    // What shines in another colour than its own takes the colour of its light: beside that, nobody sees the rest.
    let own = m.color.xyz();
    let shine = own * m.glow + m.shine;
    let most = shine.x.max(shine.y).max(shine.z);
    let (color, glow) = if m.shine != Vec3::ZERO && most > 0.0 {
        // Bright light goes on being its own colour, and dark light lets the thing be seen.
        let part = most / (most + 0.3);
        let hue = shine * (1.0 / most);
        let mixed = own + (hue - own) * part;
        (mixed, most / mixed.x.max(mixed.y).max(mixed.z).max(1e-3))
    } else {
        (own, m.glow)
    };
    let holed = m.flags & (HOLES | THIN) != 0;
    let kind = match () {
        _ if m.clear > 0.01 || m.flags & THIN != 0 || m.color.w < 0.99 && !holed => Kind::Clear,
        // Holes need a look at each pixel, as glass does.
        _ if holed && m.images[0] != 0 => Kind::Clear,
        _ if m.images[0] != 0 => Kind::Pictured,
        _ => Kind::Solid,
    };
    let solid = if kind == Kind::Clear { m.color.w * (1.0 - m.clear * 0.8) } else { 1.0 };
    Look { kind, color: color.to_array().map(|c| c.max(0.0).sqrt()), solid, glow, smooth: (1.0 - m.roughness).clamp(0.0, 1.0), image: m.images[0], repeat: m.repeat }
}

/// Vertices that bones have moved, still in the model's own space.
#[derive(Default)]
pub(crate) struct Moved {
    pub at: [Vec<f32>; 3],
    pub normal: [Vec<f32>; 3],
}

/// One mesh to draw.
pub(crate) struct Item {
    pub instance: u32,
    pub version: u32,
    pub look: Look,
    /// Metres from the eye.
    pub far: f32,
    /// Where its corners begin, and its triangles.
    first: u32,
    pub lamps: [u8; 4],
    pub lamp_count: u8,
    /// Its corners are too far apart for the light of lamps.
    pub has_lit_pixels: bool,
    is_raw: bool,
}

/// What is drawn: instances, their meshes and what was bent for them.
pub(crate) struct Things<'a> {
    pub instances: &'a [Instance],
    pub leans: &'a [Shape],
    pub materials: &'a [MaterialData],
    pub lights: &'a [LightData],
}

/// The vertices of a mesh: those of the model, or some that were bent for this picture.
#[derive(Clone)]
pub(crate) struct Shape {
    pub lean: Rc<Lean>,
    pub moved: Option<Rc<Moved>>,
    /// Around it where it is now, in its own space.
    pub sphere: Vec4,
    /// Only this version and coarser ones were bent.
    pub finest: usize,
}

impl Shape {
    pub fn still(lean: &Rc<Lean>) -> Shape {
        Shape { lean: lean.clone(), moved: None, sphere: lean.sphere, finest: 0 }
    }
    fn version(&self, error: f32) -> u32 {
        self.lean.version(error).max(self.finest) as u32
    }
    pub fn at(&self) -> &[Vec<f32>; 3] {
        self.moved.as_ref().map_or(&self.lean.at, |m| &m.at)
    }
    pub fn normal(&self) -> &[Vec<f32>; 3] {
        self.moved.as_ref().map_or(&self.lean.normal, |m| &m.normal)
    }
}

/// A row of triangles in the list of corners: where it starts, and how many corners.
pub(crate) type Run = (u32, u32);

/// What came out: vertices and corners on the GPU.
#[derive(Clone, Copy)]
pub(crate) struct Seen {
    pub vertices: u64,
    pub corners: Slice,
    /// One for each `Kind`.
    pub runs: [Run; 3],
    pub triangles: u32,
}

#[derive(Default)]
pub(crate) struct Work {
    items: Vec<Item>,
    corners: Vec<u32>,
}

thread_local! {
    static TURNED: RefCell<Turned> = RefCell::default();
}

/// So many corners are written at once.
const BLOCK: usize = 32;

fn sphere_of(shape: &Shape, instance: &Instance) -> (Vec3, f32) {
    let s = shape.sphere;
    let p = Vec4::new(s.x, s.y, s.z, 1.0);
    (Vec3::new(instance.rows[0].dot(p), instance.rows[1].dot(p), instance.rows[2].dot(p)), s.w * instance.size)
}

/// Pixels that a triangle may be off before anybody looks for a finer one.
const WRONG: f32 = 0.7;
/// What is smaller than this many pixels isn't drawn.
const LEAST: f32 = 0.6;

/// A mesh is shared by threads that only read it.
pub(crate) struct Shared<'a, T>(pub &'a T);
// SAFETY: the threads only read numbers behind the counted pointers and never copy or drop one of those.
unsafe impl<T> Sync for Shared<'_, T> {}
impl<T> Shared<'_, T> {
    pub fn get(&self) -> &T {
        self.0
    }
}

impl Work {
    /// Finds what the eye sees, turns it and writes it down. `own` isn't drawn: whose eyes these are.
    pub fn see(&mut self, c: &mut Commands, pool: &Pool, things: &Things, sight: &Sight, view: &View) -> Result<Seen> {
        self.choose(things, sight);
        let (mut vertices, mut room) = (0, 0);
        for item in &mut self.items {
            let version = &things.leans[things.instances[item.instance as usize].mesh as usize].lean.versions[item.version as usize];
            item.first = vertices;
            vertices += version.vertices;
            room += version.corners.len();
        }
        let to = c.room((vertices as usize * std::mem::size_of::<Corner>()) as u64)?;
        self.corners.resize(room.max(self.corners.len()), 0);
        // Each has its own part of the list.
        let mut rest = &mut self.corners[..];
        let mut jobs = Vec::with_capacity(self.items.len());
        for item in &self.items {
            let version = &things.leans[things.instances[item.instance as usize].mesh as usize].lean.versions[item.version as usize];
            let (own, others) = std::mem::take(&mut rest).split_at_mut(version.corners.len());
            rest = others;
            jobs.push((item, own, 0usize));
        }
        let shared = Shared(things);
        pool.slices(&mut jobs, 4, |_, some| {
            TURNED.with_borrow_mut(|turned| {
                for (item, own, count) in some {
                    *count = draw_one(turned, shared.get(), item, view, &to, own);
                }
            });
        });
        let total: usize = jobs.iter().map(|j| j.2).sum();
        let corners = c.room(total.max(1) as u64 * 4)?;
        let (mut runs, mut at) = ([(0, 0); 3], 0u32);
        for (item, own, count) in &jobs {
            corners.write(at as u64 * 4, &own[..*count]);
            let run = &mut runs[item.look.kind as usize];
            if run.1 == 0 {
                run.0 = at;
            }
            run.1 += *count as u32;
            at += *count as u32;
        }
        Ok(Seen { vertices: to.address, corners, runs, triangles: at / 3 })
    }

    /// Finds what the eye sees, near things first.
    pub fn seen_items(&mut self, things: &Things, sight: &Sight) -> &[Item] {
        self.choose(things, sight);
        &self.items
    }

    /// The same for the sun, see `shade`.
    pub fn dark_items(&mut self, things: &Things, planes: &[Vec4], texel: f32, wanted: &dyn Fn(&Instance) -> bool) -> &[Item] {
        self.choose_dark(things, planes, texel, wanted);
        &self.items
    }

    fn choose(&mut self, things: &Things, sight: &Sight) {
        self.items.clear();
        for (number, instance) in things.instances.iter().enumerate() {
            let shape = &things.leans[instance.mesh as usize];
            if shape.lean.versions.is_empty() {
                continue;
            }
            let (middle, radius) = sphere_of(shape, instance);
            if sight.planes.iter().any(|p| p.xyz().dot(middle) + p.w < -radius) {
                continue;
            }
            let far = (middle - sight.eye).length();
            // Pixels for a metre there.
            let pixels = if sight.is_flat { sight.detail } else { sight.detail / (far - radius).max(sight.near) };
            if radius * pixels < LEAST {
                continue;
            }
            let look = look_of(&things.materials[instance.material as usize]);
            if look.solid <= 0.0 {
                continue;
            }
            let version = shape.version(WRONG / pixels / instance.size.max(1e-6));
            let (lamps, lamp_count) = nearest_lamps(things.lights, middle, radius);
            let is_raw = things.materials[instance.material as usize].flags & RAW != 0;
            let corners = shape.lean.versions[version as usize].vertices as f32;
            let has_lit_pixels = lamp_count > 0 && radius > LAMP_GAP * corners.sqrt();
            self.items.push(Item { instance: number as u32, version, look, far: far - radius * 0.5, first: 0, lamps, lamp_count, has_lit_pixels, is_raw });
        }
        // Near ones first, so that what they hide costs little.
        self.items.sort_unstable_by(|a, b| {
            let far = |i: &Item| if i.look.kind == Kind::Clear { -i.far } else { i.far };
            a.look.kind.cmp(&b.look.kind).then(far(a).total_cmp(&far(b)))
        });
    }
}

/// The four lamps that send most light there.
fn nearest_lamps(all: &[LightData], middle: Vec3, radius: f32) -> ([u8; 4], u8) {
    let (mut out, mut much, mut count) = ([0u8; 4], [0.0f32; 4], 0);
    for (i, l) in all.iter().enumerate().take(255) {
        let gap = ((l.position - middle).length() - radius).max(0.0);
        if gap >= l.reach {
            continue;
        }
        let gives = l.color.x.max(l.color.y).max(l.color.z) / (gap * gap + 1.0);
        let place = much.iter().position(|m| gives > *m);
        if let Some(at) = place {
            for k in (at + 1..4).rev() {
                (out[k], much[k]) = (out[k - 1], much[k - 1]);
            }
            (out[at], much[at]) = (i as u8, gives);
            count = (count + 1).min(4);
        }
    }
    (out, count)
}

/// Light of a lamp on a matt surface. Matches `lamp_at` in bsdf.glsl.
pub(crate) fn lamp(light: &LightData, at: Vec3, normal: Vec3) -> Vec3 {
    let to = light.position - at;
    let far2 = to.length_squared().max(1e-6);
    let part = far2 / (light.reach * light.reach);
    if part >= 1.0 {
        return Vec3::ZERO;
    }
    let way = to * (1.0 / far2.sqrt());
    // Without the shadows of the thing itself, light that wraps around a little looks softer than an edge.
    let faces = ((normal.dot(way) + 0.15) / 1.15).max(0.0);
    let mut fades = (1.0 - part * part) * (1.0 - part * part) / far2.max(light.size * light.size + 1e-4) * faces;
    if light.cone > -1.0 {
        let k = ((-way.dot(light.forward) - light.cone) / ((1.0 - light.cone) * 0.15).max(1e-4)).clamp(0.0, 1.0);
        fades *= k * k * (3.0 - 2.0 * k);
    }
    light.color * (fades * std::f32::consts::FRAC_1_PI)
}

fn byte(part: f32) -> u8 {
    (part * 255.0 + 0.5) as u8
}

fn draw_one(turned: &mut Turned, things: &Things, item: &Item, view: &View, to: &Slice, own: &mut [u32]) -> usize {
    let instance = &things.instances[item.instance as usize];
    let shape = &things.leans[instance.mesh as usize];
    let version = &shape.lean.versions[item.version as usize];
    let count = version.vertices as usize;
    turned.turn(shape.at(), Some(shape.normal()), count, &instance.rows, view);
    let corners = turned.seen(version, item.first, is_mirrored(&instance.rows), item.look.kind == Kind::Clear, own);
    if corners == 0 {
        return 0;
    }
    let (look, tones) = (&item.look, &shape.lean.tones);
    let color = look.color;
    let plain = [byte(color[0].min(1.0)), byte(color[1].min(1.0)), byte(color[2].min(1.0)), byte(look.solid)];
    let glow = (look.glow * 256.0).clamp(0.0, 65535.0) as u16;
    let lamps = &item.lamps[..item.lamp_count as usize];
    let smooth = byte(look.smooth);
    let mut block = [Corner::default(); BLOCK];
    for first in (0..count).step_by(BLOCK) {
        let some = (count - first).min(BLOCK);
        for (i, out) in (first..).zip(&mut block[..some]) {
            let normal = [turned.normal[0][i], turned.normal[1][i], turned.normal[2][i]];
            let at = [turned.at[0][i], turned.at[1][i], turned.at[2][i]];
            let tone = match tones.get(i) {
                // Its colour is all there is.
                Some(t) if item.is_raw && t[3] < 13 => [root(t[0]), root(t[1]), root(t[2])].map(|v| byte(v)),
                Some(t) => [byte((root(t[0]) * color[0]).min(1.0)), byte((root(t[1]) * color[1]).min(1.0)), byte((root(t[2]) * color[2]).min(1.0))],
                None => [plain[0], plain[1], plain[2]],
            };
            let mut lit = [0; 4];
            if !lamps.is_empty() {
                let (p, n) = (Vec3::from_array(at), Vec3::from_array(normal));
                let sum = lamps.iter().fold(Vec3::ZERO, |sum, l| sum + lamp(&things.lights[*l as usize], p, n));
                let one = |v: f32| byte((v / LAMP_MOST).sqrt().min(1.0));
                lit = [one(sum.x), one(sum.y), one(sum.z), 0];
            }
            lit[3] = smooth;
            let uv = shape.lean.uv[i];
            *out = Corner {
                clip: [turned.clip[0][i], turned.clip[1][i], turned.clip[2][i], turned.clip[3][i]],
                at,
                normal: normal.map(|v| (v * 32767.0) as i16),
                glow,
                tone: [tone[0], tone[1], tone[2], plain[3]],
                lamp: lit,
                uv: Vec2::new(uv.x * look.repeat.x, uv.y * look.repeat.y),
                owner: item.instance + 1,
                image: look.image,
            };
        }
        let size = std::mem::size_of::<Corner>();
        to.write((item.first as usize + first) as u64 * size as u64, &block[..some]);
    }
    corners
}

/// One corner for the processor's own painting.
#[inline(always)]
pub(crate) fn glare(turned: &Turned, things: &Things, item: &Item, i: usize) -> Vert {
    let instance = &things.instances[item.instance as usize];
    let lean = &things.leans[instance.mesh as usize].lean;
    let at = [turned.at[0][i], turned.at[1][i], turned.at[2][i]];
    let normal = [turned.normal[0][i], turned.normal[1][i], turned.normal[2][i]];
    let color = item.look.color.map(|c| c * c);
    let tone = match lean.tones.get(i) {
        Some(t) if item.is_raw && t[3] < 13 => [t[0], t[1], t[2]].map(|v| v as f32 / 255.0),
        Some(t) => std::array::from_fn(|k| t[k] as f32 * (1.0 / 255.0) * color[k]),
        None => color,
    };
    let lamps = &item.lamps[..if item.has_lit_pixels { 0 } else { item.lamp_count as usize }];
    let lit = lamps.iter().fold(Vec3::ZERO, |sum, l| sum + lamp(&things.lights[*l as usize], Vec3::from_array(at), Vec3::from_array(normal)));
    let uv = lean.uv[i];
    Vert {
        clip: [turned.clip[0][i], turned.clip[1][i], turned.clip[2][i], turned.clip[3][i]],
        at,
        normal,
        tone,
        lamp: lit.to_array(),
        uv: [uv.x * item.look.repeat.x, uv.y * item.look.repeat.y],
    }
}

/// The root of a byte that stands for 0 to 1.
#[inline(always)]
fn root(byte: u8) -> f32 {
    static ROOTS: [f32; 256] = roots();
    ROOTS[byte as usize]
}

const fn roots() -> [f32; 256] {
    let (mut out, mut i) = ([0.0; 256], 1);
    while i < 256 {
        // Heron's way, as there are no roots before the program runs.
        let (v, mut r, mut k) = (i as f32 / 255.0, 1.0, 0);
        while k < 12 {
            r = 0.5 * (r + v / r);
            k += 1;
        }
        out[i] = r;
        i += 1;
    }
    out
}

pub(crate) fn is_mirrored(rows: &Rows) -> bool {
    let [a, b, c] = rows.map(|r| r.xyz());
    a.dot(b.cross(c)) < 0.0
}

/// Corners for a map of shadows: vertices of three numbers, and triangles.
#[derive(Clone, Copy)]
pub(crate) struct Darks {
    pub vertices: u64,
    pub corners: Slice,
    pub count: u32,
}

impl Work {
    /// Finds what throws a shadow. Gives the number of vertices and corners.
    fn choose_dark(&mut self, things: &Things, planes: &[Vec4], texel: f32, wanted: &dyn Fn(&Instance) -> bool) -> (u32, usize) {
        self.items.clear();
        let (mut vertices, mut room) = (0, 0);
        for (number, instance) in things.instances.iter().enumerate().filter(|i| wanted(i.1)) {
            let shape = &things.leans[instance.mesh as usize];
            let m = &things.materials[instance.material as usize];
            if shape.lean.versions.is_empty() || m.clear > 0.3 || m.color.w < 0.5 {
                continue;
            }
            let (middle, radius) = sphere_of(shape, instance);
            if radius < texel * 0.7 || planes.iter().any(|p| p.xyz().dot(middle) + p.w < -radius) {
                continue;
            }
            let version = shape.version(texel * 0.7 / instance.size.max(1e-6));
            let v = &shape.lean.versions[version as usize];
            let look = Look { kind: Kind::Solid, color: [0.0; 3], solid: 1.0, glow: 0.0, smooth: 0.0, image: 0, repeat: Vec2::ONE };
            self.items.push(Item { instance: number as u32, version, look, far: 0.0, first: vertices, lamps: [0; 4], lamp_count: 0, has_lit_pixels: false, is_raw: false });
            vertices += v.vertices;
            room += v.corners.len();
        }
        (vertices, room)
    }

    /// Everything that throws a shadow into the square that the sun looks at. `wanted` says which instances count.
    pub fn shade(&mut self, c: &mut Commands, pool: &Pool, things: &Things, view: &View, planes: &[Vec4], texel: f32, wanted: impl Fn(&Instance) -> bool) -> Result<Darks> {
        let (vertices, room) = self.choose_dark(things, planes, texel, &wanted);
        let to = c.room((vertices as usize * std::mem::size_of::<Dark>()) as u64)?;
        self.corners.resize(room.max(self.corners.len()), 0);
        let mut rest = &mut self.corners[..];
        let mut jobs = Vec::with_capacity(self.items.len());
        for item in &self.items {
            let version = &things.leans[things.instances[item.instance as usize].mesh as usize].lean.versions[item.version as usize];
            let (own, others) = std::mem::take(&mut rest).split_at_mut(version.corners.len());
            rest = others;
            jobs.push((item, own, 0usize));
        }
        let shared = Shared(things);
        pool.slices(&mut jobs, 4, |_, some| {
            TURNED.with_borrow_mut(|turned| {
                for (item, own, count) in some {
                    *count = darken(turned, shared.get(), item, view, &to, own);
                }
            });
        });
        let total: usize = jobs.iter().map(|j| j.2).sum();
        let corners = c.room(total.max(1) as u64 * 4)?;
        let mut at = 0;
        for (_, own, count) in &jobs {
            corners.write(at * 4, &own[..*count]);
            at += *count as u64;
        }
        Ok(Darks { vertices: to.address, corners, count: total as u32 })
    }
}

fn darken(turned: &mut Turned, things: &Things, item: &Item, view: &View, to: &Slice, own: &mut [u32]) -> usize {
    let instance = &things.instances[item.instance as usize];
    let shape = &things.leans[instance.mesh as usize];
    let version = &shape.lean.versions[item.version as usize];
    let count = version.vertices as usize;
    turned.turn(shape.at(), None, count, &instance.rows, view);
    // The sides that the sun meets are the ones that throw the shadow, moved back a little.
    let corners = turned.seen(version, item.first, is_mirrored(&instance.rows), false, own);
    if corners == 0 {
        return 0;
    }
    let mut block = [[0.0; 3]; BLOCK];
    for first in (0..count).step_by(BLOCK) {
        let some = (count - first).min(BLOCK);
        for (i, out) in (first..).zip(&mut block[..some]) {
            *out = [turned.clip[0][i], turned.clip[1][i], turned.clip[2][i]];
        }
        to.write((item.first as usize + first) as u64 * 12, &block[..some]);
    }
    corners
}

#[cfg(test)]
#[path = "plain_work_tests.rs"]
mod tests;
