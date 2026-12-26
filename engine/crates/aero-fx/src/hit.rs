//! Material-aware impact burst planner (`Effects::hit` / `GpuPoolFx::hit`).
//! Uses the same `MAT_*` IDs as `aero-physics` and packs up to 64 hits/tick into one GPU batch.
use aero_math::Vec3;

pub const MAT_STONE: u8 = 0;
pub const MAT_WOOD: u8 = 1;
pub const MAT_METAL: u8 = 2;
pub const MAT_GLASS: u8 = 3;
pub const MAT_FLESH: u8 = 4;
pub const MAT_DIRT: u8 = 5;
pub const MAT_BRICK: u8 = 6;
pub const MAT_WATER: u8 = 7;

/// Hard cap on hits spawned in one tick so bursts stay cheap even during collapses.
pub const MAX_HITS_PER_TICK: usize = 64;

/// High bit marking a `SpawnJob::emitter` entry as a hit-batch job (reads `HitJob` table).
pub const SPAWN_FLAG_HIT: u32 = 1 << 24;

/// One physical impact event reported by gameplay or physics.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HitEvent {
    pub at: Vec3,
    pub normal: Vec3,
    pub impulse: f32,
    pub mat_a: u8,
    pub mat_b: u8,
}

/// Visual burst family selected from the two colliding surface materials.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum HitKind {
    MetalSparks = 0,
    StoneChips = 1,
    BrickChips = 2,
    WoodSplinters = 3,
    GlassGlitter = 4,
    WaterDrops = 5,
    EarthPuff = 6,
}

impl HitKind {
    pub fn as_u32(self) -> u32 {
        self as u32
    }
}

/// Scalar-layout GPU record for one impact burst (48 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct HitJob {
    /// `xyz` = impact world position, `w` = strength scale (`0.3..=2.5`).
    pub pos_strength: [f32; 4],
    /// `xyz` = outward surface normal, `w` = bitcast(HitKind).
    pub normal_kind: [f32; 4],
    /// `x` = primary count, `y` = secondary dust count, `z` = seed, `w` = reserved.
    pub counts_seed: [u32; 4],
}

fn mat_priority(m: u8) -> u8 {
    match m {
        MAT_WATER => 7,
        MAT_GLASS => 6,
        MAT_METAL => 5,
        MAT_BRICK => 4,
        MAT_WOOD => 3,
        MAT_STONE => 2,
        MAT_DIRT => 1,
        _ => 0,
    }
}

fn kind_for_mat(m: u8) -> HitKind {
    match m {
        MAT_METAL => HitKind::MetalSparks,
        MAT_BRICK => HitKind::BrickChips,
        MAT_WOOD => HitKind::WoodSplinters,
        MAT_GLASS => HitKind::GlassGlitter,
        MAT_WATER => HitKind::WaterDrops,
        MAT_DIRT | MAT_FLESH => HitKind::EarthPuff,
        _ => HitKind::StoneChips,
    }
}

/// Selects the hit visual style and tiny particle counts (`(kind, primary, secondary_dust)`).
/// Total particles per hit never exceed 6 (or 3 on slow GPUs / `--spare`).
pub fn classify_hit(mat_a: u8, mat_b: u8, impulse: f32, spare: bool) -> (HitKind, u32, u32) {
    // A soft body breaks nothing off.
    let is_soft = (mat_a == MAT_FLESH || mat_b == MAT_FLESH) && mat_a != MAT_WATER && mat_b != MAT_WATER;
    let pick = if is_soft { MAT_FLESH } else if mat_priority(mat_a) >= mat_priority(mat_b) { mat_a } else { mat_b };
    let kind = kind_for_mat(pick);
    let strong = impulse >= 8.0;
    let light = impulse < 1.8;
    let (mut prim, mut dust) = match kind {
        HitKind::MetalSparks => {
            if light { (2, 0) } else if strong { (6, 0) } else { (4, 0) }
        }
        HitKind::StoneChips | HitKind::BrickChips => {
            if light { (1, 1) } else if strong { (4, 2) } else { (3, 1) }
        }
        HitKind::WoodSplinters => {
            if light { (2, 0) } else if strong { (5, 1) } else { (3, 1) }
        }
        HitKind::GlassGlitter => {
            if light { (3, 0) } else if strong { (6, 0) } else { (4, 0) }
        }
        HitKind::WaterDrops => {
            if light { (2, 0) } else if strong { (6, 0) } else { (4, 0) }
        }
        HitKind::EarthPuff => {
            if light { (0, 2) } else if strong { (1, 3) } else { (0, 2) }
        }
    };
    if spare {
        prim = prim.min(2);
        dust = dust.min(1);
        if prim + dust == 0 {
            dust = 1;
        }
    }
    (kind, prim, dust)
}

/// Per-tick queue holding up to `MAX_HITS_PER_TICK` strongest impacts with zero steady-state alloc.
#[derive(Default)]
pub struct HitQueue {
    events: Vec<HitEvent>,
    jobs: Vec<HitJob>,
}

impl HitQueue {
    pub fn new() -> Self {
        Self {
            events: Vec::with_capacity(MAX_HITS_PER_TICK),
            jobs: Vec::with_capacity(MAX_HITS_PER_TICK),
        }
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub fn clear(&mut self) {
        self.events.clear();
        self.jobs.clear();
    }

    /// Queues one hit; drops non-finite/tiny hits and replaces the weakest when full at 64.
    pub fn push(&mut self, ev: HitEvent) {
        if !ev.at.is_finite() || !ev.impulse.is_finite() || ev.impulse <= 0.1 {
            return;
        }
        let n = if ev.normal.is_finite() && ev.normal.length_squared() > 1e-6 {
            ev.normal.normalize()
        } else {
            Vec3::Y
        };
        let clean = HitEvent { normal: n, ..ev };
        if self.events.len() < MAX_HITS_PER_TICK {
            self.events.push(clean);
            return;
        }
        let mut weakest_i = 0usize;
        let mut weakest_v = self.events[0].impulse;
        for (i, e) in self.events.iter().enumerate().skip(1) {
            if e.impulse < weakest_v {
                weakest_v = e.impulse;
                weakest_i = i;
            }
        }
        if clean.impulse > weakest_v {
            self.events[weakest_i] = clean;
        }
    }

    /// Drains queued events into packed GPU `HitJob` entries and returns `(jobs, total_particles)`.
    pub fn drain_jobs(&mut self, frame_seed: u32, spare: bool) -> (&[HitJob], u32) {
        self.jobs.clear();
        let mut total = 0u32;
        for (idx, ev) in self.events.iter().enumerate() {
            let (kind, prim, dust) = classify_hit(ev.mat_a, ev.mat_b, ev.impulse, spare);
            let count = prim + dust;
            if count == 0 {
                continue;
            }
            let strength = (ev.impulse.max(0.1).sqrt() * 0.42).clamp(0.35, 2.2);
            let seed = frame_seed
                .wrapping_add((idx as u32).wrapping_mul(0x9e37_79b9))
                .wrapping_add(kind.as_u32().wrapping_mul(0x85eb_ca6b));
            self.jobs.push(HitJob {
                pos_strength: [ev.at.x, ev.at.y, ev.at.z, strength],
                normal_kind: [
                    ev.normal.x,
                    ev.normal.y,
                    ev.normal.z,
                    f32::from_bits(kind.as_u32()),
                ],
                counts_seed: [prim, dust, seed, 0],
            });
            total = total.saturating_add(count);
        }
        self.events.clear();
        (&self.jobs, total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_all_materials_and_respects_caps() {
        assert_eq!(classify_hit(MAT_METAL, MAT_STONE, 5.0, false).0, HitKind::MetalSparks);
        assert_eq!(classify_hit(MAT_STONE, MAT_STONE, 5.0, false).0, HitKind::StoneChips);
        assert_eq!(classify_hit(MAT_BRICK, MAT_STONE, 5.0, false).0, HitKind::BrickChips);
        assert_eq!(classify_hit(MAT_WOOD, MAT_STONE, 5.0, false).0, HitKind::WoodSplinters);
        assert_eq!(classify_hit(MAT_GLASS, MAT_METAL, 5.0, false).0, HitKind::GlassGlitter);
        assert_eq!(classify_hit(MAT_WATER, MAT_STONE, 5.0, false).0, HitKind::WaterDrops);
        assert_eq!(classify_hit(MAT_DIRT, MAT_DIRT, 1.0, false).0, HitKind::EarthPuff);
        for a in 0..=7u8 {
            for b in 0..=7u8 {
                let (_, p, d) = classify_hit(a, b, 50.0, false);
                assert!(p + d <= 6 && p + d >= 1, "hit ({a},{b}) exceeded 6: {p}+{d}");
                let (_, ps, ds) = classify_hit(a, b, 50.0, true);
                assert!(ps + ds <= 3 && ps + ds >= 1, "spare hit ({a},{b}) exceeded 3: {ps}+{ds}");
            }
        }
    }

    #[test]
    fn queue_caps_at_64_keeps_strongest_and_ignores_bad_inputs() {
        let mut q = HitQueue::new();
        q.push(HitEvent { at: Vec3::splat(f32::NAN), normal: Vec3::Y, impulse: 10.0, mat_a: 0, mat_b: 0 });
        q.push(HitEvent { at: Vec3::ZERO, normal: Vec3::ZERO, impulse: 0.0, mat_a: 0, mat_b: 0 });
        assert_eq!(q.len(), 0);
        for i in 0..100u32 {
            q.push(HitEvent {
                at: Vec3::new(i as f32, 0.0, 0.0),
                normal: Vec3::ZERO,
                impulse: (i + 1) as f32,
                mat_a: (i % 8) as u8,
                mat_b: MAT_STONE,
            });
        }
        assert_eq!(q.len(), MAX_HITS_PER_TICK);
        let (jobs, total) = q.drain_jobs(123, false);
        assert_eq!(jobs.len(), MAX_HITS_PER_TICK);
        assert!(total <= (MAX_HITS_PER_TICK as u32) * 6);
        assert!(jobs.iter().all(|j| j.normal_kind[1] > 0.99));
        let min_x = jobs.iter().map(|j| j.pos_strength[0]).fold(f32::INFINITY, f32::min);
        assert!(min_x >= 36.0, "expected weakest hits evicted, min_x={min_x}");
    }
}
