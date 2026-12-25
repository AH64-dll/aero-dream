//! Rebase authored poses against a reference for blend_additive with the destination bind pose.
use crate::{AnimError, Clip, Pose, Skeleton};
use aero_math::Affine;

fn rebase(a: Affine, r: Affine, b: Affine) -> Affine {
    Affine {
        position: b.position + (a.position - r.position),
        rotation: (a.rotation * r.rotation.conjugate() * b.rotation).normalize(),
        scale: b.scale * (a.scale * aero_math::Vec3::new(1. / r.scale.x, 1. / r.scale.y, 1. / r.scale.z)),
    }
}
fn validate(reference: &Pose, s: &Skeleton) -> Result<(), AnimError> {
    if reference.joint_count != s.joint_count()
        || reference.morphs.len() != s.morph_count()
        || (0..s.joint_count()).any(|i| {
            let j = reference.joint(i);
            !j.position.is_finite()
                || !j.rotation.dot(j.rotation).is_finite()
                || j.scale.to_array().iter().any(|&v| !v.is_finite() || v.abs() < 1e-12)
        })
    {
        return Err(AnimError::new("invalid additive reference"));
    }
    Ok(())
}
pub fn extract_additive_pose(pose: &Pose, reference: &Pose, s: &Skeleton) -> Result<Pose, AnimError> {
    validate(reference, s)?;
    validate(pose, s)?;
    let mut out = s.rest_soa.clone();
    for i in 0..s.joint_count() {
        out.set_joint(i, rebase(pose.joint(i), reference.joint(i), s.bind_local[i]));
    }
    for (i, m) in out.morphs.iter_mut().enumerate() {
        *m += pose.morphs[i] - reference.morphs[i];
    }
    Ok(out)
}
pub fn extract_additive_clip(clip: &Clip, reference: &Pose, s: &Skeleton) -> Result<Clip, AnimError> {
    validate(reference, s)?;
    if clip.joint_count != s.joint_count() || clip.morph_count != s.morph_count() {
        return Err(AnimError::new("clip and skeleton have different sizes"));
    }
    let mut tracks = clip.tracks.clone();
    for tr in &mut tracks {
        let i = tr.joint as usize;
        let b = *s
            .bind_local
            .get(i)
            .ok_or_else(|| AnimError::new("unknown joint"))?;
        let r = reference.joint(i);
        for p in &mut tr.translation.values {
            *p += b.position - r.position;
        }
        for q in &mut tr.rotation.values {
            *q = (*q * r.rotation.conjugate() * b.rotation).normalize();
        }
        for v in &mut tr.scale.values {
            *v = *v * (b.scale * aero_math::Vec3::new(1. / r.scale.x, 1. / r.scale.y, 1. / r.scale.z));
        }
    }
    let mut morphs = clip.morph_tracks.clone();
    for (i, tr) in &mut morphs {
        let r = reference
            .morphs
            .get(*i)
            .ok_or_else(|| AnimError::new("unknown morph"))?;
        for v in &mut tr.values {
            *v += s.rest_soa.morphs[*i] - *r;
        }
    }
    Clip::new(
        &clip.name,
        clip.duration,
        clip.joint_count,
        clip.morph_count,
        tracks,
        morphs,
        clip.events.clone(),
        clip.root_joint,
    )
}
pub struct MorphKey {
    pub time: f32,
    pub value: f32,
    pub in_tangent: f32,
    pub out_tangent: f32,
}
pub struct MorphCurve {
    pub morph_index: usize,
    pub keys: Vec<MorphKey>,
}
pub struct MorphCurveSet {
    pub curves: Vec<MorphCurve>,
}
impl MorphCurveSet {
    /// Hermite derivatives are in units per second.
    pub fn apply(&self, time: f32, weight: f32, pose: &mut Pose) {
        if !time.is_finite() || !weight.is_finite() {
            return;
        }
        for curve in &self.curves {
            let Some(m) = pose.morphs.get_mut(curve.morph_index) else {
                continue;
            };
            let keys = &curve.keys;
            if keys.is_empty() {
                continue;
            }
            let mut i = 0;
            while i < keys.len() && keys[i].time <= time {
                i += 1;
            }
            let v = if i == 0 {
                keys[0].value
            } else if i == keys.len() {
                keys[i - 1].value
            } else {
                let (a, b) = (&keys[i - 1], &keys[i]);
                let dt = b.time - a.time;
                if dt <= 0. {
                    continue;
                }
                let t = (time - a.time) / dt;
                let u = 1. - t;
                a.value * u * u * (1. + 2. * t)
                    + b.value * t * t * (1. + 2. * u)
                    + dt * t * u * (u * a.out_tangent - t * b.in_tangent)
            };
            if v.is_finite() {
                *m += (v - *m) * weight.clamp(0., 1.);
            }
        }
    }
}
