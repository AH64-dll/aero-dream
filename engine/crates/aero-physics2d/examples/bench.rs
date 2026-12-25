//! Benchmarks for `aero-physics2d`: 5,000 falling boxes and 10,000 raycasts.

use aero_jobs::Pool;
use aero_math::{Rng, Vec2};
use aero_physics2d::*;
use std::time::Instant;

fn main() {
    let dt = 1.0 / 60.0;
    for threads in [1usize, 6] {
        let pool = Pool::new(threads);
        let mut w = World2D::new(WorldSettings2D::default());
        let floor = w.add_shape(Shape2D::box_shape(Vec2::new(150.0, 0.5)).unwrap());
        w.add_body(BodyDesc2D::static_body(floor, Vec2::new(0.0, -0.5))).unwrap();
        let bx = w.add_shape(Shape2D::box_shape(Vec2::splat(0.4)).unwrap());
        let mut rng = Rng::new(77);
        for i in 0..5000 {
            let x = (i % 100) as f32 * 0.95 - 47.0;
            let y = 0.5 + (i / 100) as f32 * 0.95 + rng.range(0.0, 0.05);
            let mut bd = BodyDesc2D::dynamic(bx, Vec2::new(x, y));
            bd.angle = rng.range(-0.02, 0.02);
            w.add_body(bd).unwrap();
        }
        for _ in 0..10 { w.step(&pool, dt); }
        let t0 = Instant::now();
        for _ in 0..20 { w.step(&pool, dt); }
        let falling_ms = t0.elapsed().as_secs_f64() * 1000.0 / 20.0;
        for _ in 0..150 { w.step(&pool, dt); }
        let t1 = Instant::now();
        for _ in 0..30 { w.step(&pool, dt); }
        let piled_ms = t1.elapsed().as_secs_f64() * 1000.0 / 30.0;
        let asleep = (1..=5000).filter(|&i| w.is_asleep(BodyId2D { index: i, gen: 1 }) == Some(true)).count();
        println!(
            "2D 5000 boxes ({threads}t): falling {falling_ms:.2} ms/tick \
| piled {piled_ms:.2} ms/tick ({asleep}/5000 asleep)"
        );

        if threads == 6 {
            let rays: Vec<(Vec2, Vec2, f32)> = (0..10_000).map(|i| {
                let mut rr = Rng::new(500 + i as u64);
                (Vec2::new(rr.range(-50.0, 50.0), 60.0), -Vec2::Y, 80.0)
            }).collect();
            let mut out = Vec::new();
            let tr = Instant::now();
            w.raycast_batch(&pool, &rays, &QueryFilter2D::default(), &mut out);
            let ms = tr.elapsed().as_secs_f64() * 1000.0;
            println!("2D 10000 raycasts (6t): {ms:.2} ms");
        }
    }

    // Realistic 10-layer pile of 5,000 boxes (500 wide x 10 high) for partial-sleep benchmark.
    for threads in [1usize, 6] {
        let pool = Pool::new(threads);
        let mut w = World2D::new(WorldSettings2D::default());
        let floor = w.add_shape(Shape2D::box_shape(Vec2::new(300.0, 0.5)).unwrap());
        w.add_body(BodyDesc2D::static_body(floor, Vec2::new(0.0, -0.5))).unwrap();
        let bx = w.add_shape(Shape2D::box_shape(Vec2::splat(0.4)).unwrap());
        let mut rng = Rng::new(77);
        for i in 0..5000 {
            let x = (i % 500) as f32 * 0.95 - 237.0;
            let y = 0.5 + (i / 500) as f32 * 0.90 + rng.range(0.0, 0.03);
            w.add_body(BodyDesc2D::dynamic(bx, Vec2::new(x, y))).unwrap();
        }
        for _ in 0..180 { w.step(&pool, dt); }
        let t1 = Instant::now();
        for _ in 0..30 { w.step(&pool, dt); }
        let ms = t1.elapsed().as_secs_f64() * 1000.0 / 30.0;
        let asleep = (1..=5000)
            .filter(|&i| w.is_asleep(BodyId2D { index: i, gen: 1 }) == Some(true))
            .count();
        println!("2D 5000 boxes 10-layer pile ({threads}t): {ms:.2} ms/tick ({asleep}/5000 asleep)");
    }
    let pool = Pool::new(6);
    let mut wa = World2D::new(WorldSettings2D { enable_sleeping: false, ..WorldSettings2D::default() });
    let fl = wa.add_shape(Shape2D::box_shape(Vec2::new(300.0, 0.5)).unwrap());
    wa.add_body(BodyDesc2D::static_body(fl, Vec2::new(0.0, -0.5))).unwrap();
    let bx = wa.add_shape(Shape2D::box_shape(Vec2::splat(0.4)).unwrap());
    let mut rng = Rng::new(77);
    for i in 0..5000 {
        let x = (i % 500) as f32 * 0.95 - 237.0;
        let y = 0.5 + (i / 500) as f32 * 0.90 + rng.range(0.0, 0.03);
        wa.add_body(BodyDesc2D::dynamic(bx, Vec2::new(x, y))).unwrap();
    }
    for _ in 0..180 { wa.step(&pool, dt); }
    let t1 = Instant::now();
    for _ in 0..30 { wa.step(&pool, dt); }
    let ms = t1.elapsed().as_secs_f64() * 1000.0 / 30.0;
    println!("2D 5000 boxes 10-layer pile awake (6t): {ms:.2} ms/tick");
}
