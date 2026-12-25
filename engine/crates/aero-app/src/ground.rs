//! Ground without end in the running game: what is solid goes to physics, and what is in sight to the picture.
use crate::Result;
use aero_game::{Around, Said, System};
use aero_jobs::Pool;
use aero_render::Library;
use aero_terrain::{SolidSquare, TerrainSystem};
use aero_world::{Entity, World};
use std::cell::RefCell;
use std::rc::Rc;

/// What things can stand on in this tick.
#[derive(Default)]
pub(crate) struct Solid {
    pub entity: Entity,
    pub squares: Vec<SolidSquare>,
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

    fn show(&self) {
        *self.floor.borrow_mut() = Solid { entity: self.terrain.entity, squares: self.terrain.solid().collect() };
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
        self.show();
    }

    fn save(&self) -> Vec<u8> {
        self.terrain.save()
    }

    fn load(&mut self, world: &World, bytes: &[u8]) -> Result<()> {
        let done = self.terrain.load(world, bytes);
        self.show();
        done
    }

    fn commands(&self) -> &'static [(&'static str, &'static str)] {
        &[("ground", "ground raise X,Z RADIUS METRES, flatten X,Z RADIUS HEIGHT, smooth X,Z RADIUS, paint LOOK X,Z RADIUS, road|river X,Z X,Z.. [WIDTH], at X,Z, undo")]
    }

    /// Changes are seen at once, also while time stands still.
    fn command(&mut self, world: &World, verb: &str, args: &[String], pool: &Pool) -> Option<Result<Said>> {
        let done = self.terrain.command(world, verb, args, pool)?;
        self.show();
        Some(done)
    }
}
