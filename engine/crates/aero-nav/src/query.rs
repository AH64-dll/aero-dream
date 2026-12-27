//! A* pathfinding over rectangles, funnel string pulling, partial paths, and time-sliced queries.
use crate::navmesh::{NavMesh, PolyRef, Portal, MAX_AREAS};
use aero_math::{Vec2, Vec3};
use std::cmp::Ordering;
use std::collections::BinaryHeap;

/// Area masks and cost overrides applied during pathfinding.
#[derive(Clone, Debug)]
pub struct QueryFilter {
    pub area_mask: u32,
    pub cost_scale: [f32; MAX_AREAS],
    pub allow_links: bool,
    /// What is narrower than this is no way, in metres. The mesh leaves room for a person already.
    pub wide: f32,
}

impl Default for QueryFilter {
    fn default() -> Self {
        Self { area_mask: u32::MAX, cost_scale: [1.0; MAX_AREAS], allow_links: true, wide: 0.0 }
    }
}

impl QueryFilter {
    pub fn allows(&self, area: u8) -> bool {
        (area as usize) < MAX_AREAS && (self.area_mask & (1u32 << area)) != 0
    }
    pub fn cost(&self, mesh: &NavMesh, area: u8) -> f32 {
        let i = (area as usize).min(MAX_AREAS - 1);
        mesh.area_costs[i] * self.cost_scale[i].max(0.01)
    }
}

/// Result returned by a completed path query.
#[derive(Clone, Debug)]
pub struct PathResult {
    pub polys: Vec<PolyRef>,
    pub waypoints: Vec<Vec3>,
    pub used_links: Vec<u32>,
    pub partial: bool,
}

/// Status of an incremental time-sliced query.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryStatus {
    InProgress,
    Complete,
    Partial,
    Failed,
}

#[derive(Clone, Copy, Debug)]
struct HeapItem {
    f: f32,
    node: usize,
}

impl PartialEq for HeapItem {
    fn eq(&self, other: &Self) -> bool { self.f == other.f && self.node == other.node }
}
impl Eq for HeapItem {}
impl PartialOrd for HeapItem {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> { Some(self.cmp(other)) }
}
impl Ord for HeapItem {
    fn cmp(&self, other: &Self) -> Ordering {
        // Reversed for min-heap; break ties deterministically by node index.
        other.f.partial_cmp(&self.f).unwrap_or(Ordering::Equal).then_with(|| other.node.cmp(&self.node))
    }
}

/// Pre-allocated A* query workspace supporting single-shot and time-sliced execution.
pub struct SlicedQuery {
    tile_offsets: Vec<usize>,
    refs: Vec<PolyRef>,
    g: Vec<f32>,
    /// Where the way so far comes into each rectangle.
    entry: Vec<Vec3>,
    parent: Vec<u32>,
    parent_link: Vec<u32>,
    closed: Vec<bool>,
    open: BinaryHeap<HeapItem>,
    start_node: usize,
    goal_node: usize,
    best_node: usize,
    best_h: f32,
    start_pos: Vec3,
    goal_pos: Vec3,
    filter: QueryFilter,
    pub status: QueryStatus,
}

impl SlicedQuery {
    pub fn new() -> Self {
        Self {
            tile_offsets: Vec::new(), refs: Vec::new(), g: Vec::new(), entry: Vec::new(),
            parent: Vec::new(), parent_link: Vec::new(), closed: Vec::new(),
            open: BinaryHeap::new(), start_node: 0, goal_node: 0, best_node: 0,
            best_h: f32::MAX, start_pos: Vec3::ZERO, goal_pos: Vec3::ZERO,
            filter: QueryFilter::default(), status: QueryStatus::Failed,
        }
    }

    /// Initializes a path query from `start` to `goal` using `mesh`.
    pub fn begin(&mut self, mesh: &NavMesh, start: Vec3, goal: Vec3, filter: QueryFilter) -> QueryStatus {
        self.filter = filter;
        self.tile_offsets.clear();
        self.refs.clear();
        let mut total = 0usize;
        for (ti, tile) in mesh.tiles.iter().enumerate() {
            self.tile_offsets.push(total);
            for pi in 0..tile.polys.len() {
                self.refs.push(PolyRef { tile: ti as u32, poly: pi as u32 });
            }
            total += tile.polys.len();
        }
        let (Some((sp, s_pt)), Some((gp, g_pt))) =
            (mesh.nearest_point(start, 6.0), mesh.nearest_point(goal, 6.0))
        else {
            self.status = QueryStatus::Failed;
            return self.status;
        };
        self.start_node = self.node_of(sp);
        self.goal_node = self.node_of(gp);
        self.start_pos = s_pt;
        self.goal_pos = g_pt;
        self.g.clear();
        self.g.resize(total, f32::MAX);
        self.entry.clear();
        self.entry.resize(total, s_pt);
        self.parent.clear();
        self.parent.resize(total, u32::MAX);
        self.parent_link.clear();
        self.parent_link.resize(total, u32::MAX);
        self.closed.clear();
        self.closed.resize(total, false);
        self.open.clear();

        self.g[self.start_node] = 0.0;
        let h0 = (s_pt - g_pt).length();
        let near = mesh.get_poly(sp).map_or(h0, |p| (p.closest_point(g_pt) - g_pt).length());
        self.best_node = self.start_node;
        self.best_h = near;
        self.open.push(HeapItem { f: h0, node: self.start_node });
        self.status = QueryStatus::InProgress;
        self.status
    }

    /// Advances the search by at most `max_iterations` expanded polygons.
    pub fn step(&mut self, mesh: &NavMesh, max_iterations: usize) -> QueryStatus {
        if self.status != QueryStatus::InProgress { return self.status; }
        for _ in 0..max_iterations.max(1) {
            let Some(item) = self.open.pop() else {
                self.status = if self.best_node == self.goal_node {
                    QueryStatus::Complete
                } else {
                    QueryStatus::Partial
                };
                return self.status;
            };
            let u = item.node;
            if self.closed[u] { continue; }
            self.closed[u] = true;
            if u == self.goal_node {
                self.best_node = u;
                self.status = QueryStatus::Complete;
                return self.status;
            }
            let u_ref = self.refs[u];
            let Some(u_poly) = mesh.get_poly(u_ref) else { continue };
            let h = (u_poly.closest_point(self.goal_pos) - self.goal_pos).length();
            if h < self.best_h {
                self.best_h = h;
                self.best_node = u;
            }
            let here = self.entry[u];
            for portal in &u_poly.portals {
                let v = self.node_of(portal.target);
                if self.closed[v] { continue; }
                let Some(v_poly) = mesh.get_poly(portal.target) else { continue };
                if (portal.b - portal.a).length() < self.filter.wide { continue; }
                if !self.filter.allows(v_poly.area) { continue; }
                let at = through(portal, here, self.goal_pos);
                let ng = self.g[u] + (at - here).length() * self.filter.cost(mesh, u_poly.area);
                if ng < self.g[v] {
                    self.g[v] = ng;
                    self.entry[v] = at;
                    self.parent[v] = u as u32;
                    self.parent_link[v] = u32::MAX;
                    self.open.push(HeapItem { f: ng + (at - self.goal_pos).length(), node: v });
                }
            }
            // Off-mesh links (jumps, ladders, doors).
            if self.filter.allow_links {
                for link in &mesh.links {
                    if !link.enabled || !self.filter.allows(link.area) { continue; }
                    let target = if link.start_poly == Some(u_ref) {
                        link.end_poly
                    } else if link.bidirectional && link.end_poly == Some(u_ref) {
                        link.start_poly
                    } else {
                        None
                    };
                    let Some(tr) = target else { continue };
                    let v = self.node_of(tr);
                    if self.closed[v] { continue; }
                    let (into, out) = if link.start_poly == Some(u_ref) { (link.start, link.end) } else { (link.end, link.start) };
                    let ng = self.g[u] + (into - here).length() * self.filter.cost(mesh, u_poly.area) + link.cost.max(0.01) * self.filter.cost(mesh, link.area);
                    if ng < self.g[v] {
                        self.g[v] = ng;
                        self.parent[v] = u as u32;
                        self.entry[v] = out;
                        self.parent_link[v] = link.id;
                        self.open.push(HeapItem {
                            f: ng + (out - self.goal_pos).length(),
                            node: v,
                        });
                    }
                }
            }
        }
        self.status
    }

    /// Reconstructs and string-pulls the corridor after `Complete` or `Partial`.
    pub fn finish(&self, mesh: &NavMesh) -> Option<PathResult> {
        if self.status != QueryStatus::Complete && self.status != QueryStatus::Partial {
            return None;
        }
        let mut chain = vec![self.refs[self.best_node]];
        // The links on the way, and how many rectangles come after each of them.
        let mut links: Vec<(u32, usize)> = Vec::new();
        let mut cur = self.best_node;
        while cur != self.start_node {
            let p = self.parent[cur];
            if p == u32::MAX { break; }
            if self.parent_link[cur] != u32::MAX { links.push((self.parent_link[cur], chain.len())); }
            cur = p as usize;
            chain.push(self.refs[cur]);
        }
        chain.reverse();
        links.reverse();
        let end_pt = if self.status == QueryStatus::Complete {
            self.goal_pos
        } else {
            mesh.get_poly(self.refs[self.best_node])
                .map_or(self.start_pos, |p| p.closest_point(self.goal_pos))
        };
        let (mut from, mut at, mut waypoints) = (0, self.start_pos, Vec::new());
        for &(id, after) in &links {
            let (Some(link), next) = (mesh.links.iter().find(|l| l.id == id), chain.len() - after) else { continue };
            let (into, out) = if link.end_poly == Some(chain[next]) { (link.start, link.end) } else { (link.end, link.start) };
            waypoints.extend(string_pull(mesh, &chain[from..next], at, into));
            (from, at) = (next, out);
        }
        waypoints.extend(string_pull(mesh, &chain[from..], at, end_pt));
        Some(PathResult {
            polys: chain,
            waypoints,
            used_links: links.iter().map(|l| l.0).collect(),
            partial: self.status == QueryStatus::Partial,
        })
    }

    fn node_of(&self, r: PolyRef) -> usize {
        self.tile_offsets[r.tile as usize] + r.poly as usize
    }
}

impl Default for SlicedQuery {
    fn default() -> Self {
        Self::new()
    }
}

/// Runs a complete A* + funnel string-pulling query immediately.
pub fn find_path(mesh: &NavMesh, start: Vec3, goal: Vec3, filter: &QueryFilter) -> Option<PathResult> {
    let mut q = SlicedQuery::new();
    q.begin(mesh, start, goal, filter.clone());
    q.step(mesh, 100_000);
    q.finish(mesh)
}

/// Simple stupid funnel algorithm smoothing a corridor of polygon portals into shortest waypoints.
pub fn string_pull(mesh: &NavMesh, corridor: &[PolyRef], start: Vec3, goal: Vec3) -> Vec<Vec3> {
    if corridor.is_empty() { return Vec::new(); }
    if corridor.len() == 1 { return vec![start, goal]; }

    // Collect portal `(left, right)` pairs between adjacent corridor polygons.
    let mut portals: Vec<(Vec3, Vec3)> = Vec::with_capacity(corridor.len() + 1);
    portals.push((start, start));
    for w in corridor.windows(2) {
        let (Some(pa), Some(pb)) = (mesh.get_poly(w[0]), mesh.get_poly(w[1])) else { continue };
        let last = portals[portals.len() - 1];
        let from = (last.0 + last.1) * 0.5;
        let near = |p: &&Portal| ((p.a + p.b) * 0.5 - from).length() + ((p.a + p.b) * 0.5 - goal).length();
        let found = pa.portals.iter().filter(|p| p.target == w[1]).min_by(|p, q| near(p).total_cmp(&near(q)));
        if let Some(&Portal { a, b, .. }) = found {
            // Left and right as seen from the inside of the rectangle that one leaves.
            let c = pa.center.xz();
            portals.push(if (b.xz() - c).cross(a.xz() - c) >= 0.0 { (a, b) } else { (b, a) });
        } else {
            portals.push((pa.center, pa.center));
            portals.push((pb.center, pb.center));
        }
    }
    portals.push((goal, goal));

    let mut out = vec![start];
    let (mut apex, mut left, mut right) = (start, start, start);
    let (mut left_i, mut right_i) = (0usize, 0usize);
    let mut i = 1usize;
    while i < portals.len() {
        let (pl, pr) = portals[i];
        if tri_area2(apex.xz(), right.xz(), pr.xz()) <= 0.0 {
            if apex == right || tri_area2(apex.xz(), left.xz(), pr.xz()) > 0.0 {
                right = pr;
                right_i = i;
            } else {
                let next_i = left_i + 1;
                out.push(left);
                apex = left;
                left = apex;
                right = apex;
                left_i = next_i - 1;
                right_i = left_i;
                i = next_i;
                continue;
            }
        }
        if tri_area2(apex.xz(), left.xz(), pl.xz()) >= 0.0 {
            if apex == left || tri_area2(apex.xz(), right.xz(), pl.xz()) < 0.0 {
                left = pl;
                left_i = i;
            } else {
                let next_i = right_i + 1;
                out.push(right);
                apex = right;
                left = apex;
                right = apex;
                left_i = next_i - 1;
                right_i = left_i;
                i = next_i;
                continue;
            }
        }
        i += 1;
    }
    if out.last().map_or(true, |&p| (p - goal).length() > 1e-4) {
        out.push(goal);
    }
    out
}

/// Where to go through a portal on the way from `here` to `goal`: straight ahead, or as near to that as it allows.
fn through(portal: &Portal, here: Vec3, goal: Vec3) -> Vec3 {
    let along = portal.b - portal.a;
    let way = (goal - here).xz();
    let across = along.xz().cross(way);
    let t = if across.abs() > 1e-6 { (here.xz() - portal.a.xz()).cross(way) / across } else { 0.5 };
    portal.a + along * t.clamp(0.0, 1.0)
}

#[inline]
fn tri_area2(a: Vec2, b: Vec2, c: Vec2) -> f32 {
    // Matches the portal orientation convention (`left` at positive cross from travel direction).
    (c - a).cross(b - a)
}
