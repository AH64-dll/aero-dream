//! XPBD tetrahedral soft bodies (cushion, jelly, tyre, balloon) with volume & shape matching.

use crate::shape::Shape;
use crate::types::QueryFilter;
use crate::world::World;
use aero_math::{Aabb, Vec3, TAU};

/// Archetype of a deformable soft body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SoftKind {
    Cushion = 0,
    Jelly = 1,
    Tyre = 2,
    Balloon = 3,
}

impl SoftKind {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Jelly,
            2 => Self::Tyre,
            3 => Self::Balloon,
            _ => Self::Cushion,
        }
    }
}

/// One tetrahedron cell inside a `SoftBody`.
#[derive(Clone, Copy, Debug)]
pub struct TetCell {
    pub v: [usize; 4],
    pub rest_volume: f32,
}

/// Deformable tetrahedral soft body driven by XPBD edge, volume, and cheap shape-matching constraints.
#[derive(Clone, Debug)]
pub struct SoftBody {
    pub kind: SoftKind,
    pub positions: Vec<Vec3>,
    pub prev_positions: Vec<Vec3>,
    pub velocities: Vec<Vec3>,
    pub inv_mass: Vec<f32>,
    /// Rest offsets relative to centroid (for cheap shape-matching stabilization).
    pub rest_offsets: Vec<Vec3>,
    pub edges: Vec<(usize, usize, f32)>,
    pub tets: Vec<TetCell>,
    pub edge_compliance: f32,
    pub volume_compliance: f32,
    pub shape_stiffness: f32,
    pub gravity: Vec3,
    pub gravity_scale: f32,
    pub wind: Vec3,
    pub damping: f32,
    pub iterations: usize,
    pub particle_radius: f32,
    pub filter: QueryFilter,
}

impl SoftBody {
    /// Builds a deformable soft cube split into 5 tetrahedra.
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
        let (tets, edges) = build_tets_and_edges(&positions, &tet_idx);
        let rest_offsets = positions.iter().map(|p| *p - center).collect();
        Self {
            kind: SoftKind::Jelly,
            prev_positions: positions.clone(),
            positions,
            velocities: vec![Vec3::ZERO; 8],
            inv_mass: vec![inv_m; 8],
            rest_offsets,
            edges,
            tets,
            edge_compliance: 0.002,
            volume_compliance: 0.0,
            shape_stiffness: 0.05,
            gravity: Vec3::new(0.0, -9.81, 0.0),
            gravity_scale: 1.0,
            wind: Vec3::ZERO,
            damping: 0.99,
            iterations: 6,
            particle_radius: 0.04,
            filter: QueryFilter::default(),
        }
    }

    /// Squishy rectangular cushion/pillow that flattens slightly when dropped.
    pub fn cushion(center: Vec3, half: Vec3, total_mass: f32) -> Self {
        let mut sb = Self::cube(center, half, total_mass);
        sb.kind = SoftKind::Cushion;
        sb.edge_compliance = 0.006;
        sb.volume_compliance = 0.001;
        sb.shape_stiffness = 0.04;
        sb.damping = 0.97;
        sb.iterations = 6;
        sb
    }

    /// Wobbly high-volume-preservation ball of jelly (octahedral+cube cage).
    pub fn jelly(center: Vec3, radius: f32, total_mass: f32) -> Self {
        let h = radius * 0.72;
        let mut sb = Self::cube(center, Vec3::splat(h), total_mass);
        sb.kind = SoftKind::Jelly;
        sb.edge_compliance = 0.012;
        sb.volume_compliance = 0.0;
        sb.shape_stiffness = 0.06;
        sb.damping = 0.992;
        sb.iterations = 6;
        sb.particle_radius = (radius * 0.12).max(0.03);
        sb
    }

    /// Deformable rubber tyre built from a ring of 12 particles + cross-bracing.
    pub fn tyre(center: Vec3, major_r: f32, minor_r: f32, total_mass: f32) -> Self {
        let segs = 12usize;
        let mut positions = Vec::with_capacity(segs * 2);
        let mut rest_offsets = Vec::with_capacity(segs * 2);
        for side in [-1.0f32, 1.0f32] {
            for i in 0..segs {
                let a = i as f32 / segs as f32 * TAU;
                let (s, c) = aero_math::sin_cos(a);
                let off = Vec3::new(c * major_r, s * major_r, side * minor_r);
                rest_offsets.push(off);
                positions.push(center + off);
            }
        }
        let mut edges = Vec::new();
        let mut add = |a: usize, b: usize| {
            let (i, j) = if a < b { (a, b) } else { (b, a) };
            if !edges.iter().any(|&(ea, eb, _)| ea == i && eb == j) {
                let rest = (positions[j] - positions[i]).length().max(1e-4);
                edges.push((i, j, rest));
            }
        };
        for i in 0..segs {
            let n = (i + 1) % segs;
            let opp = (i + segs / 2) % segs;
            let qtr = (i + 3) % segs;
            add(i, n);
            add(i + segs, n + segs);
            add(i, i + segs);
            add(i, n + segs);
            add(i, opp);
            add(i + segs, opp + segs);
            add(i, qtr);
            add(i + segs, qtr + segs);
        }
        let count = positions.len();
        let inv_m = count as f32 / total_mass.max(0.05);
        Self {
            kind: SoftKind::Tyre,
            prev_positions: positions.clone(),
            positions,
            velocities: vec![Vec3::ZERO; count],
            inv_mass: vec![inv_m; count],
            rest_offsets,
            edges,
            tets: Vec::new(),
            edge_compliance: 0.0012,
            volume_compliance: 0.0,
            shape_stiffness: 0.08,
            gravity: Vec3::new(0.0, -9.81, 0.0),
            gravity_scale: 1.0,
            wind: Vec3::ZERO,
            damping: 0.985,
            iterations: 6,
            particle_radius: (minor_r * 0.45).max(0.04),
            filter: QueryFilter::default(),
        }
    }

    /// Buoyant pressurized balloon that gently rises and sways in the wind.
    pub fn balloon(center: Vec3, radius: f32, total_mass: f32) -> Self {
        let mut sb = Self::jelly(center, radius, total_mass);
        sb.kind = SoftKind::Balloon;
        sb.gravity_scale = -0.32;
        sb.edge_compliance = 0.004;
        sb.volume_compliance = 0.0;
        sb.shape_stiffness = 0.05;
        sb.damping = 0.98;
        sb.iterations = 5;
        sb
    }

    pub fn step(&mut self, world: &World, dt: f32) {
        self.step_with_wind(world, dt, 0.0, &[]);
    }

    /// Advances soft body with wind sway and broadphase-gated world/capsule collisions.
    pub fn step_with_wind(
        &mut self,
        world: &World,
        dt: f32,
        time: f32,
        capsules: &[(Vec3, Vec3, f32)],
    ) {
        if dt <= 0.0 || !dt.is_finite() { return; }
        let n = self.positions.len();
        if n == 0 { return; }
        let g = self.gravity * self.gravity_scale;
        let wind = self.wind;
        let has_wind = wind.length_squared() > 1e-6;
        let rad = self.particle_radius;
        let mut bb_min = Vec3::splat(f32::MAX);
        let mut bb_max = Vec3::splat(-f32::MAX);
        for i in 0..n {
            if self.inv_mass[i] <= 0.0 { continue; }
            let mut acc = g;
            if has_wind {
                let sway = if self.kind == SoftKind::Balloon { 0.8 } else { 0.15 };
                let gust = 1.0 + 0.35 * aero_math::sin(time * 2.7 + i as f32 * 0.43);
                acc += (wind * gust - self.velocities[i]) * (sway * self.inv_mass[i]).min(3.0);
            }
            self.velocities[i] = (self.velocities[i] + acc * dt) * self.damping;
            self.prev_positions[i] = self.positions[i];
            let p = self.positions[i] + self.velocities[i] * dt;
            self.positions[i] = p;
            bb_min = bb_min.min(p);
            bb_max = bb_max.max(p);
        }
        // Broadphase once per tick.
        let sys_box = Aabb { min: bb_min - Vec3::splat(rad + 0.06), max: bb_max + Vec3::splat(rad + 0.06) };
        let mut floor_y: Option<f32> = None;
        let mut near_other = false;
        let mut overlap = Vec::new();
        world.overlap_aabb(&sys_box, &self.filter, &mut overlap);
        for bid in overlap {
            let bi = bid.index as usize;
            if !world.bodies.alive.get(bi).copied().unwrap_or(false) || world.bodies.is_sensor(bi) {
                continue;
            }
            if let Some(Shape::Box { half }) = world.shape(world.bodies.shape[bi]) {
                let br = world.bodies.rot(bi);
                if half.x > 10.0 && half.z > 10.0 && br.w.abs() > 0.999 {
                    let top = world.bodies.pos(bi).y + half.y;
                    floor_y = Some(floor_y.map_or(top, |f| f.max(top)));
                    continue;
                }
            }
            near_other = true;
        }
        let has_caps = capsules.iter().any(|&(ca, cb, cr)| {
            sys_box.overlaps(&Aabb { min: ca.min(cb) - Vec3::splat(cr + rad), max: ca.max(cb) + Vec3::splat(cr + rad) })
        });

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
                let grads = [
                    (p3 - p1).cross(p2 - p1) * (1.0 / 6.0),
                    (p2 - p0).cross(p3 - p0) * (1.0 / 6.0),
                    (p3 - p0).cross(p1 - p0) * (1.0 / 6.0),
                    (p1 - p0).cross(p2 - p0) * (1.0 / 6.0),
                ];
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
            // Floor, capsule, and world collisions.
            for i in 0..n {
                if self.inv_mass[i] <= 0.0 { continue; }
                let mut p = self.positions[i];
                if let Some(fy) = floor_y {
                    if p.y < fy + rad { p.y = fy + rad; }
                }
                if has_caps {
                    for &(ca, cb, cr) in capsules {
                        let ab = cb - ca;
                        let ab2 = ab.length_squared();
                        let t = if ab2 > 1e-8 { ((p - ca).dot(ab) / ab2).clamp(0.0, 1.0) } else { 0.0 };
                        let cl = ca + ab * t;
                        let d = p - cl;
                        let d2 = d.length_squared();
                        let min_d = cr + rad;
                        if d2 < min_d * min_d {
                            let dist = d2.sqrt();
                            p = cl + (if dist > 1e-5 { d / dist } else { Vec3::X }) * min_d;
                        }
                    }
                }
                if near_other {
                    if let Some(hit) = world.closest_point(p, rad, &self.filter) {
                        if hit.distance < rad {
                            p += hit.normal * (rad - hit.distance);
                        }
                    }
                }
                self.positions[i] = p;
            }
        }
        // Subtle cheap shape-matching damping for tyre/jelly/cushion so nothing ever inverts.
        if self.shape_stiffness > 0.0 && self.rest_offsets.len() == n {
            let c = self.center();
            let k = self.shape_stiffness;
            for i in 0..n {
                if self.inv_mass[i] <= 0.0 { continue; }
                let cur = self.positions[i] - c;
                let rest_len = self.rest_offsets[i].length();
                let cur_len = cur.length();
                if rest_len > 1e-4 && cur_len > 1e-4 {
                    let target_len = cur_len + (rest_len - cur_len) * k;
                    self.positions[i] = c + cur * (target_len / cur_len);
                }
            }
        }
        // Gentle ceiling clamp for balloons so they bob around ~12 m instead of vanishing.
        if self.kind == SoftKind::Balloon {
            let c = self.center();
            if c.y > 14.0 {
                let down = c.y - 14.0;
                for i in 0..n {
                    self.positions[i].y -= down * 0.25;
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

fn build_tets_and_edges(positions: &[Vec3], tet_idx: &[[usize; 4]]) -> (Vec<TetCell>, Vec<(usize, usize, f32)>) {
    let mut tets = Vec::with_capacity(tet_idx.len());
    for &(mut v) in tet_idx {
        let mut vol = tet_signed_volume(positions[v[0]], positions[v[1]], positions[v[2]], positions[v[3]]);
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
    (tets, edges)
}

fn tet_signed_volume(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3) -> f32 {
    (p1 - p0).cross(p2 - p0).dot(p3 - p0) / 6.0
}
