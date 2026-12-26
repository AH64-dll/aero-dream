//! Incremental tile-by-tile navmesh builder from real static shapes, broken walls,
//! and optional external terrain/mesh geometry, plus doors, jumps, and LOS boxes.

use crate::components::{NavDoor, NavJump};
use crate::nav_shapes::{quat_bits, vec3_bits, NavGeometry, StaticShapeKey, StaticSolid};
use crate::Minds;
use aero_jobs::Pool;
use aero_math::{Aabb, Quat, Vec3};
use aero_nav::{build_single_tile, LinkKind, NavConfig, NavLink, NavTile};
use aero_script::{row_of, rows, Body, Component, Place};
use aero_world::{Entity, World};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug)]
pub(crate) struct NavLinkSlot {
    pub entity: Entity,
    pub link_id: u32,
    pub is_door: bool,
    pub start: Vec3,
    pub end: Vec3,
    pub enabled: bool,
    pub cost: f32,
    pub bidirectional: bool,
    pub seen: u32,
}

fn mix_u64(h: &mut u64, v: u64) {
    *h ^= v;
    *h = h.wrapping_mul(0x100_0000_01b3);
}

fn mix_f32(h: &mut u64, v: f32) {
    mix_u64(h, (if v == 0.0 { 0 } else { v.to_bits() }) as u64);
}

fn read_place_bits(world: &World, entity: u32) -> Option<([u32; 3], [u32; 4], [u32; 3])> {
    let t = world.table(Place::NAME).ok()?;
    let row = t.row_of(entity)?;
    let s = t.stride();
    let w = t.words();
    let b = row * s;
    let pos = [w[b], w[b + 1], w[b + 2]];
    let rot = [w[b + 3], w[b + 4], w[b + 5], w[b + 6]];
    let scl = [w[b + 7], w[b + 8], w[b + 9]];
    let clean = |x: u32| if x == 0x8000_0000 { 0 } else { x };
    Some(([clean(pos[0]), clean(pos[1]), clean(pos[2])],
        [clean(rot[0]), clean(rot[1]), clean(rot[2]), clean(rot[3])],
        [clean(scl[0]), clean(scl[1]), clean(scl[2])]))
}

impl Minds {
    pub(crate) fn enqueue_goal_corridors(&mut self, world: &World) {
        let tile_world = (self.nav_cfg.tile_cells as f32 * self.nav_cfg.cell_size).max(0.1);
        let add_tile = |tx: i32, tz: i32, dirty: &mut Vec<(i32, i32)>, added: &mut bool| {
            let has = self.nav.tiles.iter().any(|t| t.tx == tx && t.tz == tz);
            if !has && !dirty.contains(&(tx, tz)) {
                dirty.push((tx, tz));
                *added = true;
            }
        };
        let mut added = false;
        let to_tile = |v: f32| (v / tile_world).floor() as i32;
        if world.table(crate::components::Goal::NAME).is_ok_and(|t| !t.is_empty()) {
            let (ents, goals) = rows::<crate::components::Goal>(world);
            for (r, g) in goals.iter().enumerate() {
                if g.active == 0 { continue; }
                let Some(start) = row_of::<Place>(world, ents[r]).map(|p| p.position) else { continue };
                let dest = if !g.target.is_none() {
                    row_of::<Place>(world, g.target.index).map(|p| p.position)
                } else {
                    Some(g.position)
                };
                let Some(dest) = dest else { continue };
                if !start.is_finite() || !dest.is_finite() { continue; }
                let d = dest - start;
                let flat = (d.x * d.x + d.z * d.z).sqrt();
                let steps = ((flat / (tile_world * 0.5)).ceil() as usize).clamp(1, 64);
                for s in 0..=steps {
                    let t = s as f32 / steps as f32;
                    let p = start + d * t;
                    let (cx, cz) = (to_tile(p.x), to_tile(p.z));
                    let pad = if s == 0 || s == steps { 1 } else { 0 };
                    for tz in cz - pad..=cz + pad {
                        for tx in cx - pad..=cx + pad {
                            add_tile(tx, tz, &mut self.dirty_tiles, &mut added);
                        }
                    }
                }
            }
        }
        if self.nav.tiles.is_empty() && !self.nav_initialized {
            if world.table(Body::NAME).is_ok_and(|t| !t.is_empty()) {
                let (ents, bodies) = rows::<Body>(world);
                for (r, b) in bodies.iter().enumerate() {
                    if b.kind != 0 || b.sensor != 0 { continue; }
                    if let Some(p) = row_of::<Place>(world, ents[r]) {
                        let (tx, tz) = (to_tile(p.position.x), to_tile(p.position.z));
                        add_tile(tx, tz, &mut self.dirty_tiles, &mut added);
                    }
                }
            }
        }
        if added {
            self.dirty_tiles.sort_unstable();
        }
    }

    pub(crate) fn enqueue_bounds(&mut self, bounds: Aabb) {
        if !bounds.min.is_finite() || !bounds.max.is_finite() { return; }
        let tile_world = (self.nav_cfg.tile_cells as f32 * self.nav_cfg.cell_size).max(0.1);
        let pad = self.nav_cfg.agent_radius + self.nav_cfg.cell_size * 2.0;
        let tx0 = ((bounds.min.x - pad) / tile_world).floor() as i32;
        let tx1 = ((bounds.max.x + pad) / tile_world).floor() as i32;
        let tz0 = ((bounds.min.z - pad) / tile_world).floor() as i32;
        let tz1 = ((bounds.max.z + pad) / tile_world).floor() as i32;
        let (cx0, cx1) = if tx1 - tx0 > 64 { (tx0.max(-16), tx1.min(16)) } else { (tx0, tx1) };
        let (cz0, cz1) = if tz1 - tz0 > 64 { (tz0.max(-16), tz1.min(16)) } else { (tz0, tz1) };
        let mut added = false;
        for tz in cz0..=cz1 {
            for tx in cx0..=cx1 {
                if !self.dirty_tiles.contains(&(tx, tz)) {
                    self.dirty_tiles.push((tx, tz));
                    added = true;
                }
            }
        }
        if added {
            self.dirty_tiles.sort_unstable();
        }
    }

    /// Returns true if no cached static entity changed its `Place` transform words.
    fn statics_places_unchanged(&self, world: &World) -> bool {
        if self.static_keys.is_empty() {
            return true;
        }
        let Ok(t) = world.table(Place::NAME) else { return false };
        let s = t.stride();
        let w = t.words();
        for k in &self.static_keys {
            let Some(row) = t.row_of(k.entity) else { return false };
            let b = row * s;
            let c = |x: u32| if x == 0x8000_0000 { 0 } else { x };
            if [c(w[b]), c(w[b + 1]), c(w[b + 2])] != k.pos_bits
                || [c(w[b + 3]), c(w[b + 4]), c(w[b + 5]), c(w[b + 6])] != k.rot_bits
                || [c(w[b + 7]), c(w[b + 8]), c(w[b + 9])] != k.scale_bits
            {
                return false;
            }
        }
        let _ = read_place_bits;
        true
    }

    /// Checks static geometry for dirty tiles and builds up to `budget` tiles deterministically.
    pub(crate) fn update_nav(
        &mut self,
        world: &World,
        pool: &Pool,
        budget: usize,
        geo: Option<&dyn NavGeometry>,
    ) {
        let place_ver = world.table(Place::NAME).map(|t| t.version).unwrap_or(0);
        let body_ver = world.table(Body::NAME).map(|t| t.version).unwrap_or(0);
        let geo_ver = geo.map_or(0, |g| g.version());
        let replaces = geo.is_some_and(|g| g.replaces_bodies());

        if let Some(g) = geo {
            if self.nav_initialized && geo_ver != self.last_geo_ver {
                let dirt = g.dirty_bounds();
                if !dirt.is_empty() {
                    for &bb in dirt {
                        self.enqueue_bounds(bb);
                    }
                } else if replaces {
                    // External full-world provider bumped version with no narrow bounds: refresh all known.
                    for &coord in self.tile_sigs.keys() {
                        if !self.dirty_tiles.contains(&coord) {
                            self.dirty_tiles.push(coord);
                        }
                    }
                    for t in &self.nav.tiles {
                        let coord = (t.tx, t.tz);
                        if !self.dirty_tiles.contains(&coord) {
                            self.dirty_tiles.push(coord);
                        }
                    }
                    self.dirty_tiles.sort_unstable();
                }
                self.last_geo_ver = geo_ver;
            }
            if replaces {
                self.enqueue_goal_corridors(world);
            }
        } else {
            self.last_geo_ver = 0;
        }

        let need_scan = !self.nav_initialized
            || (!replaces && (body_ver != self.last_nav_body_ver
                || (place_ver != self.last_nav_place_ver && !self.statics_places_unchanged(world))));
        if need_scan {
            if !replaces {
                self.refresh_static_solids_and_dirty_tiles(world);
            }
            self.last_nav_place_ver = place_ver;
            self.last_nav_body_ver = body_ver;
            self.last_geo_ver = geo_ver;
            self.nav_initialized = true;
        } else if place_ver != self.last_nav_place_ver {
            // Only dynamic bodies moved; record version so next frame is an integer compare.
            self.last_nav_place_ver = place_ver;
        }

        if self.dirty_tiles.is_empty() || budget == 0 {
            return;
        }
        let take = budget.min(self.dirty_tiles.len());
        let batch: Vec<(i32, i32)> = self.dirty_tiles.drain(..take).collect();
        let tile_world = self.nav_cfg.tile_cells as f32 * self.nav_cfg.cell_size;
        let pad = (self.nav_cfg.agent_radius / self.nav_cfg.cell_size).ceil() as f32
            * self.nav_cfg.cell_size + 0.5;
        let solids = &self.static_boxes;
        let cfg = &self.nav_cfg;

        // Build batch tiles in parallel via `pool.run`; commit in strictly sorted `(tx, tz)` order.
        let mut results: Vec<Option<NavTile>> = vec![None; batch.len()];
        let out_ptr = TileOutPtr(results.as_mut_ptr());
        let grain = (batch.len() / pool.threads().max(1)).max(1);
        pool.run(batch.len(), grain, &|range| {
            let mut verts = Vec::new();
            let mut indices = Vec::new();
            let mut areas = Vec::new();
            for i in range {
                let (tx, tz) = batch[i];
                let min_x = tx as f32 * tile_world - pad;
                let max_x = (tx + 1) as f32 * tile_world + pad;
                let min_z = tz as f32 * tile_world - pad;
                let max_z = (tz + 1) as f32 * tile_world + pad;
                verts.clear();
                indices.clear();
                areas.clear();
                if !replaces {
                    for sb in solids {
                        if sb.max.x < min_x || sb.min.x > max_x
                            || sb.max.z < min_z || sb.min.z > max_z
                        {
                            continue;
                        }
                        sb.push_tris(&mut verts, &mut indices, &mut areas);
                    }
                }
                if let Some(g) = geo {
                    let tb = Aabb {
                        min: Vec3::new(min_x, -1e5, min_z),
                        max: Vec3::new(max_x, 1e5, max_z),
                    };
                    g.write_triangles(tb, &mut verts, &mut indices, &mut areas);
                }
                let input = aero_nav::NavBuildInput {
                    vertices: &verts, indices: &indices, areas: &areas,
                };
                let tile = build_single_tile(tx, tz, &input, cfg);
                unsafe {
                    *out_ptr.get().add(i) = if tile.polys.is_empty() { None } else { Some(tile) };
                }
            }
        });
        for (i, &(tx, tz)) in batch.iter().enumerate() {
            if let Some(tile) = results[i].take() {
                self.nav.set_tile(tile);
            } else {
                self.nav.remove_tile(tx, tz);
            }
            self.rebuilt_tiles_total += 1;
        }
        self.nav_version = self.nav_version.wrapping_add(1);
    }

    fn refresh_static_solids_and_dirty_tiles(&mut self, world: &World) {
        let mut new_keys: Vec<StaticShapeKey> = Vec::with_capacity(self.static_keys.len());
        let mut new_solids: Vec<StaticSolid> = Vec::with_capacity(self.static_boxes.len());
        if world.table(Body::NAME).is_ok_and(|t| !t.is_empty()) {
            let (ents, bodies) = rows::<Body>(world);
            for (r, b) in bodies.iter().enumerate() {
                if b.kind != 0 || b.sensor != 0 { continue; }
                let Some(p) = row_of::<Place>(world, ents[r]) else { continue };
                if !p.position.is_finite() || !p.scale.is_finite() { continue; }
                let q = if p.rotation.dot(p.rotation) > 1e-8 && p.rotation.x.is_finite() {
                    p.rotation.normalize()
                } else {
                    Quat::IDENTITY
                };
                new_keys.push(StaticShapeKey {
                    entity: ents[r],
                    shape: b.shape,
                    pos_bits: vec3_bits(p.position),
                    rot_bits: quat_bits(p.rotation),
                    scale_bits: vec3_bits(p.scale),
                    half_bits: vec3_bits(b.half),
                });
                new_solids.push(StaticSolid::from_body(ents[r], p.position, q, p.scale, b));
            }
        }
        new_keys.sort_by_key(|k| k.entity);
        new_solids.sort_by_key(|s| s.entity);
        if self.nav_initialized && new_keys == self.static_keys {
            return;
        }
        self.static_keys = new_keys;
        self.static_boxes = new_solids;

        let tile_world = (self.nav_cfg.tile_cells as f32 * self.nav_cfg.cell_size).max(0.1);
        let pad = self.nav_cfg.agent_radius + self.nav_cfg.cell_size * 2.0;
        let mut next_sigs: BTreeMap<(i32, i32), u64> = BTreeMap::new();
        for sb in &self.static_boxes {
            let tx0 = ((sb.min.x - pad) / tile_world).floor() as i32;
            let tx1 = ((sb.max.x + pad) / tile_world).floor() as i32;
            let tz0 = ((sb.min.z - pad) / tile_world).floor() as i32;
            let tz1 = ((sb.max.z + pad) / tile_world).floor() as i32;
            let (cx0, cx1) = if tx1 - tx0 > 64 { (tx0.max(-16), tx1.min(16)) } else { (tx0, tx1) };
            let (cz0, cz1) = if tz1 - tz0 > 64 { (tz0.max(-16), tz1.min(16)) } else { (tz0, tz1) };
            for tz in cz0..=cz1 {
                for tx in cx0..=cx1 {
                    let h = next_sigs.entry((tx, tz)).or_insert(0xcbf2_9ce4_8422_2325u64);
                    mix_u64(h, sb.shape as u64);
                    mix_f32(h, sb.min.x); mix_f32(h, sb.min.y); mix_f32(h, sb.min.z);
                    mix_f32(h, sb.max.x); mix_f32(h, sb.max.y); mix_f32(h, sb.max.z);
                    mix_f32(h, sb.rot.x); mix_f32(h, sb.rot.y);
                    mix_f32(h, sb.rot.z); mix_f32(h, sb.rot.w);
                }
            }
        }
        for (&coord, &sig) in &next_sigs {
            if self.tile_sigs.get(&coord).copied() != Some(sig) && !self.dirty_tiles.contains(&coord) {
                self.dirty_tiles.push(coord);
            }
        }
        for &coord in self.tile_sigs.keys() {
            if !next_sigs.contains_key(&coord) && !self.dirty_tiles.contains(&coord) {
                self.dirty_tiles.push(coord);
            }
        }
        self.dirty_tiles.sort_unstable();
        self.tile_sigs = next_sigs;
    }

    pub(crate) fn sync_nav_links(&mut self, world: &World, stamp: u32) {
        let door_ver = world.table(NavDoor::NAME).map(|t| t.version).unwrap_or(0);
        let jump_ver = world.table(NavJump::NAME).map(|t| t.version).unwrap_or(0);
        let place_ver = world.table(Place::NAME).map(|t| t.version).unwrap_or(0);
        if door_ver == self.last_door_ver
            && jump_ver == self.last_jump_ver
            && place_ver == self.last_link_place_ver
        {
            for s in &mut self.link_slots { s.seen = stamp; }
            return;
        }
        self.last_door_ver = door_ver;
        self.last_jump_ver = jump_ver;
        self.last_link_place_ver = place_ver;
        let mut changed = false;
        if world.table(NavDoor::NAME).is_ok_and(|t| !t.is_empty()) {
            let (ents, list) = rows::<NavDoor>(world);
            for (r, d) in list.iter().enumerate() {
                let Some(ea) = world.entity(ents[r]) else { continue };
                let Some(place) = row_of::<Place>(world, ents[r]) else { continue };
                let start = place.position;
                let end = place.position + place.rotation * d.end_offset;
                let enabled = d.open != 0;
                let bidir = d.bidirectional != 0;
                if let Some(s) = self.link_slots.iter_mut().find(|s| s.entity == ea && s.is_door) {
                    s.seen = stamp;
                    if s.enabled != enabled {
                        s.enabled = enabled;
                        self.nav.set_link_enabled(s.link_id, enabled);
                        changed = true;
                    }
                    if s.start != start || s.end != end || s.cost != d.cost || s.bidirectional != bidir {
                        self.nav.links.retain(|l| l.id != s.link_id);
                        s.link_id = self.nav.add_link(NavLink {
                            id: 0, start, end, kind: LinkKind::Door, area: 0,
                            cost: d.cost.max(0.01), bidirectional: bidir, enabled,
                            start_poly: None, end_poly: None,
                        });
                        s.start = start; s.end = end; s.cost = d.cost; s.bidirectional = bidir;
                        changed = true;
                    }
                } else {
                    let lid = self.nav.add_link(NavLink {
                        id: 0, start, end, kind: LinkKind::Door, area: 0,
                        cost: d.cost.max(0.01), bidirectional: bidir, enabled,
                        start_poly: None, end_poly: None,
                    });
                    self.link_slots.push(NavLinkSlot {
                        entity: ea, link_id: lid, is_door: true, start, end, enabled,
                        cost: d.cost, bidirectional: bidir, seen: stamp,
                    });
                    changed = true;
                }
            }
        }
        if world.table(NavJump::NAME).is_ok_and(|t| !t.is_empty()) {
            let (ents, list) = rows::<NavJump>(world);
            for (r, j) in list.iter().enumerate() {
                let Some(ea) = world.entity(ents[r]) else { continue };
                let Some(place) = row_of::<Place>(world, ents[r]) else { continue };
                let start = place.position;
                let end = place.position + place.rotation * j.end_offset;
                let enabled = j.enabled != 0;
                let bidir = j.bidirectional != 0;
                if let Some(s) = self.link_slots.iter_mut().find(|s| s.entity == ea && !s.is_door) {
                    s.seen = stamp;
                    if s.enabled != enabled {
                        s.enabled = enabled;
                        self.nav.set_link_enabled(s.link_id, enabled);
                        changed = true;
                    }
                    if s.start != start || s.end != end || s.cost != j.cost || s.bidirectional != bidir {
                        self.nav.links.retain(|l| l.id != s.link_id);
                        s.link_id = self.nav.add_link(NavLink {
                            id: 0, start, end, kind: LinkKind::Jump, area: 0,
                            cost: j.cost.max(0.01), bidirectional: bidir, enabled,
                            start_poly: None, end_poly: None,
                        });
                        s.start = start; s.end = end; s.cost = j.cost; s.bidirectional = bidir;
                        changed = true;
                    }
                } else {
                    let lid = self.nav.add_link(NavLink {
                        id: 0, start, end, kind: LinkKind::Jump, area: 0,
                        cost: j.cost.max(0.01), bidirectional: bidir, enabled,
                        start_poly: None, end_poly: None,
                    });
                    self.link_slots.push(NavLinkSlot {
                        entity: ea, link_id: lid, is_door: false, start, end, enabled,
                        cost: j.cost, bidirectional: bidir, seen: stamp,
                    });
                    changed = true;
                }
            }
        }
        let mut i = 0;
        while i < self.link_slots.len() {
            if self.link_slots[i].seen != stamp {
                let lid = self.link_slots[i].link_id;
                self.nav.links.retain(|l| l.id != lid);
                self.link_slots.swap_remove(i);
                changed = true;
            } else { i += 1; }
        }
        if changed {
            self.nav_version = self.nav_version.wrapping_add(1);
        }
    }

    pub(crate) fn segment_visible(&self, a: Vec3, b: Vec3) -> bool {
        for sb in &self.static_boxes {
            if sb.blocks_segment(a, b) {
                return false;
            }
        }
        true
    }
}

struct TileOutPtr(*mut Option<NavTile>);
unsafe impl Sync for TileOutPtr {}
unsafe impl Send for TileOutPtr {}
impl TileOutPtr {
    #[inline] fn get(&self) -> *mut Option<NavTile> { self.0 }
}

pub(crate) fn default_nav_config() -> NavConfig {
    NavConfig {
        cell_size: 0.4,
        cell_height: 0.2,
        agent_height: 1.8,
        agent_radius: 0.4,
        max_climb: 0.5,
        tile_cells: 16,
        ..NavConfig::default()
    }
}