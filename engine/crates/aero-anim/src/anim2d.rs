//! Sprite playback and weighted planar skinning in model coordinates.
use aero_math::{sin_cos, Vec2};

#[derive(Clone, Copy, Debug)]
pub struct Transform2D {
    pub pos: Vec2,
    pub angle: f32,
    pub scale: Vec2,
}
impl Default for Transform2D {
    fn default() -> Self {
        Self {
            pos: Vec2::ZERO,
            angle: 0.,
            scale: Vec2::ONE,
        }
    }
}
fn rotate(v: Vec2, a: f32) -> Vec2 {
    let (s, c) = sin_cos(a);
    Vec2::new(c * v.x - s * v.y, s * v.x + c * v.y)
}
impl Transform2D {
    pub fn point(self, p: Vec2) -> Vec2 {
        self.pos + rotate(self.scale * p, self.angle)
    }
    fn child(self, c: Self) -> Self {
        Self {
            pos: self.point(c.pos),
            angle: self.angle + c.angle,
            scale: self.scale * c.scale,
        }
    }
}

pub struct Skeleton2D {
    parents: Vec<u32>,
    pub bind_local: Vec<Transform2D>,
    bind_model: Vec<Transform2D>,
}
impl Skeleton2D {
    /// Parent indices must precede children. Invalid parent links act as roots.
    pub fn new(parents: Vec<u32>, bind_local: Vec<Transform2D>) -> Self {
        let mut bind_model = vec![Transform2D::default(); bind_local.len()];
        let mut skel = Self {
            parents,
            bind_local,
            bind_model: Vec::new(),
        };
        skel.compute_model(&skel.bind_local, &mut bind_model);
        skel.bind_model = bind_model;
        skel
    }
    pub fn compute_model(&self, local: &[Transform2D], out: &mut [Transform2D]) {
        for (i, &t) in local.iter().take(out.len()).enumerate() {
            let p = self.parents.get(i).copied().unwrap_or(crate::NO_PARENT) as usize;
            out[i] = if p < i { out[p].child(t) } else { t };
        }
    }
}
pub struct SkinVertex2D {
    pub bind_pos: Vec2,
    pub joints: [u32; 4],
    pub weights: [f32; 4],
}
pub struct SkinnedMesh2D {
    pub vertices: Vec<SkinVertex2D>,
    pub indices: Vec<u32>,
}
impl SkinnedMesh2D {
    pub fn skin_into(&self, skel: &Skeleton2D, model: &[Transform2D], out: &mut [Vec2]) {
        for (v, p) in self.vertices.iter().zip(out) {
            let mut sum = Vec2::ZERO;
            let mut total = 0.;
            for (j, w) in v.joints.into_iter().zip(v.weights) {
                if !w.is_finite() || w <= 0. {
                    continue;
                }
                let (Some(b), Some(m)) = (skel.bind_model.get(j as usize), model.get(j as usize)) else {
                    continue;
                };
                if b.scale.x == 0. || b.scale.y == 0. {
                    continue;
                }
                let local = rotate(v.bind_pos - b.pos, -b.angle) * Vec2::new(1. / b.scale.x, 1. / b.scale.y);
                sum += m.point(local) * w;
                total += w;
            }
            *p = if total > 0. { sum / total } else { v.bind_pos };
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub enum SpriteLoop {
    Once,
    Loop,
    PingPong,
}
#[derive(Clone, Copy, Debug)]
pub struct SpriteFrame {
    pub uv_min: Vec2,
    pub uv_max: Vec2,
    pub pivot: Vec2,
    pub duration: f32,
}
pub struct SpriteAnim {
    pub name: String,
    frames: Vec<SpriteFrame>,
    ends: Vec<f32>,
    mode: SpriteLoop,
}
impl SpriteAnim {
    pub fn new(name: impl Into<String>, frames: Vec<SpriteFrame>, mode: SpriteLoop) -> Self {
        let mut ends = Vec::new();
        let mut t = 0.;
        for f in &frames {
            t += f.duration;
            if !t.is_finite() || f.duration <= 0. {
                ends.clear();
                break;
            }
            ends.push(t);
        }
        Self {
            name: name.into(),
            frames,
            ends,
            mode,
        }
    }
    /// Scrub in either direction, independent of the number of frames previously displayed.
    pub fn sample(&self, time: f32) -> Option<(usize, &SpriteFrame)> {
        if !time.is_finite() {
            return None;
        }
        let d = *self.ends.last()?;
        let wrap_pos = |x: f32, p: f32| {
            let r = x % p;
            if r < 0. { r + p } else { r }
        };
        let t = match self.mode {
            SpriteLoop::Once => time.clamp(0., d),
            SpriteLoop::Loop => wrap_pos(time, d),
            SpriteLoop::PingPong => d - (wrap_pos(time, 2. * d) - d).abs(),
        };
        let mut i = 0;
        while i + 1 < self.frames.len() && self.ends[i] <= t {
            i += 1;
        }
        Some((i, &self.frames[i]))
    }
}
