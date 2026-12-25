//! 2D island union-find sleeping and waking.

use crate::body::{BodyStore2D, FLAG_ASLEEP};
use crate::types::BodyKind2D;

#[derive(Default)]
pub struct IslandSolver2D {
    parent: Vec<u32>,
    rank: Vec<u8>,
    ok: Vec<bool>,
    has_dyn: Vec<bool>,
}

impl IslandSolver2D {
    fn find(&mut self, mut x: u32) -> u32 {
        while self.parent[x as usize] != x {
            let p = self.parent[x as usize];
            self.parent[x as usize] = self.parent[p as usize];
            x = p;
        }
        x
    }

    fn union(&mut self, a: u32, b: u32) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra == rb { return; }
        if self.rank[ra as usize] < self.rank[rb as usize] { self.parent[ra as usize] = rb; }
        else if self.rank[ra as usize] > self.rank[rb as usize] { self.parent[rb as usize] = ra; }
        else if ra < rb {
            self.parent[rb as usize] = ra;
            self.rank[ra as usize] = self.rank[ra as usize].saturating_add(1);
        } else {
            self.parent[ra as usize] = rb;
            self.rank[rb as usize] = self.rank[rb as usize].saturating_add(1);
        }
    }

    pub fn update_sleeping(
        &mut self,
        bodies: &mut BodyStore2D,
        edges: &[(u32, u32)],
        dt: f32,
        lin_t: f32,
        ang_t: f32,
        sleep_time: f32,
    ) {
        let n = bodies.len();
        self.parent.clear();
        self.rank.clear();
        self.ok.clear();
        self.has_dyn.clear();
        for i in 0..n {
            self.parent.push(i as u32);
            self.rank.push(0);
            self.ok.push(true);
            self.has_dyn.push(false);
        }
        for &(a, b) in edges {
            if bodies.alive[a as usize]
                && bodies.alive[b as usize]
                && bodies.is_dynamic(a as usize)
                && bodies.is_dynamic(b as usize)
            {
                self.union(a, b);
            }
        }
        let lin2 = lin_t * lin_t;
        for i in 0..n {
            if !bodies.alive[i] || bodies.kind[i] != BodyKind2D::Dynamic as u8 {
                bodies.island[i] = u32::MAX;
                continue;
            }
            let r = self.find(i as u32) as usize;
            bodies.island[i] = r as u32;
            self.has_dyn[r] = true;
            if (bodies.flags[i] & FLAG_ASLEEP) != 0 {
                continue;
            }
            let v2 = bodies.vx[i] * bodies.vx[i] + bodies.vy[i] * bodies.vy[i];
            if bodies.allow_sleep[i] && v2 <= lin2 && bodies.w[i].abs() <= ang_t {
                bodies.sleep_timer[i] += dt;
            } else {
                bodies.sleep_timer[i] = 0.0;
            }
            if bodies.sleep_timer[i] < sleep_time {
                self.ok[r] = false;
            }
        }
        for i in 0..n {
            if !bodies.alive[i] || bodies.kind[i] != BodyKind2D::Dynamic as u8 {
                continue;
            }
            let r = bodies.island[i] as usize;
            if r < n && self.has_dyn[r] && self.ok[r] {
                bodies.sleep(i);
            }
        }
    }
}
