//! Motion matching: SoA feature database with block bounds, wide search, and stick trajectory.
use crate::clip::wrap_time;
use crate::compress::CompressedClip;
use crate::inertial::InertialBlender;
use crate::skeleton::{pad8, Pose};
use aero_math::{exp, ln, F32x8, Vec2};

pub const MAX_FEATURES: usize = 16;

/// One frame entry stored inside a `MotionDatabase`.
#[derive(Clone, Copy, Debug)]
pub struct MotionFrame {
    pub clip_index: usize,
    pub time: f32,
    pub features: [f32; MAX_FEATURES],
}

/// Block of eight frames packed in SoA order with per-feature min/max lower bounds.
#[derive(Clone, Debug)]
struct FeatureBlock8 {
    min_f: [[f32; MAX_FEATURES]; 1],
    max_f: [[f32; MAX_FEATURES]; 1],
    /// `vals[dim][lane]` for 8 frames.
    vals: [[f32; 8]; MAX_FEATURES],
    valid_mask: u8,
}

/// Searchable feature database stored in 8-frame SoA blocks for fast SIMD pruning.
#[derive(Clone, Debug)]
pub struct MotionDatabase {
    pub dims: usize,
    pub weights: [f32; MAX_FEATURES],
    frames: Vec<MotionFrame>,
    blocks: Vec<FeatureBlock8>,
}

/// Best match returned by `MotionDatabase::search`.
#[derive(Clone, Copy, Debug)]
pub struct MatchResult {
    pub frame_index: usize,
    pub clip_index: usize,
    pub time: f32,
    pub cost: f32,
}

impl MotionDatabase {
    pub fn new(dims: usize, weights: &[f32], frames: Vec<MotionFrame>) -> Self {
        let dims = dims.clamp(1, MAX_FEATURES);
        let mut w = [0.0f32; MAX_FEATURES];
        for i in 0..dims.min(weights.len()) { w[i] = weights[i].max(0.0); }
        let block_count = pad8(frames.len()) / 8;
        let mut blocks = Vec::with_capacity(block_count);
        for bi in 0..block_count {
            let mut min_f = [f32::MAX; MAX_FEATURES];
            let mut max_f = [f32::MIN; MAX_FEATURES];
            let mut vals = [[0.0f32; 8]; MAX_FEATURES];
            let mut valid_mask = 0u8;
            for lane in 0..8 {
                let idx = bi * 8 + lane;
                if idx >= frames.len() { break; }
                valid_mask |= 1u8 << lane;
                for d in 0..dims {
                    let v = frames[idx].features[d];
                    vals[d][lane] = v;
                    if v < min_f[d] { min_f[d] = v; }
                    if v > max_f[d] { max_f[d] = v; }
                }
            }
            blocks.push(FeatureBlock8 { min_f: [min_f], max_f: [max_f], vals, valid_mask });
        }
        Self { dims, weights: w, frames, blocks }
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// Finds the lowest-cost frame using per-block lower bounds and `F32x8` lane distances.
    pub fn search(&self, query: &[f32]) -> Option<MatchResult> {
        if self.frames.is_empty() { return None; }
        let dims = self.dims.min(query.len());
        if dims == 0 || !query[..dims].iter().all(|v| v.is_finite()) { return None; }
        let mut best_cost = f32::MAX;
        let mut best_idx = 0usize;
        let mut found = false;
        let mut vw = [F32x8::splat(0.0); MAX_FEATURES];
        let mut vq = [F32x8::splat(0.0); MAX_FEATURES];
        for d in 0..dims {
            vw[d] = F32x8::splat(self.weights[d]);
            vq[d] = F32x8::splat(query[d]);
        }
        for (bi, blk) in self.blocks.iter().enumerate() {
            // Skip entire 8-frame block when box lower bound already exceeds `best_cost`.
            let mut lb = 0.0f32;
            for d in 0..dims {
                let q = query[d];
                let lo = blk.min_f[0][d];
                let hi = blk.max_f[0][d];
                let diff = if q < lo { lo - q } else if q > hi { q - hi } else { 0.0 };
                lb += diff * diff * self.weights[d];
            }
            if found && lb > best_cost { continue; }
            let mut acc = F32x8::splat(0.0);
            for d in 0..dims {
                let delta = F32x8::new(blk.vals[d]) - vq[d];
                acc += delta * delta * vw[d];
            }
            let costs = acc.to_array();
            for (lane, &c) in costs.iter().enumerate() {
                if (blk.valid_mask & (1u8 << lane)) != 0 && c.is_finite() && (!found || c < best_cost) {
                    found = true;
                    best_cost = c;
                    best_idx = bi * 8 + lane;
                }
            }
        }
        if !found { return None; }
        let f = self.frames[best_idx];
        Some(MatchResult {
            frame_index: best_idx,
            clip_index: f.clip_index,
            time: f.time,
            cost: best_cost,
        })
    }
}

/// Predicts future root trajectory samples from a 2D analog stick input via a damped spring.
#[derive(Clone, Copy, Debug)]
pub struct TrajectoryPredictor {
    pub pos: Vec2,
    pub vel: Vec2,
    pub acc: Vec2,
    pub max_speed: f32,
    pub half_life: f32,
}

impl TrajectoryPredictor {
    pub fn new(max_speed: f32, half_life: f32) -> Self {
        Self {
            pos: Vec2::ZERO, vel: Vec2::ZERO, acc: Vec2::ZERO,
            max_speed: max_speed.max(0.1), half_life: half_life.max(0.02),
        }
    }

    /// Evaluates predicted future `(pos_offset, vel)` at `dt_ahead` given stick input in `[-1, 1]`.
    pub fn predict(&self, stick: Vec2, dt_ahead: f32) -> (Vec2, Vec2) {
        if !stick.is_finite() || !dt_ahead.is_finite() {
            return (Vec2::ZERO, self.vel);
        }
        let clamped = if stick.length() > 1.0 { stick.normalize() } else { stick };
        let target_v = clamped * self.max_speed;
        let y = (2.0 * ln(2.0)) / self.half_life;
        let dt = dt_ahead.max(0.0);
        let e = exp(-y * dt);
        let dv = self.vel - target_v;
        let j1 = self.acc + dv * y;
        let pred_v = e * (dv + j1 * dt) + target_v;
        // Analytical integral of the critically damped velocity offset gives exact displacement.
        let disp = target_v * dt
            + (dv + j1 / y) * ((1.0 - e) / y)
            - j1 * (dt * e / y);
        (disp, pred_v)
    }

    pub fn step(&mut self, stick: Vec2, dt: f32) {
        let (disp, v) = self.predict(stick, dt);
        self.acc = if dt > 1e-5 { (v - self.vel) / dt } else { Vec2::ZERO };
        self.vel = v;
        self.pos += disp;
    }
}

/// Stateful motion-matching controller pairing fast database search with inertial transitions.
pub struct MotionMatcher {
    pub current_clip: usize,
    pub current_time: f32,
    pub search_cooldown: f32,
    timer: f32,
    pub inertial: InertialBlender,
    prev_pose: Pose,
}

impl MotionMatcher {
    pub fn new(joint_count: usize, morph_count: usize, half_life: f32, cooldown: f32) -> Self {
        Self {
            current_clip: 0, current_time: 0.0,
            search_cooldown: cooldown.max(0.0), timer: 0.0,
            inertial: InertialBlender::new(joint_count, morph_count, half_life),
            prev_pose: Pose::new(joint_count, morph_count),
        }
    }

    /// Queries `db` when cooldown expires, triggers inertial blend on clip jump, samples pose.
    pub fn update(
        &mut self,
        db: &MotionDatabase,
        clips: &[CompressedClip],
        query: &[f32],
        dt: f32,
        out_pose: &mut Pose,
    ) -> Option<MatchResult> {
        let dt = if dt.is_finite() && dt >= 0.0 { dt } else { 0.0 };
        self.current_time += dt;
        if let Some(c) = clips.get(self.current_clip) {
            if c.duration > 0.0 {
                self.current_time = wrap_time(self.current_time, c.duration, true);
            }
        }
        self.timer += dt;
        let mut switched = None;
        if self.timer >= self.search_cooldown {
            self.timer = 0.0;
            if let Some(m) = db.search(query) {
                let time_diff = if m.clip_index == self.current_clip {
                    if let Some(c) = clips.get(self.current_clip) {
                        if c.duration > 0.0 {
                            let mt = wrap_time(m.time, c.duration, true);
                            let d = (mt - self.current_time).abs();
                            d.min(c.duration - d)
                        } else {
                            (m.time - self.current_time).abs()
                        }
                    } else {
                        (m.time - self.current_time).abs()
                    }
                } else {
                    f32::INFINITY
                };
                let jump = m.clip_index != self.current_clip || time_diff > 0.12;
                if jump {
                    self.prev_pose.reset_from(out_pose);
                    self.current_clip = m.clip_index;
                    self.current_time = m.time;
                    if let Some(c) = clips.get(self.current_clip) {
                        c.sample_into(self.current_time, true, out_pose);
                        self.inertial.transition(&self.prev_pose, out_pose);
                    }
                    switched = Some(m);
                }
            }
        }
        if let Some(c) = clips.get(self.current_clip) {
            c.sample_into(self.current_time, true, out_pose);
        }
        self.inertial.update_and_apply(dt, out_pose);
        switched
    }
}
