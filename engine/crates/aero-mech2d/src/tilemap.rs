//! Tile-map to smooth ghost-vertex `Shape2D::chain` contour builder.

use crate::components::TileMap2D;
use crate::schema_map::clean_f;
use crate::Mechanics2D;
use aero_math::Vec2;
use aero_physics2d::{BodyDesc2D, BodyId2D, Shape2D};
use aero_script::{row_of, rows, Component, Place, Tiles};
use aero_world::{Entity, World};
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub(crate) struct TileMapData {
    pub width: usize,
    pub height: usize,
    pub tile_size: f32,
    pub solid: Vec<u8>,
    pub version: u32,
}

/// Numbers of the texts `rows` and `open`, and the size of a tile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TileTexts(u32, u32, f32);

#[derive(Clone, Debug)]
pub(crate) struct TileMapSlot {
    pub entity: Entity,
    pub bodies: Vec<BodyId2D>,
    pub built_version: u32,
    pub last_pos: Vec2,
    pub seen: u32,
}

/// Extracts exposed directed boundary edges from a solid tile grid and stitches them into
/// maximal closed or open polylines suitable for `Shape2D::chain`.
pub(crate) fn build_tile_chains(width: usize, height: usize, tile_size: f32, solid: &[u8]) -> Vec<Vec<Vec2>> {
    let is_solid = |x: isize, y: isize| -> bool {
        if x < 0 || y < 0 || x >= width as isize || y >= height as isize {
            return false;
        }
        solid.get(y as usize * width + x as usize).copied().unwrap_or(0) != 0
    };
    // Emit CCW boundary edges (solid on left of directed edge `a -> b`) on integer lattice.
    let mut out_edges: BTreeMap<(i32, i32), Vec<(i32, i32)>> = BTreeMap::new();
    for y in 0..height as isize {
        for x in 0..width as isize {
            if !is_solid(x, y) { continue; }
            let (xi, yi) = (x as i32, y as i32);
            // Bottom edge (left->right)
            if !is_solid(x, y - 1) { out_edges.entry((xi, yi)).or_default().push((xi + 1, yi)); }
            // Right edge (bottom->top)
            if !is_solid(x + 1, y) { out_edges.entry((xi + 1, yi)).or_default().push((xi + 1, yi + 1)); }
            // Top edge (right->left)
            if !is_solid(x, y + 1) { out_edges.entry((xi + 1, yi + 1)).or_default().push((xi, yi + 1)); }
            // Left edge (top->bottom)
            if !is_solid(x - 1, y) { out_edges.entry((xi, yi + 1)).or_default().push((xi, yi)); }
        }
    }
    let mut loops = Vec::new();
    while let Some((&start, _)) = out_edges.iter().next() {
        let mut pts = vec![start];
        let mut cur = start;
        loop {
            let next_opt = if let Some(list) = out_edges.get_mut(&cur) {
                let n = list.pop();
                if list.is_empty() { out_edges.remove(&cur); }
                n
            } else {
                None
            };
            let Some(next) = next_opt else { break };
            if next == start { break; }
            pts.push(next);
            cur = next;
        }
        if pts.len() < 3 { continue; }
        // Merge collinear consecutive edges so flat floors become single seamless segments.
        let mut simp = Vec::with_capacity(pts.len());
        let m = pts.len();
        for i in 0..m {
            let prev = pts[(i + m - 1) % m];
            let p = pts[i];
            let next = pts[(i + 1) % m];
            let d1 = (p.0 - prev.0, p.1 - prev.1);
            let d2 = (next.0 - p.0, next.1 - p.1);
            if d1.0 * d2.1 - d1.1 * d2.0 != 0 {
                simp.push(p);
            }
        }
        if simp.len() >= 3 {
            // Note: CW outer loop keeps outward normals facing away from solid cells in `Shape2D::chain`.
            let world_pts: Vec<Vec2> = simp.into_iter().rev()
                .map(|(x, y)| Vec2::new(x as f32 * tile_size, y as f32 * tile_size))
                .collect();
            loops.push(world_pts);
        }
    }
    loops
}

impl Mechanics2D {
    /// Replaces solid tile occupancy (`0` empty, non-zero solid) for a `TileMap2D` entity.
    pub fn set_tile_map(
        &mut self,
        entity: Entity,
        width: usize,
        height: usize,
        tile_size: f32,
        solid: Vec<u8>,
    ) {
        let w = width.clamp(1, 256);
        let h = height.clamp(1, 256);
        let ts = clean_f(tile_size, 1.0).clamp(0.05, 100.0);
        let mut data = solid;
        data.resize(w * h, 0);
        let ver = self.tile_data.get(&entity).map(|d| d.version.wrapping_add(1)).unwrap_or(1);
        self.tile_data.insert(
            entity,
            TileMapData { width: w, height: h, tile_size: ts, solid: data, version: ver },
        );
    }

    /// Reads the rows of a map if they are others than before.
    fn read_tiles(&mut self, world: &World, entity: Entity, map: &TileMap2D) {
        let texts = TileTexts(map.rows.0, map.open.0, map.tile_size);
        if map.rows.0 == 0 {
            // Nothing is left of rows that were taken away. Tiles from `set_tile_map` stay.
            if self.tile_texts.remove(&entity).is_some() {
                self.set_tile_map(entity, 1, 1, map.tile_size, Vec::new());
            }
            return;
        }
        if self.tile_texts.insert(entity, texts) == Some(texts) {
            return;
        }
        let tiles = Tiles::read(world.texts.get(map.rows), "", world.texts.get(map.open));
        let size = clean_f(map.tile_size, 1.0).clamp(0.05, 100.0);
        let is_same = |d: &TileMapData| {
            (d.width, d.height, d.tile_size) == (tiles.width.max(1), tiles.height.max(1), size) && d.solid == tiles.solid
        };
        if !self.tile_data.get(&entity).is_some_and(is_same) {
            self.set_tile_map(entity, tiles.width, tiles.height, size, tiles.solid);
        }
    }

    pub(crate) fn sync_tile_maps(&mut self, world: &World, stamp: u32) {
        if world.table(TileMap2D::NAME).is_err() {
            for s in self.tile_slots.drain(..) {
                for b in s.bodies { self.phys.remove_body(b); }
            }
            return;
        }
        let (ents, list) = rows::<TileMap2D>(world);
        for (row, tm) in list.iter().enumerate() {
            let Some(ea) = world.entity(ents[row]) else { continue };
            let Some(place) = row_of::<Place>(world, ents[row]) else { continue };
            self.read_tiles(world, ea, tm);
            let Some(data) = self.tile_data.get(&ea) else { continue };
            let p2 = Vec2::new(place.position.x, place.position.y);
            let target_ver = data.version.wrapping_add(tm.version);
            let idx = if let Some(pos) = self.tile_slots.iter().position(|s| s.entity == ea) {
                self.tile_slots[pos].seen = stamp;
                pos
            } else {
                self.tile_slots.push(TileMapSlot {
                    entity: ea, bodies: Vec::new(), built_version: u32::MAX, last_pos: p2, seen: stamp,
                });
                self.tile_slots.len() - 1
            };
            if self.tile_slots[idx].built_version == target_ver {
                if self.tile_slots[idx].last_pos != p2 {
                    for &b in &self.tile_slots[idx].bodies {
                        self.phys.set_transform(b, p2, 0.0);
                    }
                    self.tile_slots[idx].last_pos = p2;
                }
                continue;
            }
            let old = std::mem::take(&mut self.tile_slots[idx].bodies);
            for b in old { self.phys.remove_body(b); }
            let loops = build_tile_chains(data.width, data.height, data.tile_size, &data.solid);
            let mut new_bodies = Vec::with_capacity(loops.len());
            for pts in loops {
                if let Ok(sh) = Shape2D::chain(&pts, true, false) {
                    let sid = self.phys.add_shape(sh);
                    if let Ok(bid) = self.phys.add_body(BodyDesc2D::static_body(sid, p2)) {
                        new_bodies.push(bid);
                    }
                }
            }
            self.tile_slots[idx].bodies = new_bodies;
            self.tile_slots[idx].built_version = target_ver;
            self.tile_slots[idx].last_pos = p2;
        }
        let mut i = 0;
        while i < self.tile_slots.len() {
            if self.tile_slots[i].seen != stamp {
                let s = self.tile_slots.swap_remove(i);
                if self.tile_texts.remove(&s.entity).is_some() {
                    self.tile_data.remove(&s.entity);
                }
                for b in s.bodies { self.phys.remove_body(b); }
            } else { i += 1; }
        }
    }
}
