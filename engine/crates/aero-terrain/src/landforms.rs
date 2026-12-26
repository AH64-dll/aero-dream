//! Pure-function multi-scale landforms: rotated derivative noise, domain warps, tectonic ridges,
//! canyon erodibility strata, and smooth slope/flow-driven fine detail (zero hard branch seams).
use crate::heightfield::TerrainKind;
use aero_math::{powf, sin};

/// 16 unit-length gradient directions around the circle to avoid axis-aligned noise creases.
const GRADS: [(f32, f32); 16] = [
    (1.0, 0.0), (0.9239, 0.3827), (0.7071, 0.7071), (0.3827, 0.9239),
    (0.0, 1.0), (-0.3827, 0.9239), (-0.7071, 0.7071), (-0.9239, 0.3827),
    (-1.0, 0.0), (-0.9239, -0.3827), (-0.7071, -0.7071), (-0.3827, -0.9239),
    (0.0, -1.0), (0.3827, -0.9239), (0.7071, -0.7071), (0.9239, -0.3827),
];

/// Base macro landform evaluation before hydraulic and thermal erosion.
#[derive(Clone, Copy, Debug)]
pub struct MacroBase {
    pub height: f32,
    pub rain: f32,
    pub scree_hint: f32,
    pub wet_hint: f32,
}

#[inline(always)]
fn hash_grad(ix: i32, iz: i32, seed: u32) -> (f32, f32) {
    let mut h = (ix as u32).wrapping_mul(0x27D4_EB2D)
        ^ (iz as u32).wrapping_mul(0x1656_67B1)
        ^ seed.wrapping_mul(0x9E37_79B9);
    h = (h ^ (h >> 15)).wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    GRADS[(h & 15) as usize]
}

/// Fast 2D gradient noise returning only `(value)`.
#[inline(always)]
pub fn noise_v(x: f32, z: f32, seed: u32) -> f32 {
    let fx = x.floor();
    let fz = z.floor();
    let ix = fx as i32;
    let iz = fz as i32;
    let dx = x - fx;
    let dz = z - fz;
    let u = dx * dx * dx * (dx * (dx * 6.0 - 15.0) + 10.0);
    let v = dz * dz * dz * (dz * (dz * 6.0 - 15.0) + 10.0);
    let (g00x, g00z) = hash_grad(ix, iz, seed);
    let (g10x, g10z) = hash_grad(ix.wrapping_add(1), iz, seed);
    let (g01x, g01z) = hash_grad(ix, iz.wrapping_add(1), seed);
    let (g11x, g11z) = hash_grad(ix.wrapping_add(1), iz.wrapping_add(1), seed);
    let a = g00x * dx + g00z * dz;
    let b = g10x * (dx - 1.0) + g10z * dz;
    let c = g01x * dx + g01z * (dz - 1.0);
    let d = g11x * (dx - 1.0) + g11z * (dz - 1.0);
    let nx0 = a + (b - a) * u;
    let nx1 = c + (d - c) * u;
    (nx0 + (nx1 - nx0) * v) * 1.15
}

/// 2D gradient noise returning `(value, d/dx, d/dz)` with quintic C2 continuity.
#[inline(always)]
pub fn noise_d(x: f32, z: f32, seed: u32) -> (f32, f32, f32) {
    let fx = x.floor();
    let fz = z.floor();
    let ix = fx as i32;
    let iz = fz as i32;
    let dx = x - fx;
    let dz = z - fz;
    let u = dx * dx * dx * (dx * (dx * 6.0 - 15.0) + 10.0);
    let v = dz * dz * dz * (dz * (dz * 6.0 - 15.0) + 10.0);
    let du = 30.0 * dx * dx * (dx * (dx - 2.0) + 1.0);
    let dv = 30.0 * dz * dz * (dz * (dz - 2.0) + 1.0);

    let (g00x, g00z) = hash_grad(ix, iz, seed);
    let (g10x, g10z) = hash_grad(ix.wrapping_add(1), iz, seed);
    let (g01x, g01z) = hash_grad(ix, iz.wrapping_add(1), seed);
    let (g11x, g11z) = hash_grad(ix.wrapping_add(1), iz.wrapping_add(1), seed);

    let a = g00x * dx + g00z * dz;
    let b = g10x * (dx - 1.0) + g10z * dz;
    let c = g01x * dx + g01z * (dz - 1.0);
    let d = g11x * (dx - 1.0) + g11z * (dz - 1.0);
    let k = a - b - c + d;

    let val = a + (b - a) * u + (c - a) * v + k * u * v;
    let gx = g00x + (g10x - g00x) * u + (g01x - g00x) * v + (g00x - g10x - g01x + g11x) * u * v;
    let gz = g00z + (g10z - g00z) * u + (g01z - g00z) * v + (g00z - g10z - g01z + g11z) * u * v;
    let dvdx = gx + du * ((b - a) + k * v);
    let dvdz = gz + dv * ((c - a) + k * u);
    (val * 1.15, dvdx * 1.15, dvdz * 1.15)
}

#[inline(always)]
fn rot(x: f32, z: f32) -> (f32, f32) {
    (0.8 * x - 0.6 * z, 0.6 * x + 0.8 * z)
}

#[inline(always)]
pub fn sstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Rotated fBm whose higher octaves weaken as accumulated slope steepens.
#[inline(always)]
pub fn erosion_fbm(x: f32, z: f32, octaves: u32, slope_damp: f32, seed: u32) -> (f32, f32, f32) {
    let (mut px, mut pz) = (x, z);
    let (mut sum, mut dx, mut dz) = (0.0f32, 0.0f32, 0.0f32);
    let mut amp = 0.5f32;
    for i in 0..octaves {
        let (n, nx, nz) = noise_d(px, pz, seed.wrapping_add(i.wrapping_mul(1013)));
        dx += nx * amp;
        dz += nz * amp;
        let atten = 1.0 / (1.0 + slope_damp * (dx * dx + dz * dz));
        sum += amp * n * atten;
        let (rx, rz) = rot(px, pz);
        px = rx * 2.03 + 13.7;
        pz = rz * 2.03 - 7.3;
        amp *= 0.48;
    }
    (sum, dx, dz)
}

/// Smooth ridged multifractal `(0..~1.0)` with customizable crest sharpness via `floor_sq`.
#[inline(always)]
pub fn ridged_fbm_sharp(
    x: f32, z: f32, octaves: u32, slope_damp: f32, floor_sq: f32, seed: u32,
) -> f32 {
    let (mut px, mut pz) = (x, z);
    let (mut sum, mut norm) = (0.0f32, 0.0f32);
    let (mut amp, mut weight) = (0.58f32, 1.0f32);
    let (mut dx, mut dz) = (0.0f32, 0.0f32);
    for i in 0..octaves {
        let (n, nx, nz) = noise_d(px, pz, seed.wrapping_add(i.wrapping_mul(1571) ^ 0x5A3C));
        let root = (n * n + floor_sq).sqrt();
        let r = ((1.04 - root) * 0.98).clamp(0.0, 1.0);
        let r2 = r * r;
        let inv_root = -n / root;
        dx += nx * inv_root * amp;
        dz += nz * inv_root * amp;
        let atten = 1.0 / (1.0 + slope_damp * (dx * dx + dz * dz));
        sum += r2 * weight * atten * amp;
        norm += amp;
        weight = (r * 1.48).clamp(0.22, 1.0);
        let (rx, rz) = rot(px, pz);
        px = rx * 2.04 + 21.3;
        pz = rz * 2.04 + 9.1;
        amp *= 0.47;
    }
    if norm > 1e-6 { sum / norm } else { 0.0 }
}

/// Smooth ridged multifractal `(0..~1.0)` with soft rounded arêtes.
#[inline(always)]
pub fn ridged_fbm(x: f32, z: f32, octaves: u32, slope_damp: f32, seed: u32) -> f32 {
    ridged_fbm_sharp(x, z, octaves, slope_damp, 0.045, seed)
}

/// Two-octave domain warp offsetting `(x, z)` so ranges, bays, and canyons curve naturally.
#[inline(always)]
pub fn warp_xz(x: f32, z: f32, freq: f32, amp: f32, seed: u32) -> (f32, f32) {
    let wx1 = noise_v(x * freq, z * freq, seed ^ 0x2F6E_2B1);
    let wz1 = noise_v(x * freq + 5.2, z * freq + 1.3, seed ^ 0x91B3_C74);
    let wx2 = noise_v(x * freq * 2.1 + 11.4, z * freq * 2.1 - 4.7, seed ^ 0x41D2_7E9);
    let wz2 = noise_v(x * freq * 2.1 - 3.9, z * freq * 2.1 + 8.6, seed ^ 0x7A05_F31);
    (x + (wx1 * 0.72 + wx2 * 0.28) * amp, z + (wz1 * 0.72 + wz2 * 0.28) * amp)
}

#[inline(always)]
fn seed_offset(seed: u32) -> (f32, f32) {
    let a = (seed.wrapping_mul(0x27D4_EB2D) & 0xFFFF) as f32 * 0.07;
    let b = (seed.wrapping_mul(0x1656_67B1) & 0xFFFF) as f32 * 0.07;
    (a, b)
}

/// Non-periodic sedimentary rock hardness factor (`0.12` sheer sandstone .. `2.15` soft shale) for canyon erosion.
#[inline(always)]
pub fn canyon_erodibility(h: f32, wx: f32, wz: f32, max_height: f32, seed: u32) -> f32 {
    let h_max = max_height.max(10.0);
    // Gentle regional geological dip keeps beds coherent across cliffs while tilting naturally.
    let dip = noise_v(wx * 0.00050, wz * 0.00050, seed ^ 0xC4A7) * h_max * 0.12;
    let y = (h + dip) / h_max;
    // Irregular non-periodic sandstone/shale beds (zero rib-cage sine stripes).
    let b0 = noise_v(y * 6.8 + 1.3, 0.7, seed ^ 0x3A1F);
    let b1 = noise_v(y * 15.0 - 2.1, 3.4, seed ^ 0x81B2);
    let hard = sstep(-0.18, 0.34, b0 * 0.72 + b1 * 0.28);
    // Bold hard caprock holds flat-topped mesas and sheer upper canyon rims.
    let cap = sstep(0.68, 0.80, y);
    let bench_mid = sstep(0.32, 0.42, y) * (1.0 - sstep(0.46, 0.54, y));
    let resistant = hard.max(cap * 0.96).max(bench_mid * 0.82);
    2.15 - resistant * 2.02
}

/// Skewed periodic dune profile: gentle convex windward ramp, sharp crest, steep leeward slip face.
#[inline(always)]
fn dune_profile(phase: f32) -> f32 {
    let f = phase - phase.floor();
    if f < 0.74 {
        let u = f / 0.74;
        (u * u * (2.4 - 1.4 * u)).clamp(0.0, 1.0)
    } else {
        let u = (f - 0.74) / 0.26;
        let r = 1.0 - u;
        (r * r * (0.65 + 0.35 * r)).clamp(0.0, 1.0)
    }
}

/// Evaluates the pure macro landform height before hydraulic and thermal erosion.
pub fn macro_base(kind: TerrainKind, wx: f32, wz: f32, max_height: f32, seed: u32) -> MacroBase {
    let h_max = max_height.clamp(1.0, 2000.0);
    let (ox, oz) = seed_offset(seed);
    let (x, z) = (wx + ox, wz + oz);
    match kind {
        TerrainKind::Flat => MacroBase { height: 0.0, rain: 0.0, scree_hint: 0.0, wet_hint: 0.0 },
        TerrainKind::Hills => {
            // Sweeping rolling hills framing broad forested valleys with distant mountain backdrops.
            let (ux, uz) = warp_xz(x, z, 0.00050, 260.0, seed);
            let (region, _, _) = erosion_fbm(ux * 0.00058, uz * 0.00058, 2, 0.8, seed ^ 11);
            let valley_open = sstep(-0.34, 0.44, region);
            let (swell, _, _) = erosion_fbm(ux * 0.0024, uz * 0.0024, 3, 1.15, seed ^ 23);
            let ridge = ridged_fbm_sharp(ux * 0.0019 + 2.3, uz * 0.0019 - 1.1, 3, 0.85, 0.036, seed ^ 29);
            let (roll, _, _) = erosion_fbm(ux * 0.0085, uz * 0.0085, 2, 1.25, seed ^ 31);
            let wave = powf((swell * 0.5 + 0.5).clamp(0.0, 1.0), 1.15) * (0.36 + valley_open * 0.40);
            let hills = 0.06 + valley_open * 0.14 + wave + ridge * 0.24 * valley_open + roll * 0.18;
            let wet = (1.0 - valley_open) * 0.30 * (1.0 - wave).clamp(0.0, 1.0);
            MacroBase { height: hills.clamp(0.0, 1.15) * h_max, rain: 0.50 + 0.50 * valley_open, scree_hint: 0.0, wet_hint: wet }
        }
        TerrainKind::Mountains => {
            // Dramatic alpine massifs: towering asymmetric pyramidal horns, sharp knife-edge arêtes,
            // steep granite cirques, and broad forested U-shaped valleys below timberline.
            let (ux, uz) = warp_xz(x, z, 0.00046, 410.0, seed);
            let (rx, rz) = rot(ux, uz);
            // Sweeping tectonic fold defines mountain ranges framing wide open valleys.
            let fold = sin(rx * 0.00175 + noise_v(ux * 0.00058, uz * 0.00058, seed ^ 17) * 2.5);
            let main_chain = (1.0 - (fold * fold + 0.018).sqrt()).clamp(0.0, 1.0);
            let cross = ridged_fbm_sharp(ux * 0.00155 + 3.1, uz * 0.00155 - 1.7, 5, 0.38, 0.008, seed ^ 53);
            let spurs = ridged_fbm_sharp(rx * 0.0036 - 1.8, rz * 0.0030 + 4.1, 4, 0.48, 0.012, seed ^ 71);
            let (basin_n, _, _) = erosion_fbm(ux * 0.00046 - 2.4, uz * 0.00046 + 4.3, 2, 0.65, seed ^ 97);
            let range_env = sstep(0.14, 0.78, main_chain * 0.54 + cross * 0.56 + (basin_n * 0.5 + 0.5) * 0.14);
            // Steep concave valley walls rising dramatically into sharp summit peaks (no flat plateau tops!).
            let valley_wall = range_env * range_env * (0.28 + 0.72 * range_env);
            let horn = powf(cross.clamp(0.0, 1.0), 1.32);
            let peaks = 0.18 + 1.08 * horn + 0.58 * spurs * (0.28 + 0.72 * cross);
            let (meadow, _, _) = erosion_fbm(ux * 0.0065, uz * 0.0065, 2, 1.0, seed ^ 149);
            let floor = 0.04 + (meadow * 0.5 + 0.5) * 0.032 * (1.0 - range_env);
            let h = (floor + valley_wall * peaks).clamp(0.0, 1.75) * h_max;
            let scree = (range_env * (1.0 - sstep(0.28, 0.62, valley_wall * peaks)) * 0.68).clamp(0.0, 1.0);
            let wet = ((1.0 - sstep(0.0, 0.25, range_env)) * 0.45).clamp(0.0, 1.0);
            MacroBase { height: h, rain: 0.45 + 1.05 * range_env, scree_hint: scree, wet_hint: wet }
        }
        TerrainKind::Islands => {
            let (ux, uz) = warp_xz(wx, wz, 0.0015, 165.0, seed);
            let dist = (ux * ux + uz * uz).sqrt();
            let main_drop = 1.0 - sstep(170.0, 510.0, dist);
            let sat_n = noise_v((ux + ox) * 0.0015, (uz + oz) * 0.0015, seed ^ 211);
            let sat_mask = sstep(0.26, 0.62, sat_n) * (1.0 - sstep(540.0, 1420.0, (wx * wx + wz * wz).sqrt()));
            let land = main_drop.max(sat_mask * 0.85);
            let ridge = ridged_fbm_sharp((ux + ox) * 0.0031, (uz + oz) * 0.0031, 4, 1.1, 0.022, seed ^ 229);
            let (soft, _, _) = erosion_fbm((ux + ox) * 0.0020, (uz + oz) * 0.0020, 2, 1.1, seed ^ 241);
            let beach = sstep(0.08, 0.44, land);
            let relief = land * land * (0.20 + 0.72 * ridge + 0.22 * (soft * 0.5 + 0.5));
            let h = (-0.28 * (1.0 - beach) + relief * (0.25 + 0.75 * beach)) * h_max;
            let wet = if h < 1.8 { sstep(1.8, -1.5, h) } else { 0.0 };
            MacroBase { height: h, rain: 0.35 + 0.85 * beach, scree_hint: 0.0, wet_hint: wet }
        }
        TerrainKind::Canyon => {
            // Bold Colorado-style mesas & meandering red-rock gorge with branching side canyons.
            // Differential erodibility carves sheer cliff bands and sloping shale aprons naturally.
            let (ux, uz) = warp_xz(x, z, 0.00072, 265.0, seed);
            let cn = noise_v(ux * 0.00090, uz * 0.00090, seed ^ 307);
            let main_dist = cn.abs();
            // Steeper canyon walls carve unmistakable mesas while remaining smooth for zero sawtooths.
            let main_cut = 1.0 - sstep(0.06, 0.27, main_dist);
            let bn = noise_v(ux * 0.0019 + 4.7, uz * 0.0019 - 3.1, seed ^ 331);
            let side_cut = (1.0 - sstep(0.04, 0.14, bn.abs())) * sstep(0.54, 0.08, main_dist);
            let cut = main_cut.max(side_cut * 0.86);
            let (plateau, _, _) = erosion_fbm(ux * 0.0012, uz * 0.0012, 3, 0.9, seed ^ 347);
            let rim = 0.88 + plateau * 0.10;
            // Broad flat gorge floor + steep concave cliffs up to flat-topped sandstone mesas.
            let valley = powf(cut.clamp(0.0, 1.0), 0.78) * 0.90;
            let raw = (rim * (1.0 - valley)).clamp(0.05, 1.04);
            // Gentle pre-sculpture ledge inflection guides stream power cleanly into sandstone shelves.
            let dip = noise_v(wx * 0.00050, wz * 0.00050, seed ^ 0xC4A7) * 0.10;
            let yw = raw + dip;
            let bench = sin(yw * 16.0 + noise_v(yw * 6.0, 2.3, seed ^ 359) * 1.9) * 0.018;
            let wall = (cut * (1.0 - cut) * 4.0).clamp(0.0, 1.0);
            let h = (raw + bench * wall).clamp(0.04, 1.06) * h_max;
            let wet = sstep(0.76, 0.98, main_cut);
            MacroBase { height: h, rain: 0.30 + 0.55 * (1.0 - cut), scree_hint: wall * 0.45, wet_hint: wet }
        }
        TerrainKind::Dunes => {
            let (wxp, wzp) = warp_xz(x, z, 0.0013, 120.0, seed ^ 401);
            let along = wxp * 0.86 + wzp * 0.51;
            let across = -wxp * 0.51 + wzp * 0.86;
            let (erg_n, _, _) = erosion_fbm(x * 0.0006, z * 0.0006, 2, 0.5, seed ^ 419);
            let erg = sstep(-0.45, 0.35, erg_n);
            let bend = noise_v(across * 0.0024, along * 0.0012, seed ^ 433);
            let primary = dune_profile(along * 0.0056 + bend * 0.62);
            let bend2 = noise_v(along * 0.0036 + 7.1, across * 0.0036 - 2.3, seed ^ 449);
            let secondary = dune_profile(along * 0.012 + across * 0.0032 + bend2 * 0.48);
            let swell = 0.25 + 0.75 * erg;
            let h = (0.04 + swell * (primary * 0.64 + secondary * 0.24)) * h_max;
            MacroBase { height: h, rain: 0.0, scree_hint: 0.0, wet_hint: 0.0 }
        }
    }
}

/// Smooth fine surface detail modulated by slope, flow, and scree deposit.
/// Strictly branchless (`sstep` blends only) so zero contour cliff cracks can ever form!
#[inline(always)]
#[allow(clippy::too_many_arguments)]
pub fn fine_detail(
    kind: TerrainKind,
    wx: f32,
    wz: f32,
    max_height: f32,
    seed: u32,
    macro_slope: f32,
    flow: f32,
    deposit: f32,
) -> f32 {
    if matches!(kind, TerrainKind::Flat) {
        return 0.0;
    }
    let h_max = max_height.clamp(1.0, 2000.0);
    let steep = sstep(0.14, 0.58, macro_slope);
    let river_calm = 1.0 - sstep(0.24, 0.80, flow) * 0.90;
    let scree_smooth = 1.0 - (deposit * 0.68).clamp(0.0, 0.68);
    match kind {
        TerrainKind::Flat => 0.0,
        TerrainKind::Hills => {
            let (n, _, _) = erosion_fbm(wx * 0.014, wz * 0.014, 2, 1.6, seed ^ 509);
            let micro = noise_v(wx * 0.041, wz * 0.041, seed ^ 521);
            (n * (0.042 + 0.025 * steep) + micro * 0.007 * (0.35 + 0.65 * steep)) * h_max * river_calm
        }
        TerrainKind::Mountains => {
            // Smoothly blend gentle alpine undulation on flats into sharp fractured rock ribs on cliffs.
            let gentle = noise_v(wx * 0.011, wz * 0.011, seed ^ 601) * 0.14;
            let crag = (ridged_fbm_sharp(wx * 0.013, wz * 0.013, 2, 0.85, 0.024, seed ^ 607) - 0.36) * 0.80;
            let rock_ribs = gentle + (crag - gentle) * steep;
            // Fine downhill-like couloir roughness on exposed steep rock (zero step discontinuities).
            let (gx, _, gz) = noise_d(wx * 0.028, wz * 0.028, seed ^ 617);
            let rill = (1.0 - (gx * gx + gz * gz + 0.08).sqrt() * 0.7).clamp(-0.6, 0.6);
            let amp = (0.007 + 0.048 * steep * scree_smooth) * river_calm;
            (rock_ribs * amp + rill * 0.011 * steep * scree_smooth * river_calm) * h_max
        }
        TerrainKind::Islands => {
            let (n, _, _) = erosion_fbm(wx * 0.013, wz * 0.013, 2, 1.6, seed ^ 701);
            let crag = (ridged_fbm(wx * 0.024, wz * 0.024, 2, 1.5, seed ^ 719) - 0.30) * steep;
            (n * (0.018 + 0.03 * steep) + crag * 0.028) * h_max * river_calm
        }
        TerrainKind::Canyon => {
            // Smooth natural sandstone flutes and talus roughness without sharp step cliffs.
            let (n, _, _) = erosion_fbm(wx * 0.016, wz * 0.016, 2, 1.8, seed ^ 809);
            let flute = noise_v(wx * 0.044 + 7.3, wz * 0.044 - 2.1, seed ^ 823);
            (n * 0.016 * (0.45 + 0.55 * steep) + flute * 0.008 * steep * scree_smooth) * h_max * river_calm
        }
        TerrainKind::Dunes => {
            let along = wx * 0.86 + wz * 0.51;
            let across = -wx * 0.51 + wz * 0.86;
            let w = noise_v(across * 0.03, along * 0.02, seed ^ 907);
            let ripple = sin(along * 0.65 + w * 2.1) * 0.0009;
            let soft = noise_v(wx * 0.016, wz * 0.016, seed ^ 919) * 0.45;
            (ripple + soft * 0.009) * h_max
        }
    }
}
