//! Additive pose authoring (delta extraction) and facial morph target curves.
use crate::clip::{Clip, JointTrack, QuatTrack, Vec3Track};
use crate::skeleton::{AnimError, Pose, Skeleton};
use aero_math::{Quat, Vec3};

/// Stores a local-space delta pose relative to `reference` for additive layering.
pub fn extract_additive_pose(source: &Pose, reference: &Pose, out_delta: &mut Pose) {
    let n = source.joint_count.min(reference.joint_count).min(out_delta.joint_count);
    for i in 0..n {
        out_delta.px[i] = source.px[i] - reference.px[i];
        out_delta.py[i] = source.py[i] - reference.py[i];
        out_delta.pz[i] = source.pz[i] - reference.pz[i];
        let dq = (source.joint(i).rotation.normalize()
            * reference.joint(i).rotation.normalize().conjugate())
            .normalize();
        out_delta.rx[i] = dq.x;
        out_delta.ry[i] = dq.y;
        out_delta.rz[i] = dq.z;
        out_delta.rw[i] = dq.w;
        let rs = reference.joint(i).scale;
        let ss = source.joint(i).scale;
        out_delta.sx[i] = if rs.x.abs() > 1e-6 { ss.x / rs.x } else { 1.0 };
        out_delta.sy[i] = if rs.y.abs() > 1e-6 { ss.y / rs.y } else { 1.0 };
        out_delta.sz[i] = if rs.z.abs() > 1e-6 { ss.z / rs.z } else { 1.0 };
    }
    let m = source.morphs.len().min(reference.morphs.len()).min(out_delta.morphs.len());
    for k in 0..m {
        out_delta.morphs[k] = source.morphs[k] - reference.morphs[k];
    }
}

/// Converts a full `source` clip into an additive delta clip relative to `reference_pose`.
/// Applying `blend_additive(base, additive_clip, rest)` reconstructs the authored offsets cleanly.
pub fn extract_additive_clip(
    source: &Clip,
    reference_pose: &Pose,
    skeleton: &Skeleton,
) -> Result<Clip, AnimError> {
    let mut tracks = Vec::with_capacity(source.tracks.len());
    for tr in &source.tracks {
        let j = tr.joint as usize;
        if j >= skeleton.joint_count() || j >= reference_pose.joint_count {
            return Err(AnimError::new(format!("joint {j} out of bounds")));
        }
        let ref_t = reference_pose.joint(j);
        let bind_t = skeleton.bind_local[j];
        let pos_vals: Vec<Vec3> = tr
            .translation
            .values
            .iter()
            .map(|&p| bind_t.position + (p - ref_t.position))
            .collect();
        let rot_vals: Vec<Quat> = tr
            .rotation
            .values
            .iter()
            .map(|&q| ((q.normalize() * ref_t.rotation.normalize().conjugate()) * bind_t.rotation).normalize())
            .collect();
        let scale_vals: Vec<Vec3> = tr
            .scale
            .values
            .iter()
            .map(|&s| {
                Vec3::new(
                    if ref_t.scale.x.abs() > 1e-6 { bind_t.scale.x * s.x / ref_t.scale.x } else { bind_t.scale.x },
                    if ref_t.scale.y.abs() > 1e-6 { bind_t.scale.y * s.y / ref_t.scale.y } else { bind_t.scale.y },
                    if ref_t.scale.z.abs() > 1e-6 { bind_t.scale.z * s.z / ref_t.scale.z } else { bind_t.scale.z },
                )
            })
            .collect();
        tracks.push(JointTrack {
            joint: tr.joint,
            translation: Vec3Track { times: tr.translation.times.clone(), values: pos_vals },
            rotation: QuatTrack { times: tr.rotation.times.clone(), values: rot_vals },
            scale: Vec3Track { times: tr.scale.times.clone(), values: scale_vals },
        });
    }
    Clip::new(
        format!("{}_additive", source.name),
        source.duration,
        source.joint_count,
        source.morph_count,
        tracks,
        source.morph_tracks.clone(),
        source.events.clone(),
        source.root_joint,
    )
}

/// One cubic Hermite keyframe controlling a facial morph weight.
#[derive(Clone, Copy, Debug)]
pub struct MorphKey {
    pub time: f32,
    pub value: f32,
    pub in_tangent: f32,
    pub out_tangent: f32,
}

/// Smooth facial morph animation curve evaluated with cubic Hermite splines.
#[derive(Clone, Debug)]
pub struct MorphCurve {
    pub morph_index: usize,
    pub keys: Vec<MorphKey>,
}

impl MorphCurve {
    pub fn sample(&self, time: f32) -> f32 {
        if self.keys.is_empty() || !time.is_finite() { return 0.0; }
        if self.keys.len() == 1 || time <= self.keys[0].time {
            return self.keys[0].value.clamp(0.0, 1.0);
        }
        let last = self.keys.len() - 1;
        if time >= self.keys[last].time {
            return self.keys[last].value.clamp(0.0, 1.0);
        }
        for w in self.keys.windows(2) {
            if time >= w[0].time && time <= w[1].time {
                let dt = (w[1].time - w[0].time).max(1e-6);
                let t = (time - w[0].time) / dt;
                let (t2, t3) = (t * t, t * t * t);
                let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
                let h10 = t3 - 2.0 * t2 + t;
                let h01 = -2.0 * t3 + 3.0 * t2;
                let h11 = t3 - t2;
                let v = h00 * w[0].value
                    + h10 * w[0].out_tangent * dt
                    + h01 * w[1].value
                    + h11 * w[1].in_tangent * dt;
                return v.clamp(0.0, 1.0);
            }
        }
        self.keys[last].value.clamp(0.0, 1.0)
    }
}

/// Collection of facial morph curves layered onto a `Pose` by weight.
#[derive(Clone, Debug, Default)]
pub struct MorphCurveSet {
    pub curves: Vec<MorphCurve>,
}

impl MorphCurveSet {
    /// Blends sampled morph curve weights additively onto `pose.morphs`, clamped to `[0, 1]`.
    pub fn apply(&self, time: f32, weight: f32, pose: &mut Pose) {
        let w = weight.clamp(0.0, 1.0);
        for c in &self.curves {
            if c.morph_index < pose.morphs.len() {
                pose.morphs[c.morph_index] = (pose.morphs[c.morph_index] + c.sample(time) * w).clamp(0.0, 1.0);
            }
        }
    }
}
