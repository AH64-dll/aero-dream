//! Checksummed binary snapshot save/load for `Minds`.

use crate::bt_text::parse_bt_text;
use crate::crowd::GoalSlot;
use crate::mind::MindSlot;
use crate::nav_builder::NavLinkSlot;
use crate::nav_shapes::{quat_bits, vec3_bits, StaticShapeKey, StaticSolid};
use crate::senses::{EarSlot, EyeSlot};
use crate::Minds;
use aero_math::{Aabb, Quat, Vec2, Vec3};
use aero_nav::{
    Blackboard, BtInstance, BtValue, LinkKind, MemoryEntry, NavLink, NavMesh, NavPoly, NavTile,
    PolyNeighbor, PolyRef, SenseKind, SenseMemory, MAX_AREAS,
};
use aero_world::{Entity, World};
use std::collections::{BTreeMap, BTreeSet};

const MAGIC: &[u8; 8] = b"AEROMIND";
const VERSION: u32 = 4;
const MAX_BYTES: usize = 256 * 1024 * 1024;
const MAX_ITEMS: usize = 4_000_000;

struct W { buf: Vec<u8> }
impl W {
    fn new() -> Self {
        let mut buf = Vec::with_capacity(2048);
        buf.extend_from_slice(MAGIC);
        buf.extend_from_slice(&VERSION.to_le_bytes());
        Self { buf }
    }
    fn u8(&mut self, v: u8) { self.buf.push(v); }
    fn bool(&mut self, v: bool) { self.buf.push(if v { 1 } else { 0 }); }
    fn i32(&mut self, v: i32) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    fn u32(&mut self, v: u32) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    fn u64(&mut self, v: u64) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    fn f64(&mut self, v: f64) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    fn f32(&mut self, v: f32) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    fn vec2(&mut self, v: Vec2) { self.f32(v.x); self.f32(v.y); }
    fn vec3(&mut self, v: Vec3) { self.f32(v.x); self.f32(v.y); self.f32(v.z); }
    fn quat(&mut self, q: Quat) { self.f32(q.x); self.f32(q.y); self.f32(q.z); self.f32(q.w); }
    fn entity(&mut self, e: Entity) { self.u32(e.index); self.u32(e.generation); }
    fn str(&mut self, s: &str) { self.u32(s.len() as u32); self.buf.extend_from_slice(s.as_bytes()); }
    fn finish(mut self) -> Vec<u8> {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for &b in &self.buf { h ^= b as u64; h = h.wrapping_mul(0x100_0000_01b3); }
        self.buf.extend_from_slice(&h.to_le_bytes());
        self.buf
    }
}

struct R<'a> { data: &'a [u8], pos: usize, version: u32 }
impl<'a> R<'a> {
    fn new(data: &'a [u8]) -> Result<Self, String> {
        if data.len() > MAX_BYTES { return Err("minds snapshot too large".into()); }
        if data.len() < 20 { return Err("minds snapshot too short".into()); }
        if &data[0..8] != MAGIC { return Err("invalid minds magic".into()); }
        let end = data.len() - 8;
        let mut eb = [0u8; 8];
        eb.copy_from_slice(&data[end..]);
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for &b in &data[..end] { h ^= b as u64; h = h.wrapping_mul(0x100_0000_01b3); }
        if h != u64::from_le_bytes(eb) { return Err("minds checksum mismatch".into()); }
        let mut r = Self { data: &data[..end], pos: 8, version: 0 };
        r.version = r.u32()?;
        if !(3..=VERSION).contains(&r.version) { return Err("unsupported minds version".into()); }
        Ok(r)
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self.pos.checked_add(n).ok_or("minds overflow")?;
        if end > self.data.len() { return Err("unexpected end of minds snapshot".into()); }
        let s = &self.data[self.pos..end];
        self.pos = end;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, String> { Ok(self.take(1)?[0]) }
    fn bool(&mut self) -> Result<bool, String> {
        match self.u8()? { 0 => Ok(false), 1 => Ok(true), _ => Err("invalid bool".into()) }
    }
    fn i32(&mut self) -> Result<i32, String> {
        let mut b = [0u8; 4]; b.copy_from_slice(self.take(4)?); Ok(i32::from_le_bytes(b))
    }
    fn u32(&mut self) -> Result<u32, String> {
        let mut b = [0u8; 4]; b.copy_from_slice(self.take(4)?); Ok(u32::from_le_bytes(b))
    }
    fn u64(&mut self) -> Result<u64, String> {
        let mut b = [0u8; 8]; b.copy_from_slice(self.take(8)?); Ok(u64::from_le_bytes(b))
    }
    fn f64(&mut self) -> Result<f64, String> {
        let mut b = [0u8; 8]; b.copy_from_slice(self.take(8)?);
        let v = f64::from_le_bytes(b);
        if !v.is_finite() { return Err("non-finite f64 in minds snapshot".into()); }
        Ok(v)
    }
    fn f32(&mut self) -> Result<f32, String> {
        let mut b = [0u8; 4]; b.copy_from_slice(self.take(4)?);
        let v = f32::from_le_bytes(b);
        if !v.is_finite() { return Err("non-finite float in minds snapshot".into()); }
        Ok(v)
    }
    fn vec2(&mut self) -> Result<Vec2, String> { Ok(Vec2::new(self.f32()?, self.f32()?)) }
    fn vec3(&mut self) -> Result<Vec3, String> { Ok(Vec3::new(self.f32()?, self.f32()?, self.f32()?)) }
    fn quat(&mut self) -> Result<Quat, String> {
        Ok(Quat::new(self.f32()?, self.f32()?, self.f32()?, self.f32()?))
    }
    fn entity(&mut self) -> Result<Entity, String> {
        Ok(Entity { index: self.u32()?, generation: self.u32()? })
    }
    fn count(&mut self) -> Result<usize, String> {
        let n = self.u32()? as usize;
        if n > MAX_ITEMS { return Err("minds count exceeds limit".into()); }
        Ok(n)
    }
    fn str(&mut self) -> Result<String, String> {
        let n = self.count()?;
        let s = std::str::from_utf8(self.take(n)?).map_err(|_| "invalid utf8")?;
        Ok(s.to_string())
    }
}

fn write_mem(w: &mut W, m: &SenseMemory) {
    w.f32(m.forget_threshold); w.f32(m.decay_rate);
    w.u32(m.entries.len() as u32);
    for e in &m.entries {
        w.u32(e.id); w.vec3(e.last_pos); w.f32(e.confidence); w.f32(e.age);
        w.u8(if e.kind == SenseKind::Sight { 0 } else { 1 });
    }
}

fn read_mem(r: &mut R<'_>) -> Result<SenseMemory, String> {
    let ft = r.f32()?; let dr = r.f32()?;
    let n = r.count()?;
    let mut entries = Vec::with_capacity(n);
    for _ in 0..n {
        let id = r.u32()?; let last_pos = r.vec3()?; let confidence = r.f32()?;
        let age = r.f32()?; let kind = if r.u8()? == 0 { SenseKind::Sight } else { SenseKind::Hearing };
        entries.push(MemoryEntry { id, last_pos, confidence, age, kind });
    }
    Ok(SenseMemory { entries, forget_threshold: ft, decay_rate: dr })
}

fn write_poly_ref(w: &mut W, p: Option<PolyRef>) {
    match p {
        Some(r) => { w.bool(true); w.u32(r.tile); w.u32(r.poly); }
        None => { w.bool(false); }
    }
}

fn read_poly_ref(r: &mut R<'_>) -> Result<Option<PolyRef>, String> {
    if r.bool()? { Ok(Some(PolyRef { tile: r.u32()?, poly: r.u32()? })) } else { Ok(None) }
}

pub(crate) fn save_minds(m: &Minds) -> Vec<u8> {
    let mut w = W::new();
    w.u32(m.scan_stamp); w.bool(m.nav_initialized);
    w.u64(m.last_nav_place_ver); w.u64(m.last_nav_body_ver);
    w.u64(m.last_door_ver); w.u64(m.last_jump_ver); w.u64(m.last_link_place_ver);
    w.u64(m.nav_version); w.u64(m.obs_cache_version);
    w.u32(m.rebuilt_tiles_total as u32);
    w.u32(m.ev_sees); w.u32(m.ev_loses); w.u32(m.ev_hears);
    w.u32(m.ev_arrived); w.u32(m.ev_stuck);

    w.f32(m.nav.tile_world_size); w.f32(m.nav.max_link_gap);
    for i in 0..MAX_AREAS { w.f32(m.nav.area_costs[i]); }
    w.u32(m.nav.tiles.len() as u32);
    for t in &m.nav.tiles {
        w.i32(t.tx); w.i32(t.tz); w.vec3(t.bounds.min); w.vec3(t.bounds.max);
        w.u32(t.polys.len() as u32);
        for p in &t.polys {
            w.u32(p.verts.len() as u32);
            for &v in &p.verts { w.vec3(v); }
            w.u32(p.neighbors.len() as u32);
            for n in &p.neighbors {
                match n {
                    Some(nb) => {
                        w.bool(true);
                        w.u32(nb.target.tile);
                        w.u32(nb.target.poly);
                        w.u8(nb.target_edge);
                    }
                    None => { w.bool(false); }
                }
            }
            w.u8(p.area); w.vec3(p.center); w.vec3(p.bounds.min); w.vec3(p.bounds.max);
            w.u32(p.detail_points.len() as u32);
            for &dp in &p.detail_points { w.vec3(dp); }
        }
    }
    w.u32(m.nav.links.len() as u32);
    for l in &m.nav.links {
        w.u32(l.id); w.vec3(l.start); w.vec3(l.end);
        w.u8(match l.kind { LinkKind::Jump => 0, LinkKind::Ladder => 1, LinkKind::Door => 2 });
        w.u8(l.area); w.f32(l.cost); w.bool(l.bidirectional); w.bool(l.enabled);
        write_poly_ref(&mut w, l.start_poly); write_poly_ref(&mut w, l.end_poly);
    }
    w.u32(m.static_boxes.len() as u32);
    for sb in &m.static_boxes {
        w.u32(sb.entity); w.vec3(sb.min); w.vec3(sb.max);
        w.vec3(sb.pos); w.quat(sb.rot); w.u32(sb.shape); w.vec3(sb.half);
    }
    w.u32(m.static_keys.len() as u32);
    for sk in &m.static_keys {
        w.u32(sk.entity); w.u32(sk.shape);
        for x in sk.pos_bits { w.u32(x); }
        for x in sk.rot_bits { w.u32(x); }
        for x in sk.scale_bits { w.u32(x); }
        for x in sk.half_bits { w.u32(x); }
    }
    w.u32(m.tile_sigs.len() as u32);
    for (&(tx, tz), &sig) in &m.tile_sigs { w.i32(tx); w.i32(tz); w.u64(sig); }
    w.u32(m.dirty_tiles.len() as u32);
    for &(tx, tz) in &m.dirty_tiles { w.i32(tx); w.i32(tz); }
    w.u32(m.empty_tiles.len() as u32);
    for &(tx, tz) in &m.empty_tiles { w.i32(tx); w.i32(tz); }
    w.f64(m.sim_time); w.f64(m.last_evict_time);
    w.u32(m.tile_last_used.len() as u32);
    for (&(tx, tz), &t) in &m.tile_last_used { w.i32(tx); w.i32(tz); w.f64(t); }
    w.u32(m.goal_expand.len() as u32);
    for (&k, &v) in &m.goal_expand { w.u32(k); w.i32(v); }
    w.u32(m.link_slots.len() as u32);
    for s in &m.link_slots {
        w.entity(s.entity); w.u32(s.link_id); w.bool(s.is_door);
        w.vec3(s.start); w.vec3(s.end); w.bool(s.enabled);
        w.f32(s.cost); w.bool(s.bidirectional); w.u32(s.seen);
    }
    w.u32(m.goal_slots.len() as u32);
    for s in &m.goal_slots {
        w.entity(s.entity); w.u32(s.state); w.vec3(s.target_pos); w.entity(s.target_entity);
        w.u32(s.waypoints.len() as u32);
        for &p in &s.waypoints { w.vec3(p); }
        w.u32(s.wp_index as u32);
        w.u32(s.used_links.len() as u32);
        for &lid in &s.used_links { w.u32(lid); }
        w.vec3(s.link_start); w.vec3(s.link_end); w.f32(s.link_progress); w.bool(s.link_is_jump);
        w.u64(s.nav_version); w.f32(s.stuck_timer); w.vec3(s.last_pos); w.vec2(s.vel);
        w.u32(s.seen); w.u32(s.reported_state);
    }
    w.u32(m.eye_slots.len() as u32);
    for s in &m.eye_slots {
        w.entity(s.entity); w.u32(s.seen);
        w.u32(s.visible.len() as u32);
        for &ve in &s.visible { w.entity(ve); }
        write_mem(&mut w, &s.memory);
    }
    w.u32(m.ear_slots.len() as u32);
    for s in &m.ear_slots {
        w.entity(s.entity); w.u32(s.seen); write_mem(&mut w, &s.memory);
    }
    w.u32(m.noise_triggers.len() as u32);
    for (&e, &t) in &m.noise_triggers { w.entity(e); w.u32(t); }
    w.u32(m.mind_slots.len() as u32);
    for s in &m.mind_slots {
        w.entity(s.entity); w.u32(s.tree_text); w.u32(s.tree_version);
        w.u32(s.last_status); w.u32(s.last_action); w.u32(s.seen);
        match &s.inst {
            Some(inst) => {
                let (mem, rep, cd) = inst.export_state();
                w.bool(true);
                w.u32(mem.len() as u32);
                for &v in mem { w.u32(v as u32); }
                for &v in rep { w.u32(v); }
                for &v in cd { w.f32(v); }
            }
            None => w.bool(false),
        }
        let entries = s.bb.entries();
        w.u32(entries.len() as u32);
        for (k, v) in entries {
            w.str(k);
            match *v {
                BtValue::Bool(b) => { w.u8(0); w.bool(b); }
                BtValue::Int(x) => { w.u8(1); w.i32(x); }
                BtValue::Float(x) => { w.u8(2); w.f32(x); }
            }
        }
    }
    w.finish()
}

pub(crate) fn load_minds(m: &mut Minds, world: &World, data: &[u8]) -> Result<(), String> {
    let mut r = R::new(data)?;
    let scan_stamp = r.u32()?; let nav_initialized = r.bool()?;
    let last_nav_place_ver = r.u64()?; let last_nav_body_ver = r.u64()?;
    if r.version < 4 { r.u64()?; }
    let last_door_ver = r.u64()?; let last_jump_ver = r.u64()?; let last_link_place_ver = r.u64()?;
    let nav_version = r.u64()?; let obs_cache_version = r.u64()?;
    let rebuilt_tiles_total = r.u32()? as usize;
    let ev_sees = r.u32()?; let ev_loses = r.u32()?; let ev_hears = r.u32()?;
    let ev_arrived = r.u32()?; let ev_stuck = r.u32()?;

    let tws = r.f32()?; let mlg = r.f32()?;
    let mut nav = NavMesh::new(tws, mlg);
    for i in 0..MAX_AREAS { nav.area_costs[i] = r.f32()?; }
    let tn = r.count()?;
    for _ in 0..tn {
        let tx = r.i32()?; let tz = r.i32()?;
        let bounds = Aabb { min: r.vec3()?, max: r.vec3()? };
        let pn = r.count()?;
        let mut polys = Vec::with_capacity(pn);
        for _ in 0..pn {
            let vn = r.count()?;
            let mut verts = Vec::with_capacity(vn);
            for _ in 0..vn { verts.push(r.vec3()?); }
            let nn = r.count()?;
            let mut neighbors = Vec::with_capacity(nn);
            for _ in 0..nn {
                if r.bool()? {
                    neighbors.push(Some(PolyNeighbor {
                        target: PolyRef { tile: r.u32()?, poly: r.u32()? },
                        target_edge: r.u8()?,
                    }));
                } else { neighbors.push(None); }
            }
            let area = r.u8()?;
            let center = r.vec3()?;
            let pb = Aabb { min: r.vec3()?, max: r.vec3()? };
            let dn = r.count()?;
            let mut detail_points = Vec::with_capacity(dn);
            for _ in 0..dn { detail_points.push(r.vec3()?); }
            polys.push(NavPoly { verts, neighbors, area, center, bounds: pb, detail_points });
        }
        nav.tiles.push(NavTile { tx, tz, bounds, polys });
    }
    let ln = r.count()?;
    for _ in 0..ln {
        let id = r.u32()?; let start = r.vec3()?; let end = r.vec3()?;
        let kind = match r.u8()? { 0 => LinkKind::Jump, 1 => LinkKind::Ladder, _ => LinkKind::Door };
        let area = r.u8()?; let cost = r.f32()?;
        let bidirectional = r.bool()?; let enabled = r.bool()?;
        let start_poly = read_poly_ref(&mut r)?; let end_poly = read_poly_ref(&mut r)?;
        nav.links.push(NavLink {
            id, start, end, kind, area, cost, bidirectional, enabled, start_poly, end_poly,
        });
    }
    let sbn = r.count()?;
    let mut static_boxes = Vec::with_capacity(sbn);
    for _ in 0..sbn {
        static_boxes.push(StaticSolid {
            entity: r.u32()?, min: r.vec3()?, max: r.vec3()?,
            pos: r.vec3()?, rot: r.quat()?, shape: r.u32()?, half: r.vec3()?,
        });
    }
    let skn = r.count()?;
    let mut static_keys = Vec::with_capacity(skn);
    for _ in 0..skn {
        let entity = r.u32()?;
        let shape = r.u32()?;
        let pos_bits = [r.u32()?, r.u32()?, r.u32()?];
        let rot_bits = [r.u32()?, r.u32()?, r.u32()?, r.u32()?];
        let scale_bits = [r.u32()?, r.u32()?, r.u32()?];
        let half_bits = [r.u32()?, r.u32()?, r.u32()?];
        let _ = (vec3_bits, quat_bits);
        static_keys.push(StaticShapeKey { entity, shape, pos_bits, rot_bits, scale_bits, half_bits });
    }
    let tsn = r.count()?;
    let mut tile_sigs = BTreeMap::new();
    for _ in 0..tsn { tile_sigs.insert((r.i32()?, r.i32()?), r.u64()?); }
    let dtn = r.count()?;
    let mut dirty_tiles = BTreeSet::new();
    for _ in 0..dtn { dirty_tiles.insert((r.i32()?, r.i32()?)); }
    let mut empty_tiles = BTreeSet::new();
    if r.version >= 4 {
        for _ in 0..r.count()? { empty_tiles.insert((r.i32()?, r.i32()?)); }
    }
    let sim_time = r.f64()?; let last_evict_time = r.f64()?;
    let tlun = r.count()?;
    let mut tile_last_used = BTreeMap::new();
    for _ in 0..tlun { tile_last_used.insert((r.i32()?, r.i32()?), r.f64()?); }
    let gen = r.count()?;
    let mut goal_expand = BTreeMap::new();
    for _ in 0..gen { goal_expand.insert(r.u32()?, r.i32()?); }
    let lsn = r.count()?;
    let mut link_slots = Vec::with_capacity(lsn);
    for _ in 0..lsn {
        link_slots.push(NavLinkSlot {
            entity: r.entity()?, link_id: r.u32()?, is_door: r.bool()?,
            start: r.vec3()?, end: r.vec3()?, enabled: r.bool()?,
            cost: r.f32()?, bidirectional: r.bool()?, seen: r.u32()?,
        });
    }
    let gn = r.count()?;
    let mut goal_slots = Vec::with_capacity(gn);
    for _ in 0..gn {
        let entity = r.entity()?; let state = r.u32()?;
        let target_pos = r.vec3()?; let target_entity = r.entity()?;
        let wn = r.count()?;
        let mut waypoints = Vec::with_capacity(wn);
        for _ in 0..wn { waypoints.push(r.vec3()?); }
        let wp_index = r.u32()? as usize;
        let uln = r.count()?;
        let mut used_links = Vec::with_capacity(uln);
        for _ in 0..uln { used_links.push(r.u32()?); }
        let link_start = r.vec3()?; let link_end = r.vec3()?;
        let link_progress = r.f32()?; let link_is_jump = r.bool()?;
        let nav_ver = r.u64()?; let stuck_timer = r.f32()?;
        let last_pos = r.vec3()?; let vel = r.vec2()?;
        let seen = r.u32()?; let reported_state = r.u32()?;
        goal_slots.push(GoalSlot {
            entity, state, target_pos, target_entity, waypoints, wp_index, used_links,
            link_start, link_end, link_progress, link_is_jump, nav_version: nav_ver,
            stuck_timer, last_pos, vel, seen, reported_state,
        });
    }
    let en = r.count()?;
    let mut eye_slots = Vec::with_capacity(en);
    for _ in 0..en {
        let entity = r.entity()?; let seen = r.u32()?;
        let vn = r.count()?;
        let mut visible = Vec::with_capacity(vn);
        for _ in 0..vn { visible.push(r.entity()?); }
        eye_slots.push(EyeSlot { entity, visible, memory: read_mem(&mut r)?, seen });
    }
    let arn = r.count()?;
    let mut ear_slots = Vec::with_capacity(arn);
    for _ in 0..arn {
        ear_slots.push(EarSlot { entity: r.entity()?, seen: r.u32()?, memory: read_mem(&mut r)? });
    }
    let ntn = r.count()?;
    let mut noise_triggers = BTreeMap::new();
    for _ in 0..ntn { noise_triggers.insert(r.entity()?, r.u32()?); }
    let mn = r.count()?;
    let mut mind_slots = Vec::with_capacity(mn);
    for _ in 0..mn {
        let entity = r.entity()?;
        let tree_text = r.u32()?;
        let tree_version = r.u32()?;
        let last_status = r.u32()?;
        let last_action = r.u32()?;
        let seen = r.u32()?;
        let src = world.texts.get(aero_world::Text(tree_text));
        let (compiled, mut inst) = if !src.trim().is_empty() {
            match parse_bt_text(src) {
                Ok(c) => { let i = BtInstance::new(&c.tree); (Some(c), Some(i)) }
                Err(_) => (None, None),
            }
        } else { (None, None) };
        if r.bool()? {
            let mln = r.count()?;
            let mut mem = Vec::with_capacity(mln);
            for _ in 0..mln { mem.push(r.u32()? as usize); }
            let mut rep = Vec::with_capacity(mln);
            for _ in 0..mln { rep.push(r.u32()?); }
            let mut cd = Vec::with_capacity(mln);
            for _ in 0..mln { cd.push(r.f32()?); }
            if let Some(ref mut i) = inst {
                i.import_state(&mem, &rep, &cd);
            }
        }
        let mut bb = Blackboard::default();
        let bbn = r.count()?;
        for _ in 0..bbn {
            let k = r.str()?;
            let val = match r.u8()? {
                0 => BtValue::Bool(r.bool()?),
                1 => BtValue::Int(r.i32()?),
                2 => BtValue::Float(r.f32()?),
                _ => return Err("invalid blackboard tag".into()),
            };
            bb.set(&k, val);
        }
        mind_slots.push(MindSlot {
            entity, tree_text, tree_version, compiled, inst,
            bb, last_status, last_action, seen,
        });
    }
    if r.pos != r.data.len() { return Err("trailing bytes in minds snapshot".into()); }
    m.goal_slot_map.clear();
    for (si, gs) in goal_slots.iter().enumerate() {
        let ei = gs.entity.index as usize;
        if ei >= m.goal_slot_map.len() { m.goal_slot_map.resize(ei + 1, u32::MAX); }
        m.goal_slot_map[ei] = si as u32;
    }
    m.nav = nav; m.scan_stamp = scan_stamp; m.nav_initialized = nav_initialized;
    m.last_nav_place_ver = last_nav_place_ver; m.last_nav_body_ver = last_nav_body_ver;
    m.last_door_ver = last_door_ver;
    m.last_jump_ver = last_jump_ver; m.last_link_place_ver = last_link_place_ver;
    m.nav_version = nav_version; m.obs_cache_version = u64::MAX;
    let _ = obs_cache_version;
    m.rebuilt_tiles_total = rebuilt_tiles_total;
    m.ev_sees = ev_sees; m.ev_loses = ev_loses; m.ev_hears = ev_hears;
    m.ev_arrived = ev_arrived; m.ev_stuck = ev_stuck;
    m.static_boxes = static_boxes; m.static_keys = static_keys;
    m.tile_sigs = tile_sigs; m.dirty_tiles = dirty_tiles;
    m.empty_tiles = empty_tiles;
    m.sim_time = sim_time; m.last_evict_time = last_evict_time;
    m.tile_last_used = tile_last_used; m.goal_expand = goal_expand;
    m.rebuild_static_grid();
    m.link_slots = link_slots; m.goal_slots = goal_slots;
    m.eye_slots = eye_slots; m.ear_slots = ear_slots;
    m.noise_triggers = noise_triggers; m.mind_slots = mind_slots;
    m.queued_sounds.clear();
    Ok(())
}
