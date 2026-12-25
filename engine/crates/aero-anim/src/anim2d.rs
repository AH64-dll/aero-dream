//! 2D skeletons, weighted mesh skinning/deformation, and sprite sheet animation.
use aero_math::{cos, sin, Vec2};

/// One 2D joint local transform in parent space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform2D {
    pub pos: Vec2,
    pub angle: f32,
    pub scale: Vec2,
}

impl Default for Transform2D {
    fn default() -> Self {
        Self { pos: Vec2::ZERO, angle: 0.0, scale: Vec2::ONE }
    }
}

impl Transform2D {
    pub fn mul(self, child: Transform2D) -> Transform2D {
        let (s, c) = (sin(self.angle), cos(self.angle));
        let sp = child.pos * self.scale;
        let rot = Vec2::new(sp.x * c - sp.y * s, sp.x * s + sp.y * c);
        Transform2D { pos: self.pos + rot, angle: self.angle + child.angle, scale: self.scale * child.scale }
    }

    pub fn point(self, p: Vec2) -> Vec2 {
        let (s, c) = (sin(self.angle), cos(self.angle));
        let sp = p * self.scale;
        self.pos + Vec2::new(sp.x * c - sp.y * s, sp.x * s + sp.y * c)
    }

    pub fn inverse_point(self, p: Vec2) -> Vec2 {
        let d = p - self.pos;
        let (s, c) = (sin(-self.angle), cos(-self.angle));
        let r = Vec2::new(d.x * c - d.y * s, d.x * s + d.y * c);
        Vec2::new(
            if self.scale.x.abs() > 1e-8 { r.x / self.scale.x } else { 0.0 },
            if self.scale.y.abs() > 1e-8 { r.y / self.scale.y } else { 0.0 },
        )
    }
}

/// 2D skeleton hierarchy ordered with parents before children.
#[derive(Clone, Debug)]
pub struct Skeleton2D {
    pub parents: Vec<u32>,
    pub bind_local: Vec<Transform2D>,
    pub bind_model: Vec<Transform2D>,
}

impl Skeleton2D {
    pub fn new(parents: Vec<u32>, bind_local: Vec<Transform2D>) -> Self {
        let n = parents.len().min(bind_local.len());
        let mut bind_model: Vec<Transform2D> = Vec::with_capacity(n);
        for i in 0..n {
            let p = parents[i];
            let m = if p == u32::MAX || p as usize >= i {
                bind_local[i]
            } else {
                bind_model[p as usize].mul(bind_local[i])
            };
            bind_model.push(m);
        }
        Self { parents: parents[..n].to_vec(), bind_local: bind_local[..n].to_vec(), bind_model }
    }

    pub fn compute_model(&self, locals: &[Transform2D], out: &mut [Transform2D]) {
        let n = self.parents.len().min(locals.len()).min(out.len());
        for i in 0..n {
            let p = self.parents[i];
            out[i] = if p == u32::MAX || p as usize >= i {
                locals[i]
            } else {
                out[p as usize].mul(locals[i])
            };
        }
    }
}

/// 2D vertex bound to up to four bones for linear blend skinning.
#[derive(Clone, Copy, Debug)]
pub struct SkinVertex2D {
    pub bind_pos: Vec2,
    pub joints: [u16; 4],
    pub weights: [f32; 4],
}

/// Deformable 2D mesh skinned against a `Skeleton2D`.
#[derive(Clone, Debug)]
pub struct SkinnedMesh2D {
    pub vertices: Vec<SkinVertex2D>,
    pub indices: Vec<u32>,
}

impl SkinnedMesh2D {
    pub fn skin_into(&self, skel: &Skeleton2D, model_pose: &[Transform2D], out_pos: &mut [Vec2]) {
        let n = self.vertices.len().min(out_pos.len());
        for i in 0..n {
            let v = self.vertices[i];
            let mut acc = Vec2::ZERO;
            let mut wsum = 0.0f32;
            for k in 0..4 {
                let w = v.weights[k];
                if w <= 0.0 { continue; }
                let j = v.joints[k] as usize;
                if j >= skel.bind_model.len() || j >= model_pose.len() { continue; }
                let local_pt = skel.bind_model[j].inverse_point(v.bind_pos);
                acc += model_pose[j].point(local_pt) * w;
                wsum += w;
            }
            out_pos[i] = if wsum > 1e-6 { acc / wsum } else { v.bind_pos };
        }
    }
}

/// One rectangular frame inside a sprite sheet texture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpriteFrame {
    pub uv_min: Vec2,
    pub uv_max: Vec2,
    pub pivot: Vec2,
    pub duration: f32,
}

/// Playback wrap mode for sprite sheet animations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpriteLoop {
    Once,
    Loop,
    PingPong,
}

/// Named frame sequence on a sprite sheet.
#[derive(Clone, Debug)]
pub struct SpriteAnim {
    pub name: String,
    pub frames: Vec<SpriteFrame>,
    pub loop_mode: SpriteLoop,
    pub total_duration: f32,
}

impl SpriteAnim {
    pub fn new(name: impl Into<String>, frames: Vec<SpriteFrame>, loop_mode: SpriteLoop) -> Self {
        let total_duration: f32 = frames.iter().map(|f| f.duration.max(0.001)).sum();
        Self { name: name.into(), frames, loop_mode, total_duration }
    }

    /// Evaluates the active frame index and UV rectangle at `time` (exact, history-free).
    pub fn sample(&self, time: f32) -> Option<(usize, SpriteFrame)> {
        if self.frames.is_empty() || !time.is_finite() { return None; }
        if self.frames.len() == 1 || self.total_duration <= 0.0 {
            return Some((0, self.frames[0]));
        }
        let d = self.total_duration;
        let t = match self.loop_mode {
            SpriteLoop::Once => time.clamp(0.0, d - 1e-5),
            SpriteLoop::Loop => {
                let r = time % d;
                if r < 0.0 { r + d } else { r }
            }
            SpriteLoop::PingPong => {
                let span = d * 2.0;
                let r = {
                    let m = time % span;
                    if m < 0.0 { m + span } else { m }
                };
                if r <= d { r } else { span - r }
            }
        };
        let mut acc = 0.0f32;
        for (i, &f) in self.frames.iter().enumerate() {
            acc += f.duration.max(0.001);
            if t < acc { return Some((i, f)); }
        }
        let last = self.frames.len() - 1;
        Some((last, self.frames[last]))
    }
}
