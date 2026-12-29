use crate::data::ViewData;
use aero_math::{Affine, Frustum, Mat4, Vec2, Vec3, Vec4};
use aero_script::Camera;

/// Where a picture is taken from.
#[derive(Clone, Copy, Debug)]
pub struct Eye {
    pub place: Affine,
    pub camera: Camera,
}

impl Eye {
    /// Above and behind the middle of the world, if nothing else says where to look from.
    pub fn default_view() -> Self {
        let from = Vec3::new(6.0, 4.5, 9.0);
        let rotation = aero_math::Quat::look(-from + Vec3::Y, Vec3::Y);
        Self { place: Affine { position: from, rotation, scale: Vec3::ONE }, camera: Camera::default() }
    }

    /// A discontinuity between displayed views. Ordinary dolly motion and panning
    /// keep their history. This also handles a seek spanning an entire scene.
    pub(crate) fn cuts_from(&self, previous: &Eye) -> bool {
        let facing = |e:&Eye| e.place.rotation * Vec3::Z;
        (self.place.position-previous.place.position).length_squared() > 144.0
            || facing(self).dot(facing(previous)) < 0.25
            || (self.camera.flat > 0.0) != (previous.camera.flat > 0.0)
    }

    fn project(&self, size: Vec2) -> Mat4 {
        let c = &self.camera;
        if c.flat > 0.0 {
            let half = c.flat * 0.5;
            // Far enough for any 2D world, and depth has 32 bits.
            Mat4::orthographic(half * size.x / size.y, half, -500.0, 500.0)
        } else {
            Mat4::perspective(c.angle, size.x / size.y, c.near)
        }
    }

    /// How many pixels a metre covers: at a distance of one metre, or anywhere if the camera is flat.
    pub fn detail(&self, size: Vec2) -> f32 {
        let c = &self.camera;
        if c.flat > 0.0 { size.y / c.flat } else { size.y * 0.5 / aero_math::tan(c.angle * 0.5) }
    }

    /// `shift` moves the picture by parts of a pixel.
    pub fn matrix(&self, size: Vec2, shift: Vec2) -> Mat4 {
        let mut shifted = Mat4::IDENTITY;
        shifted.w = Vec4::new(shift.x * 2.0 / size.x, shift.y * 2.0 / size.y, 0.0, 1.0);
        shifted * self.project(size) * Mat4::view(self.place.position, self.place.rotation)
    }
}

/// `detail` is pixels for one metre, in a flat view, or at a distance of one metre.
/// How finely things have to be made to be drawn from one place. `cull.comp` decides the same.
pub struct Sight {
    pub eye: Vec3,
    pub detail: f32,
    pub is_flat: bool,
    pub near: f32,
    pub planes: [Vec4; 5],
    /// Shadows are drawn too, with texels of this many metres.
    pub texel: Option<f32>,
}

/// `FINE` in `cull.comp`, and a little more.
const FINE: f32 = 3.3;

impl Sight {
    /// The largest mistake, in metres, that nobody sees in this sphere. Endless if nobody looks there.
    pub fn finest(&self, middle: Vec3, radius: f32) -> f32 {
        // What moves fast is a bit beside where it seems to be.
        let is_seen = self.planes.iter().all(|p| p.xyz().dot(middle) + p.w >= -1.5 * radius);
        let near = if self.is_flat { 1.0 } else { ((middle - self.eye).length() - radius).max(self.near) };
        let seen = if is_seen { near / (self.detail * FINE) } else { f32::MAX };
        self.texel.map_or(seen, |t| seen.min(t / FINE))
    }
}

pub fn view(matrix: Mat4, before: Mat4, eye: Vec3, hides: bool, detail: f32) -> ViewData {
    let planes = Frustum::new(&matrix).planes.map(|p| p.normal.extend(-p.offset));
    ViewData { matrix, before, planes, eye, hides: hides as u32, detail, is_flat: !hides as u32 }
}

/// A point between -0.5 and 0.5 for each frame. Sixteen of them cover a pixel evenly.
pub fn jitter(frame: u32) -> Vec2 {
    let halton = |base: u32| {
        let (mut i, mut part, mut sum) = (frame % 16 + 1, 1.0, 0.0);
        while i > 0 {
            part /= base as f32;
            sum += part * (i % base) as f32;
            i /= base;
        }
        sum - 0.5
    };
    Vec2::new(halton(2), halton(3))
}

pub const CASCADES: usize = 4;
/// The most texels along one square, a quarter of the shadow image.
pub const SHADOW_SIZE: u32 = 2048;

/// Texels along one square for a picture of this height. A small picture can't show finer shadows than these, and leaves
/// lie so thick upon each other that every texel costs.
pub fn shadow_side(height: u32) -> u32 {
    (height * 2).next_multiple_of(256).clamp(768, SHADOW_SIZE)
}

/// Squares that the sun looks down on, each larger than the one before. They move in whole texels, so that
/// shadows of still things don't crawl. Gives the matrix, metres covered, and metres for one texel.
pub fn cascades(eye: &Eye, sun: Vec3, side: u32) -> [(Mat4, f32, f32); CASCADES] {
    let up = if sun.y.abs() > 0.99 { Vec3::X } else { Vec3::Y };
    let rotation = aero_math::Quat::look(-sun, up);
    let forward = eye.place.rotation * -Vec3::Z;
    let start = if eye.camera.flat > 0.0 { eye.camera.flat } else { 7.0 };
    let mut out = [(Mat4::IDENTITY, 0.0, 0.0); CASCADES];
    let mut half = start;
    for one in &mut out {
        let texel = half * 2.0 / side as f32;
        // Most of what a camera sees is in front of it.
        let ahead = if eye.camera.flat > 0.0 { 0.0 } else { half * 0.8 };
        let middle = eye.place.position + forward * ahead;
        let mut local = rotation.conjugate() * middle;
        local.x = (local.x / texel).round() * texel;
        local.y = (local.y / texel).round() * texel;
        // Depth moves in coarse steps too.
        local.z = (local.z / 16.0).round() * 16.0;
        let matrix = Mat4::orthographic(half, half, -400.0, 400.0) * Mat4::view(rotation * local, rotation);
        *one = (matrix, half * 2.0, texel);
        half *= 3.2;
    }
    out
}

/// The squares as they are in the shadow image. The two largest cost most in a forest and change least, so they are drawn
/// in turns, unless what they show is not where it is needed any more.
#[derive(Default)]
pub struct SunSquares([Option<SunSquare>; CASCADES]);

#[derive(Clone, Copy)]
struct SunSquare {
    square: (Mat4, f32, f32),
    eye: Vec3,
    forward: Vec3,
    sun: Vec3,
    /// Of the game.
    seconds: f64,
}

impl SunSquares {
    /// Which squares the picture uses, and which of them have to be drawn for it. `turn` counts pictures; one that
    /// stands alone has none and draws all.
    pub fn next(&mut self, eye: &Eye, sun: Vec3, seconds: f64, side: u32, turn: Option<u32>, is_simple: bool) -> ([(Mat4, f32, f32); CASCADES], [bool; CASCADES]) {
        // After how many pictures it is a square's turn, and which of these it is. They never come together.
        const TURNS: [(u32, u32); CASCADES] = [(1, 0), (1, 0), (2, 0), (4, 1)];
        // Weak cards draw one square for each picture. Whoever moves far makes them due by that.
        const FEWER: [(u32, u32); CASCADES] = [(2, 0), (4, 1), (8, 3), (8, 7)];
        // More time than this can only pass between pictures that somebody asked for one by one.
        const LONG: f64 = 0.15;
        let (turns, long) = if is_simple { (FEWER, LONG * 4.0) } else { (TURNS, LONG) };
        let (place, forward) = (eye.place.position, eye.place.rotation * -Vec3::Z);
        let new = cascades(eye, sun, side);
        let mut is_due = [true; CASCADES];
        for (i, kept) in self.0.iter_mut().enumerate() {
            let (every, which) = turns[i];
            let still_fits = kept.is_some_and(|k| {
                let half = k.square.1 * 0.5;
                let moved = (k.eye - place).length() + (k.forward - forward).length() * half;
                (k.square.1, k.square.2) == (new[i].1, new[i].2) && moved < half * 0.15 && (k.sun - sun).length() < 0.002 && (seconds - k.seconds).abs() < long
            });
            is_due[i] = !still_fits || turn.is_none_or(|t| t % every == which);
            if is_due[i] {
                *kept = Some(SunSquare { square: new[i], eye: place, forward, sun, seconds });
            }
        }
        (std::array::from_fn(|i| self.0[i].map_or(new[i], |k| k.square)), is_due)
    }
}

#[test]
fn cut_only_for_discontinuous_views() {
    let a=Eye::default_view();
    let mut b=a;
    b.place.position+=Vec3::X * 0.13;
    assert!(!b.cuts_from(&a));
    b.place.position+=Vec3::X * 64.0;
    assert!(b.cuts_from(&a));
    b=a;
    b.place.rotation=aero_math::Quat::from_axis_angle(Vec3::Y,std::f32::consts::PI)*b.place.rotation;
    assert!(b.cuts_from(&a));
    b=a;
    b.camera.flat=3.0;
    assert!(b.cuts_from(&a));
}
