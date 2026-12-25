//! Reciprocal local avoidance (ORCA) for crowds with deterministic spatial hash & parallel solve.
use aero_jobs::Pool;
use aero_math::Vec2;

/// One moving disk agent simulated by `OrcaSim`.
#[derive(Clone, Copy, Debug)]
pub struct OrcaAgent {
    pub id: u32,
    pub pos: Vec2,
    pub vel: Vec2,
    pub pref_vel: Vec2,
    pub radius: f32,
    pub max_speed: f32,
}

/// Static line-segment obstacle blocking agents (directed `a -> b`).
#[derive(Clone, Copy, Debug)]
pub struct OrcaObstacle {
    pub a: Vec2,
    pub b: Vec2,
}

#[derive(Clone, Copy, Debug)]
struct OrcaLine {
    point: Vec2,
    dir: Vec2,
}

/// Deterministic ORCA solver with pre-allocated spatial hashing and parallel velocity updates.
pub struct OrcaSim {
    pub neighbor_dist: f32,
    pub max_neighbors: usize,
    pub time_horizon: f32,
    pub obstacle_horizon: f32,
    pub cell_size: f32,
    grid_w: usize,
    grid_h: usize,
    grid_origin: Vec2,
    cell_heads: Vec<i32>,
    next_in_cell: Vec<i32>,
    out_vels: Vec<Vec2>,
}

impl OrcaSim {
    pub fn new(neighbor_dist: f32, time_horizon: f32) -> Self {
        Self {
            neighbor_dist: neighbor_dist.max(0.5),
            max_neighbors: 12,
            time_horizon: time_horizon.max(0.1),
            obstacle_horizon: 1.5,
            cell_size: neighbor_dist.max(1.0),
            grid_w: 1,
            grid_h: 1,
            grid_origin: Vec2::ZERO,
            cell_heads: Vec::new(),
            next_in_cell: Vec::new(),
            out_vels: Vec::new(),
        }
    }

    /// Computes collision-free velocities and integrates positions over `dt` (same for any thread count).
    pub fn step(
        &mut self,
        pool: &Pool,
        agents: &mut [OrcaAgent],
        obstacles: &[OrcaObstacle],
        dt: f32,
    ) {
        let n = agents.len();
        if n == 0 || !dt.is_finite() || dt <= 0.0 { return; }
        self.rebuild_grid(agents);
        self.out_vels.resize(n, Vec2::ZERO);

        let agents_ro: &[OrcaAgent] = agents;
        let heads = &self.cell_heads;
        let nexts = &self.next_in_cell;
        let (gw, gh, origin, cs) = (self.grid_w, self.grid_h, self.grid_origin, self.cell_size);
        let (nd, mn) = (self.neighbor_dist, self.max_neighbors);
        let (th, oh) = (self.time_horizon, self.obstacle_horizon);
        let out_ptr = VelPtr(self.out_vels.as_mut_ptr());
        let grain = (n / (pool.threads() * 4).max(1)).clamp(8, 64);

        pool.run(n, grain, &|range| {
            let mut lines = Vec::with_capacity(mn + obstacles.len().min(8));
            let mut neighbors: Vec<(f32, u32, usize)> = Vec::with_capacity(mn + 4);
            for i in range {
                let a = agents_ro[i];
                lines.clear();
                neighbors.clear();
                // Gather neighbor agents from overlapping grid cells.
                let cx0 = (((a.pos.x - nd) - origin.x) / cs).floor().max(0.0) as isize;
                let cx1 = (((a.pos.x + nd) - origin.x) / cs).floor().max(0.0) as isize;
                let cz0 = (((a.pos.y - nd) - origin.y) / cs).floor().max(0.0) as isize;
                let cz1 = (((a.pos.y + nd) - origin.y) / cs).floor().max(0.0) as isize;
                let r2_search = nd * nd;
                for cz in cz0.max(0)..=cz1.min(gh as isize - 1) {
                    for cx in cx0.max(0)..=cx1.min(gw as isize - 1) {
                        let mut j = heads[cz as usize * gw + cx as usize];
                        while j >= 0 {
                            let ju = j as usize;
                            if ju != i {
                                let d2 = (agents_ro[ju].pos - a.pos).length_squared();
                                if d2 <= r2_search {
                                    neighbors.push((d2, agents_ro[ju].id, ju));
                                }
                            }
                            j = nexts[ju];
                        }
                    }
                }
                // Deterministic sort by distance then id so thread count never alters constraint order.
                neighbors.sort_by(|x, y| {
                    x.0.partial_cmp(&y.0).unwrap_or(std::cmp::Ordering::Equal).then_with(|| x.1.cmp(&y.1))
                });
                neighbors.truncate(mn);

                let inv_oh = 1.0 / oh;
                for obs in obstacles {
                    if let Some(line) = obstacle_line(a, *obs, inv_oh, dt) {
                        lines.push(line);
                    }
                }
                let obst_count = lines.len();
                let inv_th = 1.0 / th;
                for &(_, _, ju) in &neighbors {
                    lines.push(agent_line(a, agents_ro[ju], inv_th, dt));
                }
                let new_v = solve_lp(&lines, obst_count, a.max_speed, a.pref_vel);
                // Sound because each index `i` writes only its own velocity slot.
                unsafe { *out_ptr.get().add(i) = new_v; }
            }
        });

        for i in 0..n {
            let v = self.out_vels[i];
            agents[i].vel = if v.is_finite() { v } else { Vec2::ZERO };
            agents[i].pos += agents[i].vel * dt;
        }
    }

    fn rebuild_grid(&mut self, agents: &[OrcaAgent]) {
        let mut min_p = Vec2::splat(f32::MAX);
        let mut max_p = Vec2::splat(f32::MIN);
        for a in agents {
            if a.pos.is_finite() {
                min_p = min_p.min(a.pos);
                max_p = max_p.max(a.pos);
            }
        }
        self.grid_origin = min_p - Vec2::splat(self.cell_size);
        let span = (max_p - min_p).max(Vec2::ONE);
        self.grid_w = ((span.x / self.cell_size).ceil() as usize + 3).clamp(1, 256);
        self.grid_h = ((span.y / self.cell_size).ceil() as usize + 3).clamp(1, 256);
        self.cell_heads.clear();
        self.cell_heads.resize(self.grid_w * self.grid_h, -1);
        self.next_in_cell.clear();
        self.next_in_cell.resize(agents.len(), -1);
        for (i, a) in agents.iter().enumerate() {
            let cx = (((a.pos.x - self.grid_origin.x) / self.cell_size).floor() as isize)
                .clamp(0, self.grid_w as isize - 1) as usize;
            let cz = (((a.pos.y - self.grid_origin.y) / self.cell_size).floor() as isize)
                .clamp(0, self.grid_h as isize - 1) as usize;
            let cell = cz * self.grid_w + cx;
            self.next_in_cell[i] = self.cell_heads[cell];
            self.cell_heads[cell] = i as i32;
        }
    }
}

fn agent_line(a: OrcaAgent, b: OrcaAgent, inv_tau: f32, dt: f32) -> OrcaLine {
    let rel_pos = b.pos - a.pos;
    let rel_vel = a.vel - b.vel;
    let dist_sq = rel_pos.length_squared();
    let comb_r = a.radius + b.radius;
    let comb_r_sq = comb_r * comb_r;
    let (u, dir);
    if dist_sq > comb_r_sq {
        let w = rel_vel - rel_pos * inv_tau;
        let w_len_sq = w.length_squared();
        let dot = w.dot(rel_pos);
        if dot < 0.0 && dot * dot > comb_r_sq * w_len_sq {
            let w_len = w_len_sq.sqrt().max(1e-6);
            let unit_w = w / w_len;
            let raw_dir = Vec2::new(unit_w.y, -unit_w.x);
            // Break exact head-on symmetry deterministically so both agents pass on their right.
            if rel_pos.cross(w).abs() < 0.05 * w_len * dist_sq.sqrt() {
                let (s, c) = (0.15f32, 0.988_686f32);
                dir = Vec2::new(raw_dir.x * c - raw_dir.y * s, raw_dir.x * s + raw_dir.y * c);
            } else {
                dir = raw_dir;
            }
            u = unit_w * (comb_r * inv_tau - w_len);
        } else {
            let leg = (dist_sq - comb_r_sq).max(0.0).sqrt();
            let raw_dir = if rel_pos.cross(w) > 0.0 {
                Vec2::new(rel_pos.x * leg - rel_pos.y * comb_r, rel_pos.x * comb_r + rel_pos.y * leg)
            } else {
                -Vec2::new(rel_pos.x * leg + rel_pos.y * comb_r, -rel_pos.x * comb_r + rel_pos.y * leg)
            };
            dir = raw_dir / dist_sq.max(1e-8);
            u = dir * rel_vel.dot(dir) - rel_vel;
        }
    } else {
        let inv_dt = 1.0 / dt.max(1e-4);
        let w = rel_vel - rel_pos * inv_dt;
        let w_len = w.length().max(1e-6);
        let unit_w = w / w_len;
        dir = Vec2::new(unit_w.y, -unit_w.x);
        u = unit_w * (comb_r * inv_dt - w_len);
    }
    OrcaLine { point: a.vel + u * 0.5, dir }
}

fn obstacle_line(a: OrcaAgent, obs: OrcaObstacle, inv_tau: f32, dt: f32) -> Option<OrcaLine> {
    let ab = obs.b - obs.a;
    let ab_len2 = ab.length_squared();
    if ab_len2 < 1e-8 { return None; }
    let t = ((a.pos - obs.a).dot(ab) / ab_len2).clamp(0.0, 1.0);
    let closest = obs.a + ab * t;
    let diff = a.pos - closest;
    let dist = diff.length();
    if dist > a.radius + a.max_speed / inv_tau { return None; }
    let n = if dist > 1e-5 { diff / dist } else { Vec2::new(-ab.y, ab.x).normalize() };
    let pen = a.radius - dist;
    let push = if pen > 0.0 { pen / dt.max(1e-4) } else { (a.radius - dist) * inv_tau };
    Some(OrcaLine { point: n * push, dir: Vec2::new(n.y, -n.x) })
}

fn solve_lp(lines: &[OrcaLine], obst_count: usize, max_speed: f32, pref: Vec2) -> Vec2 {
    let mut res = pref.clamp_length(max_speed);
    for (i, line) in lines.iter().enumerate() {
        if line.dir.cross(line.point - res) > 0.0 {
            let temp = res;
            if let Some(next) = linear_program_1(lines, i, max_speed, pref) {
                res = next;
            } else {
                res = linear_program_3(lines, obst_count, i, max_speed, temp);
                break;
            }
        }
    }
    res.clamp_length(max_speed)
}

fn linear_program_1(lines: &[OrcaLine], line_no: usize, radius: f32, opt: Vec2) -> Option<Vec2> {
    let l = lines[line_no];
    let dot = l.point.dot(l.dir);
    let disc = dot * dot + radius * radius - l.point.length_squared();
    if disc < 0.0 { return None; }
    let sq = disc.sqrt();
    let (mut t_left, mut t_right) = (-dot - sq, -dot + sq);
    for line in &lines[..line_no] {
        let denom = l.dir.cross(line.dir);
        let num = line.dir.cross(l.point - line.point);
        if denom.abs() < 1e-6 {
            if num < 0.0 { return None; }
            continue;
        }
        let t = num / denom;
        if denom >= 0.0 { t_right = t_right.min(t); } else { t_left = t_left.max(t); }
        if t_left > t_right { return None; }
    }
    let t = l.dir.dot(opt - l.point).clamp(t_left, t_right);
    Some(l.point + l.dir * t)
}

fn linear_program_3(lines: &[OrcaLine], obst_count: usize, begin: usize, radius: f32, mut res: Vec2) -> Vec2 {
    let mut distance = 0.0f32;
    for i in begin..lines.len() {
        if lines[i].dir.cross(lines[i].point - res) > distance {
            let mut proj: Vec<OrcaLine> = lines[..obst_count].to_vec();
            for j in obst_count..i {
                let det = lines[i].dir.cross(lines[j].dir);
                let pt = if det.abs() < 1e-6 {
                    if lines[i].dir.dot(lines[j].dir) > 0.0 { continue; }
                    (lines[i].point + lines[j].point) * 0.5
                } else {
                    lines[i].point
                        + lines[i].dir * (lines[j].dir.cross(lines[i].point - lines[j].point) / det)
                };
                proj.push(OrcaLine { point: pt, dir: (lines[j].dir - lines[i].dir).normalize() });
            }
            let dir = Vec2::new(-lines[i].dir.y, lines[i].dir.x);
            let mut cand = res;
            for (k, pl) in proj.iter().enumerate() {
                if pl.dir.cross(pl.point - cand) > 0.0 {
                    if let Some(n) = linear_program_1(&proj, k, radius, dir) { cand = n; }
                }
            }
            res = cand;
            distance = lines[i].dir.cross(lines[i].point - res);
        }
    }
    res
}

struct VelPtr(*mut Vec2);
unsafe impl Sync for VelPtr {}
unsafe impl Send for VelPtr {}
impl VelPtr {
    fn get(&self) -> *mut Vec2 { self.0 }
}
