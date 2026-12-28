//! Flat-world (2D XY) bridge connecting `aero_world` to `aero_physics2d`.
//!
//! Activates automatically when a world contains a `FlatWorld { enabled: 1 }` component
//! (typically on entity `"sky"`) OR an entity named `"sky"` carrying `Camera { flat > 0.0 }`.
//! Call `Mechanics2D::always_flat()` to force flat simulation without a marker entity.
//!
//! ```
//! use aero_jobs::Pool;
//! use aero_mech2d::{mech2d_schemas, FlatWorld, Mechanics2D};
//! use aero_script::components::engine_schemas;
//! use aero_world::{Value, World};
//! let mut w = World::new();
//! for s in engine_schemas() { w.define(s).unwrap(); }
//! for s in mech2d_schemas() { w.define(s).unwrap(); }
//! let sky = w.spawn(Some("sky"));
//! let ft = w.table_number("flat_world").unwrap();
//! w.add(sky, ft).unwrap();
//! let mut m = Mechanics2D::new();
//! m.step(&mut w, &Pool::new(1), 1.0 / 60.0);
//! ```

mod components;
mod joints;
mod schema_map;
mod snapshot;
mod sync;
mod tilemap;
mod walker;

pub use components::{
    mech2d_schemas, Conveyor2D, FlatWorld, JointLink2D, Ladder, OneWayPlatform, TileMap2D,
    WalkerExtra2D,
};
pub use schema_map::is_flat_world;

use aero_jobs::Pool;
use aero_math::{Vec2, Vec3};
use aero_physics2d::{
    BodyId2D, ContactEventKind2D, PlatformerController2D, PlatformerSettings2D, QueryFilter2D,
    ShapeId2D, World2D, WorldSettings2D,
};
use aero_script::abi::{RayAsk, RayHit};
use aero_script::Component;
use aero_world::{Entity, Event, Text, World};
use schema_map::{read_f32, SchemaOffsets2D};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ShapeKey2D {
    pub shape_kind: u32,
    pub half_bits: [u32; 2],
    pub scale_bits: [u32; 2],
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct BodySlot2D {
    pub active: bool,
    pub entity_gen: u32,
    pub body_id: BodyId2D,
    pub last_pos_w: [u32; 2],
    pub last_angle_w: u32,
    pub last_rot_w: [u32; 4],
    pub last_z_w: u32,
    pub last_scale_w: [u32; 2],
    pub last_kind: u32,
    pub last_shape: u32,
    pub last_half_w: [u32; 2],
    pub last_vel_w: [u32; 2],
    pub last_spin_w: u32,
    pub last_density_w: u32,
    pub last_friction_w: u32,
    pub last_bounce_w: u32,
    pub last_gravity_w: u32,
    pub last_surf_w: u32,
    pub last_sensor: u32,
    pub last_upright: u32,
    pub kin_moved_by_place: bool,
    pub seen: u32,
}

impl Default for BodySlot2D {
    fn default() -> Self {
        Self {
            active: false, entity_gen: 0, body_id: BodyId2D::INVALID,
            last_pos_w: [0; 2], last_angle_w: 0, last_rot_w: [0; 4], last_z_w: 0,
            last_scale_w: [0; 2], last_kind: 0, last_shape: 0, last_half_w: [0; 2],
            last_vel_w: [0; 2], last_spin_w: 0, last_density_w: 0,
            last_friction_w: 0, last_bounce_w: 0, last_gravity_w: 0, last_surf_w: 0,
            last_sensor: 0, last_upright: 0, kin_moved_by_place: false, seen: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct WalkerSlot2D {
    pub active: bool,
    pub entity_gen: u32,
    pub seen: u32,
    pub ctrl: PlatformerController2D,
    pub last_pos_w: [u32; 2],
    pub last_z_w: u32,
    pub last_vel_w: [u32; 2],
    pub last_grounded: u32,
    pub sensors: Vec<Entity>,
}

impl Default for WalkerSlot2D {
    fn default() -> Self {
        Self {
            active: false, entity_gen: 0, seen: 0,
            ctrl: PlatformerController2D::new(PlatformerSettings2D::default(), Vec2::ZERO),
            last_pos_w: [0; 2], last_z_w: 0, last_vel_w: [0; 2], last_grounded: 0,
            sensors: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct OneWaySlot {
    pub entity: Entity,
    pub body_id: BodyId2D,
    pub half_w: f32,
    pub seen: u32,
}

/// Owns the 2D XY physics simulation synced against a flat `World`.
pub struct Mechanics2D {
    pub(crate) phys: World2D,
    pub(crate) force_flat: bool,
    pub(crate) offsets: SchemaOffsets2D,
    pub(crate) has_synced: bool,
    pub(crate) scan_stamp: u32,
    pub(crate) last_gravity: f32,
    pub(crate) last_place_ver: u64,
    pub(crate) last_body_ver: u64,
    pub(crate) last_walker_ver: u64,
    pub(crate) last_sky_ver: u64,
    pub(crate) ev_hit: u32,
    pub(crate) ev_enter: u32,
    pub(crate) ev_leave: u32,
    pub(crate) body_slots: Vec<BodySlot2D>,
    pub(crate) walker_slots: Vec<WalkerSlot2D>,
    pub(crate) body_to_entity: Vec<Entity>,
    pub(crate) shape_cache: BTreeMap<ShapeKey2D, ShapeId2D>,
    pub(crate) one_way_slots: Vec<OneWaySlot>,
    pub(crate) tile_data: BTreeMap<Entity, tilemap::TileMapData>,
    /// The texts that some of them were read from.
    pub(crate) tile_texts: BTreeMap<Entity, tilemap::TileTexts>,
    pub(crate) tile_slots: Vec<tilemap::TileMapSlot>,
    pub(crate) joint_slots: Vec<joints::JointSlot2D>,
    pub(crate) kin_moving: Vec<u32>,
    /// Dynamic 2D body indices written while awake last tick (for zeroing velocity on sleep).
    pub(crate) prev_awake: Vec<u32>,
    /// Live `body sensor=1` count and whether any walker overlaps a sensor (O(1) idle skip).
    pub(crate) sensor_count: usize,
    pub(crate) has_walker_sensors: bool,
}

impl Default for Mechanics2D {
    fn default() -> Self { Self::new() }
}

impl Mechanics2D {
    /// Creates a flat-world bridge that activates only when `is_flat_world(world)` holds.
    pub fn new() -> Self {
        Self {
            phys: World2D::new(WorldSettings2D::default()),
            force_flat: false,
            offsets: SchemaOffsets2D::default(),
            has_synced: false,
            scan_stamp: 0,
            last_gravity: 9.81,
            ev_hit: 0, ev_enter: 0, ev_leave: 0,
            last_place_ver: u64::MAX, last_body_ver: u64::MAX,
            last_walker_ver: u64::MAX, last_sky_ver: u64::MAX,
            body_slots: Vec::new(), walker_slots: Vec::new(),
            body_to_entity: Vec::new(), shape_cache: BTreeMap::new(),
            one_way_slots: Vec::new(), tile_data: BTreeMap::new(), tile_texts: BTreeMap::new(),
            tile_slots: Vec::new(), joint_slots: Vec::new(),
            kin_moving: Vec::new(),
            prev_awake: Vec::new(),
            sensor_count: 0,
            has_walker_sensors: false,
        }
    }

    /// Creates a bridge that always simulates XY physics even without a `sky` flat marker.
    pub fn always_flat() -> Self {
        let mut m = Self::new();
        m.force_flat = true;
        m
    }

    /// Syncs world changes, steps 2D physics by `dt`, writes back XY + Z-angle, and emits events.
    pub fn step(&mut self, world: &mut World, pool: &Pool, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 { return; }
        if !self.force_flat && !is_flat_world(world) { return; }
        if !self.offsets.is_valid(world) {
            self.offsets.resolve(world);
            self.has_synced = false;
        }
        let Some(po) = self.offsets.place else { return };

        let mut gravity = self.last_gravity;
        if let Some((ft, _)) = self.offsets.flat_table {
            let t = &world.tables()[ft];
            if !t.is_empty() {
                if let Some(f) = t.schema().fields.iter().find(|f| f.name == "gravity") {
                    let g = read_f32(t.words(), 0, f.offset as usize / 4);
                    if g.is_finite() { gravity = g.clamp(-100.0, 100.0); }
                }
            }
        } else if let Some((st, goff)) = self.offsets.sky_table {
            let t = &world.tables()[st];
            if t.version != self.last_sky_ver || !self.has_synced {
                if !t.is_empty() {
                    let g = read_f32(t.words(), 0, goff);
                    if g.is_finite() { gravity = g.clamp(-100.0, 100.0); }
                }
                self.last_sky_ver = t.version;
            }
        }
        self.last_gravity = gravity;
        self.phys.settings.gravity = Vec2::new(0.0, -gravity);

        let place_ver = world.tables()[po.table].version;
        let body_ver = self.offsets.body.map(|bo| world.tables()[bo.table].version).unwrap_or(0);
        let conv_dirty = world.table(Conveyor2D::NAME).map(|t| !t.is_empty()).unwrap_or(false);
        let need_body_sync = !self.has_synced
            || place_ver != self.last_place_ver
            || body_ver != self.last_body_ver
            || conv_dirty;
        let walker_ver = self.offsets.walker.map(|wo| world.tables()[wo.table].version).unwrap_or(0);
        let has_walkers = self.offsets.walker
            .map(|wo| !world.tables()[wo.table].is_empty())
            .unwrap_or(false)
            || walker_ver != self.last_walker_ver;

        if !need_body_sync && !self.kin_moving.is_empty() {
            self.stop_idle_kinematics();
        }
        self.scan_stamp = self.scan_stamp.wrapping_add(1);
        if self.scan_stamp == 0 {
            self.scan_stamp = 1;
            for s in &mut self.body_slots { s.seen = 0; }
            for s in &mut self.walker_slots { s.seen = 0; }
        }
        let stamp = self.scan_stamp;

        if let Some(bo) = self.offsets.body {
            if need_body_sync {
                self.sync_bodies(world, po, bo, dt, stamp);
            }
        }
        self.sync_one_way(world, stamp);
        self.sync_tile_maps(world, stamp);
        self.sync_joints(world, stamp);

        self.phys.step(pool, dt);

        if let Some(bo) = self.offsets.body {
            self.write_bodies(world, po, bo);
        }
        if let Some(wo) = self.offsets.walker {
            if has_walkers {
                self.step_walkers(world, po, wo, dt, gravity, stamp);
            }
        }

        if !self.phys.events.is_empty() {
            if self.ev_hit == 0 {
                self.ev_hit = world.texts.put("hit").0;
                self.ev_enter = world.texts.put("enter").0;
                self.ev_leave = world.texts.put("leave").0;
            }
            for ev in &self.phys.events {
                let ea = self.body_to_entity.get(ev.a.index as usize).copied().unwrap_or(Entity::NONE);
                let eb = self.body_to_entity.get(ev.b.index as usize).copied().unwrap_or(Entity::NONE);
                if ea.is_none() || eb.is_none() { continue; }
                let kind = match (ev.is_sensor, ev.kind) {
                    (false, ContactEventKind2D::Hit) => Text(self.ev_hit),
                    (true, ContactEventKind2D::Begin) => Text(self.ev_enter),
                    (true, ContactEventKind2D::End) => Text(self.ev_leave),
                    _ => continue,
                };
                let value = if ev.kind == ContactEventKind2D::End { 0.0 } else { ev.speed };
                let at = Vec3::new(ev.point.x, ev.point.y, 0.0);
                let (mut src, mut tgt) = (ea, eb);
                if ev.is_sensor {
                    let sa = if self.phys.is_valid(ev.a) {
                        self.phys.is_slot_sensor(ev.a.index as usize)
                    } else {
                        self.body_slots.get(ea.index as usize).is_some_and(|s| s.last_sensor != 0)
                    };
                    let sb = if self.phys.is_valid(ev.b) {
                        self.phys.is_slot_sensor(ev.b.index as usize)
                    } else {
                        self.body_slots.get(eb.index as usize).is_some_and(|s| s.last_sensor != 0)
                    };
                    if sb && !sa {
                        std::mem::swap(&mut src, &mut tgt);
                    }
                }
                world.events.send(Event { kind, source: src, target: tgt, value, at });
            }
        }

        self.last_place_ver = world.tables()[po.table].version;
        if let Some(bo) = self.offsets.body {
            self.last_body_ver = world.tables()[bo.table].version;
        }
        if let Some(wo) = self.offsets.walker {
            self.last_walker_ver = world.tables()[wo.table].version;
        }
        self.has_synced = true;
    }

    /// Casts a 2D XY ray against bodies as they stood after the last `step`.
    pub fn ray(&self, ask: &RayAsk) -> Option<RayHit> {
        if !ask.from.is_finite() || !ask.direction.is_finite()
            || !ask.reach.is_finite() || ask.reach < 0.0
        {
            return None;
        }
        let dir = Vec2::new(ask.direction.x, ask.direction.y);
        if dir.length_squared() < 1e-12 { return None; }
        let mut filter = QueryFilter2D::default();
        if !ask.ignore.is_none() {
            if let Some(s) = self.body_slots.get(ask.ignore.index as usize) {
                if s.active && s.entity_gen == ask.ignore.generation {
                    filter.ignore_body = s.body_id;
                }
            }
        }
        let hit = self.phys.raycast(Vec2::new(ask.from.x, ask.from.y), dir, ask.reach, &filter)?;
        let entity = self.body_to_entity.get(hit.body.index as usize).copied().unwrap_or(Entity::NONE);
        if entity.is_none() { return None; }
        Some(RayHit {
            entity,
            point: Vec3::new(hit.point.x, hit.point.y, ask.from.z),
            normal: Vec3::new(hit.normal.x, hit.normal.y, 0.0),
            distance: hit.t,
        })
    }

    pub fn save(&self) -> Vec<u8> { snapshot::save_mech2d(self) }
    pub fn load(&mut self, world: &World, bytes: &[u8]) -> Result<(), String> {
        snapshot::load_mech2d(self, world, bytes)
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_more;
