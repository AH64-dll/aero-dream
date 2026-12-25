//! Navigation mesh tiles, convex polygons, off-mesh links, nearest point, raycast, random point.
use aero_math::{Aabb, Rng, Vec2, Vec3};

pub const MAX_VERTS_PER_POLY: usize = 6;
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

/// Global identifier for one polygon inside a `NavMesh`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PolyRef {
    pub tile: u32,
    pub poly: u32,
}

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

/// Adjacency edge leaving one vertex edge of a convex polygon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PolyNeighbor {
    pub target: PolyRef,
    pub target_edge: u8,
}

/// Convex walkable polygon belonging to a `NavTile`.
#[derive(Clone, Debug)]
pub struct NavPoly {
    pub verts: Vec<Vec3>,
    /// Neighbor for edge `i` (connecting `verts[i]` to `verts[(i+1)%len]`), or `None` for a wall.
    pub neighbors: Vec<Option<PolyNeighbor>>,
    pub area: u8,
    pub center: Vec3,
    pub bounds: Aabb,
}

impl NavPoly {
    pub fn new(verts: Vec<Vec3>, area: u8) -> Self {
        let len = verts.len();
        let mut sum = Vec3::ZERO;
        let mut bounds = Aabb::EMPTY;
        for &v in &verts {
            sum += v;
            bounds.min = bounds.min.min(v);
            bounds.max = bounds.max.max(v);
        }
        let center = if len > 0 { sum / (len as f32) } else { Vec3::ZERO };
        Self { verts, neighbors: vec![None; len], area, center, bounds }
    }

    pub fn area_xz(&self) -> f32 {
        let n = self.verts.len();
        if n < 3 { return 0.0; }
        let mut sum = 0.0f32;
        let p0 = self.verts[0].xz();
        for i in 1..(n - 1) {
            sum += (self.verts[i].xz() - p0).cross(self.verts[i + 1].xz()).abs() * 0.5;
        }
        sum
    }

    pub fn contains_xz(&self, p: Vec2) -> bool {
        let n = self.verts.len();
        if n < 3 { return false; }
        let (mut pos, mut neg) = (false, false);
        for i in 0..n {
            let a = self.verts[i].xz();
            let b = self.verts[(i + 1) % n].xz();
            let c = (b - a).cross(p - a);
            if c > 1e-5 { pos = true; } else if c < -1e-5 { neg = true; }
            if pos && neg { return false; }
        }
        true
    }

    /// Projects `p` onto the polygon in XZ and returns the closest point with interpolated Y.
    pub fn closest_point(&self, p: Vec3) -> Vec3 {
        let n = self.verts.len();
        if n == 0 { return p; }
        if n == 1 { return self.verts[0]; }
        if self.contains_xz(p.xz()) {
            return Vec3::new(p.x, self.sample_height(p.xz()), p.z);
        }
        let mut best = self.verts[0];
        let mut best_d2 = f32::MAX;
        for i in 0..n {
            let a = self.verts[i];
            let b = self.verts[(i + 1) % n];
            let ab = b.xz() - a.xz();
            let len2 = ab.length_squared();
            let t = if len2 > 1e-10 { ((p.xz() - a.xz()).dot(ab) / len2).clamp(0.0, 1.0) } else { 0.0 };
            let cand = a.lerp(b, t);
            let d2 = (cand.xz() - p.xz()).length_squared();
            if d2 < best_d2 {
                best_d2 = d2;
                best = cand;
            }
        }
        best
    }

    pub fn sample_height(&self, xz: Vec2) -> f32 {
        let n = self.verts.len();
        if n == 0 { return 0.0; }
        if n < 3 { return self.center.y; }
        let a = self.verts[0];
        for i in 1..(n - 1) {
            let (b, c) = (self.verts[i], self.verts[i + 1]);
            let (ax, az) = (a.x, a.z);
            let (v0x, v0z) = (b.x - ax, b.z - az);
            let (v1x, v1z) = (c.x - ax, c.z - az);
            let (v2x, v2z) = (xz.x - ax, xz.y - az);
            let det = v0x * v1z - v1x * v0z;
            if det.abs() < 1e-8 { continue; }
            let u = (v2x * v1z - v1x * v2z) / det;
            let v = (v0x * v2z - v2x * v0z) / det;
            if u >= -1e-3 && v >= -1e-3 && u + v <= 1.001 {
                return a.y + (b.y - a.y) * u + (c.y - a.y) * v;
            }
        }
        self.center.y
    }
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

/// Tiled navigation mesh with area costs, off-mesh links, and deterministic queries.
#[derive(Clone, Debug)]
pub struct NavMesh {
    pub tiles: Vec<NavTile>,
    pub links: Vec<NavLink>,
    pub area_costs: [f32; MAX_AREAS],
    pub tile_world_size: f32,
    pub max_link_gap: f32,
}

impl NavMesh {
    pub fn new(tile_world_size: f32, max_climb: f32) -> Self {
        Self {
            tiles: Vec::new(),
            links: Vec::new(),
            area_costs: [1.0; MAX_AREAS],
            tile_world_size: tile_world_size.max(0.1),
            max_link_gap: max_climb.max(0.25),
        }
    }

    pub fn set_area_cost(&mut self, area: u8, cost: f32) {
        if (area as usize) < MAX_AREAS {
            self.area_costs[area as usize] = cost.max(0.01);
        }
    }

    pub fn poly_count(&self) -> usize {
        self.tiles.iter().map(|t| t.polys.len()).sum()
    }

    pub fn get_poly(&self, r: PolyRef) -> Option<&NavPoly> {
        self.tiles.get(r.tile as usize)?.polys.get(r.poly as usize)
    }

    /// Replaces or inserts a tile while keeping tiles sorted deterministically by `(tx, tz)`.
    pub fn set_tile(&mut self, tile: NavTile) {
        let key = (tile.tx, tile.tz);
        if let Some(pos) = self.tiles.iter().position(|t| (t.tx, t.tz) == key) {
            self.tiles[pos] = tile;
        } else {
            self.tiles.push(tile);
            self.tiles.sort_by_key(|t| (t.tx, t.tz));
        }
        self.relink_portals();
        self.rebind_links();
    }

    /// Links matching opposite edges across adjacent tiles and within each tile.
    pub fn relink_portals(&mut self) {
        for ti in 0..self.tiles.len() {
            for pi in 0..self.tiles[ti].polys.len() {
                for slot in &mut self.tiles[ti].polys[pi].neighbors {
                    *slot = None;
                }
            }
        }
        let eps = 0.08f32;
        let climb = self.max_link_gap;
        for t0 in 0..self.tiles.len() {
            let (tx0, tz0) = (self.tiles[t0].tx, self.tiles[t0].tz);
            for t1 in t0..self.tiles.len() {
                let (tx1, tz1) = (self.tiles[t1].tx, self.tiles[t1].tz);
                if (tx0 - tx1).abs() > 1 || (tz0 - tz1).abs() > 1 { continue; }
                let p0_len = self.tiles[t0].polys.len();
                let p1_len = self.tiles[t1].polys.len();
                for a in 0..p0_len {
                    let start_b = if t0 == t1 { a + 1 } else { 0 };
                    for b in start_b..p1_len {
                        link_poly_pair(&mut self.tiles, t0, a, t1, b, eps, climb);
                    }
                }
            }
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
        if let Some(l) = self.links.get_mut(id as usize) {
            l.enabled = enabled;
        }
    }

    pub fn rebind_links(&mut self) {
        for i in 0..self.links.len() {
            let (s, e) = (self.links[i].start, self.links[i].end);
            self.links[i].start_poly = self.nearest_point(s, 4.0).map(|(r, _)| r);
            self.links[i].end_poly = self.nearest_point(e, 4.0).map(|(r, _)| r);
        }
    }

    /// Finds the nearest point on the mesh within `search_radius` (returns `None` if empty).
    pub fn nearest_point(&self, pos: Vec3, search_radius: f32) -> Option<(PolyRef, Vec3)> {
        if !pos.is_finite() || self.tiles.is_empty() { return None; }
        let r = search_radius.max(0.0);
        let mut best: Option<(PolyRef, Vec3)> = None;
        let mut best_d2 = r * r + 1e-4;
        for (ti, tile) in self.tiles.iter().enumerate() {
            let clamped = pos.max(tile.bounds.min).min(tile.bounds.max);
            if (clamped - pos).length_squared() > best_d2 { continue; }
            for (pi, poly) in tile.polys.iter().enumerate() {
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
                let v0 = poly.verts[i].xz();
                let v1 = poly.verts[(i + 1) % n].xz();
                if let Some((t, _u)) = ray_seg_exit(a, dir, v0, v1) {
                    if exit.map_or(true, |(bt, _, _)| t < bt) {
                        let edge = v1 - v0;
                        let normal = Vec3::new(-edge.y, 0.0, edge.x).normalize_or(Vec3::Y);
                        exit = Some((t, i, normal));
                    }
                }
            }
            match exit {
                None => return Some(RaycastHit {
                    t: 1.0,
                    position: Vec3::new(end.x, poly.sample_height(end.xz()), end.z),
                    normal: Vec3::Y,
                    hit_poly: curr,
                }),
                Some((t, ei, normal)) => {
                    if t >= 1.0 {
                        return Some(RaycastHit {
                            t: 1.0,
                            position: Vec3::new(end.x, poly.sample_height(end.xz()), end.z),
                            normal: Vec3::Y,
                            hit_poly: curr,
                        });
                    }
                    let next = poly.neighbors[ei].map(|nb| nb.target);
                    if let Some(np) = next {
                        if Some(np) != prev {
                            prev = Some(curr);
                            curr = np;
                            continue;
                        }
                    }
                    let hit_xz = a + dir * t;
                    return Some(RaycastHit {
                        t: t.clamp(0.0, 1.0),
                        position: Vec3::new(hit_xz.x, poly.sample_height(hit_xz), hit_xz.y),
                        normal,
                        hit_poly: curr,
                    });
                }
            }
        }
        None
    }

    /// Returns a deterministic area-weighted random point on the mesh.
    pub fn random_point(&self, rng: &mut Rng) -> Option<(PolyRef, Vec3)> {
        let mut total = 0.0f32;
        for t in &self.tiles {
            for p in &t.polys { total += p.area_xz(); }
        }
        if total <= 1e-6 { return None; }
        let mut pick = rng.f32() * total;
        for (ti, tile) in self.tiles.iter().enumerate() {
            for (pi, poly) in tile.polys.iter().enumerate() {
                let a = poly.area_xz();
                if pick <= a && poly.verts.len() >= 3 {
                    let (mut u, mut v) = (rng.f32(), rng.f32());
                    if u + v > 1.0 { u = 1.0 - u; v = 1.0 - v; }
                    let tri = (rng.below((poly.verts.len() - 2) as u32) + 1) as usize;
                    let pt = poly.verts[0] * (1.0 - u - v) + poly.verts[tri] * u + poly.verts[tri + 1] * v;
                    return Some((PolyRef { tile: ti as u32, poly: pi as u32 }, pt));
                }
                pick -= a;
            }
        }
        None
    }
}

fn link_poly_pair(
    tiles: &mut [NavTile],
    t0: usize,
    a: usize,
    t1: usize,
    b: usize,
    eps: f32,
    climb: f32,
) {
    let (na, nb) = (tiles[t0].polys[a].verts.len(), tiles[t1].polys[b].verts.len());
    for ea in 0..na {
        if tiles[t0].polys[a].neighbors[ea].is_some() { continue; }
        let a0 = tiles[t0].polys[a].verts[ea];
        let a1 = tiles[t0].polys[a].verts[(ea + 1) % na];
        for eb in 0..nb {
            if tiles[t1].polys[b].neighbors[eb].is_some() { continue; }
            let b0 = tiles[t1].polys[b].verts[eb];
            let b1 = tiles[t1].polys[b].verts[(eb + 1) % nb];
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

fn edges_match(a0: Vec3, a1: Vec3, b0: Vec3, b1: Vec3, eps: f32, climb: f32) -> bool {
    let close = |p: Vec3, q: Vec3| (p.xz() - q.xz()).length() <= eps && (p.y - q.y).abs() <= climb;
    (close(a0, b1) && close(a1, b0)) || (close(a0, b0) && close(a1, b1))
}

/// Checks if ray `p + t*d` exits outward across segment `v0 -> v1` (`0 <= t <= 1`).
fn ray_seg_exit(p: Vec2, d: Vec2, v0: Vec2, v1: Vec2) -> Option<(f32, f32)> {
    let e = v1 - v0;
    let denom = d.cross(e);
    if denom.abs() < 1e-8 { return None; }
    let w = v0 - p;
    let t = w.cross(e) / denom;
    let u = w.cross(d) / denom;
    if t >= 1e-5 && t <= 1.0 && u >= -1e-4 && u <= 1.0001 {
        // Outward normal check for CCW polygon winding: only exits when crossing outward.
        let out_n = Vec2::new(e.y, -e.x);
        if d.dot(out_n) > 0.0 || d.dot(-out_n) > 0.0 {
            return Some((t, u));
        }
    }
    None
}
