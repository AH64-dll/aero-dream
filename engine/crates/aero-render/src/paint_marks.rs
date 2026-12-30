//! Marks on surfaces for the processor. Each kind is a picture that is worked out once, in a few variants, and laid
//! onto surfaces while they are lit. Matches marks.comp.glsl in what is seen.
use crate::marks::{left, DIRT, IMAGE, MARKS, SOOT};
use crate::paint::Paint;
use crate::paint_light::{each_of, Surface};
use crate::paint_pictures::Seen;
use crate::plain_turn::View;
use crate::scene::{light as light_of, Scene};
use crate::wide::Wide;
use crate::DustFilm;
use aero_jobs::Pool;
use aero_math::{Quat, Vec2, Vec3, Vec4};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Pixels along a side of the worked out pictures, and how many there are of each kind.
const SIDE: usize = 128;
const VARIANTS: u32 = 4;
const CRACK: u32 = 1;
const SPLAT: u32 = 2;
const PUDDLE: u32 = 3;
const HOLE: u32 = 4;
const SCRATCH: u32 = 5;

/// A mark in this picture.
pub(crate) struct Marked {
    /// From the world into the mark, where it reaches from -1 to 1.
    rows: [Vec4; 3],
    picture: Arc<Seen>,
    color: [f32; 3],
    strength: f32,
    glow: f32,
    /// How smooth it makes things.
    smooth: f32,
    deep: f32,
    /// It takes colour away and has none of its own.
    is_wet: bool,
    is_dust: bool,
    /// What it is on, or `u32::MAX` for all that never moves.
    entity: u32,
    /// First and last pixels that it may be on: left, top, right, bottom.
    bounds: [i32; 4],
}

impl Marked {
    pub fn is_in(&self, origin: [i32; 2], size: [usize; 2]) -> bool {
        let [l, t, r, b] = self.bounds;
        l < origin[0] + size[0] as i32 && r >= origin[0] && t < origin[1] + size[1] as i32 && b >= origin[1]
    }

    #[inline(always)]
    pub fn is_on(&self, paint: &Paint, [x, y]: [i32; 2], count: usize) -> bool {
        let [l, t, r, b] = self.bounds;
        y >= t && y <= b && x <= r && x + count as i32 > l && if self.entity == u32::MAX { paint.is_still } else { self.entity == paint.entity }
    }

    /// Changes eight places of a surface whose normal is about `normal`.
    #[inline(always)]
    pub fn put_on<W: Wide>(&self, s: &mut Surface<W>, normal: Vec3, count: usize) {
        // Projected along the axis that the surface faces most, so that nobody has to turn it.
        let n = self.rows.map(|r| r.xyz().dot(normal));
        let side = n.map(f32::abs);
        let (into, right, down) = if side[1] >= side[0] && side[1] >= side[2] {
            (1, (0, 1.0), (2, if n[1] < 0.0 { -1.0 } else { 1.0 }))
        } else if side[2] >= side[0] {
            (2, (0, if n[2] < 0.0 { -1.0 } else { 1.0 }), (1, -1.0))
        } else {
            (0, (2, if n[0] < 0.0 { 1.0 } else { -1.0 }), (1, -1.0))
        };
        if self.is_dust && normal.y < 0.6 * normal.length() {
            return;
        }
        let on = |axis: usize, turn: f32| {
            let r = self.rows[axis] * turn;
            s.at[0].times_plus(W::all(r.x), s.at[1].times_plus(W::all(r.y), s.at[2].times_plus(W::all(r.z), W::all(r.w))))
        };
        let (u, v, off) = (on(right.0, right.1), on(down.0, down.1), on(into, 1.0).size());
        let is_in = W::all(1.0).at_least(u.size().more(v.size()));
        let is_in = W::both(is_in, W::all(self.deep).above(off));
        if !W::any(is_in) {
            return;
        }
        let half = |v: W| v.times_plus(W::all(0.5), W::all(0.5));
        let (c, a) = self.picture.eight(half(u), half(v), count);
        let fades = W::all(1.0) - off.step(self.deep * 0.8, self.deep);
        let a = W::pick(is_in, a * fades * W::all(self.strength), W::all(0.0));
        let own: [W; 3] = each_of!(i => c[i] * W::all(self.color[i]));
        s.tone = each_of!(i => {
            let to = if self.is_wet { s.tone[i] * own[i] } else { own[i] };
            s.tone[i].mix(to, a)
        });
        if self.glow > 0.0 {
            s.shine = s.shine.mix(W::all(self.glow), a);
        }
        s.smooth = s.smooth.mix(W::all(self.smooth), a);
    }
}

/// The pictures that were worked out, and the marks of the picture in work.
#[derive(Default)]
pub(crate) struct PaintMarks {
    made: BTreeMap<(u32, u32), Arc<Seen>>,
    pub all: Vec<Marked>,
}

impl PaintMarks {
    /// Finds the marks that are seen. `image` gives a picture of the game, if it is there yet.
    #[allow(clippy::too_many_arguments)]
    pub fn collect(&mut self, pool: &Pool, scene: &Scene, films: &[DustFilm], view: &View, part: f32, mut image: impl FnMut(&str) -> Option<Arc<Seen>>, troubles: &mut Vec<String>) {
        self.all.clear();
        for seen in &scene.marks {
            let m = &seen.mark;
            let Some(place) = scene.place(seen.entity, part) else { continue };
            let strength = m.strength * left(m);
            if strength <= 0.0 {
                continue;
            }
            let half = (m.size * 0.5).max(1e-3);
            let Some(bounds) = on_screen(place.position, half * 1.7321, view) else { continue };
            let kind = match MARKS.iter().position(|k| *k == seen.kind) {
                _ if !seen.image.is_empty() => IMAGE,
                Some(kind) => kind as u32,
                None if seen.kind.is_empty() => SOOT,
                None => {
                    troubles.push(format!("no mark '{}'. It is one of: {}, or an image", seen.kind, MARKS.join(" ")));
                    continue;
                }
            };
            let seed = seen.entity.index.wrapping_mul(0x9e37_79b9) ^ seen.entity.generation;
            let picture = if kind == IMAGE { image(&seen.image) } else { Some(self.shape(pool, kind, seed)) };
            let Some(picture) = picture else { continue };
            // Dirt is brown if nobody chose a colour.
            let color = if kind == DIRT && m.color == Vec3::ONE { Vec3::new(0.42, 0.33, 0.24) } else { m.color };
            let axes = [Vec3::X, Vec3::Y, Vec3::Z].map(|a| place.rotation * a / half);
            self.all.push(Marked {
                rows: axes.map(|a| a.extend(-a.dot(place.position))),
                picture,
                color: match kind {
                    CRACK | SCRATCH | HOLE | SOOT => [1.0; 3],
                    PUDDLE => color.to_array().map(|c| light_of(c) * 0.3),
                    _ => color.to_array().map(light_of),
                },
                strength,
                glow: if kind == SOOT { 0.0 } else { m.glow },
                smooth: match kind {
                    PUDDLE => 0.95,
                    SPLAT => 0.72,
                    IMAGE => 0.3,
                    _ => 0.05,
                },
                deep: if kind == SOOT { 1.0 } else if m.deep > 0.0 { (m.deep / half).min(1.0) } else { 0.5 },
                is_wet: matches!(kind, CRACK | SCRATCH | PUDDLE),
                is_dust: kind == PUDDLE,
                entity: seen.on.map_or(u32::MAX, |e| e.index),
                bounds,
            });
        }
        for film in films {
            let half = film.size * 0.5;
            let Some(bounds) = on_screen(film.at, half * 1.7321, view) else { continue };
            let turn = Quat::from_to(Vec3::Y, film.up);
            let axes = [Vec3::X, Vec3::Y, Vec3::Z].map(|a| turn * a / half);
            let picture = self.shape(pool, DIRT, film.seed);
            self.all.push(Marked {
                rows: axes.map(|a| a.extend(-a.dot(film.at))),
                picture,
                color: film.color.to_array().map(light_of),
                strength: film.strength * 0.7,
                glow: 0.0,
                smooth: 0.05,
                deep: (1.4 / half).min(1.0),
                is_wet: false,
                is_dust: true,
                entity: u32::MAX,
                bounds,
            });
        }
    }

    fn shape(&mut self, pool: &Pool, kind: u32, seed: u32) -> Arc<Seen> {
        let variant = (seed ^ seed >> 15).wrapping_mul(0x2c1b_3c6d) >> 16 & (VARIANTS - 1);
        self.made.entry((kind, variant)).or_insert_with(|| {
            let mut pixels = vec![[0.0f32; 4]; SIDE * SIDE];
            pool.slices(&mut pixels, SIDE * 8, |first, some| {
                for (n, p) in (first..).zip(some) {
                    let at = |v: usize| (v as f32 + 0.5) / (SIDE / 2) as f32 - 1.0;
                    *p = shape_at(kind, variant * 977 + kind, Vec2::new(at(n % SIDE), at(n / SIDE)));
                }
            });
            Arc::new(Seen::made([SIDE; 2], pixels))
        }).clone()
    }
}

/// The pixels around a ball, or nothing if it isn't in the picture.
fn on_screen(middle: Vec3, radius: f32, view: &View) -> Option<[i32; 4]> {
    let m = &view.matrix;
    let clip = *m * middle.extend(1.0);
    let long = |k: usize| {
        let r = [m.x.to_array()[k], m.y.to_array()[k], m.z.to_array()[k]];
        (r[0] * r[0] + r[1] * r[1] + r[2] * r[2]).sqrt() * radius
    };
    let whole = [0, 0, view.size[0] as i32, view.size[1] as i32];
    if clip.w < -long(3) {
        return None;
    }
    let near = clip.w - long(3);
    if near <= 0.05 {
        return Some(whole);
    }
    let on = |v: f32, long: f32, size: f32| {
        // The two ends of the ball, each as near as it may be.
        let ends = [(v - long) / near, (v - long) / clip.w, (v + long) / near, (v + long) / clip.w];
        let (low, high) = (ends[0].min(ends[1]), ends[2].max(ends[3]));
        (((low * 0.5 + 0.5) * size).clamp(-1.0, size) as i32 - 1, ((high * 0.5 + 0.5) * size).clamp(-1.0, size) as i32 + 1)
    };
    let ((l, r), (t, b)) = (on(clip.x, long(0), view.size[0]), on(clip.y, long(1), view.size[1]));
    (r >= 0 && b >= 0 && l < whole[2] && t < whole[3]).then_some([l, t, r, b])
}

fn step(from: f32, to: f32, v: f32) -> f32 {
    let t = ((v - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn dice(a: i32, b: i32, seed: u32) -> f32 {
    let n = (a as u32).wrapping_mul(0x9e37_79b1) ^ (b as u32).wrapping_mul(0x85eb_ca77) ^ seed.wrapping_mul(0xc2b2_ae3d);
    (crate::draw::stirred(n) >> 8) as f32 / 16_777_216.0
}

/// Smooth noise from 0 to 1.
fn lumps(p: Vec2, seed: u32) -> f32 {
    let (x, y) = (p.x.floor(), p.y.floor());
    let (fx, fy) = (step(0.0, 1.0, p.x - x), step(0.0, 1.0, p.y - y));
    let at = |i: i32, j: i32| dice(x as i32 + i, y as i32 + j, seed);
    let (a, b) = (at(0, 0) + (at(1, 0) - at(0, 0)) * fx, at(0, 1) + (at(1, 1) - at(0, 1)) * fx);
    a + (b - a) * fy
}

fn rough(p: Vec2, seed: u32) -> f32 {
    lumps(p, seed) * 0.6 + lumps(p * 2.3, seed + 1) * 0.28 + lumps(p * 5.1, seed + 2) * 0.12
}

/// How far a point is from the border between the two nearest of some scattered points.
fn border(p: Vec2, seed: u32) -> f32 {
    let (mut first, mut second) = (9.0f32, 9.0f32);
    for n in 0..9 {
        let (i, j) = (p.x.floor() as i32 + n % 3 - 1, p.y.floor() as i32 + n / 3 - 1);
        let point = Vec2::new(i as f32 + 0.15 + 0.7 * dice(i, j, seed + 3), j as f32 + 0.15 + 0.7 * dice(i, j, seed + 7));
        let far = (p - point).length();
        if far < first {
            (first, second) = (far, first);
        } else {
            second = second.min(far);
        }
    }
    second - first
}

/// Colour, and how much of the mark is at a point.
fn shape_at(kind: u32, seed: u32, p: Vec2) -> [f32; 4] {
    let r = p.length();
    let ends = 1.0 - step(0.85, 1.0, r);
    let turn = p.y.atan2(p.x);
    match kind {
        SOOT => {
            // Streaks that all come from the middle.
            let from_there = p / r.max(0.02);
            let (ray, thin, grime) = (lumps(from_there * 3.4 + Vec2::splat(r * 0.7), seed), lumps(from_there * 11.0 + Vec2::splat(r * 1.3), seed + 5), lumps(p * 13.0, seed + 9));
            let torn = r + (lumps(p * 3.4, seed) - 0.5) * 0.30 + (grime - 0.5) * 0.12 - (ray - 0.5) * 0.30 - (thin - 0.5) * 0.24 * step(0.1, 0.4, r) - 0.2 * step(0.1, 0.3, r);
            let t = step(0.22, 0.88, torn);
            let shade = 0.45 + 0.7 * grime + 0.4 * thin;
            let c = [0.010 + 0.045 * t, 0.009 + 0.032 * t, 0.0085 + 0.0235 * t].map(|c| c * shade);
            [c[0], c[1], c[2], 0.96 * (1.0 - step(0.14, 0.92, torn)).powf(1.3) * ends]
        }
        CRACK => {
            let bent = p + (Vec2::new(lumps(p * 5.0, seed), lumps(p * 5.0, seed + 9)) - Vec2::splat(0.5)) * 0.22;
            let reach = 1.0 - step(0.45, 0.95, r + (lumps(p * 3.0, seed + 4) - 0.5) * 0.7);
            let line = 1.0 - step(0.0, 0.07 + 0.12 * reach, border(bent * (3.2 / (0.35 + r)), seed));
            [0.12, 0.12, 0.12, line * reach * ends]
        }
        SPLAT => {
            let around = |k: f32| Vec2::new(turn.cos(), turn.sin()) * k;
            let spikes = lumps(around(3.1), seed) * 0.55 + lumps(around(8.0), seed + 3) * 0.25;
            let edge = r - 0.12 - spikes * 0.7;
            let mut a = 1.0 - step(-0.025, 0.025, edge);
            let mut inner = (-edge * 5.0).clamp(0.0, 1.0);
            // Drops of all sizes around it, longer the further they flew.
            for i in 0..14 {
                let way = i as f32 * 2.39996 + dice(i, 4, seed) * 1.5;
                let (off, wide) = (0.42 + 0.5 * dice(i, 5, seed), 0.016 + 0.05 * dice(i, 6, seed).powi(2));
                let (s, c) = way.sin_cos();
                let to = p - Vec2::new(c, s) * off;
                let along = Vec2::new((to.x * c + to.y * s) * (0.8 - 0.5 * off), to.y * c - to.x * s).length();
                a = a.max(1.0 - step(wide * 0.7, wide + 0.01, along));
                inner = inner.max(1.0 - along / wide);
            }
            // Darker where it lies thick, and lighter spots.
            let shade = 1.12 - 0.38 * inner + (lumps(p * 6.0, seed + 11) - 0.5) * 0.25;
            [shade, shade, shade, a * ends]
        }
        PUDDLE => [1.0, 1.0, 1.0, step(0.0, 0.07, 0.95 - r - rough(p * 2.0, seed) * 0.95 + 0.12) * ends],
        HOLE => {
            let torn = r + (rough(p * 4.0, seed) - 0.5) * 0.3;
            let c = 0.22 * step(0.14, 0.34, torn) + 0.004;
            [c, c, c, (1.0 - step(0.35, 0.6, torn)) * (1.0 - 0.6 * step(0.3, 0.5, torn)) * ends]
        }
        SCRATCH => {
            let mut a = 0.0f32;
            for i in 0..4 {
                let (y, lean) = ((dice(i, 1, seed) - 0.5) * 1.3, (dice(i, 5, seed) - 0.5) * 0.35);
                let (from, to) = (-0.95 + 0.7 * dice(i, 8, seed), 0.95 - 0.7 * dice(i, 9, seed));
                let width = 0.04 * step(from, from + 0.2, p.x) * (1.0 - step(to - 0.4, to, p.x));
                a = a.max(1.0 - step(width * 0.5, width + 0.01, (p.y - y - lean * p.x).abs()) - step(0.0, 0.004, 0.004 - width));
            }
            [0.6, 0.6, 0.6, a.max(0.0) * ends]
        }
        _ => {
            let a = (1.0 - step(0.35, 1.0, r)) * step(0.25, 0.7, rough(p * 3.0, seed) + 0.2 * (1.0 - r));
            [1.0, 1.0, 1.0, a * ends]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_covers_something_and_ends_within_its_box() {
        for kind in 0..IMAGE {
            for seed in 0..4 {
                let at = |i: usize| Vec2::new((i % 64) as f32 / 31.5 - 1.0, (i / 64) as f32 / 31.5 - 1.0);
                let sum: f32 = (0..64 * 64).map(|i| shape_at(kind, seed, at(i))[3]).sum();
                assert!(sum > 30.0 && sum < 3200.0, "{} covers {sum} of 4096", MARKS[kind as usize]);
                assert!((0..64).all(|i| shape_at(kind, seed, at(i))[3] == 0.0), "{} is cut off", MARKS[kind as usize]);
            }
        }
    }
}
