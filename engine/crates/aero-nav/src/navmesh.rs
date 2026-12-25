//! Navigation mesh tiles, local portal relinking, dynamic obstacles, raycast, and sampling.
use crate::obstacles::{DynamicObstacle, ObstacleId, ObstacleShape};
use crate::orca::OrcaObstacle;
pub use crate::poly::{NavPoly, PolyNeighbor, PolyRef, MAX_VERTS_PER_POLY};
use aero_math::{Aabb, Rng, Vec2, Vec3};

pub const MAX_AREAS: usize = 32;
pub const NO_LINK: u32 = u32::MAX;

/// Validation or build error returned by `aero-nav`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavError {
    pub message: String,
}

impl NavError {
    pub fn new(msg: impl Into<String>) -> Self {
        Self { message: msg.into() }
    }
}

impl std::fmt::Display for NavError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for NavError {}

/// Kind of off-mesh traversal link connecting two walkable polygons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    Jump,
    Ladder,
    Door,
}

/// Off-mesh traversal connection (jump, ladder, or toggleable door).
#[derive(Clone, Debug)]
pub struct NavLink {
    pub id: u32,
    pub start: Vec3,
    pub end: Vec3,
    pub kind: LinkKind,
    pub area: u8,
    pub cost: f32,
    pub bidirectional: bool,
    pub enabled: bool,
    pub start_poly: Option<PolyRef>,
    pub end_poly: Option<PolyRef>,
}

/// One spatial tile of convex polygons sorted by grid coordinates `(tx, tz)`.
#[derive(Clone, Debug)]
pub struct NavTile {
    pub tx: i32,
    pub tz: i32,
    pub bounds: Aabb,
    pub polys: Vec<NavPoly>,
}

/// Raycast hit information along the walkable surface.
#[derive(Clone, Copy, Debug)]
pub struct RaycastHit {
    pub t: f32,
    pub position: Vec3,
    pub normal: Vec3,
    pub hit_poly: PolyRef,
}

/// Tiled navigation mesh with area costs, off-mesh links, local relinking, and dynamic obstacles.
#[derive(Clone, Debug)]
pub struct NavMesh {
    pub tiles: Vec<NavTile>,
    pub links: Vec<NavLink>,
    pub area_costs: [f32; MAX_AREAS],
    pub tile_world_size: f32,
    pub max_link_gap: f32,
    /// Number of tile-pair checks performed on the most recent relink (verifies local relinking).
    pub last_relink_pairs: usize,
    obstacles: Vec<DynamicObstacle>,
    blocked_polys: Vec<Vec<u16>>,
    next_obstacle_id: u32,
}

impl NavMesh {
    pub fn new(tile_world_size: f32, max_climb: f32) -> Self {
        Self {
            tiles: Vec::new(), links: Vec::new(), area_costs: [1.0; MAX_AREAS],
            tile_world_size: tile_world_size.max(0.1), max_link_gap: max_climb.max(0.25),
            last_relink_pairs: 0, obstacles: Vec::new(), blocked_polys: Vec::new(), next_obstacle_id: 1,
        }
    }

    pub fn set_area_cost(&mut self, area: u8, cost: f32) {
        if (area as usize) < MAX_AREAS { self.area_costs[area as usize] = cost.max(0.01); }
    }

    pub fn poly_count(&self) -> usize {
        self.tiles.iter().map(|t| t.polys.len()).sum()
    }

    pub fn get_poly(&self, r: PolyRef) -> Option<&NavPoly> {
        self.tiles.get(r.tile as usize)?.polys.get(r.poly as usize)
    }

    pub fn is_poly_blocked(&self, r: PolyRef) -> bool {
        self.blocked_polys
            .get(r.tile as usize)
            .and_then(|v| v.get(r.poly as usize))
            .map_or(false, |&c| c > 0)
    }

    /// Replaces or inserts a tile and relinks **only** that tile and its immediate 8 neighbors.
    pub fn set_tile(&mut self, tile: NavTile) {
        let key = (tile.tx, tile.tz);
        let bounds = tile.bounds.grow(4.0);
        if let Some(pos) = self.tiles.iter().position(|t| (t.tx, t.tz) == key) {
            self.tiles[pos] = tile;
            self.blocked_polys[pos] = vec![0; self.tiles[pos].polys.len()];
        } else {
            // Preserve existing portal refs pointing outside the relinked neighborhood.
            let insert_at = self.tiles.partition_point(|t| (t.tx, t.tz) < key);
            self.tiles.insert(insert_at, tile);
            for t in &mut self.tiles {
                for p in &mut t.polys {
                    for slot in &mut p.neighbors {
                        if let Some(nb) = slot.as_mut() {
                            if nb.target.tile as usize >= insert_at {
                                nb.target.tile += 1;
                            }
                        }
                    }
                }
            }
            self.sync_blocked_layout();
        }
        self.relink_local(key.0, key.1);
        self.rebind_links_in(bounds);
        self.recarve_all_obstacles();
    }

    /// Removes tile `(tx, tz)` and relinks its adjacent neighbors.
    pub fn remove_tile(&mut self, tx: i32, tz: i32) {
        if let Some(pos) = self.tiles.iter().position(|t| (t.tx, t.tz) == (tx, tz)) {
            let bounds = self.tiles[pos].bounds.grow(4.0);
            self.tiles.remove(pos);
            for t in &mut self.tiles {
                for p in &mut t.polys {
                    for slot in &mut p.neighbors {
                        if let Some(nb) = slot.as_mut() {
                            if nb.target.tile as usize == pos {
                                *slot = None;
                            } else if nb.target.tile as usize > pos {
                                nb.target.tile -= 1;
                            }
                        }
                    }
                }
            }
            self.sync_blocked_layout();
            self.relink_local(tx, tz);
            self.rebind_links_in(bounds);
            self.recarve_all_obstacles();
        }
    }

    fn sync_blocked_layout(&mut self) {
        self.blocked_polys = self.tiles.iter().map(|t| vec![0u16; t.polys.len()]).collect();
    }

    /// Relinks portals across all loaded tiles (used after initial full build).
    pub fn relink_portals(&mut self) {
        self.sync_blocked_layout();
        for t in &mut self.tiles {
            for p in &mut t.polys {
                for slot in &mut p.neighbors { *slot = None; }
            }
        }
        let mut pairs = 0usize;
        let eps = 0.12f32;
        let climb = self.max_link_gap;
        for t0 in 0..self.tiles.len() {
            let (tx0, tz0) = (self.tiles[t0].tx, self.tiles[t0].tz);
            for t1 in t0..self.tiles.len() {
                let (tx1, tz1) = (self.tiles[t1].tx, self.tiles[t1].tz);
                if (tx0 - tx1).abs() > 1 || (tz0 - tz1).abs() > 1 { continue; }
                pairs += 1;
                link_tiles(&mut self.tiles, t0, t1, eps, climb);
            }
        }
        self.last_relink_pairs = pairs;
    }

    /// Relinks only tiles within Chebyshev distance 1 of `(cx, cz)`.
    pub fn relink_local(&mut self, cx: i32, cz: i32) {
        let local: Vec<usize> = self
            .tiles
            .iter()
            .enumerate()
            .filter(|(_, t)| (t.tx - cx).abs() <= 1 && (t.tz - cz).abs() <= 1)
            .map(|(i, _)| i)
            .collect();
        for &ti in &local {
            for p in &mut self.tiles[ti].polys {
                for slot in &mut p.neighbors {
                    // Only clear portals whose target lies inside `local`; keep outer portals intact.
                    if let Some(nb) = slot {
                        if local.contains(&(nb.target.tile as usize)) {
                            *slot = None;
                        }
                    }
                }
            }
        }
        let mut pairs = 0usize;
        let eps = 0.12f32;
        let climb = self.max_link_gap;
        for (idx, &t0) in local.iter().enumerate() {
            let (tx0, tz0) = (self.tiles[t0].tx, self.tiles[t0].tz);
            for &t1 in &local[idx..] {
                let (tx1, tz1) = (self.tiles[t1].tx, self.tiles[t1].tz);
                if (tx0 - tx1).abs() > 1 || (tz0 - tz1).abs() > 1 { continue; }
                pairs += 1;
                link_tiles(&mut self.tiles, t0, t1, eps, climb);
            }
        }
        self.last_relink_pairs = pairs;
    }

    /// Adds a dynamic box or cylinder obstacle, carving overlapping polygons cleanly.
    pub fn add_obstacle(&mut self, shape: ObstacleShape) -> ObstacleId {
        let id = ObstacleId(self.next_obstacle_id);
        self.next_obstacle_id += 1;
        let carved = self.carve_shape(shape, 1);
        self.obstacles.push(DynamicObstacle { id, shape, carved });
        id
    }

    /// Removes a dynamic obstacle and restores all polygons it carved.
    pub fn remove_obstacle(&mut self, id: ObstacleId) -> bool {
        if let Some(pos) = self.obstacles.iter().position(|o| o.id == id) {
            let ob = self.obstacles.remove(pos);
            for pr in ob.carved {
                if let Some(cnt) = self.blocked_polys.get_mut(pr.tile as usize).and_then(|v| v.get_mut(pr.poly as usize)) {
                    *cnt = cnt.saturating_sub(1);
                }
            }
            true
        } else {
            false
        }
    }

    pub fn update_obstacle(&mut self, id: ObstacleId, shape: ObstacleShape) -> bool {
        if !self.obstacles.iter().any(|o| o.id == id) { return false; }
        let pos = self.obstacles.iter().position(|o| o.id == id).unwrap();
        let old = self.obstacles[pos].carved.clone();
        for pr in old {
            if let Some(cnt) = self.blocked_polys.get_mut(pr.tile as usize).and_then(|v| v.get_mut(pr.poly as usize)) {
                *cnt = cnt.saturating_sub(1);
            }
        }
        let carved = self.carve_shape(shape, 1);
        self.obstacles[pos].shape = shape;
        self.obstacles[pos].carved = carved;
        true
    }

    pub fn export_obstacle_segments(&self, out: &mut Vec<OrcaObstacle>) {
        out.clear();
        for ob in &self.obstacles { ob.shape.push_orca_segments(out); }
    }

    fn carve_shape(&mut self, shape: ObstacleShape, delta: u16) -> Vec<PolyRef> {
        let aabb = shape.aabb();
        let mut carved = Vec::new();
        if self.blocked_polys.len() != self.tiles.len() { self.sync_blocked_layout(); }
        for (ti, tile) in self.tiles.iter().enumerate() {
            if !tile.bounds.overlaps(&aabb) { continue; }
            for (pi, poly) in tile.polys.iter().enumerate() {
                if shape.contains_xz_height(poly.center)
                    || poly.verts.iter().any(|&v| shape.contains_xz_height(v))
                {
                    self.blocked_polys[ti][pi] = self.blocked_polys[ti][pi].saturating_add(delta);
                    carved.push(PolyRef { tile: ti as u32, poly: pi as u32 });
                }
            }
        }
        carved
    }

    fn recarve_all_obstacles(&mut self) {
        self.sync_blocked_layout();
        let shapes: Vec<(usize, ObstacleShape)> =
            self.obstacles.iter().enumerate().map(|(i, o)| (i, o.shape)).collect();
        for (idx, shape) in shapes {
            let carved = self.carve_shape(shape, 1);
            self.obstacles[idx].carved = carved;
        }
    }

    /// Adds an off-mesh link (jump, ladder, or door) and snaps endpoints to nearest polygons.
    pub fn add_link(&mut self, mut link: NavLink) -> u32 {
        let id = self.links.len() as u32;
        link.id = id;
        link.start_poly = self.nearest_point(link.start, 4.0).map(|(r, _)| r);
        link.end_poly = self.nearest_point(link.end, 4.0).map(|(r, _)| r);
        self.links.push(link);
        id
    }

    pub fn set_link_enabled(&mut self, id: u32, enabled: bool) {
        if let Some(l) = self.links.get_mut(id as usize) { l.enabled = enabled; }
    }

    pub fn rebind_links(&mut self) {
        for i in 0..self.links.len() {
            let (s, e) = (self.links[i].start, self.links[i].end);
            self.links[i].start_poly = self.nearest_point(s, 4.0).map(|(r, _)| r);
            self.links[i].end_poly = self.nearest_point(e, 4.0).map(|(r, _)| r);
        }
    }

    fn rebind_links_in(&mut self, bounds: Aabb) {
        for i in 0..self.links.len() {
            let (s, e) = (self.links[i].start, self.links[i].end);
            if bounds.contains(s) || bounds.contains(e) {
                self.links[i].start_poly = self.nearest_point(s, 4.0).map(|(r, _)| r);
                self.links[i].end_poly = self.nearest_point(e, 4.0).map(|(r, _)| r);
            }
        }
    }

    /// Finds the nearest walkable point on the mesh within `search_radius` (respects floor height).
    pub fn nearest_point(&self, pos: Vec3, search_radius: f32) -> Option<(PolyRef, Vec3)> {
        if !pos.is_finite() || self.tiles.is_empty() { return None; }
        let r = search_radius.max(0.0);
        let mut best: Option<(PolyRef, Vec3)> = None;
        let mut best_d2 = r * r + 1e-4;
        for (ti, tile) in self.tiles.iter().enumerate() {
            let clamped = pos.max(tile.bounds.min).min(tile.bounds.max);
            if (clamped - pos).length_squared() > best_d2 { continue; }
            for (pi, poly) in tile.polys.iter().enumerate() {
                if self.is_poly_blocked(PolyRef { tile: ti as u32, poly: pi as u32 }) { continue; }
                let pt = poly.closest_point(pos);
                let d2 = (pt - pos).length_squared();
                if d2 < best_d2 {
                    best_d2 = d2;
                    best = Some((PolyRef { tile: ti as u32, poly: pi as u32 }, pt));
                }
            }
        }
        best
    }

    /// Marches a segment from `start` to `end` across connected polygons until a wall or `end`.
    pub fn raycast(&self, start: Vec3, end: Vec3) -> Option<RaycastHit> {
        let (mut curr, s_pt) = self.nearest_point(start, 2.0)?;
        let (a, b) = (s_pt.xz(), end.xz());
        let dir = b - a;
        if dir.length_squared() < 1e-10 {
            return Some(RaycastHit { t: 1.0, position: s_pt, normal: Vec3::Y, hit_poly: curr });
        }
        let mut prev: Option<PolyRef> = None;
        for _ in 0..256 {
            let poly = self.get_poly(curr)?;
            let n = poly.verts.len();
            let mut exit: Option<(f32, usize, Vec3)> = None;
            for i in 0..n {
                let (v0, v1) = (poly.verts[i].xz(), poly.verts[(i + 1) % n].xz());
                if let Some((t, _)) = ray_seg_exit(a, dir, v0, v1) {
                    if exit.map_or(true, |(bt, _, _)| t < bt) {
                        let e = v1 - v0;
                        exit = Some((t, i, Vec3::new(-e.y, 0.0, e.x).normalize_or(Vec3::Y)));
                    }
                }
            }
            match exit {
                None => return Some(RaycastHit {
                    t: 1.0, position: Vec3::new(end.x, poly.sample_height(end.xz()), end.z),
                    normal: Vec3::Y, hit_poly: curr,
                }),
                Some((t, ei, normal)) if t < 1.0 => {
                    if let Some(nb) = poly.neighbors[ei] {
                        if Some(nb.target) != prev && !self.is_poly_blocked(nb.target) {
                            prev = Some(curr);
                            curr = nb.target;
                            continue;
                        }
                    }
                    let hz = a + dir * t;
                    return Some(RaycastHit {
                        t: t.clamp(0.0, 1.0),
                        position: Vec3::new(hz.x, poly.sample_height(hz), hz.y),
                        normal, hit_poly: curr,
                    });
                }
                Some(_) => return Some(RaycastHit {
                    t: 1.0, position: Vec3::new(end.x, poly.sample_height(end.xz()), end.z),
                    normal: Vec3::Y, hit_poly: curr,
                }),
            }
        }
        None
    }

    pub fn random_point(&self, rng: &mut Rng) -> Option<(PolyRef, Vec3)> {
        let mut total = 0.0f32;
        for (ti, t) in self.tiles.iter().enumerate() {
            for (pi, p) in t.polys.iter().enumerate() {
                if !self.is_poly_blocked(PolyRef { tile: ti as u32, poly: pi as u32 }) { total += p.area_xz(); }
            }
        }
        if total <= 1e-6 { return None; }
        let mut pick = rng.f32() * total;
        for (ti, tile) in self.tiles.iter().enumerate() {
            for (pi, poly) in tile.polys.iter().enumerate() {
                let pr = PolyRef { tile: ti as u32, poly: pi as u32 };
                if self.is_poly_blocked(pr) { continue; }
                let a = poly.area_xz();
                if pick <= a && poly.verts.len() >= 3 {
                    let (mut u, mut v) = (rng.f32(), rng.f32());
                    if u + v > 1.0 { u = 1.0 - u; v = 1.0 - v; }
                    let tri = (rng.below((poly.verts.len() - 2) as u32) + 1) as usize;
                    let pt = poly.verts[0] * (1.0 - u - v) + poly.verts[tri] * u + poly.verts[tri + 1] * v;
                    return Some((pr, pt));
                }
                pick -= a;
            }
        }
        None
    }
}

fn link_tiles(tiles: &mut [NavTile], t0: usize, t1: usize, eps: f32, climb: f32) {
    let (p0_len, p1_len) = (tiles[t0].polys.len(), tiles[t1].polys.len());
    for a in 0..p0_len {
        let start_b = if t0 == t1 { a + 1 } else { 0 };
        for b in start_b..p1_len {
            let (na, nb) = (tiles[t0].polys[a].verts.len(), tiles[t1].polys[b].verts.len());
            for ea in 0..na {
                if tiles[t0].polys[a].neighbors[ea].is_some() { continue; }
                let (a0, a1) = (tiles[t0].polys[a].verts[ea], tiles[t0].polys[a].verts[(ea + 1) % na]);
                for eb in 0..nb {
                    if tiles[t1].polys[b].neighbors[eb].is_some() { continue; }
                    let (b0, b1) = (tiles[t1].polys[b].verts[eb], tiles[t1].polys[b].verts[(eb + 1) % nb]);
                    if edges_match(a0, a1, b0, b1, eps, climb) {
                        tiles[t0].polys[a].neighbors[ea] = Some(PolyNeighbor {
                            target: PolyRef { tile: t1 as u32, poly: b as u32 }, target_edge: eb as u8,
                        });
                        tiles[t1].polys[b].neighbors[eb] = Some(PolyNeighbor {
                            target: PolyRef { tile: t0 as u32, poly: a as u32 }, target_edge: ea as u8,
                        });
                        break;
                    }
                }
            }
        }
    }
}

fn edges_match(a0: Vec3, a1: Vec3, b0: Vec3, b1: Vec3, eps: f32, climb: f32) -> bool {
    let close = |p: Vec3, q: Vec3| (p.xz() - q.xz()).length() <= eps && (p.y - q.y).abs() <= climb;
    if (close(a0, b1) && close(a1, b0)) || (close(a0, b0) && close(a1, b1)) { return true; }
    // Also detect overlapping collinear portal segments across tile seams (simplified contours).
    let (da, db) = (a1.xz() - a0.xz(), b1.xz() - b0.xz());
    let la2 = da.length_squared();
    if la2 < 1e-6 || db.length_squared() < 1e-6 { return false; }
    if (a0.y - b0.y).abs() > climb && (a1.y - b1.y).abs() > climb { return false; }
    let d1 = da.cross(b0.xz() - a0.xz()).abs() / la2.sqrt();
    let d2 = da.cross(b1.xz() - a0.xz()).abs() / la2.sqrt();
    if d1 > eps || d2 > eps { return false; }
    let t0 = (b0.xz() - a0.xz()).dot(da) / la2;
    let t1 = (b1.xz() - a0.xz()).dot(da) / la2;
    let overlap = t0.max(t1).min(1.0) - t0.min(t1).max(0.0);
    overlap * la2.sqrt() > 0.15
}

fn ray_seg_exit(p: Vec2, d: Vec2, v0: Vec2, v1: Vec2) -> Option<(f32, f32)> {
    let e = v1 - v0;
    let denom = d.cross(e);
    if denom.abs() < 1e-8 { return None; }
    let w = v0 - p;
    let t = w.cross(e) / denom;
    let u = w.cross(d) / denom;
    if (1e-5..=1.0).contains(&t) && (-1e-4..=1.0001).contains(&u) { Some((t, u)) } else { None }
}
