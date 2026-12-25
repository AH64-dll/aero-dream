//! Smooth random fields for terrain, clouds and variation.
use crate::rng::hash;
use crate::{lerp, Vec2, Vec3};

fn slope(h: u32, x: f32, y: f32, z: f32) -> f32 {
    let u = if h & 8 == 0 { x } else { y };
    let v = if h & 12 == 0 { y } else if h & 13 == 12 { x } else { z };
    (if h & 1 == 0 { u } else { -u }) + (if h & 2 == 0 { v } else { -v })
}

fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn corner(seed: u32, x: i32, y: i32, z: i32) -> u32 {
    hash(x as u32 ^ hash(y as u32 ^ hash(z as u32 ^ seed)))
}

/// Gradient noise from about -1 to 1. It is 0 at every whole coordinate.
pub fn perlin(p: Vec3, seed: u32) -> f32 {
    let f = p.floor();
    let (x, y, z) = (f.x as i32, f.y as i32, f.z as i32);
    let d = p - f;
    let at = |i: i32, j: i32, k: i32| {
        let h = corner(seed, x.wrapping_add(i), y.wrapping_add(j), z.wrapping_add(k));
        slope(h, d.x - i as f32, d.y - j as f32, d.z - k as f32)
    };
    let (u, v, w) = (fade(d.x), fade(d.y), fade(d.z));
    let near = lerp(lerp(at(0, 0, 0), at(1, 0, 0), u), lerp(at(0, 1, 0), at(1, 1, 0), u), v);
    let far = lerp(lerp(at(0, 0, 1), at(1, 0, 1), u), lerp(at(0, 1, 1), at(1, 1, 1), u), v);
    lerp(near, far, w)
}

/// Layers of `perlin`, each twice as fine and half as strong.
pub fn fractal(p: Vec3, layers: u32, seed: u32) -> f32 {
    let (mut sum, mut size, mut scale) = (0.0, 0.5, 1.0);
    for i in 0..layers {
        sum += perlin(p * scale, seed.wrapping_add(i)) * size;
        size *= 0.5;
        scale *= 2.0;
    }
    sum
}

/// Distance to the nearest scattered point, for cells, stones and cracks.
pub fn cells(p: Vec2, seed: u32) -> f32 {
    let f = p.floor();
    let mut best = 9.0f32;
    for j in -1..=1 {
        for i in -1..=1 {
            let h = corner(seed, (f.x as i32).wrapping_add(i), (f.y as i32).wrapping_add(j), 0);
            let point = Vec2::new((h & 0xffff) as f32 / 65536.0, (h >> 16) as f32 / 65536.0);
            let d = (f + Vec2::new(i as f32, j as f32) + point - p).length_squared();
            best = if d < best { d } else { best };
        }
    }
    best.sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_in_range_and_has_no_jumps() {
        let mut last = perlin(Vec3::new(-20.0, 0.3, 0.7), 3);
        let mut x = -20.0;
        while x < 20.0 {
            x += 0.01;
            let v = perlin(Vec3::new(x, 0.3, 0.7), 3);
            assert!(v.abs() <= 1.1 && (v - last).abs() < 0.05, "{x}: {last} {v}");
            last = v;
        }
        assert_eq!(perlin(Vec3::new(4.0, -3.0, 9.0), 1), 0.0);
        assert!(cells(Vec2::new(3.3, -4.7), 5) < 1.5);
    }
}
