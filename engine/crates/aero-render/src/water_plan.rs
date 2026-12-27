//! Where water is, its surface for the GPU, and where things splashed into it.
//! Physics fills it after each tick; while time stands still, `Water` components show calm water of their own.
use aero_math::Vec3;
use aero_script::Water;
use aero_world::Entity;

/// Less water than this counts as dry, matching `aero_physics::water::FILM`.
const FILM: f32 = 0.004;

/// Borrowed view of one simulated water grid, keeping `aero-render` free of a physics crate dependency.
#[derive(Clone)]
pub struct WaterGridRef<'a> {
    pub entity: Entity,
    pub corner: [f32; 2],
    pub cell: f32,
    pub size: [usize; 2],
    pub ground: &'a [f32],
    pub depth: &'a [f32],
    pub along_x: &'a [f32],
    pub along_z: &'a [f32],
    pub rise: &'a [f32],
    pub foam: &'a [f32],
    /// Of land that was under water: 1 is just now.
    pub wet: &'a [f32],
    /// Water in the air: place, speed, cubic metres and seconds of each drop.
    pub flying: Vec<[f32; 8]>,
    /// Where the ground of a cell is higher than the surface next to it by more than this, water falls.
    pub edge: f32,
    pub is_still: bool,
    pub sim_time: f32,
}

/// Water regions drawn in one frame.
pub const MOST_WATERS: usize = 8;
/// Seconds splashes stay in the list for late pictures.
const SPLASH_KEEP: f64 = 2.5;
/// Splashes kept at once.
const MOST_SPLASHES: usize = 128;

/// One splash reported by physics.
#[derive(Clone, Copy, Debug)]
pub struct WaterSplash {
    pub id: u64,
    pub at: Vec3,
    pub size: f32,
    pub speed: f32,
    pub time: f64,
}

/// One packed water surface ready to upload to the GPU.
pub(crate) struct WaterState {
    pub entity: Entity,
    pub corner: [f32; 2],
    pub cell: f32,
    pub size: [u32; 2],
    /// Reference height subtracted from `height_foam.r` so f16 keeps sub-millimetre ripples.
    pub base_y: f32,
    pub low_y: f32,
    pub surf_min: f32,
    pub surf_max: f32,
    pub has_water: bool,
    pub sim_time: f32,
    pub version: u64,
    pub from_physics: bool,
    /// True once a settled (`is_still`) grid has been packed.
    still_synced: bool,
    /// Box spec used for calm fallback when physics hasn't ticked yet.
    calm_key: (Vec3, Vec3, f32),
    /// `Rgba16f` texels: `(surface - base_y, depth, foam, rise)`.
    pub height_foam: Vec<u16>,
    /// `Rg16f` texels: `(vx, vz)`.
    pub flow: Vec<u16>,
    pub flying: Vec<[f32; 8]>,
    /// See `WaterGridRef`. 0 while no water falls.
    pub edge: f32,
}

/// A number with 16 bits. What isn't one becomes 0, and so does what is too small to matter. Without branches, so that
/// many can be done at once.
#[inline(always)]
pub(crate) fn f32_to_f16(v: f32) -> u16 {
    let size = v.abs().min(65504.0);
    let size = if (size >= 6.2e-5) & (v.abs() < f32::INFINITY) { size } else { 0.0 };
    // Moves the exponent from where 32 bits have it to where 16 have it.
    let bits = (size * f32::from_bits(0x0780_0000)).to_bits();
    (((bits + 0x1000) >> 13).min(0x7bff) | ((v.to_bits() >> 16) & 0x8000)) as u16
}

#[derive(Default)]
pub struct WaterPlan {
    pub(crate) states: Vec<WaterState>,
    pub(crate) splashes: Vec<WaterSplash>,
    next_splash: u64,
    time: f64,
}

impl WaterPlan {
    pub fn clear(&mut self) {
        self.states.clear();
        self.splashes.clear();
        self.time = 0.0;
    }

    /// Updates all simulated water surfaces and records splashes from the last physics tick.
    pub fn tick<'a>(
        &mut self,
        waters: impl Iterator<Item = WaterGridRef<'a>>,
        splashes: impl Iterator<Item = (Vec3, f32, f32)>,
        now: f64,
    ) {
        if now < self.time - 1e-6 {
            self.splashes.clear();
        }
        self.time = now;
        self.splashes.retain(|s| now - s.time < SPLASH_KEEP);
        for (at, size, speed) in splashes {
            self.next_splash = self.next_splash.wrapping_add(1).max(1);
            self.splashes.push(WaterSplash { id: self.next_splash, at, size, speed, time: now });
        }
        if self.splashes.len() > MOST_SPLASHES {
            let drop = self.splashes.len() - MOST_SPLASHES;
            self.splashes.drain(..drop);
        }
        let mut seen = Vec::new();
        for mut grid in waters {
            if seen.len() >= MOST_WATERS {
                break;
            }
            let entity = grid.entity;
            let sim_time = grid.sim_time;
            seen.push(entity);
            let size = [grid.size[0] as u32, grid.size[1] as u32];
            if let Some(state) = self.states.iter_mut().find(|s| s.entity == entity) {
                state.sim_time = sim_time;
                let same_grid = state.from_physics && state.size == size && state.corner == grid.corner && state.cell == grid.cell;
                if same_grid && grid.is_still && state.still_synced {
                    continue;
                }
                state.from_physics = true;
                state.flying = std::mem::take(&mut grid.flying);
                pack_grid(state, &grid);
                state.still_synced = grid.is_still;
            } else {
                let mut state = WaterState {
                    entity,
                    corner: grid.corner,
                    cell: grid.cell,
                    size,
                    base_y: 0.0,
                    low_y: 0.0,
                    surf_min: 0.0,
                    surf_max: 0.0,
                    has_water: false,
                    sim_time,
                    version: 0,
                    from_physics: true,
                    still_synced: false,
                    calm_key: (Vec3::ZERO, Vec3::ZERO, 0.0),
                    height_foam: Vec::new(),
                    flow: Vec::new(),
                    flying: Vec::new(),
                    edge: 0.0,
                };
                state.flying = std::mem::take(&mut grid.flying);
                pack_grid(&mut state, &grid);
                state.still_synced = grid.is_still;
                self.states.push(state);
            }
        }
        self.states.retain(|s| seen.contains(&s.entity));
    }

    pub(crate) fn has_recent_splashes(&self, now: f64) -> bool {
        self.splashes.iter().any(|s| now - s.time < SPLASH_KEEP && s.time <= now + 0.05)
    }

    pub(crate) fn splashes_after(&self, last_id: u64) -> Vec<WaterSplash> {
        self.splashes.iter().copied().filter(|s| s.id > last_id).collect()
    }

    /// Ensures paused or unstepped `Water` components still have a calm surface to draw.
    pub(crate) fn sync(&mut self, waters: &[(Entity, Water, Vec3)], now: f64) {
        if now < self.time - 1e-6 {
            self.splashes.clear();
        }
        self.time = now;
        self.splashes.retain(|s| now - s.time < SPLASH_KEEP);
        self.states.retain(|s| waters.iter().any(|w| w.0 == s.entity));
        for (entity, water, place) in waters {
            let half = water.half.max(Vec3::splat(0.01));
            let key = (*place, half, water.full);
            if let Some(state) = self.states.iter_mut().find(|s| s.entity == *entity) {
                if !state.from_physics {
                    state.sim_time = now as f32;
                    if state.calm_key != key {
                        fill_calm(state, *place, half, water.full);
                    }
                }
            } else if self.states.len() < MOST_WATERS {
                let mut state = WaterState {
                    entity: *entity,
                    corner: [0.0; 2],
                    cell: 1.0,
                    size: [4, 4],
                    base_y: 0.0,
                    low_y: 0.0,
                    surf_min: 0.0,
                    surf_max: 0.0,
                    has_water: true,
                    sim_time: now as f32,
                    version: 0,
                    from_physics: false,
                    still_synced: true,
                    calm_key: (Vec3::ZERO, Vec3::ZERO, -1.0),
                    height_foam: Vec::new(),
                    flow: Vec::new(),
                    flying: Vec::new(),
                    edge: 0.0,
                };
                fill_calm(&mut state, *place, half, water.full);
                self.states.push(state);
            }
        }
    }
}

fn fill_calm(state: &mut WaterState, place: Vec3, half: Vec3, full: f32) {
    let bottom = place.y - half.y;
    let depth = if full > 0.0 { full.min(half.y * 2.0) } else { half.y * 2.0 };
    let level = bottom + depth;
    let size = [4u32, 4u32];
    let cell = (half.x * 2.0 / size[0] as f32).max(half.z * 2.0 / size[1] as f32);
    // Cover the requested box with square cells centred at `place`.
    let w = ((half.x * 2.0 / cell).ceil() as u32).clamp(4, 64);
    let h = ((half.z * 2.0 / cell).ceil() as u32).clamp(4, 64);
    let cell = (half.x * 2.0 / w as f32).max(half.z * 2.0 / h as f32);
    state.corner = [place.x - w as f32 * cell * 0.5, place.z - h as f32 * cell * 0.5];
    state.cell = cell;
    state.size = [w, h];
    state.base_y = level;
    state.low_y = bottom;
    state.surf_min = level;
    state.surf_max = level;
    state.has_water = depth > FILM;
    state.calm_key = (place, half, full);
    let n = (w * h) as usize;
    state.height_foam.resize(n * 4, 0);
    state.flow.resize(n * 2, 0);
    let d16 = f32_to_f16(depth);
    for i in 0..n {
        let p = i * 4;
        state.height_foam[p] = 0;
        state.height_foam[p + 1] = d16;
        state.height_foam[p + 2] = 0;
        state.height_foam[p + 3] = 0;
        state.flow[i * 2] = 0;
        state.flow[i * 2 + 1] = 0;
    }
    state.version = state.version.wrapping_add(1).max(1);
}

fn pack_grid(state: &mut WaterState, grid: &WaterGridRef<'_>) {
    let [w, h] = grid.size;
    let n = w * h;
    state.corner = grid.corner;
    state.cell = grid.cell;
    state.size = [w as u32, h as u32];
    let mut has_edge = false;
    let (mut wet_count, mut sum_surf) = (0usize, 0.0f64);
    let (mut surf_min, mut surf_max, mut low_y) = (f32::MAX, f32::MIN, f32::MAX);
    for z in 0..h {
        let row = z * w..(z + 1) * w;
        let (mut wet, mut sum, mut least, mut most, mut low) = (0u32, 0.0f32, f32::MAX, f32::MIN, f32::MAX);
        for (g, d) in grid.ground[row.clone()].iter().zip(&grid.depth[row.clone()]) {
            let (is_wet, s) = (*d > FILM, g + d);
            low = low.min(*g);
            wet += is_wet as u32;
            sum += if is_wet { s } else { 0.0 };
            least = least.min(if is_wet { s } else { f32::MAX });
            most = most.max(if is_wet { s } else { f32::MIN });
        }
        (wet_count, sum_surf) = (wet_count + wet as usize, sum_surf + sum as f64);
        (surf_min, surf_max, low_y) = (surf_min.min(least), surf_max.max(most), low_y.min(low));
        // Whether water falls between neighbours.
        let falls = |a: std::ops::Range<usize>, b: std::ops::Range<usize>| {
            let lands = grid.ground[a.clone()].iter().zip(&grid.ground[b.clone()]);
            lands.zip(grid.depth[a].iter().zip(&grid.depth[b])).fold(false, |has, ((la, lb), (da, db))| {
                has | ((*da > FILM) & (*db > FILM) & ((la - lb - db > grid.edge) | (lb - la - da > grid.edge)))
            })
        };
        has_edge = has_edge || falls(row.start..row.end - 1, row.start + 1..row.end) || (z > 0 && falls(row.start - w..row.start, row.clone()));
    }
    state.edge = if has_edge { grid.edge } else { 0.0 };
    if wet_count == 0 {
        state.has_water = false;
        state.base_y = if low_y.is_finite() { low_y } else { 0.0 };
        state.low_y = state.base_y;
        state.surf_min = state.base_y;
        state.surf_max = state.base_y;
        state.height_foam.resize(n * 4, 0);
        state.height_foam.fill(0);
        state.flow.resize(n * 2, 0);
        state.flow.fill(0);
        state.version = state.version.wrapping_add(1).max(1);
        return;
    }
    let base_y = (sum_surf / wet_count as f64) as f32;
    state.has_water = true;
    state.base_y = base_y;
    state.low_y = low_y;
    state.surf_min = surf_min;
    state.surf_max = surf_max;
    state.height_foam.resize(n * 4, 0);
    state.flow.resize(n * 2, 0);

    let cell_vel = |x: usize, z: usize, i: usize| -> (f32, f32) {
        let vx = 0.5 * (grid.along_x[i] + if x + 1 < w { grid.along_x[i + 1] } else { 0.0 });
        let vz = 0.5 * (grid.along_z[i] + if z + 1 < h { grid.along_z[i + w] } else { 0.0 });
        (vx, vz)
    };

    let nothing = vec![0.0f32; w];
    let mut is_wet_before = false;
    for z in 0..h {
        let row = z * w;
        let m = w - 1;
        let (deep, land, foam, rise) = (&grid.depth[row..][..w], &grid.ground[row..][..w], &grid.foam[row..][..w], &grid.rise[row..][..w]);
        for (x, to) in state.height_foam[row * 4..][..w * 4].chunks_exact_mut(4).enumerate() {
            to[0] = f32_to_f16(land[x] + deep[x] - base_y);
            to[1] = f32_to_f16(deep[x]);
            to[2] = f32_to_f16(foam[x]);
            to[3] = f32_to_f16(rise[x]);
        }
        let (xa, xb, za) = (&grid.along_x[row..][..m], &grid.along_x[row + 1..][..m], &grid.along_z[row..][..m]);
        // Beyond the last row nothing flows.
        let zb = if z + 1 < h { &grid.along_z[row + w..][..m] } else { &nothing[..m] };
        for (x, to) in state.flow[row * 2..][..m * 2].chunks_exact_mut(2).enumerate() {
            to[0] = f32_to_f16(0.5 * (xa[x] + xb[x]));
            to[1] = f32_to_f16(0.5 * (za[x] + zb[x]));
        }
        let (vx, vz) = cell_vel(m, z, row + m);
        (state.flow[(row + m) * 2], state.flow[(row + m) * 2 + 1]) = (f32_to_f16(vx), f32_to_f16(vz));
        // Then what is dry.
        let count = |z: usize| grid.depth[z * w..(z + 1) * w].iter().fold(0u32, |n, d| n + (*d > FILM) as u32);
        let wet = count(z);
        let is_wet_near = wet > 0 || is_wet_before || (z + 1 < h && count(z + 1) > 0);
        is_wet_before = wet > 0;
        if wet as usize == w {
            continue;
        }
        for x in 0..w {
            let i = row + x;
            let p = i * 4;
            let f = i * 2;
            if grid.depth[i] > FILM {
                continue;
            }
            if !is_wet_near {
                state.height_foam[p..p + 4].copy_from_slice(&[f32_to_f16(grid.ground[i] - base_y), 0, f32_to_f16(-grid.wet[i]), 0]);
                state.flow[f..f + 2].fill(0);
            } else {
                // Extrapolate surface height from wet neighbours so water stays flat against walls and shorelines.
                let (mut s_sum, mut vx_sum, mut vz_sum, mut count) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
                let z0 = z.saturating_sub(1);
                let z1 = (z + 1).min(h - 1);
                let x0 = x.saturating_sub(1);
                let x1 = (x + 1).min(w - 1);
                for nz in z0..=z1 {
                    let nrow = nz * w;
                    for nx in x0..=x1 {
                        let ni = nrow + nx;
                        if grid.depth[ni] > FILM {
                            let weight = if nx == x || nz == z { 2.0 } else { 1.0 };
                            s_sum += (grid.ground[ni] + grid.depth[ni]) * weight;
                            let (nvx, nvz) = cell_vel(nx, nz, ni);
                            vx_sum += nvx * weight;
                            vz_sum += nvz * weight;
                            count += weight;
                        }
                    }
                }
                let s = if count > 0.0 { s_sum / count } else { grid.ground[i] };
                let (vx, vz) = if count > 0.0 { (vx_sum / count, vz_sum / count) } else { (0.0, 0.0) };
                state.height_foam[p] = f32_to_f16(s - base_y);
                state.height_foam[p + 1] = 0;
                // Below 0 it is wet land and no foam.
                state.height_foam[p + 2] = f32_to_f16(-grid.wet[i]);
                state.height_foam[p + 3] = 0;
                state.flow[f] = f32_to_f16(vx);
                state.flow[f + 1] = f32_to_f16(vz);
            }
        }
    }
    state.version = state.version.wrapping_add(1).max(1);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f16_to_f32(h: u16) -> f32 {
        let sign = ((h & 0x8000) as u32) << 16;
        let exp = ((h >> 10) & 0x1f) as i32;
        let mant = (h & 0x03ff) as u32;
        let bits = if exp == 0 {
            if mant == 0 {
                sign
            } else {
                let mut e = -14;
                let mut m = mant;
                while (m & 0x0400) == 0 {
                    m <<= 1;
                    e -= 1;
                }
                m &= 0x03ff;
                sign | (((e + 127) as u32) << 23) | (m << 13)
            }
        } else if exp == 31 {
            sign | 0x7f80_0000 | (mant << 13)
        } else {
            sign | (((exp - 15 + 127) as u32) << 23) | (mant << 13)
        };
        f32::from_bits(bits)
    }

    #[test]
    fn half_floats_keep_small_ripples_and_never_nan() {
        for v in [0.0f32, -0.0, 0.001, -0.001, 0.125, -0.5, 1.0, 1.9999999, -12.34, 65504.0] {
            let back = f16_to_f32(f32_to_f16(v));
            assert!((back - v).abs() <= v.abs() * 0.002 + 1e-4, "{v} -> {back}");
        }
        assert_eq!(f16_to_f32(f32_to_f16(f32::NAN)), 0.0);
        assert_eq!(f16_to_f32(f32_to_f16(f32::INFINITY)), 0.0);
        assert_eq!(f16_to_f32(f32_to_f16(1e9)), 65504.0);
        assert_eq!(f16_to_f32(f32_to_f16(-1e9)), -65504.0);
    }

    #[test]
    fn dry_wall_neighbours_keep_water_surface_level() {
        let (w, h) = (8usize, 8usize);
        let n = w * h;
        let mut ground = vec![0.0f32; n];
        let mut depth = vec![0.0f32; n];
        let zeros = vec![0.0f32; n];
        let wall_x = w / 2;
        for z in 0..h {
            ground[wall_x + z * w] = 5.0;
            for x in 0..wall_x {
                depth[x + z * w] = 2.0;
            }
        }
        let mut plan = WaterPlan::default();
        let e = Entity { index: 1, generation: 1 };
        let grid = WaterGridRef {
            entity: e,
            corner: [0.0, 0.0],
            cell: 0.5,
            size: [w, h],
            ground: &ground,
            depth: &depth,
            along_x: &zeros,
            along_z: &zeros,
            rise: &zeros,
            foam: &zeros,
            wet: &zeros,
            flying: Vec::new(),
            edge: 0.25,
            is_still: true,
            sim_time: 0.0,
        };
        plan.tick(std::iter::once(grid), std::iter::empty(), 0.0);
        let state = &plan.states[0];
        let wall_cell = wall_x + (h / 2) * w;
        let wall_surf = state.base_y + f16_to_f32(state.height_foam[wall_cell * 4]);
        let wall_depth = f16_to_f32(state.height_foam[wall_cell * 4 + 1]);
        assert!((wall_surf - 2.0).abs() < 0.01 && wall_depth == 0.0, "{wall_surf} {wall_depth}");
    }
}
