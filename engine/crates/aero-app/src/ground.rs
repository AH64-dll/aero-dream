//! Ground without end in the running game: solid squares to physics, visible squares, grass,
//! horizon forest impostors, and decaying blast flattening to the renderer.
use crate::Result;
use aero_game::{Around, Said, System};
use aero_jobs::Pool;
use aero_math::{Vec3, Vec4};
use aero_mech::SolidProp;
use aero_render::{GrassPatchDraw, ImpostorTreeDraw, Library, PlantDraw};
use aero_script::components::{Place, Walker};
use aero_script::{row_of, rows, Terrain};
use aero_terrain::{SolidSquare, TerrainEdit, TerrainSystem};
use aero_world::{Entity, World};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

/// Seconds a blast takes to release flattened grass back upright.
const BLAST_FADE_SECS: f32 = 6.0;
const MAX_ACTIVE_BLASTS: usize = 8;

/// What things can stand on in this tick.
#[derive(Default)]
pub(crate) struct Solid {
    pub entity: Entity,
    pub squares: Vec<SolidSquare>,
    /// Trees and boulders, for each square that is solid.
    pub plants: Vec<([i32; 2], u64, Vec<SolidProp>)>,
    pub terrain: Option<Terrain>,
    pub edits: Arc<Vec<TerrainEdit>>,
    pub edit_stamp: u64,
}

pub(crate) type Floor = Rc<RefCell<Solid>>;

/// Active grass-flattening blast `(world_pos, initial_radius, remaining_seconds)`.
struct ActiveBlast {
    pos: Vec3,
    radius: f32,
    left: f32,
}

pub(crate) struct Ground {
    terrain: TerrainSystem,
    library: Library,
    floor: Floor,
    shown_version: u64,
    shown_edit_stamp: u64,
    blasts: Vec<ActiveBlast>,
}

impl Ground {
    pub fn new(library: Library, floor: Floor) -> Ground {
        Ground {
            terrain: TerrainSystem::new(),
            library,
            floor,
            shown_version: u64::MAX,
            shown_edit_stamp: u64::MAX,
            blasts: Vec::new(),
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
        let sq_changed = squares.len() != solid.squares.len()
            || squares.iter().zip(&solid.squares).any(|(a, b)| a.key != b.key || a.stamp != b.stamp);
        solid.entity = self.terrain.entity;
        if sq_changed || edits_changed || solid.plants.len() != self.terrain.whole_squares() {
            solid.plants = self.terrain.solid_plants().map(|(key, stamp, all)| {
                ([key.x, key.z], stamp, all.iter().map(|t| SolidProp::new(t.position, t.radius, t.height, t.is_tree)).collect())
            }).collect();
        }
        solid.squares = squares;
        solid.terrain = cfg;
        drop(solid);
        let kind = self.terrain.kind();
        let (max_height, reach) = (self.terrain.max_height(), self.terrain.reach());
        let simple = self.terrain.style_simple();
        let entity = self.terrain.entity;
        self.library.ground(|plan| {
            plan.entity = entity;
            plan.kind = kind;
            plan.max_height = max_height;
            plan.reach = reach;
            plan.squares = self.terrain.seen().collect();
        });
        let items: Vec<PlantDraw> = self.terrain.plants().map(|p| PlantDraw {
            position: p.position,
            yaw: p.yaw,
            scale: p.scale,
            shape_name: p.shape_name(),
            wind_sway: match p.kind { 0..=2 | 7..=9 => 1.0, 3 => 0.7, 6 => 1.4, _ => 0.0 },
            is_still: matches!(p.kind, 4 | 5),
        }).collect();
        let impostors: Vec<ImpostorTreeDraw> = self.terrain.impostors().map(|t| ImpostorTreeDraw {
            x: t.x, y: t.y, z: t.z, packed: t.packed,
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
            path_mask: g.path_mask,
        }).collect();
        self.library.plants(|plan| {
            plan.entity = entity;
            plan.kind = kind;
            plan.style_simple = simple;
            plan.version = ver;
            plan.items = items;
            plan.impostors = impostors;
            plan.impostor_version = ver;
            plan.grass = grass;
        });
    }

    fn sync_walkers_and_blasts(&mut self, world: &World, dt: f32) {
        let mut walkers = Vec::new();
        for index in rows::<Walker>(world).0 {
            if let Some(place) = row_of::<Place>(world, *index) {
                walkers.push(Vec4::new(place.position.x, place.position.y, place.position.z, 1.3));
            }
        }
        // Decay existing blasts smoothly over BLAST_FADE_SECS and capture any new booms from air.
        let step_dt = dt.clamp(0.0, 0.25);
        for b in &mut self.blasts {
            b.left -= step_dt;
        }
        self.blasts.retain(|b| b.left > 0.0);
        let new_booms: Vec<(Vec3, f32)> = self.library.air(|air| {
            air.booms_now().map(|(at, power)| {
                let r = (aero_math::powf(power.max(0.1), 1.0 / 3.0) * 5.5).clamp(2.0, 30.0);
                (at, r)
            }).collect()
        });
        for (pos, radius) in new_booms {
            if self.blasts.len() >= MAX_ACTIVE_BLASTS {
                self.blasts.remove(0);
            }
            self.blasts.push(ActiveBlast { pos, radius, left: BLAST_FADE_SECS });
        }
        let blasts_out: Vec<Vec4> = self.blasts.iter().map(|b| {
            let t = (b.left / BLAST_FADE_SECS).clamp(0.0, 1.0);
            // Smooth spring-back curve keeps blasts visibly flattened then gently recovers.
            let k = t * t * (3.0 - 2.0 * t);
            Vec4::new(b.pos.x, b.pos.y, b.pos.z, b.radius * k)
        }).collect();
        self.library.plants(|plan| {
            plan.walkers = walkers;
            plan.blasts = blasts_out;
        });
    }
}

impl System for Ground {
    fn name(&self) -> &'static str { "terrain" }

    fn step(&mut self, world: &mut World, around: &Around) {
        self.terrain.step(world, around);
        let cfg = rows::<Terrain>(world).1.first().copied();
        self.show(cfg);
        self.sync_walkers_and_blasts(world, around.dt);
    }

    fn catch_up(&mut self, world: &mut World, around: &Around) {
        self.terrain.catch_up(world, around);
        self.show(rows::<Terrain>(world).1.first().copied());
    }

    fn save(&self) -> Vec<u8> { self.terrain.save() }

    fn load(&mut self, world: &World, bytes: &[u8]) -> Result<()> {
        self.blasts.clear();
        let done = self.terrain.load(world, bytes);
        let cfg = rows::<Terrain>(world).1.first().copied();
        self.show(cfg);
        done
    }

    fn commands(&self) -> &'static [(&'static str, &'static str)] {
        &[("ground", "ground raise X,Z RADIUS METRES, flatten X,Z RADIUS HEIGHT, slope X,Y,Z X,Y,Z RADIUS (from one height to another, level before and after: beaches, ramps), smooth X,Z RADIUS, paint LOOK X,Z RADIUS, road|river X,Z X,Z.. [WIDTH], clear X,Z RADIUS, plant KIND X,Z RADIUS, at X,Z, sample X,Z ... (JSON terrain heights, normals and material)")]
    }

    fn command(&mut self, world: &World, verb: &str, args: &[String], pool: &Pool) -> Option<Result<Said>> {
        let done = self.terrain.command(world, verb, args, pool)?;
        let cfg = rows::<Terrain>(world).1.first().copied();
        self.show(cfg);
        Some(done)
    }
}
