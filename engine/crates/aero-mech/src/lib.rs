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

mod components;
mod deform;
pub use deform::{Fallen, FigureNow};
mod extras;
mod ground;
mod inertia;
mod ground_props;
mod joints;
mod mesh;
mod place_cache;
mod powers;
mod rising;
mod rubble;
mod rubble_blast;
mod rubble_ground;
mod rubble_mesh;
mod rubble_tip;
mod schema_map;
mod shape_build;
mod simpler;
mod soft;
mod solids_near;
mod snapshot;
mod snapshot_extra;
mod sync;
mod walker;
mod water;
mod writeback;

pub use solids_near::{SolidKind, SolidNear, StillNow, StillSolids};
pub use aero_physics::{BeastBuild, Build, Frame, BEAST_BODIES, Cut, Pattern, PatternKind, Ragdoll, RagdollBone};
pub use components::{
    mech_schemas, Blast, Breakable, Car, Cloth, Door, HitSweep, JointLink, Lift, RagdollRig, Rope, Water, Wheel,
};
pub use extras::SweepReport;
pub use ground::GroundSquare;
pub use ground_props::{prop_id, FelledTreeView, SolidProp};
pub use aero_physics::{
    material_kind_from_name, material_name, Impact, SoftKind, MAT_BRICK, MAT_DIRT, MAT_FLESH,
    MAT_GLASS, MAT_METAL, MAT_STONE, MAT_WATER, MAT_WOOD, MAX_IMPACTS,
};
pub use soft::{ClothView, RopeView, SoftView};
pub use rubble::{RubbleView, GONE};
pub use water::{Splash, WaterView};
pub use mesh::{MeshData, MeshSource, NoMeshes};
pub use shape_build::Fit;
pub use aero_physics::Shape as SolidShape;

use aero_jobs::Pool;
use aero_math::{Quat, Ray, Vec3};
use aero_physics::{
    BodyId, CharacterController, CharacterSettings, ContactEventKind, QueryFilter, ShapeId,
    World as PhysWorld, WorldSettings,
};
use aero_script::abi::{RayAsk, RayHit};
use aero_script::Component;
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
    /// Where it was made, for a force that mends.
    pub home: (Vec3, Quat),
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
            home: (Vec3::ZERO, Quat::IDENTITY),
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
    /// What a blast gave it, until it has worn off.
    pub shove: Vec3,
    /// Where a walker last stepped, and distance accumulated toward the next footstep.
    pub step_dist: f32,
    pub step_last_pos: Vec3,
    pub was_grounded: bool,
    pub prev_vy: f32,
    /// Sensor entities currently overlapping this walker (sorted by index, generation).
    pub sensors: Vec<Entity>,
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
            shove: Vec3::ZERO,
            step_dist: 0.0,
            step_last_pos: Vec3::ZERO,
            was_grounded: false,
            prev_vy: 0.0,
            sensors: Vec::new(),
        }
    }
}

/// Owns the 3D physics simulation synced against a `World`'s components.
pub struct Mechanics {
    pub(crate) phys: PhysWorld,
    /// Where the time of the last tick went.
    pub timings: aero_physics::StepTimings,
    pub(crate) meshes: Option<Box<dyn MeshSource>>,
    pub(crate) offsets: SchemaOffsets,
    pub(crate) last_place_ver: u64,
    pub(crate) last_body_ver: u64,
    pub(crate) last_walker_ver: u64,
    pub(crate) last_model_ver: u64,
    pub(crate) last_sky_ver: u64,
    pub(crate) has_synced: bool,
    pub(crate) has_any_parent: bool,
    /// Some body hangs on something. See `sync::CARRIED`.
    pub(crate) has_carried: bool,
    /// The entities of those bodies.
    pub(crate) carried: Vec<u32>,
    pub(crate) scan_stamp: u32,
    pub(crate) last_gravity: f32,
    pub(crate) last_wind: Vec3,
    pub(crate) sim_time: f32,
    pub(crate) ev_hit: u32,
    pub(crate) ev_enter: u32,
    pub(crate) ev_leave: u32,
    pub(crate) body_slots: Vec<BodySlot>,
    pub(crate) walker_slots: Vec<WalkerSlot>,
    pub(crate) body_to_entity: Vec<Entity>,
    pub(crate) shape_cache: BTreeMap<ShapeKey, ShapeId>,
    /// What became simpler than it was asked for, and why.
    pub(crate) simpler: crate::simpler::Simpler,
    pub(crate) ground: BTreeMap<[i32; 2], ground::Known>,
    /// Metres that a square of `ground` is long.
    pub(crate) ground_side: f32,
    /// Where things in hands and on other joints are in this tick, by the numbers of their entities.
    pub(crate) held: BTreeMap<u32, (Vec3, Quat, Vec3)>,
    pub(crate) ground_props: BTreeMap<[i32; 2], ground_props::SquareProps>,
    pub(crate) felled_trees: BTreeMap<u64, ground_props::FelledTree>,
    pub(crate) felled_hidden: Vec<Vec3>,
    pub(crate) felled_version: u64,
    pub(crate) impacts: Vec<aero_physics::Impact>,
    pub(crate) footsteps: Vec<aero_physics::Impact>,
    pub(crate) kin_moving_indices: Vec<u32>,
    pub(crate) detach_queue: Vec<(u32, Vec3, Quat, Vec3)>,
    pub(crate) new_body_queue: Vec<NewBodyCmd>,
    pub(crate) walker_step_queue: Vec<WalkerWriteCmd>,
    pub(crate) place_cache: Vec<[u32; 13]>,
    pub(crate) dirty_place_rows: Vec<u32>,
    pub(crate) joint_slots: Vec<joints::JointSlot>,
    pub(crate) door_slots: Vec<joints::DoorSlot>,
    pub(crate) lift_slots: Vec<joints::LiftSlot>,
    pub(crate) vehicle_slots: Vec<extras::VehicleSlot>,
    pub(crate) sweep_slots: Vec<extras::SweepSlot>,
    pub(crate) last_sweep_reports: Vec<extras::SweepReport>,
    pub(crate) ragdoll_slots: Vec<deform::RagdollSlot>,
    pub(crate) standup_slots: Vec<deform::StandUpSlot>,
    /// How the bodies of figures lie and move right now, by entity: whoever falls goes on from there.
    pub figures_now: std::collections::BTreeMap<u32, FigureNow>,
    /// Whoever gets up is handed over: see `fallen`.
    pub hands_over: bool,
    /// How somebody of these words is built. Without it everybody falls like a man of 1.75 m.
    pub build_of: deform::BuildOf,
    pub(crate) fallen: Vec<Fallen>,
    pub(crate) pending_ragdoll_poses: Vec<(Entity, Vec<(Vec3, Quat)>, Option<Vec<(Vec3, Vec3)>>)>,
    pub(crate) cloth_slots: Vec<deform::PbdSlot>,
    pub(crate) rope_slots: Vec<deform::PbdSlot>,
    pub(crate) cloth_styles: BTreeMap<u32, soft::ClothStyle>,
    pub(crate) rope_styles: BTreeMap<u32, soft::RopeStyle>,
    pub(crate) soft_slots: Vec<soft::SoftSlot>,
    /// By the index of their entity.
    pub(crate) rubble: BTreeMap<u32, rubble::Rubble>,
    pub(crate) blast_slots: Vec<rubble::BlastSlot>,
    pub(crate) waves: Vec<rubble_blast::Wave>,
    /// Deferred rubble breaks spread deterministically across ticks to bound spike time.
    pub(crate) pending_breaks: Vec<(u32, Entity, Vec3)>,
    /// Where something exploded in the last tick, and how many kilograms.
    pub booms: Vec<(Vec3, f32)>,
    pub(crate) patterns: Vec<std::sync::Arc<aero_physics::Pattern>>,
    /// Cached per-cell `ShapeId`s shared by static posts and single-cell loose pieces.
    pub(crate) pattern_shapes: Vec<(std::sync::Arc<aero_physics::Pattern>, Vec<ShapeId>)>,
    pub(crate) last_breakable_ver: u64,
    /// Loose rubble pieces below this Y coordinate are removed from the world.
    pub fall_limit_y: f32,
    /// Maximum live loose rubble pieces before oldest/least-visible ones crumble to dust.
    pub max_loose_pieces: usize,
    /// Optional camera/viewer position used to crumble least-visible pieces first.
    pub view_origin: Option<Vec3>,
    pub(crate) ev_crumble: u32,
    pub(crate) nav_geo_ver: u64,
    pub(crate) nav_dirty_boxes: Vec<aero_math::Aabb>,
    pub(crate) rubble_ver: u64,
    pub(crate) last_piece_count: usize,
    /// Physics body indices written while awake last tick (for zeroing velocity on sleep).
    pub(crate) prev_awake: Vec<u32>,
    /// Live `body sensor=1` count and whether any walker overlaps a sensor (O(1) idle skip).
    pub(crate) sensor_count: usize,
    pub(crate) has_walker_sensors: bool,
    pub(crate) water_slots: Vec<water::WaterSlot>,
    /// What went into the water in the last tick.
    pub splashes: Vec<Splash>,
    /// Walkers in water by their index: how deep, how the water moves, and which part of them is in it.
    pub(crate) swims: Vec<(u32, aero_physics::SwimState, Vec3, f32)>,
    /// Some have no body yet.
    pub(crate) rubble_waits: bool,
    /// Things that are whole again, until they are cut anew.
    pub(crate) mended: Vec<u32>,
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
            timings: Default::default(),
            meshes: None,
            offsets: SchemaOffsets::default(),
            last_place_ver: u64::MAX,
            last_body_ver: u64::MAX,
            last_walker_ver: u64::MAX,
            last_model_ver: u64::MAX,
            last_sky_ver: u64::MAX,
            has_synced: false,
            has_any_parent: false,
            has_carried: false,
            carried: Vec::new(),
            scan_stamp: 0,
            last_gravity: 9.81,
            last_wind: Vec3::ZERO,
            sim_time: 0.0,
            ev_hit: 0,
            ev_enter: 0,
            ev_leave: 0,
            body_slots: Vec::new(),
            walker_slots: Vec::new(),
            body_to_entity: Vec::new(),
            shape_cache: BTreeMap::new(),
            simpler: Default::default(),
            ground: BTreeMap::new(),
            ground_side: 0.0,
            held: BTreeMap::new(),
            ground_props: BTreeMap::new(),
            felled_trees: BTreeMap::new(),
            felled_hidden: Vec::new(),
            felled_version: 0,
            impacts: Vec::new(),
            footsteps: Vec::new(),
            kin_moving_indices: Vec::new(),
            detach_queue: Vec::new(),
            new_body_queue: Vec::new(),
            walker_step_queue: Vec::new(),
            place_cache: Vec::new(),
            dirty_place_rows: Vec::new(),
            joint_slots: Vec::new(),
            door_slots: Vec::new(),
            lift_slots: Vec::new(),
            vehicle_slots: Vec::new(),
            sweep_slots: Vec::new(),
            last_sweep_reports: Vec::new(),
            ragdoll_slots: Vec::new(),
            standup_slots: Vec::new(),
            figures_now: Default::default(),
            hands_over: false,
            build_of: None,
            fallen: Vec::new(),
            pending_ragdoll_poses: Vec::new(),
            cloth_slots: Vec::new(),
            rope_slots: Vec::new(),
            cloth_styles: BTreeMap::new(),
            rope_styles: BTreeMap::new(),
            soft_slots: Vec::new(),
            rubble: BTreeMap::new(),
            blast_slots: Vec::new(),
            waves: Vec::new(),
            pending_breaks: Vec::new(),
            booms: Vec::new(),
            patterns: Vec::new(),
            pattern_shapes: Vec::new(),
            last_breakable_ver: u64::MAX,
            fall_limit_y: -50.0,
            max_loose_pieces: 24_000,
            view_origin: None,
            ev_crumble: 0,
            nav_geo_ver: 0,
            nav_dirty_boxes: Vec::new(),
            rubble_ver: 0,
            last_piece_count: 0,
            prev_awake: Vec::new(),
            sensor_count: 0,
            has_walker_sensors: false,
            water_slots: Vec::new(),
            splashes: Vec::new(),
            swims: Vec::new(),
            rubble_waits: false,
            mended: Vec::new(),
        }
    }

    /// Creates a physics bridge backed by `meshes` for `Body.shape` 0, 5, and 6.
    pub fn with_meshes(meshes: Box<dyn MeshSource>) -> Self {
        let mut m = Self::new();
        m.meshes = Some(meshes);
        m
    }

    /// Sets the viewer origin so loose-piece culling crumbles far, small, old pieces first.
    pub fn set_view_origin(&mut self, at: Option<Vec3>) {
        self.view_origin = at.filter(|p| p.is_finite());
    }

    /// Replaces the mesh source used when newly created or rebuilt bodies need geometry.
    pub fn set_meshes(&mut self, meshes: Option<Box<dyn MeshSource>>) {
        self.meshes = meshes;
    }

    /// All bodies, and those of them that move.
    pub fn body_counts(&self) -> (usize, usize) {
        let b = &self.phys.bodies;
        (self.phys.body_count(), (0..b.len()).filter(|i| b.alive[*i] && b.is_dynamic(*i) && !b.is_asleep(*i)).count())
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

        // Read gravity and wind from `Sky` if present, else defaults.
        let mut gravity = 9.81f32;
        let mut wind = self.last_wind;
        if let Some(so) = self.offsets.sky {
            let st = &world.tables()[so.table];
            if st.version != self.last_sky_ver || !self.has_synced {
                if !st.is_empty() {
                    let g = read_f32_w(st.words(), 0, so.gravity);
                    if g.is_finite() {
                        gravity = g.clamp(-100.0, 100.0);
                    }
                    if let Some(wo) = so.wind {
                        let wv = schema_map::read_vec3_w(st.words(), 0, wo);
                        if wv.is_finite() {
                            wind = wv;
                        }
                    }
                } else {
                    wind = Vec3::ZERO;
                }
                self.last_sky_ver = st.version;
                self.last_gravity = gravity;
                self.last_wind = wind;
            } else {
                gravity = self.last_gravity;
            }
        }
        self.phys.settings.gravity = Vec3::new(0.0, -gravity, 0.0);
        self.sim_time += dt;
        self.booms.clear();
        self.impacts.clear();
        self.footsteps.clear();

        let place_ver = world.tables()[po.table].version;
        let body_ver = self.offsets.body.map(|bo| world.tables()[bo.table].version).unwrap_or(0);
        let walker_ver = self.offsets.walker.map(|wo| world.tables()[wo.table].version).unwrap_or(0);
        let model_ver = self.offsets.model.map(|mo| world.tables()[mo.table].version).unwrap_or(0);
        let place_dirty = place_ver != self.last_place_ver;
        let body_or_model_dirty = !self.has_synced
            || body_ver != self.last_body_ver
            || model_ver != self.last_model_ver;
        let has_walkers = self
            .offsets
            .walker
            .map(|wo| !world.tables()[wo.table].is_empty())
            .unwrap_or(false)
            || walker_ver != self.last_walker_ver;

        // Stop kinematic bodies driven by `Place.position` when scripts stop moving them.
        if !body_or_model_dirty && !place_dirty && !self.kin_moving_indices.is_empty() {
            self.stop_idle_kinematics();
        }

        let extra_tables = [
            components::JointLink::NAME, components::Door::NAME, components::Lift::NAME,
            components::Car::NAME, components::Water::NAME, components::RagdollRig::NAME,
            components::Cloth::NAME, components::Rope::NAME, components::HitSweep::NAME,
            components::Breakable::NAME, components::Blast::NAME, aero_script::Force::NAME,
        ];
        let any_extras = extra_tables.iter().any(|nm| {
            world.table(nm).map(|t| !t.is_empty()).unwrap_or(false)
        }) || !self.joint_slots.is_empty()
            || !self.door_slots.is_empty()
            || !self.lift_slots.is_empty()
            || !self.vehicle_slots.is_empty()
            || !self.ragdoll_slots.is_empty()
            || !self.standup_slots.is_empty()
            || !self.cloth_slots.is_empty()
            || !self.rope_slots.is_empty()
            || !self.soft_slots.is_empty()
            || !self.sweep_slots.is_empty()
            || !self.rubble.is_empty()
            || !self.water_slots.is_empty();

        if body_or_model_dirty || has_walkers || any_extras {
            self.scan_stamp = self.scan_stamp.wrapping_add(1);
            if self.scan_stamp == 0 {
                self.scan_stamp = 1;
                for s in &mut self.body_slots { s.seen = 0; }
                for s in &mut self.walker_slots { s.seen = 0; }
            }
        }

        let mut place_cache_stale = body_or_model_dirty;
        let mut is_synced = body_or_model_dirty;
        if let Some(bo) = self.offsets.body {
            if body_or_model_dirty {
                self.sync_bodies_from_world(world, po, bo, self.offsets.model, dt);
            } else if place_dirty {
                if !self.sync_places_only_fast(world, po, dt) {
                    self.sync_bodies_from_world(world, po, bo, self.offsets.model, dt);
                    place_cache_stale = true;
                    is_synced = true;
                }
            }
            if !is_synced && self.has_carried {
                self.follow_carriers(world, po, dt);
            }
        }

        if any_extras {
            let st = self.scan_stamp;
            self.sync_joints(world, st);
            self.sync_doors(world, st);
            self.sync_lifts(world, st);
            self.step_vehicles(world, dt, st);
            self.spawn_new_ragdolls(world, st);
            self.step_blasts(world, pool);
            self.step_forces(world, pool, dt, gravity);
            self.step_waters(world, dt, gravity);
        }

        self.update_ground_props_near_active();
        self.timings = self.phys.step_timed(pool, dt);
        self.step_felled_trees(dt);

        if any_extras {
            let st = self.scan_stamp;
            self.step_rubble(world, pool);
            self.update_ragdolls(world, st, dt);
            self.step_cloth_and_ropes(world, pool, dt, gravity, wind, st);
            self.step_sweeps(world, st);
        }

        if let Some(bo) = self.offsets.body {
            self.write_bodies_to_world(world, po, bo);
        }

        if let Some(wo) = self.offsets.walker {
            if has_walkers {
                self.step_walkers(world, po, wo, dt, gravity);
            }
        }
        self.merge_impacts();
        if place_cache_stale || place_dirty || world.tables()[po.table].version != place_ver {
            self.refresh_place_cache(world, po);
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
                let (mut src, mut tgt) = (ea, eb);
                if ev.is_sensor {
                    let sa = if self.phys.is_valid(ev.a) {
                        self.phys.bodies.is_sensor(ev.a.index as usize)
                    } else {
                        self.body_slots.get(ea.index as usize).is_some_and(|s| s.last_sensor != 0)
                    };
                    let sb = if self.phys.is_valid(ev.b) {
                        self.phys.bodies.is_sensor(ev.b.index as usize)
                    } else {
                        self.body_slots.get(eb.index as usize).is_some_and(|s| s.last_sensor != 0)
                    };
                    if sb && !sa {
                        std::mem::swap(&mut src, &mut tgt);
                    }
                }
                world.events.send(Event { kind, source: src, target: tgt, value, at: ev.point });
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

    /// Strongest collision and footstep impacts from the last tick (sorted, at most 64).
    pub fn impacts(&self) -> &[aero_physics::Impact] {
        &self.impacts
    }

    /// Whose body this is, for `impacts`.
    pub fn entity_of(&self, body: BodyId) -> Entity {
        self.body_to_entity.get(body.index as usize).copied().unwrap_or(Entity::NONE)
    }

    fn merge_impacts(&mut self) {
        self.impacts.clear();
        self.impacts.extend_from_slice(&self.phys.impacts);
        self.impacts.extend_from_slice(&self.footsteps);
        if self.impacts.len() > 1 {
            self.impacts.sort_by(|a, b| {
                b.impulse.total_cmp(&a.impulse)
                    .then(a.body_a.index.cmp(&b.body_a.index))
                    .then(a.body_b.index.cmp(&b.body_b.index))
                    .then(a.is_footstep.cmp(&b.is_footstep))
            });
            self.impacts.truncate(aero_physics::MAX_IMPACTS);
        }
    }

    /// Latest swept-hitbox reports from the most recent tick.
    pub fn last_sweep_reports(&self) -> &[SweepReport] {
        &self.last_sweep_reports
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
        let mut out = Vec::new();
        self.save_to(&mut out);
        out
    }

    /// Behind what is there already, so that a list can be used again and again.
    pub fn save_to(&self, out: &mut Vec<u8>) {
        snapshot::save_mech(self, out)
    }

    /// Restores saved state atomically; failed restores leave `self` untouched.
    pub fn load(&mut self, world: &World, bytes: &[u8]) -> Result<(), String> {
        snapshot::load_mech(self, world, bytes)
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_game;
#[cfg(test)]
mod tests_water;
#[cfg(test)]
mod tests_round4;
#[cfg(test)]
mod tests_round5;
#[cfg(test)]
mod tests_round6;
#[cfg(test)]
mod tests_round7;
#[cfg(test)]
mod tests_round8;
#[cfg(test)]
mod tests_round9;
#[cfg(test)]
mod tests_round10;
