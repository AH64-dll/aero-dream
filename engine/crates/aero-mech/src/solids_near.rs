//! What is solid in a part of the world, for air and water that flow around it.
use crate::Mechanics;
use aero_math::{Aabb, Quat, Vec3};
use aero_physics::{QueryFilter, Shape};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SolidKind {
    Box,
    Sphere,
    /// `half.y` is half of its whole height, and `half.x` its radius. So it is for cylinders.
    Capsule,
    Cylinder,
    /// Its corners are `at`, `half` and `velocity`.
    Triangle,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SolidNear {
    pub kind: SolidKind,
    pub at: Vec3,
    pub turn: Quat,
    pub half: Vec3,
    pub velocity: Vec3,
    pub spin: Vec3,
}

/// More triangles than this in one place, and the rest are left out.
const TRIANGLES: usize = 60_000;

impl Mechanics {
    /// Things that never move, and things that may. A static world gives the first in the same order each time.
    pub fn solids_near(&self, bounds: &Aabb) -> (Vec<SolidNear>, Vec<SolidNear>) {
        let (mut still, mut moving, mut found) = (Vec::new(), Vec::new(), Vec::new());
        self.phys.overlap_aabb(bounds, &QueryFilter::default(), &mut found);
        found.sort_unstable_by_key(|b| b.index);
        for body in found {
            let Some(shape) = self.phys.bodies.shape.get(body.index as usize).and_then(|s| self.phys.shape(*s)) else { continue };
            let (Some(at), Some(turn)) = (self.phys.position(body), self.phys.rotation(body)) else { continue };
            let velocity = self.phys.linear_velocity(body).unwrap_or(Vec3::ZERO);
            let spin = self.phys.angular_velocity(body).unwrap_or(Vec3::ZERO);
            let i = body.index as usize;
            let is_still = !self.phys.bodies.is_dynamic(i) && velocity == Vec3::ZERO && spin == Vec3::ZERO;
            let to = if is_still { &mut still } else { &mut moving };
            let base = SolidNear { kind: SolidKind::Box, at, turn, half: Vec3::ZERO, velocity, spin };
            add(shape, base, bounds, to);
        }
        for walker in self.walker_slots.iter().filter(|w| w.active) {
            let (c, s) = (&walker.ctrl, &walker.ctrl.settings);
            let half = Vec3::new(s.radius, s.standing_half_height + s.radius, s.radius);
            if bounds.overlaps(&Aabb::around(c.position, half)) {
                moving.push(SolidNear { kind: SolidKind::Capsule, at: c.position, turn: Quat::IDENTITY, half, velocity: c.velocity, spin: Vec3::ZERO });
            }
        }
        (still, moving)
    }
}

fn add(shape: &Shape, base: SolidNear, bounds: &Aabb, to: &mut Vec<SolidNear>) {
    let round = |kind, radius: f32, half: f32| SolidNear { kind, half: Vec3::new(radius, half, radius), ..base };
    let triangle = |a: Vec3, b: Vec3, c: Vec3| {
        let [a, b, c] = [a, b, c].map(|p| base.at + base.turn * p);
        SolidNear { kind: SolidKind::Triangle, at: a, half: b, velocity: c, turn: Quat::IDENTITY, spin: Vec3::ZERO }
    };
    let own = || {
        let back = base.turn.conjugate();
        let (center, half) = (back * (bounds.center() - base.at), bounds.half());
        // The box around the turned box.
        let (x, y, z) = (back * (Vec3::X * half.x), back * (Vec3::Y * half.y), back * (Vec3::Z * half.z));
        Aabb::around(center, x.abs() + y.abs() + z.abs())
    };
    match shape {
        Shape::Sphere { radius } => to.push(round(SolidKind::Sphere, *radius, *radius)),
        Shape::Capsule { half_height, radius } => to.push(round(SolidKind::Capsule, *radius, half_height + radius)),
        Shape::Cylinder { half_height, radius } => to.push(round(SolidKind::Cylinder, *radius, *half_height)),
        Shape::Box { half } => to.push(SolidNear { half: *half, ..base }),
        Shape::ConvexHull(_) => {
            let b = shape.local_bounds();
            // A box that is about as large as the hull in it.
            to.push(SolidNear { at: base.at + base.turn * b.center(), half: b.half() * 0.9, ..base });
        }
        Shape::TriMesh(mesh) => mesh.query_aabb(&own(), &mut |t| {
            if to.len() < TRIANGLES {
                let (a, b, c) = mesh.triangle(t);
                to.push(triangle(a, b, c));
            }
        }),
        Shape::HeightField(field) => field.query_triangles(&own(), &mut |a, b, c, _| {
            if to.len() < TRIANGLES {
                to.push(triangle(a, b, c));
            }
        }),
        Shape::Compound(all) => {
            for child in all {
                let inner = SolidNear { at: base.at + base.turn * child.offset, turn: base.turn * child.rotation, ..base };
                add(&child.shape, inner, bounds, to);
            }
        }
    }
}
