//! Island construction, sleeping, and waking over active contacts and joints.

use crate::body::{BodyStore, FLAG_ASLEEP};
use crate::types::BodyKind;

/// Reusable union-find buffers for zero-allocation per-step island sleeping.
#[derive(Default)]
pub struct IslandSolver {
    parent: Vec<u32>,
    rank: Vec<u8>,
    island_awake_ok: Vec<bool>,
    island_has_dyn: Vec<bool>,
}

impl IslandSolver {
    pub fn reset(&mut self, body_count: usize) {
        self.parent.clear();
        self.rank.clear();
        self.island_awake_ok.clear();
        self.island_has_dyn.clear();
        self.parent.reserve(body_count);
        self.rank.reserve(body_count);
        self.island_awake_ok.reserve(body_count);
        self.island_has_dyn.reserve(body_count);
        for i in 0..body_count {
            self.parent.push(i as u32);
            self.rank.push(0);
            self.island_awake_ok.push(true);
            self.island_has_dyn.push(false);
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

    pub fn union(&mut self, a: u32, b: u32) {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra == rb {
            return;
        }
        // Always choose lower index as root on tie for canonical determinism.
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

    /// Updates per-body sleep timers and puts quiet connected islands to sleep.
    pub fn update_sleeping(
        &mut self,
        bodies: &mut BodyStore,
        edges: &[(u32, u32)],
        dt: f32,
        lin_thresh: f32,
        ang_thresh: f32,
        sleep_time: f32,
    ) {
        let n = bodies.len();
        self.reset(n);
        for &(a, b) in edges {
            if bodies.alive[a as usize]
                && bodies.alive[b as usize]
                && bodies.is_dynamic(a as usize)
                && bodies.is_dynamic(b as usize)
            {
                self.union(a, b);
            }
        }
        let lin2 = lin_thresh * lin_thresh;
        let ang2 = ang_thresh * ang_thresh;
        for i in 0..n {
            if !bodies.alive[i] || bodies.kind[i] != BodyKind::Dynamic as u8 {
                bodies.island[i] = u32::MAX;
                continue;
            }
            let root = self.find(i as u32) as usize;
            bodies.island[i] = root as u32;
            self.island_has_dyn[root] = true;
            if (bodies.flags[i] & FLAG_ASLEEP) != 0 {
                continue;
            }
            let v2 = bodies.vx[i] * bodies.vx[i]
                + bodies.vy[i] * bodies.vy[i]
                + bodies.vz[i] * bodies.vz[i];
            let w2 = bodies.wx[i] * bodies.wx[i]
                + bodies.wy[i] * bodies.wy[i]
                + bodies.wz[i] * bodies.wz[i];
            if bodies.allow_sleep[i] && v2 <= lin2 && w2 <= ang2 {
                bodies.sleep_timer[i] += dt;
            } else {
                bodies.sleep_timer[i] = 0.0;
            }
            if bodies.sleep_timer[i] < sleep_time {
                self.island_awake_ok[root] = false;
            }
        }
        for i in 0..n {
            if !bodies.alive[i] || bodies.kind[i] != BodyKind::Dynamic as u8 {
                continue;
            }
            let root = bodies.island[i] as usize;
            if root < n && self.island_has_dyn[root] && self.island_awake_ok[root] {
                bodies.sleep(i);
            }
        }
    }
}
