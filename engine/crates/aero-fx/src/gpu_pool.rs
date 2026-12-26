//! Single-pool multi-emitter GPU particle system: 1 spawn, 1 sim, 1 counting sort, 1 indirect draw.
use crate::desc::{generate_beam_points, BeamDesc, EmitterDesc, RibbonDesc};
use crate::flipbook_gen::{generate_flipbook, FlipbookKind};
use crate::gpu_pool_render_sh::{
    pool_merge_frag_glsl, pool_merge_vert_glsl, pool_render_frag_glsl, pool_render_vert_glsl,
};
use crate::gpu_pool_shaders::{pool_prefix_glsl, pool_scatter_glsl, pool_sim_glsl, pool_spawn_glsl};
use crate::gpu_pool_types::{
    pack_row, PoolCamGpu, PoolCounters, PoolEmitterHandle, PoolParticle, PoolRow, PrefixPush,
    RenderPush, ScatterPush, SimPush, SpawnJob, SpawnPush, DEPTH_SLICES, MAX_POOL_EMITTERS,
};
use crate::gpu_shaders::{fx_ribbon_frag_glsl, fx_ribbon_vert_glsl};
use crate::gpu_types::{
    bake_color_lut, bake_size_lut, FxLight, FxRibbonVert, FxView, RibbonPush, LUT_SAMPLES,
};
use crate::pool::RibbonPoint;
use aero_gpu::{
    Buffer, Commands, ComputeDesc, Format, Gpu, Image, ImageDesc, Memory, Pipeline, RasterDesc,
    Result, Shader, Stage,
};
use aero_shader::{compile, Options as ShOpts, Stage as ShStage, AERO_GLSL};

struct SlotState {
    gen: u32,
    active: bool,
    bounces: bool,
    seed: u64,
    desc: EmitterDesc,
    tint: [f32; 4],
    time: f32,
    spawn_accum: f32,
    pending_burst: u32,
    bursts_fired: Vec<u32>,
    dirty_row: bool,
    dirty_lut: bool,
}

fn compile_sh(src: &str, name: &str, stage: ShStage) -> Result<Vec<u32>> {
    let inc = |path: &str, _: &str, _: bool| -> std::result::Result<String, String> {
        if path == "aero.glsl" { Ok(AERO_GLSL.into()) } else { Err(format!("missing {path}")) }
    };
    let res = compile(src, name, stage, &ShOpts::default(), Some(&inc))
        .map_err(|e| format!("{name}:\n{e}"))?;
    aero_shader::validate(&res.spirv).map_err(|e| format!("{name} val:\n{}", e.join("\n")))?;
    Ok(res.spirv)
}

/// One shared GPU particle pool serving up to `MAX_POOL_EMITTERS` emitters simultaneously.
pub struct GpuPoolFx {
    capacity: usize,
    spawn_pipe: Pipeline,
    sim_pipe: Pipeline,
    prefix_pipe: Pipeline,
    scatter_pipe: Pipeline,
    render_pipe: Pipeline,
    merge_pipe: Pipeline,
    ribbon_pipe: Pipeline,
    color_format: Format,
    half_target: Option<(Image, [u32; 2])>,
    flipbooks: Vec<Image>,
    parts: Buffer,
    dead: Buffer,
    cnt: Buffer,
    rows_buf: Buffer,
    size_luts: Buffer,
    col_luts: Buffer,
    slice_of: Buffer,
    hist: Buffer,
    cursor: Buffer,
    sorted: Buffer,
    indirect_cmds: Buffer,
    lights: Buffer,
    slots: Vec<Option<SlotState>>,
    free_slots: Vec<u32>,
    dirty_clear: Vec<u32>,
    next_gen: Vec<u32>,
    time: f32,
    frame_seed: u32,
}

impl GpuPoolFx {
    pub fn new(gpu: &mut Gpu, capacity: usize, color_format: Format) -> Result<Self> {
        let cap = capacity.max(64);
        let sp = compile_sh(&pool_spawn_glsl(), "pool_spawn.comp", ShStage::Compute)?;
        let sm = compile_sh(&pool_sim_glsl(), "pool_sim.comp", ShStage::Compute)?;
        let pr = compile_sh(&pool_prefix_glsl(), "pool_prefix.comp", ShStage::Compute)?;
        let sc = compile_sh(&pool_scatter_glsl(), "pool_scatter.comp", ShStage::Compute)?;
        let rv = compile_sh(&pool_render_vert_glsl(), "pool_render.vert", ShStage::Vertex)?;
        let rf = compile_sh(&pool_render_frag_glsl(), "pool_render.frag", ShStage::Fragment)?;
        let bv = compile_sh(&fx_ribbon_vert_glsl(), "fx_ribbon.vert", ShStage::Vertex)?;
        let bf = compile_sh(&fx_ribbon_frag_glsl(), "fx_ribbon.frag", ShStage::Fragment)?;
        let mv = compile_sh(pool_merge_vert_glsl(), "pool_merge.vert", ShStage::Vertex)?;
        let mf = compile_sh(pool_merge_frag_glsl(), "pool_merge.frag", ShStage::Fragment)?;

        let spawn_pipe = gpu.compute(&ComputeDesc { shader: Shader { stage: Stage::Compute, code: &sp }, constants: &[] })?;
        let sim_pipe = gpu.compute(&ComputeDesc { shader: Shader { stage: Stage::Compute, code: &sm }, constants: &[] })?;
        let prefix_pipe = gpu.compute(&ComputeDesc { shader: Shader { stage: Stage::Compute, code: &pr }, constants: &[] })?;
        let scatter_pipe = gpu.compute(&ComputeDesc { shader: Shader { stage: Stage::Compute, code: &sc }, constants: &[] })?;
        let render_pipe = gpu.raster(&RasterDesc {
            shaders: &[Shader { stage: Stage::Vertex, code: &rv }, Shader { stage: Stage::Fragment, code: &rf }],
            colors: &[color_format],
            blend: true,
            ..Default::default()
        })?;
        let ribbon_pipe = gpu.raster(&RasterDesc {
            shaders: &[Shader { stage: Stage::Vertex, code: &bv }, Shader { stage: Stage::Fragment, code: &bf }],
            colors: &[color_format],
            blend: true,
            ..Default::default()
        })?;
        let merge_pipe = gpu.raster(&RasterDesc {
            shaders: &[Shader { stage: Stage::Vertex, code: &mv }, Shader { stage: Stage::Fragment, code: &mf }],
            colors: &[color_format],
            blend: true,
            ..Default::default()
        })?;

        let atlases: Vec<_> = std::thread::scope(|s| {
            let hs: Vec<_> = FlipbookKind::ALL.into_iter().map(|k| s.spawn(move || generate_flipbook(k, 128))).collect();
            hs.into_iter().map(|h| h.join()).collect()
        });
        let mut flipbooks = Vec::with_capacity(FlipbookKind::ALL.len());
        for a in atlases {
            let a = a.map_err(|_| "flipbook thread failed".to_string())?;
            let img = gpu.image(&ImageDesc { width: a.width, height: a.height, format: Format::Rgba8Srgb, ..Default::default() })?;
            gpu.now(|c| c.write_image(&img, 0, 0, &a.pixels))?;
            flipbooks.push(img);
        }

        let parts = gpu.buffer((cap * std::mem::size_of::<PoolParticle>()) as u64, Memory::Gpu)?;
        let dead = gpu.buffer((cap * 4) as u64, Memory::Gpu)?;
        let cnt = gpu.buffer(std::mem::size_of::<PoolCounters>() as u64, Memory::Gpu)?;
        let rows_buf = gpu.buffer((MAX_POOL_EMITTERS * std::mem::size_of::<PoolRow>()) as u64, Memory::Gpu)?;
        let size_luts = gpu.buffer((MAX_POOL_EMITTERS * LUT_SAMPLES * 4) as u64, Memory::Gpu)?;
        let col_luts = gpu.buffer((MAX_POOL_EMITTERS * LUT_SAMPLES * 16) as u64, Memory::Gpu)?;
        let slice_of = gpu.buffer((cap * 4) as u64, Memory::Gpu)?;
        let hist = gpu.buffer(((DEPTH_SLICES + 1) * 4) as u64, Memory::Gpu)?;
        let cursor = gpu.buffer((DEPTH_SLICES * 4) as u64, Memory::Gpu)?;
        let sorted = gpu.buffer((cap * 4) as u64, Memory::Gpu)?;
        let indirect_cmds = gpu.buffer(((DEPTH_SLICES + 1) * 16) as u64, Memory::Gpu)?;
        let lights = gpu.buffer((64 * std::mem::size_of::<FxLight>()) as u64, Memory::Gpu)?;

        let dead_init: Vec<u32> = (0..cap as u32).rev().collect();
        let up_dead = gpu.buffer((cap * 4) as u64, Memory::Upload)?;
        up_dead.write(0, &dead_init);
        gpu.now(|c| {
            c.fill(&parts, 0);
            c.fill(&rows_buf, 0);
            c.fill(&hist, 0);
            c.fill(&indirect_cmds, 0);
            c.copy_buffer(&up_dead, &dead, (cap * 4) as u64);
            let sl = c.room(std::mem::size_of::<PoolCounters>() as u64)?;
            sl.write(0, &[PoolCounters { dead_top: cap as u32, ..Default::default() }]);
            c.copy(&sl, &cnt, 0);
            Ok(())
        })?;
        gpu.destroy_buffer(&up_dead);

        let mut slots = Vec::with_capacity(MAX_POOL_EMITTERS);
        for _ in 0..MAX_POOL_EMITTERS { slots.push(None); }
        Ok(Self {
            capacity: cap, spawn_pipe, sim_pipe, prefix_pipe, scatter_pipe, render_pipe, merge_pipe, ribbon_pipe,
            color_format, half_target: None,
            flipbooks, parts, dead, cnt, rows_buf, size_luts, col_luts, slice_of, hist, cursor,
            sorted, indirect_cmds, lights, slots,
            free_slots: (0..MAX_POOL_EMITTERS as u32).rev().collect(),
            dirty_clear: Vec::new(),
            next_gen: vec![1u32; MAX_POOL_EMITTERS],
            time: 0.0,
            frame_seed: 1,
        })
    }

    pub fn capacity(&self) -> usize { self.capacity }
    pub fn live_emitters(&self) -> usize { MAX_POOL_EMITTERS - self.free_slots.len() }

    /// O(1) add emitter row into the pool table without allocating any GPU buffer.
    pub fn add_emitter(&mut self, desc: EmitterDesc, seed: u64, bounces: bool) -> Result<PoolEmitterHandle> {
        let Some(slot) = self.free_slots.pop() else {
            return Err("particle pool emitter table full (1024)".into());
        };
        let gen = self.next_gen[slot as usize] & 0x3f;
        let gen = if gen == 0 { 1 } else { gen };
        self.next_gen[slot as usize] = gen;
        let bf = vec![0u32; desc.bursts.len()];
        self.slots[slot as usize] = Some(SlotState {
            gen, active: true, bounces, seed, desc, tint: [1.0; 4], time: 0.0,
            spawn_accum: 0.0, pending_burst: 0, bursts_fired: bf, dirty_row: true, dirty_lut: true,
        });
        Ok(PoolEmitterHandle { slot, generation: gen })
    }

    /// O(1) remove emitter row; existing particles from this row drain cleanly with zero stall.
    pub fn remove_emitter(&mut self, h: PoolEmitterHandle) {
        let idx = h.slot as usize;
        let matches = self.slots.get(idx).and_then(|s| s.as_ref()).is_some_and(|s| s.gen == h.generation);
        if matches {
            self.slots[idx] = None;
            self.next_gen[idx] = (self.next_gen[idx].wrapping_add(1)) & 0x3f;
            if self.next_gen[idx] == 0 { self.next_gen[idx] = 1; }
            self.free_slots.push(h.slot);
            self.dirty_clear.push(h.slot);
        }
    }

    pub fn update_emitter(&mut self, h: PoolEmitterHandle, desc: EmitterDesc, tint: [f32; 4], active: bool) {
        if let Some(Some(st)) = self.slots.get_mut(h.slot as usize) {
            if st.gen == h.generation {
                st.desc = desc;
                st.tint = tint;
                st.active = active;
                st.dirty_row = true;
                st.dirty_lut = true;
            }
        }
    }

    pub fn queue_burst(&mut self, h: PoolEmitterHandle, count: u32) {
        if let Some(Some(st)) = self.slots.get_mut(h.slot as usize) {
            if st.gen == h.generation { st.pending_burst = st.pending_burst.saturating_add(count); }
        }
    }

    pub fn restart(&mut self, h: PoolEmitterHandle) {
        if let Some(Some(st)) = self.slots.get_mut(h.slot as usize) {
            if st.gen == h.generation {
                st.time = 0.0;
                st.spawn_accum = 0.0;
                st.bursts_fired.fill(0);
                st.dirty_row = true;
            }
        }
    }

    /// Upload dirty rows, then run 1 spawn, 1 sim (+ fused histogram), 1 prefix, and 1 scatter pass.
    pub fn step(&mut self, cmd: &mut Commands, dt: f32, view: &FxView) -> Result<()> {
        let dt = if dt.is_finite() { dt.clamp(0.0, 0.1) } else { 0.0 };
        self.time += dt;
        self.frame_seed = self.frame_seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let mut jobs = Vec::new();
        let mut total_spawns = 0u32;
        if !self.dirty_clear.is_empty() {
            let cleared = std::mem::take(&mut self.dirty_clear);
            for slot in cleared {
                if self.slots[slot as usize].is_some() { continue; }
                let sl = cmd.room(std::mem::size_of::<PoolRow>() as u64)?;
                sl.write(0, &[PoolRow::default()]);
                cmd.copy(&sl, &self.rows_buf, (slot as usize * std::mem::size_of::<PoolRow>()) as u64);
            }
        }
        for slot in 0..MAX_POOL_EMITTERS {
            let Some(st) = self.slots[slot].as_mut() else { continue };
            if st.dirty_row {
                let kind = FlipbookKind::for_name(&st.desc.name);
                let row = pack_row(
                    slot as u32,
                    st.gen,
                    st.active,
                    st.bounces,
                    &st.desc,
                    st.tint,
                    self.flipbooks[kind.index()].texture,
                );
                let sl = cmd.room(std::mem::size_of::<PoolRow>() as u64)?;
                sl.write(0, &[row]);
                cmd.copy(&sl, &self.rows_buf, (slot * std::mem::size_of::<PoolRow>()) as u64);
                st.dirty_row = false;
            }
            if st.dirty_lut {
                let sz_lut = bake_size_lut(&st.desc);
                let c_lut = bake_color_lut(&st.desc);
                let s0 = cmd.room((LUT_SAMPLES * 4) as u64)?;
                s0.write(0, &sz_lut);
                cmd.copy(&s0, &self.size_luts, (slot * LUT_SAMPLES * 4) as u64);
                let s1 = cmd.room((LUT_SAMPLES * 16) as u64)?;
                s1.write(0, &c_lut);
                cmd.copy(&s1, &self.col_luts, (slot * LUT_SAMPLES * 16) as u64);
                st.dirty_lut = false;
            }
            let prev = st.time;
            st.time += dt;
            let mut n = std::mem::take(&mut st.pending_burst);
            if st.active && (st.desc.looping || st.time <= st.desc.duration) {
                st.spawn_accum += st.desc.rate.max(0.0) * dt;
                let whole = st.spawn_accum.floor() as u32;
                st.spawn_accum -= whole as f32;
                n = n.saturating_add(whole);
            }
            for bi in 0..st.desc.bursts.len() {
                let b = st.desc.bursts[bi];
                if st.active && st.bursts_fired[bi] < b.cycles.max(1) {
                    let ft = b.time + st.bursts_fired[bi] as f32 * b.interval.max(0.0);
                    if prev <= ft && st.time >= ft {
                        st.bursts_fired[bi] += 1;
                        n = n.saturating_add(b.count);
                    }
                }
            }
            if n > 0 {
                let count = n.min(self.capacity as u32);
                jobs.push(SpawnJob {
                    emitter: slot as u32,
                    count,
                    seed: self.frame_seed ^ (st.seed as u32) ^ (slot as u32 * 97),
                    offset: total_spawns,
                });
                total_spawns = total_spawns.saturating_add(count);
            }
        }
        cmd.fill(&self.hist, 0);
        cmd.barrier(Commands::COPY, Commands::COMPUTE);
        let cam_addr = cmd.data(&[PoolCamGpu::from_view(view, self.time)])?;
        if !jobs.is_empty() && total_spawns > 0 {
            let job_addr = cmd.data(&jobs)?;
            let sp = SpawnPush {
                rows: self.rows_buf.address, parts: self.parts.address, dead: self.dead.address,
                cnt: self.cnt.address, jobs: job_addr, cam: cam_addr,
                job_count: jobs.len() as u32, total_spawns, cap: self.capacity as u32, pad: 0,
            };
            cmd.dispatch(&self.spawn_pipe, &sp, [total_spawns.div_ceil(64), 1, 1]);
            cmd.barrier(Commands::COMPUTE, Commands::COMPUTE);
        }
        let sm = SimPush {
            rows: self.rows_buf.address, parts: self.parts.address, dead: self.dead.address,
            cnt: self.cnt.address, slice_of: self.slice_of.address, hist: self.hist.address,
            lights: self.lights.address, cam: cam_addr, dt, cap: self.capacity as u32,
            time: self.time, pad: 0,
        };
        cmd.dispatch(&self.sim_pipe, &sm, [(self.capacity as u32).div_ceil(256), 1, 1]);
        cmd.barrier(Commands::COMPUTE, Commands::COMPUTE);
        let pr = PrefixPush {
            hist: self.hist.address, cursor: self.cursor.address,
            cmds: self.indirect_cmds.address, cnt: self.cnt.address,
        };
        cmd.dispatch(&self.prefix_pipe, &pr, [1, 1, 1]);
        cmd.barrier(Commands::COMPUTE, Commands::COMPUTE | Commands::INDIRECT);
        let sc = ScatterPush {
            slice_of: self.slice_of.address, cursor: self.cursor.address,
            sorted: self.sorted.address, cap: self.capacity as u32, pad: 0,
        };
        cmd.dispatch(&self.scatter_pipe, &sc, [(self.capacity as u32).div_ceil(256), 1, 1]);
        cmd.barrier(Commands::COMPUTE, Commands::RASTER | Commands::INDIRECT);
        Ok(())
    }

    fn render_push(&self, cmd: &mut Commands, view: &FxView) -> Result<RenderPush> {
        Ok(RenderPush {
            rows: self.rows_buf.address, parts: self.parts.address, sorted: self.sorted.address,
            size_luts: self.size_luts.address, col_luts: self.col_luts.address,
            lights: self.lights.address, cnt: self.cnt.address,
            cam: cmd.data(&[PoolCamGpu::from_view(view, self.time)])?,
        })
    }

    /// Draw all live particles in one back-to-front pass at half resolution, then depth-aware merge onto `target`.
    pub fn draw_all_half(
        &mut self,
        cmd: &mut Commands,
        target: &Image,
        target_size: [u32; 2],
        depth_tex: u32,
        view: &FxView,
    ) -> Result<()> {
        let half_sz = target_size.map(|n| n.div_ceil(2).max(16));
        let half_img = match self.half_target {
            Some((img, sz)) if sz == half_sz => img,
            old => {
                if let Some((img, _)) = old {
                    cmd.gpu.destroy_image(&img);
                }
                let img = cmd.gpu.image(&ImageDesc {
                    width: half_sz[0],
                    height: half_sz[1],
                    format: self.color_format,
                    target: true,
                    ..Default::default()
                })?;
                self.half_target = Some((img, half_sz));
                img
            }
        };
        let mut hview = *view;
        hview.screen_size = half_sz;
        let push = self.render_push(cmd, &hview)?;
        cmd.begin(&aero_gpu::Pass {
            colors: &[aero_gpu::Target::clear(&half_img, [0.0; 4])],
            ..Default::default()
        });
        cmd.draw_indirect(&self.render_pipe, &push, &self.indirect_cmds, (DEPTH_SLICES * 16) as u64, 1);
        cmd.end();
        cmd.barrier(Commands::RASTER, Commands::RASTER);
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct MergePush {
            half_tex: u32,
            depth_tex: u32,
            inv_half: [f32; 2],
            full_size: [f32; 2],
            edge_sharp: f32,
            pad: u32,
        }
        let mpush = MergePush {
            half_tex: half_img.texture,
            depth_tex,
            inv_half: [1.0 / half_sz[0] as f32, 1.0 / half_sz[1] as f32],
            full_size: [target_size[0] as f32, target_size[1] as f32],
            edge_sharp: 180.0,
            pad: 0,
        };
        cmd.begin(&aero_gpu::Pass {
            colors: &[aero_gpu::Target::keep(target)],
            ..Default::default()
        });
        cmd.draw(&self.merge_pipe, &mpush, 3, 1);
        cmd.end();
        Ok(())
    }

    /// Draw every live particle across all emitters in a single back-to-front indirect draw call.
    pub fn draw_all(&self, cmd: &mut Commands, view: &FxView) -> Result<()> {
        let push = self.render_push(cmd, view)?;
        cmd.draw_indirect(&self.render_pipe, &push, &self.indirect_cmds, (DEPTH_SLICES * 16) as u64, 1);
        Ok(())
    }

    /// Draw one depth slice (`0` farthest, `31` nearest) to interleave with sprites and labels.
    pub fn draw_slice(&self, cmd: &mut Commands, slice: u32, view: &FxView) -> Result<()> {
        let push = self.render_push(cmd, view)?;
        cmd.draw_indirect(&self.render_pipe, &push, &self.indirect_cmds, (slice.min(31) * 16) as u64, 1);
        Ok(())
    }

    /// Draw a smooth camera-facing trail ribbon inside an active render pass.
    pub fn draw_ribbon(&self, cmd: &mut Commands, pts: &[RibbonPoint], desc: &RibbonDesc, view: &FxView, t: f32) -> Result<()> {
        if pts.len() < 2 { return Ok(()); }
        let max_age = pts.iter().map(|p| p.age).fold(0.01f32, f32::max);
        let denom = (pts.len() - 1) as f32;
        let verts: Vec<FxRibbonVert> = pts.iter().enumerate().map(|(i, p)| {
            let k = (p.age / max_age).clamp(0.0, 1.0);
            let c = desc.color.sample(k);
            FxRibbonVert {
                pos_width: [p.pos.x, p.pos.y, p.pos.z, (p.width * desc.width.sample(k)).max(0.004)],
                color: [c.x, c.y, c.z, c.w * (1.0 - k * 0.7)],
                uv_misc: [i as f32 / denom, p.age, 3.0, 1.8],
            }
        }).collect();
        self.draw_verts(cmd, &verts, view, t, false)
    }

    /// Draw jagged lightning/energy beam with main core, halo, and branching forks.
    pub fn draw_beam(&self, cmd: &mut Commands, desc: &BeamDesc, view: &FxView, seed: u64, t: f32) -> Result<()> {
        let pts = generate_beam_points(desc, seed);
        if pts.len() < 2 { return Ok(()); }
        let denom = (pts.len() - 1) as f32;
        let halo: Vec<FxRibbonVert> = pts.iter().enumerate().map(|(i, p)| FxRibbonVert {
            pos_width: [p.x, p.y, p.z, desc.width * 3.0],
            color: [desc.color.x * 0.45, desc.color.y * 0.72, 1.0, desc.color.w * 0.52],
            uv_misc: [i as f32 / denom, 0.0, 1.6, 1.6],
        }).collect();
        let core: Vec<FxRibbonVert> = pts.iter().enumerate().map(|(i, p)| FxRibbonVert {
            pos_width: [p.x, p.y, p.z, desc.width * 0.55],
            color: [0.92, 0.97, 1.0, desc.color.w],
            uv_misc: [i as f32 / denom, 0.0, 6.0, 2.8],
        }).collect();
        self.draw_verts(cmd, &halo, view, t, true)?;
        self.draw_verts(cmd, &core, view, t, true)?;
        // Secondary forked lightning branches springing off interior nodes.
        let mut rng = aero_math::Rng::new(seed ^ 0x51a7_3d21);
        for &idx in &[pts.len() / 3, (pts.len() * 2) / 3] {
            if idx == 0 || idx + 1 >= pts.len() { continue; }
            let start = pts[idx];
            let end = start + aero_math::Vec3::new((rng.f32() - 0.5) * 1.4, (rng.f32() - 0.3) * 1.1, (rng.f32() - 0.5) * 1.4);
            let fork = BeamDesc { start, end, segments: 5, width: desc.width * 0.45, jitter: desc.jitter * 0.6, color: desc.color };
            let fpts = generate_beam_points(&fork, seed ^ (idx as u64 * 131));
            let fdenom = (fpts.len() - 1).max(1) as f32;
            let fverts: Vec<FxRibbonVert> = fpts.iter().enumerate().map(|(i, p)| {
                let u = i as f32 / fdenom;
                FxRibbonVert {
                    pos_width: [p.x, p.y, p.z, desc.width * 0.55 * (1.0 - u * 0.6)],
                    color: [desc.color.x * 0.8 + 0.2, desc.color.y * 0.8 + 0.2, 1.0, desc.color.w * (1.0 - u * 0.8)],
                    uv_misc: [u, 0.0, 4.2, 2.8],
                }
            }).collect();
            self.draw_verts(cmd, &fverts, view, t, true)?;
        }
        Ok(())
    }

    fn draw_verts(&self, cmd: &mut Commands, verts: &[FxRibbonVert], view: &FxView, t: f32, beam: bool) -> Result<()> {
        let cam_addr = cmd.data(&[PoolCamGpu::from_view(view, t)])?;
        let v_addr = cmd.data(verts)?;
        let push = RibbonPush { cam: cam_addr, verts: v_addr, count: verts.len() as u32, time: t, beam_mode: beam as u32, pad: 0 };
        cmd.draw(&self.ribbon_pipe, &push, 6, (verts.len() - 1) as u32);
        Ok(())
    }

    /// Upload explicit `PoolParticle` array directly (for 200k/1M benchmarks and unit tests).
    pub fn upload_particles(&mut self, gpu: &mut Gpu, items: &[PoolParticle]) -> Result<()> {
        let n = items.len().min(self.capacity);
        let bytes = (n * std::mem::size_of::<PoolParticle>()) as u64;
        let up = gpu.buffer(bytes, Memory::Upload)?;
        up.write(0, &items[..n]);
        let cnt_val = PoolCounters { dead_top: (self.capacity - n) as u32, ..Default::default() };
        gpu.now(|c| {
            c.copy_buffer(&up, &self.parts, bytes);
            let sl = c.room(std::mem::size_of::<PoolCounters>() as u64)?;
            sl.write(0, &[cnt_val]);
            c.copy(&sl, &self.cnt, 0);
            Ok(())
        })?;
        gpu.destroy_buffer(&up);
        Ok(())
    }

    pub fn read_counters(&self, gpu: &mut Gpu) -> Result<PoolCounters> {
        let rb = gpu.buffer(std::mem::size_of::<PoolCounters>() as u64, Memory::Readback)?;
        gpu.now(|c| { c.barrier(Commands::ALL, Commands::COPY); c.copy_buffer(&self.cnt, &rb, rb.size); Ok(()) })?;
        let out = rb.read::<PoolCounters>(0, 1)[0];
        gpu.destroy_buffer(&rb);
        Ok(out)
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        if let Some((img, _)) = self.half_target { gpu.destroy_image(&img); }
        for img in &self.flipbooks { gpu.destroy_image(img); }
        for b in [
            &self.parts, &self.dead, &self.cnt, &self.rows_buf, &self.size_luts, &self.col_luts,
            &self.slice_of, &self.hist, &self.cursor, &self.sorted, &self.indirect_cmds, &self.lights,
        ] {
            gpu.destroy_buffer(b);
        }
        for p in [
            self.spawn_pipe, self.sim_pipe, self.prefix_pipe, self.scatter_pipe,
            self.render_pipe, self.merge_pipe, self.ribbon_pipe,
        ] {
            gpu.destroy_pipeline(p);
        }
    }
}
