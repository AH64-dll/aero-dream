//! Saves, restores and queries the same simulation that advances the visual world.
use aero_game::System;
use aero_jobs::Pool;
use aero_mech::Mechanics;
use aero_script::abi::{RayAsk, RayHit};
use aero_world::World;

pub(crate) struct Physics(pub Mechanics);

impl System for Physics {
    fn name(&self) -> &'static str {
        "physics"
    }

    fn step(&mut self, world: &mut World, pool: &Pool, dt: f32) {
        self.0.step(world, pool, dt);
    }

    fn save(&self) -> Vec<u8> {
        self.0.save()
    }

    fn load(&mut self, world: &World, bytes: &[u8]) -> crate::Result<()> {
        if bytes.is_empty() {
            self.0 = Mechanics::new();
            return Ok(());
        }
        self.0.load(world, bytes)
    }

    fn ray(&self, ask: &RayAsk) -> Option<RayHit> {
        self.0.ray(ask)
    }
}
