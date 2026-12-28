//! 1024x1024 (4.096 km) hydraulic + thermal eroded heightfield cached per `(kind, seed, max_height)`.
//! Uses Braun-Willett implicit stream-power incision, differential rock hardness (canyon), and
//! 8-neighbor thermal talus slip to produce dendritic valleys, crisp arêtes, and scree aprons.
use crate::heightfield::TerrainKind;
use crate::landforms::{canyon_erodibility, macro_base};
use aero_math::{ln, powf};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// Grid resolution of the eroded heightfield (1024 x 1024 cells at 4 m = 4.096 km square).
pub const MACRO_SIZE: usize = 1024;
/// Metres per eroded cell.
pub const MACRO_CELL: f32 = 4.0;
/// Half span in world metres covered by the eroded field.
pub const MACRO_HALF: f32 = (MACRO_SIZE as f32 - 1.0) * 0.5 * MACRO_CELL;
const CACHE_MAGIC: &[u8; 4] = b"AMAC";
const CACHE_VER: u32 = 7;
const D8: [(isize, isize, f32); 8] = [
    (-1, 0, 1.0), (1, 0, 1.0), (0, -1, 1.0), (0, 1, 1.0),
    (-1, -1, 1.414_213_5), (1, -1, 1.414_213_5), (-1, 1, 1.414_213_5), (1, 1, 1.414_213_5),
];

/// Sampled erosion properties at one world XZ point.
#[derive(Clone, Copy, Debug, Default)]
pub struct MacroSample {
    /// Eroded height directly sampled via C2 bicubic B-spline inside the field.
    pub height: f32,
    /// Approximate macro slope magnitude `(0..~2.0)`.
    pub slope: f32,
    /// Normalized river / drainage accumulation `(0..1)`.
    pub flow: f32,
    /// Deposited alluvium and cliff-base talus scree `(0..1)`.
    pub deposit: f32,
    /// Ground moisture from flow, low bottomlands, and shoreline `(0..1)`.
    pub wetness: f32,
    /// Signed multi-scale curvature (`+` convex ridge crest, `-` concave gully/cirque).
    pub curvature: f32,
    /// Blend weight `(0..1)` indicating how much of `height` comes from the eroded field.
    pub inside: f32,
}

/// Deterministic 1024x1024 eroded landscape (compact 8 MB RAM / disk cache).
pub struct MacroMap {
    pub kind: TerrainKind,
    pub seed: u32,
    pub max_height: f32,
    pub heights: Vec<f32>,
    pub flow: Vec<u8>,
    pub deposit: Vec<u8>,
    pub wetness: Vec<u8>,
    pub curvature: Vec<i8>,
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

/// Smooth C2 cubic B-spline weights (zero overshoot/ringing across carved river channels).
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
fn sample_bilinear_u8(data: &[u8], gx: f32, gz: f32) -> f32 {
    let max_i = (MACRO_SIZE - 1) as isize;
    let ix = gx.floor() as isize;
    let iz = gz.floor() as isize;
    let fx = gx - ix as f32;
    let fz = gz - iz as f32;
    let x0 = ix.clamp(0, max_i) as usize;
    let x1 = (ix + 1).clamp(0, max_i) as usize;
    let z0 = iz.clamp(0, max_i) as usize * MACRO_SIZE;
    let z1 = (iz + 1).clamp(0, max_i) as usize * MACRO_SIZE;
    let a = data[z0 + x0] as f32 + (data[z0 + x1] as f32 - data[z0 + x0] as f32) * fx;
    let b = data[z1 + x0] as f32 + (data[z1 + x1] as f32 - data[z1 + x0] as f32) * fx;
    (a + (b - a) * fz) * (1.0 / 255.0)
}

#[inline(always)]
fn sample_bilinear_i8(data: &[i8], gx: f32, gz: f32) -> f32 {
    let max_i = (MACRO_SIZE - 1) as isize;
    let ix = gx.floor() as isize;
    let iz = gz.floor() as isize;
    let fx = gx - ix as f32;
    let fz = gz - iz as f32;
    let x0 = ix.clamp(0, max_i) as usize;
    let x1 = (ix + 1).clamp(0, max_i) as usize;
    let z0 = iz.clamp(0, max_i) as usize * MACRO_SIZE;
    let z1 = (iz + 1).clamp(0, max_i) as usize * MACRO_SIZE;
    let a = data[z0 + x0] as f32 + (data[z0 + x1] as f32 - data[z0 + x0] as f32) * fx;
    let b = data[z1 + x0] as f32 + (data[z1 + x1] as f32 - data[z1 + x0] as f32) * fx;
    (a + (b - a) * fz) * (1.0 / 127.0)
}

#[inline(always)]
fn sample_bspline_f32(data: &[f32], gx: f32, gz: f32) -> f32 {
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
    if r <= 0.86 {
        1.0
    } else if r >= 0.99 {
        0.0
    } else {
        let u = (0.99 - r) / 0.13;
        u * u * (3.0 - 2.0 * u)
    }
}

#[inline(always)]
fn pack_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

impl MacroMap {
    /// Returns the shared cached map for `(kind, seed, max_height)`, building and caching if needed.
    pub fn get(kind: TerrainKind, seed: u32, max_height: f32) -> Arc<MacroMap> {
        static CACHE: OnceLock<Mutex<BTreeMap<(u32, u32, u32), Arc<MacroMap>>>> = OnceLock::new();
        static BUILD: OnceLock<Mutex<()>> = OnceLock::new();
        let h_bits = max_height.clamp(1.0, 2000.0).to_bits();
        let key = (kind as u32, seed, h_bits);
        let cache = CACHE.get_or_init(Default::default);
        if let Ok(guard) = cache.lock() {
            if let Some(found) = guard.get(&key) {
                return found.clone();
            }
        }
        let _single = BUILD.get_or_init(Default::default).lock();
        if let Ok(guard) = cache.lock() {
            if let Some(found) = guard.get(&key) {
                return found.clone();
            }
        }
        let map = Arc::new(
            load_cached(kind, seed, max_height).unwrap_or_else(|| {
                let built = Self::build(kind, seed, max_height);
                save_cached(&built);
                built
            }),
        );
        if let Ok(mut guard) = cache.lock() {
            if guard.len() >= 8 {
                if let Some(first) = guard.keys().next().copied() {
                    guard.remove(&first);
                }
            }
            guard.insert(key, map.clone());
        }
        map
    }

    /// Generates the 1024x1024 eroded landscape with drainage, stream-power incision, and scree.
    pub fn build(kind: TerrainKind, seed: u32, max_height: f32) -> MacroMap {
        let n = MACRO_SIZE * MACRO_SIZE;
        let h_max = max_height.clamp(1.0, 2000.0);
        if matches!(kind, TerrainKind::Flat) {
            return MacroMap {
                kind, seed, max_height: h_max,
                heights: vec![0.0; n], flow: vec![0; n],
                deposit: vec![0; n], wetness: vec![0; n], curvature: vec![0; n],
            };
        }
        let mut heights = vec![0.0f32; n];
        let mut rain = vec![0.0f32; n];
        let mut dep_f = vec![0.0f32; n];
        let mut wet_f = vec![0.0f32; n];
        for iz in 0..MACRO_SIZE {
            let wz = iz as f32 * MACRO_CELL - MACRO_HALF;
            let row = iz * MACRO_SIZE;
            for ix in 0..MACRO_SIZE {
                let wx = ix as f32 * MACRO_CELL - MACRO_HALF;
                let s = macro_base(kind, wx, wz, h_max, seed);
                let i = row + ix;
                heights[i] = s.height;
                rain[i] = s.rain;
                dep_f[i] = s.scree_hint;
                wet_f[i] = s.wet_hint;
            }
        }
        let mut flow_f = vec![0.0f32; n];
        if !matches!(kind, TerrainKind::Dunes) {
            let (cycles, k_base, talus_slope, thermal_iters) = match kind {
                TerrainKind::Mountains => (3usize, 0.046f32, 0.68f32, 3usize),
                TerrainKind::Canyon => (4, 0.068, 0.72, 2),
                TerrainKind::Islands => (2, 0.032, 0.54, 3),
                TerrainKind::Hills => (2, 0.018, 0.44, 2),
                _ => (0, 0.0, 0.5, 0),
            };
            let mut down = vec![u32::MAX; n];
            let mut dist_to = vec![MACRO_CELL; n];
            let mut accum = vec![0.0f32; n];
            let mut delta = vec![0.0f32; n];
            let mut talus_gain = vec![0.0f32; n];
            let mut order: Vec<u32> = (0..n as u32).collect();

            for cyc in 0..cycles {
                let filled = priority_flood(&heights);
                build_d8_receivers(&filled, &mut down, &mut dist_to);
                order.sort_unstable_by(|&a, &b| {
                    float_order_key(filled[b as usize])
                        .cmp(&float_order_key(filled[a as usize]))
                        .then_with(|| b.cmp(&a))
                });
                // Accumulate upstream drainage area weighted by orographic rain.
                accum.copy_from_slice(&rain);
                for &id in &order {
                    let i = id as usize;
                    let r = down[i];
                    if r != u32::MAX {
                        accum[r as usize] += accum[i];
                    }
                }
                // Braun-Willett implicit stream-power erosion (reverse order: receivers before donors).
                // Two sweeps per drainage build carve deep branching valleys without instability.
                let is_canyon = matches!(kind, TerrainKind::Canyon);
                let is_island = matches!(kind, TerrainKind::Islands);
                let k_cyc = k_base * if cyc == 0 { 1.15 } else { 0.85 };
                for _sweep in 0..2 {
                    for &id in order.iter().rev() {
                        let i = id as usize;
                        let r = down[i];
                        if r == u32::MAX { continue; }
                        let ri = r as usize;
                        let a = accum[i];
                        if a < 1.5 { continue; }
                        let h_cur = heights[i];
                        let h_rec = heights[ri];
                        if h_cur <= h_rec || (is_island && h_cur < -0.5) { continue; }
                        let rock_k = if is_canyon {
                            let wx = (i % MACRO_SIZE) as f32 * MACRO_CELL - MACRO_HALF;
                            let wz = (i / MACRO_SIZE) as f32 * MACRO_CELL - MACRO_HALF;
                            canyon_erodibility(h_cur, wx, wz, h_max, seed)
                        } else {
                            1.0
                        };
                        let fac = k_cyc * rock_k * powf(a, 0.45) / dist_to[i];
                        let h_new = (h_cur + fac * h_rec) / (1.0 + fac);
                        let inc = h_cur - h_new;
                        heights[i] = h_new;
                        // Alluvium / valley fill only slightly where incised rivers flatten out.
                        if inc > 0.01 && cyc == cycles - 1 {
                            let rel_slope = (h_cur - h_rec) / dist_to[i];
                            if rel_slope < 0.14 && a > 25.0 {
                                dep_f[ri] = (dep_f[ri] + (0.14 - rel_slope) * 0.65).min(1.0);
                            }
                        }
                    }
                }
                // Thermal talus slip gives natural scree aprons at angle of repose below steep rock.
                let talus = MACRO_CELL * talus_slope;
                for _ in 0..thermal_iters {
                    delta.fill(0.0);
                    for iz in 1..MACRO_SIZE - 1 {
                        let row = iz * MACRO_SIZE;
                        for ix in 1..MACRO_SIZE - 1 {
                            let i = row + ix;
                            let h = heights[i];
                            if is_island && h < -1.0 { continue; }
                            let max_diff = if is_canyon {
                                let wx = ix as f32 * MACRO_CELL - MACRO_HALF;
                                let wz = iz as f32 * MACRO_CELL - MACRO_HALF;
                                let er = canyon_erodibility(h, wx, wz, h_max, seed);
                                // Hard sandstone holds sheer cliff walls; soft shale slumps into scree aprons.
                                MACRO_CELL * (1.28 - (er - 0.12) * 0.44).clamp(0.36, 1.25)
                            } else if matches!(kind, TerrainKind::Mountains) {
                                // Keep high rocky horns sharp while cliff bases still shed 30° scree aprons.
                                let hi = (h / h_max).clamp(0.0, 1.0);
                                MACRO_CELL * (talus_slope + hi * 0.42)
                            } else {
                                talus
                            };
                            let mut acc = 0.0f32;
                            for &(dx, dz, _) in &D8[..4] {
                                let ni = (iz as isize + dz) as usize * MACRO_SIZE
                                    + (ix as isize + dx) as usize;
                                let diff = h - heights[ni];
                                if diff > max_diff {
                                    acc -= (diff - max_diff) * 0.125;
                                } else if -diff > max_diff {
                                    let gain = (-diff - max_diff) * 0.125;
                                    acc += gain;
                                    talus_gain[i] += gain;
                                }
                            }
                            delta[i] = acc;
                        }
                    }
                    for i in 0..n {
                        heights[i] += delta[i];
                    }
                }
            }
            // Final flow, wetness, and scree normalization.
            let inv_dep = 1.0 / (h_max * 0.028).max(0.6);
            for i in 0..n {
                let f = ((ln(1.0 + accum[i]) - 2.6) / 6.2).clamp(0.0, 1.0);
                flow_f[i] = f;
                dep_f[i] = (dep_f[i] + talus_gain[i] * inv_dep).clamp(0.0, 1.0);
                let low_mask = if heights[i] < h_max * 0.40 {
                    1.0
                } else if heights[i] < h_max * 0.54 {
                    (h_max * 0.54 - heights[i]) / (h_max * 0.14)
                } else {
                    0.0
                };
                wet_f[i] = wet_f[i].max(((f - 0.34) / 0.54).clamp(0.0, 1.0) * low_mask);
            }
        }
        // Compute multi-scale signed curvature (`+` convex ridge crest, `-` concave gully/cirque).
        let mut curvature = vec![0i8; n];
        let curv_scale = 127.0 / (MACRO_CELL * 0.22);
        for iz in 2..MACRO_SIZE - 2 {
            let row = iz * MACRO_SIZE;
            for ix in 2..MACRO_SIZE - 2 {
                let i = row + ix;
                let h = heights[i];
                let avg1 = (heights[i - 1] + heights[i + 1]
                    + heights[i - MACRO_SIZE] + heights[i + MACRO_SIZE]) * 0.25;
                let avg2 = (heights[i - 2] + heights[i + 2]
                    + heights[i - 2 * MACRO_SIZE] + heights[i + 2 * MACRO_SIZE]) * 0.25;
                let lap = (h - avg1) * 0.65 + (h - avg2) * 0.35;
                curvature[i] = (lap * curv_scale).round().clamp(-127.0, 127.0) as i8;
            }
        }
        MacroMap {
            kind, seed, max_height: h_max, heights,
            flow: flow_f.iter().map(|&v| pack_u8(v)).collect(),
            deposit: dep_f.iter().map(|&v| pack_u8(v)).collect(),
            wetness: wet_f.iter().map(|&v| pack_u8(v)).collect(),
            curvature,
        }
    }

    /// Samples eroded height (C2 bicubic B-spline) and drainage/scree/curvature at world `(wx, wz)`.
    #[inline(always)]
    pub fn sample(&self, wx: f32, wz: f32) -> MacroSample {
        let inside = fade_edge(wx, wz);
        if inside <= 0.0 {
            return MacroSample::default();
        }
        let gx = (wx + MACRO_HALF) / MACRO_CELL;
        let gz = (wz + MACRO_HALF) / MACRO_CELL;
        let height = sample_bspline_f32(&self.heights, gx, gz);
        // Central-difference slope on the eroded grid.
        let max_i = (MACRO_SIZE - 2) as isize;
        let ix = (gx.round() as isize).clamp(1, max_i) as usize;
        let iz = (gz.round() as isize).clamp(1, max_i) as usize;
        let idx = iz * MACRO_SIZE + ix;
        let dx = (self.heights[idx + 1] - self.heights[idx - 1]) / (2.0 * MACRO_CELL);
        let dz = (self.heights[idx + MACRO_SIZE] - self.heights[idx - MACRO_SIZE]) / (2.0 * MACRO_CELL);
        let slope = (dx * dx + dz * dz).sqrt();
        MacroSample {
            height,
            slope,
            flow: sample_bilinear_u8(&self.flow, gx, gz) * inside,
            deposit: sample_bilinear_u8(&self.deposit, gx, gz) * inside,
            wetness: sample_bilinear_u8(&self.wetness, gx, gz) * inside,
            curvature: sample_bilinear_i8(&self.curvature, gx, gz) * inside,
            inside,
        }
    }
}

fn priority_flood(heights: &[f32]) -> Vec<f32> {
    let n = MACRO_SIZE * MACRO_SIZE;
    let mut filled = heights.to_vec();
    let mut seen = vec![false; n];
    let mut heap = BinaryHeap::with_capacity(MACRO_SIZE * 4);
    for z in 0..MACRO_SIZE {
        let last_z = z == 0 || z == MACRO_SIZE - 1;
        for x in 0..MACRO_SIZE {
            if last_z || x == 0 || x == MACRO_SIZE - 1 {
                let i = z * MACRO_SIZE + x;
                seen[i] = true;
                heap.push(HeapCell { key: float_order_key(filled[i]), idx: i });
            }
        }
    }
    while let Some(HeapCell { idx, .. }) = heap.pop() {
        let h = filled[idx];
        let x = (idx % MACRO_SIZE) as isize;
        let z = (idx / MACRO_SIZE) as isize;
        for &(dx, dz, _) in &D8 {
            let nx = x + dx;
            let nz = z + dz;
            if nx < 0 || nz < 0 || nx >= MACRO_SIZE as isize || nz >= MACRO_SIZE as isize {
                continue;
            }
            let ni = nz as usize * MACRO_SIZE + nx as usize;
            if seen[ni] { continue; }
            seen[ni] = true;
            if filled[ni] < h + 1e-4 {
                filled[ni] = h + 1e-4;
            }
            heap.push(HeapCell { key: float_order_key(filled[ni]), idx: ni });
        }
    }
    filled
}

fn build_d8_receivers(filled: &[f32], down: &mut [u32], dist_to: &mut [f32]) {
    down.fill(u32::MAX);
    for z in 1..MACRO_SIZE - 1 {
        let row = z * MACRO_SIZE;
        for x in 1..MACRO_SIZE - 1 {
            let i = row + x;
            let h = filled[i];
            let mut best_slope = 0.0f32;
            let mut best_to = u32::MAX;
            let mut best_d = MACRO_CELL;
            for &(dx, dz, dist) in &D8 {
                let ni = (z as isize + dz) as usize * MACRO_SIZE + (x as isize + dx) as usize;
                let s = (h - filled[ni]) / dist;
                if s > best_slope {
                    best_slope = s;
                    best_to = ni as u32;
                    best_d = dist * MACRO_CELL;
                }
            }
            down[i] = best_to;
            dist_to[i] = best_d;
        }
    }
}

fn cache_path(kind: TerrainKind, seed: u32, max_height: f32) -> Option<PathBuf> {
    let root = if cfg!(windows) {
        std::env::var("LOCALAPPDATA").ok()?
    } else {
        std::env::var("XDG_CACHE_HOME").or_else(|_| std::env::var("HOME").map(|h| format!("{h}/.cache"))).ok()?
    };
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
    let expect = 20 + n * 4 + n * 4;
    if bytes.len() != expect || &bytes[0..4] != CACHE_MAGIC {
        return None;
    }
    let read_u32 = |off: usize| -> u32 {
        u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
    };
    if read_u32(4) != CACHE_VER || read_u32(8) != kind as u32 || read_u32(12) != seed {
        return None;
    }
    if read_u32(16) != max_height.clamp(1.0, 2000.0).to_bits() {
        return None;
    }
    let mut off = 20;
    let mut heights = Vec::with_capacity(n);
    for _ in 0..n {
        let v = f32::from_bits(read_u32(off));
        heights.push(if v.is_finite() { v } else { 0.0 });
        off += 4;
    }
    let flow = bytes[off..off + n].to_vec();
    off += n;
    let deposit = bytes[off..off + n].to_vec();
    off += n;
    let wetness = bytes[off..off + n].to_vec();
    off += n;
    let curvature = bytes[off..off + n].iter().map(|&b| b as i8).collect();
    Some(MacroMap { kind, seed, max_height, heights, flow, deposit, wetness, curvature })
}

fn save_cached(map: &MacroMap) {
    if matches!(map.kind, TerrainKind::Flat) {
        return;
    }
    let Some(path) = cache_path(map.kind, map.seed, map.max_height) else { return };
    let n = MACRO_SIZE * MACRO_SIZE;
    let mut bytes = Vec::with_capacity(20 + n * 8);
    bytes.extend_from_slice(CACHE_MAGIC);
    for w in [CACHE_VER, map.kind as u32, map.seed, map.max_height.to_bits()] {
        bytes.extend_from_slice(&w.to_le_bytes());
    }
    for &v in &map.heights {
        bytes.extend_from_slice(&v.to_bits().to_le_bytes());
    }
    bytes.extend_from_slice(&map.flow);
    bytes.extend_from_slice(&map.deposit);
    bytes.extend_from_slice(&map.wetness);
    bytes.extend(map.curvature.iter().map(|&b| b as u8));
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension(format!("part{}", std::process::id()));
    let _ = std::fs::write(&tmp, &bytes).and_then(|_| std::fs::rename(&tmp, &path));
}
