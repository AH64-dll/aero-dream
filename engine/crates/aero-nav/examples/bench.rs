use aero_jobs::Pool;
use aero_math::{IVec2, Vec2, Vec3};
use aero_nav::{build_navmesh, find_path, Grid2D, NavBuildInput, NavConfig, OrcaAgent, OrcaSim, QueryFilter};
use std::time::Instant;

fn main() {
    let mut verts = Vec::new();
    let mut indices = Vec::new();
    let mut areas = Vec::new();
    // 64x64 m arena with grid tiles.
    verts.extend_from_slice(&[
        Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 64.0),
        Vec3::new(64.0, 0.0, 64.0), Vec3::new(64.0, 0.0, 0.0),
    ]);
    indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    areas.extend_from_slice(&[0, 0]);
    for i in 0..8 {
        let x = 8.0 + i as f32 * 6.0;
        let base = verts.len() as u32;
        verts.extend_from_slice(&[
            Vec3::new(x, 3.0, 10.0), Vec3::new(x, 3.0, 42.0),
            Vec3::new(x + 1.0, 3.0, 42.0), Vec3::new(x + 1.0, 3.0, 10.0),
        ]);
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        areas.extend_from_slice(&[0, 0]);
    }
    let input = NavBuildInput { vertices: &verts, indices: &indices, areas: &areas };
    let cfg = NavConfig { cell_size: 0.5, tile_cells: 32, ..NavConfig::default() };
    for threads in [1usize, 6] {
        let pool = Pool::new(threads);
        let t0 = Instant::now();
        let mesh = build_navmesh(&pool, &input, &cfg).unwrap();
        println!(
            "navmesh build 64x64m ({threads} threads): {:.3} ms ({} tiles, {} polys)",
            t0.elapsed().as_secs_f64() * 1000.0, mesh.tiles.len(), mesh.poly_count()
        );
        let t1 = Instant::now();
        let mut found = 0;
        for _ in 0..100 {
            if find_path(&mesh, Vec3::new(2.0, 0.0, 20.0), Vec3::new(62.0, 0.0, 20.0), &QueryFilter::default()).is_some() {
                found += 1;
            }
        }
        println!("  path query x100 ({found} ok): {:.3} us/query", t1.elapsed().as_secs_f64() * 1_000_000.0 / 100.0);
    }

    let mut agents: Vec<OrcaAgent> = (0..1000)
        .map(|i| {
            let x = (i % 32) as f32 * 1.4;
            let z = (i / 32) as f32 * 1.4;
            let goal = Vec2::new(45.0 - x, 45.0 - z).normalize() * 1.5;
            OrcaAgent { id: i, pos: Vec2::new(x, z), vel: goal, pref_vel: goal, radius: 0.35, max_speed: 2.0 }
        })
        .collect();
    for threads in [1usize, 6] {
        let pool = Pool::new(threads);
        let mut sim = OrcaSim::new(4.0, 2.0);
        let mut copy = agents.clone();
        let t0 = Instant::now();
        for _ in 0..20 {
            sim.step(&pool, &mut copy, &[], 0.05);
        }
        println!("ORCA 1,000 agents ({threads} threads): {:.3} ms/tick", t0.elapsed().as_secs_f64() * 1000.0 / 20.0);
    }
    agents.clear();

    let mut g = Grid2D::new(128, 128);
    for y in 10..110 { g.set_blocked(64, y, true); }
    let t0 = Instant::now();
    let (_, cj) = g.find_path_jps(IVec2::new(10, 60), IVec2::new(118, 60)).unwrap();
    let tj = t0.elapsed().as_secs_f64() * 1000.0;
    let t1 = Instant::now();
    let (_, ca) = g.find_path_astar(IVec2::new(10, 60), IVec2::new(118, 60)).unwrap();
    let ta = t1.elapsed().as_secs_f64() * 1000.0;
    println!("128x128 grid: JPS={tj:.3} ms (cost {cj:.2}) vs A*={ta:.3} ms (cost {ca:.2})");
}
