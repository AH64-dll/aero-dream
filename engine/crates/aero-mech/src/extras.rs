//! Vehicles, water buoyancy volumes, swept fight hitboxes, and Voronoi breakables.

use crate::components::{Breakable, Car, HitSweep, Water};
use crate::Mechanics;
use aero_math::{Aabb, Vec3};
use aero_physics::{
    apply_buoyancy, fracture_voronoi, random_seeds_in_hull, BodyId, ConvexHull, Drivetrain,
    Material, QueryFilter, Shape, Vehicle, VehicleInput, WaterVolume, WheelDesc,
};
use aero_script::{row_of, rows, Component, Place};
use aero_world::{Entity, Event, Text, Value, World};

#[derive(Clone, Debug)]
pub(crate) struct VehicleSlot {
    pub entity: Entity,
    pub vehicle: Vehicle,
    pub seen: u32,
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
    let hb = (c.wheel_base * 0.5).max(0.1);
    let hw = (c.track_width * 0.5).max(0.1);
    let r = c.wheel_radius.max(0.05);
    let rl = c.rest_length.max(0.05);
    let sp = c.suspension.max(100.0);
    let dm = c.damping.max(10.0);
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
                let idx = if let Some(pos) = self.vehicle_slots.iter().position(|s| s.entity == ea) {
                    self.vehicle_slots[pos].seen = stamp;
                    pos
                } else {
                    let mut dt_cfg = Drivetrain::default();
                    dt_cfg.max_engine_torque = c.engine_torque.max(0.0);
                    let veh = Vehicle::new(chassis, dt_cfg, default_wheels(c));
                    self.vehicle_slots.push(VehicleSlot { entity: ea, vehicle: veh, seen: stamp });
                    self.vehicle_slots.len() - 1
                };
                let slot = &mut self.vehicle_slots[idx];
                slot.vehicle.chassis = chassis;
                slot.vehicle.filter.ignore_body = chassis;
                slot.vehicle.drivetrain.max_engine_torque = c.engine_torque.max(0.0);
                let input = VehicleInput {
                    throttle: c.throttle.clamp(0.0, 1.0),
                    brake: c.brake.clamp(0.0, 1.0),
                    steer: c.steer.clamp(-1.0, 1.0),
                    handbrake: c.handbrake != 0,
                    manual_gear: None,
                };
                slot.vehicle.step(&mut self.phys, input, dt);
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
    }

    pub(crate) fn step_waters(&mut self, world: &World, dt: f32, gravity: f32) {
        if world.table(Water::NAME).is_err() { return; }
        let (ents, list) = rows::<Water>(world);
        if list.is_empty() { return; }
        let mut overlap = Vec::new();
        let mut filter = QueryFilter::default();
        filter.include_static = false;
        filter.include_kinematic = false;
        let t = self.sim_time;
        for (row, w) in list.iter().enumerate() {
            let Some(place) = row_of::<Place>(world, ents[row]) else { continue };
            let half = Vec3::new(w.half.x.max(0.01), w.half.y.max(0.01), w.half.z.max(0.01));
            let surf_y = place.position.y + half.y;
            let amp = w.wave_amp.max(0.0);
            let bb = Aabb {
                min: place.position - half,
                max: Vec3::new(place.position.x + half.x, surf_y + amp, place.position.z + half.z),
            };
            self.phys.overlap_aabb(&bb, &filter, &mut overlap);
            if overlap.is_empty() { continue; }
            let vol = WaterVolume {
                density: w.density.max(1.0),
                linear_drag: w.linear_drag.max(0.0),
                angular_drag: w.angular_drag.max(0.0),
                flow_velocity: w.flow,
                gravity_y: gravity.abs(),
            };
            let freq = w.wave_freq;
            apply_buoyancy(&mut self.phys, &overlap, &vol, dt, |x, z| {
                if amp > 0.0 {
                    surf_y + amp * aero_math::sin(x * 0.4 + z * 0.25 + t * freq)
                } else {
                    surf_y
                }
            });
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
                let Some(place) = row_of::<Place>(world, ents[row]) else { continue };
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

    pub(crate) fn step_breakables(&mut self, world: &mut World) {
        if world.table(Breakable::NAME).is_err() { return; }
        let mut to_break: Vec<(Entity, Entity, f32, Vec3, u32, u32)> = Vec::new();
        {
            let (ents, list) = rows::<Breakable>(world);
            for (row, br) in list.iter().enumerate() {
                let Some(ea) = world.entity(ents[row]) else { continue };
                let Some(bid) = self.body_of(ea) else { continue };
                if br.broken != 0 {
                    let at = self.phys.position(bid).unwrap_or(Vec3::ZERO);
                    to_break.push((ea, ea, br.threshold, at, br.chunks.clamp(2, 16), br.seed));
                    continue;
                }
                for ev in &self.phys.events {
                    if ev.is_sensor || ev.speed < br.threshold { continue; }
                    if ev.a == bid || ev.b == bid {
                        let other_b = if ev.a == bid { ev.b } else { ev.a };
                        let other_e = self.body_to_entity
                            .get(other_b.index as usize)
                            .copied()
                            .unwrap_or(ea);
                        to_break.push((ea, other_e, ev.speed, ev.point, br.chunks.clamp(2, 16), br.seed));
                        break;
                    }
                }
            }
        }
        if to_break.is_empty() { return; }
        let ev_shatter = Text(world.texts.put("shatter").0);
        let pt_tbl = world.table_number("place").ok();
        let bt_tbl = world.table_number("body").ok();
        for (ea, other, speed, hit_pt, chunk_cnt, seed) in to_break {
            let Some(bid) = self.body_of(ea) else { continue };
            let (Some(pos), Some(rot)) = (self.phys.position(bid), self.phys.rotation(bid)) else {
                continue;
            };
            let vel = self.phys.linear_velocity(bid).unwrap_or(Vec3::ZERO);
            let ang = self.phys.angular_velocity(bid).unwrap_or(Vec3::ZERO);
            let half = match world.get(ea, "body", "half") {
                Ok(Value::Vec3(h)) if h.x > 0.01 && h.y > 0.01 && h.z > 0.01 => h,
                _ => Vec3::splat(0.5),
            };
            let density = match world.get(ea, "body", "density") {
                Ok(Value::F32(d)) if d > 0.1 => d,
                _ => 400.0,
            };
            let corners = [
                Vec3::new(-half.x, -half.y, -half.z), Vec3::new(half.x, -half.y, -half.z),
                Vec3::new(half.x, half.y, -half.z), Vec3::new(-half.x, half.y, -half.z),
                Vec3::new(-half.x, -half.y, half.z), Vec3::new(half.x, -half.y, half.z),
                Vec3::new(half.x, half.y, half.z), Vec3::new(-half.x, half.y, half.z),
            ];
            let Ok(hull) = ConvexHull::from_points(&corners) else { continue };
            let seeds = random_seeds_in_hull(&hull, chunk_cnt as usize, seed as u64 + 17);
            let chunks = fracture_voronoi(&hull, &seeds);
            let _ = world.set(ea, Breakable::NAME, "broken", &Value::U32(1));
            let _ = world.set(ea, "body", "sensor", &Value::U32(1));
            if let (Some(pt), Some(bt)) = (pt_tbl, bt_tbl) {
                let mut mat = Material::default();
                mat.friction = 0.6;
                let spawned = aero_physics::spawn_fracture_chunks(
                    &mut self.phys, bid, &chunks, mat, 1, u32::MAX,
                );
                // Detach original entity from its removed body so sync won't double-remove it.
                if let Some(s) = self.body_slots.get_mut(ea.index as usize) {
                    s.active = false;
                }
                for (ci, sbid) in spawned.into_iter().enumerate() {
                    let sp = self.phys.position(sbid).unwrap_or(pos);
                    let sr = self.phys.rotation(sbid).unwrap_or(rot);
                    let sv = self.phys.linear_velocity(sbid).unwrap_or(vel);
                    let sw = self.phys.angular_velocity(sbid).unwrap_or(ang);
                    let shalf = chunks.get(ci).map(|c| c.hull.local_bounds.half()).unwrap_or(half * 0.5);
                    self.phys.remove_body(sbid);
                    let e_sh = world.spawn(None);
                    let _ = world.add(e_sh, pt);
                    let _ = world.add(e_sh, bt);
                    let _ = world.set(e_sh, "place", "position", &Value::Vec3(sp));
                    let _ = world.set(e_sh, "place", "rotation", &Value::Quat(sr));
                    let _ = world.set(e_sh, "body", "kind", &Value::U32(2));
                    let _ = world.set(e_sh, "body", "shape", &Value::U32(1));
                    let _ = world.set(e_sh, "body", "half", &Value::Vec3(shalf.max(Vec3::splat(0.05))));
                    let _ = world.set(e_sh, "body", "velocity", &Value::Vec3(sv));
                    let _ = world.set(e_sh, "body", "spin", &Value::Vec3(sw));
                    let _ = world.set(e_sh, "body", "density", &Value::F32(density));
                }
            }
            world.events.send(Event {
                kind: ev_shatter, source: ea, target: other, value: speed, at: hit_pt,
            });
        }
    }
}
