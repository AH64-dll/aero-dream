//! Multi-layer heightfield voxelization, slope/clearance/ledge filtering, and compact BFS erosion.
use aero_math::{cos, Aabb, Vec3};
use std::collections::VecDeque;

pub const NO_SPAN: u32 = u32::MAX;
pub const SPAN_LEDGE: u8 = 1;
pub const SPAN_ERODED: u8 = 2;
pub const DIR_OFFSETS: [(isize, isize); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];

/// Build parameters shared across all tiles in a navigation mesh.
#[derive(Clone, Copy, Debug)]
pub struct NavConfig {
    pub cell_size: f32,
    pub cell_height: f32,
    pub tile_cells: usize,
    pub agent_height: f32,
    pub agent_radius: f32,
    pub max_climb: f32,
    pub max_slope_rad: f32,
    pub max_contour_error: f32,
    pub min_region_area: usize,
}

impl Default for NavConfig {
    fn default() -> Self {
        Self {
            cell_size: 0.25,
            cell_height: 0.1,
            tile_cells: 32,
            agent_height: 1.8,
            agent_radius: 0.35,
            max_climb: 0.45,
            max_slope_rad: 0.785,
            max_contour_error: 0.2,
            min_region_area: 2,
        }
    }
}

/// One solid vertical voxel span inside a heightfield column.
#[derive(Clone, Copy, Debug)]
pub struct Span {
    pub min_y: i32,
    pub max_y: i32,
    pub area: u8,
    pub walkable: bool,
}

/// Cell index range into `CompactHeightfield::spans`.
#[derive(Clone, Copy, Debug, Default)]
pub struct CompactCell {
    pub index: u32,
    pub count: u32,
}

/// One walkable surface layer with links to adjacent spans across overlapping floors.
#[derive(Clone, Copy, Debug)]
pub struct CompactSpan {
    pub x: u16,
    pub z: u16,
    pub y: i32,
    pub ceiling: i32,
    pub area: u8,
    pub neighbors: [u32; 4],
    pub dist: u16,
    pub region: u32,
    pub flags: u8,
}

/// Multi-layer compact heightfield supporting bridges over tunnels, multi-storey rooms, and stairs.
#[derive(Clone, Debug)]
pub struct CompactHeightfield {
    pub width: usize,
    pub depth: usize,
    pub origin_x: f32,
    pub origin_z: f32,
    pub cell_size: f32,
    pub cell_height: f32,
    pub cells: Vec<CompactCell>,
    pub spans: Vec<CompactSpan>,
}

/// Legacy single-top-cell view preserved for callers inspecting surface heights.
#[derive(Clone, Copy, Debug)]
pub struct OpenCell {
    pub y: i32,
    pub area: u8,
}

/// Solid heightfield covering one tile (plus border padding) along XZ.
#[derive(Clone, Debug)]
pub struct Heightfield {
    pub width: usize,
    pub depth: usize,
    pub origin_x: f32,
    pub origin_z: f32,
    pub cell_size: f32,
    pub cell_height: f32,
    pub columns: Vec<Vec<Span>>,
}

impl Heightfield {
    pub fn new(width: usize, depth: usize, origin_x: f32, origin_z: f32, cfg: &NavConfig) -> Self {
        Self {
            width, depth, origin_x, origin_z,
            cell_size: cfg.cell_size, cell_height: cfg.cell_height,
            columns: vec![Vec::new(); width * depth],
        }
    }

    /// Voxelizes triangles whose XZ bounds overlap this heightfield, keeping separate vertical floors.
    pub fn rasterize_triangles(&mut self, verts: &[Vec3], indices: &[u32], areas: &[u8], cfg: &NavConfig) {
        let walkable_ny = cos(cfg.max_slope_rad);
        let tri_count = indices.len() / 3;
        let inv_cs = 1.0 / self.cell_size;
        let inv_ch = 1.0 / self.cell_height;
        let climb = (cfg.max_climb * inv_ch).floor().max(0.0) as i32;
        let max_x = self.origin_x + self.width as f32 * self.cell_size;
        let max_z = self.origin_z + self.depth as f32 * self.cell_size;

        for ti in 0..tri_count {
            let (i0, i1, i2) = (indices[ti * 3] as usize, indices[ti * 3 + 1] as usize, indices[ti * 3 + 2] as usize);
            if i0 >= verts.len() || i1 >= verts.len() || i2 >= verts.len() { continue; }
            let (a, b, c) = (verts[i0], verts[i1], verts[i2]);
            if !a.is_finite() || !b.is_finite() || !c.is_finite() { continue; }
            let mut bmin = a.min(b).min(c);
            let mut bmax = a.max(b).max(c);
            if bmax.x < self.origin_x || bmin.x > max_x || bmax.z < self.origin_z || bmin.z > max_z {
                continue;
            }
            let normal = (b - a).cross(c - a).normalize();
            let walkable = normal.y.abs() >= walkable_ny && normal.y != 0.0;
            let area = areas.get(ti).copied().unwrap_or(0);
            if !walkable {
                // A hand's breadth of its own body, so that a wall along a line of cells counts for one side only.
                self.wall([a, b, c].map(|p| p - normal * 0.01), area, climb);
                continue;
            }
            bmin.x = bmin.x.max(self.origin_x);
            bmax.x = bmax.x.min(max_x);
            bmin.z = bmin.z.max(self.origin_z);
            bmax.z = bmax.z.min(max_z);
            let x0 = ((bmin.x - self.origin_x) * inv_cs).floor().max(0.0) as usize;
            let x1 = (((bmax.x - self.origin_x) * inv_cs).floor().max(0.0) as usize).min(self.width - 1);
            let z0 = ((bmin.z - self.origin_z) * inv_cs).floor().max(0.0) as usize;
            let z1 = (((bmax.z - self.origin_z) * inv_cs).floor().max(0.0) as usize).min(self.depth - 1);

            for z in z0..=z1 {
                let cz = self.origin_z + (z as f32 + 0.5) * self.cell_size;
                for x in x0..=x1 {
                    let cx = self.origin_x + (x as f32 + 0.5) * self.cell_size;
                    if let Some(y) = sample_tri_y(a, b, c, cx, cz) {
                        let iy = (y * inv_ch).round().clamp(-1e9, 1e9) as i32;
                        self.add_span(x, z, Span { min_y: iy - 1, max_y: iy, area, walkable }, climb);
                    }
                }
            }
        }
    }

    /// What is steep is in every cell that it touches, however thin it is: nobody walks through a fence.
    fn wall(&mut self, corners: [Vec3; 3], area: u8, climb: i32) {
        let cs = self.cell_size;
        let cell = |v: f32, origin: f32, most: usize| (((v - origin) / cs).floor().max(0.0) as usize).min(most - 1);
        let whole = Cut::of(&corners);
        let (least, most) = whole.bounds(2);
        for z in cell(least, self.origin_z, self.depth)..=cell(most, self.origin_z, self.depth) {
            let from = self.origin_z + z as f32 * cs;
            let row = whole.between(2, from, from + cs);
            if row.count == 0 { continue; }
            let (least, most) = row.bounds(0);
            for x in cell(least, self.origin_x, self.width)..=cell(most, self.origin_x, self.width) {
                let from = self.origin_x + x as f32 * cs;
                let part = row.between(0, from, from + cs);
                if part.count == 0 { continue; }
                let (low, high) = part.bounds(1);
                let up = |v: f32| (v / self.cell_height).clamp(-1e9, 1e9);
                let max_y = up(high).round() as i32;
                let min_y = (up(low).round() as i32).min(max_y - 1);
                self.add_span(x, z, Span { min_y, max_y, area, walkable: false }, climb);
            }
        }
    }

    /// `climb` is how much higher the side of something may be than where one walks: a step, and no wall.
    fn add_span(&mut self, x: usize, z: usize, mut s: Span, climb: i32) {
        let col = &mut self.columns[z * self.width + x];
        let mut i = 0;
        while i < col.len() {
            let cur = col[i];
            if cur.max_y < s.min_y {
                i += 1;
            } else if cur.min_y > s.max_y {
                col.insert(i, s);
                return;
            } else {
                s.min_y = s.min_y.min(cur.min_y);
                let is_near = (cur.max_y - s.max_y).abs() <= climb;
                if cur.walkable && (is_near || cur.max_y > s.max_y) && (!s.walkable || cur.max_y >= s.max_y) {
                    s.area = cur.area;
                }
                s.walkable = match cur.max_y.cmp(&s.max_y) {
                    std::cmp::Ordering::Greater => cur.walkable || (s.walkable && is_near),
                    std::cmp::Ordering::Less => s.walkable || (cur.walkable && is_near),
                    std::cmp::Ordering::Equal => s.walkable || cur.walkable,
                };
                s.max_y = s.max_y.max(cur.max_y);
                col.remove(i);
            }
        }
        col.push(s);
    }

    /// Builds a linked multi-layer `CompactHeightfield` with clearance, ledge, and radius filters.
    pub fn build_compact(&self, cfg: &NavConfig) -> CompactHeightfield {
        let min_clear = (cfg.agent_height / cfg.cell_height).ceil().max(1.0) as i32;
        let max_climb = (cfg.max_climb / cfg.cell_height).floor().max(0.0) as i32;
        let mut cells = vec![CompactCell::default(); self.width * self.depth];
        let mut spans: Vec<CompactSpan> = Vec::new();

        // Emit all walkable spans whose overhead clearance fits `agent_height`.
        for z in 0..self.depth {
            for x in 0..self.width {
                let col = &self.columns[z * self.width + x];
                let start = spans.len() as u32;
                for i in 0..col.len() {
                    if !col[i].walkable { continue; }
                    let ceil = if i + 1 < col.len() { col[i + 1].min_y } else { i32::MAX / 2 };
                    if ceil - col[i].max_y < min_clear { continue; }
                    spans.push(CompactSpan {
                        x: x as u16, z: z as u16, y: col[i].max_y, ceiling: ceil,
                        area: col[i].area, neighbors: [NO_SPAN; 4], dist: u16::MAX,
                        region: 0, flags: 0,
                    });
                }
                cells[z * self.width + x] = CompactCell { index: start, count: spans.len() as u32 - start };
            }
        }

        // Link overlapping multi-storey spans across the four cardinal neighbor columns.
        for si in 0..spans.len() {
            let s = spans[si];
            for (d, &(dx, dz)) in DIR_OFFSETS.iter().enumerate() {
                let nx = s.x as isize + dx;
                let nz = s.z as isize + dz;
                if nx < 0 || nz < 0 || nx >= self.width as isize || nz >= self.depth as isize {
                    continue;
                }
                let nc = cells[nz as usize * self.width + nx as usize];
                let mut best_link = NO_SPAN;
                let mut best_dy = i32::MAX;
                for k in 0..nc.count {
                    let ni = nc.index + k;
                    let ns = spans[ni as usize];
                    let bot = s.y.max(ns.y);
                    let top = s.ceiling.min(ns.ceiling);
                    let dy = (ns.y - s.y).abs();
                    if top - bot >= min_clear && dy <= max_climb && dy < best_dy {
                        best_dy = dy;
                        best_link = ni;
                    }
                }
                spans[si].neighbors[d] = best_link;
            }
        }

        // Real ledge detection: flag any span with a sheer drop > max_climb or missing neighbor floor.
        for si in 0..spans.len() {
            let mut is_ledge = false;
            for d in 0..4 {
                if spans[si].neighbors[d] == NO_SPAN {
                    let nx = spans[si].x as isize + DIR_OFFSETS[d].0;
                    let nz = spans[si].z as isize + DIR_OFFSETS[d].1;
                    if nx >= 0 && nz >= 0 && nx < self.width as isize && nz < self.depth as isize {
                        is_ledge = true;
                        break;
                    }
                }
            }
            if is_ledge { spans[si].flags |= SPAN_LEDGE; }
        }

        // Compute deterministic BFS boundary distance field across the connected span graph.
        let mut q = VecDeque::new();
        for (si, s) in spans.iter_mut().enumerate() {
            if (s.flags & SPAN_LEDGE) != 0 || s.neighbors.iter().any(|&nb| nb == NO_SPAN) {
                s.dist = 0;
                q.push_back(si as u32);
            }
        }
        while let Some(u) = q.pop_front() {
            let nd = spans[u as usize].dist.saturating_add(1);
            let nbs = spans[u as usize].neighbors;
            for nb in nbs {
                if nb != NO_SPAN && nd < spans[nb as usize].dist {
                    spans[nb as usize].dist = nd;
                    q.push_back(nb);
                }
            }
        }

        // Erode spans closer than `agent_radius` to any ledge/wall (multi-floor aware).
        // The middle of a doorway or narrow stairs stays: who walks there touches a wall, and gets through.
        let erode_cells = (cfg.agent_radius / cfg.cell_size).round() as u16;
        if erode_cells > 0 {
            for si in 0..spans.len() {
                let near = spans[si].dist;
                if near < erode_cells && (near == 0 || !is_narrow(&spans, si, erode_cells)) {
                    spans[si].flags |= SPAN_ERODED;
                }
            }
            for si in 0..spans.len() {
                if (spans[si].flags & SPAN_ERODED) != 0 { continue; }
                for d in 0..4 {
                    let nb = spans[si].neighbors[d];
                    if nb != NO_SPAN && (spans[nb as usize].flags & SPAN_ERODED) != 0 {
                        spans[si].neighbors[d] = NO_SPAN;
                    }
                }
            }
        }
        CompactHeightfield {
            width: self.width, depth: self.depth,
            origin_x: self.origin_x, origin_z: self.origin_z,
            cell_size: self.cell_size, cell_height: self.cell_height,
            cells, spans,
        }
    }

    pub fn tile_bounds(&self, pad: usize) -> Aabb {
        let min_x = self.origin_x + pad as f32 * self.cell_size;
        let min_z = self.origin_z + pad as f32 * self.cell_size;
        let max_x = self.origin_x + (self.width - pad) as f32 * self.cell_size;
        let max_z = self.origin_z + (self.depth - pad) as f32 * self.cell_size;
        Aabb { min: Vec3::new(min_x, -1000.0, min_z), max: Vec3::new(max_x, 1000.0, max_z) }
    }
}

/// Whether there is an edge within `reach` cells on both sides, along x or along z.
fn is_narrow(spans: &[CompactSpan], si: usize, reach: u16) -> bool {
    let has_edge = |way: usize| {
        let mut at = si;
        (0..reach).any(|_| match spans[at].neighbors[way] {
            NO_SPAN => true,
            next => {
                at = next as usize;
                spans[at].dist == 0
            }
        })
    };
    (has_edge(0) && has_edge(2)) || (has_edge(1) && has_edge(3))
}

/// A triangle, or what is left of it between two lines.
#[derive(Clone, Copy)]
struct Cut {
    points: [Vec3; 8],
    count: usize,
}

impl Cut {
    fn of(corners: &[Vec3; 3]) -> Cut {
        let mut cut = Cut { points: [Vec3::ZERO; 8], count: 3 };
        cut.points[..3].copy_from_slice(corners);
        cut
    }

    fn bounds(&self, axis: usize) -> (f32, f32) {
        self.points[..self.count].iter().fold((f32::MAX, f32::MIN), |(least, most), p| (least.min(p[axis]), most.max(p[axis])))
    }

    fn between(&self, axis: usize, from: f32, to: f32) -> Cut {
        self.beyond(axis, from, 1.0).beyond(axis, -to, -1.0)
    }

    fn beyond(&self, axis: usize, line: f32, sign: f32) -> Cut {
        let mut out = Cut { points: [Vec3::ZERO; 8], count: 0 };
        for i in 0..self.count {
            let (a, b) = (self.points[i], self.points[(i + 1) % self.count]);
            let (da, db) = (a[axis] * sign - line, b[axis] * sign - line);
            for p in [(da >= 0.0).then_some(a), ((da >= 0.0) != (db >= 0.0)).then(|| a + (b - a) * (da / (da - db)))].into_iter().flatten() {
                if out.count < 8 {
                    out.points[out.count] = p;
                    out.count += 1;
                }
            }
        }
        out
    }
}

fn sample_tri_y(a: Vec3, b: Vec3, c: Vec3, x: f32, z: f32) -> Option<f32> {
    let (v0x, v0z) = (b.x - a.x, b.z - a.z);
    let (v1x, v1z) = (c.x - a.x, c.z - a.z);
    let (v2x, v2z) = (x - a.x, z - a.z);
    let det = v0x * v1z - v1x * v0z;
    if det.abs() < 1e-8 { return None; }
    let inv = 1.0 / det;
    let u = (v2x * v1z - v1x * v2z) * inv;
    let v = (v0x * v2z - v2x * v0z) * inv;
    if u >= -0.02 && v >= -0.02 && u + v <= 1.02 {
        Some(a.y + (b.y - a.y) * u + (c.y - a.y) * v)
    } else {
        None
    }
}
