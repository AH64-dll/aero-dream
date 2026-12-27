//! Pictures of leaves with holes around them: eight kinds in one picture for forests, and one picture for each kind
//! that shapes ask for with `leaves=palm`. Every one grows from the lower edge upwards.
use aero_codec::RgbaImage;
use aero_math::{cos, sin, TAU};

pub const SLOT_W: usize = 512;
pub const SLOT_H: usize = 512;
pub const ATLAS_COLS: usize = 4;
pub const ATLAS_ROWS: usize = 2;
pub const ATLAS_W: usize = SLOT_W * ATLAS_COLS;
pub const ATLAS_H: usize = SLOT_H * ATLAS_ROWS;

/// Per-pixel painter state for one 512x512 foliage atlas slot.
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
    pub(crate) fn put(&mut self, x: usize, y: usize, col: [f32; 3], a: f32, h: f32, ao: f32, rough: f32) {
        if x < 6 || x >= SLOT_W - 6 || y < 6 || y >= SLOT_H - 6 {
            return;
        }
        let i = y * SLOT_W + x;
        let dst = self.rgba[i];
        if a > dst[3] * 0.80 || (a > 0.45 && h >= self.height[i]) {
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
        let min_x = (ax.min(bx) as isize - pad).max(6);
        let max_x = (ax.max(bx) as isize + pad).min(SLOT_W as isize - 7);
        let min_y = (ay.min(by) as isize - pad).max(6);
        let max_y = (ay.max(by) as isize + pad).min(SLOT_H as isize - 7);
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let t = (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0);
                let r = (r0 + (r1 - r0) * t) * SLOT_W as f32;
                let (qx, qy) = (ax + dx * t - px, ay + dy * t - py);
                let d = (qx * qx + qy * qy).sqrt();
                if d <= r + 0.8 {
                    let u = 1.0 - (d / (r + 0.8)).clamp(0.0, 1.0);
                    let shade = 0.68 + 0.32 * u;
                    let c = [col[0] * shade, col[1] * shade, col[2] * shade];
                    let a = ((r + 0.65 - d) * 1.45).clamp(0.0, 1.0);
                    self.put(x as usize, y as usize, c, a, 0.28 + 0.28 * u, ao * (0.74 + 0.26 * u), 0.84);
                }
            }
        }
    }

    /// Draws a small organic leaf with midrib and subtle side veins at natural botanical scale.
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
        let min_x = (sx - reach).floor().max(6.0) as usize;
        let max_x = (sx + reach).ceil().min((SLOT_W - 7) as f32) as usize;
        let min_y = (sy - reach).floor().max(6.0) as usize;
        let max_y = (sy + reach).ceil().min((SLOT_H - 7) as f32) as usize;
        let inv_w = 1.0 / SLOT_W as f32;
        for y in min_y..=max_y {
            let ny = 1.0 - (y as f32 + 0.5) * inv_w;
            for x in min_x..=max_x {
                let nx = (x as f32 + 0.5) * inv_w;
                let (dx, dy) = (nx - cx, ny - cy);
                let lu = (dx * ca + dy * sa) / len.max(1e-4);
                if !(0.0..=1.02).contains(&lu) {
                    continue;
                }
                let lv = (-dx * sa + dy * ca) / (width * 0.5).max(1e-4);
                let env = sin(lu.clamp(0.0, 1.0) * std::f32::consts::PI).powf(0.72) * (1.0 - 0.16 * lu);
                let lobe = if lobes > 0.5 {
                    0.76 + 0.28 * (0.5 + 0.5 * sin(lu * lobes * TAU - 0.8))
                } else {
                    1.0
                };
                let tooth = if serrate > 0.0 {
                    1.0 - serrate * (0.5 + 0.5 * sin(lu * 34.0)).powf(2.0)
                } else {
                    1.0
                };
                let half_w = (env * lobe * tooth).max(0.01);
                let av = lv.abs();
                if av > half_w + 0.10 {
                    continue;
                }
                let a = ((half_w - av) / 0.10).clamp(0.0, 1.0);
                let midrib = (1.0 - (av / 0.10).clamp(0.0, 1.0)).powf(2.0);
                let vein_phase = (lu * 8.0 - av * 2.0) * TAU;
                let vein = (0.5 + 0.5 * sin(vein_phase)).powf(6.0) * (1.0 - av / half_w.max(0.05)).clamp(0.0, 1.0);
                let fold = 1.0 - (av / half_w.max(0.05)).clamp(0.0, 1.0);
                let shade = 0.84 + 0.22 * lu - 0.10 * midrib + 0.06 * vein;
                let c = [
                    (col_base[0] + (col_tip[0] - col_base[0]) * lu) * shade,
                    (col_base[1] + (col_tip[1] - col_base[1]) * lu) * shade + 0.025 * midrib,
                    (col_base[2] + (col_tip[2] - col_base[2]) * lu) * shade,
                ];
                let h = 0.50 + 0.24 * fold + 0.12 * lu - 0.06 * midrib - 0.03 * vein;
                self.put(x, y, c, a, h, (ao_base + 0.28 * lu).clamp(0.32, 1.0), rough);
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Rng(pub u32);
impl Rng {
    fn next(&mut self) -> u32 {
        let mut x = self.0.wrapping_add(0x9E37_79B9);
        self.0 = x;
        x = (x ^ (x >> 16)).wrapping_mul(0x85EB_CA6B);
        x = (x ^ (x >> 13)).wrapping_mul(0xC2B2_AE35);
        x ^ (x >> 16)
    }
    pub fn f(&mut self) -> f32 { (self.next() & 0xFFFF) as f32 / 65536.0 }
    pub fn r(&mut self, lo: f32, hi: f32) -> f32 { lo + (hi - lo) * self.f() }
}

/// The names of the pictures. The first eight are those of the forests' picture, in its order.
pub const LEAVES: [&str; 18] = [
    "oak", "birch", "pine", "spruce", "palm", "hazel", "fern", "juniper",
    "live_oak", "moss", "cypress", "coconut", "fan", "reed", "broad", "flowers", "grass", "ivy",
];

fn light_to_byte(v: f32) -> u8 {
    let x = v.clamp(0.0, 1.0);
    let s = if x <= 0.003_130_8 { x * 12.92 } else { 1.055 * aero_math::powf(x, 1.0 / 2.4) - 0.055 };
    (s * 255.0 + 0.5).clamp(0.0, 255.0) as u8
}

/// Takes the colour of leaves into the holes next to them, so that no edge gets a dark line.
fn spread(rgba: &mut [u8], w: usize, h: usize, passes: usize) {
    let mut old = rgba.to_vec();
    for _ in 0..passes {
        old.copy_from_slice(rgba);
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) * 4;
                if old[i + 3] > 24 {
                    continue;
                }
                let (mut sum, mut count) = ([0u32; 3], 0u32);
                for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                    for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                        let n = (ny * w + nx) * 4;
                        if old[n + 3] > 24 {
                            (0..3).for_each(|k| sum[k] += old[n + k] as u32);
                            count += 1;
                        }
                    }
                }
                if count > 0 {
                    (0..3).for_each(|k| rgba[i + k] = (sum[k] / count) as u8);
                }
            }
        }
    }
}

/// Colour with holes, normals and surface of one of [`LEAVES`].
pub fn leaf_pictures(name: &str) -> Option<[RgbaImage; 3]> {
    let canvas = paint_slot(LEAVES.iter().position(|n| *n == name)?);
    let size = SLOT_W * SLOT_H * 4;
    let (mut color, mut normal, mut surface) = (vec![0u8; size], vec![255u8; size], vec![255u8; size]);
    for y in 0..SLOT_H {
        for x in 0..SLOT_W {
            let (i, h) = (y * SLOT_W + x, &canvas.height);
            let p = canvas.rgba[i];
            let at = i * 4;
            (0..3).for_each(|k| color[at + k] = light_to_byte(p[k]));
            color[at + 3] = (p[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            let gx = (h[y * SLOT_W + (x + 1).min(SLOT_W - 1)] - h[y * SLOT_W + x.saturating_sub(1)]) * 2.4;
            let gy = (h[(y + 1).min(SLOT_H - 1) * SLOT_W + x] - h[y.saturating_sub(1) * SLOT_W + x]) * 2.4;
            let len = (gx * gx + gy * gy + 1.0).sqrt();
            for (k, v) in [-gx / len, gy / len, 1.0 / len].into_iter().enumerate() {
                normal[at + k] = (v * 127.5 + 127.5).clamp(0.0, 255.0) as u8;
            }
            surface[at] = (canvas.ao[i].clamp(0.0, 1.0) * 255.0) as u8;
            surface[at + 1] = (canvas.rough[i].clamp(0.72, 1.0) * 255.0) as u8;
            surface[at + 2] = 0;
        }
    }
    spread(&mut color, SLOT_W, SLOT_H, 10);
    Some([color, normal, surface].map(|pixels| RgbaImage { width: SLOT_W as u32, height: SLOT_H as u32, pixels }))
}

/// Paints dense natural-scale twigs with realistic leaf/needle sizes (`0` oak, `1` birch, `2` pine,
/// `3` spruce, `4` palm frond, `5` hazel bush, `6` fern frond, `7` juniper/dry shrub).
pub fn paint_slot(slot: usize) -> SlotCanvas {
    let mut c = SlotCanvas::new();
    let mut rng = Rng(0xA11A_0001u32 ^ (slot as u32).wrapping_mul(0x27D4_EB2D));
    let pi2 = std::f32::consts::FRAC_PI_2;
    match slot {
        0 => paint_oak(&mut c, &mut rng, pi2),
        1 => paint_birch(&mut c, &mut rng, pi2),
        2 => paint_pine(&mut c, &mut rng, pi2),
        3 => paint_spruce(&mut c, &mut rng, pi2),
        4 => paint_palm(&mut c, &mut rng, pi2),
        5 => paint_hazel(&mut c, &mut rng),
        6 => paint_fern(&mut c, &mut rng, pi2),
        7 => paint_juniper(&mut c, &mut rng, pi2),
        _ => crate::leaves_more::paint(slot, &mut c, &mut rng),
    }
    c
}

fn paint_oak(c: &mut SlotCanvas, rng: &mut Rng, pi2: f32) {
    // Multi-forked oak bough packed with ~125 natural 8-12 cm lobed leaves (never giant plates).
    let bark = [0.20, 0.14, 0.085];
    c.twig(0.50, 0.04, 0.50, 0.52, 0.014, 0.006, bark, 0.52);
    let forks = [
        (0.50, 0.24, 0.22, 0.44), (0.50, 0.26, 0.78, 0.46),
        (0.50, 0.36, 0.18, 0.66), (0.50, 0.38, 0.82, 0.68),
        (0.50, 0.46, 0.32, 0.82), (0.50, 0.46, 0.68, 0.82),
        (0.50, 0.50, 0.50, 0.88),
    ];
    for (x0, y0, x1, y1) in forks {
        c.twig(x0, y0, x1, y1, 0.007, 0.0025, bark, 0.62);
        let dx = x1 - x0;
        let dy = y1 - y0;
        let b_ang = aero_math::atan2(dy, dx);
        for k in 0..5 {
            let t = 0.24 + k as f32 * 0.18;
            let bx = x0 + dx * t;
            let by = y0 + dy * t;
            for side in [-1.0f32, 1.0] {
                let tx = bx + cos(b_ang + side * 0.82) * rng.r(0.05, 0.10);
                let ty = by + sin(b_ang + side * 0.82) * rng.r(0.05, 0.10);
                c.twig(bx, by, tx, ty, 0.0028, 0.0012, bark, 0.70);
                for j in 0..2 {
                    let s = rng.r(0.72, 1.24);
                    let lx = bx + (tx - bx) * (0.45 + j as f32 * 0.50) + rng.r(-0.015, 0.015);
                    let ly = by + (ty - by) * (0.45 + j as f32 * 0.50) + rng.r(-0.015, 0.015);
                    let la = b_ang + side * rng.r(0.35, 1.25);
                    c.leaf(
                        lx, ly, la, rng.r(0.056, 0.088), rng.r(0.032, 0.052), 4.0, 0.0,
                        [0.095 * s, 0.215 * s, 0.045 * s],
                        [0.215 * s, 0.375 * s, 0.072 * s],
                        0.48 + ty * 0.42, 0.58,
                    );
                }
            }
        }
    }
    for _ in 0..24 {
        let ang = rng.r(0.0, TAU);
        let rad = rng.r(0.05, 0.31);
        let lx = 0.50 + cos(ang) * rad;
        let ly = 0.56 + sin(ang) * rad * 0.90;
        let s = rng.r(0.86, 1.28);
        c.leaf(
            lx, ly, pi2 + rng.r(-1.2, 1.2), rng.r(0.058, 0.086), rng.r(0.034, 0.050), 4.0, 0.0,
            [0.11 * s, 0.24 * s, 0.05 * s],
            [0.25 * s, 0.43 * s, 0.08 * s],
            0.70, 0.54,
        );
    }
}

fn paint_birch(c: &mut SlotCanvas, rng: &mut Rng, pi2: f32) {
    // Graceful slender birch spray with ~150 tiny 4-7 cm serrated diamond-ovate leaves.
    let bark = [0.28, 0.22, 0.16];
    c.twig(0.50, 0.04, 0.50, 0.88, 0.0085, 0.0022, bark, 0.60);
    for k in 0..9 {
        let y0 = 0.14 + k as f32 * 0.082;
        let side = if k % 2 == 0 { -1.0 } else { 1.0 };
        let span = (1.0 - (k as f32 / 9.0) * 0.45) * rng.r(0.24, 0.36);
        let ex = 0.50 + side * span;
        let ey = y0 + rng.r(0.04, 0.14);
        c.twig(0.50, y0, ex, ey, 0.0042, 0.0014, bark, 0.72);
        for j in 0..8 {
            let t = 0.16 + j as f32 * 0.115;
            let lx = 0.50 + (ex - 0.50) * t + rng.r(-0.015, 0.015);
            let ly = y0 + (ey - y0) * t + rng.r(-0.018, 0.018);
            let la = pi2 + side * rng.r(0.25, 1.45) + rng.r(-0.3, 0.3);
            let s = rng.r(0.82, 1.24);
            c.leaf(
                lx, ly, la, rng.r(0.036, 0.056), rng.r(0.024, 0.038), 0.0, 0.14,
                [0.20 * s, 0.34 * s, 0.06 * s],
                [0.39 * s, 0.52 * s, 0.10 * s],
                0.62 + t * 0.30, 0.50,
            );
        }
    }
    for j in 0..10 {
        let lx = 0.50 + rng.r(-0.08, 0.08);
        let ly = 0.70 + j as f32 * 0.022;
        c.leaf(
            lx, ly, pi2 + rng.r(-0.8, 0.8), rng.r(0.036, 0.052), rng.r(0.022, 0.034),
            0.0, 0.12, [0.22, 0.38, 0.07], [0.44, 0.56, 0.11], 0.84, 0.48,
        );
    }
}

fn paint_pine(c: &mut SlotCanvas, rng: &mut Rng, pi2: f32) {
    // Rugged Scots/alpine pine twigs with dense radiating tufts of fine 5-8 cm needles.
    let bark = [0.23, 0.14, 0.08];
    let hubs = [
        (0.50, 0.24, 0.0), (0.30, 0.38, -0.58), (0.70, 0.38, 0.58),
        (0.22, 0.58, -0.46), (0.78, 0.58, 0.46), (0.40, 0.68, -0.18),
        (0.60, 0.68, 0.18), (0.50, 0.80, 0.0),
    ];
    c.twig(0.50, 0.04, 0.50, 0.78, 0.014, 0.004, bark, 0.45);
    c.twig(0.50, 0.26, 0.22, 0.58, 0.009, 0.003, bark, 0.52);
    c.twig(0.50, 0.26, 0.78, 0.58, 0.009, 0.003, bark, 0.52);
    for (hx, hy, bias) in hubs {
        for _ in 0..42 {
            let ang = pi2 - bias + rng.r(-1.65, 1.65);
            let len = rng.r(0.065, 0.125);
            let s = rng.r(0.72, 1.32);
            c.twig(
                hx + rng.r(-0.025, 0.025), hy + rng.r(-0.025, 0.025),
                hx + cos(ang) * len, hy + sin(ang) * len,
                0.0028, 0.0009,
                [0.055 * s, 0.165 * s, 0.045 * s], 0.50 + hy * 0.38,
            );
        }
    }
}

fn paint_spruce(c: &mut SlotCanvas, rng: &mut Rng, pi2: f32) {
    // Feathery tapered alpine spruce bough: organic jagged outline, never a flat square card edge.
    let bark = [0.14, 0.095, 0.055];
    c.twig(0.50, 0.06, 0.50, 0.92, 0.011, 0.0024, bark, 0.42);
    let branches = [
        (0.20, -0.82, 0.24), (0.22, 0.80, 0.24),
        (0.32, -0.86, 0.34), (0.34, 0.84, 0.34),
        (0.45, -0.78, 0.33), (0.47, 0.78, 0.33),
        (0.57, -0.70, 0.28), (0.59, 0.70, 0.28),
        (0.68, -0.60, 0.22), (0.70, 0.60, 0.22),
        (0.78, -0.48, 0.14), (0.80, 0.48, 0.14),
    ];
    for &(y0, ang, blen) in &branches {
        let ex = 0.50 + sin(ang) * blen;
        let ey = y0 + cos(ang) * blen * 0.50;
        c.twig(0.50, y0, ex, ey, 0.0058, 0.0018, bark, 0.48);
        let b_ang = aero_math::atan2(ey - y0, ex - 0.50);
        for sub in 0..4 {
            let st = 0.20 + sub as f32 * 0.22;
            let sx = 0.50 + (ex - 0.50) * st;
            let sy = y0 + (ey - y0) * st;
            let side = if sub % 2 == 0 { 1.0 } else { -1.0 };
            let sa = b_ang + side * 0.62;
            let slen = rng.r(0.065, 0.115) * (1.08 - st * 0.48);
            let tx = sx + cos(sa) * slen;
            let ty = sy + sin(sa) * slen;
            c.twig(sx, sy, tx, ty, 0.0028, 0.0012, bark, 0.52);
            for n in 0..16 {
                let t = n as f32 / 15.0;
                let nx = sx + (tx - sx) * t;
                let ny = sy + (ty - sy) * t;
                for ns in [-1.0f32, 1.0] {
                    let na = sa + ns * rng.r(0.52, 1.18);
                    let nl = rng.r(0.018, 0.032) * (1.0 - t * 0.30);
                    let s = rng.r(0.68, 1.24);
                    c.twig(nx, ny, nx + cos(na) * nl, ny + sin(na) * nl, 0.0032, 0.0011, [0.028 * s, 0.115 * s, 0.034 * s], 0.48 + t * 0.34);
                }
            }
        }
        for n in 0..34 {
            let t = n as f32 / 33.0;
            let sx = 0.50 + (ex - 0.50) * t;
            let sy = y0 + (ey - y0) * t;
            for side in [-1.0f32, 1.0] {
                let na = b_ang + side * rng.r(0.46, 1.20);
                let nl = rng.r(0.020, 0.036) * (1.05 - t * 0.32);
                let s = rng.r(0.64, 1.22);
                c.twig(sx, sy, sx + cos(na) * nl, sy + sin(na) * nl, 0.0034, 0.0012, [0.026 * s, 0.108 * s, 0.032 * s], 0.44 + t * 0.38);
            }
        }
    }
    for n in 0..42 {
        let t = n as f32 / 41.0;
        let sy = 0.14 + t * 0.78;
        for side in [-1.0f32, 1.0] {
            let na = pi2 + side * rng.r(0.40, 1.12);
            let nl = rng.r(0.020, 0.036) * (1.0 - t * 0.35);
            let s = rng.r(0.76, 1.26);
            c.twig(0.50, sy, 0.50 + cos(na) * nl, sy + sin(na) * nl, 0.0032, 0.0011, [0.038 * s, 0.136 * s, 0.042 * s], 0.54 + t * 0.32);
        }
    }
}

fn paint_palm(c: &mut SlotCanvas, rng: &mut Rng, pi2: f32) {
    let rachis = [0.24, 0.31, 0.10];
    c.twig(0.50, 0.04, 0.50, 0.94, 0.014, 0.003, rachis, 0.55);
    for n in 0..22 {
        let t = 0.08 + n as f32 * 0.039;
        let env = sin(t * std::f32::consts::PI).powf(0.55);
        let l_len = 0.09 + 0.34 * env;
        for side in [-1.0f32, 1.0] {
            let ang = pi2 - side * (0.95 + t * 0.25) + rng.r(-0.04, 0.04);
            let s = rng.r(0.85, 1.18);
            c.leaf(0.50, t, ang, l_len, 0.022 + 0.012 * env, 0.0, 0.0, [0.14 * s, 0.30 * s, 0.06 * s], [0.29 * s, 0.46 * s, 0.09 * s], 0.60 + t * 0.25, 0.46);
        }
    }
}

fn paint_hazel(c: &mut SlotCanvas, rng: &mut Rng) {
    // Broadleaf shrub sprig packed with ~90 small 5-8 cm leaves (no oversized cards).
    let bark = [0.23, 0.16, 0.10];
    c.twig(0.50, 0.04, 0.50, 0.72, 0.014, 0.005, bark, 0.48);
    for (x1, y1) in [(0.20, 0.54), (0.80, 0.54), (0.30, 0.74), (0.70, 0.74)] {
        c.twig(0.50, 0.26, x1, y1, 0.008, 0.0025, bark, 0.55);
    }
    for i in 0..88 {
        let ang = (i as f32 / 88.0) * TAU + rng.r(-0.22, 0.22);
        let rad = rng.r(0.04, 0.34) * (0.65 + 0.35 * rng.f());
        let lx = 0.50 + cos(ang) * rad;
        let ly = 0.48 + sin(ang) * rad * 0.92;
        let s = rng.r(0.68, 1.24);
        c.leaf(lx, ly, ang + rng.r(-0.55, 0.55), rng.r(0.058, 0.092), rng.r(0.040, 0.066), 0.0, 0.12, [0.085 * s, 0.205 * s, 0.040 * s], [0.21 * s, 0.37 * s, 0.068 * s], 0.44 + (rad / 0.34) * 0.44, 0.62);
    }
}

fn paint_fern(c: &mut SlotCanvas, rng: &mut Rng, pi2: f32) {
    c.twig(0.50, 0.04, 0.50, 0.93, 0.009, 0.0025, [0.16, 0.28, 0.07], 0.55);
    for n in 0..18 {
        let t = 0.10 + n as f32 * 0.045;
        let env = (1.0 - t * 0.85) * (0.45 + 0.55 * sin(t.min(0.6) / 0.6 * pi2));
        let l_len = 0.08 + 0.30 * env;
        for side in [-1.0f32, 1.0] {
            let ang = pi2 - side * (1.18 - t * 0.22);
            let s = rng.r(0.84, 1.16);
            c.leaf(0.50, t, ang, l_len, 0.036 * env + 0.014, 5.0, 0.0, [0.10 * s, 0.27 * s, 0.05 * s], [0.24 * s, 0.46 * s, 0.08 * s], 0.52 + t * 0.32, 0.56);
        }
    }
}

fn paint_juniper(c: &mut SlotCanvas, rng: &mut Rng, _pi2: f32) {
    let bark = [0.26, 0.21, 0.15];
    c.twig(0.50, 0.05, 0.50, 0.62, 0.014, 0.004, bark, 0.55);
    for (ang, len) in [(-0.85, 0.38), (0.82, 0.38), (-0.36, 0.44), (0.34, 0.42)] {
        let ex = 0.50 + sin(ang) * len;
        let ey = 0.32 + cos(ang) * len;
        c.twig(0.50, 0.32, ex, ey, 0.008, 0.0025, bark, 0.64);
        for k in 0..16 {
            let t = 0.18 + k as f32 * 0.055;
            let lx = 0.50 + (ex - 0.50) * t + rng.r(-0.04, 0.04);
            let ly = 0.32 + (ey - 0.32) * t + rng.r(-0.04, 0.04);
            let s = rng.r(0.80, 1.22);
            c.leaf(lx, ly, rng.r(0.0, TAU), rng.r(0.038, 0.068), rng.r(0.020, 0.036), 0.0, 0.0, [0.20 * s, 0.26 * s, 0.11 * s], [0.32 * s, 0.35 * s, 0.16 * s], 0.58 + t * 0.28, 0.80);
        }
    }
}
