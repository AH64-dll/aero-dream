//! AI perception: sight cones with visibility callback, hearing attenuation, and fading memory.
use aero_math::{acos, exp, Vec3};

/// Parameters defining an agent's field of view cone.
#[derive(Clone, Copy, Debug)]
pub struct SightConfig {
    pub range: f32,
    pub half_fov_h: f32,
    pub half_fov_v: f32,
}

impl Default for SightConfig {
    fn default() -> Self {
        Self { range: 20.0, half_fov_h: 0.9, half_fov_v: 0.6 }
    }
}

/// Returns true when `target` is inside range and FOV cone and `is_visible(eye, target)` holds.
pub fn can_see(
    eye: Vec3,
    forward: Vec3,
    cfg: &SightConfig,
    target: Vec3,
    is_visible: impl Fn(Vec3, Vec3) -> bool,
) -> bool {
    if !eye.is_finite() || !target.is_finite() || cfg.range <= 0.0 { return false; }
    let to_t = target - eye;
    let dist = to_t.length();
    if dist > cfg.range || dist < 1e-5 { return dist < 1e-5; }
    let fwd = forward.normalize_or(-Vec3::Z);
    let dir = to_t / dist;
    // Horizontal angle in XZ plane.
    let fh = Vec3::new(fwd.x, 0.0, fwd.z).normalize_or(-Vec3::Z);
    let dh = Vec3::new(dir.x, 0.0, dir.z).normalize_or(fh);
    if acos(fh.dot(dh).clamp(-1.0, 1.0)) > cfg.half_fov_h { return false; }
    // Vertical pitch deviation.
    let elev_f = aero_math::asin(fwd.y.clamp(-1.0, 1.0));
    let elev_t = aero_math::asin(dir.y.clamp(-1.0, 1.0));
    if (elev_t - elev_f).abs() > cfg.half_fov_v { return false; }
    is_visible(eye, target)
}

/// Sound event broadcast to hearing agents.
#[derive(Clone, Copy, Debug)]
pub struct SoundStimulus {
    pub source_id: u32,
    pub position: Vec3,
    pub radius: f32,
    pub loudness: f32,
    pub tag: u16,
}

/// Returns perceived loudness (`0.0` if inaudible) using inverse-linear falloff.
pub fn hear_intensity(listener_pos: Vec3, threshold: f32, stim: &SoundStimulus) -> f32 {
    if !listener_pos.is_finite() || !stim.position.is_finite() || stim.radius <= 1e-4 {
        return 0.0;
    }
    let dist = (stim.position - listener_pos).length();
    if dist >= stim.radius { return 0.0; }
    let atten = 1.0 - dist / stim.radius;
    let level = stim.loudness.max(0.0) * atten;
    if level >= threshold.max(0.0) { level } else { 0.0 }
}

/// Kind of perception that created or refreshed a memory slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SenseKind {
    Sight,
    Hearing,
}

/// Tracked entity entry whose confidence decays exponentially over time.
#[derive(Clone, Copy, Debug)]
pub struct MemoryEntry {
    pub id: u32,
    pub last_pos: Vec3,
    pub confidence: f32,
    pub age: f32,
    pub kind: SenseKind,
}

/// Deterministic per-agent fading memory table.
#[derive(Clone, Debug, Default)]
pub struct SenseMemory {
    pub entries: Vec<MemoryEntry>,
    pub forget_threshold: f32,
    pub decay_rate: f32,
}

impl SenseMemory {
    pub fn new(decay_rate: f32, forget_threshold: f32) -> Self {
        Self {
            entries: Vec::new(),
            forget_threshold: forget_threshold.clamp(0.001, 0.99),
            decay_rate: decay_rate.max(0.01),
        }
    }

    pub fn observe(&mut self, id: u32, pos: Vec3, confidence: f32, kind: SenseKind) {
        let conf = confidence.clamp(0.0, 1.0);
        if let Some(e) = self.entries.iter_mut().find(|e| e.id == id) {
            e.last_pos = pos;
            e.confidence = e.confidence.max(conf);
            e.age = 0.0;
            e.kind = kind;
        } else {
            self.entries.push(MemoryEntry { id, last_pos: pos, confidence: conf, age: 0.0, kind });
        }
        self.sort_deterministic();
    }

    pub fn update(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 { return; }
        let factor = exp(-self.decay_rate * dt);
        for e in &mut self.entries {
            e.confidence *= factor;
            e.age += dt;
        }
        let thresh = self.forget_threshold;
        self.entries.retain(|e| e.confidence >= thresh);
        self.sort_deterministic();
    }

    pub fn best(&self) -> Option<&MemoryEntry> {
        self.entries.first()
    }

    fn sort_deterministic(&mut self) {
        self.entries.sort_by(|a, b| {
            b.confidence.partial_cmp(&a.confidence).unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.id.cmp(&b.id))
        });
    }
}
