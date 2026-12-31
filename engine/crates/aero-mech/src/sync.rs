//! Body and shape synchronization between `aero_world` tables and `aero_physics`.

use crate::schema_map::{
    quat_words, read_entity_w, read_quat_bits, read_quat_w, read_u32,
    read_vec3_bits, read_vec3_w, vec3_words, world_transform, write_entity_w, write_quat_w,
    write_vec3_w, BodyOffsets, ModelOffsets, PlaceOffsets,
};
use crate::{BodySlot, Mechanics};
use aero_math::{Quat, Vec3};
use aero_physics::{BodyDesc, Material};
use aero_world::{Entity, World};

const MAX_KIN_SPEED: f32 = 100.0;
const MAX_POS: f32 = 1.0e5;
const MAX_LIN_VEL: f32 = 500.0;
const MAX_ANG_VEL: f32 = 100.0;

#[inline]
pub(crate) fn clean_f(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

#[inline]
pub(crate) fn clean_v(v: Vec3, fallback: Vec3) -> Vec3 {
    if v.is_finite() { v } else { fallback }
}

#[inline]
pub(crate) fn clean_pos(v: Vec3, fallback: Vec3) -> Vec3 {
    if v.is_finite() {
        Vec3::new(v.x.clamp(-MAX_POS, MAX_POS), v.y.clamp(-MAX_POS, MAX_POS), v.z.clamp(-MAX_POS, MAX_POS))
    } else {
        fallback
    }
}

#[inline]
pub(crate) fn clamp_vec(v: Vec3, max_len: f32) -> Vec3 {
    if !v.is_finite() {
        return Vec3::ZERO;
    }
    let len2 = v.length_squared();
    if len2 > max_len * max_len {
        v * (max_len / len2.sqrt())
    } else {
        v
    }
}

#[inline]
pub(crate) fn clean_q(q: Quat) -> Quat {
    let ok = q.x.is_finite() && q.y.is_finite() && q.z.is_finite()
        && q.w.is_finite() && q.dot(q) > 1e-8;
    if ok { q.normalize() } else { Quat::IDENTITY }
}

pub(crate) fn is_valid_quat(q: Quat) -> bool {
    q.x.is_finite() && q.y.is_finite() && q.z.is_finite() && q.w.is_finite() && q.dot(q) > 1e-8
}

/// Flattens orientation to pure yaw around world Y so upright bodies never tip over.
pub(crate) fn upright_quat(q: Quat) -> Quat {
    let fwd = q * -Vec3::Z;
    let flat = Vec3::new(fwd.x, 0.0, fwd.z);
    if flat.length_squared() < 1e-8 {
        return Quat::IDENTITY;
    }
    let yaw = aero_math::atan2(-flat.x, -flat.z);
    Quat::from_axis_angle(Vec3::Y, yaw)
}

/// Angular velocity carrying `old_q` to `new_q` in `dt` seconds.
pub(crate) fn quat_delta_ang_vel(old_q: Quat, new_q: Quat, dt: f32) -> Vec3 {
    let mut dq = new_q * old_q.conjugate();
    if dq.w < 0.0 {
        dq = Quat::new(-dq.x, -dq.y, -dq.z, -dq.w);
    }
    let axis = dq.vector();
    let sin_half = axis.length();
    if sin_half < 1e-7 {
        return Vec3::ZERO;
    }
    let angle = 2.0 * aero_math::atan2(sin_half, dq.w.clamp(-1.0, 1.0));
    axis * (angle / (sin_half * dt))
}

pub(crate) fn vec3_from_words(w: [u32; 3]) -> Vec3 {
    Vec3::new(f32::from_bits(w[0]), f32::from_bits(w[1]), f32::from_bits(w[2]))
}

pub(crate) fn quat_from_words(w: [u32; 4]) -> Quat {
    Quat::new(f32::from_bits(w[0]), f32::from_bits(w[1]), f32::from_bits(w[2]), f32::from_bits(w[3]))
}

impl Mechanics {
    pub(crate) fn sync_bodies_from_world(
        &mut self,
        world: &mut World,
        po: PlaceOffsets,
        bo: BodyOffsets,
        mo: Option<ModelOffsets>,
        dt: f32,
    ) {
        let stamp = self.scan_stamp;
        let body_len = world.tables()[bo.table].len();
        self.detach_queue.clear();
        self.new_body_queue.clear();
        self.kin_moving_indices.clear();
        self.has_any_parent = false;
        let mut is_regrouped = false;

        // Read rows directly from `Table` word slices with zero `Value` boxing.
        {
            let tables = world.tables();
            let place_t = &tables[po.table];
            let body_t = &tables[bo.table];
            let model_t = mo.map(|m| &tables[m.table]).filter(|t| !t.is_empty());
            let b_ents = body_t.entities();
            let b_words = body_t.words();
            let b_stride = body_t.stride();
            let p_words = place_t.words();
            let p_stride = place_t.stride();

            for row in 0..body_len {
                let e_idx = b_ents[row];
                let Some(p_row) = place_t.row_of(e_idx) else { continue };
                let bb = row * b_stride;
                let pb = p_row * p_stride;
                let ei = e_idx as usize;
                let pos_bits = read_vec3_bits(p_words, pb, po.position);
                let rot_bits = read_quat_bits(p_words, pb, po.rotation);
                let scale_bits = read_vec3_bits(p_words, pb, po.scale);
                let parent = read_entity_w(p_words, pb, po.parent);
                if !parent.is_none() {
                    self.has_any_parent = true;
                }
                let kind_raw = read_u32(b_words, bb, bo.kind);
                let shape_kind = read_u32(b_words, bb, bo.shape);
                let half_bits = read_vec3_bits(b_words, bb, bo.half);
                let vel_bits = read_vec3_bits(b_words, bb, bo.velocity);
                let spin_bits = read_vec3_bits(b_words, bb, bo.spin);
                let density_bits = read_u32(b_words, bb, bo.density);
                let friction_bits = read_u32(b_words, bb, bo.friction);
                let bounce_bits = read_u32(b_words, bb, bo.bounce);
                let gravity_bits = read_u32(b_words, bb, bo.gravity);
                let sensor_u32 = (read_u32(b_words, bb, bo.sensor) != 0) as u32;
                let upright_u32 = (read_u32(b_words, bb, bo.upright) != 0) as u32;
                let model_text = match (mo, model_t) {
                    (Some(m), Some(mt)) => mt
                        .row_of(e_idx)
                        .map(|mr| mt.words()[mr * mt.stride() + m.shape])
                        .unwrap_or(0),
                    _ => 0,
                };
                // Something that broke has bodies of its own.
                if let Some(slot) = self.body_slots.get_mut(ei) {
                    let same = world.entity(e_idx).is_some_and(|e| e.generation == slot.entity_gen);
                    if slot.active && !slot.body_id.is_valid() && same {
                        slot.seen = stamp;
                        continue;
                    }
                }
                // Fast word-equality path skips float validation & world lookups for unchanged bodies.
                if let Some(slot) = self.body_slots.get_mut(ei) {
                    if slot.active && parent.is_none() && slot.last_parent.is_none() {
                        let unchanged = pos_bits == slot.last_pos_w
                            && rot_bits == slot.last_rot_w
                            && scale_bits == slot.last_scale_w
                            && kind_raw.min(2) == slot.last_kind
                            && shape_kind == slot.last_shape
                            && half_bits == slot.last_half_w
                            && vel_bits == slot.last_vel_w
                            && spin_bits == slot.last_spin_w
                            && density_bits == slot.last_density_w
                            && friction_bits == slot.last_friction_w
                            && bounce_bits == slot.last_bounce_w
                            && gravity_bits == slot.last_gravity_w
                            && sensor_u32 == slot.last_sensor
                            && upright_u32 == slot.last_upright
                            && model_text == slot.last_model_text
                            && !slot.kin_moved_by_place;
                        if unchanged {
                            if let Some(ent) = world.entity(e_idx) {
                                if ent.generation == slot.entity_gen {
                                    slot.seen = stamp;
                                    continue;
                                }
                            }
                        }
                    }
                }
                let Some(entity) = world.entity(e_idx) else { continue };
                let kind = kind_raw.min(2);
                let half_raw = read_vec3_w(b_words, bb, bo.half);
                let vel_raw = read_vec3_w(b_words, bb, bo.velocity);
                let spin_raw = read_vec3_w(b_words, bb, bo.spin);
                let density = clean_f(f32::from_bits(density_bits), 400.0).clamp(0.1, 30000.0);
                let friction = clean_f(f32::from_bits(friction_bits), 0.6).clamp(0.0, 5.0);
                let bounce = clean_f(f32::from_bits(bounce_bits), 0.0).clamp(0.0, 1.0);
                let g_scale = clean_f(f32::from_bits(gravity_bits), 1.0).clamp(-10.0, 10.0);
                let sensor = sensor_u32 != 0;
                let upright = upright_u32 != 0;
                let existing = self
                    .body_slots
                    .get(ei)
                    .filter(|s| s.active && s.entity_gen == entity.generation);
                if existing.is_none() {
                    let (wp, wq, ws) = if !parent.is_none() {
                        let (p, q, s) = self.held.get(&e_idx).copied().unwrap_or_else(|| world_transform(place_t, &po, e_idx));
                        (clean_pos(p, Vec3::ZERO), clean_q(q), clean_v(s, Vec3::ONE))
                    } else {
                        (
                            clean_pos(read_vec3_w(p_words, pb, po.position), Vec3::ZERO),
                            clean_q(read_quat_w(p_words, pb, po.rotation)),
                            clean_v(read_vec3_w(p_words, pb, po.scale), Vec3::ONE),
                        )
                    };
                    let leave_parent = kind == 2 && !parent.is_none();
                    if leave_parent {
                        self.detach_queue.push((e_idx, wp, wq, ws));
                    }
                    self.new_body_queue.push(NewBodyCmd {
                        entity, wp, wq, ws, kind, shape_kind, model_text,
                        half: clean_v(half_raw, Vec3::ZERO),
                        vel: clamp_vec(vel_raw, MAX_LIN_VEL),
                        spin: clamp_vec(spin_raw, MAX_ANG_VEL),
                        density, friction, bounce, g_scale, sensor, upright,
                        parent: if leave_parent { Entity::NONE } else { parent },
                    });
                    continue;
                }

                let slot = &mut self.body_slots[ei];
                slot.seen = stamp;
                let bid = slot.body_id;
                let (wp, wq, ws) = if !parent.is_none() {
                    let (p, q, s) = self.held.get(&e_idx).copied().unwrap_or_else(|| world_transform(place_t, &po, e_idx));
                    (clean_pos(p, vec3_from_words(slot.last_world_pos_w)), clean_q(q), clean_v(s, vec3_from_words(slot.last_scale_w)))
                } else {
                    (
                        clean_pos(
                            read_vec3_w(p_words, pb, po.position),
                            vec3_from_words(slot.last_world_pos_w),
                        ),
                        clean_q(read_quat_w(p_words, pb, po.rotation)),
                        clean_v(
                            read_vec3_w(p_words, pb, po.scale),
                            vec3_from_words(slot.last_scale_w),
                        ),
                    )
                };
                let shape_scale_bits = if !parent.is_none() { vec3_words(ws) } else { scale_bits };
                let rebuild = kind != slot.last_kind
                    || shape_kind != slot.last_shape
                    || model_text != slot.last_model_text
                    || shape_scale_bits != slot.last_scale_w
                    || half_bits != slot.last_half_w
                    || density.to_bits() != slot.last_density_w
                    || (sensor as u32) != slot.last_sensor;
                if rebuild {
                    let leave_parent = kind == 2 && !parent.is_none();
                    if leave_parent {
                        self.detach_queue.push((e_idx, wp, wq, ws));
                    }
                    self.new_body_queue.push(NewBodyCmd {
                        entity, wp, wq, ws, kind, shape_kind, model_text,
                        half: clean_v(half_raw, Vec3::ZERO),
                        vel: clamp_vec(vel_raw, MAX_LIN_VEL),
                        spin: clamp_vec(spin_raw, MAX_ANG_VEL),
                        density, friction, bounce, g_scale, sensor, upright,
                        parent: if leave_parent { Entity::NONE } else { parent },
                    });
                    continue;
                }

                // Dynamic bodies with a parent detach immediately into world space.
                if kind == 2 && !parent.is_none() {
                    self.detach_queue.push((e_idx, wp, wq, ws));
                    self.phys.set_transform(bid, wp, wq);
                    slot.last_pos_w = vec3_words(wp);
                    slot.last_rot_w = quat_words(wq);
                    slot.last_world_pos_w = slot.last_pos_w;
                    slot.last_world_rot_w = slot.last_rot_w;
                    slot.last_scale_w = vec3_words(ws);
                    slot.last_parent = Entity::NONE;
                } else {
                    let raw_p = read_vec3_w(p_words, pb, po.position);
                    let raw_q = read_quat_w(p_words, pb, po.rotation);
                    let local_changed = pos_bits != slot.last_pos_w
                        || rot_bits != slot.last_rot_w
                        || parent != slot.last_parent;
                    is_regrouped |= parent != slot.last_parent;
                    let world_changed = !parent.is_none()
                        && (vec3_words(wp) != slot.last_world_pos_w
                            || quat_words(wq) != slot.last_world_rot_w);
                    if (local_changed || world_changed)
                        && (raw_p.is_finite() && is_valid_quat(raw_q) || world_changed)
                    {
                        if kind == 1 && dt > 1e-6 {
                            let old_p = self.phys.position(bid).unwrap_or(wp);
                            let old_q = self.phys.rotation(bid).unwrap_or(wq);
                            let delta_p = wp - old_p;
                            if delta_p.length_squared() <= (MAX_KIN_SPEED * dt) * (MAX_KIN_SPEED * dt) {
                                let kv = delta_p / dt;
                                let kw = quat_delta_ang_vel(old_q, wq, dt);
                                if kv.is_finite() && kw.is_finite() {
                                    self.phys.set_velocity(bid, kv, kw);
                                    slot.kin_moved_by_place = true;
                                    self.kin_moving_indices.push(e_idx);
                                }
                            } else {
                                self.phys.set_velocity(bid, Vec3::ZERO, Vec3::ZERO);
                                self.phys.set_transform(bid, wp, wq);
                                slot.kin_moved_by_place = false;
                            }
                        } else {
                            self.phys.set_transform(bid, wp, wq);
                        }
                        slot.last_pos_w = if raw_p.is_finite() { pos_bits } else { slot.last_pos_w };
                        slot.last_rot_w = if is_valid_quat(raw_q) { rot_bits } else { slot.last_rot_w };
                        slot.last_world_pos_w = vec3_words(wp);
                        slot.last_world_rot_w = quat_words(wq);
                        slot.last_parent = parent;
                    } else if kind == 1 && slot.kin_moved_by_place {
                        // Script stopped editing `Place`; stop kinematic velocity and snap exactly.
                        let target_p = vec3_from_words(slot.last_world_pos_w);
                        let target_q = clean_q(quat_from_words(slot.last_world_rot_w));
                        self.phys.set_velocity(bid, Vec3::ZERO, Vec3::ZERO);
                        self.phys.set_transform(bid, target_p, target_q);
                        slot.kin_moved_by_place = false;
                    }
                }

                if vel_bits != slot.last_vel_w || spin_bits != slot.last_spin_w {
                    if vel_raw.is_finite() && spin_raw.is_finite() {
                        self.phys.set_velocity(bid, clamp_vec(vel_raw, MAX_LIN_VEL), clamp_vec(spin_raw, MAX_ANG_VEL));
                        slot.last_vel_w = vel_bits;
                        slot.last_spin_w = spin_bits;
                        if kind == 1 {
                            slot.kin_moved_by_place = false;
                        }
                    }
                }

                if friction.to_bits() != slot.last_friction_w || bounce.to_bits() != slot.last_bounce_w {
                    let mat = Material {
                        friction,
                        restitution: bounce,
                        kind: aero_physics::MAT_STONE,
                        ..Material::default()
                    };
                    self.phys.set_material(bid, mat);
                    slot.last_friction_w = friction.to_bits();
                    slot.last_bounce_w = bounce.to_bits();
                }
                if g_scale.to_bits() != slot.last_gravity_w {
                    self.phys.set_gravity_scale(bid, g_scale);
                    slot.last_gravity_w = g_scale.to_bits();
                }
                slot.last_upright = upright as u32;
            }
        }

        // Remove bodies whose entity disappeared or lost `Body`.
        for i in 0..self.body_slots.len() {
            if self.body_slots[i].active && self.body_slots[i].seen != stamp {
                let bid = self.body_slots[i].body_id;
                if (bid.index as usize) < self.body_to_entity.len() {
                    self.body_to_entity[bid.index as usize] = Entity::NONE;
                }
                self.phys.remove_body(bid);
                if self.body_slots[i].last_sensor != 0 {
                    self.sensor_count = self.sensor_count.saturating_sub(1);
                    self.body_slots[i].last_sensor = 0;
                }
                self.body_slots[i].active = false;
                self.body_slots[i].kin_moved_by_place = false;
            }
        }

        // Write back detached dynamic parents.
        if !self.detach_queue.is_empty() {
            let pt = &mut world.tables_mut()[po.table];
            let stride = pt.stride();
            for &(e_idx, wp, wq, ws) in &self.detach_queue {
                if let Some(row) = pt.row_of(e_idx) {
                    let words = pt.words_mut();
                    let base = row * stride;
                    write_vec3_w(words, base, po.position, wp);
                    write_quat_w(words, base, po.rotation, wq);
                    write_vec3_w(words, base, po.scale, ws);
                    write_entity_w(words, base, po.parent, Entity::NONE);
                }
            }
        }

        // Spawn queued new/rebuilt physics bodies reusing queue capacity.
        let mut new_cmds = std::mem::take(&mut self.new_body_queue);
        is_regrouped |= !new_cmds.is_empty() || !self.detach_queue.is_empty();
        for cmd in new_cmds.drain(..) {
            let ei = cmd.entity.index as usize;
            if ei >= self.body_slots.len() {
                self.body_slots.resize_with(ei + 1, BodySlot::default);
            }
            if self.body_slots[ei].active {
                let old_id = self.body_slots[ei].body_id;
                if (old_id.index as usize) < self.body_to_entity.len() {
                    self.body_to_entity[old_id.index as usize] = Entity::NONE;
                }
                self.phys.remove_body(old_id);
                if self.body_slots[ei].last_sensor != 0 {
                    self.sensor_count = self.sensor_count.saturating_sub(1);
                    self.body_slots[ei].last_sensor = 0;
                }
                self.body_slots[ei].active = false;
            }
            let is_dyn = cmd.kind == 2;
            let sid = self.get_or_build_shape(
                world, cmd.shape_kind, cmd.model_text, is_dyn, cmd.half, cmd.ws,
            );
            self.check_body(world, cmd.entity, cmd.shape_kind, aero_world::Text(cmd.model_text), sid);
            let mut desc = match cmd.kind {
                0 => BodyDesc::static_body(sid, cmd.wp),
                1 => BodyDesc::kinematic(sid, cmd.wp),
                _ => BodyDesc::dynamic(sid, cmd.wp),
            };
            desc.rotation = cmd.wq;
            desc.linear_velocity = cmd.vel;
            desc.angular_velocity = if cmd.upright { Vec3::new(0.0, cmd.spin.y, 0.0) } else { cmd.spin };
            desc.density = cmd.density;
            desc.gravity_scale = cmd.g_scale;
            desc.material.friction = cmd.friction;
            desc.material.restitution = cmd.bounce;
            desc.is_sensor = cmd.sensor;
            let Ok(bid) = self.phys.add_body(desc) else { continue };
            if cmd.sensor {
                self.sensor_count += 1;
            }
            if (bid.index as usize) >= self.body_to_entity.len() {
                self.body_to_entity.resize(bid.index as usize + 1, Entity::NONE);
            }
            self.body_to_entity[bid.index as usize] = cmd.entity;
            let wp_w = vec3_words(cmd.wp);
            let wq_w = quat_words(cmd.wq);
            let old = &self.body_slots[ei];
            let home = if old.entity_gen == cmd.entity.generation { old.home } else { (cmd.wp, cmd.wq) };
            self.body_slots[ei] = BodySlot {
                active: true,
                entity_gen: cmd.entity.generation,
                body_id: bid,
                last_pos_w: wp_w,
                last_rot_w: wq_w,
                last_world_pos_w: wp_w,
                last_world_rot_w: wq_w,
                last_scale_w: vec3_words(cmd.ws),
                last_parent: cmd.parent,
                last_kind: cmd.kind,
                last_shape: cmd.shape_kind,
                last_half_w: vec3_words(cmd.half),
                last_vel_w: vec3_words(cmd.vel),
                last_spin_w: vec3_words(cmd.spin),
                last_density_w: cmd.density.to_bits(),
                last_friction_w: cmd.friction.to_bits(),
                last_bounce_w: cmd.bounce.to_bits(),
                last_gravity_w: cmd.g_scale.to_bits(),
                last_sensor: cmd.sensor as u32,
                last_upright: cmd.upright as u32,
                last_model_text: cmd.model_text,
                kin_moved_by_place: false,
                seen: stamp,
                home,
            };
        }
        self.new_body_queue = new_cmds;
        if is_regrouped && (self.has_any_parent || self.has_carried) {
            self.group_carried(world, po);
        }
    }

    /// Moves the bodies that hang on something, when it was this crate that moved what they hang on.
    pub(crate) fn follow_carriers(&mut self, world: &World, po: PlaceOffsets, dt: f32) {
        let place = &world.tables()[po.table];
        for &index in &self.carried {
            let Some(slot) = self.body_slots.get_mut(index as usize).filter(|s| s.active) else { continue };
            let (at, turn, _) = self.held.get(&index).copied().unwrap_or_else(|| world_transform(place, &po, index));
            let words = (vec3_words(at), quat_words(turn));
            let is_moved = words != (slot.last_world_pos_w, slot.last_world_rot_w);
            if !is_moved && !slot.kin_moved_by_place {
                continue;
            }
            (slot.last_world_pos_w, slot.last_world_rot_w) = words;
            let old = (self.phys.position(slot.body_id).unwrap_or(at), self.phys.rotation(slot.body_id).unwrap_or(turn));
            let speed = (at - old.0) / dt.max(1e-6);
            slot.kin_moved_by_place = is_moved && slot.last_kind == 1 && speed.length() <= MAX_KIN_SPEED;
            if slot.kin_moved_by_place {
                self.phys.set_velocity(slot.body_id, speed, quat_delta_ang_vel(old.1, turn, dt));
            } else {
                self.phys.set_velocity(slot.body_id, Vec3::ZERO, Vec3::ZERO);
                self.phys.set_transform(slot.body_id, at, turn);
            }
        }
    }

    /// What somebody carries must not push them: everything under the same first parent is one group.
    fn group_carried(&mut self, world: &World, po: PlaceOffsets) {
        let place = &world.tables()[po.table];
        let parent = |index: u32| {
            let at = place.row_of(index)? * place.stride();
            Some(read_entity_w(place.words(), at, po.parent)).filter(|p| !p.is_none() && place.row_of(p.index).is_some())
        };
        let mut groups = vec![0; self.body_slots.len()];
        self.has_carried = false;
        self.carried.clear();
        for index in (0..self.body_slots.len()).filter(|i| self.body_slots[*i].active) {
            let first = parent(index as u32).map(|p| (0..32).fold(p.index, |at, _| parent(at).map_or(at, |p| p.index)));
            if let Some(first) = first {
                groups[index] = CARRIED | first;
                if let Some(group) = groups.get_mut(first as usize) {
                    *group = CARRIED | first;
                }
                self.has_carried = true;
                self.carried.push(index as u32);
            }
        }
        for (slot, group) in self.body_slots.iter().zip(groups).filter(|s| s.0.active) {
            self.phys.bodies_ignore_set(slot.body_id, group);
        }
    }
}

/// Marks groups of what is carried. The other numbers belong to ragdolls.
pub(crate) const CARRIED: u32 = 1 << 31;

pub(crate) struct NewBodyCmd {
    pub entity: Entity,
    pub wp: Vec3,
    pub wq: Quat,
    pub ws: Vec3,
    pub kind: u32,
    pub shape_kind: u32,
    pub model_text: u32,
    pub half: Vec3,
    pub vel: Vec3,
    pub spin: Vec3,
    pub density: f32,
    pub friction: f32,
    pub bounce: f32,
    pub g_scale: f32,
    pub sensor: bool,
    pub upright: bool,
    pub parent: Entity,
}
