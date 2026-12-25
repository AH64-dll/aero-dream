//! Benchmarks: 5,000 falling boxes, 10,000 batched raycasts, and 1,000 sleeping ragdolls.

use aero_jobs::Pool;
use aero_math::{Quat, Ray, Rng, Vec3};
use aero_physics::*;
use std::time::Instant;

fn main() {
    let dt = 1.0 / 60.0;

    // 1. 5,000 falling boxes (measure falling + piled/settled on 1, 2, 6 threads).
    for threads in [1usize, 2, 6] {
        let pool = Pool::new(threads);
        let mut w = World::new(WorldSettings::default());
        let floor = w.add_shape(Shape::cuboid(Vec3::new(100.0, 0.5, 100.0)).unwrap());
        w.add_body(BodyDesc::static_body(floor, Vec3::new(0.0, -0.5, 0.0))).unwrap();
        let bx = w.add_shape(Shape::cuboid(Vec3::splat(0.5)).unwrap());
        let mut rng = Rng::new(77);
        for i in 0..5000 {
            let x = (i % 25) as f32 * 1.15 - 13.8;
            let z = ((i / 25) % 25) as f32 * 1.15 - 13.8;
            let y = 0.6 + (i / 625) as f32 * 1.2 + rng.range(0.0, 0.05);
            let mut bd = BodyDesc::dynamic(bx, Vec3::new(x, y, z));
            bd.rotation = Quat::from_euler(rng.range(-0.02, 0.02), rng.range(-0.2, 0.2), rng.range(-0.02, 0.02));
            w.add_body(bd).unwrap();
        }
        // Falling phase (ticks 10..20)
        for _ in 0..10 { w.step(&pool, dt); }
        let t0 = Instant::now();
        for _ in 0..20 { w.step(&pool, dt); }
        let falling_ms = t0.elapsed().as_secs_f64() * 1000.0 / 20.0;

        // Settle/pile phase (wait until tick 180, measure 30 ticks)
        for _ in 0..150 { w.step(&pool, dt); }
        let t1 = Instant::now();
        for _ in 0..30 { w.step(&pool, dt); }
        let piled_ms = t1.elapsed().as_secs_f64() * 1000.0 / 30.0;
        let asleep = (1..=5000).filter(|&i| w.is_asleep(BodyId { index: i, gen: 1 }) == Some(true)).count();
        println!("5000 boxes ({threads}t): falling {falling_ms:.2} ms/tick | piled {piled_ms:.2} ms/tick ({asleep}/5000 asleep)");

        if threads == 6 {
            // 2. 10,000 raycasts against the 5,000-box pile
            let rays: Vec<(Ray, f32)> = (0..10_000).map(|i| {
                let mut rr = Rng::new(1000 + i as u64);
                (Ray {
                    origin: Vec3::new(rr.range(-15.0, 15.0), 30.0, rr.range(-15.0, 15.0)),
                    direction: -Vec3::Y,
                }, 40.0)
            }).collect();
            let mut out = Vec::new();
            let f = QueryFilter::default();
            let tr = Instant::now();
            w.raycast_batch(&pool, &rays, &f, &mut out);
            let ray_ms = tr.elapsed().as_secs_f64() * 1000.0;
            let hits = out.iter().filter(|h| h.is_some()).count();
            println!("10000 raycasts (6t): {ray_ms:.2} ms ({hits} hits)");
        }
    }

    // 3. 1,000 ragdolls (11,000 bodies, 10,000 joints): measure both awake and truly asleep.
    let pool = Pool::new(6);
    let mut wr = World::new(WorldSettings::default());
    let floor = wr.add_shape(Shape::cuboid(Vec3::new(200.0, 0.5, 200.0)).unwrap());
    wr.add_body(BodyDesc::static_body(floor, Vec3::new(0.0, -0.5, 0.0))).unwrap();
    let tmpl = Ragdoll::humanoid_template(1.0);
    let mut all_bones = Vec::with_capacity(11_000);
    for i in 0..1000 {
        let x = (i % 40) as f32 * 3.0 - 60.0;
        let z = (i / 40) as f32 * 3.0 - 37.5;
        let rag = Ragdoll::build(&mut wr, &tmpl, Vec3::new(x, 0.0, z), Quat::IDENTITY, i as u32 + 1).unwrap();
        all_bones.extend_from_slice(&rag.bodies);
    }
    let ta = Instant::now();
    for _ in 0..10 { wr.step(&pool, dt); }
    let rag_awake_ms = ta.elapsed().as_secs_f64() * 1000.0 / 10.0;
    for &b in &all_bones { wr.sleep_body(b); }
    let t2 = Instant::now();
    for _ in 0..60 { wr.step(&pool, dt); }
    let rag_asleep_ms = t2.elapsed().as_secs_f64() * 1000.0 / 60.0;
    println!("1000 ragdolls (11000 bodies, 6t): awake {rag_awake_ms:.2} ms/tick | asleep {rag_asleep_ms:.4} ms/tick");
}
