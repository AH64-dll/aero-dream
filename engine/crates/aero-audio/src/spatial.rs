//! 3D spatialization: distance curves, cones, spread, ITD/ILD head shadow, spherical HRTF, zones.
use aero_math::{acos, atan2, cos, powf, sin, Aabb, Affine, Quat, Vec3, PI, TAU};

pub const MAX_CHANNELS: usize = 8;

/// Speaker configuration rendered by the mixer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelLayout {
    Stereo,
    Quad,
    Surround51,
    Surround71,
}

impl ChannelLayout {
    pub fn channels(self) -> usize {
        match self {
            Self::Stereo => 2,
            Self::Quad => 4,
            Self::Surround51 => 6,
            Self::Surround71 => 8,
        }
    }
}

/// Distance attenuation curve shaping source gain versus listener distance in metres.
#[derive(Clone, Debug, PartialEq)]
pub enum DistanceCurve {
    Linear { min_dist: f32, max_dist: f32 },
    Inverse { min_dist: f32, rolloff: f32 },
    InverseClamped { min_dist: f32, max_dist: f32, rolloff: f32 },
    Exponential { min_dist: f32, rolloff: f32 },
    Custom(Vec<(f32, f32)>),
}

impl Default for DistanceCurve {
    fn default() -> Self {
        Self::InverseClamped { min_dist: 1.0, max_dist: 50.0, rolloff: 1.0 }
    }
}

impl DistanceCurve {
    pub fn gain(&self, distance: f32) -> f32 {
        let d = if distance.is_finite() { distance.max(0.0) } else { 0.0 };
        match self {
            Self::Linear { min_dist, max_dist } => {
                let lo = min_dist.max(0.0);
                let span = (max_dist - lo).max(1e-5);
                1.0 - ((d - lo) / span).clamp(0.0, 1.0)
            }
            Self::Inverse { min_dist, rolloff } => {
                let lo = min_dist.max(0.01);
                let dc = d.max(lo);
                lo / (lo + rolloff.max(0.0) * (dc - lo))
            }
            Self::InverseClamped { min_dist, max_dist, rolloff } => {
                let lo = min_dist.max(0.01);
                if d >= *max_dist {
                    return 0.0;
                }
                let dc = d.max(lo);
                lo / (lo + rolloff.max(0.0) * (dc - lo))
            }
            Self::Exponential { min_dist, rolloff } => {
                let lo = min_dist.max(0.01);
                powf((d.max(lo) / lo).max(1.0), -rolloff.max(0.0))
            }
            Self::Custom(pts) => {
                if pts.is_empty() {
                    return 1.0;
                }
                if d <= pts[0].0 {
                    return pts[0].1.clamp(0.0, 1.0);
                }
                for w in pts.windows(2) {
                    if d <= w[1].0 {
                        let span = (w[1].0 - w[0].0).max(1e-6);
                        let t = (d - w[0].0) / span;
                        return (w[0].1 + (w[1].1 - w[0].1) * t).clamp(0.0, 1.0);
                    }
                }
                pts[pts.len() - 1].1.clamp(0.0, 1.0)
            }
        }
    }
}

/// Directional radiation cone around a source's forward (-Z) axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoundCone {
    pub inner_angle: f32,
    pub outer_angle: f32,
    pub outer_gain: f32,
    pub outer_lpf_hz: f32,
}

impl Default for SoundCone {
    fn default() -> Self {
        Self { inner_angle: TAU, outer_angle: TAU, outer_gain: 1.0, outer_lpf_hz: 20_000.0 }
    }
}

impl SoundCone {
    /// Returns `(gain, lpf_hz)` toward `to_listener` given source `forward`.
    pub fn evaluate(&self, forward: Vec3, to_listener: Vec3) -> (f32, f32) {
        let dir = to_listener.normalize();
        if dir == Vec3::ZERO {
            return (1.0, 20_000.0);
        }
        let angle = 2.0 * acos(forward.normalize_or(-Vec3::Z).dot(dir).clamp(-1.0, 1.0));
        if angle <= self.inner_angle {
            return (1.0, 20_000.0);
        }
        if angle >= self.outer_angle {
            return (self.outer_gain.clamp(0.0, 1.0), self.outer_lpf_hz.clamp(200.0, 20_000.0));
        }
        let span = (self.outer_angle - self.inner_angle).max(1e-5);
        let t = (angle - self.inner_angle) / span;
        let g = 1.0 + (self.outer_gain.clamp(0.0, 1.0) - 1.0) * t;
        let f = 20_000.0 + (self.outer_lpf_hz.clamp(200.0, 20_000.0) - 20_000.0) * t;
        (g, f)
    }
}

/// Listener position, orientation, velocity, and global acoustic constants.
#[derive(Clone, Copy, Debug)]
pub struct Listener {
    pub transform: Affine,
    pub velocity: Vec3,
    pub speed_of_sound: f32,
    pub head_radius: f32,
    pub doppler_factor: f32,
}

impl Default for Listener {
    fn default() -> Self {
        Self {
            transform: Affine::IDENTITY,
            velocity: Vec3::ZERO,
            speed_of_sound: 343.0,
            head_radius: 0.0875,
            doppler_factor: 1.0,
        }
    }
}

/// Spatial parameters computed for one voice relative to the listener.
#[derive(Clone, Copy, Debug)]
pub struct SpatialResult {
    pub gains: [f32; MAX_CHANNELS],
    pub doppler_pitch: f32,
    pub itd_samples_left: f32,
    pub itd_samples_right: f32,
    pub shadow_lpf_left: f32,
    pub shadow_lpf_right: f32,
    pub lpf_hz: f32,
}

impl Listener {
    /// Computes per-channel gains, ITD delays, head-shadow cutoffs, and Doppler ratio.
    pub fn spatialize(
        &self,
        source_pos: Vec3,
        source_rot: Quat,
        source_vel: Vec3,
        curve: &DistanceCurve,
        cone: &SoundCone,
        spread_rad: f32,
        occlusion: f32,
        obstruction: f32,
        layout: ChannelLayout,
        sample_rate: f32,
    ) -> SpatialResult {
        let delta = source_pos - self.transform.position;
        let dist = delta.length();
        let dist_gain = curve.gain(dist);
        let forward = source_rot * -Vec3::Z;
        let (cone_gain, cone_lpf) = cone.evaluate(forward, -delta);
        let local_dir = self.transform.rotation.conjugate() * delta.normalize_or(-Vec3::Z);
        let az = atan2(local_dir.x, -local_dir.z); // 0 ahead (-Z), +PI/2 right (+X)
        let el = aero_math::asin(local_dir.y.clamp(-1.0, 1.0));

        // Woodworth spherical-head ITD model: (r/c) * (theta + sin(theta)) for ipsilateral ear lead.
        let sin_a = sin(az).abs();
        let theta = aero_math::asin((sin_a * cos(el)).clamp(0.0, 1.0));
        let itd_sec = (self.head_radius / self.speed_of_sound.max(1.0)) * (theta + sin(theta));
        let itd_samp = itd_sec * sample_rate;
        let spread_amt = (spread_rad.clamp(0.0, TAU) / TAU).clamp(0.0, 1.0);
        let (itd_l, itd_r) = if local_dir.x >= 0.0 {
            (itd_samp * (1.0 - spread_amt), 0.0)
        } else {
            (0.0, itd_samp * (1.0 - spread_amt))
        };

        // Far-ear head shadow low-pass cutoff (drops toward ~1.8 kHz when fully lateralized).
        let shadow_amt = (local_dir.x.abs() * (1.0 - spread_amt)).clamp(0.0, 1.0);
        let far_lpf = 20_000.0 - shadow_amt * 18_000.0;
        let (sh_l, sh_r) = if local_dir.x >= 0.0 {
            (far_lpf, 20_000.0)
        } else {
            (20_000.0, far_lpf)
        };

        // Occlusion (through wall) cuts harder than obstruction (around corner).
        let occ = occlusion.clamp(0.0, 1.0);
        let obs = obstruction.clamp(0.0, 1.0);
        let env_gain = (1.0 - 0.75 * occ) * (1.0 - 0.35 * obs);
        let occ_lpf = 20_000.0 * powf(0.03, occ) * powf(0.15, obs);
        let total_gain = (dist_gain * cone_gain * env_gain).clamp(0.0, 1.0);

        let mut gains = pan_gains(layout, az, spread_amt);
        for g in &mut gains {
            *g *= total_gain;
        }

        let doppler_pitch = compute_doppler(
            delta,
            self.velocity,
            source_vel,
            self.speed_of_sound,
            self.doppler_factor,
        );
        SpatialResult {
            gains,
            doppler_pitch,
            itd_samples_left: itd_l,
            itd_samples_right: itd_r,
            shadow_lpf_left: sh_l,
            shadow_lpf_right: sh_r,
            lpf_hz: cone_lpf.min(occ_lpf).clamp(120.0, 20_000.0),
        }
    }
}

/// Computes Doppler shift clamped to `[0.5, 2.0]` to avoid Mach-1 singularities.
pub fn compute_doppler(delta: Vec3, listener_vel: Vec3, source_vel: Vec3, c: f32, factor: f32) -> f32 {
    if factor <= 0.0 || !c.is_finite() || c <= 1.0 {
        return 1.0;
    }
    let dir = delta.normalize();
    if dir == Vec3::ZERO {
        return 1.0;
    }
    let v_l = listener_vel.dot(dir) * factor;
    let v_s = source_vel.dot(dir) * factor;
    let max_v = c * 0.5;
    ((c + v_l.clamp(-max_v, max_v)) / (c + v_s.clamp(-max_v, max_v))).clamp(0.5, 2.0)
}

/// Computes equal-power speaker gains for `layout`, blending toward omnidirectional by `spread`.
pub fn pan_gains(layout: ChannelLayout, azimuth: f32, spread: f32) -> [f32; MAX_CHANNELS] {
    let mut g = [0.0f32; MAX_CHANNELS];
    let s = spread.clamp(0.0, 1.0);
    match layout {
        ChannelLayout::Stereo => {
            let pan = (sin(azimuth) * 0.5 + 0.5).clamp(0.0, 1.0);
            let gl = cos(pan * PI * 0.5);
            let gr = sin(pan * PI * 0.5);
            let omni = std::f32::consts::FRAC_1_SQRT_2;
            g[0] = gl + (omni - gl) * s;
            g[1] = gr + (omni - gr) * s;
        }
        ChannelLayout::Quad => {
            // Order: FL, FR, RL, RR.
            let angles = [-0.25 * PI, 0.25 * PI, -0.75 * PI, 0.75 * PI];
            assign_ring_gains(&mut g, &angles, azimuth, s);
        }
        ChannelLayout::Surround51 => {
            // Order: FL, FR, C, LFE, RL, RR.
            let angles = [-PI / 6.0, PI / 6.0, 0.0, -0.611 * PI, 0.611 * PI];
            let slots = [0, 1, 2, 4, 5];
            let mut ring = [0.0f32; MAX_CHANNELS];
            assign_ring_gains(&mut ring, &angles, azimuth, s);
            for (k, &slot) in slots.iter().enumerate() {
                g[slot] = ring[k];
            }
            g[3] = 0.0;
        }
        ChannelLayout::Surround71 => {
            // Order: FL, FR, C, LFE, RL, RR, SL, SR.
            let angles = [-PI / 6.0, PI / 6.0, 0.0, -0.833 * PI, 0.833 * PI, -0.5 * PI, 0.5 * PI];
            let slots = [0, 1, 2, 4, 5, 6, 7];
            let mut ring = [0.0f32; MAX_CHANNELS];
            assign_ring_gains(&mut ring, &angles, azimuth, s);
            for (k, &slot) in slots.iter().enumerate() {
                g[slot] = ring[k];
            }
        }
    }
    g
}

fn assign_ring_gains(out: &mut [f32; MAX_CHANNELS], angles: &[f32], az: f32, spread: f32) {
    let n = angles.len();
    let mut sum_sq = 0.0f32;
    for (i, &ang) in angles.iter().enumerate() {
        let mut diff = az - ang;
        while diff > PI { diff -= TAU; }
        while diff < -PI { diff += TAU; }
        let w = cos(diff).max(0.0);
        out[i] = w * w;
        sum_sq += out[i] * out[i];
    }
    let norm = if sum_sq > 1e-8 { 1.0 / sum_sq.sqrt() } else { 0.0 };
    let omni = 1.0 / (n.max(1) as f32).sqrt();
    for v in out.iter_mut().take(n) {
        let p = *v * norm;
        *v = p + (omni - p) * spread;
    }
}

/// Measured-style spherical-head HRTF stereo IR pair generated analytically (Woodworth + shadow).
#[derive(Clone, Debug)]
pub struct SphericalHrtf {
    pub taps: usize,
    pub sample_rate: f32,
}

impl SphericalHrtf {
    pub fn new(taps: usize, sample_rate: f32) -> Self {
        Self { taps: taps.clamp(16, 128), sample_rate: sample_rate.max(8000.0) }
    }

    /// Generates `(left_ir, right_ir)` for `azimuth` (0 ahead, +PI/2 right) and `elevation`.
    pub fn generate(&self, azimuth: f32, elevation: f32, head_radius: f32) -> (Vec<f32>, Vec<f32>) {
        let c = 343.0f32;
        let sin_a = sin(azimuth) * cos(elevation);
        let theta = aero_math::asin(sin_a.abs().clamp(0.0, 1.0));
        let itd = (head_radius / c) * (theta + sin(theta)) * self.sample_rate;
        let (delay_l, delay_r) = if sin_a >= 0.0 { (itd, 0.0) } else { (0.0, itd) };
        let shadow_l = if sin_a >= 0.0 { 1.0 - 0.55 * sin_a.abs() } else { 1.0 };
        let shadow_r = if sin_a < 0.0 { 1.0 - 0.55 * sin_a.abs() } else { 1.0 };
        let center = (self.taps / 4) as f32;
        // Subtle pinna reflection notch modulated by elevation.
        let notch_delay = (2.0 + (1.0 - sin(elevation)) * 3.0).clamp(1.5, 6.0);
        let build_ear = |delay: f32, shadow: f32| {
            let mut ir = vec![0.0f32; self.taps];
            for (n, slot) in ir.iter_mut().enumerate() {
                let x = n as f32 - (center + delay);
                let main = if x.abs() < 1e-5 { 1.0 } else { sin(PI * x) / (PI * x) };
                let x2 = x - notch_delay;
                let pinna = if x2.abs() < 1e-5 { 1.0 } else { sin(PI * x2) / (PI * x2) };
                let win = 0.5 - 0.5 * cos(TAU * n as f32 / (self.taps - 1) as f32);
                *slot = (main * shadow - pinna * 0.12 * (1.0 - shadow)) * win;
            }
            ir
        };
        (build_ear(delay_l, shadow_l), build_ear(delay_r, shadow_r))
    }

    /// Writes a 32-tap stereo HRTF FIR pair directly into caller stack buffers (zero alloc).
    pub fn generate_32(
        &self, azimuth: f32, elevation: f32, head_radius: f32,
        out_l: &mut [f32; 32], out_r: &mut [f32; 32],
    ) {
        let c = 343.0f32;
        let sin_a = sin(azimuth) * cos(elevation);
        let theta = aero_math::asin(sin_a.abs().clamp(0.0, 1.0));
        let itd = (head_radius / c) * (theta + sin(theta)) * self.sample_rate;
        let (delay_l, delay_r) = if sin_a >= 0.0 { (itd, 0.0) } else { (0.0, itd) };
        let shadow_l = if sin_a >= 0.0 { 1.0 - 0.55 * sin_a.abs() } else { 1.0 };
        let shadow_r = if sin_a < 0.0 { 1.0 - 0.55 * sin_a.abs() } else { 1.0 };
        let center = 8.0f32;
        let notch_delay = (2.0 + (1.0 - sin(elevation)) * 3.0).clamp(1.5, 6.0);
        let fill = |ir: &mut [f32; 32], delay: f32, shadow: f32| {
            let mut sum = 0.0f32;
            for (n, slot) in ir.iter_mut().enumerate() {
                let x = n as f32 - (center + delay);
                let main = if x.abs() < 1e-5 { 1.0 } else { sin(PI * x) / (PI * x) };
                let x2 = x - notch_delay;
                let pinna = if x2.abs() < 1e-5 { 1.0 } else { sin(PI * x2) / (PI * x2) };
                let win = 0.5 - 0.5 * cos(TAU * n as f32 / 31.0);
                *slot = (main * shadow - pinna * 0.12 * (1.0 - shadow)) * win;
                sum += *slot;
            }
            if sum.abs() > 1e-4 {
                let inv = (shadow / sum).clamp(0.2, 2.0);
                for slot in ir.iter_mut() { *slot *= inv; }
            }
        };
        fill(out_l, delay_l, shadow_l);
        fill(out_r, delay_r, shadow_r);
    }
}

/// Spatial reverb send region with smooth inner-to-outer crossfade.
#[derive(Clone, Debug)]
pub struct ReverbZone {
    pub bounds: Aabb,
    pub fade_distance: f32,
    pub send_bus: usize,
    pub weight: f32,
    pub priority: i32,
}

impl ReverbZone {
    pub fn blend_at(&self, position: Vec3) -> f32 {
        let clamped = position.max(self.bounds.min).min(self.bounds.max);
        let d = (position - clamped).length();
        if d <= 0.0 {
            self.weight.clamp(0.0, 1.0)
        } else if self.fade_distance <= 1e-4 || d >= self.fade_distance {
            0.0
        } else {
            (1.0 - d / self.fade_distance) * self.weight.clamp(0.0, 1.0)
        }
    }
}

/// Blends active reverb zones by priority into `(bus_index, normalized_weight)` pairs.
pub fn blend_reverb_zones(zones: &[ReverbZone], pos: Vec3, out: &mut Vec<(usize, f32)>) {
    out.clear();
    let mut sum = 0.0f32;
    for z in zones {
        let w = z.blend_at(pos);
        if w > 1e-4 {
            out.push((z.send_bus, w));
            sum += w;
        }
    }
    if sum > 1.0 {
        let inv = 1.0 / sum;
        for (_, w) in out.iter_mut() {
            *w *= inv;
        }
    }
}
