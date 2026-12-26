//! Coarse multi-kilometre drainage, erosion, and talus deposit map shared deterministically across tiles.
use crate::heightfield::TerrainKind;
use crate::landforms::macro_base;
use aero_math::ln;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// Grid resolution of the coarse macro map (256 x 256 cells at 16 m = 4.096 km square).
pub const MACRO_SIZE: usize = 256;
/// Metres per coarse macro cell.
pub const MACRO_CELL: f32 = 16.0;
/// Half span in world metres covered by the coarse map.
pub const MACRO_HALF: f32 = (MACRO_SIZE as f32 - 1.0) * 0.5 * MACRO_CELL;
const CACHE_MAGIC: &[u8; 4] = b"AMAC";
const CACHE_VER: u32 = 5;
const D8: [(isize, isize, f32); 8] = [
    (-1, 0, 1.0), (1, 0, 1.0), (0, -1, 1.0), (0, 1, 1.0),
    (-1, -1, 1.4142), (1, -1, 1.4142), (-1, 1, 1.4142), (1, 1, 1.4142),
];

/// Sampled coarse erosion properties at one world XZ point.
#[derive(Clone, Copy, Debug, Default)]
pub struct MacroSample {
    /// Height offset relative to `macro_base` (carved river beds + valley widening + scree fans).
    pub delta_h: f32,
    /// Approximate macro slope magnitude `(0..~1.5)`.
    pub slope: f32,
    /// Normalized river / drainage accumulation `(0..1)`.
    pub flow: f32,
    /// Deposited alluvium and cliff-base talus scree `(0..1)`.
    pub deposit: f32,
    /// Ground moisture from flow, low bottomlands, and shoreline `(0..1)`.
    pub wetness: f32,
}

/// Deterministic coarse map built once per `(kind, seed, max_height)` and cached in memory and on disk.
pub struct MacroMap {
    pub kind: TerrainKind,
    pub seed: u32,
    pub max_height: f32,
    pub delta_h: Vec<f32>,
    pub slope: Vec<f32>,
    pub flow: Vec<f32>,
    pub deposit: Vec<f32>,
    pub wetness: Vec<f32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct HeapCell {
    key: u32,
    idx: usize,
}

impl Ord for HeapCell {
    fn cmp(&self, other: &Self) -> Ordering {
        other.key.cmp(&self.key).then_with(|| other.idx.cmp(&self.idx))
    }
}

impl PartialOrd for HeapCell {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[inline(always)]
fn float_order_key(v: f32) -> u32 {
    let bits = v.to_bits();
    if bits & 0x8000_0000 != 0 { !bits } else { bits ^ 0x8000_0000 }
}

/// Smooth cubic B-spline basis (C2, zero overshoot/ringing across carved river beds).
#[inline(always)]
fn bspline_weights(t: f32) -> [f32; 4] {
    let t2 = t * t;
    let t3 = t2 * t;
    let it = 1.0 - t;
    [
        it * it * it * (1.0 / 6.0),
        (3.0 * t3 - 6.0 * t2 + 4.0) * (1.0 / 6.0),
        (-3.0 * t3 + 3.0 * t2 + 3.0 * t + 1.0) * (1.0 / 6.0),
        t3 * (1.0 / 6.0),
    ]
}

#[inline(always)]
fn sample_bilinear(data: &[f32], gx: f32, gz: f32) -> f32 {
    let max_i = (MACRO_SIZE - 1) as isize;
    let ix = gx.floor() as isize;
    let iz = gz.floor() as isize;
    let fx = gx - ix as f32;
    let fz = gz - iz as f32;
    let x0 = ix.clamp(0, max_i) as usize;
    let x1 = (ix + 1).clamp(0, max_i) as usize;
    let z0 = iz.clamp(0, max_i) as usize * MACRO_SIZE;
    let z1 = (iz + 1).clamp(0, max_i) as usize * MACRO_SIZE;
    let a = data[z0 + x0] + (data[z0 + x1] - data[z0 + x0]) * fx;
    let b = data[z1 + x0] + (data[z1 + x1] - data[z1 + x0]) * fx;
    a + (b - a) * fz
}

#[inline(always)]
fn sample_grid(data: &[f32], gx: f32, gz: f32) -> f32 {
    let max_i = (MACRO_SIZE - 1) as isize;
    let ix = gx.floor() as isize;
    let iz = gz.floor() as isize;
    let wx = bspline_weights(gx - ix as f32);
    let wz = bspline_weights(gz - iz as f32);
    let mut sum = 0.0f32;
    for j in 0..4usize {
        let z = (iz + j as isize - 1).clamp(0, max_i) as usize;
        let row = &data[z * MACRO_SIZE..(z + 1) * MACRO_SIZE];
        let mut rs = 0.0f32;
        for i in 0..4usize {
            let x = (ix + i as isize - 1).clamp(0, max_i) as usize;
            rs += row[x] * wx[i];
        }
        sum += rs * wz[j];
    }
    sum
}

#[inline(always)]
fn fade_edge(wx: f32, wz: f32) -> f32 {
    let r = wx.abs().max(wz.abs()) / MACRO_HALF;
    if r <= 0.78 {
        1.0
    } else if r >= 0.96 {
        0.0
    } else {
        let u = (0.96 - r) / 0.18;
        u * u * (3.0 - 2.0 * u)
    }
}

impl MacroMap {
    /// Returns the shared cached map for `(kind, seed, max_height)`, building and optionally caching it.
    pub fn get(kind: TerrainKind, seed: u32, max_height: f32) -> Arc<MacroMap> {
        static CACHE: OnceLock<Mutex<BTreeMap<(u32, u32, u32), Arc<MacroMap>>>> = OnceLock::new();
        let h_bits = max_height.clamp(1.0, 2000.0).to_bits();
        let key = (kind as u32, seed, h_bits);
        let cache = CACHE.get_or_init(Default::default);
        if let Ok(guard) = cache.lock() {
            if let Some(found) = guard.get(&key) {
                return found.clone();
            }
        }
        let map = Arc::new(
            load_cached(kind, seed, max_height)
                .unwrap_or_else(|| {
                    let built = Self::build(kind, seed, max_height);
                    save_cached(&built);
                    built
                }),
        );
        if let Ok(mut guard) = cache.lock() {
            // Bound memory across arbitrary seed fuzzing.
            if guard.len() >= 16 {
                if let Some(first) = guard.keys().next().copied() {
                    guard.remove(&first);
                }
            }
            guard.insert(key, map.clone());
        }
        map
    }

    /// Generates the coarse drainage, river carving, valley smoothing, and talus deposit fields.
    pub fn build(kind: TerrainKind, seed: u32, max_height: f32) -> MacroMap {
        let n = MACRO_SIZE * MACRO_SIZE;
        let h_max = max_height.clamp(1.0, 2000.0);
        if matches!(kind, TerrainKind::Flat) {
            return MacroMap {
                kind, seed, max_height: h_max,
                delta_h: vec![0.0; n], slope: vec![0.0; n],
                flow: vec![0.0; n], deposit: vec![0.0; n], wetness: vec![0.0; n],
            };
        }
        let mut base = vec![0.0f32; n];
        let mut rain = vec![0.0f32; n];
        let mut deposit = vec![0.0f32; n];
        let mut wetness = vec![0.0f32; n];
        for iz in 0..MACRO_SIZE {
            let wz = iz as f32 * MACRO_CELL - MACRO_HALF;
            for ix in 0..MACRO_SIZE {
                let wx = ix as f32 * MACRO_CELL - MACRO_HALF;
                let s = macro_base(kind, wx, wz, h_max, seed);
                let i = iz * MACRO_SIZE + ix;
                base[i] = s.height;
                rain[i] = s.rain;
                deposit[i] = s.scree_hint;
                wetness[i] = s.wet_hint;
            }
        }
        let mut heights = base.clone();
        let mut flow = vec![0.0f32; n];
        let mut slope = vec![0.0f32; n];

        if !matches!(kind, TerrainKind::Dunes) {
            // 1. Deterministic priority-flood pit filling so every cell drains smoothly downhill.
            let filled = priority_flood(&heights);
            // 2. D8 flow direction and upstream drainage accumulation.
            let accum = accumulate_flow(&filled, &rain);
            // 3. Stream-power channel incision and gentle alluvial deposit in low flat bends.
            let carve_scale = match kind {
                TerrainKind::Mountains => 0.12 * h_max,
                TerrainKind::Canyon => 0.10 * h_max,
                TerrainKind::Hills => 0.045 * h_max,
                TerrainKind::Islands => 0.05 * h_max,
                _ => 0.0,
            };
            let river_thresh = match kind {
                TerrainKind::Canyon => 36.0,
                TerrainKind::Hills => 42.0,
                TerrainKind::Mountains => 38.0,
                _ => 24.0,
            };
            let mut raw_carve = vec![0.0f32; n];
            for iz in 1..MACRO_SIZE - 1 {
                for ix in 1..MACRO_SIZE - 1 {
                    let i = iz * MACRO_SIZE + ix;
                    let gx = (heights[i + 1] - heights[i - 1]) / (2.0 * MACRO_CELL);
                    let gz = (heights[i + MACRO_SIZE] - heights[i - MACRO_SIZE]) / (2.0 * MACRO_CELL);
                    let g = (gx * gx + gz * gz).sqrt();
                    slope[i] = g;
                    let a = accum[i];
                    let f = ((ln(1.0 + a) - 2.0) / 5.4).clamp(0.0, 1.0);
                    flow[i] = f;
                    if matches!(kind, TerrainKind::Islands) && heights[i] < -1.0 {
                        wetness[i] = 1.0;
                        continue;
                    }
                    if a > river_thresh {
                        let inc = ((a - river_thresh).sqrt() * 0.048 * (g.clamp(0.04, 0.85) + 0.12))
                            .min(1.0)
                            * carve_scale;
                        raw_carve[i] = -inc;
                        // Keep high-elevation snowfields free of dark muddy drainage wetness.
                        let low_mask = if heights[i] < h_max * 0.44 {
                            1.0
                        } else if heights[i] < h_max * 0.56 {
                            (h_max * 0.56 - heights[i]) / (h_max * 0.12)
                        } else {
                            0.0
                        };
                        wetness[i] = wetness[i].max((((f - 0.38) / 0.52).clamp(0.0, 1.0)) * low_mask);
                        // Alluvial fan / silt deposition where heavy drainage slows across flats.
                        if g < 0.22 && f > 0.35 {
                            deposit[i] = (deposit[i] + f * (0.22 - g) * 2.5).clamp(0.0, 1.0);
                        }
                    }
                }
            }
            // Widen carved trenches into natural smooth river valleys with a 3-pass Gaussian blur (zero 1-cell cracks).
            let mut tmp = vec![0.0f32; n];
            for _ in 0..3 {
                for iz in 1..MACRO_SIZE - 1 {
                    for ix in 1..MACRO_SIZE - 1 {
                        let i = iz * MACRO_SIZE + ix;
                        tmp[i] = raw_carve[i] * 0.25
                            + (raw_carve[i - 1] + raw_carve[i + 1]
                                + raw_carve[i - MACRO_SIZE] + raw_carve[i + MACRO_SIZE]) * 0.125
                            + (raw_carve[i - MACRO_SIZE - 1] + raw_carve[i - MACRO_SIZE + 1]
                                + raw_carve[i + MACRO_SIZE - 1] + raw_carve[i + MACRO_SIZE + 1]) * 0.0625;
                    }
                }
                std::mem::swap(&mut raw_carve, &mut tmp);
            }
            for i in 0..n {
                heights[i] += raw_carve[i];
            }
            // 4. Thermal talus slip builds realistic scree aprons beneath steep rock cliffs.
            let talus = MACRO_CELL * 0.48;
            let mut delta = vec![0.0f32; n];
            let mut talus_dep = vec![0.0f32; n];
            for _ in 0..6 {
                delta.fill(0.0);
                for iz in 1..MACRO_SIZE - 1 {
                    for ix in 1..MACRO_SIZE - 1 {
                        let i = iz * MACRO_SIZE + ix;
                        let h = heights[i];
                        let mut acc = 0.0f32;
                        for &(dx, dz, _) in &D8[..4] {
                            let ni = (iz as isize + dz) as usize * MACRO_SIZE + (ix as isize + dx) as usize;
                            let diff = h - heights[ni];
                            if diff > talus {
                                acc -= (diff - talus) * 0.09;
                            } else if -diff > talus {
                                let gain = (-diff - talus) * 0.09;
                                acc += gain;
                                talus_dep[i] += gain;
                            }
                        }
                        delta[i] = acc;
                    }
                }
                for i in 0..n {
                    heights[i] += delta[i];
                }
            }
            let inv_dep = 1.0 / (h_max * 0.045).max(1.0);
            for i in 0..n {
                deposit[i] = (deposit[i] + talus_dep[i] * inv_dep).clamp(0.0, 1.0);
            }
        }
        // Recompute final macro slope across the eroded field (including dunes).
        for iz in 1..MACRO_SIZE - 1 {
            for ix in 1..MACRO_SIZE - 1 {
                let i = iz * MACRO_SIZE + ix;
                let gx = (heights[i + 1] - heights[i - 1]) / (2.0 * MACRO_CELL);
                let gz = (heights[i + MACRO_SIZE] - heights[i - MACRO_SIZE]) / (2.0 * MACRO_CELL);
                slope[i] = (gx * gx + gz * gz).sqrt();
            }
        }
        let delta_h: Vec<f32> = heights.iter().zip(&base).map(|(a, b)| a - b).collect();
        MacroMap { kind, seed, max_height: h_max, delta_h, slope, flow, deposit, wetness }
    }

    /// Smoothly samples the macro erosion fields at world `(wx, wz)`, fading cleanly past the border.
    #[inline(always)]
    pub fn sample(&self, wx: f32, wz: f32) -> MacroSample {
        let edge = fade_edge(wx, wz);
        if edge <= 0.0 {
            return MacroSample::default();
        }
        let gx = (wx + MACRO_HALF) / MACRO_CELL;
        let gz = (wz + MACRO_HALF) / MACRO_CELL;
        MacroSample {
            delta_h: sample_grid(&self.delta_h, gx, gz) * edge,
            slope: sample_bilinear(&self.slope, gx, gz).max(0.0) * edge,
            flow: sample_bilinear(&self.flow, gx, gz).clamp(0.0, 1.0) * edge,
            deposit: sample_bilinear(&self.deposit, gx, gz).clamp(0.0, 1.0) * edge,
            wetness: sample_bilinear(&self.wetness, gx, gz).clamp(0.0, 1.0) * edge,
        }
    }
}

fn priority_flood(heights: &[f32]) -> Vec<f32> {
    let n = MACRO_SIZE * MACRO_SIZE;
    let mut filled = heights.to_vec();
    let mut seen = vec![false; n];
    let mut heap = BinaryHeap::with_capacity(MACRO_SIZE * 4);
    for z in 0..MACRO_SIZE {
        for x in 0..MACRO_SIZE {
            if z == 0 || x == 0 || z == MACRO_SIZE - 1 || x == MACRO_SIZE - 1 {
                let i = z * MACRO_SIZE + x;
                seen[i] = true;
                heap.push(HeapCell { key: float_order_key(filled[i]), idx: i });
            }
        }
    }
    while let Some(HeapCell { idx, .. }) = heap.pop() {
        let h = filled[idx];
        let (x, z) = ((idx % MACRO_SIZE) as isize, (idx / MACRO_SIZE) as isize);
        for &(dx, dz, _) in &D8 {
            let (nx, nz) = (x + dx, z + dz);
            if nx < 0 || nz < 0 || nx >= MACRO_SIZE as isize || nz >= MACRO_SIZE as isize {
                continue;
            }
            let ni = nz as usize * MACRO_SIZE + nx as usize;
            if seen[ni] {
                continue;
            }
            seen[ni] = true;
            if filled[ni] < h + 1e-4 {
                filled[ni] = h + 1e-4;
            }
            heap.push(HeapCell { key: float_order_key(filled[ni]), idx: ni });
        }
    }
    filled
}

fn accumulate_flow(filled: &[f32], rain: &[f32]) -> Vec<f32> {
    let n = MACRO_SIZE * MACRO_SIZE;
    let mut down = vec![u32::MAX; n];
    for z in 1..MACRO_SIZE - 1 {
        for x in 1..MACRO_SIZE - 1 {
            let i = z * MACRO_SIZE + x;
            let h = filled[i];
            let mut best_slope = 0.0f32;
            let mut best_to = u32::MAX;
            for &(dx, dz, dist) in &D8 {
                let ni = (z as isize + dz) as usize * MACRO_SIZE + (x as isize + dx) as usize;
                let s = (h - filled[ni]) / dist;
                if s > best_slope {
                    best_slope = s;
                    best_to = ni as u32;
                }
            }
            down[i] = best_to;
        }
    }
    let mut order: Vec<u32> = (0..n as u32).collect();
    order.sort_unstable_by(|&a, &b| {
        float_order_key(filled[b as usize]).cmp(&float_order_key(filled[a as usize])).then_with(|| b.cmp(&a))
    });
    let mut accum = rain.to_vec();
    for &i in &order {
        let to = down[i as usize];
        if to != u32::MAX {
            accum[to as usize] += accum[i as usize];
        }
    }
    accum
}

fn cache_path(kind: TerrainKind, seed: u32, max_height: f32) -> Option<PathBuf> {
    let root = std::env::var("XDG_CACHE_HOME")
        .or_else(|_| std::env::var("HOME").map(|h| format!("{h}/.cache")))
        .ok()?;
    let h_bits = max_height.clamp(1.0, 2000.0).to_bits();
    Some(Path::new(&root).join("aero").join("terrain").join(format!(
        "macro-v{CACHE_VER}-{}-{seed}-{h_bits:08x}.bin",
        kind as u32
    )))
}

fn load_cached(kind: TerrainKind, seed: u32, max_height: f32) -> Option<MacroMap> {
    let path = cache_path(kind, seed, max_height)?;
    let bytes = std::fs::read(&path).ok()?;
    let n = MACRO_SIZE * MACRO_SIZE;
    let expect = 20 + n * 5 * 4;
    if bytes.len() != expect || &bytes[0..4] != CACHE_MAGIC {
        return None;
    }
    let read_u32 = |off: usize| -> u32 {
        u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
    };
    if read_u32(4) != CACHE_VER || read_u32(8) != kind as u32 || read_u32(12) != seed {
        return None;
    }
    let h_bits = read_u32(16);
    if h_bits != max_height.clamp(1.0, 2000.0).to_bits() {
        return None;
    }
    let mut off = 20;
    let mut read_vec = || -> Vec<f32> {
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            let v = f32::from_bits(read_u32(off));
            out.push(if v.is_finite() { v } else { 0.0 });
            off += 4;
        }
        out
    };
    let delta_h = read_vec();
    let slope = read_vec();
    let flow = read_vec();
    let deposit = read_vec();
    let wetness = read_vec();
    Some(MacroMap { kind, seed, max_height, delta_h, slope, flow, deposit, wetness })
}

fn save_cached(map: &MacroMap) {
    if matches!(map.kind, TerrainKind::Flat) {
        return;
    }
    let Some(path) = cache_path(map.kind, map.seed, map.max_height) else { return };
    let n = MACRO_SIZE * MACRO_SIZE;
    let mut bytes = Vec::with_capacity(20 + n * 5 * 4);
    bytes.extend_from_slice(CACHE_MAGIC);
    for w in [CACHE_VER, map.kind as u32, map.seed, map.max_height.to_bits()] {
        bytes.extend_from_slice(&w.to_le_bytes());
    }
    for slice in [&map.delta_h, &map.slope, &map.flow, &map.deposit, &map.wetness] {
        for &v in slice {
            bytes.extend_from_slice(&v.to_bits().to_le_bytes());
        }
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension(format!("part{}", std::process::id()));
    let _ = std::fs::write(&tmp, &bytes).and_then(|_| std::fs::rename(&tmp, &path));
}
