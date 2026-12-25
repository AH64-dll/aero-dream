//! 2D uniform grids with Jump Point Search (JPS) and axial hex grids with A* pathfinding.
use aero_math::IVec2;
use std::cmp::Ordering;
use std::collections::BinaryHeap;

#[derive(Clone, Copy, Debug)]
struct Node {
    f: f32,
    idx: usize,
}
impl PartialEq for Node { fn eq(&self, o: &Self) -> bool { self.f == o.f && self.idx == o.idx } }
impl Eq for Node {}
impl PartialOrd for Node { fn partial_cmp(&self, o: &Self) -> Option<Ordering> { Some(self.cmp(o)) } }
impl Ord for Node {
    fn cmp(&self, o: &Self) -> Ordering {
        o.f.partial_cmp(&self.f).unwrap_or(Ordering::Equal).then_with(|| o.idx.cmp(&self.idx))
    }
}

/// 2D uniform occupancy grid supporting both reference A* and Jump Point Search (JPS).
#[derive(Clone, Debug)]
pub struct Grid2D {
    pub width: usize,
    pub height: usize,
    blocked: Vec<bool>,
}

impl Grid2D {
    pub fn new(width: usize, height: usize) -> Self {
        Self { width, height, blocked: vec![false; width.saturating_mul(height)] }
    }

    pub fn set_blocked(&mut self, x: usize, y: usize, is_blocked: bool) {
        if x < self.width && y < self.height {
            self.blocked[y * self.width + x] = is_blocked;
        }
    }

    pub fn is_walkable(&self, x: isize, y: isize) -> bool {
        x >= 0 && y >= 0 && x < self.width as isize && y < self.height as isize
            && !self.blocked[y as usize * self.width + x as usize]
    }

    fn idx(&self, x: isize, y: isize) -> usize {
        y as usize * self.width + x as usize
    }

    fn octile(a: IVec2, b: IVec2) -> f32 {
        let dx = (a.x - b.x).abs() as f32;
        let dy = (a.y - b.y).abs() as f32;
        let (lo, hi) = if dx < dy { (dx, dy) } else { (dy, dx) };
        lo * std::f32::consts::SQRT_2 + (hi - lo)
    }

    /// Optimal 8-direction Jump Point Search returning jump waypoints and total path length.
    pub fn find_path_jps(&self, start: IVec2, goal: IVec2) -> Option<(Vec<IVec2>, f32)> {
        if !self.is_walkable(start.x as isize, start.y as isize)
            || !self.is_walkable(goal.x as isize, goal.y as isize)
        {
            return None;
        }
        let n = self.width * self.height;
        let (mut g, mut parent, mut closed) = (vec![f32::MAX; n], vec![usize::MAX; n], vec![false; n]);
        let mut open = BinaryHeap::new();
        let si = self.idx(start.x as isize, start.y as isize);
        let gi = self.idx(goal.x as isize, goal.y as isize);
        g[si] = 0.0;
        open.push(Node { f: Self::octile(start, goal), idx: si });

        while let Some(cur) = open.pop() {
            let u = cur.idx;
            if closed[u] { continue; }
            closed[u] = true;
            if u == gi {
                let mut path = Vec::new();
                let mut k = u;
                while k != usize::MAX {
                    path.push(IVec2::new((k % self.width) as i32, (k / self.width) as i32));
                    k = parent[k];
                }
                path.reverse();
                return Some((path, g[gi]));
            }
            let cx = (u % self.width) as isize;
            let cy = (u / self.width) as isize;
            let dirs = self.jps_pruned_dirs(cx, cy, parent[u]);
            for (dx, dy) in dirs {
                if let Some((jx, jy)) = self.jump(cx, cy, dx, dy, goal.x as isize, goal.y as isize) {
                    let v = self.idx(jx, jy);
                    if closed[v] { continue; }
                    let jp = IVec2::new(jx as i32, jy as i32);
                    let cp = IVec2::new(cx as i32, cy as i32);
                    let ng = g[u] + Self::octile(cp, jp);
                    if ng < g[v] {
                        g[v] = ng;
                        parent[v] = u;
                        open.push(Node { f: ng + Self::octile(jp, goal), idx: v });
                    }
                }
            }
        }
        None
    }

    fn jps_pruned_dirs(&self, cx: isize, cy: isize, p: usize) -> Vec<(isize, isize)> {
        if p == usize::MAX {
            return vec![(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, 1), (1, -1), (-1, -1)];
        }
        let px = (p % self.width) as isize;
        let py = (p / self.width) as isize;
        let dx = (cx - px).signum();
        let dy = (cy - py).signum();
        let mut out = Vec::with_capacity(5);
        if dx != 0 && dy != 0 {
            if self.is_walkable(cx, cy + dy) { out.push((0, dy)); }
            if self.is_walkable(cx + dx, cy) { out.push((dx, 0)); }
            if self.is_walkable(cx + dx, cy) && self.is_walkable(cx, cy + dy) { out.push((dx, dy)); }
        } else if dx != 0 {
            if self.is_walkable(cx + dx, cy) { out.push((dx, 0)); }
            if self.is_walkable(cx, cy + 1) && !self.is_walkable(cx - dx, cy + 1) { out.push((0, 1)); }
            if self.is_walkable(cx, cy - 1) && !self.is_walkable(cx - dx, cy - 1) { out.push((0, -1)); }
            if self.is_walkable(cx, cy + 1) && !self.is_walkable(cx - dx, cy + 1)
                && self.is_walkable(cx + dx, cy)
            {
                out.push((dx, 1));
            }
            if self.is_walkable(cx, cy - 1) && !self.is_walkable(cx - dx, cy - 1)
                && self.is_walkable(cx + dx, cy)
            {
                out.push((dx, -1));
            }
        } else if dy != 0 {
            if self.is_walkable(cx, cy + dy) { out.push((0, dy)); }
            if self.is_walkable(cx + 1, cy) && !self.is_walkable(cx + 1, cy - dy) { out.push((1, 0)); }
            if self.is_walkable(cx - 1, cy) && !self.is_walkable(cx - 1, cy - dy) { out.push((-1, 0)); }
            if self.is_walkable(cx + 1, cy) && !self.is_walkable(cx + 1, cy - dy)
                && self.is_walkable(cx, cy + dy)
            {
                out.push((1, dy));
            }
            if self.is_walkable(cx - 1, cy) && !self.is_walkable(cx - 1, cy - dy)
                && self.is_walkable(cx, cy + dy)
            {
                out.push((-1, dy));
            }
        }
        out
    }

    fn jump(&self, x: isize, y: isize, dx: isize, dy: isize, gx: isize, gy: isize) -> Option<(isize, isize)> {
        let (mut cx, mut cy) = (x, y);
        loop {
            let nx = cx + dx;
            let ny = cy + dy;
            if !self.is_walkable(nx, ny) { return None; }
            if dx != 0 && dy != 0 && (!self.is_walkable(cx + dx, cy) || !self.is_walkable(cx, cy + dy)) {
                return None;
            }
            cx = nx;
            cy = ny;
            if cx == gx && cy == gy { return Some((cx, cy)); }
            if dx != 0 && dy != 0 {
                if self.jump(cx, cy, dx, 0, gx, gy).is_some()
                    || self.jump(cx, cy, 0, dy, gx, gy).is_some()
                {
                    return Some((cx, cy));
                }
            } else if dx != 0 {
                // Under strict no-corner-cutting, a wall trailing behind along +-Y forces a 90-degree turn.
                if (self.is_walkable(cx, cy + 1) && !self.is_walkable(cx - dx, cy + 1))
                    || (self.is_walkable(cx, cy - 1) && !self.is_walkable(cx - dx, cy - 1))
                {
                    return Some((cx, cy));
                }
            } else if (self.is_walkable(cx + 1, cy) && !self.is_walkable(cx + 1, cy - dy))
                || (self.is_walkable(cx - 1, cy) && !self.is_walkable(cx - 1, cy - dy))
            {
                return Some((cx, cy));
            }
        }
    }

    /// Reference 8-direction A* (with strict corner-cut prevention) returning path and total cost.
    pub fn find_path_astar(&self, start: IVec2, goal: IVec2) -> Option<(Vec<IVec2>, f32)> {
        if !self.is_walkable(start.x as isize, start.y as isize)
            || !self.is_walkable(goal.x as isize, goal.y as isize)
        {
            return None;
        }
        let n = self.width * self.height;
        let (mut g, mut parent, mut closed) = (vec![f32::MAX; n], vec![usize::MAX; n], vec![false; n]);
        let mut open = BinaryHeap::new();
        let si = self.idx(start.x as isize, start.y as isize);
        let gi = self.idx(goal.x as isize, goal.y as isize);
        g[si] = 0.0;
        open.push(Node { f: Self::octile(start, goal), idx: si });
        let dirs = [
            (1isize, 0isize, 1.0f32), (-1, 0, 1.0), (0, 1, 1.0), (0, -1, 1.0),
            (1, 1, std::f32::consts::SQRT_2), (-1, 1, std::f32::consts::SQRT_2),
            (1, -1, std::f32::consts::SQRT_2), (-1, -1, std::f32::consts::SQRT_2),
        ];
        while let Some(cur) = open.pop() {
            let u = cur.idx;
            if closed[u] { continue; }
            closed[u] = true;
            if u == gi {
                let mut path = Vec::new();
                let mut k = u;
                while k != usize::MAX {
                    path.push(IVec2::new((k % self.width) as i32, (k / self.width) as i32));
                    k = parent[k];
                }
                path.reverse();
                return Some((path, g[gi]));
            }
            let cx = (u % self.width) as isize;
            let cy = (u / self.width) as isize;
            for (dx, dy, c) in dirs {
                let (nx, ny) = (cx + dx, cy + dy);
                if !self.is_walkable(nx, ny) { continue; }
                if dx != 0 && dy != 0 && (!self.is_walkable(cx + dx, cy) || !self.is_walkable(cx, cy + dy)) {
                    continue;
                }
                let v = self.idx(nx, ny);
                let ng = g[u] + c;
                if ng < g[v] {
                    g[v] = ng;
                    parent[v] = u;
                    open.push(Node { f: ng + Self::octile(IVec2::new(nx as i32, ny as i32), goal), idx: v });
                }
            }
        }
        None
    }
}

/// Axial-coordinate hexagonal grid (`q`, `r`) with deterministic A* and neighbor helpers.
#[derive(Clone, Debug)]
pub struct HexGrid {
    pub width: usize,
    pub height: usize,
    costs: Vec<f32>,
}

impl HexGrid {
    pub const DIRS: [IVec2; 6] = [
        IVec2::new(1, 0), IVec2::new(1, -1), IVec2::new(0, -1),
        IVec2::new(-1, 0), IVec2::new(-1, 1), IVec2::new(0, 1),
    ];

    pub fn new(width: usize, height: usize) -> Self {
        Self { width, height, costs: vec![1.0; width.saturating_mul(height)] }
    }

    pub fn set_cost(&mut self, q: usize, r: usize, cost: f32) {
        if q < self.width && r < self.height {
            self.costs[r * self.width + q] = if cost.is_finite() && cost > 0.0 { cost } else { 0.0 };
        }
    }

    /// Cube-coordinate Manhattan distance divided by two.
    pub fn distance(a: IVec2, b: IVec2) -> i32 {
        let dq = (a.x - b.x).abs();
        let dr = (a.y - b.y).abs();
        let ds = ((-a.x - a.y) - (-b.x - b.y)).abs();
        dq.max(dr).max(ds)
    }

    pub fn find_path(&self, start: IVec2, goal: IVec2) -> Option<Vec<IVec2>> {
        let valid = |p: IVec2| {
            p.x >= 0 && p.y >= 0 && p.x < self.width as i32 && p.y < self.height as i32
                && self.costs[p.y as usize * self.width + p.x as usize] > 0.0
        };
        if !valid(start) || !valid(goal) { return None; }
        let n = self.width * self.height;
        let idx = |p: IVec2| p.y as usize * self.width + p.x as usize;
        let (mut g, mut parent, mut closed) = (vec![f32::MAX; n], vec![usize::MAX; n], vec![false; n]);
        let mut open = BinaryHeap::new();
        let (si, gi) = (idx(start), idx(goal));
        g[si] = 0.0;
        open.push(Node { f: Self::distance(start, goal) as f32, idx: si });
        while let Some(cur) = open.pop() {
            let u = cur.idx;
            if closed[u] { continue; }
            closed[u] = true;
            if u == gi {
                let mut path = Vec::new();
                let mut k = u;
                while k != usize::MAX {
                    path.push(IVec2::new((k % self.width) as i32, (k / self.width) as i32));
                    k = parent[k];
                }
                path.reverse();
                return Some(path);
            }
            let p = IVec2::new((u % self.width) as i32, (u / self.width) as i32);
            for d in Self::DIRS {
                let nb = p + d;
                if !valid(nb) { continue; }
                let v = idx(nb);
                let ng = g[u] + self.costs[v];
                if ng < g[v] {
                    g[v] = ng;
                    parent[v] = u;
                    open.push(Node { f: ng + Self::distance(nb, goal) as f32, idx: v });
                }
            }
        }
        None
    }
}
