//! The sky as the processor paints it: clear air and clouds in a small map, some rows of it in each picture.
//! Matches plain_clouds.comp.glsl.
use crate::plain_air::{bright, clear_sky};
use crate::scene::Sun;
use aero_jobs::Pool;
use aero_math::{Vec2, Vec3};
use aero_script::components::Sky;

const CLEAR: [usize; 2] = [64, 32];
pub(crate) const WHOLE: [usize; 2] = [768, 384];
/// So many pictures it takes to paint all of it again.
const PARTS: usize = 48;
/// Kilometres for each metre that the wind goes on the ground.
const HIGH_WIND: f32 = 0.003;
const DICE: usize = 256;

#[derive(Clone, Copy, PartialEq)]
struct Made {
    sun: Vec3,
    color: Vec3,
    tint: Vec3,
    clouds: f32,
    shade: f32,
    seed: u32,
}

pub(crate) struct PaintSky {
    clear: Vec<Vec3>,
    /// Its light, and how much of the sun gets through.
    pub seen: Vec<[f32; 4]>,
    dice: Vec<f32>,
    drift: Vec2,
    seconds: Option<f64>,
    made: Option<Made>,
    turn: usize,
    /// Goes up when all of it is new.
    pub changes: u32,
}

/// Where a direction is on a map: the horizon has more rows. Matches `sky_uv` in frame.glsl.
#[inline]
pub(crate) fn spot(way: Vec3) -> Vec2 {
    let up = way.y.clamp(-1.0, 1.0);
    let turn = way.x.atan2(-way.z) * (0.5 / std::f32::consts::PI) + 0.5;
    Vec2::new(turn, 0.5 - 0.5 * up.signum() * up.abs().sqrt())
}

fn direction(u: f32, v: f32) -> Vec3 {
    let v = 1.0 - 2.0 * v;
    let up = v * v.abs();
    let (s, c) = ((u - 0.5) * std::f32::consts::TAU).sin_cos();
    let r = (1.0 - up * up).max(0.0).sqrt();
    Vec3::new(s * r, up, -c * r)
}

impl Default for PaintSky {
    fn default() -> Self {
        let dice = (0..DICE * DICE).map(|i| (crate::draw::stirred(i as u32) >> 24) as f32 / 255.0).collect();
        PaintSky { clear: Vec::new(), seen: vec![[0.0; 4]; WHOLE[0] * WHOLE[1]], dice, drift: Vec2::ZERO, seconds: None, made: None, turn: 0, changes: 0 }
    }
}

impl PaintSky {
    fn noise(&self, p: Vec2) -> f32 {
        let (x, y) = (p.x - 0.5, p.y - 0.5);
        let (lx, ly) = (x.floor(), y.floor());
        let (fx, fy) = (x - lx, y - ly);
        let at = |i: i64, j: i64| self.dice[((ly as i64 + j).rem_euclid(DICE as i64) as usize) * DICE + (lx as i64 + i).rem_euclid(DICE as i64) as usize];
        let (a, b) = (at(0, 0) + (at(1, 0) - at(0, 0)) * fx, at(0, 1) + (at(1, 1) - at(0, 1)) * fx);
        a + (b - a) * fy
    }

    /// Heaps with round tops: noise folded upwards.
    fn heaps(&self, mut p: Vec2, octaves: usize) -> f32 {
        let (mut sum, mut part, mut all) = (0.0, 0.52, 0.0);
        for i in 0..octaves {
            let n = self.noise(p);
            sum += if i == 0 { n } else { 1.0 - (n * 2.0 - 1.0).abs() } * part;
            all += part;
            p = Vec2::new(1.6 * p.x - 1.2 * p.y + 17.3, 1.2 * p.x + 1.6 * p.y + 17.3);
            part *= 0.5;
        }
        sum / all
    }

    fn clear_at(&self, way: Vec3) -> Vec3 {
        let at = spot(way);
        let (x, y) = (at.x * CLEAR[0] as f32 - 0.5, (at.y * CLEAR[1] as f32 - 0.5).clamp(0.0, CLEAR[1] as f32 - 1.001));
        let (lx, ly) = (x.floor(), y.floor());
        let (fx, fy) = (x - lx, y - ly);
        let get = |i: i64, j: usize| self.clear[(ly as usize + j) * CLEAR[0] + (lx as i64 + i).rem_euclid(CLEAR[0] as i64) as usize];
        let (a, b) = (get(0, 0).lerp(get(1, 0), fx), get(0, 1).lerp(get(1, 1), fx));
        a.lerp(b, fy)
    }

    fn pixel(&self, x: usize, y: usize, sky: &Sky, sun: &Sun) -> [f32; 4] {
        let way = direction((x as f32 + 0.5) / WHOLE[0] as f32, (y as f32 + 0.5) / WHOLE[1] as f32);
        let clear = self.clear_at(way);
        let cover = sky.clouds;
        if cover <= 0.0 || way.y <= 0.01 {
            return [clear.x, clear.y, clear.z, 1.0];
        }
        let step = |a: f32, b: f32, v: f32| {
            let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        // A layer 1.4 km up that bends down with the ground, so that far ones lie in rows and not in a line.
        let elsewhere = Vec2::new(73.1, -44.7) * (sky.seed % 1000) as f32;
        let at = Vec2::new(way.x, way.z) * (1.4 / (way.y + 0.10)) + self.drift + elsewhere;
        let (edge, h) = (0.9 - cover * 0.62, self.heaps(at * 0.9, 5));
        let thick = step(edge, edge + 0.16, h);
        if thick <= 0.0 {
            return [clear.x, clear.y, clear.z, 1.0];
        }
        // Whatever is thicker towards the sun keeps the light away.
        let flat = Vec2::new(sun.way.x, sun.way.z);
        let to_sun = flat * (1.0 / flat.length().max(0.2));
        let before = self.heaps((at + to_sun * 0.22) * 0.9, 3);
        let lit = (0.62 + (h - before) * 2.6 - (h - edge) * 0.7).clamp(0.0, 1.0);
        // A few tones, as a painter would.
        let lit = lit + ((lit * 3.0 + 0.5).floor() / 3.0 - lit) * 0.5;
        let (strong, through) = (step(-0.05, 0.12, sun.day.y), way.dot(sun.way).max(0.0));
        let grey = Vec3::splat(bright(clear));
        let white = sun.color * (0.085 + 0.12 * through.powi(8)) + grey * 0.55;
        let under = grey.lerp(clear, 0.45) * (0.95 - 0.35 * sky.shade * cover) + sun.color * 0.018;
        let cloud = under.lerp(white, lit * strong + (1.0 - strong) * 0.15);
        let hides = thick * 0.94 * step(0.01, 0.10, way.y);
        let c = clear.lerp(cloud, hides);
        [c.x, c.y, c.z, 1.0 - hides]
    }

    /// Paints what is new. `is_shot` says that somebody waits for a picture that must not depend on earlier ones.
    pub fn step(&mut self, pool: &Pool, sky: &Sky, sun: &Sun, seconds: f64, is_shot: bool) {
        let passed = self.seconds.map_or(0.0, |s| seconds - s);
        if (0.0..1.0).contains(&passed) {
            self.drift += Vec2::new(sky.wind.x, sky.wind.z) * (passed as f32 * HIGH_WIND);
        }
        self.seconds = Some(seconds);
        let made = Made { sun: sun.way, color: sun.color, tint: sky.tint, clouds: sky.clouds, shade: sky.shade, seed: sky.seed };
        let is_new = self.made.as_ref().is_none_or(|old| {
            old.sun.dot(made.sun) < 0.9995 || (old.color - made.color).length() > 0.05 * made.color.length() || old.tint != made.tint
                || (old.clouds - made.clouds).abs() > 0.03 || (old.shade - made.shade).abs() > 0.1 || old.seed != made.seed
        });
        if !is_new && (is_shot || sky.clouds <= 0.0) {
            return;
        }
        let rows = WHOLE[1] / PARTS;
        let (first, count) = if is_new { (0, WHOLE[1]) } else { (self.turn * rows, rows) };
        if is_new {
            let mut clear = std::mem::take(&mut self.clear);
            clear.resize(CLEAR[0] * CLEAR[1], Vec3::ZERO);
            pool.slices(&mut clear, CLEAR[0], |first, row| {
                for (i, to) in (first..).zip(row) {
                    let way = direction(((i % CLEAR[0]) as f32 + 0.5) / CLEAR[0] as f32, ((i / CLEAR[0]) as f32 + 0.5) / CLEAR[1] as f32);
                    *to = below(way, clear_sky(way, sun, sky.tint), sun);
                }
            });
            (self.clear, self.made, self.turn) = (clear, Some(made), 0);
            self.changes += 1;
        } else {
            self.turn = (self.turn + 1) % PARTS;
        }
        let mut seen = std::mem::take(&mut self.seen);
        pool.slices(&mut seen[first * WHOLE[0]..(first + count) * WHOLE[0]], WHOLE[0], |at, row| {
            let y = first + at / WHOLE[0];
            for (x, to) in row.iter_mut().enumerate() {
                *to = self.pixel(x, y, sky, sun);
            }
        });
        self.seen = seen;
    }

    /// Between four pixels of the map.
    #[inline(always)]
    pub fn at(&self, u: f32, v: f32) -> [f32; 4] {
        const W: usize = WHOLE[0];
        let (x, y) = (u * W as f32 - 0.5 + W as f32, (v * WHOLE[1] as f32 - 0.5).clamp(0.0, WHOLE[1] as f32 - 1.001));
        let (lx, ly) = (x as usize, y as usize);
        let (fx, fy) = (x - lx as f32, y - ly as f32);
        let row = &self.seen[ly * W..(ly + 2) * W];
        let (i, j) = (lx % W, (lx + 1) % W);
        let (a, b, c, d) = (&row[i], &row[j], &row[W + i], &row[W + j]);
        std::array::from_fn(|n| {
            let (above, low) = (a[n] + (b[n] - a[n]) * fx, c[n] + (d[n] - c[n]) * fx);
            above + (low - above) * fy
        })
    }
}

/// Below the horizon it is the ground's light. Matches the end of sky.comp.glsl.
fn below(way: Vec3, color: Vec3, sun: &Sun) -> Vec3 {
    if way.y >= 0.0 {
        return color;
    }
    let ground = Vec3::new(0.16, 0.15, 0.13);
    let lit = ground * sun.color * (sun.way.y.max(0.0) * 2.3 / std::f32::consts::PI) + color * ground;
    let t = ((-way.y - 0.06) / 0.49).clamp(0.0, 1.0);
    color.lerp(lit, t * t * (3.0 - 2.0 * t))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directions_come_back_from_the_map() {
        for i in 0..200 {
            let (u, v) = ((i as f32 * 0.618).fract(), (i as f32 * 0.273).fract().clamp(0.02, 0.98));
            let at = spot(direction(u, v));
            // Both ends of the map are the same place.
            let off = (at.x - u).abs();
            assert!(off.min(1.0 - off) < 1e-3 && (at.y - v).abs() < 1e-3, "{u} {v}: {at:?}");
        }
    }
}
