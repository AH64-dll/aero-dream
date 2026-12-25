//! Motion system: springs, easing curves, enter/leave transitions, layout FLIP, and text effects.
use crate::draw::Rect;
use crate::layout::NodeId;
use aero_math::{sin, Vec2};
use std::collections::BTreeMap;

/// Easing curve evaluated at normalized time `t` in `0..=1`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Easing {
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
    BackOut,
    BounceOut,
    CubicBezier(f32, f32, f32, f32),
}

impl Easing {
    pub fn sample(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Easing::Linear => t,
            Easing::EaseIn => t * t * t,
            Easing::EaseOut => {
                let u = 1.0 - t;
                1.0 - u * u * u
            }
            Easing::EaseInOut => {
                if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) * 0.5 }
            }
            Easing::BackOut => {
                let c1 = 1.701_58;
                let c3 = c1 + 1.0;
                let u = t - 1.0;
                1.0 + c3 * u * u * u + c1 * u * u
            }
            Easing::BounceOut => {
                let (n1, d1) = (7.5625, 2.75);
                if t < 1.0 / d1 {
                    n1 * t * t
                } else if t < 2.0 / d1 {
                    let u = t - 1.5 / d1;
                    n1 * u * u + 0.75
                } else if t < 2.5 / d1 {
                    let u = t - 2.25 / d1;
                    n1 * u * u + 0.9375
                } else {
                    let u = t - 2.625 / d1;
                    n1 * u * u + 0.984_375
                }
            }
            Easing::CubicBezier(x1, y1, x2, y2) => sample_bezier(t, x1, y1, x2, y2),
        }
    }
}

fn sample_bezier(t: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    let mut u = t;
    for _ in 0..6 {
        let inv = 1.0 - u;
        let x = 3.0 * inv * inv * u * x1 + 3.0 * inv * u * u * x2 + u * u * u;
        let dx = 3.0 * inv * inv * x1 + 6.0 * inv * u * (x2 - x1) + 3.0 * u * u * (1.0 - x2);
        if dx.abs() < 1e-5 {
            break;
        }
        u = (u - (x - t) / dx).clamp(0.0, 1.0);
    }
    let inv = 1.0 - u;
    3.0 * inv * inv * u * y1 + 3.0 * inv * u * u * y2 + u * u * u
}

/// Damped harmonic spring state for smooth interruption-safe UI motion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub value: f32,
    pub target: f32,
    pub velocity: f32,
    pub stiffness: f32,
    pub damping: f32,
}

impl Spring {
    pub fn new(initial: f32, stiffness: f32, damping: f32) -> Self {
        Self { value: initial, target: initial, velocity: 0.0, stiffness, damping }
    }

    pub fn step(&mut self, dt: f32) {
        let sub = 2;
        let h = dt.clamp(0.0, 0.1) / sub as f32;
        for _ in 0..sub {
            let force = (self.target - self.value) * self.stiffness - self.velocity * self.damping;
            self.velocity += force * h;
            self.value += self.velocity * h;
        }
    }

    pub fn settled(&self) -> bool {
        (self.target - self.value).abs() < 0.001 && self.velocity.abs() < 0.001
    }
}

/// Per-letter or typed-out reveal effect attached to a text widget.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextEffect {
    pub time: f32,
    pub chars_per_sec: f32,
    pub wave_amp: f32,
    pub wave_freq: f32,
    pub fade_in: f32,
}

impl TextEffect {
    /// Return `(visible_alpha, y_offset)` for glyph at index `i`.
    pub fn eval_glyph(&self, i: usize) -> (f32, f32) {
        let alpha = if self.chars_per_sec > 0.0 {
            let reveal_t = i as f32 / self.chars_per_sec;
            if self.fade_in > 0.0 {
                ((self.time - reveal_t) / self.fade_in).clamp(0.0, 1.0)
            } else if self.time >= reveal_t {
                1.0
            } else {
                0.0
            }
        } else {
            1.0
        };
        let dy = if self.wave_amp != 0.0 {
            sin(self.time * self.wave_freq + i as f32 * 0.6) * self.wave_amp
        } else {
            0.0
        };
        (alpha, dy)
    }
}

/// Animated property key targeting a node's visual or layout fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AnimProp {
    Opacity,
    OffsetX,
    OffsetY,
    Scale,
    Rotation,
    LayoutX,
    LayoutY,
    LayoutW,
    LayoutH,
}

/// One curve tween with optional stagger delay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tween {
    pub from: f32,
    pub to: f32,
    pub delay: f32,
    pub elapsed: f32,
    pub duration: f32,
    pub easing: Easing,
}

impl Tween {
    pub fn value(&self) -> f32 {
        let t = ((self.elapsed - self.delay) / self.duration.max(1e-5)).clamp(0.0, 1.0);
        self.from + (self.to - self.from) * self.easing.sample(t)
    }
    pub fn done(&self) -> bool {
        self.elapsed >= self.delay + self.duration
    }
}

/// Enter or leave transition preset applied to a node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transition {
    pub entering: bool,
    pub duration: f32,
    pub slide: Vec2,
    pub scale_from: f32,
    pub easing: Easing,
}

/// Retains active springs, tweens, layout FLIP snapshots, and enter/leave transitions.
#[derive(Clone, Debug, Default)]
pub struct MotionState {
    pub springs: BTreeMap<(NodeId, AnimProp), Spring>,
    pub tweens: BTreeMap<(NodeId, AnimProp), Tween>,
    pub prev_rects: BTreeMap<NodeId, Rect>,
}

impl MotionState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Animate a group of sibling nodes with a per-index stagger delay.
    pub fn stagger_enter(
        &mut self,
        nodes: &[NodeId],
        step_delay: f32,
        duration: f32,
        offset_y: f32,
        easing: Easing,
    ) {
        for (i, &id) in nodes.iter().enumerate() {
            let delay = i as f32 * step_delay;
            self.tweens.insert(
                (id, AnimProp::Opacity),
                Tween { from: 0.0, to: 1.0, delay, elapsed: 0.0, duration, easing },
            );
            self.tweens.insert(
                (id, AnimProp::OffsetY),
                Tween { from: offset_y, to: 0.0, delay, elapsed: 0.0, duration, easing },
            );
        }
    }

    /// Trigger a leave fade/slide transition on one node.
    pub fn start_leave(&mut self, id: NodeId, tr: Transition) {
        self.tweens.insert(
            (id, AnimProp::Opacity),
            Tween { from: 1.0, to: 0.0, delay: 0.0, elapsed: 0.0, duration: tr.duration, easing: tr.easing },
        );
        self.tweens.insert(
            (id, AnimProp::OffsetY),
            Tween { from: 0.0, to: tr.slide.y, delay: 0.0, elapsed: 0.0, duration: tr.duration, easing: tr.easing },
        );
    }

    /// Start FLIP layout springs when a node moves or resizes after layout.
    pub fn capture_layout(&mut self, id: NodeId, next: Rect, stiffness: f32, damping: f32) {
        if let Some(&prev) = self.prev_rects.get(&id) {
            if prev != next {
                let pairs = [
                    (AnimProp::LayoutX, prev.x, next.x),
                    (AnimProp::LayoutY, prev.y, next.y),
                    (AnimProp::LayoutW, prev.w, next.w),
                    (AnimProp::LayoutH, prev.h, next.h),
                ];
                for (prop, from, to) in pairs {
                    let s = self
                        .springs
                        .entry((id, prop))
                        .or_insert_with(|| Spring::new(from, stiffness, damping));
                    s.target = to;
                }
            }
        }
        self.prev_rects.insert(id, next);
    }

    /// Advance all active springs and tweens by `dt` seconds.
    pub fn step(&mut self, dt: f32) -> bool {
        let mut active = false;
        let mut done_tweens = Vec::new();
        for (&k, tw) in &mut self.tweens {
            tw.elapsed += dt;
            active = true;
            if tw.done() {
                done_tweens.push(k);
            }
        }
        for k in done_tweens {
            self.tweens.remove(&k);
        }
        for sp in self.springs.values_mut() {
            if !sp.settled() {
                sp.step(dt);
                active = true;
            }
        }
        active
    }

    pub fn value_or(&self, id: NodeId, prop: AnimProp, fallback: f32) -> f32 {
        if let Some(tw) = self.tweens.get(&(id, prop)) {
            return tw.value();
        }
        if let Some(sp) = self.springs.get(&(id, prop)) {
            return sp.value;
        }
        fallback
    }
}
