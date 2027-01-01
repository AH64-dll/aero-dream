//! Remembers where things with a `trail` were, and lets the camera calm down after it was shaken.
use aero_game::{Around, System};
use aero_math::Vec3;
use aero_render::{whereabouts, Library};
use aero_script::{rows, Component, Look, Trail};
use aero_world::{Value, World};

/// How much of a shake a second takes away.
const CALMS: f32 = 1.4;

pub(crate) struct Trails {
    pub library: Library,
}

impl System for Trails {
    fn name(&self) -> &'static str {
        "trails"
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        let (ids, looks) = rows::<Look>(world);
        if let Some((entity, look)) = ids.first().zip(looks.first()).and_then(|(i, l)| Some((world.entity(*i)?, *l))) {
            for (name, much) in [("shake", look.shake), ("rumble", look.rumble)].into_iter().filter(|s| s.1 > 0.0) {
                let _ = world.set(entity, Look::NAME, name, &Value::F32((much - CALMS * around.dt).max(0.0)));
            }
        }
        let (ids, trails) = rows::<Trail>(world);
        if ids.is_empty() && self.library.trails(|t| t.is_empty()) {
            return;
        }
        let all = ids.iter().zip(trails).filter_map(|(i, t)| {
            let entity = world.entity(*i)?;
            let place = whereabouts(world, entity)?;
            let across = if t.across == Vec3::ZERO { Vec3::ZERO } else { place.rotation * (t.across * place.scale) };
            Some((entity, *t, place.position, across))
        });
        self.library.trails(|plan| plan.step(all, world.tick as f64 * around.dt as f64));
    }

    fn load(&mut self, _world: &World, _bytes: &[u8]) -> Result<(), String> {
        self.library.trails(|t| t.clear());
        Ok(())
    }
}
