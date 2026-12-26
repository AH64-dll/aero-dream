//! 2D `Walker` sync using `PlatformerController2D` with ladders, coyote time, and jump buffering.

use crate::components::{Ladder, WalkerExtra2D};
use crate::schema_map::{
    clean_f, read_f32, read_u32, read_vec3, read_vec3_bits, write_vec3, PlaceOffsets, WalkerOffsets,
};
use crate::{Mechanics2D, WalkerSlot2D};
use aero_math::{Vec2, Vec3};
use aero_physics2d::{BodyId2D, PlatformerController2D, PlatformerSettings2D, QueryFilter2D};
use aero_script::{row_of, rows, Component, Place};
use aero_world::{Entity, Event, Text, Value, World};

struct LadderBox {
    pos: Vec2,
    half: Vec2,
    climb_speed: f32,
}

impl Mechanics2D {
    pub(crate) fn step_walkers(
        &mut self,
        world: &mut World,
        po: PlaceOffsets,
        wo: WalkerOffsets,
        dt: f32,
        gravity: f32,
        stamp: u32,
    ) {
        let mut ladders = Vec::new();
        if world.table(Ladder::NAME).is_ok() {
            let (l_ents, l_list) = rows::<Ladder>(world);
            for (r, l) in l_list.iter().enumerate() {
                if let Some(p) = row_of::<Place>(world, l_ents[r]) {
                    ladders.push(LadderBox {
                        pos: Vec2::new(p.position.x, p.position.y),
                        half: Vec2::new(l.half.x.max(0.05), l.half.y.max(0.05)),
                        climb_speed: l.climb_speed.clamp(0.1, 50.0),
                    });
                }
            }
        }
        let mut extras_out: Vec<(Entity, u32, u32, u32, bool)> = Vec::new();
        let mut w_writes: Vec<(u32, Vec2, Vec2, u32, bool, f32)> = Vec::new();
        let len = world.tables()[wo.table].len();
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
                let wb = row * ws;
                let pb = prow * ps;
                let radius = clean_f(read_f32(ww, wb, wo.radius), 0.35).clamp(0.05, 10.0);
                let height = clean_f(read_f32(ww, wb, wo.height), 1.8).clamp(0.1, 50.0);
                let step_h = clean_f(read_f32(ww, wb, wo.step), 0.35).clamp(0.0, 5.0);
                let slope = clean_f(read_f32(ww, wb, wo.slope), 0.85).clamp(0.0, 1.5);
                let wish3 = read_vec3(ww, wb, wo.wish);
                let wish = Vec2::new(clean_f(wish3.x, 0.0), clean_f(wish3.y, 0.0));
                let vel3 = read_vec3(ww, wb, wo.velocity);
                let vel_bits = read_vec3_bits(ww, wb, wo.velocity);
                let jump = clean_f(read_f32(ww, wb, wo.jump), 0.0).clamp(0.0, 100.0);
                let flying = read_u32(ww, wb, wo.flying) != 0;
                let pos3 = read_vec3(pw, pb, po.position);
                let pos_bits = read_vec3_bits(pw, pb, po.position);
                let pos2 = if pos3.x.is_finite() && pos3.y.is_finite() {
                    Vec2::new(pos3.x, pos3.y)
                } else { Vec2::ZERO };

                let extra = row_of::<WalkerExtra2D>(world, e_idx).copied();
                let coyote_t = extra.map(|e| e.coyote_time.clamp(0.0, 1.0)).unwrap_or(0.12);
                let buffer_t = extra.map(|e| e.jump_buffer.clamp(0.0, 1.0)).unwrap_or(0.12);
                let drop_req = extra.map(|e| e.drop_through != 0).unwrap_or(false);

                let ei = e_idx as usize;
                if ei >= self.walker_slots.len() {
                    self.walker_slots.resize_with(ei + 1, WalkerSlot2D::default);
                }
                let slot = &mut self.walker_slots[ei];
                let half_h = (height * 0.5 - radius).max(0.05);
                if !slot.active || slot.entity_gen != entity.generation {
                    let mut cfg = PlatformerSettings2D::default();
                    cfg.radius = radius;
                    cfg.half_height = half_h;
                    cfg.max_step_height = step_h;
                    cfg.max_slope_angle = slope;
                    cfg.coyote_time = coyote_t;
                    cfg.jump_buffer_time = buffer_t;
                    let mut ctrl = PlatformerController2D::new(cfg, pos2);
                    if vel3.x.is_finite() && vel3.y.is_finite() {
                        ctrl.velocity = Vec2::new(vel3.x, vel3.y);
                    }
                    *slot = WalkerSlot2D {
                        active: true, entity_gen: entity.generation, seen: stamp, ctrl,
                        last_pos_w: [pos_bits[0], pos_bits[1]],
                        last_z_w: pos_bits[2],
                        last_vel_w: [vel_bits[0], vel_bits[1]],
                        last_grounded: 0,
                        sensors: Vec::new(),
                    };
                } else {
                    slot.seen = stamp;
                    slot.ctrl.settings.radius = radius;
                    slot.ctrl.settings.half_height = half_h;
                    slot.ctrl.settings.max_step_height = step_h;
                    slot.ctrl.settings.max_slope_angle = slope;
                    slot.ctrl.settings.coyote_time = coyote_t;
                    slot.ctrl.settings.jump_buffer_time = buffer_t;
                    if [pos_bits[0], pos_bits[1]] != slot.last_pos_w
                        && pos3.x.is_finite() && pos3.y.is_finite()
                    {
                        slot.ctrl.position = pos2;
                        slot.last_z_w = pos_bits[2];
                    }
                    if [vel_bits[0], vel_bits[1]] != slot.last_vel_w
                        && vel3.x.is_finite() && vel3.y.is_finite()
                    {
                        slot.ctrl.velocity = Vec2::new(vel3.x, vel3.y);
                    }
                }
                if drop_req {
                    slot.ctrl.drop_through_one_way(0.25);
                }
                let mut on_ladder = None;
                for l in &ladders {
                    let dx = (slot.ctrl.position.x - l.pos.x).abs();
                    let dy = (slot.ctrl.position.y - l.pos.y).abs();
                    if dx <= l.half.x + radius && dy <= l.half.y + half_h {
                        on_ladder = Some(l.climb_speed);
                        break;
                    }
                }
                if jump > 0.0 {
                    slot.ctrl.press_jump();
                }
                let desired = if let Some(cs) = on_ladder {
                    if jump > 0.0 {
                        Vec2::new(wish.x, jump)
                    } else {
                        Vec2::new(wish.x, wish.y.clamp(-cs, cs))
                    }
                } else if flying {
                    wish
                } else {
                    Vec2::new(wish.x, slot.ctrl.velocity.y - gravity * dt)
                };
                let res = slot.ctrl.move_character(&mut self.phys, desired, jump, dt);
                let clear_jump = res.jump_consumed
                    || (jump > 0.0 && (on_ladder.is_some() || flying));
                w_writes.push((
                    e_idx, res.position, res.velocity, res.grounded as u32,
                    clear_jump, f32::from_bits(slot.last_z_w),
                ));
                if extra.is_some() {
                    let buf_on = (slot.ctrl.jump_buffer_timer > 0.0) as u32;
                    extras_out.push((
                        entity, on_ladder.is_some() as u32, res.coyote_ready as u32,
                        buf_on, drop_req,
                    ));
                }
            }
        }
        let mut sensor_events: Vec<(Entity, Entity, bool, f32, Vec3)> = Vec::new();
        if self.sensor_count > 0 || self.has_walker_sensors {
            let mut overlap_buf: Vec<BodyId2D> = Vec::new();
            let mut now_sensors: Vec<Entity> = Vec::new();
            let mut sensor_filter = QueryFilter2D::default();
            sensor_filter.include_sensors = true;
            let mut any_active_overlap = false;
            for (ei, s) in self.walker_slots.iter_mut().enumerate() {
                if !s.active { continue; }
                if s.seen != stamp {
                    s.active = false;
                    if !s.sensors.is_empty() {
                        let we = Entity { index: ei as u32, generation: s.entity_gen };
                        let at = Vec3::new(s.ctrl.position.x, s.ctrl.position.y, 0.0);
                        for &sens in &s.sensors {
                            sensor_events.push((sens, we, false, 0.0, at));
                        }
                        s.sensors.clear();
                    }
                    continue;
                }
                let Some(we) = world.entity(ei as u32).filter(|e| e.generation == s.entity_gen) else {
                    s.active = false;
                    if !s.sensors.is_empty() {
                        let we = Entity { index: ei as u32, generation: s.entity_gen };
                        let at = Vec3::new(s.ctrl.position.x, s.ctrl.position.y, 0.0);
                        for &sens in &s.sensors {
                            sensor_events.push((sens, we, false, 0.0, at));
                        }
                        s.sensors.clear();
                    }
                    continue;
                };
                now_sensors.clear();
                if self.sensor_count > 0 {
                    overlap_buf.clear();
                    let shape = s.ctrl.shape();
                    self.phys.overlap_shape(&shape, s.ctrl.position, 0.0, &sensor_filter, &mut overlap_buf);
                    for &bid in &overlap_buf {
                        if !self.phys.is_slot_sensor(bid.index as usize) { continue; }
                        let se = self.body_to_entity.get(bid.index as usize).copied().unwrap_or(Entity::NONE);
                        if !se.is_none() && se != we { now_sensors.push(se); }
                    }
                    now_sensors.sort_unstable_by_key(|e| (e.index, e.generation));
                    now_sensors.dedup();
                }
                if now_sensors != s.sensors {
                    let speed = s.ctrl.velocity.length();
                    let at = Vec3::new(s.ctrl.position.x, s.ctrl.position.y, 0.0);
                    let (mut i, mut j) = (0usize, 0usize);
                    while i < s.sensors.len() || j < now_sensors.len() {
                        match (s.sensors.get(i), now_sensors.get(j)) {
                            (Some(&a), Some(&b)) if a == b => { i += 1; j += 1; }
                            (Some(&a), Some(&b)) if (a.index, a.generation) < (b.index, b.generation) => {
                                sensor_events.push((a, we, false, 0.0, at));
                                i += 1;
                            }
                            (Some(&a), None) => {
                                sensor_events.push((a, we, false, 0.0, at));
                                i += 1;
                            }
                            (_, Some(&b)) => {
                                sensor_events.push((b, we, true, speed, at));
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
            for (se, we, entered, speed, at) in sensor_events {
                let kind = Text(if entered { self.ev_enter } else { self.ev_leave });
                world.events.send(Event { kind, source: se, target: we, value: speed, at });
            }
        }
        if !w_writes.is_empty() {
            let tables = world.tables_mut();
            let (pt, wt) = if po.table < wo.table {
                let (l, r) = tables.split_at_mut(wo.table);
                (&mut l[po.table], &mut r[0])
            } else {
                let (l, r) = tables.split_at_mut(po.table);
                (&mut r[0], &mut l[wo.table])
            };
            let (ps, ws) = (pt.stride(), wt.stride());
            for (ei, pos, vel, grounded, clear_jump, z) in w_writes {
                let s = &mut self.walker_slots[ei as usize];
                if let Some(prow) = pt.row_of(ei) {
                    let pw = [pos.x.to_bits(), pos.y.to_bits()];
                    if pw != s.last_pos_w {
                        write_vec3(pt.words_mut(), prow * ps, po.position, Vec3::new(pos.x, pos.y, z));
                        s.last_pos_w = pw;
                    }
                }
                if let Some(wrow) = wt.row_of(ei) {
                    let vw = [vel.x.to_bits(), vel.y.to_bits()];
                    if vw != s.last_vel_w || grounded != s.last_grounded || clear_jump {
                        let words = wt.words_mut();
                        let wb = wrow * ws;
                        write_vec3(words, wb, wo.velocity, Vec3::new(vel.x, vel.y, 0.0));
                        words[wb + wo.grounded] = grounded;
                        if clear_jump { words[wb + wo.jump] = 0.0f32.to_bits(); }
                        s.last_vel_w = vw;
                        s.last_grounded = grounded;
                    }
                }
            }
        }
        for (e, on_lad, coyote, buf, clear_drop) in extras_out {
            let _ = world.set(e, WalkerExtra2D::NAME, "on_ladder", &Value::U32(on_lad));
            let _ = world.set(e, WalkerExtra2D::NAME, "coyote_ready", &Value::U32(coyote));
            let _ = world.set(e, WalkerExtra2D::NAME, "buffered_jump", &Value::U32(buf));
            if clear_drop {
                let _ = world.set(e, WalkerExtra2D::NAME, "drop_through", &Value::U32(0));
            }
        }
    }
}
