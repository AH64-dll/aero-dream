//! Tiled height fields generated from layered noise, stamps, and terraces, plus exact queries.
use aero_jobs::Pool;
use aero_math::{Vec2, Vec3};

pub const DEFAULT_TILE_SIZE: usize = 257;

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
}

impl TerrainKind {
    pub fn from_u32(v: u32) -> Self {
        match v {
            1 => Self::Mountains,
            2 => Self::Islands,
            3 => Self::Canyon,
            4 => Self::Dunes,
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
        TerrainKind::Dunes => (
            vec![
                NoiseLayer { freq: 0.011, amp: h * 0.65, octaves: 2, seed, ridge: true },
                NoiseLayer { freq: 0.032, amp: h * 0.15, octaves: 2, seed: seed ^ 97, ridge: false },
            ],
            None,
        ),
    }
}

/// Exported raw grid suitable for physics height-field colliders.
#[derive(Clone, Debug)]
pub struct HeightFieldExport {
    pub tx: i32,
    pub tz: i32,
    pub size: usize,
    pub cell_size: f32,
    pub origin: Vec3,
    pub heights: Vec<f32>,
}

/// Exported walkable ground arrays for `aero-nav` without introducing a crate dependency cycle.
#[derive(Clone, Debug)]
pub struct NavGroundExport {
    pub tx: i32,
    pub tz: i32,
    pub size: usize,
    pub cell_size: f32,
    pub origin: Vec3,
    pub heights: Vec<f32>,
    pub slopes: Vec<f32>,
    /// `1` if cell slope `<= max_slope` and not flooded river, else `0`.
    pub walkable: Vec<u8>,
}

/// One square terrain tile of `size x size` height samples (`size = 2^k + 1` recommended for LODs).
#[derive(Clone, Debug)]
pub struct TerrainTile {
    pub tx: i32,
    pub tz: i32,
    pub size: usize,
    pub cell_size: f32,
    pub heights: Vec<f32>,
    pub wetness: Vec<f32>,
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
            heights: vec![base_height; n],
            wetness: vec![0.0; n],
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
        let s = size.clamp(5, 1025);
        let cs = cell_size.max(0.05);
        let spans = (s - 1) as i64;
        let base_wx = tx as i64 * spans;
        let base_wz = tz as i64 * spans;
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
            heights,
            wetness: vec![0.0; n],
            paint_layer: vec![0; n],
            paint_amount: vec![0.0; n],
        }
    }

    pub fn world_origin(&self) -> Vec3 {
        let span = (self.size - 1) as f32 * self.cell_size;
        Vec3::new(self.tx as f32 * span, 0.0, self.tz as f32 * span)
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

    /// Generates a deterministic tile using a built-in [`TerrainKind`] preset.
    pub fn generate_kind(
        tx: i32, tz: i32, size: usize, cell_size: f32,
        kind: TerrainKind, max_height: f32, seed: u32, pool: &Pool,
    ) -> Self {
        let (layers, terrace) = preset_for_kind(kind, max_height, seed);
        let mut tile = Self::generate(tx, tz, size, cell_size, &layers, terrace, &[], pool);
        if matches!(kind, TerrainKind::Islands) {
            let span = tile.tile_span().max(1.0);
            let o = tile.world_origin();
            for iz in 0..tile.size {
                let wz = o.z + iz as f32 * tile.cell_size;
                for ix in 0..tile.size {
                    let wx = o.x + ix as f32 * tile.cell_size;
                    let r = ((wx * wx + wz * wz).sqrt() / (span * 2.0)).clamp(0.0, 1.5);
                    let drop = (r - 0.55).max(0.0) * max_height * 0.9;
                    let idx = iz * tile.size + ix;
                    tile.heights[idx] = (tile.heights[idx] - drop).max(-max_height * 0.4);
                    if tile.heights[idx] < 0.0 {
                        tile.wetness[idx] = 1.0;
                    }
                }
            }
        }
        tile
    }

    /// Exports heights and world placement for physics terrain collision.
    pub fn export_heights(&self) -> HeightFieldExport {
        HeightFieldExport {
            tx: self.tx,
            tz: self.tz,
            size: self.size,
            cell_size: self.cell_size,
            origin: self.world_origin(),
            heights: self.heights.clone(),
        }
    }

    /// Exports walkable flags, slopes, and heights for navigation mesh baking.
    pub fn export_nav_ground(&self, max_slope: f32) -> NavGroundExport {
        let n = self.size * self.size;
        let mut slopes = Vec::with_capacity(n);
        let mut walkable = Vec::with_capacity(n);
        let ms = max_slope.clamp(0.0, 1.0);
        for iz in 0..self.size {
            for ix in 0..self.size {
                let idx = iz * self.size + ix;
                let sl = self.slope_at_grid(ix, iz);
                let in_river = self.paint_layer[idx] == 7 && self.paint_amount[idx] > 0.5;
                slopes.push(sl);
                walkable.push(u8::from(sl <= ms && !in_river));
            }
        }
        NavGroundExport {
            tx: self.tx,
            tz: self.tz,
            size: self.size,
            cell_size: self.cell_size,
            origin: self.world_origin(),
            heights: self.heights.clone(),
            slopes,
            walkable,
        }
    }
}
