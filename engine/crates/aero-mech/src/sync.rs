//! Synchronization between `aero_world` component tables and `aero_physics`.

use crate::schema_map::{
    quat_words, read_entity_w, read_f32_w, read_quat_bits, read_quat_w, read_u32, read_vec3_bits,
    read_vec3_w, vec3_words, world_transform, write_entity_w, write_quat_w, write_vec3_w,
    BodyOffsets, ModelOffsets, PlaceOffsets, WalkerOffsets,
};
use crate::{BodySlot, Mechanics, ShapeKey, WalkerSlot};
use aero_math::{Quat, Vec3};
use aero_physics::{
    BodyDesc, CharacterController, CharacterSettings, ConvexHull, Shape,
    ShapeId, trimesh::TriMesh,
};
use aero_world::{Entity, Text, World};

#[inline]
fn clean_f(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

#[inline]
fn clean_v(v: Vec3, fallback: Vec3) -> Vec3 {
    if v.is_finite() { v } else { fallback }
}

#[inline]
fn clean_q(q: Quat) -> Quat {
    if q.x.is_finite() && q.y.is_finite() && q.z.is_finite() && q.w.is_finite() && q.dot(q) > 1e-8 {
        q.normalize()
    } else {
        Quat::IDENTITY
    }
}

/// Flattens orientation to pure yaw around world Y so upright bodies never tip over.
fn upright_quat(q: Quat) -> Quat {
    let fwd = q * -Vec3::Z;
    let flat = Vec3::new(fwd.x, 0.0, fwd.z);
    if flat.length_squared() < 1e-8 {
        return Quat::IDENTITY;
    }
    let yaw = aero_math::atan2(-flat.x, -flat.z);
    Quat::from_axis_angle(Vec3::Y, yaw)
}

impl Mechanics {
    pub(crate) fn get_or_build_shape(
        &mut self,
        world: &World,
        shape_kind: u32,
        model_text: u32,
        is_dynamic: bool,
        half: Vec3,
        scale: Vec3,
    ) -> ShapeId {
        let sx = scale.x.abs().max(1e-4);
        let sy = scale.y.abs().max(1e-4);
        let sz = scale.z.abs().max(1e-4);
        let sc = Vec3::new(sx, sy, sz);
        let key = ShapeKey {
            shape_kind,
            model_text,
            is_dynamic,
            half_bits: vec3_words(half),
            scale_bits: vec3_words(sc),
        };
        if let Some(&sid) = self.shape_cache.get(&key) {
            return sid;
        }
        let model_name = if model_text != 0 { world.texts.get(Text(model_text)) } else { "" };
        let unit_half = Vec3::splat(0.5) * sc;
        let shape = match shape_kind {
            0 => {
                // Model bounds if available, else explicit `half`, else unit box.
                if let Some(md) = self.meshes.as_ref().and_then(|src| (!model_name.is_empty()).then(|| src.mesh(model_name)).flatten()) {
                    let h = (md.bounds.half() * sc).max(Vec3::splat(0.01));
                    Shape::cuboid(h).unwrap_or_else(|_| Shape::Box { half: unit_half })
                } else if half.x > 0.0 && half.y > 0.0 && half.z > 0.0 {
                    Shape::cuboid((half * sc).max(Vec3::splat(0.01))).unwrap_or_else(|_| Shape::Box { half: unit_half })
                } else {
                    Shape::Box { half: unit_half }
                }
            }
            1 => {
                let h = if half.x > 0.0 && half.y > 0.0 && half.z > 0.0 { half * sc } else { unit_half };
                Shape::cuboid(h.max(Vec3::splat(0.01))).unwrap_or_else(|_| Shape::Box { half: unit_half })
            }
            2 => {
                let base_r = if half.x > 0.0 { half.x } else { 0.5 };
                let r = (base_r * sx.max(sy).max(sz)).max(0.01);
                Shape::Sphere { radius: r }
            }
            3 => {
                let base_r = if half.x > 0.0 { half.x } else { 0.5 };
                let base_h = if half.y > 0.0 { half.y } else { 0.5 };
                let r = (base_r * sx.max(sz)).max(0.01);
                let hh = (base_h * sy).max(0.0);
                Shape::Capsule { half_height: hh, radius: r }
            }
            4 => {
                let base_r = if half.x > 0.0 { half.x } else { 0.5 };
                let base_h = if half.y > 0.0 { half.y } else { 0.5 };
                let r = (base_r * sx.max(sz)).max(0.01);
                let hh = (base_h * sy).max(0.01);
                Shape::Cylinder { half_height: hh, radius: r }
            }
            5 => {
                let built = self.meshes.as_ref().and_then(|src| (!model_name.is_empty()).then(|| src.mesh(model_name)).flatten()).and_then(|md| {
                    let pts: Vec<Vec3> = md.vertices.iter().map(|&v| v * sc).collect();
                    ConvexHull::from_points(&pts).ok().map(Shape::ConvexHull)
                });
                built.unwrap_or(Shape::Box { half: unit_half })
            }
            6 => {
                let mesh_opt = self.meshes.as_ref().and_then(|src| (!model_name.is_empty()).then(|| src.mesh(model_name)).flatten());
                if let Some(md) = mesh_opt {
                    let verts: Vec<Vec3> = md.vertices.iter().map(|&v| v * sc).collect();
                    if is_dynamic {
                        ConvexHull::from_points(&verts).ok().map(Shape::ConvexHull)
                            .unwrap_or(Shape::Box { half: unit_half })
                    } else {
                        TriMesh::new(verts, md.indices.to_vec()).ok().map(Shape::TriMesh)
                            .unwrap_or(Shape::Box { half: unit_half })
                    }
                } else {
                    Shape::Box { half: unit_half }
                }
            }
            _ => Shape::Box { half: unit_half },
        };
        let sid = self.phys.add_shape(shape);
        self.shape_cache.insert(key, sid);
        sid
    }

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

        // Read all rows directly from `Table` slices with zero `Value` boxing.
        {
            let tables = world.tables();
            let place_t = &tables[po.table];
            let body_t = &tables[bo.table];
            let model_t = mo.map(|m| &tables[m.table]);
            let b_ents = body_t.entities();
            let b_words = body_t.words();
            let b_stride = body_t.stride();
            let p_words = place_t.words();
            let p_stride = place_t.stride();

            for row in 0..body_len {
                let e_idx = b_ents[row];
                let Some(entity) = world.entity(e_idx) else { continue };
                let Some(p_row) = place_t.row_of(e_idx) else { continue };
                let bb = row * b_stride;
                let pb = p_row * p_stride;

                let kind = read_u32(b_words, bb, bo.kind).min(2);
                let shape_kind = read_u32(b_words, bb, bo.shape);
                let half_raw = read_vec3_w(b_words, bb, bo.half);
                let vel_raw = read_vec3_w(b_words, bb, bo.velocity);
                let spin_raw = read_vec3_w(b_words, bb, bo.spin);
                let density = clean_f(read_f32_w(b_words, bb, bo.density), 400.0).clamp(0.1, 30000.0);
                let friction = clean_f(read_f32_w(b_words, bb, bo.friction), 0.6).clamp(0.0, 5.0);
                let bounce = clean_f(read_f32_w(b_words, bb, bo.bounce), 0.0).clamp(0.0, 1.0);
                let g_scale = clean_f(read_f32_w(b_words, bb, bo.gravity), 1.0).clamp(-10.0, 10.0);
                let sensor = read_u32(b_words, bb, bo.sensor) != 0;
                let upright = read_u32(b_words, bb, bo.upright) != 0;

                let pos_bits = read_vec3_bits(p_words, pb, po.position);
                let rot_bits = read_quat_bits(p_words, pb, po.rotation);
                let scale_bits = read_vec3_bits(p_words, pb, po.scale);
                let parent = read_entity_w(p_words, pb, po.parent);
                let half_bits = read_vec3_bits(b_words, bb, bo.half);
                let vel_bits = read_vec3_bits(b_words, bb, bo.velocity);
                let spin_bits = read_vec3_bits(b_words, bb, bo.spin);
                let model_text = match (mo, model_t) {
                    (Some(m), Some(mt)) => mt.row_of(e_idx).map(|mr| mt.words()[mr * mt.stride() + m.shape]).unwrap_or(0),
                    _ => 0,
                };

                let ei = e_idx as usize;
                let existing = self.body_slots.get(ei).filter(|s| s.active && s.entity_gen == entity.generation);
                if existing.is_none() {
                    // Queue creation so we don't fight borrows of `world.tables()`.
                    let (wp, wq, ws) = if !parent.is_none() {
                        world_transform(place_t, &po, e_idx)
                    } else {
                        (
                            clean_v(read_vec3_w(p_words, pb, po.position), Vec3::ZERO),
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
                        vel: clean_v(vel_raw, Vec3::ZERO),
                        spin: clean_v(spin_raw, Vec3::ZERO),
                        density, friction, bounce, g_scale, sensor, upright,
                        parent: if leave_parent { Entity::NONE } else { parent },
                    });
                    continue;
                }

                let slot = &mut self.body_slots[ei];
                slot.seen = stamp;
                let bid = slot.body_id;
                let kind_changed = kind != slot.last_kind
                    || shape_kind != slot.last_shape
                    || model_text != slot.last_model_text
                    || scale_bits != slot.last_scale_w
                    || half_bits != slot.last_half_w
                    || density.to_bits() != slot.last_density_w
                    || (sensor as u32) != slot.last_sensor;
                if kind_changed {
                    let (wp, wq, ws) = if !parent.is_none() {
                        world_transform(place_t, &po, e_idx)
                    } else {
                        (
                            clean_v(read_vec3_w(p_words, pb, po.position), Vec3::ZERO),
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
                        vel: clean_v(vel_raw, Vec3::ZERO),
                        spin: clean_v(spin_raw, Vec3::ZERO),
                        density, friction, bounce, g_scale, sensor, upright,
                        parent: if leave_parent { Entity::NONE } else { parent },
                    });
                    continue;
                }

                // Dynamic bodies with a parent detach immediately to world space.
                if kind == 2 && !parent.is_none() {
                    let (wp, wq, ws) = world_transform(place_t, &po, e_idx);
                    self.detach_queue.push((e_idx, wp, wq, ws));
                    self.phys.set_transform(bid, wp, wq);
                    slot.last_pos_w = vec3_words(wp);
                    slot.last_rot_w = quat_words(wq);
                    slot.last_scale_w = vec3_words(ws);
                    slot.last_parent = Entity::NONE;
                } else if pos_bits != slot.last_pos_w || rot_bits != slot.last_rot_w || parent != slot.last_parent {
                    let raw_p = read_vec3_w(p_words, pb, po.position);
                    let raw_q = read_quat_w(p_words, pb, po.rotation);
                    if raw_p.is_finite() && raw_q.x.is_finite() && raw_q.y.is_finite() && raw_q.z.is_finite() && raw_q.w.is_finite() && raw_q.dot(raw_q) > 1e-8 {
                        let (wp, wq, _) = if !parent.is_none() {
                            world_transform(place_t, &po, e_idx)
                        } else {
                            (raw_p, raw_q.normalize(), Vec3::ONE)
                        };
                        if kind == 1 && dt > 1e-6 {
                            if let Some(old_p) = self.phys.position(bid) {
                                let kv = (wp - old_p) / dt;
                                if kv.is_finite() {
                                    self.phys.set_velocity(bid, kv, Vec3::ZERO);
                                }
                            }
                        }
                        self.phys.set_transform(bid, wp, wq);
                        slot.last_pos_w = pos_bits;
                        slot.last_rot_w = rot_bits;
                        slot.last_parent = parent;
                    }
                }

                if vel_bits != slot.last_vel_w || spin_bits != slot.last_spin_w {
                    if vel_raw.is_finite() && spin_raw.is_finite() {
                        self.phys.set_velocity(bid, vel_raw, spin_raw);
                        slot.last_vel_w = vel_bits;
                        slot.last_spin_w = spin_bits;
                    }
                }

                if friction.to_bits() != slot.last_friction_w || bounce.to_bits() != slot.last_bounce_w {
                    let mat = aero_physics::Material { friction, restitution: bounce, ..aero_physics::Material::default() };
                    self.phys.set_material(bid, mat);
                    slot.last_friction_w = friction.to_bits();
                    slot.last_bounce_w = bounce.to_bits();
                }
                if g_scale.to_bits() != slot.last_gravity_w {
                    if self.phys.is_valid(bid) {
                        slot.last_gravity_w = g_scale.to_bits();
                    }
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
                self.body_slots[i].active = false;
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

        // Spawn queued new/rebuilt physics bodies.
        let new_cmds = std::mem::take(&mut self.new_body_queue);
        for cmd in new_cmds {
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
            }
            let is_dyn = cmd.kind == 2;
            let sid = self.get_or_build_shape(world, cmd.shape_kind, cmd.model_text, is_dyn, cmd.half, cmd.ws);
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
            if (bid.index as usize) >= self.body_to_entity.len() {
                self.body_to_entity.resize(bid.index as usize + 1, Entity::NONE);
            }
            self.body_to_entity[bid.index as usize] = cmd.entity;
            self.body_slots[ei] = BodySlot {
                active: true,
                entity_gen: cmd.entity.generation,
                body_id: bid,
                last_pos_w: vec3_words(cmd.wp),
                last_rot_w: quat_words(cmd.wq),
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
                seen: stamp,
            };
        }
        self.new_body_queue = Vec::new();
    }

    pub(crate) fn write_bodies_to_world(&mut self, world: &mut World, po: PlaceOffsets, bo: BodyOffsets) {
        // Check if any active dynamic body is awake before calling `words_mut` (keeps version untouched at rest!).
        let mut any_dirty = false;
        for s in &self.body_slots {
            if s.active && s.last_kind == 2 && self.phys.is_asleep(s.body_id) == Some(false) {
                any_dirty = true;
                break;
            }
        }
        if !any_dirty {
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
        let p_stride = pt.stride();
        let b_stride = bt.stride();
        for (ei, s) in self.body_slots.iter_mut().enumerate() {
            if !s.active || s.last_kind != 2 { continue; }
            if self.phys.is_asleep(s.body_id) != Some(false) { continue; }
            let (Some(mut p), Some(mut q), Some(v), Some(mut w)) = (
                self.phys.position(s.body_id),
                self.phys.rotation(s.body_id),
                self.phys.linear_velocity(s.body_id),
                self.phys.angular_velocity(s.body_id),
            ) else { continue };
            if !p.is_finite() { p = Vec3::ZERO; }
            if s.last_upright != 0 {
                q = upright_quat(q);
                w = Vec3::new(0.0, w.y, 0.0);
                self.phys.set_transform(s.body_id, p, q);
                self.phys.set_velocity(s.body_id, v, w);
            }
            let (pw, qw, vw, ww) = (vec3_words(p), quat_words(q), vec3_words(v), vec3_words(w));
            if pw != s.last_pos_w || qw != s.last_rot_w {
                if let Some(prow) = pt.row_of(ei as u32) {
                    let base = prow * p_stride;
                    let words = pt.words_mut();
                    write_vec3_w(words, base, po.position, p);
                    write_quat_w(words, base, po.rotation, q);
                    s.last_pos_w = pw;
                    s.last_rot_w = qw;
                }
            }
            if vw != s.last_vel_w || ww != s.last_spin_w {
                if let Some(brow) = bt.row_of(ei as u32) {
                    let base = brow * b_stride;
                    let words = bt.words_mut();
                    write_vec3_w(words, base, bo.velocity, v);
                    write_vec3_w(words, base, bo.spin, w);
                    s.last_vel_w = vw;
                    s.last_spin_w = ww;
                }
            }
        }
    }

    pub(crate) fn step_walkers(&mut self, world: &mut World, po: PlaceOffsets, wo: WalkerOffsets, dt: f32, gravity: f32) {
        let stamp = self.scan_stamp;
        let len = world.tables()[wo.table].len();
        let mut active_list = Vec::new();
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
                let radius = clean_f(read_f32_w(ww, wb, wo.radius), 0.35).clamp(0.05, 10.0);
                let height = clean_f(read_f32_w(ww, wb, wo.height), 1.8).clamp(0.1, 50.0);
                let step_h = clean_f(read_f32_w(ww, wb, wo.step), 0.35).clamp(0.0, 5.0);
                let slope = clean_f(read_f32_w(ww, wb, wo.slope), 0.87).clamp(0.0, 1.5);
                let wish = clean_v(read_vec3_w(ww, wb, wo.wish), Vec3::ZERO);
                let jump = clean_f(read_f32_w(ww, wb, wo.jump), 0.0).clamp(0.0, 100.0);
                let flying = read_u32(ww, wb, wo.flying) != 0;
                let pos_bits = read_vec3_bits(pw, pb, po.position);
                let pos = clean_v(read_vec3_w(pw, pb, po.position), Vec3::ZERO);

                let ei = e_idx as usize;
                if ei >= self.walker_slots.len() {
                    self.walker_slots.resize_with(ei + 1, WalkerSlot::default);
                }
                let slot = &mut self.walker_slots[ei];
                let half_h = (height * 0.5 - radius).max(0.05);
                if !slot.active || slot.entity_gen != entity.generation {
                    let mut cfg = CharacterSettings::default();
                    cfg.radius = radius;
                    cfg.standing_half_height = half_h;
                    cfg.max_step_height = step_h;
                    cfg.max_slope_angle = slope;
                    *slot = WalkerSlot {
                        active: true, entity_gen: entity.generation, seen: stamp,
                        ctrl: CharacterController::new(cfg, pos),
                        last_pos_w: pos_bits, last_vel_w: [0; 3], last_jump_w: 0, last_grounded: 0,
                    };
                } else {
                    slot.seen = stamp;
                    slot.ctrl.settings.radius = radius;
                    slot.ctrl.settings.standing_half_height = half_h;
                    slot.ctrl.settings.max_step_height = step_h;
                    slot.ctrl.settings.max_slope_angle = slope;
                    if pos_bits != slot.last_pos_w && read_vec3_w(pw, pb, po.position).is_finite() {
                        slot.ctrl.position = pos;
                    }
                }
                let mut desired = if flying { wish } else { Vec3::new(wish.x, slot.ctrl.velocity.y - gravity * dt, wish.z) };
                if jump > 0.0 && (slot.ctrl.grounded || flying) {
                    desired.y = jump;
                }
                let res = slot.ctrl.move_character(&mut self.phys, desired, dt, None);
                active_list.push((e_idx, res.position, res.velocity, res.grounded as u32, jump > 0.0 && (res.velocity.y > 0.0 || flying)));
            }
        }
        for i in 0..self.walker_slots.len() {
            if self.walker_slots[i].active && self.walker_slots[i].seen != stamp {
                self.walker_slots[i].active = false;
            }
        }
        if active_list.is_empty() { return; }
        let tables = world.tables_mut();
        let (pt, wt) = if po.table < wo.table {
            let (l, r) = tables.split_at_mut(wo.table);
            (&mut l[po.table], &mut r[0])
        } else {
            let (l, r) = tables.split_at_mut(po.table);
            (&mut r[0], &mut l[wo.table])
        };
        let (ps, ws) = (pt.stride(), wt.stride());
        for (e_idx, p, v, gr, clear_jump) in active_list {
            let ei = e_idx as usize;
            let s = &mut self.walker_slots[ei];
            if let Some(prow) = pt.row_of(e_idx) {
                let pw = vec3_words(p);
                if pw != s.last_pos_w {
                    write_vec3_w(pt.words_mut(), prow * ps, po.position, p);
                    s.last_pos_w = pw;
                }
            }
            if let Some(wrow) = wt.row_of(e_idx) {
                let vw = vec3_words(v);
                if vw != s.last_vel_w || gr != s.last_grounded || clear_jump {
                    let words = wt.words_mut();
                    let wb = wrow * ws;
                    write_vec3_w(words, wb, wo.velocity, v);
                    words[wb + wo.grounded] = gr;
                    if clear_jump { words[wb + wo.jump] = 0.0f32.to_bits(); s.last_jump_w = 0; }
                    s.last_vel_w = vw;
                    s.last_grounded = gr;
                }
            }
        }
    }
}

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
