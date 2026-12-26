//! Body, one-way platform, conveyor, and writeback synchronization for `aero-mech2d`.

use crate::components::{Conveyor2D, OneWayPlatform};
use crate::schema_map::{
    angle_z_to_quat, clean_f, clean_v2, norm_v2_bits, quat_to_angle_z, read_entity_safe,
    read_quat, read_quat_bits, read_u32, read_vec3, read_vec3_bits, write_quat, write_vec3,
    BodyOffsets, PlaceOffsets,
};
use crate::{BodySlot2D, Mechanics2D, OneWaySlot, ShapeKey2D};
use aero_math::{Vec2, Vec3};
use aero_physics2d::{BodyDesc2D, BodyId2D, Material2D, Shape2D, ShapeId2D};
use aero_script::{row_of, rows, Component, Place, Sprite};
use aero_world::{Entity, World};

const MAX_KIN_SPEED: f32 = 100.0;

impl Mechanics2D {
    pub(crate) fn body_of(&self, e: Entity) -> Option<BodyId2D> {
        if e.is_none() { return None; }
        let s = self.body_slots.get(e.index as usize)?;
        if s.active && s.entity_gen == e.generation { Some(s.body_id) } else { None }
    }

    pub(crate) fn get_or_build_shape(&mut self, shape_kind: u32, half: Vec2, scale: Vec2) -> ShapeId2D {
        let sx = scale.x.abs().max(1e-4);
        let sy = scale.y.abs().max(1e-4);
        let sc = Vec2::new(sx, sy);
        let key = ShapeKey2D {
            shape_kind,
            half_bits: norm_v2_bits(half),
            scale_bits: norm_v2_bits(sc),
        };
        if let Some(&sid) = self.shape_cache.get(&key) {
            return sid;
        }
        let unit = Vec2::splat(0.5) * sc;
        let sh = match shape_kind {
            2 => {
                let r = if half.x > 0.0 { half.x } else { 0.5 * sx.max(sy) }.max(0.01);
                Shape2D::circle(r).unwrap_or(Shape2D::Circle { radius: 0.5 })
            }
            3 => {
                let r = if half.x > 0.0 { half.x } else { 0.35 * sx }.max(0.01);
                let hh = if half.y > 0.0 { half.y } else { 0.45 * sy }.max(0.0);
                Shape2D::capsule(hh, r).unwrap_or(Shape2D::Capsule { half_height: 0.45, radius: 0.35 })
            }
            _ => {
                let h = if half.x > 0.0 && half.y > 0.0 { half } else { unit };
                Shape2D::box_shape(h.max(Vec2::splat(0.01)))
                    .unwrap_or_else(|_| Shape2D::box_shape(Vec2::splat(0.5)).unwrap())
            }
        };
        let sid = self.phys.add_shape(sh);
        self.shape_cache.insert(key, sid);
        sid
    }

    pub(crate) fn stop_idle_kinematics(&mut self) {
        let moving = std::mem::take(&mut self.kin_moving);
        for &ei in &moving {
            if let Some(s) = self.body_slots.get_mut(ei as usize) {
                if s.active && s.last_kind == 1 && s.kin_moved_by_place {
                    let wp = Vec2::new(f32::from_bits(s.last_pos_w[0]), f32::from_bits(s.last_pos_w[1]));
                    self.phys.set_velocity(s.body_id, Vec2::ZERO, 0.0);
                    self.phys.set_transform(s.body_id, wp, f32::from_bits(s.last_angle_w));
                    s.kin_moved_by_place = false;
                }
            }
        }
        self.kin_moving = moving;
        self.kin_moving.clear();
    }

    pub(crate) fn sync_bodies(
        &mut self,
        world: &World,
        po: PlaceOffsets,
        bo: BodyOffsets,
        dt: f32,
        stamp: u32,
    ) {
        let tables = world.tables();
        let pt = &tables[po.table];
        let bt = &tables[bo.table];
        let b_ents = bt.entities();
        let b_words = bt.words();
        let b_stride = bt.stride();
        let p_words = pt.words();
        let p_stride = pt.stride();
        let conv_map = world.table(Conveyor2D::NAME).ok();

        for row in 0..bt.len() {
            let e_idx = b_ents[row];
            let Some(entity) = read_entity_safe(world, e_idx) else { continue };
            let Some(prow) = pt.row_of(e_idx) else { continue };
            let bb = row * b_stride;
            let pb = prow * p_stride;
            let pos_bits = read_vec3_bits(p_words, pb, po.position);
            let rot_bits = read_quat_bits(p_words, pb, po.rotation);
            let scale_bits = read_vec3_bits(p_words, pb, po.scale);
            let kind = read_u32(b_words, bb, bo.kind).min(2);
            let shape_kind = read_u32(b_words, bb, bo.shape);
            let vel_bits = read_vec3_bits(b_words, bb, bo.velocity);
            let spin_bits = read_vec3_bits(b_words, bb, bo.spin);
            let density = clean_f(f32::from_bits(read_u32(b_words, bb, bo.density)), 1.0)
                .clamp(0.05, 30000.0);
            let friction = clean_f(f32::from_bits(read_u32(b_words, bb, bo.friction)), 0.6)
                .clamp(0.0, 5.0);
            let bounce = clean_f(f32::from_bits(read_u32(b_words, bb, bo.bounce)), 0.0)
                .clamp(0.0, 1.0);
            let g_scale = clean_f(f32::from_bits(read_u32(b_words, bb, bo.gravity)), 1.0)
                .clamp(-10.0, 10.0);
            let sensor = read_u32(b_words, bb, bo.sensor) != 0;
            let upright = read_u32(b_words, bb, bo.upright) != 0;
            let surf_speed = conv_map
                .and_then(|ct| ct.row_of(e_idx).map(|r| {
                    clean_f(f32::from_bits(ct.words()[r * ct.stride()]), 0.0).clamp(-100.0, 100.0)
                }))
                .unwrap_or(0.0);

            let pos3 = read_vec3(p_words, pb, po.position);
            let rot_q = read_quat(p_words, pb, po.rotation);
            let scale3 = read_vec3(p_words, pb, po.scale);
            let half3 = read_vec3(b_words, bb, bo.half);
            let vel3 = read_vec3(b_words, bb, bo.velocity);
            let spin3 = read_vec3(b_words, bb, bo.spin);
            let pos2 = clean_v2(Vec2::new(pos3.x, pos3.y), Vec2::ZERO);
            let angle = quat_to_angle_z(rot_q);
            let scale2 = clean_v2(Vec2::new(scale3.x, scale3.y), Vec2::ONE);
            let mut half2 = clean_v2(Vec2::new(half3.x, half3.y), Vec2::ZERO);
            if half2 == Vec2::ZERO {
                // Solid where its picture is.
                if let Some(sprite) = row_of::<Sprite>(world, e_idx) {
                    half2 = clean_v2(sprite.size * scale2 * 0.5, Vec2::ZERO);
                }
            }
            let half_bits = [half2.x.to_bits(), half2.y.to_bits()];
            let vel2 = clean_v2(Vec2::new(vel3.x, vel3.y), Vec2::ZERO);
            let w_z = clean_f(spin3.z, 0.0);

            let ei = e_idx as usize;
            if ei >= self.body_slots.len() {
                self.body_slots.resize_with(ei + 1, BodySlot2D::default);
            }
            let valid_existing = self.body_slots[ei].active
                && self.body_slots[ei].entity_gen == entity.generation;
            let need_spawn = !valid_existing || {
                let s = &self.body_slots[ei];
                kind != s.last_kind
                    || shape_kind != s.last_shape
                    || [scale_bits[0], scale_bits[1]] != s.last_scale_w
                    || [half_bits[0], half_bits[1]] != s.last_half_w
                    || density.to_bits() != s.last_density_w
                    || (sensor as u32) != s.last_sensor
            };
            if need_spawn {
                if self.body_slots[ei].active {
                    let old = self.body_slots[ei].body_id;
                    if (old.index as usize) < self.body_to_entity.len() {
                        self.body_to_entity[old.index as usize] = Entity::NONE;
                    }
                    self.phys.remove_body(old);
                    if self.body_slots[ei].last_sensor != 0 {
                        self.sensor_count = self.sensor_count.saturating_sub(1);
                        self.body_slots[ei].last_sensor = 0;
                    }
                    self.body_slots[ei].active = false;
                }
                let sid = self.get_or_build_shape(shape_kind, half2, scale2);
                let mut desc = match kind {
                    0 => BodyDesc2D::static_body(sid, pos2),
                    1 => BodyDesc2D::kinematic(sid, pos2),
                    _ => BodyDesc2D::dynamic(sid, pos2),
                };
                desc.angle = angle;
                desc.linear_velocity = vel2;
                desc.angular_velocity = if upright { 0.0 } else { w_z };
                desc.density = density;
                desc.gravity_scale = g_scale;
                desc.fixed_rotation = upright;
                desc.material = Material2D {
                    friction, restitution: bounce, rolling_resistance: 0.0, surface_speed: surf_speed,
                };
                desc.is_sensor = sensor;
                let Ok(bid) = self.phys.add_body(desc) else { continue };
                if sensor {
                    self.sensor_count += 1;
                }
                if (bid.index as usize) >= self.body_to_entity.len() {
                    self.body_to_entity.resize(bid.index as usize + 1, Entity::NONE);
                }
                self.body_to_entity[bid.index as usize] = entity;
                self.body_slots[ei] = BodySlot2D {
                    active: true, entity_gen: entity.generation, body_id: bid,
                    last_pos_w: [pos2.x.to_bits(), pos2.y.to_bits()],
                    last_angle_w: angle.to_bits(),
                    last_rot_w: rot_bits,
                    last_z_w: pos_bits[2],
                    last_scale_w: [scale_bits[0], scale_bits[1]],
                    last_kind: kind, last_shape: shape_kind,
                    last_half_w: [half_bits[0], half_bits[1]],
                    last_vel_w: [vel2.x.to_bits(), vel2.y.to_bits()],
                    last_spin_w: w_z.to_bits(),
                    last_density_w: density.to_bits(),
                    last_friction_w: friction.to_bits(),
                    last_bounce_w: bounce.to_bits(),
                    last_gravity_w: g_scale.to_bits(),
                    last_surf_w: surf_speed.to_bits(),
                    last_sensor: sensor as u32,
                    last_upright: upright as u32,
                    kin_moved_by_place: false,
                    seen: stamp,
                };
                continue;
            }
            let s = &mut self.body_slots[ei];
            s.seen = stamp;
            let bid = s.body_id;
            let p2w = [pos_bits[0], pos_bits[1]];
            if (p2w != s.last_pos_w || rot_bits != s.last_rot_w)
                && pos3.x.is_finite() && pos3.y.is_finite()
                && rot_q.x.is_finite() && rot_q.y.is_finite()
                && rot_q.z.is_finite() && rot_q.w.is_finite() && rot_q.dot(rot_q) > 1e-8
            {
                if kind == 1 && dt > 1e-6 {
                    let op = self.phys.position(bid).unwrap_or(pos2);
                    let oa = self.phys.angle(bid).unwrap_or(angle);
                    let dp = pos2 - op;
                    if dp.length_squared() <= (MAX_KIN_SPEED * dt) * (MAX_KIN_SPEED * dt) {
                        let kv = dp / dt;
                        let mut da = angle - oa;
                        while da > aero_math::PI { da -= aero_math::TAU; }
                        while da < -aero_math::PI { da += aero_math::TAU; }
                        self.phys.set_velocity(bid, kv, da / dt);
                        s.kin_moved_by_place = true;
                        self.kin_moving.push(e_idx);
                    } else {
                        self.phys.set_velocity(bid, Vec2::ZERO, 0.0);
                        self.phys.set_transform(bid, pos2, angle);
                        s.kin_moved_by_place = false;
                    }
                } else {
                    self.phys.set_transform(bid, pos2, angle);
                }
                s.last_pos_w = p2w;
                s.last_rot_w = rot_bits;
                s.last_angle_w = angle.to_bits();
                s.last_z_w = pos_bits[2];
            } else if kind == 1 && s.kin_moved_by_place {
                let tp = Vec2::new(f32::from_bits(s.last_pos_w[0]), f32::from_bits(s.last_pos_w[1]));
                self.phys.set_velocity(bid, Vec2::ZERO, 0.0);
                self.phys.set_transform(bid, tp, f32::from_bits(s.last_angle_w));
                s.kin_moved_by_place = false;
            }
            if ([vel_bits[0], vel_bits[1]] != s.last_vel_w || spin_bits[2] != s.last_spin_w)
                && vel3.x.is_finite() && vel3.y.is_finite() && spin3.z.is_finite()
            {
                self.phys.set_velocity(bid, vel2, if upright { 0.0 } else { w_z });
                s.last_vel_w = [vel2.x.to_bits(), vel2.y.to_bits()];
                s.last_spin_w = w_z.to_bits();
                if kind == 1 { s.kin_moved_by_place = false; }
            }
            if friction.to_bits() != s.last_friction_w
                || bounce.to_bits() != s.last_bounce_w
                || surf_speed.to_bits() != s.last_surf_w
            {
                self.phys.set_material(bid, Material2D {
                    friction, restitution: bounce, rolling_resistance: 0.0, surface_speed: surf_speed,
                });
                s.last_friction_w = friction.to_bits();
                s.last_bounce_w = bounce.to_bits();
                s.last_surf_w = surf_speed.to_bits();
            }
            if g_scale.to_bits() != s.last_gravity_w {
                self.phys.set_gravity_scale(bid, g_scale);
                s.last_gravity_w = g_scale.to_bits();
            }
            if (upright as u32) != s.last_upright {
                self.phys.set_fixed_rotation(bid, upright, density);
                s.last_upright = upright as u32;
            }
        }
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
    }

    pub(crate) fn sync_one_way(&mut self, world: &World, stamp: u32) {
        if world.table(OneWayPlatform::NAME).is_err() {
            for s in self.one_way_slots.drain(..) { self.phys.remove_body(s.body_id); }
            return;
        }
        let (ents, list) = rows::<OneWayPlatform>(world);
        for (row, ow) in list.iter().enumerate() {
            let Some(ea) = read_entity_safe(world, ents[row]) else { continue };
            let Some(place) = row_of::<Place>(world, ents[row]) else { continue };
            let hw = clean_f(ow.half_width, 2.0).clamp(0.05, 1000.0);
            let p2 = clean_v2(Vec2::new(place.position.x, place.position.y), Vec2::ZERO);
            let ang = quat_to_angle_z(place.rotation);
            if let Some(s) = self.one_way_slots.iter_mut().find(|s| s.entity == ea) {
                s.seen = stamp;
                if s.half_w.to_bits() != hw.to_bits() {
                    self.phys.remove_body(s.body_id);
                    let Ok(sh) = Shape2D::one_way(Vec2::new(-hw, 0.0), Vec2::new(hw, 0.0)) else { continue };
                    let sid = self.phys.add_shape(sh);
                    let mut bd = BodyDesc2D::static_body(sid, p2);
                    bd.angle = ang;
                    let Ok(bid) = self.phys.add_body(bd) else { continue };
                    s.body_id = bid;
                    s.half_w = hw;
                } else {
                    self.phys.set_transform(s.body_id, p2, ang);
                }
            } else {
                let Ok(sh) = Shape2D::one_way(Vec2::new(-hw, 0.0), Vec2::new(hw, 0.0)) else { continue };
                let sid = self.phys.add_shape(sh);
                let mut bd = BodyDesc2D::static_body(sid, p2);
                bd.angle = ang;
                let Ok(bid) = self.phys.add_body(bd) else { continue };
                self.one_way_slots.push(OneWaySlot { entity: ea, body_id: bid, half_w: hw, seen: stamp });
            }
        }
        let mut i = 0;
        while i < self.one_way_slots.len() {
            if self.one_way_slots[i].seen != stamp {
                self.phys.remove_body(self.one_way_slots[i].body_id);
                self.one_way_slots.swap_remove(i);
            } else { i += 1; }
        }
    }

    pub(crate) fn write_bodies(&mut self, world: &mut World, po: PlaceOffsets, bo: BodyOffsets) {
        let active = self.phys.active_indices();
        if active.is_empty() && self.prev_awake.is_empty() {
            return;
        }
        let tables = world.tables_mut();
        let (pt, bt) = if po.table < bo.table {
            let (l, r) = tables.split_at_mut(bo.table);
            (&mut l[po.table], &mut r[0])
        } else {
            let (l, r) = tables.split_at_mut(po.table);
            (&mut r[0], &mut l[bo.table])
        };
        let (ps, bs) = (pt.stride(), bt.stride());
        let b2e = &self.body_to_entity;

        // Zero velocity/spin in World for bodies that transitioned awake -> asleep.
        for &bi in &self.prev_awake {
            let i = bi as usize;
            if !self.phys.is_slot_asleep(i) { continue; }
            let Some(&entity) = b2e.get(i) else { continue };
            if entity.is_none() { continue; }
            let Some(s) = self.body_slots.get_mut(entity.index as usize) else { continue };
            if !s.active || s.entity_gen != entity.generation || s.body_id.index != bi || s.last_kind != 2 {
                continue;
            }
            let (Some(p), Some(a)) = (self.phys.position(s.body_id), self.phys.angle(s.body_id)) else {
                continue;
            };
            let (pw, aw) = ([p.x.to_bits(), p.y.to_bits()], a.to_bits());
            if pw != s.last_pos_w || aw != s.last_angle_w {
                if let Some(prow) = pt.row_of(entity.index) {
                    let q = angle_z_to_quat(a);
                    let base = prow * ps;
                    let words = pt.words_mut();
                    write_vec3(words, base, po.position, Vec3::new(p.x, p.y, f32::from_bits(s.last_z_w)));
                    write_quat(words, base, po.rotation, q);
                    s.last_pos_w = pw;
                    s.last_angle_w = aw;
                    s.last_rot_w = [q.x.to_bits(), q.y.to_bits(), q.z.to_bits(), q.w.to_bits()];
                }
            }
            let z2 = [0.0f32.to_bits(), 0.0f32.to_bits()];
            let zw = 0.0f32.to_bits();
            if s.last_vel_w != z2 || s.last_spin_w != zw {
                if let Some(brow) = bt.row_of(entity.index) {
                    let base = brow * bs;
                    let words = bt.words_mut();
                    write_vec3(words, base, bo.velocity, Vec3::ZERO);
                    write_vec3(words, base, bo.spin, Vec3::ZERO);
                    s.last_vel_w = z2;
                    s.last_spin_w = zw;
                }
            }
        }

        self.prev_awake.clear();
        for &bi in active {
            let i = bi as usize;
            if !self.phys.is_slot_alive(i) { continue; }
            let Some(&entity) = b2e.get(i) else { continue };
            if entity.is_none() { continue; }
            let Some(s) = self.body_slots.get_mut(entity.index as usize) else { continue };
            if !s.active || s.entity_gen != entity.generation || s.body_id.index != bi {
                continue;
            }
            let need_dyn = s.last_kind == 2 && !self.phys.is_slot_asleep(i);
            let need_kin = s.last_kind == 1 && !s.kin_moved_by_place;
            if !need_dyn && !need_kin { continue; }
            if need_dyn { self.prev_awake.push(bi); }
            let (Some(p), Some(a), Some(v), Some(w)) = (
                self.phys.position(s.body_id), self.phys.angle(s.body_id),
                self.phys.linear_velocity(s.body_id), self.phys.angular_velocity(s.body_id),
            ) else { continue };
            let pw = [p.x.to_bits(), p.y.to_bits()];
            let aw = a.to_bits();
            if pw != s.last_pos_w || aw != s.last_angle_w {
                if let Some(prow) = pt.row_of(entity.index) {
                    let q = angle_z_to_quat(a);
                    let base = prow * ps;
                    let words = pt.words_mut();
                    write_vec3(words, base, po.position, Vec3::new(p.x, p.y, f32::from_bits(s.last_z_w)));
                    write_quat(words, base, po.rotation, q);
                    s.last_pos_w = pw;
                    s.last_angle_w = aw;
                    s.last_rot_w = [q.x.to_bits(), q.y.to_bits(), q.z.to_bits(), q.w.to_bits()];
                }
            }
            let vw = [v.x.to_bits(), v.y.to_bits()];
            let ww = w.to_bits();
            if vw != s.last_vel_w || ww != s.last_spin_w {
                if let Some(brow) = bt.row_of(entity.index) {
                    let base = brow * bs;
                    let words = bt.words_mut();
                    write_vec3(words, base, bo.velocity, Vec3::new(v.x, v.y, 0.0));
                    write_vec3(words, base, bo.spin, Vec3::new(0.0, 0.0, w));
                    s.last_vel_w = vw;
                    s.last_spin_w = ww;
                }
            }
        }
    }
}
