//! Tiled height fields generated from multi-scale landforms, macro drainage, stamps, and terraces.
use crate::landforms::{fine_detail, macro_base};
use crate::macro_map::MacroMap;
use aero_jobs::Pool;
use aero_math::{Vec2, Vec3};

/// One octave stack of procedural gradient noise contributing to terrain height.
#[derive(Clone, Copy, Debug)]
pub struct NoiseLayer {
    pub freq: f32,
    pub amp: f32,
    pub octaves: u32,
    pub seed: u32,
    pub ridge: bool,
}

impl Default for NoiseLayer {
    fn default() -> Self {
        Self { freq: 0.012, amp: 18.0, octaves: 4, seed: 1, ridge: false }
    }
}

/// Optional step terracing curve shaping raw heights.
#[derive(Clone, Copy, Debug)]
pub struct Terrace {
    pub step: f32,
    pub sharpness: f32, // 0 = smooth, 1 = sharp steps
}

/// Localized height stamp (plateau, crater, mound) in world XZ metres.
#[derive(Clone, Copy, Debug)]
pub struct Stamp {
    pub center: Vec2,
    pub radius: f32,
    pub height: f32,
    pub additive: bool,
}

/// Built-in terrain landform presets driven by the `terrain` component's `kind` field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerrainKind {
    Hills = 0,
    Mountains = 1,
    Islands = 2,
    Canyon = 3,
    Dunes = 4,
    Flat = 5,
}

impl TerrainKind {
    pub fn from_u32(v: u32) -> Self {
        match v {
            1 => Self::Mountains,
            2 => Self::Islands,
            3 => Self::Canyon,
            4 => Self::Dunes,
            5 => Self::Flat,
            _ => Self::Hills,
        }
    }
}

/// Builds deterministic noise layers and optional terracing for `kind`.
pub fn preset_for_kind(
    kind: TerrainKind, max_height: f32, seed: u32,
) -> (Vec<NoiseLayer>, Option<Terrace>) {
    let h = max_height.clamp(1.0, 2000.0);
    match kind {
        TerrainKind::Hills => (
            vec![
                NoiseLayer { freq: 0.008, amp: h * 0.75, octaves: 4, seed, ridge: false },
                NoiseLayer { freq: 0.025, amp: h * 0.25, octaves: 2, seed: seed ^ 17, ridge: false },
            ],
            None,
        ),
        TerrainKind::Mountains => (
            vec![
                NoiseLayer { freq: 0.005, amp: h * 0.80, octaves: 4, seed, ridge: true },
                NoiseLayer { freq: 0.018, amp: h * 0.25, octaves: 3, seed: seed ^ 31, ridge: true },
            ],
            None,
        ),
        TerrainKind::Islands => (
            vec![
                NoiseLayer { freq: 0.006, amp: h * 0.90, octaves: 4, seed, ridge: false },
                NoiseLayer { freq: 0.020, amp: h * 0.18, octaves: 2, seed: seed ^ 53, ridge: false },
            ],
            None,
        ),
        TerrainKind::Canyon => (
            vec![
                NoiseLayer { freq: 0.007, amp: h * 0.85, octaves: 4, seed, ridge: true },
                NoiseLayer { freq: 0.030, amp: h * 0.12, octaves: 2, seed: seed ^ 79, ridge: false },
            ],
            Some(Terrace { step: (h * 0.12).max(1.0), sharpness: 0.65 }),
        ),
        TerrainKind::Flat => (Vec::new(), None),
        TerrainKind::Dunes => (
            vec![
                NoiseLayer { freq: 0.011, amp: h * 0.65, octaves: 2, seed, ridge: true },
                NoiseLayer { freq: 0.032, amp: h * 0.15, octaves: 2, seed: seed ^ 97, ridge: false },
            ],
            None,
        ),
    }
}

/// One square terrain tile of `size x size` height samples (`size = 2^k + 1` recommended for LODs).
#[derive(Clone, Debug)]
pub struct TerrainTile {
    pub tx: i32,
    pub tz: i32,
    pub size: usize,
    pub cell_size: f32,
    /// Samples beyond each side that belong to the neighbours. Brushes and normals need them to agree at the border.
    pub margin: usize,
    pub heights: Vec<f32>,
    pub wetness: Vec<f32>,
    pub flow: Vec<f32>,
    pub deposit: Vec<f32>,
    pub paint_layer: Vec<u8>,
    pub paint_amount: Vec<f32>,
}

impl TerrainTile {
    /// Creates a flat tile at height `base_height`.
    pub fn flat(tx: i32, tz: i32, size: usize, cell_size: f32, base_height: f32) -> Self {
        let s = size.clamp(5, 1025);
        let n = s * s;
        Self {
            tx,
            tz,
            size: s,
            cell_size: cell_size.max(0.05),
            margin: 0,
            heights: vec![base_height; n],
            wetness: vec![0.0; n],
            flow: vec![0.0; n],
            deposit: vec![0.0; n],
            paint_layer: vec![0; n],
            paint_amount: vec![0.0; n],
        }
    }

    /// Fast 2D gradient noise using a single mix hash (4 corners, branchless fade).
    #[inline(always)]
    fn perlin_2d(x: f32, z: f32, seed: u32) -> f32 {
        let fx = x.floor();
        let fz = z.floor();
        let ix = fx as i32;
        let iz = fz as i32;
        let dx = x - fx;
        let dz = z - fz;
        let u = dx * dx * dx * (dx * (dx * 6.0 - 15.0) + 10.0);
        let v = dz * dz * dz * (dz * (dz * 6.0 - 15.0) + 10.0);
        let grad = |cx: i32, cz: i32, ox: f32, oz: f32| -> f32 {
            let h = (ix.wrapping_add(cx) as u32)
                .wrapping_mul(0x27D4_EB2D)
                ^ (iz.wrapping_add(cz) as u32).wrapping_mul(0x1656_67B1)
                ^ seed;
            let m = h ^ (h >> 15);
            let m = m.wrapping_mul(0x85EB_CA6B);
            let a = if m & 1 == 0 { ox } else { -ox };
            let b = if m & 2 == 0 { oz } else { -oz };
            a + b
        };
        let n00 = grad(0, 0, dx, dz);
        let n10 = grad(1, 0, dx - 1.0, dz);
        let n01 = grad(0, 1, dx, dz - 1.0);
        let n11 = grad(1, 1, dx - 1.0, dz - 1.0);
        let nx0 = n00 + (n10 - n00) * u;
        let nx1 = n01 + (n11 - n01) * u;
        (nx0 + (nx1 - nx0) * v) * 0.7071
    }

    #[inline(always)]
    fn fbm_2d(x: f32, z: f32, octaves: u32, seed: u32) -> f32 {
        let mut sum = 0.0f32;
        let mut amp = 0.5f32;
        let mut freq = 1.0f32;
        for i in 0..octaves {
            sum += Self::perlin_2d(x * freq, z * freq, seed.wrapping_add(i.wrapping_mul(0x9E37_79B9))) * amp;
            amp *= 0.5;
            freq *= 2.0;
        }
        sum
    }

    /// Generates a deterministic tile using `pool`. Adjacent tiles share bit-identical border heights.
    pub fn generate(
        tx: i32,
        tz: i32,
        size: usize,
        cell_size: f32,
        layers: &[NoiseLayer],
        terrace: Option<Terrace>,
        stamps: &[Stamp],
        pool: &Pool,
    ) -> Self {
        Self::generate_wide(tx, tz, size, cell_size, 0, layers, terrace, stamps, pool)
    }

    /// The same with `margin` more samples on every side.
    #[allow(clippy::too_many_arguments)]
    pub fn generate_wide(
        tx: i32,
        tz: i32,
        size: usize,
        cell_size: f32,
        margin: usize,
        layers: &[NoiseLayer],
        terrace: Option<Terrace>,
        stamps: &[Stamp],
        pool: &Pool,
    ) -> Self {
        let s = size.clamp(5, 1025) + 2 * margin;
        let cs = cell_size.max(0.05);
        let spans = (s - 2 * margin - 1) as i64;
        let base_wx = tx as i64 * spans - margin as i64;
        let base_wz = tz as i64 * spans - margin as i64;
        let total = s * s;
        let mut heights = vec![0.0f32; total];
        let grain = (total / pool.threads().max(1)).max(s);

        pool.slices(&mut heights, grain, |start, piece| {
            for (k, slot) in piece.iter_mut().enumerate() {
                let idx = start + k;
                let ix = idx % s;
                let iz = idx / s;
                let wx = (base_wx + ix as i64) as f32 * cs;
                let wz = (base_wz + iz as i64) as f32 * cs;
                let mut h = 0.0f32;
                for l in layers {
                    let v = Self::fbm_2d(wx * l.freq, wz * l.freq, l.octaves.clamp(1, 8), l.seed);
                    if l.ridge {
                        let r = 1.0 - v.abs().clamp(0.0, 1.0);
                        h += (r * r) * l.amp;
                    } else {
                        h += v * l.amp;
                    }
                }
                if let Some(t) = terrace {
                    if t.step > 1e-4 {
                        let q = (h / t.step).round() * t.step;
                        h += (q - h) * t.sharpness.clamp(0.0, 1.0);
                    }
                }
                for st in stamps {
                    let dx = wx - st.center.x;
                    let dz = wz - st.center.y;
                    let r = st.radius.max(1e-3);
                    let d2 = dx * dx + dz * dz;
                    if d2 < r * r {
                        let u = 1.0 - (d2.sqrt() / r);
                        let fall = u * u * (3.0 - 2.0 * u);
                        if st.additive {
                            h += st.height * fall;
                        } else {
                            h += (st.height - h) * fall;
                        }
                    }
                }
                *slot = if h.is_finite() { h } else { 0.0 };
            }
        });
        let n = s * s;
        Self {
            tx,
            tz,
            size: s,
            cell_size: cs,
            margin,
            heights,
            wetness: vec![0.0; n],
            flow: vec![0.0; n],
            deposit: vec![0.0; n],
            paint_layer: vec![0; n],
            paint_amount: vec![0.0; n],
        }
    }

    pub fn world_origin(&self) -> Vec3 {
        let at = |t: i32| (t as i64 * (self.size - 2 * self.margin - 1) as i64 - self.margin as i64) as f32 * self.cell_size;
        Vec3::new(at(self.tx), 0.0, at(self.tz))
    }

    pub fn tile_span(&self) -> f32 {
        (self.size - 1) as f32 * self.cell_size
    }

    #[inline(always)]
    pub fn sample_grid(&self, ix: usize, iz: usize) -> f32 {
        let x = ix.min(self.size - 1);
        let z = iz.min(self.size - 1);
        self.heights[z * self.size + x]
    }

    /// Exact bilinear height query in local tile metres `[0, tile_span]`.
    pub fn height_at_local(&self, lx: f32, lz: f32) -> f32 {
        let max_c = (self.size - 1) as f32;
        let gx = (lx / self.cell_size).clamp(0.0, max_c);
        let gz = (lz / self.cell_size).clamp(0.0, max_c);
        let ix = (gx.floor() as usize).min(self.size - 2);
        let iz = (gz.floor() as usize).min(self.size - 2);
        let fx = gx - ix as f32;
        let fz = gz - iz as f32;
        let h00 = self.heights[iz * self.size + ix];
        let h10 = self.heights[iz * self.size + ix + 1];
        let h01 = self.heights[(iz + 1) * self.size + ix];
        let h11 = self.heights[(iz + 1) * self.size + ix + 1];
        let hx0 = h00 + (h10 - h00) * fx;
        let hx1 = h01 + (h11 - h01) * fx;
        hx0 + (hx1 - hx0) * fz
    }

    pub fn height_at_world(&self, wx: f32, wz: f32) -> f32 {
        let o = self.world_origin();
        self.height_at_local(wx - o.x, wz - o.z)
    }

    /// Exact central-difference surface normal in local tile metres.
    pub fn normal_at_local(&self, lx: f32, lz: f32) -> Vec3 {
        let e = self.cell_size * 0.5;
        let hl = self.height_at_local(lx - e, lz);
        let hr = self.height_at_local(lx + e, lz);
        let hd = self.height_at_local(lx, lz - e);
        let hu = self.height_at_local(lx, lz + e);
        Vec3::new(hl - hr, 2.0 * e, hd - hu).normalize_or(Vec3::Y)
    }

    pub fn slope_at_grid(&self, ix: usize, iz: usize) -> f32 {
        let x0 = ix.saturating_sub(1);
        let x1 = (ix + 1).min(self.size - 1);
        let z0 = iz.saturating_sub(1);
        let z1 = (iz + 1).min(self.size - 1);
        let dx = (self.heights[iz * self.size + x1] - self.heights[iz * self.size + x0])
            / ((x1 - x0).max(1) as f32 * self.cell_size);
        let dz = (self.heights[z1 * self.size + ix] - self.heights[z0 * self.size + ix])
            / ((z1 - z0).max(1) as f32 * self.cell_size);
        let n = Vec3::new(-dx, 1.0, -dz).normalize_or(Vec3::Y);
        (1.0 - n.y).clamp(0.0, 1.0)
    }

    /// Raycast against the heightfield with coarse march + binary-search refinement.
    pub fn raycast(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> Option<(f32, Vec3)> {
        let d = dir.normalize();
        if d == Vec3::ZERO || !max_dist.is_finite() || max_dist <= 0.0 {
            return None;
        }
        let o = self.world_origin();
        let span = self.tile_span();
        let step = (self.cell_size * 0.5).max(0.1);
        let mut t = 0.0f32;
        let mut prev_t = 0.0f32;
        let mut prev_diff = origin.y - self.height_at_local(origin.x - o.x, origin.z - o.z);
        while t <= max_dist {
            let p = origin + d * t;
            let lx = p.x - o.x;
            let lz = p.z - o.z;
            if lx >= 0.0 && lx <= span && lz >= 0.0 && lz <= span {
                let h = self.height_at_local(lx, lz);
                let diff = p.y - h;
                if diff <= 0.0 {
                    if prev_diff <= 0.0 {
                        return Some((t, self.normal_at_local(lx, lz)));
                    }
                    let (mut lo, mut hi) = (prev_t, t);
                    for _ in 0..10 {
                        let mid = 0.5 * (lo + hi);
                        let mp = origin + d * mid;
                        let mh = self.height_at_local(mp.x - o.x, mp.z - o.z);
                        if mp.y <= mh { hi = mid; } else { lo = mid; }
                    }
                    let hp = origin + d * hi;
                    return Some((hi, self.normal_at_local(hp.x - o.x, hp.z - o.z)));
                }
                prev_diff = diff;
            }
            prev_t = t;
            t += step;
        }
        None
    }

    /// Without its margin.
    pub fn cropped(&self) -> TerrainTile {
        let (m, size) = (self.margin, self.size - 2 * self.margin);
        fn cut<T: Copy>(all: &[T], wide: usize, m: usize, size: usize) -> Vec<T> {
            all.chunks(wide).skip(m).take(size).flat_map(|row| &row[m..m + size]).copied().collect()
        }
        TerrainTile {
            size,
            margin: 0,
            heights: cut(&self.heights, self.size, m, size),
            wetness: cut(&self.wetness, self.size, m, size),
            flow: cut(&self.flow, self.size, m, size),
            deposit: cut(&self.deposit, self.size, m, size),
            paint_layer: cut(&self.paint_layer, self.size, m, size),
            paint_amount: cut(&self.paint_amount, self.size, m, size),
            ..*self
        }
    }

    /// Generates a deterministic tile using a built-in [`TerrainKind`] preset and cached macro drainage map.
    pub fn generate_kind(
        tx: i32, tz: i32, size: usize, cell_size: f32,
        margin: usize, kind: TerrainKind, max_height: f32, seed: u32, pool: &Pool,
    ) -> Self {
        let s = size.clamp(5, 1025) + 2 * margin;
        let cs = cell_size.max(0.05);
        let spans = (s - 2 * margin - 1) as i64;
        let base_wx = tx as i64 * spans - margin as i64;
        let base_wz = tz as i64 * spans - margin as i64;
        let total = s * s;
        if matches!(kind, TerrainKind::Flat) {
            return Self {
                tx, tz, size: s, cell_size: cs, margin,
                heights: vec![0.0; total], wetness: vec![0.0; total],
                flow: vec![0.0; total], deposit: vec![0.0; total],
                paint_layer: vec![0; total], paint_amount: vec![0.0; total],
            };
        }
        let macro_map = MacroMap::get(kind, seed, max_height);
        // Evaluate low-frequency `macro_base` on a global 4 m lattice and interpolate bilinearly when `cs < 4.0`.
        // Lattice indices depend only on world coords, keeping tile borders bit-identical at every LOD.
        const BASE_STEP: f32 = 4.0;
        let use_lattice = cs < BASE_STEP * 0.99;
        let min_wx = base_wx as f32 * cs;
        let min_wz = base_wz as f32 * cs;
        let max_wx = (base_wx + (s - 1) as i64) as f32 * cs;
        let max_wz = (base_wz + (s - 1) as i64) as f32 * cs;
        let gx0 = (min_wx / BASE_STEP).floor() as i32;
        let gz0 = (min_wz / BASE_STEP).floor() as i32;
        let gw = ((max_wx / BASE_STEP).ceil() as i32 - gx0 + 1).max(2) as usize;
        let gh = ((max_wz / BASE_STEP).ceil() as i32 - gz0 + 1).max(2) as usize;
        let mut lat_h = Vec::new();
        let mut lat_w = Vec::new();
        let mut lat_d = Vec::new();
        if use_lattice {
            lat_h.resize(gw * gh, 0.0f32);
            lat_w.resize(gw * gh, 0.0f32);
            lat_d.resize(gw * gh, 0.0f32);
            for lz in 0..gh {
                let wz = (gz0 + lz as i32) as f32 * BASE_STEP;
                for lx in 0..gw {
                    let wx = (gx0 + lx as i32) as f32 * BASE_STEP;
                    let mb = macro_base(kind, wx, wz, max_height, seed);
                    let li = lz * gw + lx;
                    lat_h[li] = mb.height;
                    lat_w[li] = mb.wet_hint;
                    lat_d[li] = mb.scree_hint;
                }
            }
        }
        let mut heights = vec![0.0f32; total];
        let mut wetness = vec![0.0f32; total];
        let mut flow = vec![0.0f32; total];
        let mut deposit = vec![0.0f32; total];
        let threads = pool.threads().max(1);
        let grain = (total / threads).max(s);
        let mut rows: Vec<(usize, &mut [f32], &mut [f32], &mut [f32], &mut [f32])> = Vec::new();
        let (mut hr, mut wr, mut fr, mut dr) = (&mut heights[..], &mut wetness[..], &mut flow[..], &mut deposit[..]);
        let mut off = 0usize;
        while !hr.is_empty() {
            let take = grain.min(hr.len());
            let (hc, hrest) = hr.split_at_mut(take);
            let (wc, wrest) = wr.split_at_mut(take);
            let (fc, frest) = fr.split_at_mut(take);
            let (dc, drest) = dr.split_at_mut(take);
            rows.push((off, hc, wc, fc, dc));
            (hr, wr, fr, dr) = (hrest, wrest, frest, drest);
            off += take;
        }
        let (lh_ref, lw_ref, ld_ref) = (&lat_h, &lat_w, &lat_d);
        let bilerp = |grid: &[f32], wx: f32, wz: f32| -> f32 {
            let fx = (wx / BASE_STEP) - gx0 as f32;
            let fz = (wz / BASE_STEP) - gz0 as f32;
            let x0 = (fx.floor() as isize).clamp(0, gw as isize - 2) as usize;
            let z0 = (fz.floor() as isize).clamp(0, gh as isize - 2) as usize;
            let u = (fx - x0 as f32).clamp(0.0, 1.0);
            let v = (fz - z0 as f32).clamp(0.0, 1.0);
            let r0 = z0 * gw + x0;
            let r1 = r0 + gw;
            let a = grid[r0] + (grid[r0 + 1] - grid[r0]) * u;
            let b = grid[r1] + (grid[r1 + 1] - grid[r1]) * u;
            a + (b - a) * v
        };
        pool.slices(&mut rows, 1, |_, chunks| {
            for (start, hc, wc, fc, dc) in chunks.iter_mut() {
                for k in 0..hc.len() {
                    let idx = *start + k;
                    let ix = idx % s;
                    let iz = idx / s;
                    let wx = (base_wx + ix as i64) as f32 * cs;
                    let wz = (base_wz + iz as i64) as f32 * cs;
                    let (bh, bw, bd) = if use_lattice {
                        (bilerp(lh_ref, wx, wz), bilerp(lw_ref, wx, wz), bilerp(ld_ref, wx, wz))
                    } else {
                        let b = macro_base(kind, wx, wz, max_height, seed);
                        (b.height, b.wet_hint, b.scree_hint)
                    };
                    let m = macro_map.sample(wx, wz);
                    let detail = fine_detail(kind, wx, wz, max_height, seed, m.slope, m.flow, m.deposit);
                    let h = bh + m.delta_h + detail;
                    hc[k] = if h.is_finite() { h } else { 0.0 };
                    let mut w = bw.max(m.wetness);
                    if matches!(kind, TerrainKind::Islands) && hc[k] < 0.5 {
                        w = w.max(((0.5 - hc[k]) / 2.0 + 0.5).clamp(0.0, 1.0));
                    }
                    wc[k] = w.clamp(0.0, 1.0);
                    fc[k] = m.flow;
                    dc[k] = bd.max(m.deposit).clamp(0.0, 1.0);
                }
            }
        });
        Self {
            tx, tz, size: s, cell_size: cs, margin,
            heights, wetness, flow, deposit,
            paint_layer: vec![0; total], paint_amount: vec![0.0; total],
        }
    }
}
