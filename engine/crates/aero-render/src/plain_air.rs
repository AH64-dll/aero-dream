//! Light from the sky, worked out on the processor for the plain way of drawing: a few colours stand for all of it.
//! Matches `sky_air.glsl`, `sky.comp.glsl` and `around` in `light.comp.glsl`.
use crate::scene::Sun;
use aero_math::{exp, powf, Vec3};

const SKY_SHINE: f32 = 2.3;
const GROUND: f32 = 6_360e3;
const TOP: f32 = 6_460e3;
const RAYLEIGH: Vec3 = Vec3::new(5.802e-6, 13.558e-6, 33.1e-6);
const OZONE: Vec3 = Vec3::new(0.65e-6, 1.881e-6, 0.085e-6);
const PI: f32 = std::f32::consts::PI;
/// Sunlight above the air. Matches `ABOVE` in scene.rs.
const ABOVE: Vec3 = Vec3::new(21.2, 22.2, 23.6);

/// Light that comes from everywhere: from above, from beside and from the ground, for a matt surface that looks there.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(crate) struct Around {
    pub up: Vec3,
    pub side: Vec3,
    pub down: Vec3,
    /// What a side that looks along x, or along z, gets more than `side`. The other way it gets as much less.
    pub along_x: Vec3,
    pub along_z: Vec3,
    /// How bright a white floor under the open sky is. Steps of light count from there.
    pub open: f32,
}

fn each(v: Vec3, f: impl Fn(f32) -> f32) -> Vec3 {
    Vec3::new(f(v.x), f(v.y), f(v.z))
}

pub(crate) fn bright(c: Vec3) -> f32 {
    c.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}

fn leaves(from: Vec3, way: Vec3, radius: f32) -> f32 {
    // With 32 bits the difference of these squares would be kilometres wrong.
    let (b, c) = (from.dot(way) as f64, from.length_squared() as f64 - radius as f64 * radius as f64);
    let d = b * b - c;
    if d < 0.0 { -1.0 } else { (-b + d.sqrt()) as f32 }
}

fn meets_ground(from: Vec3, way: Vec3) -> bool {
    let b = from.dot(way) as f64;
    b < 0.0 && b * b - from.length_squared() as f64 + GROUND as f64 * GROUND as f64 > 0.0
}

fn thickness(height: f32) -> Vec3 {
    Vec3::new(exp(-height / 8e3), exp(-height / 1.2e3), (1.0 - (height - 25e3).abs() / 15e3).max(0.0))
}

fn lost(sum: Vec3) -> Vec3 {
    each(RAYLEIGH * sum.x + Vec3::splat(4.44e-6 * sum.y) + OZONE * sum.z, |v| exp(-v))
}

fn to_sun(from: Vec3, sun: Vec3) -> Vec3 {
    if meets_ground(from, sun) {
        return Vec3::ZERO;
    }
    let far = leaves(from, sun, TOP) / 8.0;
    lost((0..8).fold(Vec3::ZERO, |sum, i| sum + thickness((from + sun * (far * (i as f32 + 0.5))).length() - GROUND) * far))
}

fn scattered(from: Vec3, look: Vec3, light_way: Vec3) -> Vec3 {
    const G: f32 = 0.8;
    const STEPS: usize = 12;
    let (far, angle) = (leaves(from, look, TOP), look.dot(light_way));
    let rayleigh = 3.0 / (16.0 * PI) * (1.0 + angle * angle);
    let mie = 3.0 / (8.0 * PI) * (1.0 - G * G) * (1.0 + angle * angle) / ((2.0 + G * G) * powf(1.0 + G * G - 2.0 * G * angle, 1.5));
    let low = ((light_way.y + 0.15) / 0.4).clamp(0.0, 1.0);
    let (mut sum, mut sky, mut last) = (Vec3::ZERO, Vec3::ZERO, 0.0);
    for i in 0..STEPS {
        let part = (i + 1) as f32 / STEPS as f32;
        let next = far * part * part;
        let (mid, wide) = ((last + next) * 0.5, next - last);
        last = next;
        let at = from + look * mid;
        let dense = thickness(at.length() - GROUND);
        let through = lost(sum + dense * (wide * 0.5));
        sum += dense * wide;
        let sun = to_sun(at, light_way);
        let meets = RAYLEIGH * dense.x + Vec3::splat(3.996e-6 * dense.y);
        let again = each(through, |v| powf(v, 0.35)) * each(sun, |v| 0.4 + 0.6 * powf(v, 0.3)) * meets * (0.033 * low * low * (3.0 - 2.0 * low));
        sky += (through * sun * (RAYLEIGH * (dense.x * rayleigh) + Vec3::splat(3.996e-6 * dense.y * mie)) + again) * wide;
    }
    sky
}

/// The clear sky in one direction that isn't below the horizon.
pub(crate) fn clear_sky(way: Vec3, sun: &Sun, tint: Vec3) -> Vec3 {
    let from = Vec3::new(0.0, GROUND + 200.0, 0.0);
    let look = if way.y < 0.0 { Vec3::new(way.x, 0.002, way.z).normalize() } else { way };
    let mut color = scattered(from, look, sun.way) * sun.above * tint;
    if sun.night > 0.0 && sun.day.y > -0.32 {
        color += scattered(from, look, sun.day) * ABOVE * tint;
    }
    (color + Vec3::new(0.0006, 0.0009, 0.0018) * (40.0 - 36.0 * sun.night)) * SKY_SHINE
}

/// `much` is `sky.light`, and `clouds` how much of the sky they cover: they send the sun's light on, whiter than air.
pub(crate) fn around(sun: &Sun, tint: Vec3, much: f32, clouds: f32) -> Around {
    let white = |c: Vec3, part: f32| {
        let grey = Vec3::splat(bright(c)) + sun.above * (0.012 * sun.way.y.clamp(0.0, 1.0));
        c + (grey - c) * part
    };
    // Four ways around, so that the sun's side is in it.
    let high = Vec3::new(0.0, 1.0, 0.0);
    let ring = |up: f32| {
        let flat = (1.0 - up * up).sqrt();
        [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)].map(|(x, z)| clear_sky(Vec3::new(x * flat, up, z * flat), sun, tint))
    };
    let (rings, all) = ([ring(0.6), ring(0.12)], |r: &[Vec3; 4]| (r[0] + r[1] + r[2] + r[3]) * 0.25);
    let part = 0.55 * clouds;
    let (top, middle, low) = (white(clear_sky(high, sun, tint), part) * much, white(all(&rings[0]), part) * much, white(all(&rings[1]), part) * much);
    let strong = ((sun.way.y + 0.05) / 0.07).clamp(0.0, 1.0);
    let land = (top + sun.color * (sun.way.y.max(0.0) / PI * strong)) * Vec3::new(0.21, 0.20, 0.175);
    let up = top * 0.35 + middle * 0.5 + low * 0.15;
    let open = bright(sun.color) * strong * sun.way.y.max(0.1) / PI + bright(up) + 1e-6;
    // A side sees most of what is straight ahead, a fifth each of what is left and right, and nothing of what is behind.
    let along = |i: usize| {
        let more = rings.iter().fold(Vec3::ZERO, |sum, r| sum + (r[i] - r[i + 1]) * (0.5 * 0.6 * 0.25));
        (more + (Vec3::splat(bright(more)) - more) * part) * much
    };
    Around { up, side: middle * 0.25 + low * 0.25 + land * 0.5, down: land, along_x: along(0), along_z: along(2), open }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sun(up: f32) -> Sun {
        let way = Vec3::new((1.0 - up * up).sqrt(), up, 0.0);
        Sun { way, color: Vec3::new(20.0, 19.2, 18.0) * up.max(0.0).sqrt(), above: ABOVE, size: 0.012, day: way, night: 0.0 }
    }

    #[test]
    fn the_sky_is_blue_above_and_the_evening_is_darker() {
        let noon = around(&sun(0.9), Vec3::ONE, 1.0, 0.0);
        assert!(noon.up.z > noon.up.x * 1.5, "{noon:?}");
        let blue = |c: Vec3| c.z / c.x;
        assert!(blue(noon.down) < blue(noon.side) * 0.5, "light from the ground is less blue: {noon:?}");
        let evening = around(&sun(0.05), Vec3::ONE, 1.0, 0.0);
        assert!(evening.open < noon.open * 0.3 && evening.open > 0.0, "{evening:?}");
        let cloudy = around(&sun(0.9), Vec3::ONE, 1.0, 1.0);
        let (sunny, shady) = (evening.side + evening.along_x, evening.side - evening.along_x);
        assert!(bright(sunny) > bright(shady) * 1.2 && shady.min_element() > 0.0 && evening.along_z.length() < evening.along_x.length() * 0.1, "the sun is at x: {evening:?}");
        assert!(cloudy.up.z / cloudy.up.x < noon.up.z / noon.up.x, "{cloudy:?}");
    }
}
