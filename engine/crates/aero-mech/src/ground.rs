//! Ground without end, as the squares of heights near what can stand on it. Whoever makes the ground says in each tick
//! which squares there are.
use crate::snapshot::{R, W};
use crate::Mechanics;
use aero_math::{Quat, Vec3};
use aero_physics::{BodyDesc, BodyId, HeightField, Shape, ShapeId, World as PhysWorld};
use aero_world::Entity;
use std::collections::BTreeMap;

/// A square of heights in rows along X.
pub struct GroundSquare<'a> {
    pub key: [i32; 2],
    /// Another number for other heights. The square isn't touched while it stays.
    pub stamp: u64,
    /// Where the first height is.
    pub corner: Vec3,
    pub cell: f32,
    /// Heights along one side.
    pub size: usize,
    pub heights: &'a [f32],
}

pub(crate) struct Known {
    stamp: u64,
    body: BodyId,
    shape: ShapeId,
}

impl Mechanics {
    /// All squares that are solid from now on. What lay on those that are gone or changed wakes up.
    pub fn set_ground<'a>(&mut self, entity: Entity, squares: impl Iterator<Item = GroundSquare<'a>>) {
        let mut old = std::mem::take(&mut self.ground);
        let mut fresh = Vec::new();
        for square in squares {
            self.ground_side = square.size.saturating_sub(1) as f32 * square.cell;
            match old.remove(&square.key) {
                Some(known) if known.stamp == square.stamp && self.phys.is_valid(known.body) => {
                    self.ground.insert(square.key, known);
                }
                Some(known) => {
                    old.insert(square.key, known);
                    fresh.push(square);
                }
                None => fresh.push(square),
            }
        }
        if !old.is_empty() {
            let gone: Vec<BodyId> = old.values().map(|k| k.body).collect();
            self.phys.remove_bodies(&gone);
            old.values().for_each(|k| self.phys.remove_shape(k.shape));
        }
        for square in fresh {
            let half = (square.size.saturating_sub(1)) as f32 * square.cell * 0.5;
            let Ok(field) = HeightField::new(square.size, square.size, square.cell, square.cell, square.heights.to_vec()) else { continue };
            let shape = self.phys.add_shape(Shape::HeightField(field));
            let mut desc = BodyDesc::static_body(shape, square.corner + Vec3::new(half, 0.0, half));
            desc.material.friction = 0.8;
            let Ok(body) = self.phys.add_body(desc) else {
                self.phys.remove_shape(shape);
                continue;
            };
            let i = body.index as usize;
            if self.body_to_entity.len() <= i {
                self.body_to_entity.resize(i + 1, Entity::NONE);
            }
            self.body_to_entity[i] = entity;
            self.ground.insert(square.key, Known { stamp: square.stamp, body, shape });
        }
    }

    /// The bodies of things that hang on a joint of a moving figure, such as a sword in a hand, before each step.
    pub fn set_held(&mut self, all: impl Iterator<Item = (Entity, Vec3, Quat, Vec3)>) {
        self.held.clear();
        self.held.extend(all.map(|(e, at, turn, scale)| (e.index, (at, turn, scale))));
    }

    pub(crate) fn save_ground(&self, w: &mut W) {
        w.u32(self.ground.len() as u32);
        for (key, known) in &self.ground {
            key.iter().for_each(|v| w.i32(*v));
            w.u64(known.stamp);
            for v in [known.body.index, known.body.gen, known.shape.index, known.shape.gen] {
                w.u32(v);
            }
        }
    }
}

pub(crate) fn load_ground(r: &mut R<'_>, phys: &PhysWorld) -> Result<BTreeMap<[i32; 2], Known>, String> {
    let mut out = BTreeMap::new();
    for _ in 0..r.count()? {
        let key = [r.i32()?, r.i32()?];
        let known = Known { stamp: r.u64()?, body: BodyId { index: r.u32()?, gen: r.u32()? }, shape: ShapeId { index: r.u32()?, gen: r.u32()? } };
        if !phys.is_valid(known.body) || phys.shape(known.shape).is_none() {
            return Err("ground without a body in mech snapshot".into());
        }
        out.insert(key, known);
    }
    Ok(out)
}
