//! Particle emitter, curve, shape, attractor, ribbon, beam, flipbook, and sub-emitter data types.
use aero_math::{Vec2, Vec3, Vec4};

/// Inclusive scalar random range sampled at particle birth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RangeF32 {
    pub min: f32,
    pub max: f32,
}

impl RangeF32 {
    pub const fn fixed(v: f32) -> Self {
        Self { min: v, max: v }
    }
    pub const fn new(min: f32, max: f32) -> Self {
        Self { min, max }
    }
    pub fn sample(self, u: f32) -> f32 {
        self.min + (self.max - self.min) * u.clamp(0.0, 1.0)
    }
}

/// Piecewise-linear scalar curve evaluated over normalized particle life `t` in `0..=1`.
#[derive(Clone, Debug, PartialEq)]
pub struct CurveF32 {
    pub keys: Vec<(f32, f32)>,
}

impl CurveF32 {
    pub fn constant(v: f32) -> Self {
        Self { keys: vec![(0.0, v), (1.0, v)] }
    }
    pub fn linear(a: f32, b: f32) -> Self {
        Self { keys: vec![(0.0, a), (1.0, b)] }
    }
    pub fn sample(&self, t: f32) -> f32 {
        if self.keys.is_empty() {
            return 1.0;
        }
        let t = t.clamp(0.0, 1.0);
        if t <= self.keys[0].0 {
            return self.keys[0].1;
        }
        for w in self.keys.windows(2) {
            if t <= w[1].0 {
                let span = (w[1].0 - w[0].0).max(1e-6);
                let f = (t - w[0].0) / span;
                return w[0].1 + (w[1].1 - w[0].1) * f;
            }
        }
        self.keys.last().unwrap().1
    }
}

/// Linear RGBA color curve evaluated over normalized particle life `t` in `0..=1`.
#[derive(Clone, Debug, PartialEq)]
pub struct CurveColor {
    pub keys: Vec<(f32, Vec4)>,
}

impl CurveColor {
    pub fn constant(c: Vec4) -> Self {
        Self { keys: vec![(0.0, c), (1.0, c)] }
    }
    pub fn linear(a: Vec4, b: Vec4) -> Self {
        Self { keys: vec![(0.0, a), (1.0, b)] }
    }
    pub fn sample(&self, t: f32) -> Vec4 {
        if self.keys.is_empty() {
            return Vec4::ONE;
        }
        let t = t.clamp(0.0, 1.0);
        if t <= self.keys[0].0 {
            return self.keys[0].1;
        }
        for w in self.keys.windows(2) {
            if t <= w[1].0 {
                let span = (w[1].0 - w[0].0).max(1e-6);
                let f = (t - w[0].0) / span;
                return w[0].1 + (w[1].1 - w[0].1) * f;
            }
        }
        self.keys.last().unwrap().1
    }
}

/// Spawn volume shape for an emitter.
#[derive(Clone, Debug, PartialEq)]
pub enum EmitShape {
    Point,
    Cone { angle_rad: f32, radius: f32 },
    Box(Vec3),
    Sphere { radius: f32, shell: bool },
    Line { start: Vec3, end: Vec3 },
    MeshSurface { vertices: Vec<Vec3>, indices: Vec<u32> },
}

/// One scheduled emission burst.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Burst {
    pub time: f32,
    pub count: u32,
    pub cycles: u32,
    pub interval: f32,
}

/// Radial force attractor pulling (positive) or repelling (negative) particles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Attractor {
    pub pos: Vec3,
    pub strength: f32,
    pub radius: f32,
}

/// Trigger condition for spawning a sub-emitter burst.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubTrigger {
    OnBirth,
    OnCollision,
    OnDeath,
}

/// Links a parent emitter event to a child emitter index and burst count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubEmitter {
    pub trigger: SubTrigger,
    pub emitter_index: usize,
    pub count: u32,
}

/// Sprite-sheet flipbook animation parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flipbook {
    pub cols: u32,
    pub rows: u32,
    pub fps: f32,
    pub loop_anim: bool,
}

impl Flipbook {
    /// Compute UV `(u_min, v_min, u_max, v_max)` for an elapsed particle age.
    pub fn uv_rect(&self, age: f32) -> Vec4 {
        let cols = self.cols.max(1);
        let rows = self.rows.max(1);
        let total = cols * rows;
        let raw = (age.max(0.0) * self.fps).floor() as u32;
        let frame = if self.loop_anim { raw % total } else { raw.min(total - 1) };
        let cx = frame % cols;
        let cy = frame / cols;
        let dw = 1.0 / cols as f32;
        let dh = 1.0 / rows as f32;
        Vec4::new(cx as f32 * dw, cy as f32 * dh, (cx + 1) as f32 * dw, (cy + 1) as f32 * dh)
    }
}

/// Ribbon/trail geometry configuration following moving particles.
#[derive(Clone, Debug, PartialEq)]
pub struct RibbonDesc {
    pub max_points: usize,
    pub min_distance: f32,
    pub width: CurveF32,
    pub color: CurveColor,
}

/// Instantaneous beam segment description (lightning, laser, tracer).
#[derive(Clone, Debug, PartialEq)]
pub struct BeamDesc {
    pub start: Vec3,
    pub end: Vec3,
    pub segments: u32,
    pub width: f32,
    pub jitter: f32,
    pub color: Vec4,
}

/// Collision hit returned by the caller's physics/world callback.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HitInfo {
    pub pos: Vec3,
    pub normal: Vec3,
}

/// Dynamic point light emitted by bright particles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleLight {
    pub pos: Vec3,
    pub color: Vec3,
    pub radius: f32,
    pub intensity: f32,
}

/// Unified emitter definition powering both the CPU simulator and GPU compute packing.
#[derive(Clone, Debug, PartialEq)]
pub struct EmitterDesc {
    pub name: String,
    pub max_particles: usize,
    pub rate: f32,
    pub bursts: Vec<Burst>,
    pub duration: f32,
    pub looping: bool,
    pub shape: EmitShape,
    pub life: RangeF32,
    pub speed: RangeF32,
    pub size: RangeF32,
    pub rotation: RangeF32,
    pub spin: RangeF32,
    pub gravity: Vec3,
    pub wind: Vec3,
    pub drag: f32,
    pub turbulence_strength: f32,
    pub turbulence_scale: f32,
    pub bounce: f32,
    pub friction: f32,
    pub size_over_life: CurveF32,
    pub color_over_life: CurveColor,
    pub attractors: Vec<Attractor>,
    pub sub_emitters: Vec<SubEmitter>,
    pub flipbook: Option<Flipbook>,
    pub light_chance: f32,
    pub light_radius: f32,
    pub light_intensity: f32,
    pub sort_by_depth: bool,
    pub origin: Vec3,
    pub direction: Vec3,
}

impl Default for EmitterDesc {
    fn default() -> Self {
        Self {
            name: "fx".into(),
            max_particles: 1024,
            rate: 32.0,
            bursts: Vec::new(),
            duration: 1.0,
            looping: true,
            shape: EmitShape::Point,
            life: RangeF32::new(0.5, 1.5),
            speed: RangeF32::new(1.0, 3.0),
            size: RangeF32::new(0.1, 0.25),
            rotation: RangeF32::new(0.0, aero_math::TAU),
            spin: RangeF32::new(-1.0, 1.0),
            gravity: Vec3::new(0.0, -9.81, 0.0),
            wind: Vec3::ZERO,
            drag: 0.1,
            turbulence_strength: 0.0,
            turbulence_scale: 1.0,
            bounce: 0.35,
            friction: 0.2,
            size_over_life: CurveF32::linear(1.0, 0.0),
            color_over_life: CurveColor::linear(Vec4::ONE, Vec4::new(1.0, 1.0, 1.0, 0.0)),
            attractors: Vec::new(),
            sub_emitters: Vec::new(),
            flipbook: None,
            light_chance: 0.0,
            light_radius: 4.0,
            light_intensity: 2.0,
            sort_by_depth: false,
            origin: Vec3::ZERO,
            direction: Vec3::new(0.0, 1.0, 0.0),
        }
    }
}

/// Build jittered beam polyline vertices between `desc.start` and `desc.end`.
pub fn generate_beam_points(desc: &BeamDesc, seed: u64) -> Vec<Vec3> {
    let segs = desc.segments.max(1) as usize;
    let mut rng = aero_math::Rng::new(seed);
    let mut pts = Vec::with_capacity(segs + 1);
    for i in 0..=segs {
        let t = i as f32 / segs as f32;
        let mut p = desc.start + (desc.end - desc.start) * t;
        if i > 0 && i < segs && desc.jitter > 0.0 {
            p += rng.direction() * (rng.f32() * desc.jitter);
        }
        pts.push(p);
    }
    pts
}

/// Helper clamping UV vector validity for flipbooks and trails.
pub fn flipbook_frame_count(fb: &Flipbook) -> u32 {
    fb.cols.max(1) * fb.rows.max(1)
}

pub fn beam_quad_uv(seg_idx: usize, seg_count: usize) -> Vec2 {
    let u = seg_idx as f32 / seg_count.max(1) as f32;
    Vec2::new(u, 0.0)
}
