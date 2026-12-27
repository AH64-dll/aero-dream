//! Shared pixel-painting primitives for procedural human textures (albedo sRGB, normal, ORM).
use std::sync::OnceLock;
use aero_math::{powf, Vec3};

/// One painted PBR texture set ready to pack into streaming `ATEX` images.
#[derive(Clone, Debug)]
pub struct PaintedTex {
    pub width: u32,
    pub height: u32,
    /// sRGB RGBA8 pixels (alpha carries cutout mask when `cutout == true`).
    pub albedo: Vec<u8>,
    /// Linear tangent-space normal RGBA8 (`rg = xy * 0.5 + 0.5`, `b = z * 0.5 + 0.5`).
    pub normal: Vec<u8>,
    /// Linear ORM RGBA8 (`r = ao`, `g = roughness`, `b = metallic`, `a = 255`).
    pub orm: Vec<u8>,
    pub cutout: bool,
}

impl PaintedTex {
    pub fn blank(width: u32, height: u32, cutout: bool) -> Self {
        let n = (width * height * 4) as usize;
        Self {
            width,
            height,
            albedo: vec![255; n],
            normal: vec![128; n],
            orm: vec![255; n],
            cutout,
        }
    }
}

#[inline]
pub fn hash2(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((y as u32).wrapping_mul(668_265_263))
        .wrapping_add(seed.wrapping_mul(2_246_822_519));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0x00ff_ffff) as i32 as f32 * (1.0 / 16_777_216.0)
}

#[inline]
pub fn smooth(t: f32) -> f32 {
    let c = t.clamp(0.0, 1.0);
    c * c * (3.0 - 2.0 * c)
}

#[inline]
pub fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    smooth((x - e0) / (e1 - e0).max(1e-6))
}

#[inline]
pub fn sstep_inv(e0: f32, e1: f32, x: f32) -> f32 {
    1.0 - smoothstep(e0, e1, x)
}

#[inline]
pub fn vnoise(x: f32, y: f32, seed: u32) -> f32 {
    let (x0, y0) = (x.floor(), y.floor());
    let (xi, yi) = (x0 as i32, y0 as i32);
    let fx = smooth(x - x0);
    let fy = smooth(y - y0);
    let a = hash2(xi, yi, seed);
    let b = hash2(xi + 1, yi, seed);
    let c = hash2(xi, yi + 1, seed);
    let d = hash2(xi + 1, yi + 1, seed);
    let top = a + (b - a) * fx;
    let bot = c + (d - c) * fx;
    top + (bot - top) * fy
}

/// Adds `amount` times the noise at `xs * fx + ox`, `ys * fy` to `out`. A whole row at once is several times as fast
/// as one by one.
pub fn vnoise_row(out: &mut [f32], xs: &[f32], ys: &[f32], (fx, ox, fy): (f32, f32, f32), seed: u32, amount: f32) {
    for ((to, x), y) in out.iter_mut().zip(xs).zip(ys) {
        *to += vnoise(*x * fx + ox, *y * fy, seed) * amount;
    }
}

/// Tileable periodic value noise for fabric, leather, steel, and pores.
pub fn pnoise(x: f32, y: f32, px: i32, py: i32, seed: u32) -> f32 {
    let xi = x.floor() as i32;
    let yi = y.floor() as i32;
    let fx = smooth(x - xi as f32);
    let fy = smooth(y - yi as f32);
    let wx = |k: i32| ((k % px) + px) % px;
    let wy = |k: i32| ((k % py) + py) % py;
    let a = hash2(wx(xi), wy(yi), seed);
    let b = hash2(wx(xi + 1), wy(yi), seed);
    let c = hash2(wx(xi), wy(yi + 1), seed);
    let d = hash2(wx(xi + 1), wy(yi + 1), seed);
    let top = a + (b - a) * fx;
    let bot = c + (d - c) * fx;
    top + (bot - top) * fy
}

pub fn fbm(x: f32, y: f32, octaves: u32, seed: u32) -> f32 {
    let mut sum = 0.0f32;
    let mut amp = 0.5f32;
    let mut freq = 1.0f32;
    let mut norm = 0.0f32;
    for i in 0..octaves {
        sum += vnoise(x * freq, y * freq, seed.wrapping_add(i.wrapping_mul(31))) * amp;
        norm += amp;
        freq *= 2.02;
        amp *= 0.5;
    }
    if norm > 0.0 { sum / norm } else { 0.5 }
}

pub fn pfbm(x: f32, y: f32, period: i32, octaves: u32, seed: u32) -> f32 {
    let mut sum = 0.0f32;
    let mut amp = 0.5f32;
    let mut p = period.max(1);
    let mut freq = 1.0f32;
    let mut norm = 0.0f32;
    for i in 0..octaves {
        sum += pnoise(x * freq, y * freq, p, p, seed.wrapping_add(i.wrapping_mul(57))) * amp;
        norm += amp;
        freq *= 2.0;
        p *= 2;
        amp *= 0.5;
    }
    if norm > 0.0 { sum / norm } else { 0.5 }
}

/// The eight bits of a picture for some light. From a table over its root, as powers are slow and pictures large.
#[inline]
pub fn lin_to_srgb_u8(v: f32) -> u8 {
    static TABLE: OnceLock<[u8; 2048]> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        core::array::from_fn(|i| {
            let root = i as f32 / 2047.0;
            let c = root * root;
            let s = if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * powf(c, 1.0 / 2.4) - 0.055 };
            (s * 255.0 + 0.5).clamp(0.0, 255.0) as u8
        })
    });
    table[(v.clamp(0.0, 1.0).sqrt() * 2047.0 + 0.5) as usize & 2047]
}

#[inline]
pub fn unorm_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5).clamp(0.0, 255.0) as u8
}

#[inline]
pub fn mix3(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

/// Converts a scalar heightfield into a tangent-space RGBA8 normal map (wrap=true for tileable maps).
pub fn height_to_normal(height: &[f32], w: u32, h: u32, strength: f32, wrap: bool, out: &mut [u8]) {
    let wi = w as i32;
    let hi = h as i32;
    let sample = |x: i32, y: i32| -> f32 {
        let sx = if wrap { ((x % wi) + wi) % wi } else { x.clamp(0, wi - 1) };
        let sy = if wrap { ((y % hi) + hi) % hi } else { y.clamp(0, hi - 1) };
        height[(sy * wi + sx) as usize]
    };
    let mut put = |x: i32, y: i32, hl: f32, hr: f32, hu: f32, hd: f32| {
        let (dx, dy) = ((hl - hr) * strength, (hu - hd) * strength);
        let one = 1.0 / (dx * dx + dy * dy + 1.0).sqrt();
        let i = ((y * wi + x) * 4) as usize;
        out[i..i + 4].copy_from_slice(&[unorm_u8(dx * one * 0.5 + 0.5), unorm_u8(dy * one * 0.5 + 0.5), unorm_u8(one * 0.5 + 0.5), 255]);
    };
    for y in 0..hi {
        let is_inside = y > 0 && y + 1 < hi && wi > 2;
        for x in 0..wi {
            if is_inside && x == 1 {
                let row = |y: i32| &height[(y * wi) as usize..][..wi as usize];
                let (above, own, below) = (row(y - 1), row(y), row(y + 1));
                for (x, ((three, u), d)) in (1..).zip(own.windows(3).zip(&above[1..]).zip(&below[1..])) {
                    put(x, y, three[0], three[2], *u, *d);
                }
            }
            if !is_inside || x == 0 || x == wi - 1 {
                put(x, y, sample(x - 1, y), sample(x + 1, y), sample(x, y - 1), sample(x, y + 1));
            }
        }
    }
}

/// Distance from `(px, py)` to segment `(ax, ay)-(bx, by)`.
#[inline]
pub fn sd_seg2(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let dx = bx - ax;
    let dy = by - ay;
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 1e-10 { (((px - ax) * dx + (py - ay) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let cx = ax + dx * t - px;
    let cy = ay + dy * t - py;
    (cx * cx + cy * cy).sqrt()
}

/// Normalized ellipse distance (`< 1.0` inside).
#[inline]
pub fn ell_dist(px: f32, py: f32, cx: f32, cy: f32, rx: f32, ry: f32) -> f32 {
    let dx = (px - cx) / rx.max(1e-5);
    let dy = (py - cy) / ry.max(1e-5);
    (dx * dx + dy * dy).sqrt()
}
