//! Ground without end in the running game: what is solid goes to physics, and what is in sight to the picture.
use crate::Result;
use aero_game::{Around, Said, System};
use aero_jobs::Pool;
use aero_math::Vec4;
use aero_render::{GrassPatchDraw, Library, PlantDraw};
use aero_script::components::{Place, Walker};
use aero_script::{row_of, rows, Terrain};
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
    shown_version: u64,
    shown_edit_stamp: u64,
}

impl Ground {
    pub fn new(library: Library, floor: Floor) -> Ground {
        Ground {
            terrain: TerrainSystem::new(),
            library,
            floor,
            shown_version: u64::MAX,
            shown_edit_stamp: u64::MAX,
        }
    }

    fn show(&mut self, terrain_cfg: Option<Terrain>) {
        let ver = self.terrain.version();
        let stamp = self.terrain.edit_stamp();
        let cfg_same = self.floor.borrow().terrain == terrain_cfg.or(self.floor.borrow().terrain);
        if ver == self.shown_version && stamp == self.shown_edit_stamp && cfg_same {
            return;
        }
        self.shown_version = ver;
        self.shown_edit_stamp = stamp;
        let mut solid = self.floor.borrow_mut();
        let squares: Vec<SolidSquare> = self.terrain.solid().collect();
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
            plan.kind = self.terrain.kind();
            plan.squares = self.terrain.seen().collect();
        });
        let kind = self.terrain.kind();
        let entity = self.terrain.entity;
        let items: Vec<PlantDraw> = self.terrain.plants().map(|p| PlantDraw {
            position: p.position,
            yaw: p.yaw,
            scale: p.scale,
            shape_name: p.shape_name(),
            wind_sway: match p.kind { 0..=2 => 1.0, 3 => 0.7, 6 => 1.4, _ => 0.0 },
            is_still: matches!(p.kind, 4 | 5),
        }).collect();
        let grass: Vec<GrassPatchDraw> = self.terrain.grass_patches().map(|g| GrassPatchDraw {
            corner: [g.corner.x, g.corner.y],
            span: g.span,
            min_y: g.min_y,
            max_y: g.max_y,
            density: g.density,
            seed: g.seed,
            pad: 0,
            heights: g.heights,
            pad2: [0.0; 3],
        }).collect();
        let booms: Vec<Vec4> = self.library.air(|air| {
            air.booms_now().map(|(at, power)| {
                let r = (aero_math::powf(power.max(0.1), 1.0 / 3.0) * 5.5).clamp(2.0, 30.0);
                Vec4::new(at.x, at.y, at.z, r)
            }).collect()
        });
        self.library.plants(|plan| {
            plan.entity = entity;
            plan.kind = kind;
            plan.version = ver;
            plan.items = items;
            plan.grass = grass;
            if !booms.is_empty() {
                plan.blasts = booms;
            }
        });
    }

    fn sync_walkers(&self, world: &World) {
        let mut walkers = Vec::new();
        for index in rows::<Walker>(world).0 {
            if let Some(place) = row_of::<Place>(world, *index) {
                walkers.push(Vec4::new(place.position.x, place.position.y, place.position.z, 1.3));
            }
        }
        self.library.plants(|plan| plan.walkers = walkers);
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
        self.sync_walkers(world);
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
