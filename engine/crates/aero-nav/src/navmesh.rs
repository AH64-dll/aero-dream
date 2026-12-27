//! Navigation mesh tiles, local portal relinking, raycast, and sampling.
pub use crate::poly::{NavPoly, PolyRef, Portal};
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

/// One spatial tile of walkable rectangles sorted by grid coordinates `(tx, tz)`.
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

/// Tiled navigation mesh with area costs, off-mesh links, and local relinking.
#[derive(Clone, Debug)]
pub struct NavMesh {
    pub tiles: Vec<NavTile>,
    pub links: Vec<NavLink>,
    pub area_costs: [f32; MAX_AREAS],
    pub tile_world_size: f32,
    pub max_link_gap: f32,
    /// Number of tile-pair checks performed on the most recent relink (verifies local relinking).
    pub last_relink_pairs: usize,
}

impl NavMesh {
    pub fn new(tile_world_size: f32, max_climb: f32) -> Self {
        Self {
            tiles: Vec::new(), links: Vec::new(), area_costs: [1.0; MAX_AREAS],
            tile_world_size: tile_world_size.max(0.1), max_link_gap: max_climb.max(0.25),
            last_relink_pairs: 0,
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

    /// Replaces or inserts a tile and relinks **only** that tile and its immediate 8 neighbors.
    pub fn set_tile(&mut self, tile: NavTile) {
        let key = (tile.tx, tile.tz);
        let bounds = tile.bounds.grow(4.0);
        if let Some(pos) = self.tiles.iter().position(|t| (t.tx, t.tz) == key) {
            self.tiles[pos] = tile;
        } else {
            // Preserve existing portal refs pointing outside the relinked neighborhood.
            let insert_at = self.tiles.partition_point(|t| (t.tx, t.tz) < key);
            self.tiles.insert(insert_at, tile);
            for t in &mut self.tiles {
                for portal in t.polys.iter_mut().flat_map(|p| &mut p.portals) {
                    if portal.target.tile as usize >= insert_at {
                        portal.target.tile += 1;
                    }
                }
            }
        }
        self.relink_local(key.0, key.1);
        self.rebind_links_in(bounds);
    }

    /// Removes tile `(tx, tz)` and relinks its adjacent neighbors.
    pub fn remove_tile(&mut self, tx: i32, tz: i32) {
        if let Some(pos) = self.tiles.iter().position(|t| (t.tx, t.tz) == (tx, tz)) {
            let bounds = self.tiles[pos].bounds.grow(4.0);
            self.tiles.remove(pos);
            for t in &mut self.tiles {
                for p in &mut t.polys {
                    p.portals.retain(|portal| portal.target.tile as usize != pos);
                    for portal in &mut p.portals {
                        if portal.target.tile as usize > pos {
                            portal.target.tile -= 1;
                        }
                    }
                }
            }
            self.relink_local(tx, tz);
            self.rebind_links_in(bounds);
            }
    }

    /// Relinks portals across all loaded tiles (used after initial full build).
    pub fn relink_portals(&mut self) {
        for p in self.tiles.iter_mut().flat_map(|t| &mut t.polys) {
            p.portals.clear();
        }
        let all: Vec<usize> = (0..self.tiles.len()).collect();
        self.link(&all);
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
                // Portals to tiles further away stay as they are.
                p.portals.retain(|portal| !local.contains(&(portal.target.tile as usize)));
            }
        }
        self.link(&local);
    }

    fn link(&mut self, among: &[usize]) {
        let mut pairs = 0usize;
        for (idx, &t0) in among.iter().enumerate() {
            for &t1 in &among[idx..] {
                let (one, other) = (&self.tiles[t0], &self.tiles[t1]);
                // Corners don't touch along a side.
                if (one.tx - other.tx).abs() + (one.tz - other.tz).abs() > 1 { continue; }
                pairs += 1;
                link_tiles(&mut self.tiles, t0, t1, self.max_link_gap);
            }
        }
        self.last_relink_pairs = pairs;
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
        // Tiles lie in order, so only those around are looked at.
        let number = |v: f32| (v / self.tile_world_size).floor() as i32;
        let (last_x, first_z, last_z) = (number(pos.x + r), number(pos.z - r), number(pos.z + r));
        let away = |bounds: &Aabb| (pos.max(bounds.min).min(bounds.max) - pos).length_squared();
        let first = self.tiles.partition_point(|t| t.tx < number(pos.x - r));
        for (ti, tile) in self.tiles.iter().enumerate().skip(first) {
            if tile.tx > last_x { break; }
            if tile.tz < first_z || tile.tz > last_z || away(&tile.bounds) > best_d2 { continue; }
            for (pi, poly) in tile.polys.iter().enumerate() {
                if away(&poly.bounds) > best_d2 { continue; }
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

    /// Marches a segment from `start` to `end` across connected rectangles until a wall or `end`.
    pub fn raycast(&self, start: Vec3, end: Vec3) -> Option<RaycastHit> {
        let (mut curr, s_pt) = self.nearest_point(start, 2.0)?;
        let a = s_pt.xz();
        let dir = end.xz() - a;
        let mut t = 0.0f32;
        for _ in 0..1024 {
            let poly = self.get_poly(curr)?;
            // The first side ahead is where one leaves the rectangle.
            let (mut out, mut normal) = (1.0f32, Vec3::Y);
            for (from, way, min, max, axis) in [
                (a.x, dir.x, poly.bounds.min.x, poly.bounds.max.x, Vec3::X),
                (a.y, dir.y, poly.bounds.min.z, poly.bounds.max.z, Vec3::Z),
            ] {
                if way.abs() < 1e-9 { continue; }
                let side = ((if way > 0.0 { max } else { min }) - from) / way;
                if side < out {
                    out = side;
                    normal = axis * -way.signum();
                }
            }
            t = t.max(out);
            let at = a + dir * t;
            if t < 1.0 {
                let slack = poly.cell * 0.01;
                let next = poly.portals.iter().find(|p| {
                    at.x >= p.a.x.min(p.b.x) - slack && at.x <= p.a.x.max(p.b.x) + slack
                        && at.y >= p.a.z.min(p.b.z) - slack && at.y <= p.a.z.max(p.b.z) + slack
                        && is_ahead(self.get_poly(p.target), poly, normal)
                });
                if let Some(next) = next {
                    curr = next.target;
                    continue;
                }
            }
            return Some(RaycastHit { t, position: Vec3::new(at.x, poly.sample_height(at), at.y), normal, hit_poly: curr });
        }
        None
    }

    /// Turns `vel` so that who stands at `pos` stays where one can walk for the next `ahead` seconds: along walls
    /// instead of into them, and back when pushed off.
    pub fn stay_on(&self, pos: Vec3, mut vel: Vec2, ahead: f32) -> Vec2 {
        const SLACK: f32 = 0.1;
        let Some((_, at)) = self.nearest_point(pos, 2.0) else { return vel };
        let off = at.xz() - pos.xz();
        let far = off.length();
        if far > SLACK {
            let back = off / far;
            let missing = ((far - SLACK) / ahead).min(1.0) - vel.dot(back);
            return if missing > 0.0 { vel + back * missing } else { vel };
        }
        // The second time for corners.
        for _ in 0..2 {
            let Some(hit) = self.raycast(at, at + Vec3::new(vel.x, 0.0, vel.y) * ahead) else { break };
            let into = vel.dot(hit.normal.xz());
            if hit.t >= 1.0 || into >= 0.0 { break; }
            vel -= hit.normal.xz() * (into * (1.0 - hit.t));
        }
        vel
    }

    pub fn random_point(&self, rng: &mut Rng) -> Option<(PolyRef, Vec3)> {
        let total: f32 = self.tiles.iter().flat_map(|t| &t.polys).map(NavPoly::area_xz).sum();
        let mut pick = rng.f32() * total;
        let mut last = None;
        for (ti, tile) in self.tiles.iter().enumerate() {
            for (pi, poly) in tile.polys.iter().enumerate() {
                last = Some((PolyRef { tile: ti as u32, poly: pi as u32 }, poly));
                pick -= poly.area_xz();
                if pick <= 0.0 { break; }
            }
            if pick <= 0.0 { break; }
        }
        let (at, poly) = last?;
        let (min, max) = (poly.bounds.min, poly.bounds.max);
        Some((at, poly.closest_point(Vec3::new(rng.range(min.x, max.x), 0.0, rng.range(min.z, max.z)))))
    }
}

/// Whether `next` lies on the side of `here` where one goes out.
fn is_ahead(next: Option<&NavPoly>, here: &NavPoly, normal: Vec3) -> bool {
    next.is_some_and(|next| {
        let (axis, back) = if normal.x != 0.0 { (0, normal.x) } else { (1, normal.z) };
        if back < 0.0 { next.from[axis] > here.from[axis] } else { next.from[axis] < here.from[axis] }
    })
}

fn link_tiles(tiles: &mut [NavTile], t0: usize, t1: usize, climb: f32) {
    let mut found: Vec<(usize, usize, Vec3, Vec3)> = Vec::new();
    for (a, pa) in tiles[t0].polys.iter().enumerate() {
        let start_b = if t0 == t1 { a + 1 } else { 0 };
        for (b, pb) in tiles[t1].polys.iter().enumerate().skip(start_b) {
            pa.passages(pb, climb, |from, to| found.push((a, b, from, to)));
        }
    }
    for (a, b, from, to) in found {
        tiles[t0].polys[a].portals.push(Portal { target: PolyRef { tile: t1 as u32, poly: b as u32 }, a: from, b: to });
        tiles[t1].polys[b].portals.push(Portal { target: PolyRef { tile: t0 as u32, poly: a as u32 }, a: from, b: to });
    }
}
