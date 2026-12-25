//! SoA particle simulator with AVX2 8-wide SIMD update across `aero_jobs::Pool`.
use crate::desc::{EmitShape, EmitterDesc, HitInfo, ParticleLight, SubTrigger};
use aero_jobs::Pool;
use aero_math::{cos, noise, sin, F32x8, Rng, Vec3};

/// Collision query callback returning an impact point and surface normal if a particle hit.
pub type CollisionFn<'a> = &'a dyn Fn(Vec3, Vec3) -> Option<HitInfo>;

/// Queued event asking the effect system to spawn a child emitter burst.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PendingSubEmit {
    pub emitter_index: usize,
    pub pos: Vec3,
    pub count: u32,
}

/// One ribbon trail polyline point sampled from a leader particle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RibbonPoint {
    pub pos: Vec3,
    pub age: f32,
    pub width: f32,
}

/// Contiguous Structure-of-Arrays particle buffer supporting zero-alloc ticks and SIMD updates.
pub struct ParticlePool {
    pub desc: EmitterDesc,
    pub capacity: usize,
    pub count: usize,
    pub px: Vec<f32>,
    pub py: Vec<f32>,
    pub pz: Vec<f32>,
    pub vx: Vec<f32>,
    pub vy: Vec<f32>,
    pub vz: Vec<f32>,
    pub age: Vec<f32>,
    pub life: Vec<f32>,
    pub size: Vec<f32>,
    pub rot: Vec<f32>,
    pub spin: Vec<f32>,
    pub cr: Vec<f32>,
    pub cg: Vec<f32>,
    pub cb: Vec<f32>,
    pub ca: Vec<f32>,
    pub seed: Vec<u32>,
    pub spawn_accum: f32,
    pub emitter_time: f32,
    pub bursts_fired: Vec<u32>,
    pub rng: Rng,
    pub lights: Vec<ParticleLight>,
    pub sub_events: Vec<PendingSubEmit>,
    pub sort_order: Vec<usize>,
    pub ribbon: Vec<RibbonPoint>,
}

struct SendPtr(*mut f32);
unsafe impl Send for SendPtr {}
unsafe impl Sync for SendPtr {}
impl SendPtr {
    #[inline(always)]
    fn ptr(&self) -> *mut f32 {
        self.0
    }
}

impl ParticlePool {
    /// Allocate a fixed-capacity SoA pool sized from `desc.max_particles`.
    pub fn new(desc: EmitterDesc, seed: u64) -> Self {
        let cap = desc.max_particles;
        let pad = if cap == 0 { 0 } else { (cap + 7) & !7 };
        let bursts_fired = vec![0u32; desc.bursts.len()];
        Self {
            desc,
            capacity: cap,
            count: 0,
            px: vec![0.0; pad],
            py: vec![0.0; pad],
            pz: vec![0.0; pad],
            vx: vec![0.0; pad],
            vy: vec![0.0; pad],
            vz: vec![0.0; pad],
            age: vec![0.0; pad],
            life: vec![1.0; pad],
            size: vec![0.1; pad],
            rot: vec![0.0; pad],
            spin: vec![0.0; pad],
            cr: vec![1.0; pad],
            cg: vec![1.0; pad],
            cb: vec![1.0; pad],
            ca: vec![1.0; pad],
            seed: vec![0; pad],
            spawn_accum: 0.0,
            emitter_time: 0.0,
            bursts_fired,
            rng: Rng::new(seed),
            lights: Vec::new(),
            sub_events: Vec::new(),
            sort_order: Vec::with_capacity(cap),
            ribbon: Vec::new(),
        }
    }

    /// Spawn `n` particles immediately at `origin_override` (or `desc.origin`).
    pub fn emit_burst(&mut self, n: u32, origin_override: Option<Vec3>) {
        if self.capacity == 0 {
            return;
        }
        let origin = origin_override.unwrap_or(self.desc.origin);
        for _ in 0..n {
            if self.count >= self.capacity {
                break;
            }
            let i = self.count;
            self.count += 1;
            let (p, dir) = sample_shape(&self.desc.shape, self.desc.direction, &mut self.rng);
            let spd = self.desc.speed.sample(self.rng.f32());
            let lf = self.desc.life.sample(self.rng.f32()).max(0.01);
            self.px[i] = origin.x + p.x;
            self.py[i] = origin.y + p.y;
            self.pz[i] = origin.z + p.z;
            self.vx[i] = dir.x * spd;
            self.vy[i] = dir.y * spd;
            self.vz[i] = dir.z * spd;
            self.age[i] = 0.0;
            self.life[i] = lf;
            self.size[i] = self.desc.size.sample(self.rng.f32());
            self.rot[i] = self.desc.rotation.sample(self.rng.f32());
            self.spin[i] = self.desc.spin.sample(self.rng.f32());
            let c0 = self.desc.color_over_life.sample(0.0);
            self.cr[i] = c0.x;
            self.cg[i] = c0.y;
            self.cb[i] = c0.z;
            self.ca[i] = c0.w;
            self.seed[i] = self.rng.u32();
            self.queue_sub(SubTrigger::OnBirth, Vec3::new(self.px[i], self.py[i], self.pz[i]));
        }
    }

    /// Fill the entire pool deterministically (useful for benchmarks and GPU parity checks).
    pub fn fill_all(&mut self) {
        self.count = 0;
        let cap = self.capacity as u32;
        self.emit_burst(cap, None);
    }

    /// Fast parallel 8-wide SIMD integration matching `gpu::PARTICLE_UPDATE_GLSL` (zero allocs).
    pub fn step_parallel(&mut self, dt: f32, pool: &Pool) {
        let dt = if dt.is_finite() { dt.clamp(0.0, 0.25) } else { 0.0 };
        let n = self.count;
        if n == 0 || dt == 0.0 {
            return;
        }
        let chunks = (n + 7) / 8;
        let ax_base = self.desc.gravity.x + self.desc.wind.x;
        let ay_base = self.desc.gravity.y + self.desc.wind.y;
        let az_base = self.desc.gravity.z + self.desc.wind.z;
        let damp = (1.0 - self.desc.drag * dt).max(0.0);
        let attr = self.desc.attractors.first().copied();
        let (has_attr, atx, aty, atz, astr) = match attr {
            Some(a) => (true, a.pos.x, a.pos.y, a.pos.z, a.strength),
            None => (false, 0.0, 0.0, 0.0, 0.0),
        };
        let px_p = SendPtr(self.px.as_mut_ptr());
        let py_p = SendPtr(self.py.as_mut_ptr());
        let pz_p = SendPtr(self.pz.as_mut_ptr());
        let vx_p = SendPtr(self.vx.as_mut_ptr());
        let vy_p = SendPtr(self.vy.as_mut_ptr());
        let vz_p = SendPtr(self.vz.as_mut_ptr());
        let age_p = SendPtr(self.age.as_mut_ptr());
        let life_p = SendPtr(self.life.as_mut_ptr());
        let rot_p = SendPtr(self.rot.as_mut_ptr());
        let spin_p = SendPtr(self.spin.as_mut_ptr());
        let vdt = F32x8::splat(dt);
        let vdamp = F32x8::splat(damp);
        let vax = F32x8::splat(ax_base);
        let vay = F32x8::splat(ay_base);
        let vaz = F32x8::splat(az_base);
        let vatx = F32x8::splat(atx);
        let vaty = F32x8::splat(aty);
        let vatz = F32x8::splat(atz);
        let vastr = F32x8::splat(astr);
        let veps = F32x8::splat(0.01);
        let vone = F32x8::splat(1.0);
        // Each chunk processes 8 particles; grain of 512 chunks = 4096 particles (~20+ us).
        pool.run(chunks, 512, &|range| {
            for c in range {
                let off = c * 8;
                let (xs, ys, zs, vxs, vys, vzs, ages, lifes, rots, spins) = unsafe {
                    (
                        std::slice::from_raw_parts_mut(px_p.ptr().add(off), 8),
                        std::slice::from_raw_parts_mut(py_p.ptr().add(off), 8),
                        std::slice::from_raw_parts_mut(pz_p.ptr().add(off), 8),
                        std::slice::from_raw_parts_mut(vx_p.ptr().add(off), 8),
                        std::slice::from_raw_parts_mut(vy_p.ptr().add(off), 8),
                        std::slice::from_raw_parts_mut(vz_p.ptr().add(off), 8),
                        std::slice::from_raw_parts_mut(age_p.ptr().add(off), 8),
                        std::slice::from_raw_parts(life_p.ptr().add(off), 8),
                        std::slice::from_raw_parts_mut(rot_p.ptr().add(off), 8),
                        std::slice::from_raw_parts(spin_p.ptr().add(off), 8),
                    )
                };
                let mut x = F32x8::load(xs);
                let mut y = F32x8::load(ys);
                let mut z = F32x8::load(zs);
                let mut vx = F32x8::load(vxs);
                let mut vy = F32x8::load(vys);
                let mut vz = F32x8::load(vzs);
                let mut age = F32x8::load(ages);
                let life = F32x8::load(lifes);
                let mut rot = F32x8::load(rots);
                let spin = F32x8::load(spins);

                let alive = age.lt(life);
                let mut ax = vax;
                let mut ay = vay;
                let mut az = vaz;
                if has_attr {
                    let dx = vatx - x;
                    let dy = vaty - y;
                    let dz = vatz - z;
                    let d2 = dx * dx + dy * dy + dz * dz + veps;
                    let inv_d = vone / d2.sqrt();
                    let s = (inv_d * vastr) / d2;
                    ax = ax + dx * s;
                    ay = ay + dy * s;
                    az = az + dz * s;
                }
                let nvx = vx * vdamp + ax * vdt;
                let nvy = vy * vdamp + ay * vdt;
                let nvz = vz * vdamp + az * vdt;
                vx = alive.select(nvx, vx);
                vy = alive.select(nvy, vy);
                vz = alive.select(nvz, vz);
                x = alive.select(x + vx * vdt, x);
                y = alive.select(y + vy * vdt, y);
                z = alive.select(z + vz * vdt, z);
                age = alive.select(age + vdt, age);
                rot = alive.select(rot + spin * vdt, rot);

                x.store(xs);
                y.store(ys);
                z.store(zs);
                vx.store(vxs);
                vy.store(vys);
                vz.store(vzs);
                age.store(ages);
                rot.store(rots);
            }
        });
    }

    /// Full simulation step with spawning, bursts, turbulence, collisions, sub-emitters,
    /// color/size curves, lights, ribbons, and optional camera-distance sorting.
    pub fn step(&mut self, dt: f32, camera_pos: Vec3, collide: Option<CollisionFn<'_>>) {
        let dt = if dt.is_finite() { dt.clamp(0.0, 0.25) } else { 0.0 };
        self.lights.clear();
        self.sub_events.clear();
        if self.capacity == 0 || dt == 0.0 {
            return;
        }
        let prev_t = self.emitter_time;
        self.emitter_time += dt;
        if self.desc.looping || self.emitter_time <= self.desc.duration {
            self.spawn_accum += self.desc.rate.max(0.0) * dt;
            let to_spawn = self.spawn_accum.floor() as u32;
            if to_spawn > 0 {
                self.spawn_accum -= to_spawn as f32;
                self.emit_burst(to_spawn, None);
            }
        }
        for bi in 0..self.desc.bursts.len() {
            let b = self.desc.bursts[bi];
            if self.bursts_fired[bi] < b.cycles.max(1) {
                let fire_t = b.time + self.bursts_fired[bi] as f32 * b.interval.max(0.0);
                if prev_t <= fire_t && self.emitter_time >= fire_t {
                    self.bursts_fired[bi] += 1;
                    self.emit_burst(b.count, None);
                }
            }
        }
        let damp = (1.0 - self.desc.drag * dt).max(0.0);
        let base_acc = self.desc.gravity + self.desc.wind;
        let turb = self.desc.turbulence_strength;
        let tscale = self.desc.turbulence_scale;
        let mut i = 0usize;
        while i < self.count {
            self.age[i] += dt;
            if self.age[i] >= self.life[i] {
                let dead_pos = Vec3::new(self.px[i], self.py[i], self.pz[i]);
                self.queue_sub(SubTrigger::OnDeath, dead_pos);
                self.swap_remove(i);
                continue;
            }
            let pos = Vec3::new(self.px[i], self.py[i], self.pz[i]);
            let mut vel = Vec3::new(self.vx[i], self.vy[i], self.vz[i]);
            let mut acc = base_acc;
            for a in &self.desc.attractors {
                let delta = a.pos - pos;
                let d2 = delta.dot(delta) + 0.01;
                if a.radius <= 0.0 || d2 <= a.radius * a.radius {
                    let inv_d = 1.0 / d2.sqrt();
                    acc += delta * (inv_d * a.strength / d2);
                }
            }
            if turb > 0.0 {
                let sp = pos * tscale;
                let nx = noise::perlin(sp + Vec3::new(0.0, self.emitter_time, 0.0), 11);
                let ny = noise::perlin(sp + Vec3::new(7.1, 0.0, self.emitter_time), 23);
                let nz = noise::perlin(sp + Vec3::new(0.0, 13.3, self.emitter_time), 37);
                acc += Vec3::new(nx, ny, nz) * turb;
            }
            vel = vel * damp + acc * dt;
            let mut next_pos = pos + vel * dt;
            if let Some(cf) = collide {
                if let Some(hit) = cf(pos, next_pos) {
                    next_pos = hit.pos + hit.normal * 0.002;
                    let vn = hit.normal * vel.dot(hit.normal);
                    let vt = vel - vn;
                    vel = vt * (1.0 - self.desc.friction).clamp(0.0, 1.0) - vn * self.desc.bounce;
                    self.queue_sub(SubTrigger::OnCollision, hit.pos);
                }
            }
            self.px[i] = next_pos.x;
            self.py[i] = next_pos.y;
            self.pz[i] = next_pos.z;
            self.vx[i] = vel.x;
            self.vy[i] = vel.y;
            self.vz[i] = vel.z;
            self.rot[i] += self.spin[i] * dt;
            let t = (self.age[i] / self.life[i].max(1e-4)).clamp(0.0, 1.0);
            let col = self.desc.color_over_life.sample(t);
            self.cr[i] = col.x;
            self.cg[i] = col.y;
            self.cb[i] = col.z;
            self.ca[i] = col.w;
            if self.desc.light_chance > 0.0 && (self.seed[i] as f32 / u32::MAX as f32) < self.desc.light_chance {
                self.lights.push(ParticleLight {
                    pos: next_pos,
                    color: Vec3::new(col.x, col.y, col.z),
                    radius: self.desc.light_radius,
                    intensity: self.desc.light_intensity * col.w,
                });
            }
            i += 1;
        }
        if self.desc.sort_by_depth {
            self.sort_order.clear();
            for k in 0..self.count {
                self.sort_order.push(k);
            }
            let (px, py, pz) = (&self.px, &self.py, &self.pz);
            self.sort_order.sort_by(|&a, &b| {
                let da = (Vec3::new(px[a], py[a], pz[a]) - camera_pos).length_squared();
                let db = (Vec3::new(px[b], py[b], pz[b]) - camera_pos).length_squared();
                db.total_cmp(&da)
            });
        }
    }

    /// Record a ribbon trail point at `pos` with maximum history `max_points`.
    pub fn push_ribbon_point(&mut self, pos: Vec3, width: f32, min_dist: f32, max_points: usize, dt: f32) {
        for p in &mut self.ribbon {
            p.age += dt;
        }
        let add = match self.ribbon.last() {
            None => true,
            Some(last) => (pos - last.pos).length() >= min_dist,
        };
        if add {
            self.ribbon.push(RibbonPoint { pos, age: 0.0, width });
            if self.ribbon.len() > max_points.max(2) {
                self.ribbon.remove(0);
            }
        }
    }

    fn queue_sub(&mut self, trig: SubTrigger, pos: Vec3) {
        for se in &self.desc.sub_emitters {
            if se.trigger == trig {
                self.sub_events.push(PendingSubEmit {
                    emitter_index: se.emitter_index,
                    pos,
                    count: se.count,
                });
            }
        }
    }

    fn swap_remove(&mut self, i: usize) {
        let last = self.count - 1;
        self.count = last;
        if i == last {
            return;
        }
        self.px[i] = self.px[last];
        self.py[i] = self.py[last];
        self.pz[i] = self.pz[last];
        self.vx[i] = self.vx[last];
        self.vy[i] = self.vy[last];
        self.vz[i] = self.vz[last];
        self.age[i] = self.age[last];
        self.life[i] = self.life[last];
        self.size[i] = self.size[last];
        self.rot[i] = self.rot[last];
        self.spin[i] = self.spin[last];
        self.cr[i] = self.cr[last];
        self.cg[i] = self.cg[last];
        self.cb[i] = self.cb[last];
        self.ca[i] = self.ca[last];
        self.seed[i] = self.seed[last];
    }
}

fn sample_shape(shape: &EmitShape, base_dir: Vec3, rng: &mut Rng) -> (Vec3, Vec3) {
    let dir_n = if base_dir.length_squared() > 1e-6 {
        base_dir.normalize()
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    };
    match shape {
        EmitShape::Point => (Vec3::ZERO, dir_n),
        EmitShape::Cone { angle_rad, radius } => {
            let theta = rng.f32() * aero_math::TAU;
            let r = rng.f32().sqrt() * *radius;
            let (s, c) = (sin(theta), cos(theta));
            let spread = rng.f32() * *angle_rad;
            let (ss, cs) = (sin(spread), cos(spread));
            let up = if dir_n.y.abs() < 0.9 { Vec3::new(0.0, 1.0, 0.0) } else { Vec3::new(1.0, 0.0, 0.0) };
            let t = dir_n.cross(up).normalize();
            let b = dir_n.cross(t);
            let pos = (t * c + b * s) * r;
            let dir = (dir_n * cs + (t * c + b * s) * ss).normalize();
            (pos, dir)
        }
        EmitShape::Box(half) => {
            let p = Vec3::new(
                rng.range(-half.x, half.x),
                rng.range(-half.y, half.y),
                rng.range(-half.z, half.z),
            );
            (p, dir_n)
        }
        EmitShape::Sphere { radius, shell } => {
            let d = rng.direction();
            let r = if *shell { *radius } else { *radius * aero_math::powf(rng.f32(), 1.0 / 3.0) };
            (d * r, d)
        }
        EmitShape::Line { start, end } => {
            let p = *start + (*end - *start) * rng.f32();
            (p, dir_n)
        }
        EmitShape::MeshSurface { vertices, indices } => {
            if vertices.is_empty() {
                return (Vec3::ZERO, dir_n);
            }
            if indices.len() >= 3 {
                let tri_count = (indices.len() / 3) as u32;
                let ti = rng.below(tri_count) as usize * 3;
                let a = vertices.get(indices[ti] as usize).copied().unwrap_or(Vec3::ZERO);
                let b = vertices.get(indices[ti + 1] as usize).copied().unwrap_or(Vec3::ZERO);
                let c = vertices.get(indices[ti + 2] as usize).copied().unwrap_or(Vec3::ZERO);
                let mut u = rng.f32();
                let mut v = rng.f32();
                if u + v > 1.0 {
                    u = 1.0 - u;
                    v = 1.0 - v;
                }
                let p = a + (b - a) * u + (c - a) * v;
                let n = (b - a).cross(c - a);
                let out_dir = if n.length_squared() > 1e-6 { n.normalize() } else { dir_n };
                (p, out_dir)
            } else {
                let idx = rng.below(vertices.len() as u32) as usize;
                (vertices[idx], dir_n)
            }
        }
    }
}
