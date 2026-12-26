//! Position-based (XPBD) ropes and cloth with world collision, wind, pinning, and tearing.

use crate::types::{BodyId, QueryFilter};
use crate::world::World;
use aero_math::Vec3;

/// Distance constraint between two particles with optional compliance and tear strain limit.
#[derive(Clone, Copy, Debug)]
pub struct DistanceLink {
    pub a: usize,
    pub b: usize,
    pub rest_length: f32,
    pub compliance: f32,
    /// Breaks when `current_length / rest_length > tear_ratio` (`0` = unbreakable).
    pub tear_ratio: f32,
    pub torn: bool,
}

/// Optional pin anchoring a particle to either a fixed world point or a rigid body offset.
#[derive(Clone, Copy, Debug)]
pub struct ParticlePin {
    pub particle: usize,
    pub body: BodyId,
    pub local_offset: Vec3,
}

/// Simulated rope or cloth particle mesh using XPBD distance constraints.
#[derive(Clone, Debug)]
pub struct PbdSystem {
    pub positions: Vec<Vec3>,
    pub prev_positions: Vec<Vec3>,
    pub velocities: Vec<Vec3>,
    pub inv_mass: Vec<f32>,
    pub links: Vec<DistanceLink>,
    pub pins: Vec<ParticlePin>,
    pub particle_radius: f32,
    pub damping: f32,
    pub gravity: Vec3,
    pub wind: Vec3,
    pub wind_drag: f32,
    pub iterations: usize,
    pub filter: QueryFilter,
}

impl PbdSystem {
    /// Builds a dangling or anchored rope with `segments + 1` particles.
    pub fn rope(start: Vec3, end: Vec3, segments: usize, mass_per_node: f32, tear_ratio: f32) -> Self {
        let segs = segments.max(1);
        let count = segs + 1;
        let inv_m = if mass_per_node > 1e-6 { 1.0 / mass_per_node } else { 1.0 };
        let mut positions = Vec::with_capacity(count);
        let mut links = Vec::with_capacity(segs * 2);
        for i in 0..count {
            let t = i as f32 / segs as f32;
            positions.push(start.lerp(end, t));
        }
        for i in 0..segs {
            let rest = (positions[i + 1] - positions[i]).length().max(1e-4);
            links.push(DistanceLink {
                a: i, b: i + 1, rest_length: rest, compliance: 0.0, tear_ratio, torn: false,
            });
        }
        // Soft bending links keep the rope curved naturally.
        for i in 0..segs.saturating_sub(1) {
            let rest = (positions[i + 2] - positions[i]).length().max(1e-4);
            links.push(DistanceLink {
                a: i, b: i + 2, rest_length: rest, compliance: 0.005, tear_ratio: 0.0, torn: false,
            });
        }
        Self {
            prev_positions: positions.clone(),
            positions,
            velocities: vec![Vec3::ZERO; count],
            inv_mass: vec![inv_m; count],
            links,
            pins: Vec::new(),
            particle_radius: 0.05,
            damping: 0.99,
            gravity: Vec3::new(0.0, -9.81, 0.0),
            wind: Vec3::ZERO,
            wind_drag: 0.5,
            iterations: 8,
            filter: QueryFilter::default(),
        }
    }

    /// Builds a rectangular cloth grid with structural, shear, and bending constraints.
    pub fn cloth(
        origin: Vec3, right: Vec3, down: Vec3,
        cols: usize, rows: usize, spacing: f32,
        node_mass: f32, tear_ratio: f32,
    ) -> Self {
        let (cols, rows) = (cols.max(2), rows.max(2));
        let count = cols * rows;
        let inv_m = if node_mass > 1e-6 { 1.0 / node_mass } else { 1.0 };
        let mut positions = Vec::with_capacity(count);
        for r in 0..rows {
            for c in 0..cols {
                positions.push(origin + right * (c as f32 * spacing) + down * (r as f32 * spacing));
            }
        }
        let mut links = Vec::with_capacity(count * 5);
        let idx = |c: usize, r: usize| r * cols + c;
        let mut add = |a: usize, b: usize, comp: f32, tr: f32| {
            let rest = (positions[b] - positions[a]).length().max(1e-4);
            links.push(DistanceLink {
                a, b, rest_length: rest, compliance: comp, tear_ratio: tr, torn: false,
            });
        };
        for r in 0..rows {
            for c in 0..cols {
                if c + 1 < cols { add(idx(c, r), idx(c + 1, r), 0.0, tear_ratio); }
                if r + 1 < rows { add(idx(c, r), idx(c, r + 1), 0.0, tear_ratio); }
                if c + 1 < cols && r + 1 < rows {
                    add(idx(c, r), idx(c + 1, r + 1), 0.001, tear_ratio);
                    add(idx(c + 1, r), idx(c, r + 1), 0.001, tear_ratio);
                }
                if c + 2 < cols { add(idx(c, r), idx(c + 2, r), 0.01, 0.0); }
                if r + 2 < rows { add(idx(c, r), idx(c, r + 2), 0.01, 0.0); }
            }
        }
        Self {
            prev_positions: positions.clone(),
            positions,
            velocities: vec![Vec3::ZERO; count],
            inv_mass: vec![inv_m; count],
            links,
            pins: Vec::new(),
            particle_radius: (spacing * 0.25).max(0.02),
            damping: 0.99,
            gravity: Vec3::new(0.0, -9.81, 0.0),
            wind: Vec3::ZERO,
            wind_drag: 1.5,
            iterations: 8,
            filter: QueryFilter::default(),
        }
    }

    /// Fixes particle `idx` immovably in world space.
    pub fn pin_world(&mut self, idx: usize) {
        if idx < self.inv_mass.len() {
            self.inv_mass[idx] = 0.0;
            self.velocities[idx] = Vec3::ZERO;
        }
    }

    /// Anchors particle `idx` to a dynamic or kinematic body's local point.
    pub fn pin_to_body(&mut self, idx: usize, body: BodyId, local_offset: Vec3) {
        if idx < self.inv_mass.len() {
            self.inv_mass[idx] = 0.0;
            self.pins.push(ParticlePin { particle: idx, body, local_offset });
        }
    }

    /// Advances XPBD constraints, tearing, wind, and world collisions by `dt`.
    pub fn step(&mut self, world: &World, dt: f32, time: f32) {
        self.step_with_capsules(world, dt, time, &[]);
    }

    /// Advances XPBD constraints including collision against dynamic walker capsules `(a, b, r)`.
    pub fn step_with_capsules(
        &mut self,
        world: &World,
        dt: f32,
        time: f32,
        capsules: &[(Vec3, Vec3, f32)],
    ) {
        if dt <= 0.0 || !dt.is_finite() {
            return;
        }
        let n = self.positions.len();
        // Update body-anchored pins first.
        for pin in &self.pins {
            if let (Some(bp), Some(br)) = (world.position(pin.body), world.rotation(pin.body)) {
                self.positions[pin.particle] = bp + br * pin.local_offset;
                self.prev_positions[pin.particle] = self.positions[pin.particle];
                self.velocities[pin.particle] = Vec3::ZERO;
            }
        }
        // Predict positions under gravity + turbulent wind flutter.
        let wind_len = self.wind.length();
        let wind_side = if wind_len > 1e-4 {
            let wd = self.wind / wind_len;
            wd.cross(Vec3::Y).normalize_or(Vec3::X)
        } else {
            Vec3::X
        };
        for i in 0..n {
            if self.inv_mass[i] <= 0.0 { continue; }
            let gust = if wind_len > 1e-4 {
                let phase = time * 4.5 + i as f32 * 0.61;
                let flutter = wind_side * (0.22 * wind_len * aero_math::sin(phase * 1.37));
                self.wind * (1.0 + 0.35 * aero_math::sin(phase)) + flutter
            } else {
                Vec3::ZERO
            };
            let wind_acc = (gust - self.velocities[i]) * (self.wind_drag * self.inv_mass[i]).min(8.0);
            self.velocities[i] += (self.gravity + wind_acc) * dt;
            self.velocities[i] *= self.damping;
            self.prev_positions[i] = self.positions[i];
            self.positions[i] += self.velocities[i] * dt;
        }

        let inv_dt2 = 1.0 / (dt * dt);
        for _ in 0..self.iterations.max(1) {
            for l in &mut self.links {
                if l.torn { continue; }
                let (pa, pb) = (self.positions[l.a], self.positions[l.b]);
                let delta = pb - pa;
                let dist = delta.length();
                if dist < 1e-7 { continue; }
                if l.tear_ratio > 0.0 && dist > l.rest_length * l.tear_ratio {
                    l.torn = true;
                    continue;
                }
                let wa = self.inv_mass[l.a];
                let wb = self.inv_mass[l.b];
                let alpha = l.compliance * inv_dt2;
                let w_sum = wa + wb + alpha;
                if w_sum < 1e-10 { continue; }
                let c = dist - l.rest_length;
                let corr = delta * (c / (dist * w_sum));
                if wa > 0.0 { self.positions[l.a] += corr * wa; }
                if wb > 0.0 { self.positions[l.b] -= corr * wb; }
            }
            // Project particles outside world geometry and walker capsules.
            for i in 0..n {
                if self.inv_mass[i] <= 0.0 { continue; }
                let mut p = self.positions[i];
                if let Some(hit) = world.closest_point(p, self.particle_radius, &self.filter) {
                    if hit.distance < self.particle_radius {
                        p += hit.normal * (self.particle_radius - hit.distance);
                    }
                }
                for &(ca, cb, cr) in capsules {
                    let ab = cb - ca;
                    let ab2 = ab.length_squared();
                    let t = if ab2 > 1e-8 { ((p - ca).dot(ab) / ab2).clamp(0.0, 1.0) } else { 0.0 };
                    let closest = ca + ab * t;
                    let d = p - closest;
                    let dist = d.length();
                    let min_d = cr + self.particle_radius;
                    if dist < min_d {
                        let nrm = if dist > 1e-5 { d / dist } else { Vec3::X };
                        p = closest + nrm * min_d;
                    }
                }
                self.positions[i] = p;
            }
        }

        // Update velocities from position change, with quiet damping so hanging ropes settle.
        let inv_dt = 1.0 / dt;
        let quiet_wind = wind_len < 1e-3;
        let mut max_v2 = 0.0f32;
        for i in 0..n {
            if self.inv_mass[i] <= 0.0 { continue; }
            let v = (self.positions[i] - self.prev_positions[i]) * inv_dt;
            let v = if quiet_wind { v * 0.96 } else { v };
            self.velocities[i] = v;
            let l2 = v.length_squared();
            if l2 > max_v2 { max_v2 = l2; }
        }
        if quiet_wind && max_v2 < 0.04 * 0.04 {
            for i in 0..n {
                if self.inv_mass[i] > 0.0 {
                    self.velocities[i] = Vec3::ZERO;
                    self.prev_positions[i] = self.positions[i];
                }
            }
        }
    }

    /// Total unstretched length along sequential rope particles `0..n-1`.
    pub fn total_rope_length(&self) -> f32 {
        let mut sum = 0.0f32;
        for l in &self.links {
            if l.b == l.a + 1 && !l.torn {
                sum += l.rest_length;
            }
        }
        sum
    }

    pub fn torn_count(&self) -> usize {
        self.links.iter().filter(|l| l.torn).count()
    }
}
