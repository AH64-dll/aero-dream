//! Pure-function multi-scale landforms: rotated derivative noise, domain warps, ridges, and strata.
use crate::heightfield::TerrainKind;
use aero_math::sin;

/// 16 unit-length gradient directions around the circle to avoid axis-aligned noise creases.
const GRADS: [(f32, f32); 16] = [
    (1.0, 0.0), (0.9239, 0.3827), (0.7071, 0.7071), (0.3827, 0.9239),
    (0.0, 1.0), (-0.3827, 0.9239), (-0.7071, 0.7071), (-0.9239, 0.3827),
    (-1.0, 0.0), (-0.9239, -0.3827), (-0.7071, -0.7071), (-0.3827, -0.9239),
    (0.0, -1.0), (0.3827, -0.9239), (0.7071, -0.7071), (0.9239, -0.3827),
];

/// Base macro landform evaluation before coarse drainage/erosion adjustments.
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
fn sstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Rotated fBm whose higher octaves weaken as accumulated slope steepens (smooth valleys, crisp peaks).
#[inline(always)]
pub fn erosion_fbm(x: f32, z: f32, octaves: u32, slope_damp: f32, seed: u32) -> (f32, f32, f32) {
    let (mut px, mut pz) = (x, z);
    let (mut sum, mut dx, mut dz) = (0.0f32, 0.0f32, 0.0f32);
    let (mut amp, mut freq) = (0.5f32, 1.0f32);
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
        freq *= 2.03;
    }
    let _ = freq;
    (sum, dx, dz)
}

/// Smooth ridged multifractal `(0..~1.1)` with branch-weighted octaves and slope damping.
#[inline(always)]
pub fn ridged_fbm(x: f32, z: f32, octaves: u32, slope_damp: f32, seed: u32) -> f32 {
    let (mut px, mut pz) = (x, z);
    let (mut sum, mut norm) = (0.0f32, 0.0f32);
    let (mut amp, mut weight) = (0.55f32, 1.0f32);
    let (mut dx, mut dz) = (0.0f32, 0.0f32);
    for i in 0..octaves {
        let (n, nx, nz) = noise_d(px, pz, seed.wrapping_add(i.wrapping_mul(1571) ^ 0x5A3C));
        let root = (n * n + 0.004).sqrt();
        let r = (1.0 - root).clamp(0.0, 1.0);
        let r2 = r * r;
        let inv_root = -n / root;
        dx += nx * inv_root * amp;
        dz += nz * inv_root * amp;
        let atten = 1.0 / (1.0 + slope_damp * (dx * dx + dz * dz));
        let sig = r2 * weight * atten;
        sum += sig * amp;
        norm += amp;
        weight = (r * 1.55).clamp(0.18, 1.0);
        let (rx, rz) = rot(px, pz);
        px = rx * 2.07 + 21.3;
        pz = rz * 2.07 + 9.1;
        amp *= 0.49;
    }
    if norm > 1e-6 { sum / norm } else { 0.0 }
}

/// Two-octave domain warp offsetting `(x, z)` so ranges, bays, and canyons curve naturally.
#[inline(always)]
pub fn warp_xz(x: f32, z: f32, freq: f32, amp: f32, seed: u32) -> (f32, f32) {
    let (wx1, _, _) = noise_d(x * freq, z * freq, seed ^ 0x2F6E_2B1);
    let (wz1, _, _) = noise_d(x * freq + 5.2, z * freq + 1.3, seed ^ 0x91B3_C74);
    let (wx2, _, _) = noise_d(x * freq * 2.1 + 11.4, z * freq * 2.1 - 4.7, seed ^ 0x41D2_7E9);
    let (wz2, _, _) = noise_d(x * freq * 2.1 - 3.9, z * freq * 2.1 + 8.6, seed ^ 0x7A05_F31);
    (x + (wx1 * 0.72 + wx2 * 0.28) * amp, z + (wz1 * 0.72 + wz2 * 0.28) * amp)
}

/// Gently shifts seed coordinates so each seed explores a fresh arrangement of ridges and valleys.
#[inline(always)]
fn seed_offset(seed: u32) -> (f32, f32) {
    let a = (seed.wrapping_mul(0x27D4_EB2D) & 0xFFFF) as f32 * 0.07;
    let b = (seed.wrapping_mul(0x1656_67B1) & 0xFFFF) as f32 * 0.07;
    (a, b)
}

/// Geological stepped sandstone strata curve with variable cliff/bench bands and slight dip wobble.
#[inline(always)]
fn strata_curve(h: f32, step: f32, wobble: f32) -> f32 {
    if step <= 1e-4 {
        return h;
    }
    let y = h + wobble;
    let t = y / step;
    let k = t.floor();
    let f = t - k;
    // Steep riser for the lower third, gently sloping shale bench for the upper two thirds.
    let bench = if f < 0.30 {
        f * 2.35
    } else {
        let u = (f - 0.30) / 0.70;
        0.705 + 0.295 * (u * u * (3.0 - 2.0 * u))
    };
    (k + bench) * step - wobble
}

/// Skewed periodic dune profile: gentle convex windward ramp, sharp crest, steep leeward slip face.
#[inline(always)]
fn dune_profile(phase: f32) -> f32 {
    let f = phase - phase.floor();
    if f < 0.74 {
        let u = f / 0.74;
        // Soft trough rising gently toward a crisp crest.
        let s = u * u * (2.4 - 1.4 * u);
        s.clamp(0.0, 1.0)
    } else {
        let u = (f - 0.74) / 0.26;
        // Steep slip face curving cleanly into the interdune trough.
        let r = 1.0 - u;
        (r * r * (0.65 + 0.35 * r)).clamp(0.0, 1.0)
    }
}

/// Evaluates the pure macro landform height before coarse drainage carving and talus deposition.
pub fn macro_base(kind: TerrainKind, wx: f32, wz: f32, max_height: f32, seed: u32) -> MacroBase {
    let h_max = max_height.clamp(1.0, 2000.0);
    let (ox, oz) = seed_offset(seed);
    let (x, z) = (wx + ox, wz + oz);
    match kind {
        TerrainKind::Flat => MacroBase { height: 0.0, rain: 0.0, scree_hint: 0.0, wet_hint: 0.0 },
        TerrainKind::Hills => {
            let (ux, uz) = warp_xz(x, z, 0.00055, 280.0, seed);
            let (region, _, _) = erosion_fbm(ux * 0.00068, uz * 0.00068, 3, 1.2, seed ^ 11);
            let plain_mask = sstep(-0.32, 0.38, region);
            let (rolling, _, _) = erosion_fbm(ux * 0.0021, uz * 0.0021, 3, 1.8, seed ^ 23);
            let upland = ridged_fbm(ux * 0.0014, uz * 0.0014, 2, 1.4, seed ^ 41);
            let base = (0.06 + plain_mask * 0.22 + (rolling * 0.5 + 0.5) * (0.14 + plain_mask * 0.44)
                + plain_mask * plain_mask * upland * 0.28)
                .clamp(0.0, 1.1);
            let h = base * h_max;
            let wet = (1.0 - plain_mask) * 0.45 * (1.0 - (rolling * 0.5 + 0.5)).clamp(0.0, 1.0);
            MacroBase { height: h, rain: 0.65 + 0.55 * plain_mask, scree_hint: 0.0, wet_hint: wet }
        }
        TerrainKind::Mountains => {
            let (ux, uz) = warp_xz(x, z, 0.00055, 340.0, seed);
            // Wide curving mountain chains separated by broad glacial/fluvial valleys.
            let (chain_n, _, _) = noise_d(ux * 0.00058 + 3.1, uz * 0.00058 - 1.7, seed ^ 17);
            let chain_ridge = 1.0 - (chain_n * chain_n + 0.025).sqrt();
            let (basin_n, _, _) = erosion_fbm(ux * 0.00048 - 2.4, uz * 0.00048 + 4.3, 2, 0.8, seed ^ 53);
            let range_mask = sstep(0.14, 0.78, chain_ridge * 0.72 + (basin_n * 0.5 + 0.5) * 0.42);
            // Primary mountain crests and branching secondary spurs.
            let spine = ridged_fbm(ux * 0.00145, uz * 0.00145, 3, 1.6, seed ^ 71);
            let spurs = ridged_fbm(ux * 0.0036 + 9.4, uz * 0.0036 - 6.2, 2, 2.0, seed ^ 97);
            let (mass, _, _) = erosion_fbm(ux * 0.0011, uz * 0.0011, 2, 1.2, seed ^ 131);
            let valley_floor = 0.05 + (mass * 0.5 + 0.5) * 0.11;
            let alpine = range_mask * (0.20 + 0.58 * spine + 0.28 * spine * spurs + 0.10 * (mass * 0.5 + 0.5));
            let peak = (valley_floor + alpine).clamp(0.0, 1.18);
            let scree = (range_mask * (1.0 - sstep(0.32, 0.72, peak)) * 0.55).clamp(0.0, 1.0);
            let wet = ((1.0 - range_mask) * 0.55).clamp(0.0, 1.0);
            MacroBase { height: peak * h_max, rain: 0.45 + 1.1 * range_mask, scree_hint: scree, wet_hint: wet }
        }
        TerrainKind::Islands => {
            // Central large island plus satellite islets warped into bays and headlands.
            let (ux, uz) = warp_xz(wx, wz, 0.0016, 155.0, seed);
            let dist = (ux * ux + uz * uz).sqrt();
            let main_drop = 1.0 - sstep(170.0, 480.0, dist);
            let (sat_n, _, _) = noise_d((ux + ox) * 0.00155, (uz + oz) * 0.00155, seed ^ 211);
            let sat_mask = sstep(0.28, 0.62, sat_n) * (1.0 - sstep(520.0, 1380.0, (wx * wx + wz * wz).sqrt()));
            let land = main_drop.max(sat_mask * 0.85);
            let ridge = ridged_fbm((ux + ox) * 0.0031, (uz + oz) * 0.0031, 3, 1.5, seed ^ 229);
            let (soft, _, _) = erosion_fbm((ux + ox) * 0.0022, (uz + oz) * 0.0022, 2, 1.2, seed ^ 241);
            // Smooth sandy coastal shelf sloping gently through sea level (y = 0).
            let relief = land * (0.14 + 0.56 * ridge + 0.22 * (soft * 0.5 + 0.5));
            let beach = sstep(0.08, 0.42, land);
            let h = (-0.32 * (1.0 - beach) + relief * (0.28 + 0.72 * beach)) * h_max;
            let wet = if h < 1.8 { sstep(1.8, -1.5, h) } else { 0.0 };
            MacroBase { height: h, rain: 0.4 + 0.9 * beach, scree_hint: 0.0, wet_hint: wet }
        }
        TerrainKind::Canyon => {
            let (ux, uz) = warp_xz(x, z, 0.00072, 260.0, seed);
            // Main sinuous river canyon cutting across the sandstone plateau.
            let (cn, _, _) = noise_d(ux * 0.00082, uz * 0.00082, seed ^ 307);
            let main_dist = cn.abs();
            let main_cut = 1.0 - sstep(0.06, 0.28, main_dist);
            // Branching side gorges joining the main canyon corridor.
            let (bn, _, _) = noise_d(ux * 0.0019 + 4.7, uz * 0.0019 - 3.1, seed ^ 331);
            let side_cut = (1.0 - sstep(0.03, 0.14, bn.abs())) * sstep(0.55, 0.08, main_dist);
            let cut = main_cut.max(side_cut * 0.78);
            let (plateau, _, _) = erosion_fbm(ux * 0.0012, uz * 0.0012, 2, 1.0, seed ^ 347);
            let rim = 0.78 + plateau * 0.14;
            let (dip_n, _, _) = noise_d(x * 0.0014, z * 0.0014, seed ^ 367);
            let raw = (rim * (1.0 - cut * 0.92)).clamp(0.04, 0.96);
            let step = (h_max * 0.13).max(4.0);
            let h = strata_curve(raw * h_max, step, dip_n * step * 0.8);
            let wall = (cut * (1.0 - cut) * 4.0).clamp(0.0, 1.0);
            let wet = sstep(0.62, 0.94, main_cut);
            MacroBase { height: h, rain: 0.35 + 0.65 * (1.0 - cut), scree_hint: wall * 0.45, wet_hint: wet }
        }
        TerrainKind::Dunes => {
            // Prevailing wind along (0.86, 0.51) creates sweeping transverse & crescent dune seas.
            let (wxp, wzp) = warp_xz(x, z, 0.0012, 110.0, seed ^ 401);
            let along = wxp * 0.86 + wzp * 0.51;
            let across = -wxp * 0.51 + wzp * 0.86;
            let (erg_n, _, _) = erosion_fbm(x * 0.00055, z * 0.00055, 2, 0.5, seed ^ 419);
            let erg = sstep(-0.35, 0.45, erg_n);
            let (bend, _, _) = noise_d(across * 0.0022, along * 0.0011, seed ^ 433);
            let primary = dune_profile(along * 0.0052 + bend * 0.55);
            let (bend2, _, _) = noise_d(along * 0.0034 + 7.1, across * 0.0034 - 2.3, seed ^ 449);
            let secondary = dune_profile(along * 0.0115 + across * 0.003 + bend2 * 0.45);
            let h = (0.04 + erg * (primary * 0.58 + secondary * 0.22) + (1.0 - erg) * primary * 0.14) * h_max;
            MacroBase { height: h, rain: 0.0, scree_hint: 0.0, wet_hint: 0.0 }
        }
    }
}

/// Evaluates fine place-dependent surface detail added on top of the macro height.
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
    let steep = sstep(0.18, 0.58, macro_slope);
    let calm_valley = (1.0 - steep) * (1.0 - sstep(0.25, 0.85, flow) * 0.7);
    match kind {
        TerrainKind::Flat => 0.0,
        TerrainKind::Hills => {
            let (n, _, _) = erosion_fbm(wx * 0.011, wz * 0.011, 3, 2.2, seed ^ 509);
            let (micro, _, _) = noise_d(wx * 0.037, wz * 0.037, seed ^ 521);
            (n * (0.045 + 0.03 * steep) + micro * 0.006 * (0.3 + 0.7 * steep)) * h_max * (0.45 + 0.55 * calm_valley)
        }
        TerrainKind::Mountains => {
            let crag = ridged_fbm(wx * 0.0115, wz * 0.0115, 3, 1.8, seed ^ 601) - 0.35;
            let (slope_n, _, _) = erosion_fbm(wx * 0.022, wz * 0.022, 2, 2.4, seed ^ 617);
            let river_calm = 1.0 - sstep(0.35, 0.85, flow) * 0.85;
            let scree_smooth = 1.0 - deposit * 0.55;
            // Steep granite rock gets craggy spurs; valley floors stay soft and alluvial.
            let amp = (0.012 + 0.088 * steep * scree_smooth) * river_calm;
            (crag * amp + slope_n * (0.009 + 0.024 * steep) * river_calm) * h_max
        }
        TerrainKind::Islands => {
            let (n, _, _) = erosion_fbm(wx * 0.013, wz * 0.013, 3, 1.8, seed ^ 701);
            let crag = ridged_fbm(wx * 0.024, wz * 0.024, 2, 1.6, seed ^ 719) - 0.3;
            (n * (0.025 + 0.04 * steep) + crag * 0.035 * steep) * h_max
        }
        TerrainKind::Canyon => {
            // Crisp rock fractures along canyon walls, gentle dusty ripples on plateau and floor.
            let (n, _, _) = erosion_fbm(wx * 0.015, wz * 0.015, 3, 2.0, seed ^ 809);
            let step = (h_max * 0.045).max(1.5);
            let micro_strata = strata_curve(n * h_max * 0.055, step, 0.0) * steep;
            (n * 0.018 * (1.0 - steep * 0.5) * h_max + micro_strata * 0.45) * (1.0 - flow * 0.5)
        }
        TerrainKind::Dunes => {
            // Fine wind ripples aligned across dune faces, absent in flat gravel corridors.
            let along = wx * 0.86 + wz * 0.51;
            let across = -wx * 0.51 + wz * 0.86;
            let (w, _, _) = noise_d(across * 0.03, along * 0.02, seed ^ 907);
            let ripple = sin(along * 0.42 + w * 2.1) * 0.0045;
            let (soft, _, _) = erosion_fbm(wx * 0.016, wz * 0.016, 2, 0.8, seed ^ 919);
            (ripple + soft * 0.012) * h_max
        }
    }
}
