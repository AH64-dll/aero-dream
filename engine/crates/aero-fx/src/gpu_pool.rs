//! Single-pool multi-emitter GPU particle system: 1 spawn, 1 sim (+ shared cloud grid),
//! 1 counting sort, and half/quarter-resolution depth-aware indirect draws.
use crate::desc::{generate_beam_points, BeamDesc, EmitterDesc, RibbonDesc};
use crate::flipbook_gen::{generate_volumetric_flipbook, FlipbookKind};
use crate::gpu_pool_render_sh::{
    pool_merge_frag_glsl, pool_merge_vert_glsl, pool_render_frag_glsl, pool_render_vert_glsl,
};
use crate::gpu_pool_shaders::{pool_prefix_glsl, pool_scatter_glsl, pool_sim_glsl, pool_spawn_glsl};
use crate::gpu_pool_types::{
    bake_noise_3d, pack_row, push_explosion_jobs, push_fire_jobs, snap_cloud_origin, FxBody,
    PoolCamGpu, PoolCounters, PoolEmitterHandle, PoolParticle, PoolRow, PrefixPush, RenderPush,
    ScatterPush, SimPush, SpawnJob, SpawnPush, CLOUD_CELLS, CLOUD_CELL_M, DEPTH_SLICES,
    MAX_FX_BODIES, MAX_POOL_EMITTERS,
};
use crate::hit::{HitEvent, HitJob, HitQueue, MAX_HITS_PER_TICK, SPAWN_FLAG_HIT};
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
    quarter_target: Option<(Image, [u32; 2])>,
    noise_3d: Image,
    flipbooks: Vec<Image>,
    flipbooks_rlub: Vec<Option<Image>>,
    flipbooks_bf_mv: Vec<Option<Image>>,
    scene_lights_count: u32,
    bodies_buf: Buffer,
    body_count: u32,
    hits_buf: Buffer,
    hit_queue: HitQueue,
    hit_slot: PoolEmitterHandle,
    spare: bool,
    scene_color_tex: u32,
    near_plane: f32,
    cloud_dens: Buffer,
    cloud_glow: Buffer,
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

        let noise_3d_bytes = bake_noise_3d(32);
        let noise_3d = gpu.image(&ImageDesc { width: 32, height: 32, depth: 32, format: Format::R8, ..Default::default() })?;
        gpu.now(|c| c.write_image(&noise_3d, 0, 0, &noise_3d_bytes))?;

        let atlases: Vec<_> = std::thread::scope(|s| {
            let hs: Vec<_> = FlipbookKind::ALL
                .into_iter()
                .map(|k| s.spawn(move || (k, generate_volumetric_flipbook(k, 96))))
                .collect();
            hs.into_iter().map(|h| h.join()).collect()
        });
        let mut flipbooks = Vec::with_capacity(FlipbookKind::ALL.len());
        let mut flipbooks_rlub = Vec::with_capacity(FlipbookKind::ALL.len());
        let mut flipbooks_bf_mv = Vec::with_capacity(FlipbookKind::ALL.len());
        for a in atlases {
            let (kind, vb) = a.map_err(|_| "flipbook thread failed".to_string())?;
            let img = gpu.image(&ImageDesc { width: vb.width, height: vb.height, format: Format::Rgba8Srgb, ..Default::default() })?;
            gpu.now(|c| c.write_image(&img, 0, 0, &vb.albedo))?;
            flipbooks.push(img);
            if kind.uses_six_way() {
                let rlub = gpu.image(&ImageDesc { width: vb.width, height: vb.height, format: Format::Rgba8, ..Default::default() })?;
                gpu.now(|c| c.write_image(&rlub, 0, 0, &vb.light_rlub))?;
                let bfmv = gpu.image(&ImageDesc { width: vb.width, height: vb.height, format: Format::Rgba8, ..Default::default() })?;
                gpu.now(|c| c.write_image(&bfmv, 0, 0, &vb.light_bf_mv))?;
                flipbooks_rlub.push(Some(rlub));
                flipbooks_bf_mv.push(Some(bfmv));
            } else {
                flipbooks_rlub.push(None);
                flipbooks_bf_mv.push(None);
            }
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
        let bodies_buf = gpu.buffer((MAX_FX_BODIES * std::mem::size_of::<FxBody>()) as u64, Memory::Gpu)?;
        let hits_buf = gpu.buffer((MAX_HITS_PER_TICK * std::mem::size_of::<HitJob>()) as u64, Memory::Gpu)?;
        let cloud_dens = gpu.buffer((CLOUD_CELLS * 4) as u64, Memory::Gpu)?;
        let cloud_glow = gpu.buffer((CLOUD_CELLS * 4) as u64, Memory::Gpu)?;

        let dead_init: Vec<u32> = (0..cap as u32).rev().collect();
        let up_dead = gpu.buffer((cap * 4) as u64, Memory::Upload)?;
        up_dead.write(0, &dead_init);
        gpu.now(|c| {
            c.fill(&parts, 0);
            c.fill(&rows_buf, 0);
            c.fill(&hist, 0);
            c.fill(&indirect_cmds, 0);
            c.fill(&cloud_dens, 0);
            c.fill(&cloud_glow, 0);
            c.fill(&bodies_buf, 0);
            c.fill(&hits_buf, 0);
            c.copy_buffer(&up_dead, &dead, (cap * 4) as u64);
            let sl = c.room(std::mem::size_of::<PoolCounters>() as u64)?;
            sl.write(0, &[PoolCounters { dead_top: cap as u32, ..Default::default() }]);
            c.copy(&sl, &cnt, 0);
            Ok(())
        })?;
        gpu.destroy_buffer(&up_dead);

        let mut slots = Vec::with_capacity(MAX_POOL_EMITTERS);
        for _ in 0..MAX_POOL_EMITTERS { slots.push(None); }
        let mut out = Self {
            capacity: cap, spawn_pipe, sim_pipe, prefix_pipe, scatter_pipe, render_pipe, merge_pipe, ribbon_pipe,
            color_format, half_target: None, quarter_target: None, noise_3d,
            flipbooks, flipbooks_rlub, flipbooks_bf_mv, scene_lights_count: 0,
            bodies_buf, body_count: 0, hits_buf, hit_queue: HitQueue::new(),
            hit_slot: PoolEmitterHandle { slot: 0, generation: 1 }, spare: false, scene_color_tex: 0,
            near_plane: 0.05, cloud_dens, cloud_glow,
            parts, dead, cnt, rows_buf, size_luts, col_luts, slice_of, hist, cursor,
            sorted, indirect_cmds, lights, slots,
            free_slots: (0..MAX_POOL_EMITTERS as u32).rev().collect(),
            dirty_clear: Vec::new(),
            next_gen: vec![1u32; MAX_POOL_EMITTERS],
            time: 0.0,
            frame_seed: 1,
        };
        let mut hit_desc = EmitterDesc::default();
        hit_desc.name = "hit_fx".into();
        hit_desc.rate = 0.0;
        hit_desc.looping = true;
        out.hit_slot = out.add_emitter(hit_desc, 0x4170_0001, true)?;
        Ok(out)
    }

    pub fn capacity(&self) -> usize { self.capacity }
    pub fn live_emitters(&self) -> usize { MAX_POOL_EMITTERS - self.free_slots.len() }

    /// Enables the slow-GPU / `--spare` fast path (quarter-res clouds, no detail fetches, fewer puffs).
    pub fn set_spare(&mut self, spare: bool) {
        self.spare = spare;
    }

    /// Supplies the opaque scene albedo texture handle so explosion dust rings match the ground color.
    pub fn set_scene_color(&mut self, tex: u32) {
        self.scene_color_tex = tex;
    }

    /// Queues one material-aware impact burst (<= 6 particles; capped at 64 strongest hits/tick).
    pub fn hit(&mut self, at: aero_math::Vec3, normal: aero_math::Vec3, impulse: f32, mat_a: u8, mat_b: u8) {
        self.hit_queue.push(HitEvent { at, normal, impulse, mat_a, mat_b });
    }

    /// Queues a pre-built `HitEvent` into this tick's hit batch.
    pub fn hit_event(&mut self, ev: HitEvent) {
        self.hit_queue.push(ev);
    }

    pub fn pending_hits(&self) -> usize {
        self.hit_queue.len()
    }

    /// Configures camera near plane for accurate linear-depth bilateral upsampling.
    pub fn set_near_plane(&mut self, near: f32) {
        self.near_plane = if near.is_finite() && near > 1e-4 { near } else { 0.05 };
    }

    /// Uploads up to 32 moving bodies so particles part and swirl in their wake.
    pub fn set_moving_bodies(&mut self, cmd: &mut Commands, bodies: &[FxBody]) -> Result<()> {
        let count = bodies.len().min(MAX_FX_BODIES);
        self.body_count = count as u32;
        if count > 0 {
            let sl = cmd.room((count * std::mem::size_of::<FxBody>()) as u64)?;
            sl.write(0, &bodies[..count]);
            cmd.copy(&sl, &self.bodies_buf, 0);
        }
        Ok(())
    }

    /// O(1) add emitter row into the pool table without allocating any GPU buffer.
    pub fn add_emitter(&mut self, desc: EmitterDesc, seed: u64, bounces: bool) -> Result<PoolEmitterHandle> {
        let Some(slot) = self.free_slots.pop() else {
            return Err("particle pool emitter table full (1024)".into());
        };
        let gen = (self.next_gen[slot as usize] & 0x3f).max(1);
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
        if self.slots.get(idx).and_then(|s| s.as_ref()).is_some_and(|s| s.gen == h.generation) {
            self.slots[idx] = None;
            let ng = self.next_gen[idx].wrapping_add(1) & 0x3f;
            self.next_gen[idx] = if ng == 0 { 1 } else { ng };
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

    /// Uploads up to 48 scene point/spot lamps into slots `0..n` of the particle light buffer.
    pub fn set_scene_lights(&mut self, cmd: &mut Commands, lights: &[FxLight]) -> Result<()> {
        let count = lights.len().min(48);
        self.scene_lights_count = count as u32;
        if count > 0 {
            let sl = cmd.room((count * std::mem::size_of::<FxLight>()) as u64)?;
            sl.write(0, &lights[..count]);
            cmd.copy(&sl, &self.lights, 0);
        }
        let csl = cmd.room(4)?;
        csl.write(0, &[self.scene_lights_count]);
        cmd.copy(&csl, &self.cnt, 8);
        Ok(())
    }

    fn make_cam(&self, view: &FxView, lod_mode: f32) -> PoolCamGpu {
        let [rx, ry, rz] = view.camera_right;
        let [ux, uy, uz] = view.camera_up;
        let fwd = [uy * rz - uz * ry, uz * rx - ux * rz, ux * ry - uy * rx];
        let co = snap_cloud_origin(view.camera_pos, fwd, CLOUD_CELL_M);
        let smoke_tex = self.flipbooks[FlipbookKind::Smoke.index()].texture;
        PoolCamGpu::from_view(
            view, self.time, co, self.near_plane, self.body_count, lod_mode,
            self.noise_3d.texture, smoke_tex, self.scene_color_tex, self.spare, self.hit_slot.slot,
        )
    }

    /// Upload dirty rows, clear cloud grids, then run spawn, sim (+ cloud splat + hist), prefix, scatter.
    pub fn step(&mut self, cmd: &mut Commands, dt: f32, view: &FxView) -> Result<()> {
        let dt = if dt.is_finite() { dt.clamp(0.0, 0.1) } else { 0.0 };
        self.time += dt;
        self.frame_seed = self.frame_seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let mut jobs = Vec::new();
        let mut total_spawns = 0u32;
        if !self.dirty_clear.is_empty() {
            for slot in std::mem::take(&mut self.dirty_clear) {
                if self.slots[slot as usize].is_some() { continue; }
                let sl = cmd.room(std::mem::size_of::<PoolRow>() as u64)?;
                sl.write(0, &[PoolRow::default()]);
                cmd.copy(&sl, &self.rows_buf, (slot as usize * std::mem::size_of::<PoolRow>()) as u64);
            }
        }
        for slot in 0..MAX_POOL_EMITTERS {
            let Some(st) = self.slots[slot].as_mut() else { continue };
            if st.dirty_row {
                let ki = FlipbookKind::for_name(&st.desc.name).index();
                let rlub_tex = self.flipbooks_rlub[ki].map_or(0, |i| i.texture);
                let bfmv_tex = self.flipbooks_bf_mv[ki].map_or(0, |i| i.texture);
                let row = pack_row(slot as u32, st.gen, st.active, st.bounces, &st.desc, st.tint, self.flipbooks[ki].texture, rlub_tex, bfmv_tex);
                let sl = cmd.room(std::mem::size_of::<PoolRow>() as u64)?;
                sl.write(0, &[row]);
                cmd.copy(&sl, &self.rows_buf, (slot * std::mem::size_of::<PoolRow>()) as u64);
                st.dirty_row = false;
            }
            if st.dirty_lut {
                let s0 = cmd.room((LUT_SAMPLES * 4) as u64)?;
                s0.write(0, &bake_size_lut(&st.desc));
                cmd.copy(&s0, &self.size_luts, (slot * LUT_SAMPLES * 4) as u64);
                let s1 = cmd.room((LUT_SAMPLES * 16) as u64)?;
                s1.write(0, &bake_color_lut(&st.desc));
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
                let seed = self.frame_seed ^ (st.seed as u32) ^ (slot as u32 * 97);
                if matches!(st.desc.name.as_str(), "explosion" | "blast_bits") {
                    push_explosion_jobs(slot as u32, n, seed, self.capacity as u32, self.spare, st.desc.name == "blast_bits", &mut jobs, &mut total_spawns);
                } else if st.desc.name == "fire" {
                    push_fire_jobs(slot as u32, n, seed, self.capacity as u32, self.spare, &mut jobs, &mut total_spawns);
                } else {
                    let count = n.min((self.capacity as u32).saturating_sub(total_spawns));
                    if count > 0 {
                        jobs.push(SpawnJob { emitter: slot as u32, count, seed, offset: total_spawns });
                        total_spawns = total_spawns.saturating_add(count);
                    }
                }
            }
        }
        let (hit_jobs, _) = self.hit_queue.drain_jobs(self.frame_seed, self.spare);
        let has_hits = !hit_jobs.is_empty();
        if has_hits {
            let sl = cmd.room((hit_jobs.len() * std::mem::size_of::<HitJob>()) as u64)?;
            sl.write(0, hit_jobs);
            cmd.copy(&sl, &self.hits_buf, 0);
            for (hi, hj) in hit_jobs.iter().enumerate() {
                let count = (hj.counts_seed[0] + hj.counts_seed[1]).min((self.capacity as u32).saturating_sub(total_spawns));
                if count == 0 { continue; }
                jobs.push(SpawnJob {
                    emitter: SPAWN_FLAG_HIT | ((hi as u32) << 10) | (self.hit_slot.slot & 0x3ff),
                    count,
                    seed: hj.counts_seed[2],
                    offset: total_spawns,
                });
                total_spawns = total_spawns.saturating_add(count);
            }
        }
        cmd.fill(&self.hist, 0);
        cmd.fill(&self.cloud_dens, 0);
        cmd.fill(&self.cloud_glow, 0);
        cmd.barrier(Commands::COPY, Commands::COMPUTE);
        let cam_addr = cmd.data(&[self.make_cam(view, 0.0)])?;
        if !jobs.is_empty() && total_spawns > 0 {
            let job_addr = cmd.data(&jobs)?;
            let sp = SpawnPush {
                rows: self.rows_buf.address, parts: self.parts.address, dead: self.dead.address,
                cnt: self.cnt.address, jobs: job_addr, cam: cam_addr, hits: self.hits_buf.address,
                job_count: jobs.len() as u32, total_spawns, cap: self.capacity as u32, pad: 0,
            };
            cmd.dispatch(&self.spawn_pipe, &sp, [total_spawns.div_ceil(64), 1, 1]);
            cmd.barrier(Commands::COMPUTE, Commands::COMPUTE);
        }
        let sm = SimPush {
            rows: self.rows_buf.address, parts: self.parts.address, dead: self.dead.address,
            cnt: self.cnt.address, slice_of: self.slice_of.address, hist: self.hist.address,
            lights: self.lights.address, cam: cam_addr,
            cloud_dens: self.cloud_dens.address, cloud_glow: self.cloud_glow.address,
            bodies: self.bodies_buf.address, dt, cap: self.capacity as u32,
            time: self.time, scene_lights: self.scene_lights_count,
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

    fn render_push(&self, cmd: &mut Commands, view: &FxView, lod_mode: f32) -> Result<RenderPush> {
        Ok(RenderPush {
            rows: self.rows_buf.address, parts: self.parts.address, sorted: self.sorted.address,
            size_luts: self.size_luts.address, col_luts: self.col_luts.address,
            lights: self.lights.address, cnt: self.cnt.address,
            cam: cmd.data(&[self.make_cam(view, lod_mode)])?,
            cloud_dens: self.cloud_dens.address, cloud_glow: self.cloud_glow.address,
        })
    }

    fn ensure_target(slot: &mut Option<(Image, [u32; 2])>, gpu: &mut Gpu, format: Format, sz: [u32; 2]) -> Result<Image> {
        match *slot {
            Some((img, cur)) if cur == sz => Ok(img),
            old => {
                if let Some((img, _)) = old { gpu.destroy_image(&img); }
                let img = gpu.image(&ImageDesc { width: sz[0], height: sz[1], format, target: true, ..Default::default() })?;
                *slot = Some((img, sz));
                Ok(img)
            }
        }
    }

    fn merge_scaled(&self, cmd: &mut Commands, target: &Image, src: Image, src_sz: [u32; 2], full_sz: [u32; 2], depth_tex: u32, step_px: u32) {
        cmd.barrier(Commands::RASTER, Commands::RASTER);
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct MergePush {
            half_tex: u32, depth_tex: u32, inv_half: [f32; 2], full_size: [f32; 2], near_plane: f32, step_px: u32,
        }
        let mpush = MergePush {
            half_tex: src.texture, depth_tex,
            inv_half: [1.0 / src_sz[0] as f32, 1.0 / src_sz[1] as f32],
            full_size: [full_sz[0] as f32, full_sz[1] as f32],
            near_plane: self.near_plane, step_px,
        };
        cmd.begin(&aero_gpu::Pass { colors: &[aero_gpu::Target::keep(target)], ..Default::default() });
        cmd.draw(&self.merge_pipe, &mpush, 3, 1);
        cmd.end();
    }

    /// Draw a subset of slices using quarter-res for near/large clouds and half-res for the rest.
    /// On `spare`, draws everything in a single quarter-res pass + merge.
    pub fn draw_slices_half(&mut self, cmd: &mut Commands, target: &Image, target_size: [u32; 2], depth_tex: u32, slices: &[u32], view: &FxView) -> Result<()> {
        if slices.is_empty() { return Ok(()); }
        let q_sz = target_size.map(|n| n.div_ceil(4).max(16));
        let q_img = Self::ensure_target(&mut self.quarter_target, cmd.gpu, self.color_format, q_sz)?;
        let mut qview = *view;
        qview.screen_size = q_sz;
        let qpush = self.render_push(cmd, &qview, 2.0)?;

        cmd.begin(&aero_gpu::Pass { colors: &[aero_gpu::Target::clear(&q_img, [0.0; 4])], ..Default::default() });
        for &s in slices {
            cmd.draw_indirect(&self.render_pipe, &qpush, &self.indirect_cmds, (s.min(31) * 16) as u64, 1);
        }
        cmd.end();
        self.merge_scaled(cmd, target, q_img, q_sz, target_size, depth_tex, 4);
        if self.spare { return Ok(()); }

        let h_sz = target_size.map(|n| n.div_ceil(2).max(16));
        let h_img = Self::ensure_target(&mut self.half_target, cmd.gpu, self.color_format, h_sz)?;
        let mut hview = *view;
        hview.screen_size = h_sz;
        let hpush = self.render_push(cmd, &hview, 1.0)?;
        cmd.barrier(Commands::RASTER, Commands::RASTER);
        cmd.begin(&aero_gpu::Pass { colors: &[aero_gpu::Target::clear(&h_img, [0.0; 4])], ..Default::default() });
        for &s in slices {
            cmd.draw_indirect(&self.render_pipe, &hpush, &self.indirect_cmds, (s.min(31) * 16) as u64, 1);
        }
        cmd.end();
        self.merge_scaled(cmd, target, h_img, h_sz, target_size, depth_tex, 2);
        Ok(())
    }

    /// Draw all live particles with quarter-res mega-cloud pass + half-res detail pass + linear merge.
    /// On `spare`, draws everything in a single quarter-res pass + merge.
    pub fn draw_all_half(&mut self, cmd: &mut Commands, target: &Image, target_size: [u32; 2], depth_tex: u32, view: &FxView) -> Result<()> {
        let q_sz = target_size.map(|n| n.div_ceil(4).max(16));
        let q_img = Self::ensure_target(&mut self.quarter_target, cmd.gpu, self.color_format, q_sz)?;
        let mut qview = *view;
        qview.screen_size = q_sz;
        let qpush = self.render_push(cmd, &qview, 2.0)?;

        cmd.begin(&aero_gpu::Pass { colors: &[aero_gpu::Target::clear(&q_img, [0.0; 4])], ..Default::default() });
        cmd.draw_indirect(&self.render_pipe, &qpush, &self.indirect_cmds, (DEPTH_SLICES * 16) as u64, 1);
        cmd.end();
        self.merge_scaled(cmd, target, q_img, q_sz, target_size, depth_tex, 4);
        if self.spare { return Ok(()); }

        let h_sz = target_size.map(|n| n.div_ceil(2).max(16));
        let h_img = Self::ensure_target(&mut self.half_target, cmd.gpu, self.color_format, h_sz)?;
        let mut hview = *view;
        hview.screen_size = h_sz;
        let hpush = self.render_push(cmd, &hview, 1.0)?;
        cmd.barrier(Commands::RASTER, Commands::RASTER);
        cmd.begin(&aero_gpu::Pass { colors: &[aero_gpu::Target::clear(&h_img, [0.0; 4])], ..Default::default() });
        cmd.draw_indirect(&self.render_pipe, &hpush, &self.indirect_cmds, (DEPTH_SLICES * 16) as u64, 1);
        cmd.end();
        self.merge_scaled(cmd, target, h_img, h_sz, target_size, depth_tex, 2);
        Ok(())
    }

    /// Draw every live particle across all emitters in a single back-to-front indirect draw call.
    pub fn draw_all(&self, cmd: &mut Commands, view: &FxView) -> Result<()> {
        let push = self.render_push(cmd, view, 0.0)?;
        cmd.draw_indirect(&self.render_pipe, &push, &self.indirect_cmds, (DEPTH_SLICES * 16) as u64, 1);
        Ok(())
    }

    /// Draw one depth slice (`0` farthest, `31` nearest) to interleave with sprites and labels.
    pub fn draw_slice(&self, cmd: &mut Commands, slice: u32, view: &FxView) -> Result<()> {
        let push = self.render_push(cmd, view, 0.0)?;
        cmd.draw_indirect(&self.render_pipe, &push, &self.indirect_cmds, (slice.min(31) * 16) as u64, 1);
        Ok(())
    }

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
        self.draw_verts(cmd, &core, view, t, true)
    }

    fn draw_verts(&self, cmd: &mut Commands, verts: &[FxRibbonVert], view: &FxView, t: f32, beam: bool) -> Result<()> {
        let cam_addr = cmd.data(&[self.make_cam(view, 0.0)])?;
        let v_addr = cmd.data(verts)?;
        let push = RibbonPush { cam: cam_addr, verts: v_addr, count: verts.len() as u32, time: t, beam_mode: beam as u32, pad: 0 };
        cmd.draw(&self.ribbon_pipe, &push, 6, (verts.len() - 1) as u32);
        Ok(())
    }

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
        if let Some((img, _)) = self.quarter_target { gpu.destroy_image(&img); }
        gpu.destroy_image(&self.noise_3d);
        for img in &self.flipbooks { gpu.destroy_image(img); }
        for img in self.flipbooks_rlub.iter().flatten() { gpu.destroy_image(img); }
        for img in self.flipbooks_bf_mv.iter().flatten() { gpu.destroy_image(img); }
        for b in [
            &self.parts, &self.dead, &self.cnt, &self.rows_buf, &self.size_luts, &self.col_luts,
            &self.slice_of, &self.hist, &self.cursor, &self.sorted, &self.indirect_cmds, &self.lights,
            &self.bodies_buf, &self.hits_buf, &self.cloud_dens, &self.cloud_glow,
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
