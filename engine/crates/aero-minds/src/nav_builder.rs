//! Incremental tile-by-tile navmesh builder from static bodies, plus doors, jumps, and LOS boxes.

use crate::components::{NavDoor, NavJump};
use crate::Minds;
use aero_jobs::Pool;
use aero_math::{Aabb, Quat, Vec3};
use aero_nav::{build_single_tile, LinkKind, NavConfig, NavLink, NavTile};
use aero_script::{row_of, rows, Body, Component, Model, Place};
use crate::nav_solid::{Ground, Solid};
use std::sync::Arc;
use aero_world::{Entity, World};
use std::collections::BTreeMap;

/// Static world AABB tracked both for tile dirty-hashing and built-in LOS ray occlusion.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StaticBox {
    pub entity: u32,
    pub min: Vec3,
    pub max: Vec3,
}

impl StaticBox {
    /// Slab ray-AABB test returning true if the segment `a -> b` intersects this box.
    pub fn blocks_segment(&self, a: Vec3, b: Vec3) -> bool {
        let d = b - a;
        let (mut tmin, mut tmax) = (0.001f32, 0.999f32);
        for ax in 0..3 {
            let (o, dv, lo, hi) = (a[ax], d[ax], self.min[ax], self.max[ax]);
            if dv.abs() < 1e-8 {
                if o < lo || o > hi { return false; }
            } else {
                let inv = 1.0 / dv;
                let mut t1 = (lo - o) * inv;
                let mut t2 = (hi - o) * inv;
                if t1 > t2 { std::mem::swap(&mut t1, &mut t2); }
                tmin = tmin.max(t1);
                tmax = tmax.min(t2);
                if tmin > tmax { return false; }
            }
        }
        true
    }
}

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

fn body_world_aabb(pos: Vec3, rot: Quat, scale: Vec3, body: &Body, solid: Option<&Solid>) -> Aabb {
    let sc = Vec3::new(scale.x.abs().max(1e-4), scale.y.abs().max(1e-4), scale.z.abs().max(1e-4));
    let mut middle = Vec3::ZERO;
    let local_half = match body.shape {
        2 => {
            let r = if body.half.x > 0.0 { body.half.x } else { 0.5 };
            Vec3::splat(r * sc.x.max(sc.y).max(sc.z))
        }
        3 | 4 => {
            let r = if body.half.x > 0.0 { body.half.x } else { 0.5 };
            let hh = (if body.half.y > 0.0 { body.half.y } else { 0.5 }
                + if body.shape == 3 { r } else { 0.0 }) * sc.y;
            Vec3::new(r * sc.x.max(sc.z), hh, r * sc.x.max(sc.z))
        }
        _ => {
            let h = if body.half.x > 0.0 && body.half.y > 0.0 && body.half.z > 0.0 {
                body.half
            } else if let Some(bounds) = solid.map(|s| s.bounds).filter(|b| b.min.is_finite() && b.max.is_finite()) {
                middle = (bounds.min + bounds.max) * 0.5 * scale;
                (bounds.max - bounds.min) * 0.5
            } else {
                Vec3::splat(0.5)
            };
            h * sc
        }
    };
    let corners = [
        Vec3::new(-local_half.x, -local_half.y, -local_half.z),
        Vec3::new(local_half.x, -local_half.y, -local_half.z),
        Vec3::new(local_half.x, local_half.y, -local_half.z),
        Vec3::new(-local_half.x, local_half.y, -local_half.z),
        Vec3::new(-local_half.x, -local_half.y, local_half.z),
        Vec3::new(local_half.x, -local_half.y, local_half.z),
        Vec3::new(local_half.x, local_half.y, local_half.z),
        Vec3::new(-local_half.x, local_half.y, local_half.z),
    ];
    let mut bb = Aabb::EMPTY;
    for c in corners {
        let wp = pos + rot * (middle + c);
        bb = bb.join(Aabb { min: wp, max: wp });
    }
    bb
}

/// Appends the 12 CCW triangles of an axis-aligned box into the triangle soup.
fn push_box_tris(bb: Aabb, verts: &mut Vec<Vec3>, indices: &mut Vec<u32>, areas: &mut Vec<u8>) {
    let base = verts.len() as u32;
    let (mn, mx) = (bb.min, bb.max);
    verts.extend_from_slice(&[
        Vec3::new(mn.x, mn.y, mn.z), Vec3::new(mx.x, mn.y, mn.z),
        Vec3::new(mx.x, mn.y, mx.z), Vec3::new(mn.x, mn.y, mx.z),
        Vec3::new(mn.x, mx.y, mn.z), Vec3::new(mx.x, mx.y, mn.z),
        Vec3::new(mx.x, mx.y, mx.z), Vec3::new(mn.x, mx.y, mx.z),
    ]);
    let tris = [
        [4, 7, 6], [4, 6, 5], // +Y top
        [0, 1, 2], [0, 2, 3], // -Y bottom
        [0, 4, 5], [0, 5, 1], // -Z
        [2, 6, 7], [2, 7, 3], // +Z
        [1, 5, 6], [1, 6, 2], // +X
        [3, 7, 4], [3, 4, 0], // -X
    ];
    for t in tris {
        indices.extend_from_slice(&[base + t[0], base + t[1], base + t[2]]);
        areas.push(0);
    }
    // Fill solid box interior with closely spaced horizontal plates so voxel clearance rejects
    // hollow gaps between floor and tall box roofs.
    let step = 0.5f32;
    let mut y = mn.y + step;
    while y < mx.y - 0.1 {
        let ib = verts.len() as u32;
        verts.extend_from_slice(&[
            Vec3::new(mn.x, y, mn.z), Vec3::new(mx.x, y, mn.z),
            Vec3::new(mx.x, y, mx.z), Vec3::new(mn.x, y, mx.z),
        ]);
        indices.extend_from_slice(&[ib, ib + 3, ib + 2, ib, ib + 2, ib + 1]);
        areas.push(0);
        areas.push(0);
        y += step;
    }
}

fn mix_u64(h: &mut u64, v: u64) {
    *h ^= v;
    *h = h.wrapping_mul(0x100_0000_01b3);
}

fn mix_f32(h: &mut u64, v: f32) {
    mix_u64(h, (if v == 0.0 { 0 } else { v.to_bits() }) as u64);
}

impl Minds {
    /// Checks static geometry for dirty tiles and builds up to `budget` tiles deterministically.
    pub(crate) fn update_nav(&mut self, world: &World, pool: &Pool, budget: usize) {
        let place_ver = world.table(Place::NAME).map(|t| t.version).unwrap_or(0);
        let body_ver = world.table(Body::NAME).map(|t| t.version).unwrap_or(0);
        let dirty = !self.nav_initialized
            || place_ver != self.last_nav_place_ver
            || body_ver != self.last_nav_body_ver
            || self.lost_grounds;
        if dirty {
            self.refresh_static_boxes_and_dirty_tiles(world);
            self.last_nav_place_ver = place_ver;
            self.last_nav_body_ver = body_ver;
            self.nav_initialized = true;
            self.lost_grounds = false;
        }
        if self.dirty_tiles.is_empty() || budget == 0 {
            return;
        }
        let take = budget.min(self.dirty_tiles.len());
        let batch: Vec<(i32, i32)> = self.dirty_tiles.drain(..take).collect();
        let tile_world = self.nav_cfg.tile_cells as f32 * self.nav_cfg.cell_size;
        let pad = (self.nav_cfg.agent_radius / self.nav_cfg.cell_size).ceil() as f32
            * self.nav_cfg.cell_size + 0.5;
        let (boxes, grounds) = (&self.static_boxes, &self.grounds);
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
                for sb in boxes {
                    if sb.max.x < min_x || sb.min.x > max_x || sb.max.z < min_z || sb.min.z > max_z {
                        continue;
                    }
                    if let Some(ground) = grounds.get(&sb.entity) {
                        ground.put((tx, tz), &mut verts, &mut indices, &mut areas);
                        continue;
                    }
                    push_box_tris(Aabb { min: sb.min, max: sb.max }, &mut verts, &mut indices, &mut areas);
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

    fn refresh_static_boxes_and_dirty_tiles(&mut self, world: &World) {
        self.static_boxes.clear();
        let mut old = std::mem::take(&mut self.grounds);
        let tile = (self.nav_cfg.tile_cells as f32 * self.nav_cfg.cell_size).max(0.1);
        let around = self.nav_cfg.agent_radius + self.nav_cfg.cell_size * 2.0 + 0.5;
        let (ents, bodies) = rows::<Body>(world);
        for (r, b) in bodies.iter().enumerate() {
            if b.kind != 0 || b.sensor != 0 { continue; }
            let Some(p) = row_of::<Place>(world, ents[r]) else { continue };
            if !p.position.is_finite() || !p.scale.is_finite() { continue; }
            let q = if p.rotation.dot(p.rotation) > 1e-8 && p.rotation.x.is_finite() {
                p.rotation.normalize()
            } else { Quat::IDENTITY };
            let has_half = b.half.x > 0.0 && b.half.y > 0.0 && b.half.z > 0.0;
            // Only those that take their shape from their model have to know it.
            let shape = if matches!(b.shape, 6) || (!has_half && !matches!(b.shape, 2..=4)) {
                row_of::<Model>(world, ents[r]).map(|m| world.texts.get(m.shape)).filter(|name| !name.is_empty())
            } else {
                None
            };
            let solid: Option<Arc<Solid>> = shape.and_then(|name| self.solids.as_mut().and_then(|give| give(name)));
            let mut bb = body_world_aabb(p.position, q, p.scale, b, solid.as_deref());
            if let Some(solid) = solid.filter(|s| b.shape == 6 || (b.shape == 0 && s.is_exact)) {
                let mut key = 0xcbf2_9ce4_8422_2325u64;
                shape.unwrap_or("").bytes().for_each(|c| mix_u64(&mut key, c as u64));
                for v in [p.position.x, p.position.y, p.position.z, q.x, q.y, q.z, q.w, p.scale.x, p.scale.y, p.scale.z] {
                    mix_f32(&mut key, v);
                }
                let kept = old.remove(&ents[r]).filter(|g| g.key == key);
                let ground = kept.unwrap_or_else(|| Ground::new(&solid, key, (p.position, q, p.scale), tile, around));
                bb = ground.bounds;
                self.grounds.insert(ents[r], ground);
            }
            self.static_boxes.push(StaticBox { entity: ents[r], min: bb.min, max: bb.max });
        }
        self.static_boxes.sort_by_key(|s| s.entity);
        let tile_world = (self.nav_cfg.tile_cells as f32 * self.nav_cfg.cell_size).max(0.1);
        let pad = self.nav_cfg.agent_radius + self.nav_cfg.cell_size * 2.0;
        let mut next_sigs: BTreeMap<(i32, i32), u64> = BTreeMap::new();
        for sb in &self.static_boxes {
            let tx0 = ((sb.min.x - pad) / tile_world).floor() as i32;
            let tx1 = ((sb.max.x + pad) / tile_world).floor() as i32;
            let tz0 = ((sb.min.z - pad) / tile_world).floor() as i32;
            let tz1 = ((sb.max.z + pad) / tile_world).floor() as i32;
            let key = self.grounds.get(&sb.entity).map_or(0, |g| g.key);
            if (tx1 - tx0) > 64 || (tz1 - tz0) > 64 {
                // Clamp gigantic floors to bounded span around origin to avoid OOM tile spam.
                let (cx0, cx1) = (tx0.max(-16), tx1.min(16));
                let (cz0, cz1) = (tz0.max(-16), tz1.min(16));
                for tz in cz0..=cz1 {
                    for tx in cx0..=cx1 {
                        let h = next_sigs.entry((tx, tz)).or_insert(0xcbf2_9ce4_8422_2325u64);
                        mix_f32(h, sb.min.x); mix_f32(h, sb.min.y); mix_f32(h, sb.min.z);
                        mix_f32(h, sb.max.x); mix_f32(h, sb.max.y); mix_f32(h, sb.max.z);
                        if key != 0 { mix_u64(h, key); }
                    }
                }
                continue;
            }
            for tz in tz0..=tz1 {
                for tx in tx0..=tx1 {
                    let h = next_sigs.entry((tx, tz)).or_insert(0xcbf2_9ce4_8422_2325u64);
                    mix_f32(h, sb.min.x); mix_f32(h, sb.min.y); mix_f32(h, sb.min.z);
                    mix_f32(h, sb.max.x); mix_f32(h, sb.max.y); mix_f32(h, sb.max.z);
                    if key != 0 { mix_u64(h, key); }
                }
            }
        }
        // Enqueue tiles whose signature changed or that disappeared.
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
        let mut changed = false;
        if world.table(NavDoor::NAME).is_ok() {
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
        if world.table(NavJump::NAME).is_ok() {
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
            if sb.blocks_segment(a, b) && self.grounds.get(&sb.entity).is_none_or(|g| g.blocks(a, b)) {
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
