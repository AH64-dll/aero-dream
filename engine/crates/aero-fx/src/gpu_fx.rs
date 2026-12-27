//! Full GPU particle, flipbook, ribbon, and beam runtime built on `aero-gpu` + `aero-shader`.
use crate::desc::{generate_beam_points, BeamDesc, EmitShape, EmitterDesc, RibbonDesc};
use crate::flipbook_gen::{generate_flipbook, FlipbookKind};
use crate::gpu::GpuParticle;
use crate::gpu_shaders::{
    fx_render_frag_glsl, fx_render_vert_glsl, fx_ribbon_frag_glsl, fx_ribbon_vert_glsl,
    fx_sim_glsl, fx_sort_glsl, fx_spawn_glsl,
};
use crate::gpu_types::{
    bake_color_lut, bake_size_lut, pack_config, FxCameraGpu, FxCounters, FxLight,
    FxRibbonVert, FxSubEvent, FxView, RenderPush, RibbonPush, SimPush, SortPush,
    SpawnPush, FX_FLAG_COLLIDE_DEPTH, FX_FLAG_LIT, FX_FLAG_SORT, FX_FLAG_STRETCHED, MAX_FX_LIGHTS,
    MAX_SUB_EVENTS,
};
use crate::pool::RibbonPoint;
use aero_gpu::{
    Buffer, Commands, ComputeDesc, Format, Gpu, Image, ImageDesc, Memory, Pipeline, RasterDesc,
    Result, Shader, Stage,
};
use aero_math::{Rng, Vec3, Vec4};
use aero_shader::{compile, Options as ShOpts, Stage as ShStage};

use aero_shader::AERO_GLSL;

fn compile_fx(src: &str, name: &str, stage: ShStage) -> Result<Vec<u32>> {
    let inc = |path: &str, _from: &str, _sys: bool| -> std::result::Result<String, String> {
        if path == "aero.glsl" {
            Ok(AERO_GLSL.into())
        } else {
            Err(format!("missing include {path}"))
        }
    };
    let res = compile(src, name, stage, &ShOpts::default(), Some(&inc))
        .map_err(|e| format!("{name}:\n{e}"))?;
    aero_shader::validate(&res.spirv).map_err(|e| format!("{name} validate:\n{}", e.join("\n")))?;
    Ok(res.spirv)
}

/// Shared GPU pipelines and procedural flipbook atlases owned by `aero-fx`.
pub struct GpuFxSystem {
    spawn_pipe: Pipeline,
    sim_pipe: Pipeline,
    sort_pipe: Pipeline,
    render_pipe: Pipeline,
    ribbon_pipe: Pipeline,
    flipbooks: Vec<Image>,
    dummy_buf: Buffer,
}

impl GpuFxSystem {
    /// Compile all `aero-fx` GPU pipelines and bake all 8 procedural 4x4 flipbook atlases.
    pub fn new(gpu: &mut Gpu, color_format: Format) -> Result<Self> {
        let sp_code = compile_fx(&fx_spawn_glsl(), "fx_spawn.comp", ShStage::Compute)?;
        let sm_code = compile_fx(&fx_sim_glsl(), "fx_sim.comp", ShStage::Compute)?;
        let so_code = compile_fx(&fx_sort_glsl(), "fx_sort.comp", ShStage::Compute)?;
        let rv_code = compile_fx(&fx_render_vert_glsl(), "fx_render.vert", ShStage::Vertex)?;
        let rf_code = compile_fx(&fx_render_frag_glsl(), "fx_render.frag", ShStage::Fragment)?;
        let bv_code = compile_fx(&fx_ribbon_vert_glsl(), "fx_ribbon.vert", ShStage::Vertex)?;
        let bf_code = compile_fx(&fx_ribbon_frag_glsl(), "fx_ribbon.frag", ShStage::Fragment)?;

        let spawn_pipe = gpu.compute(&ComputeDesc { shader: Shader { stage: Stage::Compute, code: &sp_code }, constants: &[] })?;
        let sim_pipe = gpu.compute(&ComputeDesc { shader: Shader { stage: Stage::Compute, code: &sm_code }, constants: &[] })?;
        let sort_pipe = gpu.compute(&ComputeDesc { shader: Shader { stage: Stage::Compute, code: &so_code }, constants: &[] })?;
        let render_pipe = gpu.raster(&RasterDesc {
            shaders: &[
                Shader { stage: Stage::Vertex, code: &rv_code },
                Shader { stage: Stage::Fragment, code: &rf_code },
            ],
            colors: &[color_format],
            blend: true,
            ..Default::default()
        })?;
        let ribbon_pipe = gpu.raster(&RasterDesc {
            shaders: &[
                Shader { stage: Stage::Vertex, code: &bv_code },
                Shader { stage: Stage::Fragment, code: &bf_code },
            ],
            colors: &[color_format],
            blend: true,
            ..Default::default()
        })?;

        let mut flipbooks = Vec::with_capacity(FlipbookKind::ALL.len());
        // Each takes some 50 ms, so they are made side by side.
        let atlases: Vec<_> = std::thread::scope(|scope| {
            let all: Vec<_> = FlipbookKind::ALL.into_iter().map(|kind| scope.spawn(move || generate_flipbook(kind, 128))).collect();
            all.into_iter().map(|one| one.join()).collect()
        });
        for atlas in atlases {
            let atlas = atlas.map_err(|_| "drawing a flipbook failed".to_string())?;
            let img = gpu.image(&ImageDesc {
                width: atlas.width,
                height: atlas.height,
                format: Format::Rgba8Srgb,
                ..Default::default()
            })?;
            gpu.now(|c| c.write_image(&img, 0, 0, &atlas.pixels))?;
            flipbooks.push(img);
        }
        let dummy_buf = gpu.buffer(64, Memory::Gpu)?;
        Ok(Self { spawn_pipe, sim_pipe, sort_pipe, render_pipe, ribbon_pipe, flipbooks, dummy_buf })
    }

    /// Return the GPU texture handle for a procedural flipbook family.
    pub fn flipbook_texture(&self, kind: FlipbookKind) -> u32 {
        self.flipbooks[kind.index()].texture
    }

    /// Draw a GPU-simulated emitter inside an active render pass.
    pub fn draw_emitter(&self, cmd: &mut Commands, em: &GpuEmitter, view: &FxView) -> Result<()> {
        let cam_addr = cmd.data(&[FxCameraGpu::from_view(view)])?;
        let (cfg, _, _) = pack_config(
            &em.desc,
            0.0,
            em.emitter_time,
            em.style.flags,
            em.style.additive_mix,
            em.style.stretch,
        );
        let cfg_addr = cmd.data(&[cfg])?;
        let use_sort = if em.desc.sort_by_depth && em.sort_cap > 0 { 1u32 } else { 0u32 };
        let draw_count = if use_sort != 0 { em.sort_cap as u32 } else { em.capacity as u32 };
        let push = RenderPush {
            cfg: cfg_addr,
            cam: cam_addr,
            particles: em.particles.address,
            sort_pairs: em.sort_pairs.address,
            size_lut: em.size_lut.address,
            color_lut: em.color_lut.address,
            lights: em.lights.address,
            counters: em.counters.address,
            flip_tex: self.flipbook_texture(em.style.flipbook_kind),
            use_sort,
        };
        if draw_count > 0 {
            cmd.draw(&self.render_pipe, &push, 6, draw_count);
        }
        Ok(())
    }

    /// Draw a camera-facing ribbon trail from `points` inside an active render pass.
    pub fn draw_ribbon(&self, cmd: &mut Commands, points: &[RibbonPoint], desc: &RibbonDesc, view: &FxView, time: f32) -> Result<()> {
        if points.len() < 2 {
            return Ok(());
        }
        let max_age = points.iter().map(|p| p.age).fold(0.01f32, f32::max);
        let mut verts = Vec::with_capacity(points.len());
        let denom = (points.len() - 1) as f32;
        for (i, p) in points.iter().enumerate() {
            let u = i as f32 / denom;
            let t = (p.age / max_age).clamp(0.0, 1.0);
            let w = (p.width * desc.width.sample(t)).max(0.004);
            let c = desc.color.sample(t);
            verts.push(FxRibbonVert {
                pos_width: [p.pos.x, p.pos.y, p.pos.z, w],
                color: [c.x, c.y, c.z, c.w],
                uv_misc: [u, p.age, 3.2, 1.8],
            });
        }
        self.draw_ribbon_verts(cmd, &verts, view, time, false)
    }

    /// Draw a glowing jagged beam (core + soft outer halo) inside an active render pass.
    pub fn draw_beam(&self, cmd: &mut Commands, desc: &BeamDesc, view: &FxView, seed: u64, time: f32) -> Result<()> {
        let pts = generate_beam_points(desc, seed);
        if pts.len() < 2 {
            return Ok(());
        }
        let denom = (pts.len() - 1) as f32;
        let outer: Vec<FxRibbonVert> = pts
            .iter()
            .enumerate()
            .map(|(i, p)| FxRibbonVert {
                pos_width: [p.x, p.y, p.z, desc.width * 2.2],
                color: [desc.color.x, desc.color.y, desc.color.z, desc.color.w * 0.55],
                uv_misc: [i as f32 / denom, 0.0, 2.0, 1.5],
            })
            .collect();
        let core: Vec<FxRibbonVert> = pts
            .iter()
            .enumerate()
            .map(|(i, p)| FxRibbonVert {
                pos_width: [p.x, p.y, p.z, desc.width * 0.72],
                color: [1.0, 1.0, 1.0, desc.color.w],
                uv_misc: [i as f32 / denom, 0.0, 5.0, 3.2],
            })
            .collect();
        self.draw_ribbon_verts(cmd, &outer, view, time, true)?;
        self.draw_ribbon_verts(cmd, &core, view, time, true)
    }

    fn draw_ribbon_verts(&self, cmd: &mut Commands, verts: &[FxRibbonVert], view: &FxView, time: f32, beam_mode: bool) -> Result<()> {
        let cam_addr = cmd.data(&[FxCameraGpu::from_view(view)])?;
        let v_addr = cmd.data(verts)?;
        let push = RibbonPush {
            cam: cam_addr,
            verts: v_addr,
            count: verts.len() as u32,
            time,
            beam_mode: beam_mode as u32,
            pad: 0,
        };
        cmd.draw(&self.ribbon_pipe, &push, 6, (verts.len() - 1) as u32);
        Ok(())
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        for img in &self.flipbooks {
            gpu.destroy_image(img);
        }
        gpu.destroy_buffer(&self.dummy_buf);
        gpu.destroy_pipeline(self.spawn_pipe);
        gpu.destroy_pipeline(self.sim_pipe);
        gpu.destroy_pipeline(self.sort_pipe);
        gpu.destroy_pipeline(self.render_pipe);
        gpu.destroy_pipeline(self.ribbon_pipe);
    }
}

/// Visual rendering style knobs chosen automatically for presets or overridden by the caller.
#[derive(Clone, Copy, Debug)]
pub struct FxStyle {
    pub flipbook_kind: FlipbookKind,
    pub flags: u32,
    pub additive_mix: f32,
    pub stretch: f32,
}

impl FxStyle {
    pub fn for_desc(desc: &EmitterDesc) -> Self {
        let kind = FlipbookKind::for_name(&desc.name);
        let mut flags = FX_FLAG_LIT;
        if desc.sort_by_depth {
            flags |= FX_FLAG_SORT;
        }
        let (additive_mix, stretch) = match desc.name.as_str() {
            "fire" => {
                flags &= !FX_FLAG_LIT;
                (0.72, 0.0)
            }
            "sparks" => {
                flags |= FX_FLAG_STRETCHED;
                flags &= !FX_FLAG_LIT;
                (0.95, 1.45)
            }
            "blood_free_hit" => {
                flags |= FX_FLAG_STRETCHED;
                flags &= !FX_FLAG_LIT;
                (0.85, 0.85)
            }
            "rain" => {
                flags |= FX_FLAG_STRETCHED;
                (0.2, 3.6)
            }
            "explosion" => (0.24, 0.0),
            "magic" | "portal" => {
                flags &= !FX_FLAG_LIT;
                (0.92, 0.0)
            }
            "smoke" | "dust" | "leaves" => (0.0, 0.0),
            "water_splash" | "spray" => {
                flags |= FX_FLAG_STRETCHED;
                (0.15, 0.5)
            }
            _ => (0.0, 0.0),
        };
        Self { flipbook_kind: kind, flags, additive_mix, stretch }
    }
}

/// One GPU-resident particle emitter (pure VRAM simulation buffer, zero CPU per-particle cost).
pub struct GpuEmitter {
    pub desc: EmitterDesc,
    pub style: FxStyle,
    pub capacity: usize,
    pub sort_cap: usize,
    pub emitter_time: f32,
    pub spawn_accum: f32,
    pub bursts_fired: Vec<u32>,
    pub rng: Rng,
    pub particles: Buffer,
    pub dead: Buffer,
    pub counters: Buffer,
    pub sort_pairs: Buffer,
    pub size_lut: Buffer,
    pub color_lut: Buffer,
    pub attractors: Buffer,
    pub sub_rules: Buffer,
    pub sub_events: Buffer,
    pub lights: Buffer,
    pub mesh_verts: Option<Buffer>,
    pub mesh_indices: Option<Buffer>,
    pending_spawn: u32,
}

impl GpuEmitter {
    /// Allocate GPU buffers for `desc`, optionally reserving sorting space up to `capacity`.
    pub fn new(gpu: &mut Gpu, desc: EmitterDesc, seed: u64, enable_depth_collide: bool) -> Result<Self> {
        gpu.now(|c| Self::new_in(c, desc, seed, enable_depth_collide))
    }

    /// The same inside of a frame that is being recorded. Nothing waits for the GPU.
    pub fn new_in(c: &mut Commands, desc: EmitterDesc, seed: u64, enable_depth_collide: bool) -> Result<Self> {
        let gpu = &mut *c.gpu;
        let mut style = FxStyle::for_desc(&desc);
        if enable_depth_collide {
            style.flags |= FX_FLAG_COLLIDE_DEPTH;
        }
        let capacity = desc.max_particles.max(1);
        let sort_cap = if desc.sort_by_depth && capacity <= 65_536 {
            capacity.next_power_of_two()
        } else {
            0
        };
        let particles = gpu.buffer((capacity * std::mem::size_of::<GpuParticle>()) as u64, Memory::Gpu)?;
        let dead = gpu.buffer((capacity * 4) as u64, Memory::Gpu)?;
        let counters = gpu.buffer(std::mem::size_of::<FxCounters>() as u64, Memory::Gpu)?;
        let sort_buf_len = sort_cap.max(1);
        let sort_pairs = gpu.buffer((sort_buf_len * 8) as u64, Memory::Gpu)?;
        let size_lut = gpu.buffer((64 * 4) as u64, Memory::Gpu)?;
        let color_lut = gpu.buffer((64 * 16) as u64, Memory::Gpu)?;
        let (_, attractor_data, sub_rule_data) = pack_config(&desc, 0.0, 0.0, style.flags, style.additive_mix, style.stretch);
        let attractors = gpu.buffer((attractor_data.len().max(1) * 32) as u64, Memory::Gpu)?;
        let sub_rules = gpu.buffer((sub_rule_data.len().max(1) * 16) as u64, Memory::Gpu)?;
        let sub_events = gpu.buffer((MAX_SUB_EVENTS * std::mem::size_of::<FxSubEvent>()) as u64, Memory::Gpu)?;
        let lights = gpu.buffer((MAX_FX_LIGHTS * std::mem::size_of::<FxLight>()) as u64, Memory::Gpu)?;

        let (mesh_verts, mesh_indices) = match &desc.shape {
            crate::desc::EmitShape::MeshSurface { vertices, indices } if !vertices.is_empty() && indices.len() >= 3 => {
                let vb = gpu.buffer((vertices.len() * 12) as u64, Memory::Gpu)?;
                let ib = gpu.buffer((indices.len() * 4) as u64, Memory::Gpu)?;
                (Some(vb), Some(ib))
            }
            _ => (None, None),
        };

        let mut em = Self {
            bursts_fired: vec![0u32; desc.bursts.len()],
            desc,
            style,
            capacity,
            sort_cap,
            emitter_time: 0.0,
            spawn_accum: 0.0,
            rng: Rng::new(seed),
            particles,
            dead,
            counters,
            sort_pairs,
            size_lut,
            color_lut,
            attractors,
            sub_rules,
            sub_events,
            lights,
            mesh_verts,
            mesh_indices,
            pending_spawn: 0,
        };
        em.start(c)?;
        Ok(em)
    }

    /// Reset all particles to dead and refill the GPU free-list stack.
    pub fn reset(&mut self, gpu: &mut Gpu) -> Result<()> {
        gpu.now(|c| self.start(c))
    }

    /// Kills every particle and starts from the beginning, inside of a frame.
    pub fn start(&mut self, c: &mut Commands) -> Result<()> {
        self.emitter_time = 0.0;
        self.spawn_accum = 0.0;
        self.bursts_fired.fill(0);
        self.pending_spawn = 0;
        // A particle without a life is dead, so zeroes will do.
        c.fill(&self.particles, 0);
        put(c, &self.dead, &(0..self.capacity as u32).rev().collect::<Vec<_>>())?;
        put(c, &self.counters, &[FxCounters { dead_top: self.capacity as u32, ..Default::default() }])?;
        put(c, &self.sort_pairs, &vec![[0u32, u32::MAX]; self.sort_cap])?;
        let (_, attractors, rules) = pack_config(&self.desc, 0.0, 0.0, self.style.flags, self.style.additive_mix, self.style.stretch);
        put(c, &self.attractors, &attractors)?;
        put(c, &self.sub_rules, &rules)?;
        if let (EmitShape::MeshSurface { vertices, indices }, Some(v), Some(i)) = (&self.desc.shape, &self.mesh_verts, &self.mesh_indices) {
            put(c, v, &vertices.iter().map(|v| [v.x, v.y, v.z]).collect::<Vec<_>>())?;
            put(c, i, indices)?;
        }
        self.set_curves(c)
    }

    /// Sends the curves of size and colour after a change in `desc`.
    pub fn set_curves(&self, c: &mut Commands) -> Result<()> {
        put(c, &self.size_lut, &bake_size_lut(&self.desc))?;
        put(c, &self.color_lut, &bake_color_lut(&self.desc))?;
        c.barrier(Commands::COPY, Commands::COMPUTE | Commands::RASTER);
        Ok(())
    }

    /// Queue an explicit burst of `count` particles to spawn on the next `step`.
    pub fn queue_burst(&mut self, count: u32) {
        self.pending_spawn = self.pending_spawn.saturating_add(count);
    }

    /// Spawn `count` particles right now using `self.desc` without advancing existing particles.
    pub fn spawn_burst(&mut self, cmd: &mut Commands, sys: &GpuFxSystem, count: u32) -> Result<()> {
        let spawn_n = count.min(self.capacity as u32);
        if spawn_n == 0 {
            return Ok(());
        }
        let (cfg, _, _) = pack_config(&self.desc, 0.0, self.emitter_time, self.style.flags, self.style.additive_mix, self.style.stretch);
        let cfg_addr = cmd.data(&[cfg])?;
        let sp_push = SpawnPush {
            cfg: cfg_addr,
            particles: self.particles.address,
            dead: self.dead.address,
            counters: self.counters.address,
            mesh_verts: self.mesh_verts.map_or(sys.dummy_buf.address, |b| b.address),
            mesh_indices: self.mesh_indices.map_or(sys.dummy_buf.address, |b| b.address),
            sub_rules: self.sub_rules.address,
            sub_events: self.sub_events.address,
            spawn_count: spawn_n,
            seed: self.rng.u32(),
            origin_override: 0,
            pad: 0,
        };
        cmd.dispatch(&sys.spawn_pipe, &sp_push, [spawn_n.div_ceil(64), 1, 1]);
        cmd.barrier(Commands::COMPUTE, Commands::COMPUTE);
        Ok(())
    }

    /// Upload explicit `GpuParticle` state (for CPU-vs-GPU parity tests and 1M benchmarks).
    pub fn upload_particles(&mut self, gpu: &mut Gpu, items: &[GpuParticle]) -> Result<()> {
        let n = items.len().min(self.capacity);
        let up = gpu.buffer((n * std::mem::size_of::<GpuParticle>()) as u64, Memory::Upload)?;
        up.write(0, &items[..n]);
        let dead_top = (self.capacity - n) as u32;
        let cnt = FxCounters { dead_top, ..Default::default() };
        let cnt_up = gpu.buffer(std::mem::size_of::<FxCounters>() as u64, Memory::Upload)?;
        cnt_up.write(0, &[cnt]);
        gpu.now(|c| {
            c.copy_buffer(&up, &self.particles, (n * std::mem::size_of::<GpuParticle>()) as u64);
            c.copy_buffer(&cnt_up, &self.counters, cnt_up.size);
            Ok(())
        })?;
        gpu.destroy_buffer(&up);
        gpu.destroy_buffer(&cnt_up);
        Ok(())
    }

    /// Record GPU spawn + full simulation + optional bitonic sort for one step of `dt` seconds.
    pub fn step(&mut self, cmd: &mut Commands, sys: &GpuFxSystem, dt: f32, view: &FxView) -> Result<()> {
        let dt = if dt.is_finite() { dt.clamp(0.0, 0.25) } else { 0.0 };
        let prev_t = self.emitter_time;
        self.emitter_time += dt;
        let mut spawn_n = std::mem::take(&mut self.pending_spawn);
        if self.desc.looping || self.emitter_time <= self.desc.duration {
            self.spawn_accum += self.desc.rate.max(0.0) * dt;
            let s = self.spawn_accum.floor() as u32;
            self.spawn_accum -= s as f32;
            spawn_n = spawn_n.saturating_add(s);
        }
        for bi in 0..self.desc.bursts.len() {
            let b = self.desc.bursts[bi];
            if self.bursts_fired[bi] < b.cycles.max(1) {
                let fire_t = b.time + self.bursts_fired[bi] as f32 * b.interval.max(0.0);
                if prev_t <= fire_t && self.emitter_time >= fire_t {
                    self.bursts_fired[bi] += 1;
                    spawn_n = spawn_n.saturating_add(b.count);
                }
            }
        }
        spawn_n = spawn_n.min(self.capacity as u32);

        let flags = self.style.flags;
        let (cfg, _, _) = pack_config(&self.desc, dt, self.emitter_time, flags, self.style.additive_mix, self.style.stretch);
        let cfg_addr = cmd.data(&[cfg])?;
        let cam_addr = cmd.data(&[FxCameraGpu::from_view(view)])?;
        self.record_step(cmd, sys, cfg_addr, cam_addr, spawn_n)
    }

    /// Fast benchmark helper: run only the simulation pass with pre-packed config/camera.
    pub fn step_sim_only(&mut self, cmd: &mut Commands, sys: &GpuFxSystem, dt: f32, view: &FxView) -> Result<()> {
        let dt = if dt.is_finite() { dt.clamp(0.0, 0.25) } else { 0.0 };
        let (cfg, _, _) = pack_config(&self.desc, dt, self.emitter_time, 0, 0.0, 0.0);
        let cfg_addr = cmd.data(&[cfg])?;
        let cam_addr = cmd.data(&[FxCameraGpu::from_view(view)])?;
        let sim_push = SimPush {
            cfg: cfg_addr,
            cam: cam_addr,
            particles: self.particles.address,
            dead: self.dead.address,
            counters: self.counters.address,
            attractors: self.attractors.address,
            sub_rules: self.sub_rules.address,
            sub_events: self.sub_events.address,
            lights: self.lights.address,
            sort_pairs: self.sort_pairs.address,
        };
        cmd.dispatch(&sys.sim_pipe, &sim_push, [(self.capacity as u32).div_ceil(128), 1, 1]);
        Ok(())
    }

    fn record_step(&mut self, cmd: &mut Commands, sys: &GpuFxSystem, cfg_addr: u64, cam_addr: u64, spawn_n: u32) -> Result<()> {
        // Reset per-frame event/light counters without touching dead_top (word 0).
        let zero_slice = cmd.room(16)?;
        zero_slice.write(0, &[0u32; 4]);
        cmd.copy(&zero_slice, &self.counters, 4);
        cmd.barrier(Commands::COPY, Commands::COMPUTE);

        if spawn_n > 0 {
            let sp_push = SpawnPush {
                cfg: cfg_addr,
                particles: self.particles.address,
                dead: self.dead.address,
                counters: self.counters.address,
                mesh_verts: self.mesh_verts.map_or(sys.dummy_buf.address, |b| b.address),
                mesh_indices: self.mesh_indices.map_or(sys.dummy_buf.address, |b| b.address),
                sub_rules: self.sub_rules.address,
                sub_events: self.sub_events.address,
                spawn_count: spawn_n,
                seed: self.rng.u32(),
                origin_override: 0,
                pad: 0,
            };
            cmd.dispatch(&sys.spawn_pipe, &sp_push, [spawn_n.div_ceil(64), 1, 1]);
            cmd.barrier(Commands::COMPUTE, Commands::COMPUTE);
        }

        let sim_push = SimPush {
            cfg: cfg_addr,
            cam: cam_addr,
            particles: self.particles.address,
            dead: self.dead.address,
            counters: self.counters.address,
            attractors: self.attractors.address,
            sub_rules: self.sub_rules.address,
            sub_events: self.sub_events.address,
            lights: self.lights.address,
            sort_pairs: self.sort_pairs.address,
        };
        cmd.dispatch(&sys.sim_pipe, &sim_push, [(self.capacity as u32).div_ceil(128), 1, 1]);

        if self.desc.sort_by_depth && self.sort_cap > 1 {
            let n = self.sort_cap as u32;
            let mut k = 2u32;
            while k <= n {
                let mut j = k >> 1;
                while j > 0 {
                    cmd.barrier(Commands::COMPUTE, Commands::COMPUTE);
                    let push = SortPush { pairs: self.sort_pairs.address, count: n, k, j, pad: 0 };
                    cmd.dispatch(&sys.sort_pipe, &push, [n.div_ceil(128), 1, 1]);
                    j >>= 1;
                }
                k <<= 1;
            }
        }
        cmd.barrier(Commands::COMPUTE, Commands::RASTER);
        Ok(())
    }

    /// Read back up to `count` particles for tests and validation.
    pub fn read_particles(&self, gpu: &mut Gpu, count: usize) -> Result<Vec<GpuParticle>> {
        let n = count.min(self.capacity);
        let bytes = (n * std::mem::size_of::<GpuParticle>()) as u64;
        let rb = gpu.buffer(bytes, Memory::Readback)?;
        gpu.now(|c| {
            c.copy_buffer(&self.particles, &rb, bytes);
            Ok(())
        })?;
        let out: Vec<GpuParticle> = rb.read(0, n);
        gpu.destroy_buffer(&rb);
        Ok(out)
    }

    /// Read back current atomic counters (`dead_top`, `sub_events`, `lights`).
    pub fn read_counters(&self, gpu: &mut Gpu) -> Result<FxCounters> {
        let rb = gpu.buffer(std::mem::size_of::<FxCounters>() as u64, Memory::Readback)?;
        gpu.now(|c| {
            c.copy_buffer(&self.counters, &rb, rb.size);
            Ok(())
        })?;
        let out = rb.read::<FxCounters>(0, 1)[0];
        gpu.destroy_buffer(&rb);
        Ok(out)
    }

    /// Read back recorded sub-emitter events from the last `step`.
    pub fn read_sub_events(&self, gpu: &mut Gpu) -> Result<Vec<FxSubEvent>> {
        let cnt = self.read_counters(gpu)?.sub_events.min(MAX_SUB_EVENTS as u32) as usize;
        if cnt == 0 {
            return Ok(Vec::new());
        }
        let bytes = (cnt * std::mem::size_of::<FxSubEvent>()) as u64;
        let rb = gpu.buffer(bytes, Memory::Readback)?;
        gpu.now(|c| {
            c.copy_buffer(&self.sub_events, &rb, bytes);
            Ok(())
        })?;
        let out = rb.read(0, cnt);
        gpu.destroy_buffer(&rb);
        Ok(out)
    }

    /// Read back active dynamic particle lights from the last `step`.
    pub fn read_lights(&self, gpu: &mut Gpu) -> Result<Vec<FxLight>> {
        let cnt = self.read_counters(gpu)?.lights.min(MAX_FX_LIGHTS as u32) as usize;
        if cnt == 0 {
            return Ok(Vec::new());
        }
        let bytes = (cnt * std::mem::size_of::<FxLight>()) as u64;
        let rb = gpu.buffer(bytes, Memory::Readback)?;
        gpu.now(|c| {
            c.copy_buffer(&self.lights, &rb, bytes);
            Ok(())
        })?;
        let out = rb.read(0, cnt);
        gpu.destroy_buffer(&rb);
        Ok(out)
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        gpu.destroy_buffer(&self.particles);
        gpu.destroy_buffer(&self.dead);
        gpu.destroy_buffer(&self.counters);
        gpu.destroy_buffer(&self.sort_pairs);
        gpu.destroy_buffer(&self.size_lut);
        gpu.destroy_buffer(&self.color_lut);
        gpu.destroy_buffer(&self.attractors);
        gpu.destroy_buffer(&self.sub_rules);
        gpu.destroy_buffer(&self.sub_events);
        gpu.destroy_buffer(&self.lights);
        if let Some(b) = self.mesh_verts {
            gpu.destroy_buffer(&b);
        }
        if let Some(b) = self.mesh_indices {
            gpu.destroy_buffer(&b);
        }
    }
}

fn put<T: Copy>(c: &mut Commands, to: &Buffer, data: &[T]) -> Result<()> {
    if !data.is_empty() {
        let from = c.room((data.len() * std::mem::size_of::<T>()) as u64)?;
        from.write(0, data);
        c.copy(&from, to, 0);
    }
    Ok(())
}

/// Build an `FxView` from eye, target, vertical FOV radians, aspect, near plane (reversed-Z infinite).
pub fn make_fx_view(
    eye: Vec3,
    target: Vec3,
    fov_y: f32,
    aspect: f32,
    near: f32,
    screen_size: [u32; 2],
    depth_tex: u32,
) -> FxView {
    let fwd = (target - eye).normalize();
    let world_up = Vec3::new(0.0, 1.0, 0.0);
    let right = fwd.cross(world_up).normalize();
    let up = right.cross(fwd);
    let f = 1.0 / (fov_y * 0.5).tan();
    // Reversed-Z Vulkan projection (y flipped for image coordinates, z=near -> 1, z=inf -> 0).
    let proj = [
        [f / aspect, 0.0, 0.0, 0.0],
        [0.0, -f, 0.0, 0.0],
        [0.0, 0.0, 0.0, -1.0],
        [0.0, 0.0, near, 0.0],
    ];
    let view = [
        [right.x, up.x, -fwd.x, 0.0],
        [right.y, up.y, -fwd.y, 0.0],
        [right.z, up.z, -fwd.z, 0.0],
        [-right.dot(eye), -up.dot(eye), fwd.dot(eye), 1.0],
    ];
    let vp = mul_mat4(proj, view);
    let inv_vp = inv_mat4(vp).unwrap_or(FxView::default().inv_view_proj);
    FxView {
        view_proj: vp,
        inv_view_proj: inv_vp,
        camera_pos: [eye.x, eye.y, eye.z],
        camera_right: [right.x, right.y, right.z],
        camera_up: [up.x, up.y, up.z],
        screen_size,
        depth_tex,
        ..FxView::default()
    }
}

fn mul_mat4(a: [[f32; 4]; 4], b: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut r = [[0.0f32; 4]; 4];
    for c in 0..4 {
        for row in 0..4 {
            r[c][row] = (0..4).map(|k| a[k][row] * b[c][k]).sum();
        }
    }
    r
}

fn inv_mat4(m: [[f32; 4]; 4]) -> Option<[[f32; 4]; 4]> {
    let mut a = [[0.0f64; 8]; 4];
    for row in 0..4 {
        for col in 0..4 {
            a[row][col] = m[col][row] as f64;
        }
        a[row][4 + row] = 1.0;
    }
    for i in 0..4 {
        let mut piv = i;
        for r in (i + 1)..4 {
            if a[r][i].abs() > a[piv][i].abs() {
                piv = r;
            }
        }
        if a[piv][i].abs() < 1e-12 {
            return None;
        }
        a.swap(i, piv);
        let d = a[i][i];
        for c in 0..8 {
            a[i][c] /= d;
        }
        for r in 0..4 {
            if r != i {
                let f = a[r][i];
                for c in 0..8 {
                    a[r][c] -= f * a[i][c];
                }
            }
        }
    }
    let mut out = [[0.0f32; 4]; 4];
    for row in 0..4 {
        for col in 0..4 {
            out[col][row] = a[row][4 + col] as f32;
        }
    }
    Some(out)
}

/// Build an example flowing S-curve ribbon polyline for demos and tests.
pub fn sample_ribbon_arc(center: Vec3, radius: f32, count: usize, width: f32) -> Vec<RibbonPoint> {
    (0..count)
        .map(|i| {
            let u = i as f32 / (count.max(2) - 1) as f32;
            let x = (u - 0.5) * radius * 1.9;
            let y = (u * std::f32::consts::PI * 2.0 - 0.5).sin() * radius * 0.48;
            let z = (u * std::f32::consts::PI).cos() * radius * 0.25;
            RibbonPoint {
                pos: center + Vec3::new(x, y, z),
                age: u * 0.8,
                width: width * (0.2 + 0.8 * (u * std::f32::consts::PI).sin()),
            }
        })
        .collect()
}

/// Unused import guard for `Vec4` re-exported helper.
pub fn _default_beam_color() -> Vec4 {
    Vec4::new(0.45, 0.82, 1.0, 1.0)
}
