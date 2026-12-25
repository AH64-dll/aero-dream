//! Bridge connecting `aero_world` components (`Place`, `Body`, `Walker`, `Sky`) to `aero_physics`.
//!
//! ```
//! use aero_jobs::Pool;
//! use aero_mech::Mechanics;
//! use aero_script::components::engine_schemas;
//! use aero_world::{Value, World};
//! let mut world = World::new();
//! for s in engine_schemas() { world.define(s).unwrap(); }
//! let e = world.spawn(Some("crate"));
//! let pt = world.table_number("place").unwrap();
//! let bt = world.table_number("body").unwrap();
//! world.add(e, pt).unwrap();
//! world.add(e, bt).unwrap();
//! world.set(e, "place", "position", &Value::Vec3(aero_math::Vec3::new(0.0, 5.0, 0.0))).unwrap();
//! let mut mech = Mechanics::new();
//! mech.step(&mut world, &Pool::new(1), 1.0 / 60.0);
//! ```

mod mesh;
mod schema_map;
mod shape_build;
mod snapshot;
mod sync;
mod walker;
mod writeback;

pub use mesh::{MeshData, MeshSource, NoMeshes};

use aero_jobs::Pool;
use aero_math::{Quat, Ray, Vec3};
use aero_physics::{
    BodyId, CharacterController, CharacterSettings, ContactEventKind, QueryFilter, ShapeId,
    World as PhysWorld, WorldSettings,
};
use aero_script::abi::{RayAsk, RayHit};
use aero_world::{Entity, Event, Text, World};
use schema_map::{read_f32_w, SchemaOffsets};
use std::collections::BTreeMap;
use sync::NewBodyCmd;
use walker::WalkerWriteCmd;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ShapeKey {
    pub shape_kind: u32,
    pub model_text: u32,
    pub is_dynamic: bool,
    pub half_bits: [u32; 3],
    pub scale_bits: [u32; 3],
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct BodySlot {
    pub active: bool,
    pub entity_gen: u32,
    pub body_id: BodyId,
    pub last_pos_w: [u32; 3],
    pub last_rot_w: [u32; 4],
    pub last_world_pos_w: [u32; 3],
    pub last_world_rot_w: [u32; 4],
    pub last_scale_w: [u32; 3],
    pub last_parent: Entity,
    pub last_kind: u32,
    pub last_shape: u32,
    pub last_half_w: [u32; 3],
    pub last_vel_w: [u32; 3],
    pub last_spin_w: [u32; 3],
    pub last_density_w: u32,
    pub last_friction_w: u32,
    pub last_bounce_w: u32,
    pub last_gravity_w: u32,
    pub last_sensor: u32,
    pub last_upright: u32,
    pub last_model_text: u32,
    pub kin_moved_by_place: bool,
    pub seen: u32,
}

impl Default for BodySlot {
    fn default() -> Self {
        Self {
            active: false,
            entity_gen: 0,
            body_id: BodyId::INVALID,
            last_pos_w: [0; 3],
            last_rot_w: [0; 4],
            last_world_pos_w: [0; 3],
            last_world_rot_w: [0; 4],
            last_scale_w: [0; 3],
            last_parent: Entity::NONE,
            last_kind: 0,
            last_shape: 0,
            last_half_w: [0; 3],
            last_vel_w: [0; 3],
            last_spin_w: [0; 3],
            last_density_w: 0,
            last_friction_w: 0,
            last_bounce_w: 0,
            last_gravity_w: 0,
            last_sensor: 0,
            last_upright: 0,
            last_model_text: 0,
            kin_moved_by_place: false,
            seen: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct WalkerSlot {
    pub active: bool,
    pub entity_gen: u32,
    pub seen: u32,
    pub ctrl: CharacterController,
    pub last_pos_w: [u32; 3],
    pub last_vel_w: [u32; 3],
    pub last_jump_w: u32,
    pub last_grounded: u32,
}

impl Default for WalkerSlot {
    fn default() -> Self {
        Self {
            active: false,
            entity_gen: 0,
            seen: 0,
            ctrl: CharacterController::new(CharacterSettings::default(), Vec3::ZERO),
            last_pos_w: [0; 3],
            last_vel_w: [0; 3],
            last_jump_w: 0,
            last_grounded: 0,
        }
    }
}

/// Owns the 3D physics simulation synced against a `World`'s components.
pub struct Mechanics {
    pub(crate) phys: PhysWorld,
    pub(crate) meshes: Option<Box<dyn MeshSource>>,
    pub(crate) offsets: SchemaOffsets,
    pub(crate) last_place_ver: u64,
    pub(crate) last_body_ver: u64,
    pub(crate) last_walker_ver: u64,
    pub(crate) last_model_ver: u64,
    pub(crate) last_sky_ver: u64,
    pub(crate) has_synced: bool,
    pub(crate) scan_stamp: u32,
    pub(crate) last_gravity: f32,
    pub(crate) ev_hit: u32,
    pub(crate) ev_enter: u32,
    pub(crate) ev_leave: u32,
    pub(crate) body_slots: Vec<BodySlot>,
    pub(crate) walker_slots: Vec<WalkerSlot>,
    pub(crate) body_to_entity: Vec<Entity>,
    pub(crate) shape_cache: BTreeMap<ShapeKey, ShapeId>,
    pub(crate) kin_moving_indices: Vec<u32>,
    pub(crate) detach_queue: Vec<(u32, Vec3, Quat, Vec3)>,
    pub(crate) new_body_queue: Vec<NewBodyCmd>,
    pub(crate) walker_step_queue: Vec<WalkerWriteCmd>,
}

impl Default for Mechanics {
    fn default() -> Self {
        Self::new()
    }
}

impl Mechanics {
    /// Creates an empty physics bridge using unit boxes when meshes are missing.
    pub fn new() -> Self {
        Self {
            phys: PhysWorld::new(WorldSettings::default()),
            meshes: None,
            offsets: SchemaOffsets::default(),
            last_place_ver: u64::MAX,
            last_body_ver: u64::MAX,
            last_walker_ver: u64::MAX,
            last_model_ver: u64::MAX,
            last_sky_ver: u64::MAX,
            has_synced: false,
            scan_stamp: 0,
            last_gravity: 9.81,
            ev_hit: 0,
            ev_enter: 0,
            ev_leave: 0,
            body_slots: Vec::new(),
            walker_slots: Vec::new(),
            body_to_entity: Vec::new(),
            shape_cache: BTreeMap::new(),
            kin_moving_indices: Vec::new(),
            detach_queue: Vec::new(),
            new_body_queue: Vec::new(),
            walker_step_queue: Vec::new(),
        }
    }

    /// Creates a physics bridge backed by `meshes` for `Body.shape` 0, 5, and 6.
    pub fn with_meshes(meshes: Box<dyn MeshSource>) -> Self {
        let mut m = Self::new();
        m.meshes = Some(meshes);
        m
    }

    /// Replaces the mesh source used when newly created or rebuilt bodies need geometry.
    pub fn set_meshes(&mut self, meshes: Option<Box<dyn MeshSource>>) {
        self.meshes = meshes;
    }

    /// Syncs world changes, steps physics by `dt`, writes transforms back, and emits events.
    pub fn step(&mut self, world: &mut World, pool: &Pool, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        if !self.offsets.is_valid(world) {
            self.offsets.resolve(world);
            self.has_synced = false;
        }
        let Some(po) = self.offsets.place else { return };

        // Read gravity from `Sky.gravity` if present, else 9.81 m/s^2.
        let mut gravity = 9.81f32;
        if let Some(so) = self.offsets.sky {
            let st = &world.tables()[so.table];
            if st.version != self.last_sky_ver || !self.has_synced {
                if !st.is_empty() {
                    let g = read_f32_w(st.words(), 0, so.gravity);
                    if g.is_finite() {
                        gravity = g.clamp(-100.0, 100.0);
                    }
                }
                self.last_sky_ver = st.version;
                self.last_gravity = gravity;
            } else {
                gravity = self.last_gravity;
            }
        }
        self.phys.settings.gravity = Vec3::new(0.0, -gravity, 0.0);

        let place_ver = world.tables()[po.table].version;
        let body_ver = self.offsets.body.map(|bo| world.tables()[bo.table].version).unwrap_or(0);
        let walker_ver = self.offsets.walker.map(|wo| world.tables()[wo.table].version).unwrap_or(0);
        let model_ver = self.offsets.model.map(|mo| world.tables()[mo.table].version).unwrap_or(0);
        let need_body_sync = !self.has_synced
            || place_ver != self.last_place_ver
            || body_ver != self.last_body_ver
            || model_ver != self.last_model_ver;
        let has_walkers = self
            .offsets
            .walker
            .map(|wo| !world.tables()[wo.table].is_empty())
            .unwrap_or(false)
            || walker_ver != self.last_walker_ver;

        // Stop kinematic bodies driven by `Place.position` when scripts stop moving them.
        if !need_body_sync && !self.kin_moving_indices.is_empty() {
            self.stop_idle_kinematics();
        }

        if need_body_sync || has_walkers {
            self.scan_stamp = self.scan_stamp.wrapping_add(1);
            if self.scan_stamp == 0 {
                self.scan_stamp = 1;
                for s in &mut self.body_slots { s.seen = 0; }
                for s in &mut self.walker_slots { s.seen = 0; }
            }
        }

        if let Some(bo) = self.offsets.body {
            if need_body_sync {
                self.sync_bodies_from_world(world, po, bo, self.offsets.model, dt);
            }
        }

        self.phys.step(pool, dt);

        if let Some(bo) = self.offsets.body {
            self.write_bodies_to_world(world, po, bo);
        }

        if let Some(wo) = self.offsets.walker {
            if has_walkers {
                self.step_walkers(world, po, wo, dt, gravity);
            }
        }

        // Forward canonical physics events (`hit`, `enter`, `leave`) to `World::events`.
        if !self.phys.events.is_empty() {
            if self.ev_hit == 0 {
                self.ev_hit = world.texts.put("hit").0;
                self.ev_enter = world.texts.put("enter").0;
                self.ev_leave = world.texts.put("leave").0;
            }
            for ev in &self.phys.events {
                let ea = self.body_to_entity.get(ev.a.index as usize).copied().unwrap_or(Entity::NONE);
                let eb = self.body_to_entity.get(ev.b.index as usize).copied().unwrap_or(Entity::NONE);
                if ea.is_none() || eb.is_none() {
                    continue;
                }
                let kind = match (ev.is_sensor, ev.kind) {
                    (false, ContactEventKind::Hit) => Text(self.ev_hit),
                    (true, ContactEventKind::Begin) => Text(self.ev_enter),
                    (true, ContactEventKind::End) => Text(self.ev_leave),
                    _ => continue,
                };
                let value = if ev.kind == ContactEventKind::End { 0.0 } else { ev.speed };
                world.events.send(Event { kind, source: ea, target: eb, value, at: ev.point });
            }
        }

        // Record post-writeback versions so engine writes never masquerade as script edits.
        self.last_place_ver = world.tables()[po.table].version;
        if let Some(bo) = self.offsets.body {
            self.last_body_ver = world.tables()[bo.table].version;
        }
        if let Some(wo) = self.offsets.walker {
            self.last_walker_ver = world.tables()[wo.table].version;
        }
        if let Some(mo) = self.offsets.model {
            self.last_model_ver = world.tables()[mo.table].version;
        }
        self.has_synced = true;
    }

    /// Casts a ray against bodies as they stood after the last `step` (no `&World` needed).
    pub fn ray(&self, ask: &RayAsk) -> Option<RayHit> {
        if !ask.from.is_finite()
            || !ask.direction.is_finite()
            || !ask.reach.is_finite()
            || ask.reach < 0.0
        {
            return None;
        }
        let mut filter = QueryFilter::default();
        if !ask.ignore.is_none() {
            if let Some(slot) = self.body_slots.get(ask.ignore.index as usize) {
                if slot.active && slot.entity_gen == ask.ignore.generation {
                    filter.ignore_body = slot.body_id;
                }
            }
        }
        let ray = Ray { origin: ask.from, direction: ask.direction };
        let hit = self.phys.raycast(&ray, ask.reach, &filter)?;
        let entity = self.body_to_entity.get(hit.body.index as usize).copied().unwrap_or(Entity::NONE);
        if entity.is_none() {
            return None;
        }
        Some(RayHit { entity, point: hit.point, normal: hit.normal, distance: hit.t })
    }

    /// Serializes the complete physics and world-sync state with a checksum.
    pub fn save(&self) -> Vec<u8> {
        snapshot::save_mech(self)
    }

    /// Restores saved state atomically; failed restores leave `self` untouched.
    pub fn load(&mut self, world: &World, bytes: &[u8]) -> Result<(), String> {
        snapshot::load_mech(self, world, bytes)
    }
}

#[cfg(test)]
mod tests;
