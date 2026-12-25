//! glTF local pose sampling. Tangents are derivatives per second, not unit rotations.
use crate::{AnimChannel, AnimInterp, AnimPath, AnimValues, Animation, ModelError, Node, Result};
use aero_math::{Affine, Quat, Vec4};

struct Keys {
    a: usize,
    b: usize,
    t: f32,
    span: f32,
    cubic: bool,
}

impl Keys {
    fn new(ch: &AnimChannel, time: f32) -> Self {
        let times = &ch.times;
        let a = times.partition_point(|&v| v <= time).saturating_sub(1);
        let b = (a + 1).min(times.len() - 1);
        let span = times[b] - times[a];
        let t = if a == b || ch.interp == AnimInterp::Step {
            0.0
        } else {
            ((time - times[a]) / span).clamp(0.0, 1.0)
        };
        Self {
            a,
            b,
            t,
            span,
            cubic: ch.interp == AnimInterp::CubicSpline,
        }
    }

    fn sample<T>(&self, value: impl Fn(usize) -> T) -> T
    where
        T: std::ops::Add<Output = T> + std::ops::Mul<f32, Output = T>,
    {
        let t = self.t;
        if !self.cubic {
            return value(self.a) * (1.0 - t) + value(self.b) * t;
        }
        let u = 1.0 - t;
        value(self.a * 3 + 1) * (u * u * (1.0 + 2.0 * t))
            + value(self.a * 3 + 2) * (u * u * t * self.span)
            + value(self.b * 3 + 1) * (t * t * (1.0 + 2.0 * u))
            + value(self.b * 3) * (-t * t * u * self.span)
    }

    fn rotation(&self, q: &[Quat]) -> Result<Quat> {
        let result = if self.cubic {
            let v = self.sample(|i| Vec4::new(q[i].x, q[i].y, q[i].z, q[i].w));
            Quat::new(v.x, v.y, v.z, v.w)
        } else {
            q[self.a].normalize().slerp(q[self.b].normalize(), self.t)
        };
        let length = result.dot(result);
        if !length.is_finite() || length < 1e-12 {
            return Err(ModelError::new("invalid rotation"));
        }
        Ok(result.normalize())
    }
}

impl Animation {
    /// Last key in seconds. Shorter channels hold their last value.
    pub fn duration(&self) -> f32 {
        self.channels
            .iter()
            .filter_map(|c| c.times.last().copied())
            .fold(0.0, f32::max)
    }

    /// Reset the local pose before sampling so that seeks never depend on earlier frames.
    pub fn sample(
        &self,
        nodes: &[Node],
        time: f32,
        local: &mut Vec<Affine>,
        weights: &mut Vec<Vec<f32>>,
    ) -> Result<()> {
        if !time.is_finite() {
            return Err(ModelError::new("non-finite clip time"));
        }
        local.clear();
        local.extend(nodes.iter().map(|n| n.transform));
        weights.resize_with(nodes.len(), Vec::new);
        for row in weights.iter_mut() {
            row.clear();
        }
        for ch in &self.channels {
            let node = nodes
                .get(ch.target_node)
                .ok_or_else(|| ModelError::new("bad animation target"))?;
            if node.raw_matrix.is_some() && ch.path != AnimPath::Weights {
                return Err(ModelError::new("cannot animate a matrix node"));
            }
            let width = ch.validate()?;
            let key = Keys::new(ch, time);
            let pose = &mut local[ch.target_node];
            match (&ch.values, ch.path) {
                (AnimValues::Vec3(v), AnimPath::Translation) => pose.position = key.sample(|i| v[i]),
                (AnimValues::Vec3(v), AnimPath::Scale) => pose.scale = key.sample(|i| v[i]),
                (AnimValues::Quat(q), AnimPath::Rotation) => pose.rotation = key.rotation(q)?,
                (AnimValues::Scalars(v), AnimPath::Weights) => {
                    let row = &mut weights[ch.target_node];
                    for j in 0..width {
                        row.push(key.sample(|i| v[i * width + j]));
                    }
                }
                _ => return Err(ModelError::new("wrong animation channel type")),
            }
        }
        Ok(())
    }
}

impl AnimChannel {
    pub(crate) fn validate(&self) -> Result<usize> {
        if self.times.is_empty()
            || self.times.iter().any(|&t| !t.is_finite() || t < 0.0)
            || self.times.windows(2).any(|t| t[0] >= t[1])
        {
            return Err(ModelError::new("invalid animation key times"));
        }
        let count = self.times.len()
            * if self.interp == AnimInterp::CubicSpline {
                3
            } else {
                1
            };
        let valid = match &self.values {
            AnimValues::Vec3(v) => v.len() == count && v.iter().all(|p| p.is_finite()),
            AnimValues::Quat(q) => {
                q.len() == count
                    && q.iter().enumerate().all(|(i, r)| {
                        let tangent = self.interp == AnimInterp::CubicSpline && i % 3 != 1;
                        let d = r.dot(*r);
                        d.is_finite() && (tangent || d > 1e-12)
                    })
            }
            AnimValues::Scalars(s) => {
                if !s.is_empty() && s.len() % count == 0 && s.iter().all(|x| x.is_finite()) {
                    return Ok(s.len() / count);
                }
                false
            }
        };
        if !valid {
            return Err(ModelError::new("bad animation values or key count"));
        }
        Ok(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aero_math::Vec3;

    #[test]
    fn cubic_preserves_derivative_magnitude_and_time_scale() {
        let q = Quat::IDENTITY;
        let zero = Quat::new(0.0, 0.0, 0.0, 0.0);
        let values = [zero, q, Quat::new(0.0, 0.0, 2.0, 0.0), zero, q, zero];
        let k = Keys {
            a: 0,
            b: 1,
            t: 0.5,
            span: 2.0,
            cubic: true,
        };
        let r = k.rotation(&values).unwrap();
        assert!((r.z / r.w - 0.5).abs() < 1e-5);
        assert_eq!(
            k.sample(|i| if i == 2 { Vec3::X } else { Vec3::ZERO }),
            Vec3::X * 0.25
        );
    }

    #[test]
    fn step_edges_and_invalid_keys() {
        let mut ch = AnimChannel {
            target_node: 0,
            path: AnimPath::Weights,
            interp: AnimInterp::Step,
            times: vec![0.2, 1.0],
            values: AnimValues::Scalars(vec![1.0, 0.0, 0.0, 1.0]),
        };
        assert_eq!(ch.validate().unwrap(), 2);
        for t in [-1.0, 0.9, 1.0, 2.0] {
            assert_eq!(
                Keys::new(&ch, t).sample(|i| i as f32),
                if t < 1.0 { 0.0 } else { 1.0 }
            );
        }
        ch.times[0] = 1.0;
        assert!(ch.validate().is_err());
        ch.times[0] = f32::NAN;
        assert!(ch.validate().is_err());
    }
}
