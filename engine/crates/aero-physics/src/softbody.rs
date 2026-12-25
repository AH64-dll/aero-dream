//! XPBD tetrahedral soft body with distance, volume preservation, and world collisions.

use crate::types::QueryFilter;
use crate::world::World;
use aero_math::Vec3;

/// One tetrahedron cell inside a `SoftBody`.
#[derive(Clone, Copy, Debug)]
pub struct TetCell {
    pub v: [usize; 4],
    pub rest_volume: f32,
}

/// Deformable tetrahedral soft body driven by XPBD edge and volume constraints.
#[derive(Clone, Debug)]
pub struct SoftBody {
    pub positions: Vec<Vec3>,
    pub prev_positions: Vec<Vec3>,
    pub velocities: Vec<Vec3>,
    pub inv_mass: Vec<f32>,
    pub edges: Vec<(usize, usize, f32)>,
    pub tets: Vec<TetCell>,
    pub edge_compliance: f32,
    pub volume_compliance: f32,
    pub gravity: Vec3,
    pub damping: f32,
    pub iterations: usize,
    pub filter: QueryFilter,
}

impl SoftBody {
    /// Builds a deformable soft cube split into 5 tetrahedra per grid cell.
    pub fn cube(center: Vec3, half: Vec3, total_mass: f32) -> Self {
        let mut positions = Vec::with_capacity(8);
        for sz in [-half.z, half.z] {
            for sy in [-half.y, half.y] {
                for sx in [-half.x, half.x] {
                    positions.push(center + Vec3::new(sx, sy, sz));
                }
            }
        }
        let inv_m = 8.0 / total_mass.max(0.01);
        let tet_idx = [
            [0, 1, 3, 5], [0, 3, 2, 6], [0, 5, 4, 6], [3, 5, 6, 7], [0, 3, 5, 6],
        ];
        let mut tets = Vec::with_capacity(5);
        for mut v in tet_idx {
            let mut vol = tet_signed_volume(
                positions[v[0]], positions[v[1]], positions[v[2]], positions[v[3]],
            );
            if vol < 0.0 {
                v.swap(1, 2);
                vol = -vol;
            }
            tets.push(TetCell { v, rest_volume: vol.max(1e-6) });
        }
        let mut edges = Vec::new();
        for t in &tets {
            for a in 0..4 {
                for b in (a + 1)..4 {
                    let (i, j) = if t.v[a] < t.v[b] { (t.v[a], t.v[b]) } else { (t.v[b], t.v[a]) };
                    if !edges.iter().any(|&(ea, eb, _)| ea == i && eb == j) {
                        edges.push((i, j, (positions[j] - positions[i]).length().max(1e-4)));
                    }
                }
            }
        }
        Self {
            prev_positions: positions.clone(),
            positions,
            velocities: vec![Vec3::ZERO; 8],
            inv_mass: vec![inv_m; 8],
            edges,
            tets,
            edge_compliance: 0.002,
            volume_compliance: 0.0,
            gravity: Vec3::new(0.0, -9.81, 0.0),
            damping: 0.99,
            iterations: 8,
            filter: QueryFilter::default(),
        }
    }

    pub fn step(&mut self, world: &World, dt: f32) {
        if dt <= 0.0 || !dt.is_finite() { return; }
        let n = self.positions.len();
        for i in 0..n {
            if self.inv_mass[i] <= 0.0 { continue; }
            self.velocities[i] = (self.velocities[i] + self.gravity * dt) * self.damping;
            self.prev_positions[i] = self.positions[i];
            self.positions[i] += self.velocities[i] * dt;
        }
        let inv_dt2 = 1.0 / (dt * dt);
        for _ in 0..self.iterations.max(1) {
            for &(a, b, rest) in &self.edges {
                let d = self.positions[b] - self.positions[a];
                let len = d.length();
                if len < 1e-7 { continue; }
                let (wa, wb) = (self.inv_mass[a], self.inv_mass[b]);
                let w = wa + wb + self.edge_compliance * inv_dt2;
                if w < 1e-10 { continue; }
                let corr = d * ((len - rest) / (len * w));
                if wa > 0.0 { self.positions[a] += corr * wa; }
                if wb > 0.0 { self.positions[b] -= corr * wb; }
            }
            for t in &self.tets {
                let (p0, p1, p2, p3) = (
                    self.positions[t.v[0]], self.positions[t.v[1]],
                    self.positions[t.v[2]], self.positions[t.v[3]],
                );
                let g0 = (p3 - p1).cross(p2 - p1) * (1.0 / 6.0);
                let g1 = (p2 - p0).cross(p3 - p0) * (1.0 / 6.0);
                let g2 = (p3 - p0).cross(p1 - p0) * (1.0 / 6.0);
                let g3 = (p1 - p0).cross(p2 - p0) * (1.0 / 6.0);
                let grads = [g0, g1, g2, g3];
                let mut sum = self.volume_compliance * inv_dt2;
                for k in 0..4 {
                    sum += self.inv_mass[t.v[k]] * grads[k].length_squared();
                }
                if sum < 1e-10 { continue; }
                let c = tet_signed_volume(p0, p1, p2, p3) - t.rest_volume;
                let s = -c / sum;
                for k in 0..4 {
                    let wi = self.inv_mass[t.v[k]];
                    if wi > 0.0 {
                        self.positions[t.v[k]] += grads[k] * (s * wi);
                    }
                }
            }
            for i in 0..n {
                if self.inv_mass[i] <= 0.0 { continue; }
                if let Some(hit) = world.closest_point(self.positions[i], 0.02, &self.filter) {
                    if hit.distance < 0.02 {
                        self.positions[i] += hit.normal * (0.02 - hit.distance);
                    }
                }
            }
        }
        let inv_dt = 1.0 / dt;
        for i in 0..n {
            if self.inv_mass[i] <= 0.0 { continue; }
            self.velocities[i] = (self.positions[i] - self.prev_positions[i]) * inv_dt;
        }
    }

    pub fn center(&self) -> Vec3 {
        let mut c = Vec3::ZERO;
        for &p in &self.positions { c += p; }
        if self.positions.is_empty() { c } else { c / self.positions.len() as f32 }
    }
}

fn tet_signed_volume(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3) -> f32 {
    (p1 - p0).cross(p2 - p0).dot(p3 - p0) / 6.0
}
