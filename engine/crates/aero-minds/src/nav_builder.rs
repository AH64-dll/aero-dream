//! On-demand spatial navmesh builder: builds tiles near active goals (nearest first, up to
//! 2+ km), keeps statics in a tile grid (large ones separate), uses a `BTreeSet` for dirty
//! tiles, evicts tiles unused for 60 s, and uses 2D DDA grid traversal for LOS checks.

use crate::components::{Goal, NavDoor, NavJump};
use crate::nav_shapes::{quat_bits, vec3_bits, NavGeometry, StaticShapeKey, StaticSolid};
use crate::Minds;
use aero_jobs::Pool;
use aero_math::{Aabb, Quat, Vec3};
use aero_nav::{build_single_tile, LinkKind, NavConfig, NavLink, NavTile};
use aero_script::{rows, Body, Component, Place};
use aero_world::{Entity, World};
use std::collections::BTreeSet;

const LARGE_TILE_SPAN: i32 = 16;
const TILE_EVICT_SECS: f64 = 60.0;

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

impl Minds {
    #[inline]
    fn tile_world(&self) -> f32 {
        (self.nav_cfg.tile_cells as f32 * self.nav_cfg.cell_size).max(0.1)
    }

    pub(crate) fn rebuild_static_grid(&mut self) {
        self.static_grid.clear();
        self.large_statics.clear();
        let tw = self.tile_world();
        let pad = self.nav_cfg.agent_radius + self.nav_cfg.cell_size * 2.0;
        for (si, sb) in self.static_boxes.iter().enumerate() {
            let tx0 = ((sb.min.x - pad) / tw).floor() as i32;
            let tx1 = ((sb.max.x + pad) / tw).floor() as i32;
            let tz0 = ((sb.min.z - pad) / tw).floor() as i32;
            let tz1 = ((sb.max.z + pad) / tw).floor() as i32;
            if tx1.saturating_sub(tx0) > LARGE_TILE_SPAN
                || tz1.saturating_sub(tz0) > LARGE_TILE_SPAN
            {
                self.large_statics.push(si as u32);
            } else {
                for tz in tz0..=tz1 {
                    for tx in tx0..=tx1 {
                        self.static_grid.entry((tx, tz)).or_default().push(si as u32);
                    }
                }
            }
        }
    }

    fn has_tile(&self, coord: (i32, i32)) -> bool {
        self.nav.tiles.iter().any(|t| t.tx == coord.0 && t.tz == coord.1)
    }

    fn collect_goal_anchors(&self, world: &World) -> Vec<(i32, i32)> {
        let mut out = Vec::new();
        if !world.table(Goal::NAME).is_ok_and(|t| !t.is_empty()) {
            return out;
        }
        let tw = self.tile_world();
        let to_t = |v: f32| (v / tw).floor() as i32;
        let (ents, goals) = rows::<Goal>(world);
        for (r, g) in goals.iter().enumerate() {
            if g.active == 0 { continue; }
            if let Some(p) = aero_script::placed(world, ents[r]) {
                if p.position.is_finite() {
                    out.push((to_t(p.position.x), to_t(p.position.z)));
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    pub(crate) fn enqueue_goal_corridors(&mut self, world: &World) {
        if !world.table(Goal::NAME).is_ok_and(|t| !t.is_empty()) {
            self.goal_expand.clear();
            return;
        }
        let tw = self.tile_world();
        let to_t = |v: f32| (v / tw).floor() as i32;
        let now = self.sim_time;
        let mut built: BTreeSet<(i32, i32)> = BTreeSet::new();
        for t in &self.nav.tiles {
            built.insert((t.tx, t.tz));
        }
        let is_settled = self.dirty_tiles.is_empty();
        let mut live_goals = BTreeSet::new();
        let (ents, goals) = rows::<Goal>(world);
        for (r, g) in goals.iter().enumerate() {
            if g.active == 0 { continue; }
            let e_idx = ents[r];
            live_goals.insert(e_idx);
            let Some(start) = aero_script::placed(world, e_idx).map(|p| p.position) else { continue };
            let dest = if !g.target.is_none() {
                aero_script::placed(world, g.target.index).map(|p| p.position)
            } else {
                Some(g.position)
            };
            let Some(dest) = dest else { continue };
            if !start.is_finite() || !dest.is_finite() { continue; }
            // Expand radius around blocked goals so detours around walls/buildings are discovered.
            let slot = self.goal_slot_map.get(e_idx as usize).and_then(|&si| self.goal_slots.get(si as usize));
            // Who already knows the way asks only now and then.
            let is_new = slot.is_none_or(|s| (s.target_pos - dest).length_squared() > 1.0);
            if is_new { self.goal_expand.remove(&e_idx); }
            let knows = !is_new && slot.is_some_and(|s| !s.partial && !s.waypoints.is_empty());
            if knows && self.scan_stamp.wrapping_add(e_idx) % 16 != 0 { continue; }
            // Once all that was asked for is built and has been tried.
            let no_path = is_settled && slot.is_some_and(|s| s.nav_version == self.nav_version && (s.partial || s.waypoints.is_empty() && s.state == crate::STATE_STUCK));
            let extra = if no_path {
                let v = self.goal_expand.entry(e_idx).or_insert(0);
                if *v < 6 { *v += 1; }
                *v
            } else {
                *self.goal_expand.get(&e_idx).unwrap_or(&0)
            };
            let d = dest - start;
            let flat = (d.x * d.x + d.z * d.z).sqrt();
            let steps = ((flat / (tw * 0.5)).ceil() as usize).clamp(1, 1024);
            for s in 0..=steps {
                let t = s as f32 / steps as f32;
                let p = start + d * t;
                let (cx, cz) = (to_t(p.x), to_t(p.z));
                let pad = extra + i32::from(s == 0 || s == steps);
                for tz in cz - pad..=cz + pad {
                    for tx in cx - pad..=cx + pad {
                        let c = (tx, tz);
                        self.tile_last_used.insert(c, now);
                        if !built.contains(&c) && !self.empty_tiles.contains(&c) {
                            self.dirty_tiles.insert(c);
                        }
                    }
                }
            }
        }
        self.goal_expand.retain(|k, _| live_goals.contains(k));
    }

    /// Tiles that are built, or known to be empty, are looked at again. Others are built when somebody goes there.
    fn changed_at(&mut self, places: &[Aabb]) {
        if places.is_empty() || (self.nav.tiles.is_empty() && self.empty_tiles.is_empty()) {
            return;
        }
        let tw = self.tile_world();
        let pad = self.nav_cfg.agent_radius + self.nav_cfg.cell_size * 2.0;
        let mut known: Vec<(i32, i32)> = self.nav.tiles.iter().map(|t| (t.tx, t.tz)).chain(self.empty_tiles.iter().copied()).collect();
        known.sort_unstable();
        for b in places {
            if !b.min.is_finite() || !b.max.is_finite() { continue; }
            let [x0, z0] = [b.min.x, b.min.z].map(|v| ((v - pad) / tw).floor() as i32);
            let [x1, z1] = [b.max.x, b.max.z].map(|v| ((v + pad) / tw).floor() as i32);
            for x in x0.max(known[0].0)..=x1.min(known[known.len() - 1].0) {
                let from = known.partition_point(|c| *c < (x, z0));
                for c in known[from..].iter().take_while(|c| **c <= (x, z1)) {
                    self.empty_tiles.remove(c);
                    self.dirty_tiles.insert(*c);
                }
            }
        }
    }

    pub(crate) fn enqueue_bounds(&mut self, bounds: Aabb) {
        if !bounds.min.is_finite() || !bounds.max.is_finite() { return; }
        let tw = self.tile_world();
        let pad = self.nav_cfg.agent_radius + self.nav_cfg.cell_size * 2.0;
        let tx0 = ((bounds.min.x - pad) / tw).floor() as i32;
        let tx1 = ((bounds.max.x + pad) / tw).floor() as i32;
        let tz0 = ((bounds.min.z - pad) / tw).floor() as i32;
        let tz1 = ((bounds.max.z + pad) / tw).floor() as i32;
        // Huge bounds (like a 2 km floor) only dirty already-built tiles, never spamming millions.
        if tx1.saturating_sub(tx0) > LARGE_TILE_SPAN
            || tz1.saturating_sub(tz0) > LARGE_TILE_SPAN
        {
            for t in &self.nav.tiles {
                if t.tx >= tx0 && t.tx <= tx1 && t.tz >= tz0 && t.tz <= tz1 {
                    self.dirty_tiles.insert((t.tx, t.tz));
                }
            }
            return;
        }
        for tz in tz0..=tz1 {
            for tx in tx0..=tx1 {
                self.empty_tiles.remove(&(tx, tz));
                self.dirty_tiles.insert((tx, tz));
            }
        }
    }

    pub(crate) fn evict_old_tiles(&mut self) {
        self.last_evict_time = self.sim_time;
        let cutoff = self.sim_time - TILE_EVICT_SECS;
        let stale: Vec<(i32, i32)> = self.nav.tiles.iter()
            .filter_map(|t| {
                let c = (t.tx, t.tz);
                let last = self.tile_last_used.get(&c).copied().unwrap_or(0.0);
                (last < cutoff).then_some(c)
            })
            .collect();
        if stale.is_empty() { return; }
        for (tx, tz) in stale {
            self.nav.remove_tile(tx, tz);
            self.tile_last_used.remove(&(tx, tz));
            self.dirty_tiles.remove(&(tx, tz));
        }
        self.nav_version = self.nav_version.wrapping_add(1);
    }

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
        true
    }

    fn pick_dirty_batch(&mut self, world: &World, budget: usize) -> Vec<(i32, i32)> {
        if budget >= self.dirty_tiles.len() {
            let out: Vec<(i32, i32)> = self.dirty_tiles.iter().copied().collect();
            self.dirty_tiles.clear();
            return out;
        }
        let anchors = self.collect_goal_anchors(world);
        if anchors.is_empty() {
            let out: Vec<(i32, i32)> = self.dirty_tiles.iter().copied().take(budget).collect();
            for c in &out { self.dirty_tiles.remove(c); }
            return out;
        }
        let mut scored: Vec<(i64, (i32, i32))> = self.dirty_tiles.iter().map(|&c| {
            let mut best = i64::MAX;
            for &(ax, az) in &anchors {
                let dx = (c.0 - ax) as i64;
                let dz = (c.1 - az) as i64;
                best = best.min(dx * dx + dz * dz);
            }
            (best, c)
        }).collect();
        scored.sort_unstable();
        scored.truncate(budget);
        let mut out: Vec<(i32, i32)> = scored.into_iter().map(|(_, c)| c).collect();
        out.sort_unstable();
        for c in &out { self.dirty_tiles.remove(c); }
        out
    }

    /// Checks static geometry for dirty tiles and builds up to `budget` tiles deterministically.
    pub(crate) fn update_nav(
        &mut self,
        world: &World,
        pool: &Pool,
        budget: usize,
        geo: Option<&dyn NavGeometry>,
        seed_all: bool,
    ) {
        let place_ver = world.table(Place::NAME).map(|t| t.version).unwrap_or(0);
        let body_ver = world.table(Body::NAME).map(|t| t.version).unwrap_or(0);
        let replaces = geo.is_some_and(|g| g.replaces_bodies());

        if let Some(g) = geo {
            if g.is_new() {
                self.empty_tiles.clear();
                self.dirty_tiles.extend(self.nav.tiles.iter().map(|t| (t.tx, t.tz)));
            }
            self.changed_at(g.dirty_bounds());
            if replaces {
                self.enqueue_goal_corridors(world);
            }
        }

        let need_scan = !self.nav_initialized
            || (!replaces && (body_ver != self.last_nav_body_ver
                || (place_ver != self.last_nav_place_ver && !self.statics_places_unchanged(world))));
        if need_scan {
            if !replaces {
                self.refresh_static_solids_and_dirty_tiles(world, seed_all);
            }
            self.last_nav_place_ver = place_ver;
            self.last_nav_body_ver = body_ver;
            self.nav_initialized = true;
        } else if place_ver != self.last_nav_place_ver {
            self.last_nav_place_ver = place_ver;
        }

        if !replaces {
            self.enqueue_goal_corridors(world);
        }

        if self.dirty_tiles.is_empty() || budget == 0 {
            return;
        }
        let batch = self.pick_dirty_batch(world, budget);
        let tw = self.tile_world();
        let pad = (self.nav_cfg.agent_radius / self.nav_cfg.cell_size).ceil() as f32
            * self.nav_cfg.cell_size + 0.5;
        let solids = &self.static_boxes;
        let grid = &self.static_grid;
        let large = &self.large_statics;
        let cfg = &self.nav_cfg;

        let mut results: Vec<Option<NavTile>> = vec![None; batch.len()];
        let out_ptr = TileOutPtr(results.as_mut_ptr());
        let grain = (batch.len() / pool.threads().max(1)).max(1);
        pool.run(batch.len(), grain, &|range| {
            let mut verts = Vec::new();
            let mut indices = Vec::new();
            let mut areas = Vec::new();
            for i in range {
                let (tx, tz) = batch[i];
                let min_x = tx as f32 * tw - pad;
                let max_x = (tx + 1) as f32 * tw + pad;
                let min_z = tz as f32 * tw - pad;
                let max_z = (tz + 1) as f32 * tw + pad;
                verts.clear();
                indices.clear();
                areas.clear();
                if !replaces {
                    if let Some(cell) = grid.get(&(tx, tz)) {
                        for &si in cell {
                            let sb = &solids[si as usize];
                            if sb.max.x < min_x || sb.min.x > max_x
                                || sb.max.z < min_z || sb.min.z > max_z
                            { continue; }
                            sb.push_tris(&mut verts, &mut indices, &mut areas);
                        }
                    }
                    for &si in large {
                        let sb = &solids[si as usize];
                        if sb.max.x < min_x || sb.min.x > max_x
                            || sb.max.z < min_z || sb.min.z > max_z
                        { continue; }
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
        let now = self.sim_time;
        for (i, &(tx, tz)) in batch.iter().enumerate() {
            if let Some(tile) = results[i].take() {
                self.nav.set_tile(tile);
                self.empty_tiles.remove(&(tx, tz));
                self.tile_last_used.insert((tx, tz), now);
            } else {
                self.nav.remove_tile(tx, tz);
                self.empty_tiles.insert((tx, tz));
                self.tile_last_used.remove(&(tx, tz));
            }
            self.rebuilt_tiles_total += 1;
        }
        self.nav_version = self.nav_version.wrapping_add(1);
    }

    fn refresh_static_solids_and_dirty_tiles(&mut self, world: &World, seed_all: bool) {
        let mut new_keys: Vec<StaticShapeKey> = Vec::with_capacity(self.static_keys.len());
        let mut new_solids: Vec<StaticSolid> = Vec::with_capacity(self.static_boxes.len());
        if world.table(Body::NAME).is_ok_and(|t| !t.is_empty()) {
            let (ents, bodies) = rows::<Body>(world);
            for (r, b) in bodies.iter().enumerate() {
                if b.kind != 0 || b.sensor != 0 { continue; }
                let Some(p) = aero_script::placed(world, ents[r]) else { continue };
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
        if self.nav_initialized && new_keys == self.static_keys && !seed_all {
            return;
        }
        // Diff old vs new sorted statics so moved/added/removed solids only dirty their own tiles.
        let mut changed_boxes: Vec<Aabb> = Vec::new();
        let (mut i, mut j) = (0usize, 0usize);
        while i < self.static_boxes.len() || j < new_solids.len() {
            match (self.static_boxes.get(i), new_solids.get(j)) {
                (Some(a), Some(b)) if a.entity == b.entity => {
                    let ak = &self.static_keys[i];
                    let bk = &new_keys[j];
                    if ak != bk {
                        changed_boxes.push(Aabb { min: a.min, max: a.max });
                        changed_boxes.push(Aabb { min: b.min, max: b.max });
                    }
                    i += 1; j += 1;
                }
                (Some(a), Some(b)) if a.entity < b.entity => {
                    changed_boxes.push(Aabb { min: a.min, max: a.max });
                    i += 1;
                }
                (Some(a), None) => {
                    changed_boxes.push(Aabb { min: a.min, max: a.max });
                    i += 1;
                }
                (_, Some(b)) => {
                    changed_boxes.push(Aabb { min: b.min, max: b.max });
                    j += 1;
                }
                _ => break,
            }
        }
        self.static_keys = new_keys;
        self.static_boxes = new_solids;
        self.rebuild_static_grid();

        if seed_all {
            // Explicit flush builds tiles covering static geometry (legacy tests & editors).
            let tw = self.tile_world();
            let pad = self.nav_cfg.agent_radius + self.nav_cfg.cell_size * 2.0;
            for sb in &self.static_boxes {
                let tx0 = ((sb.min.x - pad) / tw).floor() as i32;
                let tx1 = ((sb.max.x + pad) / tw).floor() as i32;
                let tz0 = ((sb.min.z - pad) / tw).floor() as i32;
                let tz1 = ((sb.max.z + pad) / tw).floor() as i32;
                let (cx0, cx1) = if tx1 - tx0 > 64 { (tx0.max(-16), tx1.min(16)) } else { (tx0, tx1) };
                let (cz0, cz1) = if tz1 - tz0 > 64 { (tz0.max(-16), tz1.min(16)) } else { (tz0, tz1) };
                for tz in cz0..=cz1 {
                    for tx in cx0..=cx1 {
                        let c = (tx, tz);
                        if !self.has_tile(c) {
                            self.dirty_tiles.insert(c);
                        }
                    }
                }
            }
        }
        for bb in changed_boxes {
            if !self.nav.tiles.is_empty() || seed_all {
                self.mark_existing_dirty(bb);
            }
        }
        // Keep tile_sigs deterministic for snapshots (stores per-tile dirty summary only).
        let _ = (mix_u64, mix_f32);
    }

    fn mark_existing_dirty(&mut self, bb: Aabb) {
        let tw = self.tile_world();
        let pad = self.nav_cfg.agent_radius + self.nav_cfg.cell_size * 2.0;
        let tx0 = ((bb.min.x - pad) / tw).floor() as i32;
        let tx1 = ((bb.max.x + pad) / tw).floor() as i32;
        let tz0 = ((bb.min.z - pad) / tw).floor() as i32;
        let tz1 = ((bb.max.z + pad) / tw).floor() as i32;
        for t in &self.nav.tiles {
            if t.tx >= tx0 && t.tx <= tx1 && t.tz >= tz0 && t.tz <= tz1 {
                self.empty_tiles.remove(&(t.tx, t.tz));
                self.dirty_tiles.insert((t.tx, t.tz));
            }
        }
        self.empty_tiles.retain(|&(tx, tz)| !(tx >= tx0 && tx <= tx1 && tz >= tz0 && tz <= tz1));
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
                let Some(place) = aero_script::placed(world, ents[r]) else { continue };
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
                let Some(place) = aero_script::placed(world, ents[r]) else { continue };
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

    /// 2D DDA grid traversal over tiles crossed by `a -> b`, plus `large_statics`.
    pub(crate) fn segment_visible(&self, a: Vec3, b: Vec3) -> bool {
        for &si in &self.large_statics {
            if self.static_boxes[si as usize].blocks_segment(a, b) {
                return false;
            }
        }
        let tw = self.tile_world();
        let (mut tx, mut tz) = ((a.x / tw).floor() as i32, (a.z / tw).floor() as i32);
        let (ex, ez) = ((b.x / tw).floor() as i32, (b.z / tw).floor() as i32);
        let dx = b.x - a.x;
        let dz = b.z - a.z;
        let step_x = if dx > 0.0 { 1 } else if dx < 0.0 { -1 } else { 0 };
        let step_z = if dz > 0.0 { 1 } else if dz < 0.0 { -1 } else { 0 };
        let t_dx = if dx != 0.0 { (tw / dx).abs() } else { f32::INFINITY };
        let t_dz = if dz != 0.0 { (tw / dz).abs() } else { f32::INFINITY };
        let mut t_max_x = if dx > 0.0 {
            ((tx + 1) as f32 * tw - a.x) / dx
        } else if dx < 0.0 {
            (tx as f32 * tw - a.x) / dx
        } else { f32::INFINITY };
        let mut t_max_z = if dz > 0.0 {
            ((tz + 1) as f32 * tw - a.z) / dz
        } else if dz < 0.0 {
            (tz as f32 * tw - a.z) / dz
        } else { f32::INFINITY };
        for _ in 0..1024 {
            if let Some(cell) = self.static_grid.get(&(tx, tz)) {
                for &si in cell {
                    if self.static_boxes[si as usize].blocks_segment(a, b) {
                        return false;
                    }
                }
            }
            if tx == ex && tz == ez { break; }
            if t_max_x < t_max_z {
                tx += step_x;
                t_max_x += t_dx;
            } else {
                tz += step_z;
                t_max_z += t_dz;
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
        // Fine enough for doors.
        cell_size: 0.2,
        cell_height: 0.2,
        agent_height: 1.8,
        agent_radius: 0.35,
        max_climb: 0.5,
        tile_cells: 32,
        min_region_area: 6,
        ..NavConfig::default()
    }
}
