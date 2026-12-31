//! Verlet particles with an animated root and one distance constraint per segment.
use super::{aim, ready, Affine, Pose, Skeleton, Vec3};

#[derive(Clone, Copy, Debug)]
pub struct SphereCollider {
    pub center: Vec3,
    pub radius: f32,
}
#[derive(Clone, Copy, Debug)]
pub struct CapsuleCollider {
    pub a: Vec3,
    pub b: Vec3,
    pub radius: f32,
}
#[derive(Clone, Copy, Debug)]
pub struct PlaneCollider {
    pub point: Vec3,
    pub normal: Vec3,
}
#[derive(Clone)]
pub struct SpringBoneChain {
    joints: Vec<usize>,
    pub positions: Vec<Vec3>,
    previous: Vec<Vec3>,
    pub stiffness: f32,
    pub damping: f32,
}
fn project(p: &mut Vec3, center: Vec3, radius: f32) {
    let d = *p - center;
    if d.length() < radius {
        *p = center + d.normalize_or(Vec3::X) * radius;
    }
}
impl SpringBoneChain {
    pub fn new(s: &Skeleton, joints: Vec<usize>, stiffness: f32, damping: f32) -> Self {
        let positions: Vec<_> = joints
            .iter()
            .map(|&i| s.bind_model.get(i).map_or(Vec3::ZERO, |a| a.position))
            .collect();
        Self {
            joints,
            previous: positions.clone(),
            positions,
            stiffness,
            damping,
        }
    }
    pub fn joints(&self) -> &[usize] {
        &self.joints
    }
    /// Returns the previous Verlet particle positions for deterministic save/load.
    pub fn previous_positions(&self) -> &[Vec3] {
        &self.previous
    }
    /// Restores current and previous Verlet particle positions when lengths match.
    pub fn restore_positions(&mut self, positions: &[Vec3], previous: &[Vec3]) {
        if positions.len() == self.joints.len() && previous.len() == self.joints.len() {
            self.positions.copy_from_slice(positions);
            self.previous.copy_from_slice(previous);
        }
    }
    pub fn step(
        &mut self,
        s: &Skeleton,
        p: &mut Pose,
        dt: f32,
        force: Vec3,
        spheres: &[SphereCollider],
        m: &mut [Affine],
    ) {
        self.step_all(s, p, dt, force, spheres, &[], &[], m);
    }
    pub fn step_all(
        &mut self,
        s: &Skeleton,
        p: &mut Pose,
        dt: f32,
        force: Vec3,
        spheres: &[SphereCollider],
        caps: &[CapsuleCollider],
        planes: &[PlaneCollider],
        m: &mut [Affine],
    ) {
        let c = &self.joints;
        if self.positions.len() < c.len()
            || self.previous.len() < c.len()
            || !dt.is_finite()
            || dt <= 0.
            || !force.is_finite()
            || !ready(s, p, c, m)
        {
            return;
        }
        let dt = dt.min(0.05);
        self.positions[0] = m[c[0]].position;
        for i in 1..c.len() {
            let base = self.positions[i - 1];
            let rest = m[c[i]].position - m[c[i - 1]].position;
            let old = self.positions[i];
            let velocity = (old - self.previous[i]) * (1. - self.damping.clamp(0., 1.));
            let predicted = old + velocity + (force + (base + rest - old) * self.stiffness) * (dt * dt);
            let mut next = base + (predicted - base).normalize_or(rest.normalize_or(Vec3::Y)) * rest.length();
            for b in spheres {
                project(&mut next, b.center, b.radius);
            }
            for b in caps {
                let axis = b.b - b.a;
                let t = ((next - b.a).dot(axis) / axis.dot(axis).max(1e-12)).clamp(0., 1.);
                project(&mut next, b.a + axis * t, b.radius);
            }
            for plane in planes {
                let n = plane.normal.normalize_or(Vec3::ZERO);
                next -= n * (next - plane.point).dot(n).min(0.);
            }
            self.previous[i] = old;
            self.positions[i] = next;
        }
        for i in 1..c.len() {
            aim(s, p, c[i - 1], c[i], self.positions[i], m);
        }
        s.compute_model(p, m);
    }
}
