//! Vehicles and swept fight hitboxes.

use crate::components::{Car, HitSweep, Wheel};
use crate::Mechanics;
use aero_math::{Quat, Vec3};
use aero_physics::{
    BodyId, Drivetrain, QueryFilter, Shape, Vehicle, VehicleInput, VehicleKind, WheelDesc,
};
use aero_script::{row_of, rows, Component, Place};
use aero_world::{Entity, Event, Text, Value, World};

#[derive(Clone, Debug)]
pub(crate) struct VehicleSlot {
    pub entity: Entity,
    pub vehicle: Vehicle,
    pub seen: u32,
    /// `0.0` (dry cabin, floats briefly) -> `1.0` (flooded, sinks naturally).
    pub flood: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct SweepSlot {
    pub entity: Entity,
    pub last_trigger: u32,
    pub hit_entities: Vec<Entity>,
    pub seen: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct SweepReport {
    pub source: Entity,
    pub target: Entity,
    pub point: Vec3,
    pub normal: Vec3,
    pub distance: f32,
}

fn default_wheels(c: &Car) -> Vec<WheelDesc> {
    let cl = |v: f32, lo: f32, hi: f32, fb: f32| if v.is_finite() { v.clamp(lo, hi) } else { fb };
    let hb = cl(c.wheel_base, 0.2, 40.0, 2.6) * 0.5;
    let hw = cl(c.track_width, 0.2, 20.0, 1.6) * 0.5;
    let r = cl(c.wheel_radius, 0.05, 5.0, 0.35);
    let rl = cl(c.rest_length, 0.05, 5.0, 0.45);
    let sp = cl(c.suspension, 100.0, 1.0e7, 25_000.0);
    let dm = cl(c.damping, 10.0, 1.0e6, 2500.0);
    let mk = |x: f32, z: f32, steered: bool, driven: bool, pair: usize| WheelDesc {
        anchor_local: Vec3::new(x, 0.0, z),
        suspension_dir_local: -Vec3::Y,
        rest_length: rl,
        radius: r,
        spring_stiffness: sp,
        damper_compression: dm,
        damper_rebound: dm * 0.85,
        max_suspension_force: sp * rl * 2.0,
        grip_lateral: 2.2,
        grip_longitudinal: 2.0,
        steered,
        driven,
        handbrake: !steered,
        axle_pair: Some(pair),
    };
    match VehicleKind::from_u32(c.kind) {
        VehicleKind::Boat | VehicleKind::Hovercraft => return Vec::new(),
        VehicleKind::Bike => {
            let one = |z: f32, steered: bool| WheelDesc { axle_pair: None, ..mk(0.0, z, steered, !steered, 0) };
            return vec![one(-hb, true), one(hb, false)];
        }
        VehicleKind::Car | VehicleKind::Plane => {}
    }
    vec![
        mk(-hw, -hb, true, true, 1),
        mk(hw, -hb, true, true, 0),
        mk(-hw, hb, false, true, 3),
        mk(hw, hb, false, true, 2),
    ]
}

impl Mechanics {
    pub(crate) fn step_vehicles(&mut self, world: &mut World, dt: f32, stamp: u32) {
        if world.table(Car::NAME).is_err() {
            self.vehicle_slots.clear();
            return;
        }
        let mut telemetry: Vec<(Entity, i32, f32, u32)> = Vec::new();
        {
            let (ents, list) = rows::<Car>(world);
            for (row, c) in list.iter().enumerate() {
                let Some(ea) = world.entity(ents[row]) else { continue };
                let Some(chassis) = self.body_of(ea) else { continue };
                let kind = VehicleKind::from_u32(c.kind);
                // Another kind stands on other wheels.
                self.vehicle_slots.retain(|s| s.entity != ea || s.vehicle.kind == kind);
                let idx = if let Some(pos) = self.vehicle_slots.iter().position(|s| s.entity == ea) {
                    self.vehicle_slots[pos].seen = stamp;
                    pos
                } else {
                    let mut dt_cfg = Drivetrain::default();
                    dt_cfg.max_engine_torque = c.engine_torque.max(0.0);
                    let mut veh = Vehicle::new(chassis, dt_cfg, default_wheels(c));
                    veh.kind = kind;
                    self.vehicle_slots.push(VehicleSlot { entity: ea, vehicle: veh, seen: stamp, flood: 0.0 });
                    self.vehicle_slots.len() - 1
                };
                let slot = &mut self.vehicle_slots[idx];
                slot.vehicle.chassis = chassis;
                slot.vehicle.filter.ignore_body = chassis;
                slot.vehicle.filter.ignore_group = if self.has_carried { crate::sync::CARRIED | ents[row] } else { 0 };
                slot.vehicle.drivetrain.max_engine_torque = c.engine_torque.max(0.0);
                // Sample live water surface height under the vehicle for boats and hovercraft.
                let vpos = self.phys.position(chassis).unwrap_or(Vec3::ZERO);
                let mut wl: Option<f32> = None;
                for ws in &self.water_slots {
                    let g = &ws.grid;
                    if vpos.x >= g.corner[0] && vpos.x <= g.corner[0] + g.cell * g.size[0] as f32
                        && vpos.z >= g.corner[1] && vpos.z <= g.corner[1] + g.cell * g.size[1] as f32
                    {
                        let ix = ((vpos.x - g.corner[0]) / g.cell).floor().clamp(0.0, g.size[0].saturating_sub(1) as f32) as usize;
                        let iz = ((vpos.z - g.corner[1]) / g.cell).floor().clamp(0.0, g.size[1].saturating_sub(1) as f32) as usize;
                        let ci = g.at(ix, iz);
                        if g.depth[ci] > aero_physics::water::FILM {
                            let y = g.ground[ci] + g.depth[ci];
                            wl = Some(wl.map_or(y, |prev| prev.max(y)));
                        }
                    }
                }
                slot.vehicle.water_level = wl;
                let input = VehicleInput {
                    throttle: c.throttle.clamp(-1.0, 1.0),
                    brake: c.brake.clamp(0.0, 1.0),
                    steer: c.steer.clamp(-1.0, 1.0),
                    handbrake: c.handbrake != 0,
                    manual_gear: None,
                };
                slot.vehicle.step_with_pitch(&mut self.phys, input, c.pitch, dt);
                let grounded = slot.vehicle.states.iter().filter(|s| s.grounded).count() as u32;
                telemetry.push((ea, slot.vehicle.gear, slot.vehicle.rpm, grounded));
            }
        }
        self.vehicle_slots.retain(|s| s.seen == stamp);
        for (e, gear, rpm, grounded) in telemetry {
            let _ = world.set(e, Car::NAME, "gear", &Value::I32(gear));
            let _ = world.set(e, Car::NAME, "rpm", &Value::F32(rpm));
            let _ = world.set(e, Car::NAME, "grounded_wheels", &Value::U32(grounded));
        }
        self.place_wheels(world);
    }

    /// Puts the wheels that one sees where those are that carry the car.
    fn place_wheels(&self, world: &mut World) {
        let (ids, wheels) = rows::<Wheel>(world);
        let placed: Vec<(Entity, Vec3, Quat)> = ids.iter().zip(wheels).filter_map(|(index, wheel)| {
            let was = row_of::<Place>(world, *index)?;
            let slot = self.vehicle_slots.iter().find(|s| s.entity == was.parent)?;
            let (part, state) = (slot.vehicle.wheels.get(wheel.number as usize)?, slot.vehicle.states.get(wheel.number as usize)?);
            let size = row_of::<Place>(world, was.parent.index)?.scale;
            let at = part.anchor_local + part.suspension_dir_local * (part.rest_length - state.compression);
            let at = Vec3::new(at.x / size.x.max(1e-3), at.y / size.y.max(1e-3), at.z / size.z.max(1e-3));
            let turn = Quat::from_axis_angle(Vec3::Y, state.steer_angle) * Quat::from_axis_angle(Vec3::X, -state.spin_angle);
            ((at - was.position).length_squared() > 1e-10 || turn.dot(was.rotation).abs() < 0.999_999).then_some((world.entity(*index)?, at, turn))
        }).collect();
        for (e, at, turn) in placed {
            let _ = world.set(e, Place::NAME, "position", &Value::Vec3(at));
            let _ = world.set(e, Place::NAME, "rotation", &Value::Quat(turn));
        }
    }

    pub(crate) fn step_sweeps(&mut self, world: &mut World, stamp: u32) {
        self.last_sweep_reports.clear();
        if world.table(HitSweep::NAME).is_err() {
            self.sweep_slots.clear();
            return;
        }
        let mut hit_counts: Vec<(Entity, u32)> = Vec::new();
        let mut events_out: Vec<(Entity, Entity, Vec3, Vec3, f32)> = Vec::new();
        {
            let (ents, list) = rows::<HitSweep>(world);
            for (row, sw) in list.iter().enumerate() {
                let Some(ea) = world.entity(ents[row]) else { continue };
                let Some(place) = aero_script::placed(world, ents[row]) else { continue };
                let idx = if let Some(p) = self.sweep_slots.iter().position(|s| s.entity == ea) {
                    self.sweep_slots[p].seen = stamp;
                    p
                } else {
                    self.sweep_slots.push(SweepSlot {
                        entity: ea, last_trigger: sw.trigger, hit_entities: Vec::new(), seen: stamp,
                    });
                    self.sweep_slots.len() - 1
                };
                if sw.trigger != self.sweep_slots[idx].last_trigger {
                    self.sweep_slots[idx].last_trigger = sw.trigger;
                    self.sweep_slots[idx].hit_entities.clear();
                    hit_counts.push((ea, 0));
                }
                if sw.active == 0 { continue; }
                let shape = match sw.shape {
                    1 => Shape::cuboid(sw.half.max(Vec3::splat(0.01)))
                        .unwrap_or(Shape::Box { half: Vec3::splat(0.25) }),
                    2 => Shape::Capsule {
                        half_height: sw.half.y.max(0.0),
                        radius: sw.half.x.max(0.01),
                    },
                    _ => Shape::Sphere { radius: sw.half.x.max(0.01) },
                };
                let disp = place.rotation * sw.move_vec;
                if disp.length_squared() < 1e-8 { continue; }
                let mut filter = QueryFilter::default();
                let mut ignored = Vec::new();
                if let Some(ib) = self.body_of(sw.ignore) {
                    ignored.push(ib);
                }
                if let Some(sb) = self.body_of(ea) {
                    ignored.push(sb);
                }
                // Cast iteratively while skipping already-reported bodies so every hit reports once.
                let mut already_bid: Vec<BodyId> = Vec::new();
                for &b in &self.sweep_slots[idx].hit_entities {
                    if let Some(bid) = self.body_of(b) { already_bid.push(bid); }
                }
                let mut temp_mask_restore: Vec<(BodyId, u32)> = Vec::new();
                let mut src = ea;
                if !sw.ignore.is_none() { src = sw.ignore; }
                for _ in 0..8 {
                    filter.ignore_body = ignored.first().copied().unwrap_or(BodyId::INVALID);
                    let hit = self.phys.shape_cast(&shape, place.position, place.rotation, disp, &filter);
                    let Some(h) = hit else { break };
                    let target = self.body_to_entity
                        .get(h.body.index as usize)
                        .copied()
                        .unwrap_or(Entity::NONE);
                    let skip = ignored.contains(&h.body)
                        || target.is_none()
                        || self.sweep_slots[idx].hit_entities.contains(&target)
                        || already_bid.contains(&h.body);
                    if skip {
                        if let Some(layer) = self.body_layer_zero(h.body) {
                            temp_mask_restore.push((h.body, layer));
                        }
                        continue;
                    }
                    self.sweep_slots[idx].hit_entities.push(target);
                    already_bid.push(h.body);
                    let dist = h.t * disp.length();
                    let report = SweepReport {
                        source: src, target, point: h.point, normal: h.normal, distance: dist,
                    };
                    self.last_sweep_reports.push(report);
                    events_out.push((src, target, h.point, h.normal, dist));
                    if let Some(layer) = self.body_layer_zero(h.body) {
                        temp_mask_restore.push((h.body, layer));
                    }
                }
                for (bid, layer) in temp_mask_restore {
                    self.body_layer_set(bid, layer);
                }
                let total = self.sweep_slots[idx].hit_entities.len() as u32;
                hit_counts.push((ea, total));
            }
        }
        self.sweep_slots.retain(|s| s.seen == stamp);
        for (e, cnt) in hit_counts {
            let _ = world.set(e, HitSweep::NAME, "hits", &Value::U32(cnt));
        }
        if !events_out.is_empty() {
            let ev_hit = Text(world.texts.put("sweep_hit").0);
            let ev_dir = Text(world.texts.put("sweep_normal").0);
            for (src, tgt, pt, n, dist) in events_out {
                world.events.send(Event { kind: ev_hit, source: src, target: tgt, value: dist, at: pt });
                world.events.send(Event { kind: ev_dir, source: src, target: tgt, value: dist, at: n });
            }
        }
    }

    fn body_layer_zero(&mut self, id: BodyId) -> Option<u32> {
        let old = self.phys.body_layer(id)?;
        self.phys.set_body_layer(id, 0);
        Some(old)
    }

    fn body_layer_set(&mut self, id: BodyId, layer: u32) {
        self.phys.set_body_layer(id, layer);
    }
}
