//! Benchmark for 257x257 terrain tile generation, erosion, splat, LOD meshing, and scatter.
use aero_jobs::Pool;
use aero_terrain::{
    build_lod_shape, compute_splat_weights, hydraulic_erosion, scatter_tile, thermal_erosion,
    MaterialRule, NoiseLayer, ScatterRule, TerrainTile, DEFAULT_TILE_SIZE,
};
use std::time::Instant;

fn main() {
    let pool = Pool::for_this_machine();
    let layers = [
        NoiseLayer { freq: 0.008, amp: 32.0, octaves: 4, seed: 1, ridge: false },
        NoiseLayer { freq: 0.024, amp: 10.0, octaves: 2, seed: 5, ridge: true },
    ];
    let _warm = TerrainTile::generate(0, 0, DEFAULT_TILE_SIZE, 1.0, &layers, None, &[], &pool);
    let mut best_ms = f64::MAX;
    let mut tile = _warm;
    for _ in 0..10 {
        let t0 = Instant::now();
        tile = TerrainTile::generate(0, 0, DEFAULT_TILE_SIZE, 1.0, &layers, None, &[], &pool);
        best_ms = best_ms.min(t0.elapsed().as_secs_f64() * 1000.0);
    }
    println!("generate 257x257 ({} threads, 6 octaves, best of 10): {:.3} ms", pool.threads(), best_ms);
    let one_layer = [NoiseLayer { freq: 0.008, amp: 32.0, octaves: 4, seed: 1, ridge: false }];
    let mut best_4 = f64::MAX;
    for _ in 0..10 {
        let t0 = Instant::now();
        let _t = TerrainTile::generate(0, 0, DEFAULT_TILE_SIZE, 1.0, &one_layer, None, &[], &pool);
        best_4 = best_4.min(t0.elapsed().as_secs_f64() * 1000.0);
    }
    println!("generate 257x257 ({} threads, 4 octaves, best of 10): {:.3} ms", pool.threads(), best_4);

    let t1 = Instant::now();
    thermal_erosion(&mut tile, 5, 0.35, 0.4, &pool);
    println!("thermal_erosion(5 iters): {:.2} ms", t1.elapsed().as_secs_f64() * 1000.0);

    let t2 = Instant::now();
    hydraulic_erosion(&mut tile, 2048, 42, &pool);
    println!("hydraulic_erosion(2048 drops): {:.2} ms", t2.elapsed().as_secs_f64() * 1000.0);

    let t3 = Instant::now();
    let splat = compute_splat_weights(&tile, &[MaterialRule::default(); 4]);
    println!("compute_splat_weights(4 layers): {:.2} ms", t3.elapsed().as_secs_f64() * 1000.0);

    let t4 = Instant::now();
    let mesh = build_lod_shape(&tile, 0, [0, 1, 0, 0], 1.0);
    println!("build_lod_shape(LOD0+skirt): {:.2} ms, {} tris", t4.elapsed().as_secs_f64() * 1000.0, mesh.triangles.len());

    let t5 = Instant::now();
    let props = scatter_tile(&tile, &[ScatterRule::default()], Some(&splat), 99);
    println!("scatter_tile(257x257): {:.2} ms, {} props", t5.elapsed().as_secs_f64() * 1000.0, props.len());

    let t6 = Instant::now();
    let leaves = aero_terrain::select_quadtree_leaves(
        aero_math::Vec2::new(120.0, -90.0), aero_terrain::WORLD_4KM, 128.0, 5,
    );
    println!("quadtree 4km select: {:.3} ms, {} leaves", t6.elapsed().as_secs_f64() * 1000.0, leaves.len());

    let t7 = Instant::now();
    let mut cv = aero_terrain::CaveVolume::new_solid(aero_math::Vec3::splat(-12.0), 0.75, [33, 25, 33]);
    cv.carve_capsule(aero_math::Vec3::new(-9.0, 0.0, 0.0), aero_math::Vec3::new(9.0, 0.0, 0.0), 4.0);
    let cm = cv.mesh_surface_nets();
    println!(
        "surface_nets cave(33x25x33): {:.2} ms, {} tris",
        t7.elapsed().as_secs_f64() * 1000.0,
        cm.triangles.len()
    );

    // 2M grass blade compact instance buffer sizing (16 bytes/blade = 32 MB full buffer).
    let two_m_bytes = 2_000_000usize * std::mem::size_of::<aero_terrain::PropInstance>();
    let t8 = Instant::now();
    let mut blades = Vec::with_capacity(200_000);
    for i in 0..200_000usize {
        let p = aero_math::Vec3::new((i % 500) as f32 * 0.2, 0.0, (i / 500) as f32 * 0.2);
        blades.push(aero_terrain::PropInstance::pack(p, (i as f32) * 0.13, 1.0, (i & 3) as u8));
    }
    println!(
        "pack 200k PropInstance (16B): {:.2} ms (2M full = {} MB, thinned @100m/200m = {})",
        t8.elapsed().as_secs_f64() * 1000.0,
        two_m_bytes / (1024 * 1024),
        aero_terrain::grass_thin_count(2_000_000, 100.0, 200.0)
    );
    let _ = blades;
}
