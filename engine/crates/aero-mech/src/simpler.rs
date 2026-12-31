//! What became simpler than it was asked for. It still works, so nobody would look for the reason.
use crate::Mechanics;
use aero_physics::{Shape, ShapeId};
use aero_world::{Entity, Text, World};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(crate) struct Simpler {
    /// For each thing how its body is simpler, and how its pieces are.
    known: BTreeMap<u32, (Entity, [Option<String>; 2])>,
    /// Models and reasons that were told. A street has hundreds of the same.
    told: BTreeSet<(String, String)>,
    fresh: Vec<String>,
}

impl Simpler {
    fn note(&mut self, world: &World, entity: Entity, of: usize, model: &str, why: Option<String>) {
        let known = self.known.entry(entity.index).or_insert((entity, [None, None]));
        if known.0 != entity {
            *known = (entity, [None, None]);
        }
        known.1[of].clone_from(&why);
        if known.1.iter().all(Option::is_none) {
            self.known.remove(&entity.index);
        }
        let Some(why) = why else { return };
        if self.told.insert((model.into(), why.clone())) {
            let name = world.name(entity);
            self.fresh.push(format!("{name} ({model}): {why}"));
        }
    }
}

impl Mechanics {
    /// Compares a body with what `body.shape` asks for: 5 is the model's hull, and 6 its triangles.
    pub(crate) fn check_body(&mut self, world: &World, entity: Entity, asked: u32, model: Text, sid: ShapeId) {
        if asked < 5 && self.simpler.known.is_empty() {
            return;
        }
        let why = match (asked, self.phys.shape(sid)) {
            (5, Some(Shape::Box { .. })) => Some("solid as a box, not as its hull: the model isn't there or is flat"),
            (6, Some(Shape::Box { .. })) => Some("solid as a box, not as its triangles: the model isn't there or has bad ones"),
            (6, Some(Shape::ConvexHull(_))) => Some("solid as its hull, without its hollows: only what doesn't fly about can have all triangles. Put it together from several bodies, or give it body.kind=0"),
            _ => None,
        };
        let model = world.texts.get(model).to_string();
        self.simpler.note(world, entity, 0, &model, why.map(String::from));
    }

    pub(crate) fn check_pieces(&mut self, world: &World, entity: Entity, model: Text, why: Option<String>) {
        let why = why.map(|w| format!("breaks into pieces of a box, not of its model: {w}. Close all its holes in Blender (Select, All by Trait, Non Manifold shows them)"));
        let model = world.texts.get(model).to_string();
        self.simpler.note(world, entity, 1, &model, why);
    }

    /// What nobody was told yet, a line for each model and reason.
    pub fn take_simpler(&mut self) -> Vec<String> {
        std::mem::take(&mut self.simpler.fresh)
    }

    /// How this thing differs from what was asked for.
    pub fn simpler_of(&self, entity: Entity) -> Vec<String> {
        self.simpler.known.get(&entity.index).filter(|k| k.0 == entity).map_or(Vec::new(), |k| k.1.iter().flatten().cloned().collect())
    }
}
