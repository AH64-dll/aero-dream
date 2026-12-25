//! Timeline for cinematics and motion graphics: named tracks, easing, Bézier, springs, nesting.
use aero_math::{cos, exp, powf, sin, Quat, Vec2, Vec3, Vec4, PI};

/// Standard interpolation curves including arbitrary cubic Bézier and damped springs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Easing {
    Linear,
    Step,
    QuadIn, QuadOut, QuadInOut,
    CubicIn, CubicOut, CubicInOut,
    QuartIn, QuartOut, QuartInOut,
    QuintIn, QuintOut, QuintInOut,
    SineIn, SineOut, SineInOut,
    ExpoIn, ExpoOut, ExpoInOut,
    CircIn, CircOut, CircInOut,
    BackIn, BackOut, BackInOut,
    ElasticIn, ElasticOut, ElasticInOut,
    BounceIn, BounceOut, BounceInOut,
    CubicBezier(f32, f32, f32, f32),
    Spring { stiffness: f32, damping: f32 },
}

impl Easing {
    /// Evaluates easing factor for normalized progress `t` in `[0, 1]`.
    pub fn eval(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Linear => t,
            Self::Step => if t >= 1.0 { 1.0 } else { 0.0 },
            Self::QuadIn => t * t,
            Self::QuadOut => 1.0 - (1.0 - t) * (1.0 - t),
            Self::QuadInOut => if t < 0.5 {
                2.0 * t * t
            } else {
                let u = -2.0 * t + 2.0; 1.0 - u * u * 0.5
            },
            Self::CubicIn => t * t * t,
            Self::CubicOut => { let u = 1.0 - t; 1.0 - u * u * u }
            Self::CubicInOut => if t < 0.5 {
                4.0 * t * t * t
            } else {
                let u = -2.0 * t + 2.0; 1.0 - u * u * u * 0.5
            },
            Self::QuartIn => t * t * t * t,
            Self::QuartOut => { let u = 1.0 - t; 1.0 - u * u * u * u }
            Self::QuartInOut => if t < 0.5 {
                8.0 * t * t * t * t
            } else {
                let u = -2.0 * t + 2.0; 1.0 - u * u * u * u * 0.5
            },
            Self::QuintIn => t * t * t * t * t,
            Self::QuintOut => { let u = 1.0 - t; 1.0 - u * u * u * u * u }
            Self::QuintInOut => if t < 0.5 {
                16.0 * t * t * t * t * t
            } else {
                let u = -2.0 * t + 2.0; 1.0 - u * u * u * u * u * 0.5
            },
            Self::SineIn => 1.0 - cos(t * PI * 0.5),
            Self::SineOut => sin(t * PI * 0.5),
            Self::SineInOut => -(cos(PI * t) - 1.0) * 0.5,
            Self::ExpoIn => if t == 0.0 { 0.0 } else { powf(2.0, 10.0 * t - 10.0) },
            Self::ExpoOut => if t == 1.0 { 1.0 } else { 1.0 - powf(2.0, -10.0 * t) },
            Self::ExpoInOut => {
                if t == 0.0 || t == 1.0 { t }
                else if t < 0.5 { powf(2.0, 20.0 * t - 10.0) * 0.5 }
                else { (2.0 - powf(2.0, -20.0 * t + 10.0)) * 0.5 }
            }
            Self::CircIn => 1.0 - (1.0 - t * t).max(0.0).sqrt(),
            Self::CircOut => (1.0 - (t - 1.0) * (t - 1.0)).max(0.0).sqrt(),
            Self::CircInOut => if t < 0.5 {
                (1.0 - (1.0 - (2.0 * t) * (2.0 * t)).max(0.0).sqrt()) * 0.5
            } else {
                ((1.0 - (-2.0 * t + 2.0) * (-2.0 * t + 2.0)).max(0.0).sqrt() + 1.0) * 0.5
            },
            Self::BackIn => { let c = 1.70158; (c + 1.0) * t * t * t - c * t * t }
            Self::BackOut => { let c = 1.70158; let u = t - 1.0; 1.0 + (c + 1.0) * u * u * u + c * u * u }
            Self::BackInOut => {
                let c = 1.70158 * 1.525;
                if t < 0.5 { ((2.0 * t) * (2.0 * t) * ((c + 1.0) * 2.0 * t - c)) * 0.5 }
                else { let u = 2.0 * t - 2.0; (u * u * ((c + 1.0) * u + c) + 2.0) * 0.5 }
            }
            Self::ElasticIn => {
                if t == 0.0 || t == 1.0 { t }
                else { -powf(2.0, 10.0 * t - 10.0) * sin((t * 10.0 - 10.75) * (aero_math::TAU / 3.0)) }
            }
            Self::ElasticOut => {
                if t == 0.0 || t == 1.0 { t }
                else { powf(2.0, -10.0 * t) * sin((t * 10.0 - 0.75) * (aero_math::TAU / 3.0)) + 1.0 }
            }
            Self::ElasticInOut => {
                if t == 0.0 || t == 1.0 { t }
                else if t < 0.5 {
                    -(powf(2.0, 20.0 * t - 10.0) * sin((20.0 * t - 11.125) * (aero_math::TAU / 4.5))) * 0.5
                } else {
                    (powf(2.0, -20.0 * t + 10.0)
                        * sin((20.0 * t - 11.125) * (aero_math::TAU / 4.5))) * 0.5 + 1.0
                }
            }
            Self::BounceOut => bounce_out(t),
            Self::BounceIn => 1.0 - bounce_out(1.0 - t),
            Self::BounceInOut => if t < 0.5 {
                (1.0 - bounce_out(1.0 - 2.0 * t)) * 0.5
            } else {
                (1.0 + bounce_out(2.0 * t - 1.0)) * 0.5
            },
            Self::CubicBezier(x1, y1, x2, y2) => eval_cubic_bezier(t, x1, y1, x2, y2),
            Self::Spring { stiffness, damping } => eval_spring(t, stiffness, damping),
        }
    }
}

fn bounce_out(mut x: f32) -> f32 {
    const N: f32 = 7.5625;
    const D: f32 = 2.75;
    if x < 1.0 / D { N * x * x }
    else if x < 2.0 / D { x -= 1.5 / D; N * x * x + 0.75 }
    else if x < 2.5 / D { x -= 2.25 / D; N * x * x + 0.9375 }
    else { x -= 2.625 / D; N * x * x + 0.984375 }
}

fn eval_cubic_bezier(x: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    let x1 = x1.clamp(0.0, 1.0);
    let x2 = x2.clamp(0.0, 1.0);
    let (mut lo, mut hi, mut u) = (0.0f32, 1.0f32, x);
    for _ in 0..16 {
        let inv = 1.0 - u;
        let bx = 3.0 * inv * inv * u * x1 + 3.0 * inv * u * u * x2 + u * u * u;
        let err = bx - x;
        if err.abs() < 1e-5 { break; }
        let dx = 3.0 * inv * inv * x1 + 6.0 * inv * u * (x2 - x1) + 3.0 * u * u * (1.0 - x2);
        if err < 0.0 { lo = u; } else { hi = u; }
        if dx.abs() > 1e-5 {
            let next = u - err / dx;
            u = if next > lo && next < hi { next } else { (lo + hi) * 0.5 };
        } else {
            u = (lo + hi) * 0.5;
        }
    }
    let inv = 1.0 - u;
    3.0 * inv * inv * u * y1 + 3.0 * inv * u * u * y2 + u * u * u
}

fn eval_spring(t: f32, stiffness: f32, damping: f32) -> f32 {
    let k = stiffness.max(1.0);
    let w0 = k.sqrt();
    let zeta = damping.max(0.0) / (2.0 * w0);
    let e = exp(-zeta * w0 * t);
    if zeta < 1.0 {
        let wd = w0 * (1.0 - zeta * zeta).sqrt();
        1.0 - e * (cos(wd * t) + (zeta * w0 / wd) * sin(wd * t))
    } else if (zeta - 1.0).abs() < 1e-4 {
        1.0 - e * (1.0 + w0 * t)
    } else {
        let s = (zeta * zeta - 1.0).sqrt();
        let r1 = -w0 * (zeta - s);
        let r2 = -w0 * (zeta + s);
        1.0 - (r2 * exp(r1 * t) - r1 * exp(r2 * t)) / (r2 - r1)
    }
}

/// Property value animated by a named timeline track.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PropValue {
    Float(f32),
    Vec2(Vec2),
    Vec3(Vec3),
    Vec4(Vec4),
    Quat(Quat),
    Bool(bool),
}

impl PropValue {
    pub fn lerp(self, other: Self, t: f32) -> Self {
        match (self, other) {
            (Self::Float(a), Self::Float(b)) => Self::Float(a + (b - a) * t),
            (Self::Vec2(a), Self::Vec2(b)) => Self::Vec2(a + (b - a) * t),
            (Self::Vec3(a), Self::Vec3(b)) => Self::Vec3(a + (b - a) * t),
            (Self::Vec4(a), Self::Vec4(b)) => Self::Vec4(a + (b - a) * t),
            (Self::Quat(a), Self::Quat(b)) => Self::Quat(a.slerp(b, t.clamp(0.0, 1.0))),
            (Self::Bool(a), Self::Bool(b)) => Self::Bool(if t >= 1.0 { b } else { a }),
            _ => self,
        }
    }
}

/// Keyframe inside a `PropertyTrack`.
#[derive(Clone, Copy, Debug)]
pub struct TimelineKey {
    pub time: f32,
    pub value: PropValue,
    pub easing: Easing,
}

/// Named track animating any property directly by keyframe easing.
#[derive(Clone, Debug)]
pub struct PropertyTrack {
    pub name: String,
    pub keys: Vec<TimelineKey>,
}

impl PropertyTrack {
    pub fn sample(&self, time: f32) -> Option<PropValue> {
        if self.keys.is_empty() || !time.is_finite() || self.keys.iter().any(|k| !k.time.is_finite()) {
            return None;
        }
        if time <= self.keys[0].time || self.keys.len() == 1 { return Some(self.keys[0].value); }
        let last = self.keys.len() - 1;
        if time >= self.keys[last].time { return Some(self.keys[last].value); }
        for w in self.keys.windows(2) {
            if time >= w[0].time && time <= w[1].time {
                let span = (w[1].time - w[0].time).max(1e-6);
                let u = w[0].easing.eval((time - w[0].time) / span);
                return Some(w[0].value.lerp(w[1].value, u));
            }
        }
        Some(self.keys[last].value)
    }
}

/// Named marker fired when playback crosses `time`.
#[derive(Clone, Debug)]
pub struct TimelineMarker {
    pub time: f32,
    pub name: String,
}

/// Playback wrap mode for timelines and nested sub-timelines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopMode {
    None,
    Repeat,
    PingPong,
}

/// Nested timeline clip referencing a child `Timeline`.
#[derive(Clone, Debug)]
pub struct SubTimelineClip {
    pub start: f32,
    pub duration: f32,
    pub speed: f32,
    pub offset: f32,
    pub timeline: Timeline,
}

/// Cinematic and motion-graphics timeline supporting exact scrubbing at any frame rate.
#[derive(Clone, Debug)]
pub struct Timeline {
    pub name: String,
    pub duration: f32,
    pub loop_mode: LoopMode,
    pub speed: f32,
    pub tracks: Vec<PropertyTrack>,
    pub markers: Vec<TimelineMarker>,
    pub nested: Vec<SubTimelineClip>,
}

impl Timeline {
    /// Maps an arbitrary playback timestamp into `[0, duration]` according to loop and speed.
    pub fn fold_time(&self, raw_time: f32) -> f32 {
        if !raw_time.is_finite() || !self.speed.is_finite() || !self.duration.is_finite()
            || self.duration <= 0.0
        {
            return 0.0;
        }
        let t = raw_time * self.speed;
        if !t.is_finite() { return 0.0; }
        match self.loop_mode {
            LoopMode::None => t.clamp(0.0, self.duration),
            LoopMode::Repeat => {
                let r = t % self.duration;
                if r < 0.0 { r + self.duration } else { r }
            }
            LoopMode::PingPong => {
                let span = self.duration * 2.0;
                let m = t % span;
                let r = if m < 0.0 { m + span } else { m };
                if r <= self.duration { r } else { span - r }
            }
        }
    }

    /// Evaluates every track (and active nested timeline) deterministically at `raw_time`.
    pub fn evaluate(&self, raw_time: f32, out_props: &mut Vec<(String, PropValue)>) {
        out_props.clear();
        self.eval_into(raw_time, out_props, 0);
    }

    fn eval_into(&self, raw_time: f32, out: &mut Vec<(String, PropValue)>, depth: usize) {
        if depth > 8 { return; }
        let t = self.fold_time(raw_time);
        for tr in &self.tracks {
            if let Some(v) = tr.sample(t) {
                if let Some((_, slot)) = out.iter_mut().find(|(n, _)| n == &tr.name) {
                    *slot = v;
                } else {
                    out.push((tr.name.clone(), v));
                }
            }
        }
        for sub in &self.nested {
            if t >= sub.start && t <= sub.start + sub.duration {
                let local = sub.offset + (t - sub.start) * sub.speed;
                sub.timeline.eval_into(local, out, depth + 1);
            }
        }
    }

    /// Collects markers crossed between `prev_raw` and `curr_raw` in either direction.
    pub fn collect_markers(&self, prev_raw: f32, curr_raw: f32, out: &mut Vec<String>) {
        self.collect_markers_inner(prev_raw, curr_raw, out, 0);
    }

    fn collect_markers_inner(&self, prev_raw: f32, curr_raw: f32, out: &mut Vec<String>, depth: usize) {
        if depth > 8 || !prev_raw.is_finite() || !curr_raw.is_finite()
            || !self.speed.is_finite() || !self.duration.is_finite() || self.duration <= 0.0
        {
            return;
        }
        let s0 = prev_raw * self.speed;
        let s1 = curr_raw * self.speed;
        if !s0.is_finite() || !s1.is_finite() || (s1 - s0).abs() < 1e-7 { return; }
        let d = self.duration;
        match self.loop_mode {
            LoopMode::None => {
                let a = s0.clamp(0.0, d);
                let b = s1.clamp(0.0, d);
                self.collect_span(
                    a, b, s1 > s0, s0 < d && s1 >= d, s0 > 0.0 && s1 <= 0.0, false, out, depth,
                );
            }
            LoopMode::Repeat => {
                let wrap = |x: f32| {
                    let r = x % d;
                    if r < 0.0 { r + d } else { r }
                };
                if (s1 - s0).abs() >= d {
                    self.collect_span(0.0, d, s1 > s0, s1 > s0, s1 < s0, false, out, depth);
                } else {
                    let a = wrap(s0);
                    let b = wrap(s1);
                    if s1 > s0 {
                        if b >= a {
                            self.collect_span(a, b, true, false, false, false, out, depth);
                        } else {
                            self.collect_span(a, d, true, true, false, false, out, depth);
                            self.collect_span(0.0, b, true, false, false, false, out, depth);
                        }
                    } else if b <= a {
                        self.collect_span(a, b, false, false, false, false, out, depth);
                    } else {
                        self.collect_span(a, 0.0, false, false, true, false, out, depth);
                        self.collect_span(d, b, false, false, false, false, out, depth);
                    }
                }
            }
            LoopMode::PingPong => {
                let span = d * 2.0;
                let fwd = s1 > s0;
                let (mut cur, end) = (s0, s1);
                let mut steps = 0usize;
                let mut reflected = false;
                while (if fwd { cur < end } else { cur > end }) && steps < 64 {
                    steps += 1;
                    let half = if fwd { (cur / d).floor() + 1.0 } else { (cur / d).ceil() - 1.0 };
                    let next = if fwd { (half * d).min(end) } else { (half * d).max(end) };
                    let fold = |x: f32| {
                        let m = x % span;
                        let r = if m < 0.0 { m + span } else { m };
                        if r <= d { r } else { span - r }
                    };
                    let a = fold(cur);
                    let b = fold(next);
                    if (b - a).abs() >= 1e-7 {
                        let seg_fwd = b > a;
                        self.collect_span(
                            a, b, seg_fwd, b >= d, b <= 0.0, reflected, out, depth,
                        );
                        reflected = true;
                    }
                    cur = next;
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_span(
        &self,
        a: f32,
        b: f32,
        fwd: bool,
        hit_end: bool,
        hit_start: bool,
        skip_start_edge: bool,
        out: &mut Vec<String>,
        depth: usize,
    ) {
        if fwd {
            for m in &self.markers {
                let in_a = if skip_start_edge { m.time > a } else { m.time >= a };
                if (in_a && m.time < b) || (hit_end && (m.time - self.duration).abs() < 1e-6) {
                    out.push(m.name.clone());
                }
            }
        } else {
            for m in self.markers.iter().rev() {
                let in_a = if skip_start_edge { m.time < a } else { m.time <= a };
                if (m.time > b && in_a) || (hit_start && m.time.abs() < 1e-6) {
                    out.push(m.name.clone());
                }
            }
        }
        for sub in &self.nested {
            let s_end = sub.start + sub.duration;
            let lo = a.min(b).max(sub.start);
            let hi = a.max(b).min(s_end);
            if hi <= lo { continue; }
            let (t0, t1) = if fwd { (lo, hi) } else { (hi, lo) };
            let local0 = sub.offset + (t0 - sub.start) * sub.speed;
            let local1 = sub.offset + (t1 - sub.start) * sub.speed;
            sub.timeline.collect_markers_inner(local0, local1, out, depth + 1);
        }
    }
}
