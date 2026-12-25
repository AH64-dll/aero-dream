//! Fast, deterministic, seamlessly tiling toroidal noise primitives (zero trig in hot loops).

#[inline(always)]
pub fn clamp01(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

#[inline(always)]
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline(always)]
pub fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [lerp(a[0], b[0], t), lerp(a[1], b[1], t), lerp(a[2], b[2], t)]
}

#[inline(always)]
pub fn scale3(a: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

#[inline(always)]
pub fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let d = e1 - e0;
    let t = if d.abs() < 1e-6 {
        if x >= e0 { 1.0 } else { 0.0 }
    } else {
        clamp01((x - e0) / d)
    };
    t * t * (3.0 - 2.0 * t)
}

#[inline(always)]
pub fn wrap_i(i: i32, p: i32) -> i32 {
    if i >= 0 && i < p {
        i
    } else if i >= p && i < p + p {
        i - p
    } else if i < 0 && i >= -p {
        i + p
    } else {
        let r = i % p;
        if r < 0 { r + p } else { r }
    }
}

#[inline(always)]
pub fn hash2(ix: i32, iy: i32, seed: u32) -> u32 {
    let mut h = (ix as u32).wrapping_mul(0x9e37_79b1)
        ^ (iy as u32).wrapping_mul(0x85eb_ca77)
        ^ seed.wrapping_mul(0xc2b2_ae3d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^ (h >> 15)
}

#[inline(always)]
pub fn hash01(ix: i32, iy: i32, seed: u32) -> f32 {
    (hash2(ix, iy, seed) >> 8) as f32 * (1.0 / 16_777_216.0)
}

#[inline(always)]
pub fn hash_signed(ix: i32, iy: i32, seed: u32) -> f32 {
    hash01(ix, iy, seed) * 2.0 - 1.0
}

/// Seamless periodic value noise in `[0, 1]` over `[0, 1)^2` with integer periods `(px, py)`.
#[inline]
pub fn p_noise(u: f32, v: f32, px: i32, py: i32, seed: u32) -> f32 {
    let px = px.max(1);
    let py = py.max(1);
    let x = u * px as f32;
    let y = v * py as f32;
    let fx0 = x.floor();
    let fy0 = y.floor();
    let ix0 = wrap_i(fx0 as i32, px);
    let iy0 = wrap_i(fy0 as i32, py);
    let ix1 = if ix0 + 1 == px { 0 } else { ix0 + 1 };
    let iy1 = if iy0 + 1 == py { 0 } else { iy0 + 1 };
    let tx = x - fx0;
    let ty = y - fy0;
    let sx = tx * tx * (3.0 - 2.0 * tx);
    let sy = ty * ty * (3.0 - 2.0 * ty);
    let a = hash01(ix0, iy0, seed);
    let b = hash01(ix1, iy0, seed);
    let c = hash01(ix0, iy1, seed);
    let d = hash01(ix1, iy1, seed);
    let x0 = a + (b - a) * sx;
    let x1 = c + (d - c) * sx;
    x0 + (x1 - x0) * sy
}

/// Seamless periodic gradient-like smooth FBM in `[0, 1]` (exact tiling on unit square).
pub fn p_fbm(u: f32, v: f32, px: i32, py: i32, octaves: u32, seed: u32) -> f32 {
    let mut sum = 0.0f32;
    let mut amp = 0.5f32;
    let mut norm = 0.0f32;
    let mut ox = px.max(1);
    let mut oy = py.max(1);
    for i in 0..octaves {
        sum += amp * p_noise(u, v, ox, oy, seed.wrapping_add(i * 97));
        norm += amp;
        ox = (ox * 2).min(256);
        oy = (oy * 2).min(256);
        amp *= 0.5;
    }
    if norm > 0.0 { sum / norm } else { 0.5 }
}

/// Seamless ridged multifractal in `[0, 1]` (sharp ridges ideal for rock, marble, cracks, bark).
pub fn p_ridged(u: f32, v: f32, px: i32, py: i32, octaves: u32, seed: u32) -> f32 {
    let mut sum = 0.0f32;
    let mut amp = 0.5f32;
    let mut norm = 0.0f32;
    let mut ox = px.max(1);
    let mut oy = py.max(1);
    for i in 0..octaves {
        let n = p_noise(u, v, ox, oy, seed.wrapping_add(i * 131));
        let r = 1.0 - (n * 2.0 - 1.0).abs();
        sum += amp * r * r;
        norm += amp;
        ox = (ox * 2).min(256);
        oy = (oy * 2).min(256);
        amp *= 0.5;
    }
    if norm > 0.0 { sum / norm } else { 0.0 }
}

/// Periodic cellular Worley result with cell ID and Voronoi edge metric.
#[derive(Clone, Copy, Debug)]
pub struct CellSample {
    pub f1: f32,
    pub f2: f32,
    pub edge: f32,
    pub id: u32,
    pub dx: f32,
    pub dy: f32,
}

/// Seamless toroidal Worley/Voronoi cellular noise (integer grid `px x py`).
pub fn p_worley(u: f32, v: f32, px: i32, py: i32, jitter: f32, seed: u32) -> CellSample {
    let px = px.max(1);
    let py = py.max(1);
    let x = u * px as f32;
    let y = v * py as f32;
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let fx = x - ix as f32;
    let fy = y - iy as f32;

    let mut d1 = 1e9f32;
    let mut d2 = 1e9f32;
    let mut best_id = 0u32;
    let mut bdx = 0.0f32;
    let mut bdy = 0.0f32;
    let j = jitter.clamp(0.0, 1.0);
    let off = 0.5 * (1.0 - j);

    for oy in -1..=1 {
        let cy = wrap_i(iy + oy, py);
        for ox in -1..=1 {
            let cx = wrap_i(ix + ox, px);
            let h = hash2(cx, cy, seed);
            let rx = off + (h & 0xffff) as f32 * (j / 65535.0);
            let ry = off + (h >> 16) as f32 * (j / 65535.0);
            let dx = (ox as f32 + rx) - fx;
            let dy = (oy as f32 + ry) - fy;
            let d = dx * dx + dy * dy;
            if d < d1 {
                d2 = d1;
                d1 = d;
                best_id = h;
                bdx = dx;
                bdy = dy;
            } else if d < d2 {
                d2 = d;
            }
        }
    }
    let f1 = d1.sqrt();
    let f2 = d2.sqrt();
    CellSample { f1, f2, edge: (f2 - f1).max(0.0), id: best_id, dx: bdx, dy: bdy }
}

/// Seamless periodic rounded-box / brick SDF helper in `[0, 1]` tile coordinates.
#[inline]
pub fn box_sdf(lx: f32, ly: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let qx = lx.abs() - hw + r;
    let qy = ly.abs() - hh + r;
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
}

/// Seamless staggered masonry grid returning local cell coords `[-0.5..0.5]`, cell ID, and edge distance.
#[derive(Clone, Copy, Debug)]
pub struct TileCell {
    pub lx: f32,
    pub ly: f32,
    pub id: u32,
    pub col: i32,
    pub row: i32,
    pub half_w: f32,
    pub half_h: f32,
}

pub fn brick_grid(u: f32, v: f32, cols: i32, rows: i32, stagger: f32, seed: u32) -> TileCell {
    let cols = cols.max(1);
    let rows = rows.max(1);
    let ry = v * rows as f32;
    let row_i = wrap_i(ry.floor() as i32, rows);
    let fy = ry - ry.floor();
    let shift = (row_i as f32 * stagger).fract();
    let rx = u * cols as f32 + shift;
    let col_i = wrap_i(rx.floor() as i32, cols);
    let fx = rx - rx.floor();
    TileCell {
        lx: fx - 0.5,
        ly: fy - 0.5,
        id: hash2(col_i, row_i, seed),
        col: col_i,
        row: row_i,
        half_w: 0.5,
        half_h: 0.5,
    }
}

/// Fast periodic domain warp offset `(du, dv)` scaled to UV space.
#[inline]
pub fn p_warp(u: f32, v: f32, period: i32, amp: f32, seed: u32) -> (f32, f32) {
    let dx = (p_fbm(u, v, period, period, 2, seed) - 0.5) * 2.0 * amp;
    let dy = (p_fbm(u, v, period, period, 2, seed.wrapping_add(73)) - 0.5) * 2.0 * amp;
    (u + dx, v + dy)
}

/// Fast linear-to-sRGB8 LUT (4096 entries indexed by `sqrt(x)` for exact shadow precision).
pub struct SrgbLut([u8; 4097]);

impl SrgbLut {
    pub fn build() -> Self {
        let mut t = [0u8; 4097];
        for (i, slot) in t.iter_mut().enumerate() {
            let s = i as f32 / 4096.0;
            let c = s * s;
            let e = if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
            *slot = (e * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        }
        Self(t)
    }

    #[inline(always)]
    pub fn encode(&self, lin: f32) -> u8 {
        let idx = (lin.clamp(0.0, 1.0).sqrt() * 4096.0 + 0.5) as usize;
        self.0[idx.min(4096)]
    }
}

/// Hexagonal tiling returning signed distance to cell edge, cell center offset, and cell ID.
pub fn hex_grid(u: f32, v: f32, scale_x: i32, scale_y: i32, seed: u32) -> (f32, u32, f32, f32) {
    let sx = scale_x.max(2);
    let sy = (scale_y.max(2) & !1).max(2);
    let px = u * sx as f32;
    let py = v * sy as f32;
    let mut best_d = 1e9f32;
    let mut second_d = 1e9f32;
    let mut best_id = 0u32;
    let mut bdx = 0.0f32;
    let mut bdy = 0.0f32;
    let iy_base = py.floor() as i32;
    let ix_base = px.floor() as i32;
    for oy in -1..=2 {
        let ry = iy_base + oy;
        let wy = wrap_i(ry, sy);
        let shift = if (wy & 1) != 0 { 0.5 } else { 0.0 };
        for ox in -1..=2 {
            let rx = ix_base + ox;
            let wx = wrap_i(rx, sx);
            let cx = rx as f32 + 0.5 + shift;
            let cy = ry as f32 + 0.5;
            let dx = px - cx;
            let dy = (py - cy) * 1.1547; // hex aspect adjustment
            let d = dx * dx + dy * dy;
            if d < best_d {
                second_d = best_d;
                best_d = d;
                best_id = hash2(wx, wy, seed);
                bdx = dx;
                bdy = dy;
            } else if d < second_d {
                second_d = d;
            }
        }
    }
    let edge = second_d.sqrt() - best_d.sqrt();
    (edge, best_id, bdx, bdy)
}
