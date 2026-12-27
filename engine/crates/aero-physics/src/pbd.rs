//! Position-based (XPBD) ropes and cloth with broadphase-gated collision, wind waves, pinning, and tearing.

use crate::shape::Shape;
use crate::types::{BodyId, QueryFilter};
use crate::world::World;
use aero_math::{Aabb, Quat, Vec3};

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
    /// Grid dimensions for cloth (`0, 0` for ropes). Used for traveling flag waves and tearing.
    pub cols: u16,
    pub rows: u16,
    /// Cached link indices per quad cell? No: caller inspects `links` directly for zero overhead.
    pub filter: QueryFilter,
}

#[derive(Clone, Copy)]
struct FastBox {
    pos: Vec3,
    inv_rot: Quat,
    rot: Quat,
    half: Vec3,
}

#[derive(Clone, Copy)]
struct FastSphere {
    pos: Vec3,
    radius: f32,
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
            iterations: 6,
            cols: 0,
            rows: 0,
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
                if c + 2 < cols { add(idx(c, r), idx(c + 2, r), 0.015, 0.0); }
                if r + 2 < rows { add(idx(c, r), idx(c, r + 2), 0.015, 0.0); }
            }
        }
        Self {
            prev_positions: positions.clone(),
            positions,
            velocities: vec![Vec3::ZERO; count],
            inv_mass: vec![inv_m; count],
            links,
            pins: Vec::new(),
            particle_radius: (spacing * 0.2).max(0.015),
            damping: 0.99,
            gravity: Vec3::new(0.0, -9.81, 0.0),
            wind: Vec3::ZERO,
            wind_drag: 1.5,
            iterations: if count > 160 { 2 } else { 4 },
            cols: cols as u16,
            rows: rows as u16,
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

    /// Takes everything along if particle `idx` is put somewhere else at once, instead of dragging it through the world.
    pub fn carry_to(&mut self, idx: usize, pos: Vec3) {
        let Some(way) = self.positions.get(idx).map(|p| pos - *p).filter(|w| w.is_finite() && w.length_squared() > 1.0) else { return };
        for p in self.positions.iter_mut().chain(&mut self.prev_positions) {
            *p += way;
        }
    }

    /// Moves a pinned particle to `pos` (used for capes following animated shoulders).
    pub fn pin_world_at(&mut self, idx: usize, pos: Vec3) {
        if idx < self.positions.len() {
            self.inv_mass[idx] = 0.0;
            self.positions[idx] = pos;
            self.prev_positions[idx] = pos;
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

    /// Cuts every link passing near `center` within `radius`. Returns newly torn link count.
    pub fn cut_sphere(&mut self, center: Vec3, radius: f32) -> usize {
        let r2 = radius.max(0.01) * radius.max(0.01);
        let pos = &self.positions;
        let mut torn_now = 0usize;
        for l in &mut self.links {
            if l.torn { continue; }
            let a = pos[l.a];
            let b = pos[l.b];
            let ab = b - a;
            let ab2 = ab.length_squared();
            let t = if ab2 > 1e-8 { ((center - a).dot(ab) / ab2).clamp(0.0, 1.0) } else { 0.0 };
            let closest = a + ab * t;
            if (closest - center).length_squared() <= r2 {
                l.torn = true;
                torn_now += 1;
            }
        }
        torn_now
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
        if n == 0 {
            return;
        }
        // Update body-anchored pins first.
        for pin in &self.pins {
            if let (Some(bp), Some(br)) = (world.position(pin.body), world.rotation(pin.body)) {
                let p = bp + br * pin.local_offset;
                self.positions[pin.particle] = p;
                self.prev_positions[pin.particle] = p;
                self.velocities[pin.particle] = Vec3::ZERO;
            }
        }
        // Predict positions under gravity + traveling turbulent wind waves.
        let wind = self.wind;
        let wind_len = wind.length();
        let has_wind = wind_len > 1e-4;
        let wind_side = if has_wind {
            (wind / wind_len).cross(Vec3::Y).normalize_or(Vec3::X)
        } else {
            Vec3::X
        };
        let wind_dir = if has_wind { wind / wind_len } else { Vec3::X };
        let origin = self.positions[0];
        let rad = self.particle_radius;
        let damp = self.damping;
        let g = self.gravity;
        let drag = self.wind_drag;

        let mut bb_min = Vec3::splat(f32::MAX);
        let mut bb_max = Vec3::splat(-f32::MAX);
        {
            let pos = &mut self.positions[..n];
            let prev = &mut self.prev_positions[..n];
            let vel = &mut self.velocities[..n];
            let inv_m = &self.inv_mass[..n];
            for i in 0..n {
                let p = pos[i];
                if inv_m[i] > 0.0 {
                    let mut v = vel[i];
                    let acc = if has_wind {
                        // Traveling wave down the wind direction produces crisp photographic S-ripples.
                        let phase = (origin.x * 1.7 + origin.z * 2.3) * 0.65;
                        let dist_from_pin = (p - origin).dot(wind_dir).abs();
                        let across = p.y - origin.y;
                        let pin_fade = (dist_from_pin * 1.6).clamp(0.0, 1.0);
                        let w1 = aero_math::sin(time * 6.8 - dist_from_pin * 4.2 + across * 1.2 + phase);
                        let w2 = aero_math::sin(time * 11.4 - dist_from_pin * 7.8 - across * 1.9 + phase * 1.3);
                        let w3 = aero_math::sin(time * 4.1 - dist_from_pin * 2.3 + across * 0.5 - phase * 0.7);
                        let gust = wind * (1.0 + 0.25 * w1 + 0.14 * w2);
                        let flutter = wind_side * (wind_len * pin_fade * (0.58 * w1 + 0.30 * w2 + 0.18 * w3));
                        let lift = Vec3::Y * (wind_len * pin_fade * (0.14 * w2 + 0.07 * w1));
                        let k = (drag * inv_m[i]).min(6.0);
                        g + (gust + flutter + lift - v) * k
                    } else {
                        g
                    };
                    v = (v + acc * dt) * damp;
                    let max_spd = 14.0f32;
                    let v2 = v.length_squared();
                    if v2 > max_spd * max_spd {
                        v = v * (max_spd / v2.sqrt());
                    }
                    prev[i] = p;
                    let np = p + v * dt;
                    pos[i] = np;
                    vel[i] = v;
                    bb_min = bb_min.min(np);
                    bb_max = bb_max.max(np);
                } else {
                    bb_min = bb_min.min(p);
                    bb_max = bb_max.max(p);
                }
            }
        }
        let sys_box = Aabb { min: bb_min - Vec3::splat(rad + 0.05), max: bb_max + Vec3::splat(rad + 0.05) };

        // Broadphase ONCE per tick using stack storage (zero heap allocations on hot path).
        let mut near_boxes = [FastBox {
            pos: Vec3::ZERO, inv_rot: Quat::IDENTITY, rot: Quat::IDENTITY, half: Vec3::ZERO,
        }; 8];
        let mut near_box_len = 0usize;
        let mut near_spheres = [FastSphere { pos: Vec3::ZERO, radius: 0.0 }; 8];
        let mut near_sphere_len = 0usize;
        let mut near_other = false;
        let mut floor_y: Option<f32> = None;
        let mut overlap = Vec::new();
        world.overlap_aabb(&sys_box, &self.filter, &mut overlap);
        for bid in overlap {
            let bi = bid.index as usize;
            if !world.bodies.alive.get(bi).copied().unwrap_or(false) { continue; }
            if world.bodies.is_sensor(bi) { continue; }
            let Some(shape) = world.shape(world.bodies.shape[bi]) else { continue };
            let bp = world.bodies.pos(bi);
            let br = world.bodies.rot(bi);
            match shape {
                Shape::Box { half } => {
                    if half.x > 10.0 && half.z > 10.0 && br.w.abs() > 0.999 {
                        let top = bp.y + half.y;
                        if top > floor_y.unwrap_or(-1e9) {
                            floor_y = Some(top);
                        }
                    } else if near_box_len < near_boxes.len() {
                        near_boxes[near_box_len] = FastBox { pos: bp, inv_rot: br.conjugate(), rot: br, half: *half };
                        near_box_len += 1;
                    } else {
                        near_other = true;
                    }
                }
                Shape::Sphere { radius } => {
                    if near_sphere_len < near_spheres.len() {
                        near_spheres[near_sphere_len] = FastSphere { pos: bp, radius: *radius };
                        near_sphere_len += 1;
                    } else {
                        near_other = true;
                    }
                }
                _ => {
                    near_other = true;
                }
            }
        }
        // Filter walker capsules against the system AABB once (no allocation if empty).
        let mut active_caps = [(Vec3::ZERO, Vec3::ZERO, 0.0f32); 8];
        let mut active_cap_len = 0usize;
        for &(ca, cb, cr) in capsules {
            let cmin = ca.min(cb) - Vec3::splat(cr + rad);
            let cmax = ca.max(cb) + Vec3::splat(cr + rad);
            if sys_box.overlaps(&Aabb { min: cmin, max: cmax }) && active_cap_len < active_caps.len() {
                active_caps[active_cap_len] = (ca, cb, cr);
                active_cap_len += 1;
            }
        }
        let has_col = floor_y.is_some()
            || near_box_len > 0
            || near_sphere_len > 0
            || active_cap_len > 0
            || near_other;

        let inv_dt2 = 1.0 / (dt * dt);
        let iters = self.iterations.max(1);
        let is_large_cloth = self.cols > 0 && n > 120;
        for iter in 0..iters {
            {
                let pos = &mut self.positions[..n];
                let inv_m = &self.inv_mass[..n];
                let links = &mut self.links[..];
                for l in links {
                    if l.torn { continue; }
                    // Soft bending links run every other pass on large cloth meshes.
                    if is_large_cloth && iter > 0 && l.compliance >= 0.01 { continue; }
                    let pa = pos[l.a];
                    let pb = pos[l.b];
                    let delta = pb - pa;
                    let dist2 = delta.length_squared();
                    if dist2 < 1e-14 { continue; }
                    let rest = l.rest_length;
                    let rest2 = rest * rest;
                    let wa = inv_m[l.a];
                    let wb = inv_m[l.b];
                    let w_sum = wa + wb + l.compliance * inv_dt2;
                    if w_sum < 1e-10 { continue; }
                    let corr = if l.tear_ratio > 0.0 {
                        let dist = dist2.sqrt();
                        if dist > rest * l.tear_ratio {
                            l.torn = true;
                            continue;
                        }
                        delta * ((dist - rest) / (dist * w_sum))
                    } else {
                        // Sqrt-free Jakobsen/XPBD step: exact to 2nd order near rest length.
                        delta * ((dist2 - rest2) / ((dist2 + rest2) * w_sum))
                    };
                    if wa > 0.0 { pos[l.a] = pa + corr * wa; }
                    if wb > 0.0 { pos[l.b] = pb - corr * wb; }
                }
            }
            if !has_col { continue; }
            let pos = &mut self.positions[..n];
            let inv_m = &self.inv_mass[..n];
            for i in 0..n {
                if inv_m[i] <= 0.0 { continue; }
                let mut p = pos[i];
                if let Some(fy) = floor_y {
                    if p.y < fy + rad {
                        p.y = fy + rad;
                    }
                }
                for bx in &near_boxes[..near_box_len] {
                    let local = bx.inv_rot * (p - bx.pos);
                    let ext = bx.half + Vec3::splat(rad + 0.045);
                    if local.x.abs() < ext.x && local.y.abs() < ext.y && local.z.abs() < ext.z {
                        let dx = ext.x - local.x.abs();
                        let dy = ext.y - local.y.abs();
                        let dz = ext.z - local.z.abs();
                        let pushed = if dy <= dx && dy <= dz {
                            Vec3::new(local.x, if local.y >= 0.0 { ext.y } else { -ext.y }, local.z)
                        } else if dx <= dz {
                            Vec3::new(if local.x >= 0.0 { ext.x } else { -ext.x }, local.y, local.z)
                        } else {
                            Vec3::new(local.x, local.y, if local.z >= 0.0 { ext.z } else { -ext.z })
                        };
                        p = bx.pos + bx.rot * pushed;
                    }
                }
                for sp in &near_spheres[..near_sphere_len] {
                    let d = p - sp.pos;
                    let d2 = d.length_squared();
                    let min_d = sp.radius + rad;
                    if d2 < min_d * min_d {
                        let dist = d2.sqrt();
                        let nrm = if dist > 1e-5 { d / dist } else { Vec3::Y };
                        p = sp.pos + nrm * min_d;
                    }
                }
                for &(ca, cb, cr) in &active_caps[..active_cap_len] {
                    let ab = cb - ca;
                    let ab2 = ab.length_squared();
                    let t = if ab2 > 1e-8 { ((p - ca).dot(ab) / ab2).clamp(0.0, 1.0) } else { 0.0 };
                    let closest = ca + ab * t;
                    let d = p - closest;
                    let d2 = d.length_squared();
                    let min_d = cr + rad;
                    if d2 < min_d * min_d {
                        let dist = d2.sqrt();
                        let nrm = if dist > 1e-5 { d / dist } else { Vec3::X };
                        p = closest + nrm * min_d;
                    }
                }
                if near_other {
                    if let Some(hit) = world.closest_point(p, rad, &self.filter) {
                        if hit.distance < rad {
                            p += hit.normal * (rad - hit.distance);
                        }
                    }
                }
                pos[i] = p;
            }
        }

        // Update velocities from position change, with quiet damping so hanging ropes settle.
        let inv_dt = 1.0 / dt;
        let quiet_wind = wind_len < 1e-3;
        let mut max_v2 = 0.0f32;
        {
            let pos = &self.positions[..n];
            let prev = &self.prev_positions[..n];
            let vel = &mut self.velocities[..n];
            let inv_m = &self.inv_mass[..n];
            for i in 0..n {
                if inv_m[i] <= 0.0 { continue; }
                let v = (pos[i] - prev[i]) * inv_dt;
                let v = if quiet_wind { v * 0.96 } else { v };
                vel[i] = v;
                let l2 = v.length_squared();
                if l2 > max_v2 { max_v2 = l2; }
            }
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

    /// Returns true if the direct link between `a` and `b` is missing or torn.
    pub fn is_pair_torn(&self, a: usize, b: usize) -> bool {
        let (lo, hi) = if a < b { (a, b) } else { (b, a) };
        self.links.iter().any(|l| {
            let (la, lb) = if l.a < l.b { (l.a, l.b) } else { (l.b, l.a) };
            la == lo && lb == hi && l.torn
        })
    }

    pub fn torn_count(&self) -> usize {
        self.links.iter().filter(|l| l.torn).count()
    }
}
