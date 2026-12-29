//! `Walker` component synchronization using `aero_physics::CharacterController`.

use crate::schema_map::{
    read_f32_w, read_u32, read_vec3_bits, read_vec3_w, vec3_words, write_vec3_w, PlaceOffsets,
    WalkerOffsets,
};
use crate::inertia::carried;
use crate::sync::clean_f;
use crate::{Mechanics, WalkerSlot};
use aero_math::{Quat, Vec3};
use aero_physics::{BodyId, CharacterController, CharacterSettings, QueryFilter, SwimState};
use aero_script::Component;
use aero_world::{Entity, Event, Text, World};

pub(crate) struct WalkerWriteCmd {
    pub entity_idx: u32,
    pub pos: Vec3,
    pub vel: Vec3,
    pub grounded: u32,
    pub clear_jump: bool,
    /// Metres of water above its soles.
    pub depth: f32,
}

impl Mechanics {
    /// Where a walker would be after each of the next ticks, if nothing else moved. `asks` gets whether it stands and
    /// says its next wish and jump, as in its component.
    pub fn foresee(&self, world: &World, who: Entity, count: usize, dt: f32, mut asks: impl FnMut(bool) -> (Vec3, f32)) -> Option<Vec<Vec3>> {
        let slot = self.walker_slots.get(who.index as usize).filter(|s| s.active && s.entity_gen == who.generation)?;
        let flying = aero_script::row_of::<aero_script::Walker>(world, who.index)?.flying;
        let flies = flying != 0;
        if flying == 2 {
            // Whoever moves it knows where it goes.
            return None;
        }
        let place = aero_script::row_of::<aero_script::Place>(world, who.index)?;
        if self.ragdoll_slots.iter().any(|r| r.entity == who) || self.standup_slots.iter().any(|s| s.entity == who) {
            return None;
        }
        let swims = self.swims.iter().find(|s| s.0 == who.index && !flies).copied();
        let (mut one, mut shove) = (slot.ctrl.clone(), slot.shove);
        one.position = place.position;
        let (forces, momentum) = (crate::powers::acting(world), aero_script::row_of::<aero_script::Momentum>(world, who.index).copied());
        Some((0..count).map(|_| {
            let (wish, jump) = asks(one.grounded);
            let swims = swims.map(|s| dives(s, one.position, wish));
            let pulls = forces.iter().map(|f| f.on_walker(who, one.position, one.velocity, self.last_gravity)).fold(Vec3::ZERO, |a, b| a + b);
            let wish = match momentum {
                Some(m) => {
                    one.velocity += std::mem::take(&mut shove);
                    let around = self.around_walker(m, &one);
                    carried(&mut one, &around, wish, jump, flies, swims, pulls, self.last_gravity, dt).0
                }
                None => {
                    shove += pulls * dt;
                    desired(&one, wish, jump, flies, swims, self.last_gravity, dt).0 + shoved(&mut shove, one.grounded, dt)
                }
            };
            one.foresee(&self.phys, wish, dt, swims.map(|s| s.1)).position
        }).collect())
    }

    pub(crate) fn step_walkers(
        &mut self,
        world: &mut World,
        po: PlaceOffsets,
        wo: WalkerOffsets,
        dt: f32,
        gravity: f32,
    ) {
        let stamp = self.scan_stamp;
        let len = world.tables()[wo.table].len();
        self.walker_step_queue.clear();
        let forces = crate::powers::acting(world);
        let mut pending_ragdolls: Vec<(Entity, Vec3, Vec3)> = Vec::new();
        {
            let tables = world.tables();
            let pt = &tables[po.table];
            let wt = &tables[wo.table];
            let ents = wt.entities();
            let ww = wt.words();
            let ws = wt.stride();
            let pw = pt.words();
            let ps = pt.stride();
            for row in 0..len {
                let e_idx = ents[row];
                let Some(entity) = world.entity(e_idx) else { continue };
                let Some(prow) = pt.row_of(e_idx) else { continue };
                if self.ragdoll_slots.iter().any(|r| r.entity == entity)
                    || self.standup_slots.iter().any(|s| s.entity == entity)
                {
                    continue;
                }
                let wb = row * ws;
                let pb = prow * ps;
                let radius = clean_f(read_f32_w(ww, wb, wo.radius), 0.35).clamp(0.05, 10.0);
                let height = clean_f(read_f32_w(ww, wb, wo.height), 1.8).clamp(0.1, 50.0);
                let step_h = clean_f(read_f32_w(ww, wb, wo.step), 0.35).clamp(0.0, 5.0);
                let slope = clean_f(read_f32_w(ww, wb, wo.slope), 0.87).clamp(0.0, 1.5);
                let wish = crate::sync::clamp_vec(read_vec3_w(ww, wb, wo.wish), 200.0);
                let vel_raw = read_vec3_w(ww, wb, wo.velocity);
                let vel_bits = read_vec3_bits(ww, wb, wo.velocity);
                let jump = clean_f(read_f32_w(ww, wb, wo.jump), 0.0).clamp(0.0, 100.0);
                let flying = read_u32(ww, wb, wo.flying);
                let (flying, is_carried) = (flying != 0, flying == 2);
                let pos_bits = read_vec3_bits(pw, pb, po.position);
                let pos_raw = read_vec3_w(pw, pb, po.position);
                let pos = crate::sync::clean_pos(pos_raw, Vec3::ZERO);

                let ei = e_idx as usize;
                if ei >= self.walker_slots.len() {
                    self.walker_slots.resize_with(ei + 1, WalkerSlot::default);
                }
                // Taken out for a moment, since what is around it is asked of all of physics.
                let mut one = std::mem::take(&mut self.walker_slots[ei]);
                let slot = &mut one;
                let half_h = (height * 0.5 - radius).max(0.05);
                if !slot.active || slot.entity_gen != entity.generation {
                    let mut cfg = CharacterSettings::sized(radius, half_h);
                    cfg.max_step_height = step_h;
                    cfg.max_slope_angle = slope;
                    let mut ctrl = CharacterController::new(cfg, pos);
                    if vel_raw.is_finite() {
                        ctrl.velocity = vel_raw;
                    }
                    *slot = WalkerSlot {
                        active: true,
                        entity_gen: entity.generation,
                        seen: stamp,
                        ctrl,
                        last_pos_w: pos_bits,
                        last_vel_w: vel_bits,
                        last_jump_w: 0,
                        last_grounded: 0,
                        shove: Vec3::ZERO,
                        step_dist: 0.0,
                        step_last_pos: pos,
                        was_grounded: false,
                        prev_vy: 0.0,
                        sensors: Vec::new(),
                    };
                } else {
                    slot.seen = stamp;
                    let now = CharacterSettings::sized(radius, half_h);
                    let have = &mut slot.ctrl.settings;
                    (have.radius, have.standing_half_height, have.mass, have.push_strength) = (radius, half_h, now.mass, now.push_strength);
                    slot.ctrl.settings.max_step_height = step_h;
                    slot.ctrl.settings.max_slope_angle = slope;
                    if pos_bits != slot.last_pos_w && pos_raw.is_finite() {
                        slot.ctrl.position = pos;
                    }
                    if vel_bits != slot.last_vel_w && vel_raw.is_finite() {
                        slot.ctrl.velocity = vel_raw;
                    }
                }
                if is_carried {
                    slot.ctrl.grounded = false;
                    (slot.was_grounded, slot.prev_vy, slot.step_last_pos) = (false, 0.0, pos);
                    (slot.last_pos_w, slot.last_vel_w) = (pos_bits, vel_bits);
                    self.walker_step_queue.push(WalkerWriteCmd { entity_idx: e_idx, pos, vel: slot.ctrl.velocity, grounded: 0, clear_jump: false, depth: 0.0 });
                    self.walker_slots[ei] = one;
                    continue;
                }
                let swims = self.swims.iter().find(|s| s.0 == e_idx && !flying).map(|s| dives(*s, slot.ctrl.position, wish));
                let pulls = forces.iter().map(|f| f.on_walker(entity, slot.ctrl.position, slot.ctrl.velocity, gravity)).fold(Vec3::ZERO, |a, b| a + b);
                let (desired, clear_jump) = match aero_script::row_of::<aero_script::Momentum>(world, e_idx) {
                    Some(m) => {
                        // Here a blast is only a speed like any other.
                        slot.ctrl.velocity += std::mem::take(&mut slot.shove);
                        let around = self.around_walker(*m, &slot.ctrl);
                        carried(&mut slot.ctrl, &around, wish, jump, flying, swims, pulls, gravity, dt)
                    }
                    None => {
                        slot.shove += pulls * dt;
                        let (wanted, jumps) = desired(&slot.ctrl, wish, jump, flying, swims, gravity, dt);
                        (wanted + shoved(&mut slot.shove, slot.ctrl.grounded, dt), jumps)
                    }
                };
                slot.ctrl.settings.filter.ignore_group = if self.has_carried { crate::sync::CARRIED | e_idx } else { crate::powers::HOMEWARD };
                let res = slot.ctrl.move_character(&mut self.phys, desired, dt, swims.map(|s| s.1));
                let hit_knock = check_body_impact(&self.phys, &slot.ctrl, |at| forces.iter().any(|f| f.shields(entity, at)));
                if let Some((knock_vel, hit_body, hit_speed, hit_mass, hit_pt, hit_nrm)) = hit_knock {
                    slot.shove += knock_vel;
                    let impact_imp = (hit_mass * hit_speed).min(5000.0);
                    let mat_b = if self.phys.is_valid(hit_body) {
                        self.phys.bodies.mat_kind[hit_body.index as usize]
                    } else {
                        aero_physics::MAT_STONE
                    };
                    self.footsteps.push(aero_physics::Impact {
                        point: hit_pt,
                        normal: hit_nrm,
                        impulse: impact_imp,
                        speed: hit_speed,
                        mat_a: aero_physics::MAT_FLESH,
                        mat_b,
                        body_a: BodyId { index: e_idx, gen: entity.generation },
                        body_b: hit_body,
                        is_footstep: false,
                    });
                    // Heavy hits (falling wall, car, fast log) trigger ragdoll automatically if rigged.
                    if impact_imp >= 140.0
                        && world.table(crate::components::RagdollRig::NAME).is_ok()
                        && matches!(world.get(entity, crate::components::RagdollRig::NAME, "active"), Ok(aero_world::Value::U32(0)))
                    {
                        let tumble_axis = Vec3::Y.cross(knock_vel.normalize_or(Vec3::Z)).normalize_or(Vec3::X);
                        let spin = tumble_axis * (hit_speed * 0.65).clamp(1.5, 9.0);
                        pending_ragdolls.push((entity, knock_vel + res.velocity * 0.4, spin));
                    }
                }
                let feet = res.position - Vec3::Y * (slot.ctrl.settings.standing_half_height + slot.ctrl.settings.radius);
                let ground_mat = if slot.ctrl.ground_body.is_valid() && self.phys.is_valid(slot.ctrl.ground_body) {
                    self.phys.bodies.mat_kind[slot.ctrl.ground_body.index as usize]
                } else {
                    aero_physics::MAT_STONE
                };
                let landed = res.grounded && !slot.was_grounded && slot.prev_vy < -1.5;
                let mut emit_step = false;
                let mut step_spd = 0.0f32;
                if res.grounded {
                    let dx = res.position.x - slot.step_last_pos.x;
                    let dz = res.position.z - slot.step_last_pos.z;
                    let moved = (dx * dx + dz * dz).sqrt();
                    if moved > 0.001 && moved < 3.0 {
                        slot.step_dist += moved;
                    }
                    slot.step_last_pos = res.position;
                    if landed {
                        emit_step = true;
                        step_spd = (-slot.prev_vy).max(1.5);
                        slot.step_dist = 0.0;
                    } else if slot.step_dist >= 0.72 {
                        emit_step = true;
                        step_spd = (res.velocity.x * res.velocity.x + res.velocity.z * res.velocity.z).sqrt().max(0.5);
                        slot.step_dist -= 0.72;
                    }
                } else {
                    slot.step_last_pos = res.position;
                }
                slot.was_grounded = res.grounded;
                slot.prev_vy = res.velocity.y;
                if emit_step {
                    let mass = slot.ctrl.settings.mass;
                    let imp = (mass * (if landed { step_spd * 0.4 } else { (step_spd * 0.14).clamp(0.18, 0.85) })).max(1.0);
                    self.footsteps.push(aero_physics::Impact {
                        point: feet,
                        normal: if slot.ctrl.ground_normal.length_squared() > 0.1 { slot.ctrl.ground_normal } else { Vec3::Y },
                        impulse: imp,
                        speed: step_spd,
                        mat_a: aero_physics::MAT_FLESH,
                        mat_b: ground_mat,
                        body_a: BodyId { index: e_idx, gen: entity.generation },
                        body_b: slot.ctrl.ground_body,
                        is_footstep: true,
                    });
                }
                self.walker_step_queue.push(WalkerWriteCmd {
                    entity_idx: e_idx,
                    pos: res.position,
                    vel: res.velocity,
                    grounded: res.grounded as u32,
                    clear_jump,
                    depth: swims.map_or(0.0, |s| (s.1.surface_y - res.position.y + half_h + radius).max(0.0)),
                });
                self.walker_slots[ei] = one;
            }
        }
        let mut sensor_events: Vec<(Entity, Entity, bool, f32, Vec3)> = Vec::new();
        if self.sensor_count > 0 || self.has_walker_sensors {
            let mut overlap_buf: Vec<BodyId> = Vec::new();
            let mut now_sensors: Vec<Entity> = Vec::new();
            let mut sensor_filter = QueryFilter::default();
            sensor_filter.include_sensors = true;
            let mut any_active_overlap = false;
            for (ei, s) in self.walker_slots.iter_mut().enumerate() {
                if !s.active {
                    continue;
                }
                if s.seen != stamp {
                    s.active = false;
                    if !s.sensors.is_empty() {
                        let walker_e = Entity { index: ei as u32, generation: s.entity_gen };
                        for &sens in s.sensors.iter() {
                            sensor_events.push((sens, walker_e, false, 0.0, s.ctrl.position));
                        }
                        s.sensors.clear();
                    }
                    continue;
                }
                let Some(walker_e) = world.entity(ei as u32).filter(|e| e.generation == s.entity_gen) else {
                    s.active = false;
                    if !s.sensors.is_empty() {
                        let walker_e = Entity { index: ei as u32, generation: s.entity_gen };
                        for &sens in s.sensors.iter() {
                            sensor_events.push((sens, walker_e, false, 0.0, s.ctrl.position));
                        }
                        s.sensors.clear();
                    }
                    continue;
                };
                now_sensors.clear();
                if self.sensor_count > 0 {
                    overlap_buf.clear();
                    let shape = s.ctrl.current_shape();
                    self.phys.overlap_shape(&shape, s.ctrl.position, Quat::IDENTITY, &sensor_filter, &mut overlap_buf);
                    for &bid in &overlap_buf {
                        if !self.phys.bodies.is_sensor(bid.index as usize) {
                            continue;
                        }
                        let se = self.body_to_entity.get(bid.index as usize).copied().unwrap_or(Entity::NONE);
                        if !se.is_none() && se != walker_e {
                            now_sensors.push(se);
                        }
                    }
                    now_sensors.sort_unstable_by_key(|e| (e.index, e.generation));
                    now_sensors.dedup();
                }
                if now_sensors != s.sensors {
                    let speed = s.ctrl.velocity.length();
                    let pos = s.ctrl.position;
                    let (mut i, mut j) = (0usize, 0usize);
                    while i < s.sensors.len() || j < now_sensors.len() {
                        match (s.sensors.get(i), now_sensors.get(j)) {
                            (Some(&a), Some(&b)) if a == b => { i += 1; j += 1; }
                            (Some(&a), Some(&b)) if (a.index, a.generation) < (b.index, b.generation) => {
                                sensor_events.push((a, walker_e, false, 0.0, pos));
                                i += 1;
                            }
                            (Some(&a), None) => {
                                sensor_events.push((a, walker_e, false, 0.0, pos));
                                i += 1;
                            }
                            (_, Some(&b)) => {
                                sensor_events.push((b, walker_e, true, speed, pos));
                                j += 1;
                            }
                            _ => break,
                        }
                    }
                    s.sensors.clear();
                    s.sensors.extend_from_slice(&now_sensors);
                }
                if !s.sensors.is_empty() {
                    any_active_overlap = true;
                }
            }
            self.has_walker_sensors = any_active_overlap;
        } else {
            for s in &mut self.walker_slots {
                if s.active && s.seen != stamp {
                    s.active = false;
                }
            }
        }
        if !sensor_events.is_empty() {
            if self.ev_enter == 0 || self.ev_leave == 0 {
                self.ev_enter = world.texts.put("enter").0;
                self.ev_leave = world.texts.put("leave").0;
            }
            for (sens_e, walker_e, entered, speed, at) in sensor_events {
                let kind = Text(if entered { self.ev_enter } else { self.ev_leave });
                world.events.send(Event { kind, source: sens_e, target: walker_e, value: speed, at });
            }
        }
        if !pending_ragdolls.is_empty() {
            for (ent, vel, spin) in pending_ragdolls {
                let _ = world.set(ent, crate::components::RagdollRig::NAME, "active", &aero_world::Value::U32(1));
                let _ = world.set(ent, crate::components::RagdollRig::NAME, "velocity", &aero_world::Value::Vec3(vel));
                let _ = world.set(ent, crate::components::RagdollRig::NAME, "spin", &aero_world::Value::Vec3(spin));
            }
            self.spawn_new_ragdolls(world, stamp);
        }
        if self.walker_step_queue.is_empty() {
            return;
        }
        let tables = world.tables_mut();
        let (pt, wt) = if po.table < wo.table {
            let (l, r) = tables.split_at_mut(wo.table);
            (&mut l[po.table], &mut r[0])
        } else {
            let (l, r) = tables.split_at_mut(po.table);
            (&mut r[0], &mut l[wo.table])
        };
        let (ps, ws) = (pt.stride(), wt.stride());
        for cmd in &self.walker_step_queue {
            let s = &mut self.walker_slots[cmd.entity_idx as usize];
            if let Some(prow) = pt.row_of(cmd.entity_idx) {
                let pw = vec3_words(cmd.pos);
                if pw != s.last_pos_w {
                    write_vec3_w(pt.words_mut(), prow * ps, po.position, cmd.pos);
                    s.last_pos_w = pw;
                }
            }
            if let Some(wrow) = wt.row_of(cmd.entity_idx) {
                let vw = vec3_words(cmd.vel);
                let wb = wrow * ws;
                if wt.words()[wb + wo.depth] != cmd.depth.to_bits() {
                    wt.words_mut()[wb + wo.depth] = cmd.depth.to_bits();
                }
                if vw != s.last_vel_w || cmd.grounded != s.last_grounded || cmd.clear_jump {
                    let words = wt.words_mut();
                    write_vec3_w(words, wb, wo.velocity, cmd.vel);
                    words[wb + wo.grounded] = cmd.grounded;
                    if cmd.clear_jump {
                        words[wb + wo.jump] = 0.0f32.to_bits();
                        s.last_jump_w = 0;
                    }
                    s.last_vel_w = vw;
                    s.last_grounded = cmd.grounded;
                }
            }
        }
    }
}

/// Somebody who wants to go down or up in the water isn't carried up by it. At the surface nobody swims into the air.
fn dives(mut swims: (u32, SwimState, Vec3, f32), at: Vec3, wish: Vec3) -> (u32, SwimState, Vec3, f32) {
    let state = &mut swims.1;
    if state.in_water && (wish.y < -0.05 || wish.y > 0.05 && state.surface_y - at.y > 0.6) {
        state.buoyancy = 0.0;
    }
    swims
}

/// The speed that a walker's wish comes to, and whether it jumps.
fn desired(one: &CharacterController, wish: Vec3, jump: f32, flies: bool, swims: Option<(u32, SwimState, Vec3, f32)>, gravity: f32, dt: f32) -> (Vec3, bool) {
    let mut out = if flies { wish } else { Vec3::new(wish.x, one.velocity.y - gravity * dt, wish.z) };
    let jumps = jump > 0.0 && (one.grounded || flies || swims.is_some_and(|s| s.1.in_water));
    if let Some((_, SwimState { in_water: true, buoyancy, drag, .. }, ..)) = swims {
        if buoyancy == 0.0 {
            // As fast as it wants, up or down: the drag is still to come.
            out.y = wish.y * (1.0 + drag * dt);
        }
    }
    if let Some((_, _, flow, part)) = swims {
        // Wading is slower, and the water takes one along.
        let slower = 1.0 - 0.45 * part;
        out = Vec3::new(out.x * slower + flow.x * part, out.y, out.z * slower + flow.z * part);
    }
    if jumps {
        out.y = jump;
    }
    (out, jumps)
}

/// Detects fast/heavy dynamic bodies (cars, falling walls, rolling logs) striking a walker.
fn check_body_impact(
    phys: &aero_physics::World,
    ctrl: &CharacterController,
    is_safe: impl Fn(Vec3) -> bool,
) -> Option<(Vec3, BodyId, f32, f32, Vec3, Vec3)> {
    let shape = aero_physics::Shape::Capsule {
        half_height: ctrl.settings.standing_half_height + 0.06,
        radius: ctrl.settings.radius + 0.10,
    };
    let mut filter = QueryFilter::default();
    filter.include_static = false;
    filter.include_kinematic = false;
    let mut hits = Vec::new();
    phys.overlap_shape(&shape, ctrl.position, Quat::IDENTITY, &filter, &mut hits);
    if hits.is_empty() {
        return None;
    }
    let mut best: Option<(f32, Vec3, BodyId, f32, f32, Vec3, Vec3)> = None;
    for bid in hits {
        let bi = bid.index as usize;
        if !phys.is_valid(bid) || phys.bodies.is_asleep(bi) || phys.bodies.is_sensor(bi) {
            continue;
        }
        // What flies home goes through people, and nobody is hit by what they rule themselves.
        if phys.bodies.ignore_group[bi] == crate::powers::HOMEWARD || is_safe(phys.bodies.pos(bi)) {
            continue;
        }
        let bvel = phys.bodies.vel(bi);
        let bspd2 = bvel.length_squared();
        if bspd2 < 2.25 {
            continue;
        }
        let mass = phys.mass(bid).unwrap_or(0.0);
        if mass < 12.0 {
            continue;
        }
        let rel_v = bvel - ctrl.velocity;
        let rel_spd = rel_v.length();
        let bpos = phys.bodies.pos(bi);
        let to_w = ctrl.position - bpos;
        let approaching = to_w.dot(rel_v) > 0.0 || (bpos.y > ctrl.position.y - 0.15 && bvel.y < -1.8);
        if !approaching {
            continue;
        }
        let mom = mass * rel_spd;
        if mom < 55.0 {
            continue;
        }
        let w_mass = ctrl.settings.mass;
        let dir = rel_v.normalize_or(to_w.normalize_or(Vec3::Z));
        let scale = (mass / (mass + w_mass)).clamp(0.25, 1.0);
        let launch_spd = (rel_spd * scale * 1.15).min(18.0);
        let horiz = Vec3::new(dir.x, 0.0, dir.z);
        let push_dir = if horiz.length_squared() > 0.04 {
            (horiz.normalize() + Vec3::Y * if bvel.y < -1.5 { 0.05 } else { 0.35 }).normalize()
        } else {
            (to_w.normalize_or(Vec3::X) + Vec3::Y * 0.1).normalize()
        };
        let nrm = to_w.normalize_or(Vec3::Y);
        let pt = (ctrl.position + bpos) * 0.5;
        if best.as_ref().is_none_or(|b| mom > b.0) {
            best = Some((mom, push_dir * launch_spd, bid, rel_spd, mass, pt, nrm));
        }
    }
    best.map(|(_, kv, bid, spd, mass, pt, nrm)| (kv, bid, spd, mass, pt, nrm))
}

/// What a blast still does to a walker in this tick.
fn shoved(shove: &mut Vec3, stands: bool, dt: f32) -> Vec3 {
    let now = *shove;
    if now != Vec3::ZERO {
        // Lifts only once, and wears off sooner on the ground.
        shove.y = 0.0;
        *shove = *shove * (1.0 - (if stands { 6.0 } else { 1.0 } * dt).min(1.0));
        if shove.length_squared() < 0.01 {
            *shove = Vec3::ZERO;
        }
    }
    now
}
