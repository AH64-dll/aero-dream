//! Data-driven particles, ribbons, beams, presets, GPU compute shader packing, and screen effects.
//!
//! ```no_run
//! use aero_fx::{presets, ParticlePool};
//! use aero_jobs::Pool;
//! let mut fx = ParticlePool::new(presets::fire(), 1);
//! fx.fill_all();
//! fx.step_parallel(1.0 / 60.0, &Pool::new(4));
//! ```
pub mod desc;
pub mod flipbook_gen;
pub mod gpu;
pub mod gpu_fx;
pub mod gpu_pool;
pub mod gpu_pool_render_sh;
pub mod gpu_pool_shaders;
pub mod gpu_pool_types;
pub mod gpu_shaders;
pub mod gpu_types;
pub mod hit;
pub mod pool;
pub mod presets;
pub mod screen;

pub use desc::{
    beam_quad_uv, flipbook_frame_count, generate_beam_points, Attractor, BeamDesc, Burst,
    CurveColor, CurveF32, EmitShape, EmitterDesc, Flipbook, HitInfo, ParticleLight, RangeF32,
    RibbonDesc, SubEmitter, SubTrigger,
};
pub use flipbook_gen::{generate_flipbook, FlipbookAtlas, FlipbookKind};
pub use gpu::{
    bytes_to_particles, pack_params, pack_particles, params_to_bytes, particles_to_bytes,
    GpuEmitterParams, GpuParticle, PARTICLE_UPDATE_GLSL,
};
pub use gpu_fx::{make_fx_view, GpuEmitter, GpuFxSystem};
pub use gpu_pool::GpuPoolFx;
pub use gpu_pool_types::{
    slice_bounds, slice_of_dist, FxBody, PoolCounters, PoolEmitterHandle, PoolParticle, PoolRow,
    DEPTH_SLICES, MAX_FX_BODIES, MAX_POOL_EMITTERS,
};
pub use hit::{
    classify_hit, HitEvent, HitJob, HitKind, HitQueue, MAT_BRICK, MAT_DIRT, MAT_FLESH, MAT_GLASS,
    MAT_METAL, MAT_STONE, MAT_WATER, MAT_WOOD, MAX_HITS_PER_TICK,
};
pub use gpu_types::{FxCounters, FxLight, FxRibbonVert, FxSubEvent, FxView};
pub use pool::{CollisionFn, ParticlePool, PendingSubEmit, RibbonPoint};
pub use screen::{ScreenFxOutput, ScreenFxState};

#[cfg(test)]
mod tests {
    use super::*;
    use aero_jobs::Pool;
    use aero_math::{Vec3, Vec4};

    #[test]
    fn cpu_and_gpu_shader_agree() {
        let mut desc = presets::portal();
        desc.max_particles = 128;
        let mut cpu = ParticlePool::new(desc.clone(), 99);
        cpu.fill_all();

        let packed_before = pack_particles(&cpu);
        let dt = 1.0 / 60.0;
        let params = pack_params(&desc, cpu.count as u32, dt);

        let compiled = aero_shader::compile_simple(
            PARTICLE_UPDATE_GLSL,
            "particle_update.comp",
            aero_shader::Stage::Compute,
        )
        .expect("compile particle update shader");
        aero_shader::validate(&compiled.spirv).expect("validate particle update shader");
        // Verify reflected std430 struct size matches our packed Rust struct (48 bytes).
        assert_eq!(compiled.reflect.bindings[0].layout.as_ref().unwrap().size, 64);

        let mut env = aero_shader::interp::DispatchEnv::new();
        env.set_buffer(0, 0, params_to_bytes(&params));
        env.set_buffer(0, 1, particles_to_bytes(&packed_before));
        aero_shader::interp::run_compute(&compiled.spirv, [2, 1, 1], &mut env)
            .expect("run particle shader on CPU interpreter");
        let gpu_after = bytes_to_particles(env.get_buffer(0, 1));

        cpu.step_parallel(dt, &Pool::new(4));
        for i in 0..cpu.count {
            let g = gpu_after[i];
            assert!((cpu.px[i] - g.pos_age[0]).abs() < 1e-4, "px[{i}] {} vs {}", cpu.px[i], g.pos_age[0]);
            assert!((cpu.py[i] - g.pos_age[1]).abs() < 1e-4, "py[{i}] {} vs {}", cpu.py[i], g.pos_age[1]);
            assert!((cpu.pz[i] - g.pos_age[2]).abs() < 1e-4, "pz[{i}] {} vs {}", cpu.pz[i], g.pos_age[2]);
            assert!((cpu.vx[i] - g.vel_life[0]).abs() < 1e-4, "vx[{i}]");
            assert!((cpu.age[i] - g.pos_age[3]).abs() < 1e-5, "age[{i}]");
            assert!((cpu.rot[i] - g.misc[1]).abs() < 1e-4, "rot[{i}]");
        }
    }

    #[test]
    fn all_12_presets_collision_subemit_and_sort() {
        for &name in presets::all_preset_names() {
            let desc = presets::by_name(name).expect("preset exists");
            let mut pool = ParticlePool::new(desc, 7);
            pool.emit_burst(16, None);
            pool.step(1.0 / 60.0, Vec3::new(0.0, 2.0, 5.0), None);
            assert!(pool.count <= pool.capacity, "preset {name}");
        }
        let mut desc = presets::sparks();
        desc.sub_emitters.push(SubEmitter { trigger: SubTrigger::OnCollision, emitter_index: 1, count: 3 });
        desc.sort_by_depth = true;
        let mut pool = ParticlePool::new(desc, 5);
        pool.emit_burst(10, Some(Vec3::new(0.0, 0.2, 0.0)));
        for k in 0..pool.count {
            pool.vy[k] = -10.0;
        }
        let floor = |_a: Vec3, b: Vec3| -> Option<HitInfo> {
            if b.y <= 0.0 {
                Some(HitInfo { pos: Vec3::new(b.x, 0.0, b.z), normal: Vec3::new(0.0, 1.0, 0.0) })
            } else {
                None
            }
        };
        pool.step(0.05, Vec3::new(0.0, 5.0, 5.0), Some(&floor));
        assert!(!pool.sub_events.is_empty(), "expected collision sub-emitter events");
        assert_eq!(pool.sort_order.len(), pool.count);
        let beam = generate_beam_points(&BeamDesc { start: Vec3::ZERO, end: Vec3::new(10.0, 0.0, 0.0), segments: 8, width: 0.1, jitter: 0.4, color: Vec4::ONE }, 3);
        assert_eq!(beam.len(), 9);
    }

    #[test]
    fn screen_effects_and_zero_nan_edge_cases() {
        let mut sx = ScreenFxState::new(1);
        sx.add_trauma(0.8);
        sx.trigger_hit_pause(0.05);
        sx.trigger_flash(Vec4::ONE, 1.0, 4.0);
        sx.trigger_chromatic(0.5, 2.0);
        sx.trigger_slow_mo(0.25, 0.2);
        let o0 = sx.step(1.0 / 60.0);
        assert!(o0.hit_paused && o0.time_scale == 0.0 && o0.flash.w > 0.0 && o0.chromatic > 0.0);
        for _ in 0..10 {
            let _ = sx.step(1.0 / 60.0);
        }
        let o1 = sx.step(1.0 / 60.0);
        assert!(!o1.hit_paused && o1.time_scale < 1.0);
        for _ in 0..120 {
            let _ = sx.step(1.0 / 60.0);
        }
        let o2 = sx.step(1.0 / 60.0);
        assert_eq!(o2.time_scale, 1.0);
        assert_eq!(o2.shake_offset, aero_math::Vec2::ZERO);

        let mut empty = ParticlePool::new(EmitterDesc { max_particles: 0, ..EmitterDesc::default() }, 0);
        empty.emit_burst(100, None);
        empty.step(f32::NAN, Vec3::ZERO, None);
        assert_eq!(empty.count, 0);
    }

    #[test]
    fn procedural_flipbooks_and_gpu_packing() {
        for kind in FlipbookKind::ALL {
            let atlas = generate_flipbook(kind, 32);
            assert_eq!(atlas.width, 128);
            assert_eq!(atlas.height, 128);
            assert_eq!(atlas.pixels.len(), 128 * 128 * 4);
            let max_a = atlas.pixels.iter().skip(3).step_by(4).copied().max().unwrap_or(0);
            let min_a = atlas.pixels.iter().skip(3).step_by(4).copied().min().unwrap_or(255);
            assert!(max_a > 120, "flipbook {kind:?} should have opaque region, max_a={max_a}");
            assert!(min_a < 40, "flipbook {kind:?} should have soft transparent border, min_a={min_a}");
        }
        let desc = presets::fire();
        let (cfg, attrs, rules) = gpu_types::pack_config(&desc, 1.0 / 60.0, 0.5, 0, 0.72, 0.0);
        assert_eq!(cfg.counts[0], desc.max_particles as u32);
        assert_eq!(attrs.len(), desc.attractors.len());
        assert_eq!(rules.len(), desc.sub_emitters.len());
        assert_eq!(std::mem::size_of::<gpu_types::FxConfig>(), 208);
        assert_eq!(std::mem::size_of::<gpu_types::FxCameraGpu>(), 240);
        assert_eq!(std::mem::size_of::<gpu_types::SpawnPush>(), 80);
        assert_eq!(std::mem::size_of::<gpu_types::SimPush>(), 80);
        assert_eq!(std::mem::size_of::<gpu_types::RenderPush>(), 72);
        assert_eq!(std::mem::size_of::<gpu_types::RibbonPush>(), 32);
        let size_lut = gpu_types::bake_size_lut(&desc);
        let col_lut = gpu_types::bake_color_lut(&desc);
        assert_eq!(size_lut.len(), gpu_types::LUT_SAMPLES);
        assert_eq!(col_lut.len(), gpu_types::LUT_SAMPLES);
        assert!((col_lut[0][0] - 1.0).abs() < 1e-4);
    }
}
