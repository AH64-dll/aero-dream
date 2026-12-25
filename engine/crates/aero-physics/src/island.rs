//! Partial island sleeping with atomic joint islands and a 2-hop contact awake barrier.
//!
//! Bodies linked by joints always sleep and wake together (so ragdolls never freeze mid-air).
//! Across contact edges, a moving/toppling body keeps its 1-hop and 2-hop contact neighbors
//! awake while allowing distant quiet sub-regions of a massive pile to sleep soundly.

use crate::body::{BodyStore, FLAG_ASLEEP};
use crate::types::BodyKind;

/// Reusable union-find and BFS buffers for zero-allocation sleeping updates.
#[derive(Default)]
pub struct IslandSolver {
    parent: Vec<u32>,
    rank: Vec<u8>,
    joint_ok: Vec<bool>,
    has_dyn: Vec<bool>,
    /// CSR adjacency over contact edges (between dynamic bodies).
    adj_head: Vec<u32>,
    adj_count: Vec<u32>,
    adj_cursor: Vec<u32>,
    adj_nbrs: Vec<u32>,
    /// Distance in contact hops from any awake-forced body (`0, 1, 2`; `255` = free to sleep).
    awake_dist: Vec<u8>,
    queue: Vec<u32>,
}

impl IslandSolver {
    fn reset(&mut self, n: usize) {
        self.parent.clear();
        self.rank.clear();
        self.joint_ok.clear();
        self.has_dyn.clear();
        self.parent.reserve(n);
        self.rank.reserve(n);
        self.joint_ok.reserve(n);
        self.has_dyn.reserve(n);
        for i in 0..n {
            self.parent.push(i as u32);
            self.rank.push(0);
            self.joint_ok.push(true);
            self.has_dyn.push(false);
        }
        self.adj_count.clear();
        self.adj_count.resize(n, 0);
        self.adj_head.clear();
        self.adj_head.resize(n + 1, 0);
        self.adj_cursor.clear();
        self.adj_cursor.resize(n, 0);
        self.awake_dist.clear();
        self.awake_dist.resize(n, 255);
        self.queue.clear();
    }

    fn find(&mut self, mut x: u32) -> u32 {
        while self.parent[x as usize] != x {
            let p = self.parent[x as usize];
            self.parent[x as usize] = self.parent[p as usize];
            x = p;
        }
        x
    }

    fn union(&mut self, a: u32, b: u32) {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra == rb {
            return;
        }
        // Choose lower index as canonical root on rank ties.
        if self.rank[ra as usize] < self.rank[rb as usize] {
            self.parent[ra as usize] = rb;
        } else if self.rank[ra as usize] > self.rank[rb as usize] {
            self.parent[rb as usize] = ra;
        } else if ra < rb {
            self.parent[rb as usize] = ra;
            self.rank[ra as usize] = self.rank[ra as usize].saturating_add(1);
        } else {
            self.parent[ra as usize] = rb;
            self.rank[rb as usize] = self.rank[rb as usize].saturating_add(1);
        }
    }

    /// Updates sleep timers and puts quiet joint-islands and contact-quiet regions to sleep.
    /// Uses net step displacement `dp / dt` alongside solver velocity so tall resting stacks
    /// with sub-pixel TGS bias velocity still sleep while genuinely moving bodies stay awake.
    #[allow(clippy::too_many_arguments)]
    pub fn update_sleeping(
        &mut self,
        bodies: &mut BodyStore,
        contact_edges: &[(u32, u32)],
        joint_edges: &[(u32, u32)],
        dt: f32,
        lin_thresh: f32,
        ang_thresh: f32,
        sleep_time: f32,
    ) {
        let n = bodies.len();
        self.reset(n);
        let inv_dt = if dt > 1e-6 { 1.0 / dt } else { 0.0 };

        // 1. Atomic union-find over joint edges so articulated rigs sleep together.
        for &(a, b) in joint_edges {
            if a as usize >= n || b as usize >= n { continue; }
            if bodies.alive[a as usize] && bodies.alive[b as usize]
                && bodies.is_dynamic(a as usize) && bodies.is_dynamic(b as usize)
            {
                self.union(a, b);
            }
        }

        // 2. Build CSR adjacency over dynamic-dynamic contact edges.
        for &(a, b) in contact_edges {
            let (ai, bi) = (a as usize, b as usize);
            if ai >= n || bi >= n || !bodies.alive[ai] || !bodies.alive[bi] { continue; }
            if bodies.is_dynamic(ai) && bodies.is_dynamic(bi) {
                self.adj_count[ai] += 1;
                self.adj_count[bi] += 1;
            }
        }
        let mut total_deg = 0u32;
        for i in 0..n {
            self.adj_head[i] = total_deg;
            self.adj_cursor[i] = total_deg;
            total_deg += self.adj_count[i];
        }
        self.adj_head[n] = total_deg;
        self.adj_nbrs.clear();
        self.adj_nbrs.resize(total_deg as usize, 0);
        for &(a, b) in contact_edges {
            let (ai, bi) = (a as usize, b as usize);
            if ai >= n || bi >= n || !bodies.alive[ai] || !bodies.alive[bi] { continue; }
            if bodies.is_dynamic(ai) && bodies.is_dynamic(bi) {
                let da = self.adj_cursor[ai] as usize;
                self.adj_nbrs[da] = b;
                self.adj_cursor[ai] = (da + 1) as u32;
                let db = self.adj_cursor[bi] as usize;
                self.adj_nbrs[db] = a;
                self.adj_cursor[bi] = (db + 1) as u32;
            }
        }

        // 3. Advance per-body sleep timers and seed BFS with bodies that cannot sleep yet.
        let lin2 = lin_thresh * lin_thresh;
        let ang2 = ang_thresh * ang_thresh;
        for i in 0..n {
            if !bodies.alive[i] || bodies.kind[i] != BodyKind::Dynamic as u8 {
                bodies.island[i] = u32::MAX;
                continue;
            }
            let root = self.find(i as u32) as usize;
            bodies.island[i] = root as u32;
            self.has_dyn[root] = true;
            if (bodies.flags[i] & FLAG_ASLEEP) != 0 {
                continue;
            }
            let v2 = bodies.vx[i] * bodies.vx[i]
                + bodies.vy[i] * bodies.vy[i]
                + bodies.vz[i] * bodies.vz[i];
            let w2 = bodies.wx[i] * bodies.wx[i]
                + bodies.wy[i] * bodies.wy[i]
                + bodies.wz[i] * bodies.wz[i];
            let ex = bodies.dpx[i] * inv_dt;
            let ey = bodies.dpy[i] * inv_dt;
            let ez = bodies.dpz[i] * inv_dt;
            let eff_v2 = ex * ex + ey * ey + ez * ez;
            let ax = bodies.dqx[i] * inv_dt;
            let ay = bodies.dqy[i] * inv_dt;
            let az = bodies.dqz[i] * inv_dt;
            let eff_w2 = ax * ax + ay * ay + az * az;
            // What counts is the speed that turning gives to the body's mass: a finger may turn faster than a door.
            let least = bodies.inv_ix[i].min(bodies.inv_iy[i]).min(bodies.inv_iz[i]);
            let ang2 = ang2.max((lin2 * least / bodies.inv_mass[i].max(1e-12)).min(ang2 * 25.0));
            // Allow sleep when solver speed is small, or net motion is near zero and solver
            // speed is purely minor vertical stack bias (<= 3x threshold).
            let lin_ok = v2 <= lin2 || (eff_v2 <= lin2 && v2 <= lin2 * 9.0);
            let ang_ok = w2 <= ang2 || (eff_w2 <= ang2 && w2 <= ang2 * 4.0);
            let stays = bodies.stays(i, dt);
            if bodies.allow_sleep[i] && (lin_ok && ang_ok || stays) {
                bodies.sleep_timer[i] += dt;
            } else {
                bodies.sleep_timer[i] = 0.0;
            }
            if bodies.sleep_timer[i] < sleep_time {
                self.joint_ok[root] = false;
            }
            // Seed the awake barrier with bodies undergoing real motion or disallowed from sleep.
            if !bodies.allow_sleep[i] || !stays && (eff_v2 > lin2 * 4.0 || eff_w2 > ang2 * 4.0 || !lin_ok || !ang_ok) {
                self.awake_dist[i] = 0;
                self.queue.push(i as u32);
            }
        }

        // 4. Propagate 2-hop awake barrier over contact edges (and whole joint islands).
        let mut head = 0usize;
        while head < self.queue.len() {
            let u = self.queue[head];
            head += 1;
            let d = self.awake_dist[u as usize];
            if d >= 2 {
                continue;
            }
            let lo = self.adj_head[u as usize] as usize;
            let hi = self.adj_head[u as usize + 1] as usize;
            for &v in &self.adj_nbrs[lo..hi] {
                let vi = v as usize;
                if self.awake_dist[vi] > d + 1 {
                    self.awake_dist[vi] = d + 1;
                    self.queue.push(v);
                }
            }
        }

        // Propagate contact barrier block to joint-island roots so joint rigs never split.
        for i in 0..n {
            if !bodies.alive[i] || bodies.kind[i] != BodyKind::Dynamic as u8 {
                continue;
            }
            let root = bodies.island[i] as usize;
            if self.awake_dist[i] <= 2 {
                self.joint_ok[root] = false;
            }
        }

        // 5. Put every eligible dynamic body whose joint island is calm and outside barrier to sleep.
        for i in 0..n {
            if !bodies.alive[i] || bodies.kind[i] != BodyKind::Dynamic as u8 {
                continue;
            }
            if (bodies.flags[i] & FLAG_ASLEEP) != 0 {
                continue;
            }
            let root = bodies.island[i] as usize;
            if root < n && self.has_dyn[root] && self.joint_ok[root] && self.awake_dist[i] > 2 {
                bodies.sleep(i);
            }
        }
    }
}
