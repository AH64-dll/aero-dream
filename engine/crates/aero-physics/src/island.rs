//! Partial island sleeping with atomic joint islands and a 2-hop contact awake barrier.
//!
//! Works strictly over active (awake) bodies and their incident edges using generation
//! stamps so thousands of sleeping bodies cost zero work per step.

use crate::body::{BodyStore, FLAG_ASLEEP};
use crate::types::BodyKind;

/// Reusable timestamped union-find and BFS buffers for zero-allocation sleeping updates.
#[derive(Default)]
pub struct IslandSolver {
    stamp: u32,
    node_stamp: Vec<u32>,
    parent: Vec<u32>,
    rank: Vec<u8>,
    joint_ok: Vec<bool>,
    adj_head: Vec<u32>,
    adj_count: Vec<u32>,
    adj_cursor: Vec<u32>,
    adj_nbrs: Vec<u32>,
    /// Distance in contact hops from any awake-forced body (`0, 1, 2`; `255` = free to sleep).
    awake_dist: Vec<u8>,
    queue: Vec<u32>,
    touched: Vec<u32>,
}

impl IslandSolver {
    fn ensure_cap(&mut self, n: usize) {
        if self.node_stamp.len() < n {
            self.node_stamp.resize(n, 0);
            self.parent.resize(n, 0);
            self.rank.resize(n, 0);
            self.joint_ok.resize(n, true);
            self.adj_head.resize(n + 1, 0);
            self.adj_count.resize(n, 0);
            self.adj_cursor.resize(n, 0);
            self.awake_dist.resize(n, 255);
        }
    }

    fn next_stamp(&mut self, n: usize) {
        self.ensure_cap(n);
        self.stamp = self.stamp.wrapping_add(1);
        if self.stamp == 0 {
            self.node_stamp.fill(0);
            self.stamp = 1;
        }
        self.touched.clear();
        self.queue.clear();
    }

    #[inline]
    fn touch(&mut self, i: u32) {
        let u = i as usize;
        if self.node_stamp[u] != self.stamp {
            self.node_stamp[u] = self.stamp;
            self.parent[u] = i;
            self.rank[u] = 0;
            self.joint_ok[u] = true;
            self.adj_count[u] = 0;
            self.awake_dist[u] = 255;
            self.touched.push(i);
        }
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
        if ra == rb { return; }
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

    /// Updates sleep timers for `active` bodies only; returns true if any body went to sleep.
    #[allow(clippy::too_many_arguments)]
    pub fn update_sleeping(
        &mut self,
        bodies: &mut BodyStore,
        active: &[u32],
        contact_edges: &[(u32, u32)],
        joint_edges: &[(u32, u32)],
        dt: f32,
        lin_thresh: f32,
        ang_thresh: f32,
        sleep_time: f32,
    ) -> bool {
        let n = bodies.len();
        if active.is_empty() {
            return false;
        }
        self.next_stamp(n);
        let inv_dt = if dt > 1e-6 { 1.0 / dt } else { 0.0 };

        // Touch only awake dynamic bodies (never iterate 0..n over sleeping bodies).
        for &bi in active {
            let i = bi as usize;
            if i < n && bodies.alive[i] && bodies.kind[i] == BodyKind::Dynamic as u8
                && (bodies.flags[i] & FLAG_ASLEEP) == 0
            {
                self.touch(bi);
            }
        }
        if self.touched.is_empty() {
            return false;
        }

        // 1. Atomic union-find over joint edges touching at least one awake body.
        for &(a, b) in joint_edges {
            let (ai, bi) = (a as usize, b as usize);
            if ai >= n || bi >= n || !bodies.alive[ai] || !bodies.alive[bi] { continue; }
            if bodies.is_dynamic(ai) && bodies.is_dynamic(bi)
                && (self.node_stamp[ai] == self.stamp || self.node_stamp[bi] == self.stamp)
            {
                self.touch(a);
                self.touch(b);
                self.union(a, b);
            }
        }

        // 2. Build CSR adjacency only over contact edges involving awake touched bodies.
        let s = self.stamp;
        for &(a, b) in contact_edges {
            let (ai, bi) = (a as usize, b as usize);
            if ai >= n || bi >= n { continue; }
            if self.node_stamp[ai] == s && self.node_stamp[bi] == s {
                self.adj_count[ai] += 1;
                self.adj_count[bi] += 1;
            }
        }
        let mut total_deg = 0u32;
        for k in 0..self.touched.len() {
            let u = self.touched[k] as usize;
            self.adj_head[u] = total_deg;
            self.adj_cursor[u] = total_deg;
            total_deg += self.adj_count[u];
        }
        self.adj_nbrs.clear();
        self.adj_nbrs.resize(total_deg as usize, 0);
        for &(a, b) in contact_edges {
            let (ai, bi) = (a as usize, b as usize);
            if ai >= n || bi >= n { continue; }
            if self.node_stamp[ai] == s && self.node_stamp[bi] == s {
                let da = self.adj_cursor[ai] as usize;
                self.adj_nbrs[da] = b;
                self.adj_cursor[ai] = (da + 1) as u32;
                let db = self.adj_cursor[bi] as usize;
                self.adj_nbrs[db] = a;
                self.adj_cursor[bi] = (db + 1) as u32;
            }
        }

        // 3. Advance sleep timers for touched awake bodies and seed 2-hop awake barrier.
        let lin2 = lin_thresh * lin_thresh;
        let ang2 = ang_thresh * ang_thresh;
        for k in 0..self.touched.len() {
            let bi = self.touched[k];
            let i = bi as usize;
            let root = self.find(bi) as usize;
            bodies.island[i] = root as u32;
            if (bodies.flags[i] & FLAG_ASLEEP) != 0 {
                continue;
            }
            let v2 = bodies.vx[i] * bodies.vx[i]
                + bodies.vy[i] * bodies.vy[i]
                + bodies.vz[i] * bodies.vz[i];
            let w2 = bodies.wx[i] * bodies.wx[i]
                + bodies.wy[i] * bodies.wy[i]
                + bodies.wz[i] * bodies.wz[i];
            let (ex, ey, ez) = (bodies.dpx[i] * inv_dt, bodies.dpy[i] * inv_dt, bodies.dpz[i] * inv_dt);
            let eff_v2 = ex * ex + ey * ey + ez * ez;
            let (ax, ay, az) = (bodies.dqx[i] * inv_dt, bodies.dqy[i] * inv_dt, bodies.dqz[i] * inv_dt);
            let eff_w2 = ax * ax + ay * ay + az * az;
            // Judge turning by the linear speed it gives the body's mass.
            let least = bodies.inv_ix[i].min(bodies.inv_iy[i]).min(bodies.inv_iz[i]);
            let eff_ang2 = ang2.max((lin2 * least / bodies.inv_mass[i].max(1e-12)).min(ang2 * 25.0));
            let lin_ok = v2 <= lin2 || (eff_v2 <= lin2 && v2 <= lin2 * 9.0);
            let ang_ok = w2 <= eff_ang2 || (eff_w2 <= eff_ang2 && w2 <= eff_ang2 * 4.0);
            let stays = bodies.stays(i, dt);
            if bodies.allow_sleep[i] && stays {
                bodies.sleep_timer[i] = bodies.sleep_timer[i].max(sleep_time);
            } else if bodies.allow_sleep[i] && lin_ok && ang_ok {
                bodies.sleep_timer[i] += dt;
            } else {
                bodies.sleep_timer[i] = 0.0;
            }
            if bodies.sleep_timer[i] < sleep_time {
                self.joint_ok[root] = false;
            }
            if !bodies.allow_sleep[i]
                || !stays && (eff_v2 > lin2 * 4.0 || eff_w2 > eff_ang2 * 4.0 || !lin_ok || !ang_ok)
            {
                self.awake_dist[i] = 0;
                self.queue.push(bi);
            }
        }

        // 4. Propagate 1-hop awake barrier over touched contact graph so settled rubble sleeps.
        let mut head = 0usize;
        while head < self.queue.len() {
            let u = self.queue[head];
            head += 1;
            let d = self.awake_dist[u as usize];
            if d >= 1 { continue; }
            let lo = self.adj_head[u as usize] as usize;
            let hi = lo + self.adj_count[u as usize] as usize;
            for &v in &self.adj_nbrs[lo..hi] {
                let vi = v as usize;
                if self.awake_dist[vi] > d + 1 {
                    self.awake_dist[vi] = d + 1;
                    self.queue.push(v);
                }
            }
        }
        for k in 0..self.touched.len() {
            let i = self.touched[k] as usize;
            let root = bodies.island[i] as usize;
            if self.awake_dist[i] <= 1 {
                self.joint_ok[root] = false;
            }
        }

        // 5. Put eligible quiet bodies to sleep.
        let mut any_slept = false;
        for k in 0..self.touched.len() {
            let i = self.touched[k] as usize;
            if (bodies.flags[i] & FLAG_ASLEEP) != 0 { continue; }
            let root = bodies.island[i] as usize;
            if self.joint_ok[root] && self.awake_dist[i] > 1 {
                bodies.sleep(i);
                any_slept = true;
            }
        }
        any_slept
    }
}
