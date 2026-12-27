//! What is solid in a part of the world, for air and water that flow around it.
use crate::{Mechanics, PhysWorld};
use aero_math::{Aabb, Quat, Vec3};
use aero_physics::{QueryFilter, Shape};
use aero_world::World;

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

/// What stands still, so that creatures find their way around it: fixed bodies, those that something else moves while
/// they rest, and free ones that sleep. It tells what came, went or moved since the last look.
#[derive(Default)]
pub struct StillSolids {
    /// For each body: how it lies there. Kept apart from the bounds, because all are compared in every tick.
    known: Vec<[u32; 9]>,
    bounds: Vec<Aabb>,
}

/// No body has this place, because its numbers are not finite.
const GONE: [u32; 9] = [u32::MAX; 9];

impl StillSolids {
    /// The places where something changed. Ground is left out, and so are the bodies of those that walk themselves.
    pub fn look(&mut self, mechanics: &Mechanics, world: &World) -> Vec<Aabb> {
        let bodies = &mechanics.phys.bodies;
        let mut own: Vec<u32> = Vec::new();
        for name in ["goal", "mind", "walker"] {
            let Ok(table) = world.table(name) else { continue };
            own.extend(table.entities().iter().filter_map(|e| {
                mechanics.body_slots.get(*e as usize).filter(|s| s.active).map(|s| s.body_id.index)
            }));
        }
        // A door that opens for whoever comes is in nobody's way.
        if world.table("door").is_ok() {
            let (doors, list) = aero_script::rows::<crate::components::Door>(world);
            own.extend(doors.iter().zip(list).filter(|d| d.1.near > 0.0).filter_map(|(e, _)| {
                mechanics.body_slots.get(*e as usize).filter(|s| s.active).map(|s| s.body_id.index)
            }));
        }
        own.sort_unstable();
        let mut changed = Vec::new();
        let count = bodies.len().max(self.known.len());
        self.known.resize(count, GONE);
        self.bounds.resize(count, Aabb::EMPTY);
        for i in 0..count {
            let now = if i < bodies.len() && is_still(mechanics, i) && own.binary_search(&(i as u32)).is_err() {
                let (at, turn, shape) = (bodies.pos(i), bodies.rot(i), bodies.shape[i]);
                let [x, y, z] = [at.x, at.y, at.z].map(f32::to_bits);
                let [a, b, c, d] = [turn.x, turn.y, turn.z, turn.w].map(f32::to_bits);
                [x, y, z, a, b, c, d, shape.index, shape.gen]
            } else {
                GONE
            };
            if now == self.known[i] {
                continue;
            }
            let shape = if now == GONE { None } else { mechanics.phys.shape(bodies.shape[i]) };
            let bounds = match shape {
                Some(Shape::HeightField(_)) | None => Aabb::EMPTY,
                Some(shape) => shape.world_bounds(bodies.pos(i), bodies.rot(i)),
            };
            for old_or_new in [self.bounds[i], bounds] {
                if old_or_new.min.x <= old_or_new.max.x {
                    changed.push(old_or_new);
                }
            }
            (self.known[i], self.bounds[i]) = (now, bounds);
        }
        changed
    }

    /// To ask from several threads.
    pub fn now<'a>(&'a self, mechanics: &'a Mechanics) -> StillNow<'a> {
        StillNow { still: self, phys: &mechanics.phys }
    }
}

/// `StillSolids` with the bodies that they are.
#[derive(Clone, Copy)]
pub struct StillNow<'a> {
    still: &'a StillSolids,
    phys: &'a PhysWorld,
}

impl StillNow<'_> {
    /// All of them within `bounds`, with their exact faces and always in the same order.
    pub fn within(&self, bounds: &Aabb) -> Vec<SolidNear> {
        let (mut out, mut found) = (Vec::new(), Vec::new());
        self.phys.overlap_aabb(bounds, &QueryFilter::default(), &mut found);
        for body in found {
            let i = body.index as usize;
            if self.still.known.get(i).is_none_or(|k| *k == GONE) {
                continue;
            }
            let Some(shape) = self.phys.shape(self.phys.bodies.shape[i]) else { continue };
            let (at, turn) = (self.phys.bodies.pos(i), self.phys.bodies.rot(i));
            let base = SolidNear { kind: SolidKind::Box, at, turn, half: Vec3::ZERO, velocity: Vec3::ZERO, spin: Vec3::ZERO };
            add_exact(shape, base, bounds, false, &mut out);
        }
        out
    }
}

fn is_still(mechanics: &Mechanics, i: usize) -> bool {
    let bodies = &mechanics.phys.bodies;
    bodies.alive[i] && !bodies.is_sensor(i) && if bodies.is_dynamic(i) {
        bodies.is_asleep(i)
    } else {
        bodies.vel(i) == Vec3::ZERO && bodies.ang_vel(i) == Vec3::ZERO
    }
}

fn add_exact(shape: &Shape, base: SolidNear, bounds: &Aabb, include_hf: bool, to: &mut Vec<SolidNear>) {
    if !include_hf && matches!(shape, Shape::HeightField(_)) {
        return;
    }
    let triangle = |a: Vec3, b: Vec3, c: Vec3| {
        let [a, b, c] = [a, b, c].map(|p| base.at + base.turn * p);
        SolidNear { kind: SolidKind::Triangle, at: a, half: b, velocity: c, turn: Quat::IDENTITY, spin: Vec3::ZERO }
    };
    match shape {
        Shape::ConvexHull(hull) => {
            for poly in &hull.polygons {
                if poly.verts.len() < 3 || to.len() >= TRIANGLES {
                    continue;
                }
                let a = hull.vertices[poly.verts[0] as usize];
                for k in 1..poly.verts.len() - 1 {
                    if to.len() >= TRIANGLES {
                        break;
                    }
                    let b = hull.vertices[poly.verts[k] as usize];
                    let c = hull.vertices[poly.verts[k + 1] as usize];
                    to.push(triangle(a, b, c));
                }
            }
        }
        Shape::Compound(all) => {
            for child in all {
                let inner = SolidNear { at: base.at + base.turn * child.offset, turn: base.turn * child.rotation, ..base };
                add_exact(&child.shape, inner, bounds, include_hf, to);
            }
        }
        _ => add(shape, base, bounds, to),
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
