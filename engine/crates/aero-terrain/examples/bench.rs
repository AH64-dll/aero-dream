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
}
