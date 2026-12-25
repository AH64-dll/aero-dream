//! Crowd flow fields: multi-goal Dijkstra integration field and smoothed direction vectors.
use aero_math::{Vec2, Vec3};
use std::cmp::Ordering;
use std::collections::BinaryHeap;

#[derive(Clone, Copy, Debug)]
struct CellItem {
    dist: f32,
    idx: usize,
}

impl PartialEq for CellItem {
    fn eq(&self, o: &Self) -> bool { self.dist == o.dist && self.idx == o.idx }
}
impl Eq for CellItem {}
impl PartialOrd for CellItem {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> { Some(self.cmp(o)) }
}
impl Ord for CellItem {
    fn cmp(&self, o: &Self) -> Ordering {
        o.dist.partial_cmp(&self.dist).unwrap_or(Ordering::Equal).then_with(|| o.idx.cmp(&self.idx))
    }
}

/// 2D flow field steering large crowds toward one or more goal cells around obstacles.
#[derive(Clone, Debug)]
pub struct FlowField {
    pub width: usize,
    pub height: usize,
    pub origin: Vec2,
    pub cell_size: f32,
    /// Per-cell traversal cost (`0.0` marks an impassable obstacle).
    pub costs: Vec<f32>,
    /// Integrated travel distance to the nearest goal cell.
    pub integration: Vec<f32>,
    /// Normalized flow direction in XZ for each cell.
    pub directions: Vec<Vec2>,
    heap: BinaryHeap<CellItem>,
}

impl FlowField {
    pub fn new(width: usize, height: usize, origin: Vec2, cell_size: f32) -> Self {
        let count = width.saturating_mul(height);
        Self {
            width,
            height,
            origin,
            cell_size: cell_size.max(0.05),
            costs: vec![1.0; count],
            integration: vec![f32::MAX; count],
            directions: vec![Vec2::ZERO; count],
            heap: BinaryHeap::new(),
        }
    }

    pub fn set_cost(&mut self, x: usize, z: usize, cost: f32) {
        if x < self.width && z < self.height {
            self.costs[z * self.width + x] = if cost.is_finite() && cost > 0.0 { cost } else { 0.0 };
        }
    }

    pub fn world_to_cell(&self, pos: Vec3) -> Option<(usize, usize)> {
        let lx = (pos.x - self.origin.x) / self.cell_size;
        let lz = (pos.z - self.origin.y) / self.cell_size;
        if lx < 0.0 || lz < 0.0 { return None; }
        let (cx, cz) = (lx.floor() as usize, lz.floor() as usize);
        if cx < self.width && cz < self.height { Some((cx, cz)) } else { None }
    }

    /// Rebuilds the integration and direction fields toward `goals` (no heap growth after warm-up).
    pub fn compute(&mut self, goals: &[(usize, usize)]) {
        self.integration.fill(f32::MAX);
        self.directions.fill(Vec2::ZERO);
        self.heap.clear();
        for &(gx, gz) in goals {
            if gx < self.width && gz < self.height {
                let idx = gz * self.width + gx;
                if self.costs[idx] > 0.0 {
                    self.integration[idx] = 0.0;
                    self.heap.push(CellItem { dist: 0.0, idx });
                }
            }
        }
        let dirs = [(1isize, 0isize, 1.0f32), (-1, 0, 1.0), (0, 1, 1.0), (0, -1, 1.0)];
        while let Some(cur) = self.heap.pop() {
            if cur.dist > self.integration[cur.idx] { continue; }
            let cx = (cur.idx % self.width) as isize;
            let cz = (cur.idx / self.width) as isize;
            for (dx, dz, step_len) in dirs {
                let (nx, nz) = (cx + dx, cz + dz);
                if nx < 0 || nz < 0 || nx >= self.width as isize || nz >= self.height as isize {
                    continue;
                }
                let ni = nz as usize * self.width + nx as usize;
                let c = self.costs[ni];
                if c <= 0.0 { continue; }
                let nd = cur.dist + c * step_len;
                if nd < self.integration[ni] {
                    self.integration[ni] = nd;
                    self.heap.push(CellItem { dist: nd, idx: ni });
                }
            }
        }
        // Compute steepest-descent direction across 8 neighbors, preventing diagonal corner cuts.
        let n8 = [
            (1isize, 0isize), (-1, 0), (0, 1), (0, -1),
            (1, 1), (-1, 1), (1, -1), (-1, -1),
        ];
        for z in 0..self.height {
            for x in 0..self.width {
                let idx = z * self.width + x;
                let base = self.integration[idx];
                if base == f32::MAX || base == 0.0 { continue; }
                let mut best_d = base;
                let mut best_v = Vec2::ZERO;
                for (dx, dz) in n8 {
                    let (nx, nz) = (x as isize + dx, z as isize + dz);
                    if nx < 0 || nz < 0 || nx >= self.width as isize || nz >= self.height as isize {
                        continue;
                    }
                    if dx != 0 && dz != 0 {
                        let s1 = z * self.width + nx as usize;
                        let s2 = nz as usize * self.width + x;
                        if self.costs[s1] <= 0.0 || self.costs[s2] <= 0.0 { continue; }
                    }
                    let ni = nz as usize * self.width + nx as usize;
                    if self.integration[ni] < best_d {
                        best_d = self.integration[ni];
                        best_v = Vec2::new(dx as f32, dz as f32).normalize();
                    }
                }
                self.directions[idx] = best_v;
            }
        }
    }

    /// Samples a smoothly interpolated steering direction in XZ at `world_pos`.
    pub fn sample_direction(&self, world_pos: Vec3) -> Vec2 {
        let Some((cx, cz)) = self.world_to_cell(world_pos) else { return Vec2::ZERO };
        let fx = ((world_pos.x - self.origin.x) / self.cell_size - (cx as f32 + 0.5)).clamp(-0.5, 0.5);
        let fz = ((world_pos.z - self.origin.y) / self.cell_size - (cz as f32 + 0.5)).clamp(-0.5, 0.5);
        let mut acc = self.directions[cz * self.width + cx];
        let nx = (cx as isize + if fx >= 0.0 { 1 } else { -1 }).clamp(0, self.width as isize - 1) as usize;
        let nz = (cz as isize + if fz >= 0.0 { 1 } else { -1 }).clamp(0, self.height as isize - 1) as usize;
        acc += self.directions[cz * self.width + nx] * fx.abs();
        acc += self.directions[nz * self.width + cx] * fz.abs();
        acc.normalize()
    }
}
