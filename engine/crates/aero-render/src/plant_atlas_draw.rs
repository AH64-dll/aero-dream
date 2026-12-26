//! Procedural 2D drawing primitives for leaf, needle, frond, and twig sprites inside the foliage atlas.
use aero_math::{cos, sin, TAU};

pub const SLOT_W: usize = 256;
pub const SLOT_H: usize = 256;
pub const ATLAS_COLS: usize = 4;
pub const ATLAS_ROWS: usize = 2;
pub const ATLAS_W: usize = SLOT_W * ATLAS_COLS;
pub const ATLAS_H: usize = SLOT_H * ATLAS_ROWS;

/// Per-pixel painter state for one 256x256 foliage atlas slot.
pub struct SlotCanvas {
    pub rgba: Vec<[f32; 4]>,
    pub height: Vec<f32>,
    pub ao: Vec<f32>,
    pub rough: Vec<f32>,
}

impl SlotCanvas {
    pub fn new() -> Self {
        let n = SLOT_W * SLOT_H;
        Self {
            rgba: vec![[0.0; 4]; n],
            height: vec![0.0; n],
            ao: vec![1.0; n],
            rough: vec![0.62; n],
        }
    }

    #[inline(always)]
    fn put(&mut self, x: usize, y: usize, col: [f32; 3], a: f32, h: f32, ao: f32, rough: f32) {
        if x < 4 || x >= SLOT_W - 4 || y < 4 || y >= SLOT_H - 4 {
            return;
        }
        let i = y * SLOT_W + x;
        let dst = self.rgba[i];
        if a > dst[3] * 0.85 || (a > 0.5 && h >= self.height[i]) {
            let k = a.clamp(0.0, 1.0);
            self.rgba[i] = [col[0], col[1], col[2], dst[3].max(k)];
            self.height[i] = h;
            self.ao[i] = ao;
            self.rough[i] = rough;
        }
    }

    /// Draws a tapered woody twig segment from `(x0, y0)` to `(x1, y1)` in normalized `[0, 1]` slot coords.
    pub fn twig(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, r0: f32, r1: f32, col: [f32; 3], ao: f32) {
        let (ax, ay) = (x0 * SLOT_W as f32, (1.0 - y0) * SLOT_H as f32);
        let (bx, by) = (x1 * SLOT_W as f32, (1.0 - y1) * SLOT_H as f32);
        let (dx, dy) = (bx - ax, by - ay);
        let len2 = (dx * dx + dy * dy).max(1e-4);
        let pad = (r0.max(r1) * SLOT_W as f32 + 2.0).ceil() as isize;
        let min_x = (ax.min(bx) as isize - pad).max(4);
        let max_x = (ax.max(bx) as isize + pad).min(SLOT_W as isize - 5);
        let min_y = (ay.min(by) as isize - pad).max(4);
        let max_y = (ay.max(by) as isize + pad).min(SLOT_H as isize - 5);
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let t = (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0);
                let r = (r0 + (r1 - r0) * t) * SLOT_W as f32;
                let (qx, qy) = (ax + dx * t - px, ay + dy * t - py);
                let d = (qx * qx + qy * qy).sqrt();
                if d <= r + 0.7 {
                    let u = 1.0 - (d / (r + 0.7)).clamp(0.0, 1.0);
                    let shade = 0.65 + 0.35 * u;
                    let c = [col[0] * shade, col[1] * shade, col[2] * shade];
                    let a = ((r + 0.5 - d) * 1.4).clamp(0.0, 1.0);
                    self.put(x as usize, y as usize, c, a, 0.25 + 0.25 * u, ao * (0.72 + 0.28 * u), 0.88);
                }
            }
        }
    }

    /// Draws an organic leaf (lobed oak, ovate birch/hazel, or sharp leaflet) with central midrib and veins.
    #[allow(clippy::too_many_arguments)]
    pub fn leaf(
        &mut self,
        cx: f32,
        cy: f32,
        angle: f32,
        len: f32,
        width: f32,
        lobes: f32,
        serrate: f32,
        col_base: [f32; 3],
        col_tip: [f32; 3],
        ao_base: f32,
        rough: f32,
    ) {
        let (ca, sa) = (cos(angle), sin(angle));
        let (sx, sy) = (cx * SLOT_W as f32, (1.0 - cy) * SLOT_H as f32);
        let reach = (len * SLOT_W as f32).max(width * SLOT_W as f32) + 4.0;
        let min_x = (sx - reach).floor().max(4.0) as usize;
        let max_x = (sx + reach).ceil().min((SLOT_W - 5) as f32) as usize;
        let min_y = (sy - reach).floor().max(4.0) as usize;
        let max_y = (sy + reach).ceil().min((SLOT_H - 5) as f32) as usize;
        let inv_w = 1.0 / SLOT_W as f32;
        for y in min_y..=max_y {
            let ny = 1.0 - (y as f32 + 0.5) * inv_w;
            for x in min_x..=max_x {
                let nx = (x as f32 + 0.5) * inv_w;
                let (dx, dy) = (nx - cx, ny - cy);
                // Local leaf coords: u along leaf (0..len), v across leaf (-width..width).
                let lu = (dx * ca + dy * sa) / len.max(1e-4);
                if !(0.0..=1.02).contains(&lu) {
                    continue;
                }
                let lv = (-dx * sa + dy * ca) / (width * 0.5).max(1e-4);
                let env = sin(lu.clamp(0.0, 1.0) * std::f32::consts::PI).powf(0.72) * (1.0 - 0.18 * lu);
                let lobe = if lobes > 0.5 {
                    0.74 + 0.30 * (0.5 + 0.5 * sin(lu * lobes * TAU - 0.8))
                } else {
                    1.0
                };
                let tooth = if serrate > 0.0 {
                    1.0 - serrate * (0.5 + 0.5 * sin(lu * 38.0)).powf(2.0)
                } else {
                    1.0
                };
                let half_w = (env * lobe * tooth).max(0.01);
                let av = lv.abs();
                if av > half_w + 0.08 {
                    continue;
                }
                let edge_d = (half_w - av) / 0.08;
                let a = edge_d.clamp(0.0, 1.0);
                // Subtle midrib + chevron side veins.
                let midrib = (1.0 - (av / 0.09).clamp(0.0, 1.0)).powf(2.0);
                let vein_phase = (lu * 9.0 - av * 2.2) * TAU;
                let vein = (0.5 + 0.5 * sin(vein_phase)).powf(6.0) * (1.0 - av / half_w.max(0.05)).clamp(0.0, 1.0);
                let fold = 1.0 - (av / half_w.max(0.05)).clamp(0.0, 1.0);
                let shade = 0.84 + 0.22 * lu - 0.10 * midrib + 0.06 * vein;
                let c = [
                    (col_base[0] + (col_tip[0] - col_base[0]) * lu) * shade,
                    (col_base[1] + (col_tip[1] - col_base[1]) * lu) * shade + 0.03 * midrib,
                    (col_base[2] + (col_tip[2] - col_base[2]) * lu) * shade,
                ];
                let h = 0.48 + 0.22 * fold + 0.14 * lu - 0.07 * midrib - 0.03 * vein;
                self.put(x, y, c, a, h, (ao_base + 0.28 * lu).clamp(0.32, 1.0), rough);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Rng(u32);
impl Rng {
    fn next(&mut self) -> u32 {
        let mut x = self.0.wrapping_add(0x9E37_79B9);
        self.0 = x;
        x = (x ^ (x >> 16)).wrapping_mul(0x85EB_CA6B);
        x = (x ^ (x >> 13)).wrapping_mul(0xC2B2_AE35);
        x ^ (x >> 16)
    }
    fn f(&mut self) -> f32 { (self.next() & 0xFFFF) as f32 / 65536.0 }
    fn r(&mut self, lo: f32, hi: f32) -> f32 { lo + (hi - lo) * self.f() }
}

/// Paints one of the 8 botanical sprites (`0` oak, `1` birch, `2` pine, `3` spruce,
/// `4` palm frond, `5` hazel bush, `6` fern frond, `7` juniper/dry shrub).
pub fn paint_slot(slot: usize) -> SlotCanvas {
    let mut c = SlotCanvas::new();
    let mut rng = Rng(0xA11A_0001u32 ^ (slot as u32).wrapping_mul(0x27D4_EB2D));
    let pi2 = std::f32::consts::FRAC_PI_2;
    match slot {
        0 => {
            // Oak branchlet with forked twigs and lobed leaves.
            let bark = [0.22, 0.16, 0.10];
            c.twig(0.50, 0.05, 0.50, 0.45, 0.022, 0.013, bark, 0.55);
            for (ang, len) in [(-0.72, 0.36), (0.68, 0.38), (-0.28, 0.42), (0.24, 0.40)] {
                let ex = 0.50 + sin(ang) * len;
                let ey = 0.38 + cos(ang) * len;
                c.twig(0.50, 0.38, ex, ey, 0.013, 0.005, bark, 0.65);
                for k in 0..5 {
                    let t = 0.30 + k as f32 * 0.18;
                    let lx = 0.50 + (ex - 0.50) * t;
                    let ly = 0.38 + (ey - 0.38) * t;
                    let side = if k % 2 == 0 { 1.0 } else { -1.0 };
                    let la = pi2 - ang + side * rng.r(0.45, 0.95);
                    let shade = rng.r(0.76, 1.15);
                    c.leaf(
                        lx, ly, la, rng.r(0.18, 0.25), rng.r(0.10, 0.14), 4.0, 0.0,
                        [0.10 * shade, 0.23 * shade, 0.05 * shade],
                        [0.24 * shade, 0.42 * shade, 0.08 * shade],
                        0.50 + t * 0.35, 0.58,
                    );
                }
            }
            for _k in 0..6 {
                let la = pi2 + rng.r(-0.9, 0.9);
                let shade = rng.r(0.88, 1.22);
                c.leaf(
                    0.50 + rng.r(-0.14, 0.14), rng.r(0.52, 0.72), la,
                    rng.r(0.18, 0.24), rng.r(0.10, 0.13), 4.0, 0.0,
                    [0.12 * shade, 0.27 * shade, 0.05 * shade],
                    [0.28 * shade, 0.46 * shade, 0.09 * shade],
                    0.78, 0.54,
                );
            }
        }
        1 => {
            // Birch branchlet: slender drooping shoots with diamond-ovate serrated sunlit leaves.
            let bark = [0.30, 0.24, 0.18];
            c.twig(0.50, 0.06, 0.50, 0.80, 0.014, 0.004, bark, 0.60);
            for k in 0..4 {
                let y0 = 0.22 + k as f32 * 0.15;
                let side = if k % 2 == 0 { -1.0 } else { 1.0 };
                let ex = 0.50 + side * rng.r(0.20, 0.28);
                let ey = y0 + rng.r(0.08, 0.14);
                c.twig(0.50, y0, ex, ey, 0.008, 0.003, bark, 0.72);
                for j in 0..5 {
                    let t = 0.20 + j as f32 * 0.19;
                    let lx = 0.50 + (ex - 0.50) * t;
                    let ly = y0 + (ey - y0) * t;
                    let la = pi2 + side * rng.r(0.25, 1.00) + (j as f32 - 2.0) * 0.16;
                    let shade = rng.r(0.84, 1.18);
                    c.leaf(
                        lx, ly, la, rng.r(0.11, 0.16), rng.r(0.08, 0.11), 0.0, 0.14,
                        [0.24 * shade, 0.38 * shade, 0.07 * shade],
                        [0.44 * shade, 0.57 * shade, 0.12 * shade],
                        0.68 + t * 0.25, 0.52,
                    );
                }
            }
            for j in 0..4 {
                let lx = 0.50 + rng.r(-0.07, 0.07);
                let ly = 0.64 + j as f32 * 0.04;
                c.leaf(
                    lx, ly, pi2 + rng.r(-0.55, 0.55), rng.r(0.11, 0.15), rng.r(0.07, 0.10),
                    0.0, 0.12, [0.26, 0.42, 0.08], [0.48, 0.60, 0.13], 0.85, 0.50,
                );
            }
        }
        2 => {
            // Pine needle spray: radiating dark evergreen needle fans with crisp sky gaps.
            let bark = [0.24, 0.15, 0.09];
            let hubs = [(0.50, 0.26, 0.0), (0.30, 0.50, -0.52), (0.70, 0.50, 0.52), (0.50, 0.68, 0.0)];
            c.twig(0.50, 0.06, 0.50, 0.68, 0.020, 0.008, bark, 0.45);
            c.twig(0.50, 0.30, 0.30, 0.50, 0.014, 0.006, bark, 0.52);
            c.twig(0.50, 0.30, 0.70, 0.50, 0.014, 0.006, bark, 0.52);
            for (hx, hy, bias) in hubs {
                for i in 0..32 {
                    let spread = (i as f32 / 31.0 - 0.5) * 2.55;
                    let ang = pi2 - bias + spread + rng.r(-0.06, 0.06);
                    let len = rng.r(0.16, 0.27);
                    let s = rng.r(0.75, 1.25);
                    let ex = hx + cos(ang) * len;
                    let ey = hy + sin(ang) * len;
                    c.twig(
                        hx, hy, ex, ey, 0.0068, 0.0018,
                        [0.06 * s, 0.17 * s, 0.05 * s], 0.52 + hy * 0.35,
                    );
                }
                for _i in 0..16 {
                    let ang = pi2 - bias + rng.r(-1.2, 1.2);
                    let len = rng.r(0.11, 0.19);
                    let s = rng.r(0.95, 1.35);
                    c.twig(
                        hx, hy, hx + cos(ang) * len, hy + sin(ang) * len, 0.0058, 0.0016,
                        [0.10 * s, 0.24 * s, 0.07 * s], 0.72,
                    );
                }
            }
        }
        3 => {
            // Spruce needle spray: feathery herring-bone blue-green shoots.
            let bark = [0.21, 0.14, 0.09];
            c.twig(0.50, 0.05, 0.50, 0.90, 0.016, 0.004, bark, 0.48);
            let branches = [(0.24, -0.82, 0.34), (0.28, 0.80, 0.34), (0.48, -0.72, 0.28), (0.50, 0.72, 0.28), (0.70, -0.58, 0.18), (0.72, 0.58, 0.18)];
            for &(y0, ang, blen) in &branches {
                let ex = 0.50 + sin(ang) * blen;
                let ey = y0 + cos(ang) * blen * 0.55;
                c.twig(0.50, y0, ex, ey, 0.009, 0.003, bark, 0.56);
                for n in 0..20 {
                    let t = n as f32 / 19.0;
                    let sx = 0.50 + (ex - 0.50) * t;
                    let sy = y0 + (ey - y0) * t;
                    for side in [-1.0f32, 1.0] {
                        let na = pi2 - ang + side * rng.r(0.65, 1.15);
                        let nl = rng.r(0.055, 0.095) * (1.05 - t * 0.35);
                        let s = rng.r(0.76, 1.24);
                        c.twig(sx, sy, sx + cos(na) * nl, sy + sin(na) * nl, 0.006, 0.0018, [0.05 * s, 0.19 * s, 0.10 * s], 0.55 + t * 0.32);
                    }
                }
            }
            for n in 0..24 {
                let t = n as f32 / 23.0;
                let sy = 0.16 + t * 0.74;
                for side in [-1.0f32, 1.0] {
                    let na = pi2 + side * rng.r(0.45, 1.05);
                    let nl = rng.r(0.06, 0.105) * (1.0 - t * 0.35);
                    let s = rng.r(0.85, 1.30);
                    c.twig(0.50, sy, 0.50 + cos(na) * nl, sy + sin(na) * nl, 0.0055, 0.0015, [0.07 * s, 0.22 * s, 0.11 * s], 0.62 + t * 0.28);
                }
            }
        }
        4 => {
            // Palm frond: thick central rachis + sharp tapering pinnate leaflets.
            let rachis = [0.24, 0.31, 0.10];
            c.twig(0.50, 0.04, 0.50, 0.94, 0.018, 0.004, rachis, 0.55);
            for n in 0..16 {
                let t = 0.08 + n as f32 * 0.054;
                let env = sin(t * std::f32::consts::PI).powf(0.55);
                let l_len = 0.09 + 0.34 * env;
                for side in [-1.0f32, 1.0] {
                    let ang = pi2 - side * (0.95 + t * 0.25) + rng.r(-0.04, 0.04);
                    let s = rng.r(0.85, 1.18);
                    c.leaf(
                        0.50, t, ang, l_len, 0.032 + 0.016 * env, 0.0, 0.0,
                        [0.14 * s, 0.30 * s, 0.06 * s],
                        [0.29 * s, 0.46 * s, 0.09 * s],
                        0.60 + t * 0.25, 0.46,
                    );
                }
            }
        }
        5 => {
            // Hazel / broadleaf shrub sprig: lush clustered rounded leaves.
            let bark = [0.25, 0.18, 0.11];
            c.twig(0.50, 0.05, 0.50, 0.72, 0.018, 0.006, bark, 0.48);
            c.twig(0.50, 0.26, 0.24, 0.56, 0.012, 0.004, bark, 0.55);
            c.twig(0.50, 0.26, 0.76, 0.56, 0.012, 0.004, bark, 0.55);
            for i in 0..24 {
                let ang = (i as f32 / 24.0) * TAU + rng.r(-0.18, 0.18);
                let rad = rng.r(0.06, 0.26);
                let lx = 0.50 + cos(ang) * rad;
                let ly = 0.48 + sin(ang) * rad * 0.92;
                let s = rng.r(0.70, 1.18);
                c.leaf(
                    lx, ly, ang + rng.r(-0.35, 0.35), rng.r(0.15, 0.21), rng.r(0.11, 0.16),
                    0.0, 0.10,
                    [0.09 * s, 0.22 * s, 0.04 * s],
                    [0.22 * s, 0.39 * s, 0.07 * s],
                    0.46 + (rad / 0.28) * 0.40, 0.62,
                );
            }
        }
        6 => {
            // Fern frond: graceful symmetrical tapering pinnae.
            c.twig(0.50, 0.04, 0.50, 0.93, 0.011, 0.003, [0.16, 0.28, 0.07], 0.55);
            for n in 0..14 {
                let t = 0.10 + n as f32 * 0.058;
                let env = (1.0 - t * 0.85) * (0.45 + 0.55 * sin(t.min(0.6) / 0.6 * pi2));
                let l_len = 0.08 + 0.30 * env;
                for side in [-1.0f32, 1.0] {
                    let ang = pi2 - side * (1.18 - t * 0.22);
                    let s = rng.r(0.84, 1.16);
                    c.leaf(
                        0.50, t, ang, l_len, 0.048 * env + 0.018, 5.0, 0.0,
                        [0.10 * s, 0.28 * s, 0.05 * s],
                        [0.24 * s, 0.48 * s, 0.09 * s],
                        0.52 + t * 0.32, 0.56,
                    );
                }
            }
        }
        _ => {
            // Juniper / dry desert shrub: gnarled grey-brown twigs with sage-olive scale tufts.
            let bark = [0.28, 0.23, 0.17];
            c.twig(0.50, 0.06, 0.50, 0.58, 0.018, 0.006, bark, 0.55);
            for (ang, len) in [(-0.85, 0.38), (0.82, 0.38), (-0.36, 0.44), (0.34, 0.42)] {
                let ex = 0.50 + sin(ang) * len;
                let ey = 0.32 + cos(ang) * len;
                c.twig(0.50, 0.32, ex, ey, 0.011, 0.004, bark, 0.64);
                for k in 0..8 {
                    let t = 0.22 + k as f32 * 0.11;
                    let lx = 0.50 + (ex - 0.50) * t + rng.r(-0.04, 0.04);
                    let ly = 0.32 + (ey - 0.32) * t + rng.r(-0.04, 0.04);
                    let s = rng.r(0.82, 1.18);
                    c.leaf(
                        lx, ly, rng.r(0.0, TAU), rng.r(0.08, 0.13), rng.r(0.04, 0.07),
                        0.0, 0.0,
                        [0.22 * s, 0.27 * s, 0.12 * s],
                        [0.34 * s, 0.36 * s, 0.17 * s],
                        0.60 + t * 0.26, 0.80,
                    );
                }
            }
        }
    }
    c
}
