//! Safe, checksummed binary snapshot save/load for `Mechanics`.

use crate::{BodySlot, Mechanics, ShapeKey, WalkerSlot};
use aero_math::{Quat, Vec3};
use aero_physics::{
    BodyId, CharacterController, CharacterSettings, ShapeId, World as PhysWorld, WorldSettings,
};
use aero_world::{Entity, World};
use std::collections::BTreeMap;

const MAGIC: &[u8; 8] = b"AEROMECH";
const VERSION: u32 = 11;
const MAX_BYTES: usize = 256 * 1024 * 1024;
const MAX_ITEMS: usize = 4_000_000;

/// Writes behind what is in the list already.
pub(crate) struct W { buf: Vec<u8>, from: usize }
impl W {
    pub(crate) fn new(mut buf: Vec<u8>) -> Self {
        let from = buf.len();
        buf.extend_from_slice(MAGIC);
        buf.extend_from_slice(&VERSION.to_le_bytes());
        Self { buf, from }
    }
    pub(crate) fn bool(&mut self, v: bool) { self.buf.push(if v { 1 } else { 0 }); }
    pub(crate) fn i32(&mut self, v: i32) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    pub(crate) fn u32(&mut self, v: u32) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    pub(crate) fn u64(&mut self, v: u64) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    pub(crate) fn f32(&mut self, v: f32) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    pub(crate) fn f32_slice(&mut self, s: &[f32]) {
        if cfg!(target_endian = "little") && !s.is_empty() {
            let bytes = unsafe { std::slice::from_raw_parts(s.as_ptr().cast::<u8>(), s.len() * 4) };
            self.buf.extend_from_slice(bytes);
        } else {
            for &v in s { self.f32(v); }
        }
    }
    pub(crate) fn bytes(&mut self, s: &[u8]) { self.buf.extend_from_slice(s); }
    pub(crate) fn reserve(&mut self, extra: usize) { self.buf.reserve(extra); }
    pub(crate) fn vec3(&mut self, v: Vec3) { self.buf.extend_from_slice([v.x, v.y, v.z].map(f32::to_le_bytes).as_flattened()); }
    pub(crate) fn quat(&mut self, q: Quat) { self.buf.extend_from_slice([q.x, q.y, q.z, q.w].map(f32::to_le_bytes).as_flattened()); }
    /// What `write` adds, behind its length.
    pub(crate) fn part(&mut self, write: impl FnOnce(&mut Vec<u8>)) {
        let at = self.buf.len();
        self.u32(0);
        write(&mut self.buf);
        let length = (self.buf.len() - at - 4) as u32;
        self.buf[at..at + 4].copy_from_slice(&length.to_le_bytes());
    }
    pub(crate) fn finish(mut self) -> Vec<u8> {
        let sum = aero_math::checksum(&self.buf[self.from..]);
        self.buf.extend_from_slice(&sum.to_le_bytes());
        self.buf
    }
}

pub(crate) struct R<'a> { pub data: &'a [u8], pub pos: usize }
impl<'a> R<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Result<Self, String> {
        if data.len() > MAX_BYTES { return Err("mech snapshot exceeds maximum size".into()); }
        if data.len() < 20 { return Err("mech snapshot too short".into()); }
        if &data[0..8] != MAGIC { return Err("invalid mech snapshot magic".into()); }
        let end = data.len() - 8;
        let mut eb = [0u8; 8];
        eb.copy_from_slice(&data[end..]);
        if !aero_math::is_sound(&data[..end], u64::from_le_bytes(eb)) { return Err("mech snapshot checksum mismatch".into()); }
        let mut r = Self { data: &data[..end], pos: 8 };
        if r.u32()? != VERSION { return Err("unsupported mech snapshot version".into()); }
        Ok(r)
    }
    pub(crate) fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self.pos.checked_add(n).ok_or("mech snapshot overflow")?;
        if end > self.data.len() { return Err("unexpected end of mech snapshot".into()); }
        let s = &self.data[self.pos..end];
        self.pos = end;
        Ok(s)
    }
    pub(crate) fn bool(&mut self) -> Result<bool, String> {
        match self.take(1)?[0] {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err("invalid bool byte".into()),
        }
    }
    pub(crate) fn i32(&mut self) -> Result<i32, String> {
        let mut b = [0u8; 4]; b.copy_from_slice(self.take(4)?); Ok(i32::from_le_bytes(b))
    }
    pub(crate) fn u32(&mut self) -> Result<u32, String> {
        let mut b = [0u8; 4]; b.copy_from_slice(self.take(4)?); Ok(u32::from_le_bytes(b))
    }
    pub(crate) fn u64(&mut self) -> Result<u64, String> {
        let mut b = [0u8; 8]; b.copy_from_slice(self.take(8)?); Ok(u64::from_le_bytes(b))
    }
    pub(crate) fn f32(&mut self) -> Result<f32, String> {
        let mut b = [0u8; 4]; b.copy_from_slice(self.take(4)?);
        let v = f32::from_le_bytes(b);
        if !v.is_finite() { return Err("non-finite float in mech snapshot".into()); }
        Ok(v)
    }
    pub(crate) fn f32_vec(&mut self, count: usize) -> Result<Vec<f32>, String> {
        let mut out: Vec<f32> = Vec::with_capacity(count);
        if cfg!(target_endian = "little") && count > 0 {
            let raw = self.take(count.checked_mul(4).ok_or("mech snapshot overflow")?)?;
            out.resize(count, 0.0f32);
            unsafe {
                std::ptr::copy_nonoverlapping(raw.as_ptr(), out.as_mut_ptr().cast::<u8>(), raw.len());
            }
            if !out.iter().all(|v| v.is_finite()) {
                return Err("non-finite float in mech snapshot".into());
            }
        } else {
            for _ in 0..count { out.push(self.f32()?); }
        }
        Ok(out)
    }
    pub(crate) fn vec3(&mut self) -> Result<Vec3, String> {
        Ok(Vec3::new(self.f32()?, self.f32()?, self.f32()?))
    }
    pub(crate) fn quat(&mut self) -> Result<Quat, String> {
        let q = Quat::new(self.f32()?, self.f32()?, self.f32()?, self.f32()?);
        let len2 = q.dot(q);
        if len2 < 1e-6 {
            return Err("degenerate quaternion in mech snapshot".into());
        }
        // Preserve exact IEEE-754 bits for already-normalized quaternions.
        if (len2 - 1.0).abs() <= 1e-4 { Ok(q) } else { Ok(q.normalize()) }
    }
    pub(crate) fn count(&mut self) -> Result<usize, String> {
        let n = self.u32()? as usize;
        if n > MAX_ITEMS { return Err("mech snapshot count exceeds limit".into()); }
        Ok(n)
    }
}

pub(crate) fn save_mech(m: &Mechanics, out: &mut Vec<u8>) {
    let mut w = W::new(std::mem::take(out));
    w.part(|out| m.phys.snapshot_to(out));
    w.u64(m.last_place_ver);
    w.u64(m.last_body_ver);
    w.u64(m.last_walker_ver);
    w.u64(m.last_model_ver);
    w.u64(m.last_sky_ver);
    w.bool(m.has_synced);
    w.u32(m.scan_stamp);
    w.f32(m.last_gravity);
    w.u32(m.ev_hit);
    w.u32(m.ev_enter);
    w.u32(m.ev_leave);

    w.u32(m.body_slots.len() as u32);
    for s in &m.body_slots {
        w.bool(s.active);
        if s.active {
            w.u32(s.entity_gen);
            w.u32(s.body_id.index);
            w.u32(s.body_id.gen);
            for &x in &s.last_pos_w { w.u32(x); }
            for &x in &s.last_rot_w { w.u32(x); }
            for &x in &s.last_world_pos_w { w.u32(x); }
            for &x in &s.last_world_rot_w { w.u32(x); }
            for &x in &s.last_scale_w { w.u32(x); }
            w.u32(s.last_parent.index); w.u32(s.last_parent.generation);
            w.u32(s.last_kind); w.u32(s.last_shape);
            for &x in &s.last_half_w { w.u32(x); }
            for &x in &s.last_vel_w { w.u32(x); }
            for &x in &s.last_spin_w { w.u32(x); }
            w.u32(s.last_density_w); w.u32(s.last_friction_w);
            w.u32(s.last_bounce_w); w.u32(s.last_gravity_w);
            w.u32(s.last_sensor); w.u32(s.last_upright);
            w.u32(s.last_model_text);
            w.bool(s.kin_moved_by_place);
            w.u32(s.seen);
        }
    }

    w.u32(m.walker_slots.len() as u32);
    for s in &m.walker_slots {
        w.bool(s.active);
        if s.active {
            w.u32(s.entity_gen);
            w.u32(s.seen);
            w.vec3(s.ctrl.position);
            w.vec3(s.ctrl.velocity);
            w.bool(s.ctrl.grounded);
            w.bool(s.ctrl.crouching);
            w.vec3(s.ctrl.ground_normal);
            w.u32(s.ctrl.ground_body.index);
            w.u32(s.ctrl.ground_body.gen);
            w.vec3(s.ctrl.last_platform_pos);
            w.quat(s.ctrl.last_platform_rot);
            w.f32(s.ctrl.settings.radius);
            w.f32(s.ctrl.settings.standing_half_height);
            w.f32(s.ctrl.settings.max_step_height);
            w.f32(s.ctrl.settings.max_slope_angle);
            for &x in &s.last_pos_w { w.u32(x); }
            for &x in &s.last_vel_w { w.u32(x); }
            w.u32(s.last_jump_w);
            w.u32(s.last_grounded);
            w.vec3(s.shove);
            w.f32(s.step_dist);
            w.vec3(s.step_last_pos);
            w.bool(s.was_grounded);
            w.f32(s.prev_vy);
            w.u32(s.sensors.len() as u32);
            for &e in &s.sensors {
                w.u32(e.index);
                w.u32(e.generation);
            }
        }
    }

    w.u32(m.body_to_entity.len() as u32);
    for e in &m.body_to_entity {
        w.u32(e.index);
        w.u32(e.generation);
    }

    w.u32(m.shape_cache.len() as u32);
    for (k, sid) in &m.shape_cache {
        w.u32(k.shape_kind);
        w.u32(k.model_text);
        w.bool(k.is_dynamic);
        for &x in &k.half_bits { w.u32(x); }
        for &x in &k.scale_bits { w.u32(x); }
        w.u32(sid.index);
        w.u32(sid.gen);
    }

    w.u32(m.kin_moving_indices.len() as u32);
    for &ei in &m.kin_moving_indices {
        w.u32(ei);
    }
    m.save_ground(&mut w);
    m.save_ground_props(&mut w);
    crate::snapshot_extra::save_extras(m, &mut w);
    *out = w.finish();
}

pub(crate) fn load_mech(m: &mut Mechanics, world: &World, data: &[u8]) -> Result<(), String> {
    let mut r = R::new(data)?;
    let phys_len = r.u32()? as usize;
    if phys_len > MAX_BYTES { return Err("embedded physics snapshot too large".into()); }
    let phys_bytes = r.take(phys_len)?;
    let mut phys = PhysWorld::new(WorldSettings::default());
    phys.restore(phys_bytes).map_err(|e| format!("physics restore failed: {e}"))?;

    let last_place_ver = r.u64()?;
    let last_body_ver = r.u64()?;
    let last_walker_ver = r.u64()?;
    let last_model_ver = r.u64()?;
    let last_sky_ver = r.u64()?;
    let has_synced = r.bool()?;
    let scan_stamp = r.u32()?;
    let last_gravity = r.f32()?;
    let ev_hit = r.u32()?;
    let ev_enter = r.u32()?;
    let ev_leave = r.u32()?;

    let bn = r.count()?;
    let mut body_slots = Vec::with_capacity(bn);
    for _ in 0..bn {
        if !r.bool()? {
            body_slots.push(BodySlot::default());
            continue;
        }
        let entity_gen = r.u32()?;
        let body_id = BodyId { index: r.u32()?, gen: r.u32()? };
        // Something broken has pieces and no body of its own.
        if body_id != BodyId::INVALID && !phys.is_valid(body_id) {
            return Err("body slot references invalid physics body".into());
        }
        let last_pos_w = [r.u32()?, r.u32()?, r.u32()?];
        let last_rot_w = [r.u32()?, r.u32()?, r.u32()?, r.u32()?];
        let last_world_pos_w = [r.u32()?, r.u32()?, r.u32()?];
        let last_world_rot_w = [r.u32()?, r.u32()?, r.u32()?, r.u32()?];
        let last_scale_w = [r.u32()?, r.u32()?, r.u32()?];
        let last_parent = Entity { index: r.u32()?, generation: r.u32()? };
        let last_kind = r.u32()?;
        let last_shape = r.u32()?;
        let last_half_w = [r.u32()?, r.u32()?, r.u32()?];
        let last_vel_w = [r.u32()?, r.u32()?, r.u32()?];
        let last_spin_w = [r.u32()?, r.u32()?, r.u32()?];
        let last_density_w = r.u32()?;
        let last_friction_w = r.u32()?;
        let last_bounce_w = r.u32()?;
        let last_gravity_w = r.u32()?;
        let last_sensor = r.u32()?;
        let last_upright = r.u32()?;
        let last_model_text = r.u32()?;
        let kin_moved_by_place = r.bool()?;
        let seen = r.u32()?;
        body_slots.push(BodySlot {
            active: true, entity_gen, body_id,
            last_pos_w, last_rot_w, last_world_pos_w, last_world_rot_w,
            last_scale_w, last_parent, last_kind, last_shape,
            last_half_w, last_vel_w, last_spin_w,
            last_density_w, last_friction_w, last_bounce_w, last_gravity_w,
            last_sensor, last_upright, last_model_text, kin_moved_by_place, seen,
        });
    }

    let wn = r.count()?;
    let mut walker_slots = Vec::with_capacity(wn);
    for _ in 0..wn {
        if !r.bool()? {
            walker_slots.push(WalkerSlot::default());
            continue;
        }
        let entity_gen = r.u32()?;
        let seen = r.u32()?;
        let pos = r.vec3()?;
        let vel = r.vec3()?;
        let grounded = r.bool()?;
        let crouching = r.bool()?;
        let ground_normal = r.vec3()?;
        let mut ground_body = BodyId { index: r.u32()?, gen: r.u32()? };
        if ground_body.is_valid() && !phys.is_valid(ground_body) {
            ground_body = BodyId::INVALID;
        }
        let last_platform_pos = r.vec3()?;
        let last_platform_rot = r.quat()?;
        let radius = r.f32()?;
        let half_h = r.f32()?;
        let step = r.f32()?;
        let slope = r.f32()?;
        let last_pos_w = [r.u32()?, r.u32()?, r.u32()?];
        let last_vel_w = [r.u32()?, r.u32()?, r.u32()?];
        let last_jump_w = r.u32()?;
        let last_grounded = r.u32()?;
        let shove = r.vec3()?;
        let step_dist = r.f32()?;
        let step_last_pos = r.vec3()?;
        let was_grounded = r.bool()?;
        let prev_vy = r.f32()?;
        let sens_n = r.count()?;
        let mut sensors = Vec::with_capacity(sens_n);
        for _ in 0..sens_n {
            sensors.push(Entity { index: r.u32()?, generation: r.u32()? });
        }
        sensors.sort_unstable_by_key(|e| (e.index, e.generation));
        sensors.dedup();
        let mut settings = CharacterSettings::default();
        settings.radius = radius.max(0.05);
        settings.standing_half_height = half_h.max(0.05);
        settings.max_step_height = step.max(0.0);
        settings.max_slope_angle = slope.clamp(0.0, 1.5);
        let mut ctrl = CharacterController::new(settings, pos);
        ctrl.velocity = vel;
        ctrl.grounded = grounded;
        ctrl.crouching = crouching;
        ctrl.ground_normal = ground_normal;
        ctrl.ground_body = ground_body;
        ctrl.last_platform_pos = last_platform_pos;
        ctrl.last_platform_rot = last_platform_rot;
        walker_slots.push(WalkerSlot {
            active: true, entity_gen, seen, ctrl,
            last_pos_w, last_vel_w, last_jump_w, last_grounded, shove,
            step_dist, step_last_pos, was_grounded, prev_vy, sensors,
        });
    }

    let b2e_n = r.count()?;
    let mut body_to_entity = Vec::with_capacity(b2e_n);
    for _ in 0..b2e_n {
        body_to_entity.push(Entity { index: r.u32()?, generation: r.u32()? });
    }

    let sc_n = r.count()?;
    let mut shape_cache = BTreeMap::new();
    for _ in 0..sc_n {
        let shape_kind = r.u32()?;
        let model_text = r.u32()?;
        let is_dynamic = r.bool()?;
        let half_bits = [r.u32()?, r.u32()?, r.u32()?];
        let scale_bits = [r.u32()?, r.u32()?, r.u32()?];
        let sid = ShapeId { index: r.u32()?, gen: r.u32()? };
        if phys.shape(sid).is_none() {
            return Err("shape cache references missing physics shape".into());
        }
        shape_cache.insert(
            ShapeKey { shape_kind, model_text, is_dynamic, half_bits, scale_bits },
            sid,
        );
    }

    let km_n = r.count()?;
    let mut kin_moving_indices = Vec::with_capacity(km_n);
    for _ in 0..km_n {
        let ei = r.u32()?;
        if (ei as usize) >= body_slots.len() {
            return Err("kinematic tracking index out of bounds".into());
        }
        kin_moving_indices.push(ei);
    }

    let ground = crate::ground::load_ground(&mut r, &phys)?;
    let (ground_props, felled_trees, felled_hidden, felled_version) =
        crate::ground_props::load_ground_props(&mut r, &phys)?;
    crate::snapshot_extra::load_extras(m, &mut r)?;
    if r.pos != r.data.len() {
        return Err("trailing bytes in mech snapshot".into());
    }

    m.phys = phys;
    m.last_place_ver = last_place_ver;
    m.last_body_ver = last_body_ver;
    m.last_walker_ver = last_walker_ver;
    m.last_model_ver = last_model_ver;
    m.last_sky_ver = last_sky_ver;
    m.has_synced = has_synced;
    m.scan_stamp = scan_stamp;
    m.last_gravity = last_gravity;
    m.ev_hit = ev_hit;
    m.ev_enter = ev_enter;
    m.ev_leave = ev_leave;
    m.has_carried = m.phys.bodies.ignore_group.iter().any(|g| g & crate::sync::CARRIED != 0);
    m.body_slots = body_slots;
    m.walker_slots = walker_slots;
    m.body_to_entity = body_to_entity;
    m.shape_cache = shape_cache;
    m.ground = ground;
    m.ground_props = ground_props;
    m.felled_trees = felled_trees;
    m.felled_hidden = felled_hidden;
    m.felled_version = felled_version;
    m.impacts.clear();
    m.footsteps.clear();
    m.kin_moving_indices = kin_moving_indices;
    m.detach_queue.clear();
    m.new_body_queue.clear();
    m.walker_step_queue.clear();
    m.place_cache.clear();
    m.dirty_place_rows.clear();
    m.prev_awake.clear();
    m.prev_awake.extend_from_slice(m.phys.awake_indices());
    m.sensor_count = m.body_slots.iter().filter(|s| s.active && s.last_sensor != 0).count();
    m.has_walker_sensors = m.walker_slots.iter().any(|s| s.active && !s.sensors.is_empty());
    m.rubble_ver = m.rubble_ver.wrapping_add(1);
    m.last_piece_count = m.rubble.values().map(|r| r.pieces.len()).sum();
    m.offsets.resolve(world);
    Ok(())
}
