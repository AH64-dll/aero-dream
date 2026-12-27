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
            let gx = (h[y * SLOT_W + (x + 1).min(SLOT_W - 1)] - h[y * SLOT_W + x.saturating_sub(1)]) * 4.5;
            let gy = (h[(y + 1).min(SLOT_H - 1) * SLOT_W + x] - h[y.saturating_sub(1) * SLOT_W + x]) * 4.5;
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
    match slot {
        0..=7 => crate::leaves_north::paint(slot, &mut c, &mut rng),
        _ => crate::leaves_more::paint(slot, &mut c, &mut rng),
    }
    c
}
