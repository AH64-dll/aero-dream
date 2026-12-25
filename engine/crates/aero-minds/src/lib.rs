//! Navigation, perception, and text-driven behaviour trees for `aero_world` entities.
//!
//! ```
//! use aero_jobs::Pool;
//! use aero_minds::{minds_schemas, Minds};
//! use aero_script::components::engine_schemas;
//! use aero_world::World;
//! let mut w = World::new();
//! for s in engine_schemas() { w.define(s).unwrap(); }
//! for s in minds_schemas() { w.define(s).unwrap(); }
//! let mut minds = Minds::new();
//! minds.step(&mut w, &Pool::new(1), 1.0 / 60.0);
//! ```

mod bt_text;
mod components;
mod crowd;
mod mind;
mod nav_builder;
mod nav_solid;
mod senses;
mod snapshot;

pub use bt_text::{parse_bt_text, CompiledBt};
pub use components::{minds_schemas, Ears, Eyes, Goal, Mind, NavDoor, NavJump, Noise, SenseTag};
pub use crowd::{STATE_ARRIVED, STATE_IDLE, STATE_LINK, STATE_MOVING, STATE_STUCK};

pub use nav_solid::{Solid, Solids};

use aero_jobs::Pool;
use aero_math::Vec3;
use aero_nav::{NavConfig, NavMesh, OrcaAgent, OrcaObstacle, OrcaSim};
use aero_world::{Entity, World};
use std::collections::BTreeMap;

/// Whether the first can see the second along this line.
pub type Sight<'a> = &'a dyn Fn(Entity, Entity, Vec3, Vec3) -> bool;

/// Owns background-budgeted navmesh tiles, crowd steering, senses, and behaviour trees.
pub struct Minds {
    pub nav: NavMesh,
    pub nav_cfg: NavConfig,
    /// Deterministic number of dirty navmesh tiles built per tick.
    pub tiles_per_tick: usize,
    /// Max fresh path queries issued per tick to cap CPU spikes.
    pub max_repaths_per_tick: usize,
    pub rebuilt_tiles_total: usize,

    pub(crate) orca: OrcaSim,
    pub(crate) orca_buf: Vec<OrcaAgent>,
    pub(crate) obs_buf: Vec<OrcaObstacle>,
    pub(crate) obs_cache_version: u64,
    pub(crate) nav_initialized: bool,
    pub(crate) last_nav_place_ver: u64,
    pub(crate) last_nav_body_ver: u64,
    pub(crate) nav_version: u64,
    pub(crate) scan_stamp: u32,
    pub(crate) static_boxes: Vec<nav_builder::StaticBox>,
    /// Of those static boxes that aren't boxes. By entity.
    pub(crate) grounds: BTreeMap<u32, nav_solid::Ground>,
    /// A saved game doesn't have them, so they are made once more.
    pub(crate) lost_grounds: bool,
    /// Where shapes come from. Without it, everything is as large as its body says, or a metre.
    pub solids: Option<Solids>,
    pub(crate) tile_sigs: BTreeMap<(i32, i32), u64>,
    pub(crate) dirty_tiles: Vec<(i32, i32)>,
    pub(crate) link_slots: Vec<nav_builder::NavLinkSlot>,
    pub(crate) goal_slots: Vec<crowd::GoalSlot>,
    pub(crate) goal_slot_map: Vec<u32>,
    pub(crate) eye_slots: Vec<senses::EyeSlot>,
    pub(crate) ear_slots: Vec<senses::EarSlot>,
    pub(crate) noise_triggers: BTreeMap<Entity, u32>,
    pub(crate) queued_sounds: Vec<(Entity, Vec3, f32, f32, u16)>,
    pub(crate) mind_slots: Vec<mind::MindSlot>,
    pub(crate) ev_sees: u32,
    pub(crate) ev_loses: u32,
    pub(crate) ev_hears: u32,
    pub(crate) ev_arrived: u32,
    pub(crate) ev_stuck: u32,
}

impl Default for Minds {
    fn default() -> Self { Self::new() }
}

impl Minds {
    pub fn new() -> Self {
        let cfg = nav_builder::default_nav_config();
        let tw = cfg.tile_cells as f32 * cfg.cell_size;
        Self {
            nav: NavMesh::new(tw, cfg.max_climb),
            nav_cfg: cfg,
            tiles_per_tick: 2,
            max_repaths_per_tick: 128,
            rebuilt_tiles_total: 0,
            orca: OrcaSim::new(3.0, 1.5),
            orca_buf: Vec::new(),
            obs_buf: Vec::new(),
            obs_cache_version: u64::MAX,
            nav_initialized: false,
            last_nav_place_ver: u64::MAX,
            last_nav_body_ver: u64::MAX,
            nav_version: 0,
            scan_stamp: 0,
            static_boxes: Vec::new(),
            grounds: BTreeMap::new(),
            lost_grounds: false,
            solids: None,
            tile_sigs: BTreeMap::new(),
            dirty_tiles: Vec::new(),
            link_slots: Vec::new(),
            goal_slots: Vec::new(),
            goal_slot_map: Vec::new(),
            eye_slots: Vec::new(),
            ear_slots: Vec::new(),
            noise_triggers: BTreeMap::new(),
            queued_sounds: Vec::new(),
            mind_slots: Vec::new(),
            ev_sees: 0, ev_loses: 0, ev_hears: 0, ev_arrived: 0, ev_stuck: 0,
        }
    }

    /// Number of dirty navmesh tiles waiting to rebuild.
    pub fn pending_tiles(&self) -> usize {
        self.dirty_tiles.len()
    }

    /// Rebuilds every pending dirty navmesh tile immediately (deterministic across thread counts).
    pub fn flush_nav(&mut self, world: &World, pool: &Pool) {
        self.update_nav(world, pool, usize::MAX);
    }

    /// Steps tile navmesh builds, links, senses, behaviour trees, and parallel crowd steering.
    pub fn step(&mut self, world: &mut World, pool: &Pool, dt: f32) {
        self.step_with(world, pool, dt, None)
    }

    /// With a better test of what blocks sight than boxes around still things.
    pub fn step_with(&mut self, world: &mut World, pool: &Pool, dt: f32, sight: Option<Sight>) {
        if !dt.is_finite() || dt <= 0.0 { return; }
        self.scan_stamp = self.scan_stamp.wrapping_add(1);
        if self.scan_stamp == 0 {
            self.scan_stamp = 1;
            for s in &mut self.link_slots { s.seen = 0; }
            for s in &mut self.goal_slots { s.seen = 0; }
            for s in &mut self.eye_slots { s.seen = 0; }
            for s in &mut self.ear_slots { s.seen = 0; }
            for s in &mut self.mind_slots { s.seen = 0; }
        }
        let stamp = self.scan_stamp;
        self.update_nav(world, pool, self.tiles_per_tick);
        self.sync_nav_links(world, stamp);
        self.step_senses(world, dt, stamp, sight);
        self.step_minds(world, dt, stamp);
        self.step_goals(world, pool, dt, stamp);
    }

    pub fn save(&self) -> Vec<u8> { snapshot::save_minds(self) }
    pub fn load(&mut self, world: &World, bytes: &[u8]) -> Result<(), String> {
        snapshot::load_minds(self, world, bytes)
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_more;
