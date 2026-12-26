//! Checksummed binary snapshot save/load for `Mechanics2D`.

use crate::joints::JointSlot2D;
use crate::tilemap::{TileMapData, TileMapSlot};
use crate::{BodySlot2D, Mechanics2D, OneWaySlot, ShapeKey2D, WalkerSlot2D};
use aero_math::Vec2;
use aero_physics2d::{
    BodyId2D, JointId2D, PlatformerController2D, PlatformerSettings2D, ShapeId2D, World2D,
    WorldSettings2D,
};
use aero_world::{Entity, World};
use std::collections::BTreeMap;

const MAGIC: &[u8; 8] = b"AEROM2D\0";
const VERSION: u32 = 2;
const MAX_BYTES: usize = 256 * 1024 * 1024;
const MAX_ITEMS: usize = 4_000_000;

struct W { buf: Vec<u8> }
impl W {
    fn new() -> Self {
        let mut buf = Vec::with_capacity(1024);
        buf.extend_from_slice(MAGIC);
        buf.extend_from_slice(&VERSION.to_le_bytes());
        Self { buf }
    }
    fn bool(&mut self, v: bool) { self.buf.push(if v { 1 } else { 0 }); }
    fn u32(&mut self, v: u32) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    fn u64(&mut self, v: u64) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    fn f32(&mut self, v: f32) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    fn vec2(&mut self, v: Vec2) { self.f32(v.x); self.f32(v.y); }
    fn entity(&mut self, e: Entity) { self.u32(e.index); self.u32(e.generation); }
    fn bytes(&mut self, b: &[u8]) { self.u32(b.len() as u32); self.buf.extend_from_slice(b); }
    fn finish(mut self) -> Vec<u8> {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for &b in &self.buf { h ^= b as u64; h = h.wrapping_mul(0x100_0000_01b3); }
        self.buf.extend_from_slice(&h.to_le_bytes());
        self.buf
    }
}

struct R<'a> { data: &'a [u8], pos: usize }
impl<'a> R<'a> {
    fn new(data: &'a [u8]) -> Result<Self, String> {
        if data.len() > MAX_BYTES { return Err("mech2d snapshot too large".into()); }
        if data.len() < 20 { return Err("mech2d snapshot too short".into()); }
        if &data[0..8] != MAGIC { return Err("invalid mech2d magic".into()); }
        let end = data.len() - 8;
        let mut eb = [0u8; 8];
        eb.copy_from_slice(&data[end..]);
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for &b in &data[..end] { h ^= b as u64; h = h.wrapping_mul(0x100_0000_01b3); }
        if h != u64::from_le_bytes(eb) { return Err("mech2d checksum mismatch".into()); }
        let mut r = Self { data: &data[..end], pos: 8 };
        if r.u32()? != VERSION { return Err("unsupported mech2d version".into()); }
        Ok(r)
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self.pos.checked_add(n).ok_or("mech2d overflow")?;
        if end > self.data.len() { return Err("unexpected end of mech2d snapshot".into()); }
        let s = &self.data[self.pos..end];
        self.pos = end;
        Ok(s)
    }
    fn bool(&mut self) -> Result<bool, String> {
        match self.take(1)?[0] { 0 => Ok(false), 1 => Ok(true), _ => Err("invalid bool".into()) }
    }
    fn u32(&mut self) -> Result<u32, String> {
        let mut b = [0u8; 4]; b.copy_from_slice(self.take(4)?); Ok(u32::from_le_bytes(b))
    }
    fn u64(&mut self) -> Result<u64, String> {
        let mut b = [0u8; 8]; b.copy_from_slice(self.take(8)?); Ok(u64::from_le_bytes(b))
    }
    fn f32(&mut self) -> Result<f32, String> {
        let mut b = [0u8; 4]; b.copy_from_slice(self.take(4)?);
        let v = f32::from_le_bytes(b);
        if !v.is_finite() { return Err("non-finite float in mech2d snapshot".into()); }
        Ok(v)
    }
    fn vec2(&mut self) -> Result<Vec2, String> { Ok(Vec2::new(self.f32()?, self.f32()?)) }
    fn entity(&mut self) -> Result<Entity, String> {
        Ok(Entity { index: self.u32()?, generation: self.u32()? })
    }
    fn count(&mut self) -> Result<usize, String> {
        let n = self.u32()? as usize;
        if n > MAX_ITEMS { return Err("mech2d count exceeds limit".into()); }
        Ok(n)
    }
}

pub(crate) fn save_mech2d(m: &Mechanics2D) -> Vec<u8> {
    let mut w = W::new();
    w.bytes(&m.phys.snapshot());
    w.bool(m.force_flat);
    w.bool(m.has_synced);
    w.u32(m.scan_stamp);
    w.f32(m.last_gravity);
    w.u64(m.last_place_ver); w.u64(m.last_body_ver); w.u64(m.last_sky_ver);
    w.u32(m.ev_hit); w.u32(m.ev_enter); w.u32(m.ev_leave);

    w.u32(m.body_slots.len() as u32);
    for s in &m.body_slots {
        w.bool(s.active);
        if s.active {
            w.u32(s.entity_gen); w.u32(s.body_id.index); w.u32(s.body_id.gen);
            for &x in &s.last_pos_w { w.u32(x); }
            w.u32(s.last_angle_w);
            for &x in &s.last_rot_w { w.u32(x); }
            w.u32(s.last_z_w);
            for &x in &s.last_scale_w { w.u32(x); }
            w.u32(s.last_kind); w.u32(s.last_shape);
            for &x in &s.last_half_w { w.u32(x); }
            for &x in &s.last_vel_w { w.u32(x); }
            w.u32(s.last_spin_w); w.u32(s.last_density_w);
            w.u32(s.last_friction_w); w.u32(s.last_bounce_w);
            w.u32(s.last_gravity_w); w.u32(s.last_surf_w);
            w.u32(s.last_sensor); w.u32(s.last_upright);
            w.bool(s.kin_moved_by_place); w.u32(s.seen);
        }
    }
    w.u32(m.walker_slots.len() as u32);
    for s in &m.walker_slots {
        w.bool(s.active);
        if s.active {
            w.u32(s.entity_gen); w.u32(s.seen);
            w.vec2(s.ctrl.position); w.vec2(s.ctrl.velocity);
            w.bool(s.ctrl.grounded); w.vec2(s.ctrl.ground_normal);
            w.u32(s.ctrl.ground_body.index); w.u32(s.ctrl.ground_body.gen);
            w.f32(s.ctrl.time_since_grounded); w.f32(s.ctrl.jump_buffer_timer);
            w.f32(s.ctrl.drop_through_timer);
            w.vec2(s.ctrl.last_plat_pos); w.f32(s.ctrl.last_plat_angle);
            w.f32(s.ctrl.settings.radius); w.f32(s.ctrl.settings.half_height);
            w.f32(s.ctrl.settings.max_step_height); w.f32(s.ctrl.settings.max_slope_angle);
            w.f32(s.ctrl.settings.coyote_time); w.f32(s.ctrl.settings.jump_buffer_time);
            for &x in &s.last_pos_w { w.u32(x); }
            w.u32(s.last_z_w);
            for &x in &s.last_vel_w { w.u32(x); }
            w.u32(s.last_grounded);
            w.u32(s.sensors.len() as u32);
            for &e in &s.sensors { w.entity(e); }
        }
    }
    w.u32(m.body_to_entity.len() as u32);
    for &e in &m.body_to_entity { w.entity(e); }
    w.u32(m.shape_cache.len() as u32);
    for (k, sid) in &m.shape_cache {
        w.u32(k.shape_kind);
        for &x in &k.half_bits { w.u32(x); }
        for &x in &k.scale_bits { w.u32(x); }
        w.u32(sid.index); w.u32(sid.gen);
    }
    w.u32(m.one_way_slots.len() as u32);
    for s in &m.one_way_slots {
        w.entity(s.entity); w.u32(s.body_id.index); w.u32(s.body_id.gen);
        w.f32(s.half_w); w.u32(s.seen);
    }
    w.u32(m.tile_data.len() as u32);
    for (e, d) in &m.tile_data {
        w.entity(*e);
        w.u32(d.width as u32); w.u32(d.height as u32);
        w.f32(d.tile_size); w.u32(d.version);
        w.bytes(&d.solid);
    }
    w.u32(m.tile_slots.len() as u32);
    for s in &m.tile_slots {
        w.entity(s.entity); w.u32(s.built_version); w.vec2(s.last_pos); w.u32(s.seen);
        w.u32(s.bodies.len() as u32);
        for b in &s.bodies { w.u32(b.index); w.u32(b.gen); }
    }
    w.u32(m.joint_slots.len() as u32);
    for s in &m.joint_slots {
        w.entity(s.entity); w.entity(s.target);
        w.u32(s.joint_id.index); w.u32(s.joint_id.gen);
        w.u64(s.config_hash); w.u32(s.seen); w.bool(s.broken_reported);
    }
    w.u32(m.kin_moving.len() as u32);
    for &ei in &m.kin_moving { w.u32(ei); }
    w.finish()
}

pub(crate) fn load_mech2d(m: &mut Mechanics2D, world: &World, data: &[u8]) -> Result<(), String> {
    let mut r = R::new(data)?;
    let plen = r.u32()? as usize;
    if plen > MAX_BYTES { return Err("embedded 2d snapshot too large".into()); }
    let pbytes = r.take(plen)?;
    let mut phys = World2D::new(WorldSettings2D::default());
    phys.restore(pbytes).map_err(|e| format!("physics2d restore failed: {e}"))?;

    let force_flat = r.bool()?;
    let has_synced = r.bool()?;
    let scan_stamp = r.u32()?;
    let last_gravity = r.f32()?;
    let last_place_ver = r.u64()?;
    let last_body_ver = r.u64()?;
    let last_sky_ver = r.u64()?;
    let ev_hit = r.u32()?; let ev_enter = r.u32()?; let ev_leave = r.u32()?;

    let bn = r.count()?;
    let mut body_slots = Vec::with_capacity(bn);
    for _ in 0..bn {
        if !r.bool()? { body_slots.push(BodySlot2D::default()); continue; }
        let entity_gen = r.u32()?;
        let body_id = BodyId2D { index: r.u32()?, gen: r.u32()? };
        if !phys.is_valid(body_id) { return Err("mech2d slot references invalid body".into()); }
        body_slots.push(BodySlot2D {
            active: true, entity_gen, body_id,
            last_pos_w: [r.u32()?, r.u32()?], last_angle_w: r.u32()?,
            last_rot_w: [r.u32()?, r.u32()?, r.u32()?, r.u32()?],
            last_z_w: r.u32()?, last_scale_w: [r.u32()?, r.u32()?],
            last_kind: r.u32()?, last_shape: r.u32()?,
            last_half_w: [r.u32()?, r.u32()?], last_vel_w: [r.u32()?, r.u32()?],
            last_spin_w: r.u32()?, last_density_w: r.u32()?,
            last_friction_w: r.u32()?, last_bounce_w: r.u32()?,
            last_gravity_w: r.u32()?, last_surf_w: r.u32()?,
            last_sensor: r.u32()?, last_upright: r.u32()?,
            kin_moved_by_place: r.bool()?, seen: r.u32()?,
        });
    }
    let wn = r.count()?;
    let mut walker_slots = Vec::with_capacity(wn);
    for _ in 0..wn {
        if !r.bool()? { walker_slots.push(WalkerSlot2D::default()); continue; }
        let entity_gen = r.u32()?;
        let seen = r.u32()?;
        let pos = r.vec2()?; let vel = r.vec2()?;
        let grounded = r.bool()?; let gn = r.vec2()?;
        let mut gb = BodyId2D { index: r.u32()?, gen: r.u32()? };
        if gb.is_valid() && !phys.is_valid(gb) { gb = BodyId2D::INVALID; }
        let tsg = r.f32()?; let jbt = r.f32()?; let dtt = r.f32()?;
        let lpp = r.vec2()?; let lpa = r.f32()?;
        let mut cfg = PlatformerSettings2D::default();
        cfg.radius = r.f32()?.max(0.05);
        cfg.half_height = r.f32()?.max(0.05);
        cfg.max_step_height = r.f32()?.max(0.0);
        cfg.max_slope_angle = r.f32()?.clamp(0.0, 1.5);
        cfg.coyote_time = r.f32()?.max(0.0);
        cfg.jump_buffer_time = r.f32()?.max(0.0);
        let mut ctrl = PlatformerController2D::new(cfg, pos);
        ctrl.velocity = vel; ctrl.grounded = grounded; ctrl.ground_normal = gn;
        ctrl.ground_body = gb; ctrl.time_since_grounded = tsg;
        ctrl.jump_buffer_timer = jbt; ctrl.drop_through_timer = dtt;
        ctrl.last_plat_pos = lpp; ctrl.last_plat_angle = lpa;
        let last_pos_w = [r.u32()?, r.u32()?]; let last_z_w = r.u32()?;
        let last_vel_w = [r.u32()?, r.u32()?]; let last_grounded = r.u32()?;
        let sens_n = r.count()?;
        let mut sensors = Vec::with_capacity(sens_n);
        for _ in 0..sens_n { sensors.push(r.entity()?); }
        sensors.sort_unstable_by_key(|e| (e.index, e.generation));
        sensors.dedup();
        walker_slots.push(WalkerSlot2D {
            active: true, entity_gen, seen, ctrl,
            last_pos_w, last_z_w, last_vel_w, last_grounded, sensors,
        });
    }
    let b2en = r.count()?;
    let mut body_to_entity = Vec::with_capacity(b2en);
    for _ in 0..b2en { body_to_entity.push(r.entity()?); }
    let scn = r.count()?;
    let mut shape_cache = BTreeMap::new();
    for _ in 0..scn {
        let k = ShapeKey2D {
            shape_kind: r.u32()?, half_bits: [r.u32()?, r.u32()?], scale_bits: [r.u32()?, r.u32()?],
        };
        let sid = ShapeId2D { index: r.u32()?, gen: r.u32()? };
        if phys.shape(sid).is_none() { return Err("mech2d shape cache missing shape".into()); }
        shape_cache.insert(k, sid);
    }
    let own = r.count()?;
    let mut one_way_slots = Vec::with_capacity(own);
    for _ in 0..own {
        one_way_slots.push(OneWaySlot {
            entity: r.entity()?, body_id: BodyId2D { index: r.u32()?, gen: r.u32()? },
            half_w: r.f32()?, seen: r.u32()?,
        });
    }
    let tdn = r.count()?;
    let mut tile_data = BTreeMap::new();
    for _ in 0..tdn {
        let e = r.entity()?;
        let width = r.u32()? as usize;
        let height = r.u32()? as usize;
        let tile_size = r.f32()?;
        let version = r.u32()?;
        let slen = r.count()?;
        let solid = r.take(slen)?.to_vec();
        tile_data.insert(e, TileMapData { width, height, tile_size, solid, version });
    }
    let tsn = r.count()?;
    let mut tile_slots = Vec::with_capacity(tsn);
    for _ in 0..tsn {
        let entity = r.entity()?;
        let built_version = r.u32()?;
        let last_pos = r.vec2()?;
        let seen = r.u32()?;
        let cnt = r.count()?;
        let mut bodies = Vec::with_capacity(cnt);
        for _ in 0..cnt { bodies.push(BodyId2D { index: r.u32()?, gen: r.u32()? }); }
        tile_slots.push(TileMapSlot { entity, bodies, built_version, last_pos, seen });
    }
    let jn = r.count()?;
    let mut joint_slots = Vec::with_capacity(jn);
    for _ in 0..jn {
        joint_slots.push(JointSlot2D {
            entity: r.entity()?, target: r.entity()?,
            joint_id: JointId2D { index: r.u32()?, gen: r.u32()? },
            config_hash: r.u64()?, seen: r.u32()?, broken_reported: r.bool()?,
        });
    }
    let kmn = r.count()?;
    let mut kin_moving = Vec::with_capacity(kmn);
    for _ in 0..kmn { kin_moving.push(r.u32()?); }
    if r.pos != r.data.len() { return Err("trailing bytes in mech2d snapshot".into()); }

    m.phys = phys; m.force_flat = force_flat; m.has_synced = has_synced;
    m.scan_stamp = scan_stamp; m.last_gravity = last_gravity;
    m.last_place_ver = last_place_ver; m.last_body_ver = last_body_ver;
    m.last_sky_ver = last_sky_ver;
    m.ev_hit = ev_hit; m.ev_enter = ev_enter; m.ev_leave = ev_leave;
    m.body_slots = body_slots; m.walker_slots = walker_slots;
    m.body_to_entity = body_to_entity; m.shape_cache = shape_cache;
    m.one_way_slots = one_way_slots; m.tile_data = tile_data;
    m.tile_slots = tile_slots; m.joint_slots = joint_slots;
    m.kin_moving = kin_moving;
    m.prev_awake.clear();
    for i in 0..m.phys.body_slot_count() {
        if m.phys.is_slot_dynamic(i) && !m.phys.is_slot_asleep(i) {
            m.prev_awake.push(i as u32);
        }
    }
    m.sensor_count = m.body_slots.iter().filter(|s| s.active && s.last_sensor != 0).count();
    m.has_walker_sensors = m.walker_slots.iter().any(|s| s.active && !s.sensors.is_empty());
    m.offsets.resolve(world);
    Ok(())
}
