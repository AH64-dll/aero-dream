//! Ground without end in the running game: what is solid goes to physics, and what is in sight to the picture.
use crate::Result;
use aero_game::{Around, Said, System};
use aero_jobs::Pool;
use aero_render::Library;
use aero_script::{rows, Terrain};
use aero_terrain::{SolidSquare, TerrainEdit, TerrainSystem};
use aero_world::{Entity, World};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

/// What things can stand on in this tick.
#[derive(Default)]
pub(crate) struct Solid {
    pub entity: Entity,
    pub squares: Vec<SolidSquare>,
    pub terrain: Option<Terrain>,
    pub edits: Arc<Vec<TerrainEdit>>,
    pub edit_stamp: u64,
    pub version: u64,
}

pub(crate) type Floor = Rc<RefCell<Solid>>;

pub(crate) struct Ground {
    terrain: TerrainSystem,
    library: Library,
    floor: Floor,
}

impl Ground {
    pub fn new(library: Library, floor: Floor) -> Ground {
        Ground { terrain: TerrainSystem::new(), library, floor }
    }

    fn show(&self, terrain_cfg: Option<Terrain>) {
        let mut solid = self.floor.borrow_mut();
        let squares: Vec<SolidSquare> = self.terrain.solid().collect();
        let stamp = self.terrain.edit_stamp();
        let edits_changed = stamp != solid.edit_stamp;
        if edits_changed {
            solid.edits = self.terrain.edits_arc();
            solid.edit_stamp = stamp;
        }
        let cfg = terrain_cfg.or(solid.terrain);
        let cfg_changed = cfg != solid.terrain;
        let sq_changed = squares.len() != solid.squares.len()
            || squares.iter().zip(&solid.squares).any(|(a, b)| a.key != b.key || a.stamp != b.stamp);
        if edits_changed || cfg_changed || sq_changed || solid.entity != self.terrain.entity {
            solid.version = solid.version.wrapping_add(1);
        }
        solid.entity = self.terrain.entity;
        solid.squares = squares;
        solid.terrain = cfg;
        drop(solid);
        self.library.ground(|plan| {
            plan.entity = self.terrain.entity;
            plan.squares = self.terrain.seen().collect();
        });
    }
}

impl System for Ground {
    fn name(&self) -> &'static str {
        "terrain"
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        self.terrain.step(world, around);
        let cfg = rows::<Terrain>(world).1.first().copied();
        self.show(cfg);
    }

    fn save(&self) -> Vec<u8> {
        self.terrain.save()
    }

    fn load(&mut self, world: &World, bytes: &[u8]) -> Result<()> {
        let done = self.terrain.load(world, bytes);
        let cfg = rows::<Terrain>(world).1.first().copied();
        self.show(cfg);
        done
    }

    fn commands(&self) -> &'static [(&'static str, &'static str)] {
        &[("ground", "ground raise X,Z RADIUS METRES, flatten X,Z RADIUS HEIGHT, smooth X,Z RADIUS, paint LOOK X,Z RADIUS, road|river X,Z X,Z.. [WIDTH], clear X,Z RADIUS, plant KIND X,Z RADIUS, at X,Z")]
    }

    /// Changes are seen at once, also while time stands still.
    fn command(&mut self, world: &World, verb: &str, args: &[String], pool: &Pool) -> Option<Result<Said>> {
        let done = self.terrain.command(world, verb, args, pool)?;
        let cfg = rows::<Terrain>(world).1.first().copied();
        self.show(cfg);
        Some(done)
    }
}
