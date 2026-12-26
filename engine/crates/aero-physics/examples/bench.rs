//! Benchmarks: 5,000 falling/piled boxes (with phase table), 10,000 rays, 1,000 ragdolls.

use aero_jobs::Pool;
use aero_math::{Quat, Ray, Rng, Vec3};
use aero_physics::*;
use std::time::Instant;

fn print_phases(label: &str, t: &StepTimings) {
    let reuse_pct = if t.pairs_tested > 0 {
        100.0 * t.pairs_reused as f64 / t.pairs_tested as f64
    } else {
        0.0
    };
    println!(
        "  {label}: total {:.2} ms | bp {:.2} | cache {:.2} | np {:.2} | color {:.2} \
| solve {:.2} | ccd {:.2} | tree {:.2} | sleep {:.2} | pairs {} ({:.1}% reused) | weld {}/{}",
        t.total_ms, t.broadphase_ms, t.pair_cache_ms, t.narrowphase_ms, t.coloring_ms,
        t.solver_ms, t.ccd_ms, t.tree_update_ms, t.sleeping_ms, t.pairs_tested, reuse_pct, t.welded_bodies, t.weld_clusters,
    );
}

fn add_timings(acc: &mut StepTimings, t: StepTimings) {
    acc.broadphase_ms += t.broadphase_ms;
    acc.pair_cache_ms += t.pair_cache_ms;
    acc.narrowphase_ms += t.narrowphase_ms;
    acc.coloring_ms += t.coloring_ms;
    acc.solver_ms += t.solver_ms;
    acc.ccd_ms += t.ccd_ms;
    acc.tree_update_ms += t.tree_update_ms;
    acc.sleeping_ms += t.sleeping_ms;
    acc.total_ms += t.total_ms;
    acc.pairs_tested += t.pairs_tested;
    acc.pairs_reused += t.pairs_reused; acc.weld_clusters += t.weld_clusters; acc.welded_bodies += t.welded_bodies;
}

fn avg_timings(mut acc: StepTimings, n: usize) -> StepTimings {
    let d = n as f64;
    acc.broadphase_ms /= d;
    acc.pair_cache_ms /= d;
    acc.narrowphase_ms /= d;
    acc.coloring_ms /= d;
    acc.solver_ms /= d;
    acc.ccd_ms /= d;
    acc.tree_update_ms /= d;
    acc.sleeping_ms /= d;
    acc.total_ms /= d;
    acc.pairs_tested /= n;
    acc.pairs_reused /= n; acc.weld_clusters /= n; acc.welded_bodies /= n;
    acc
}

fn main() {
    let dt = 1.0 / 60.0;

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
            bd.rotation = Quat::from_euler(
                rng.range(-0.02, 0.02), rng.range(-0.2, 0.2), rng.range(-0.02, 0.02),
            );
            w.add_body(bd).unwrap();
        }
        // Falling phase (ticks 10..30).
        for _ in 0..10 { w.step(&pool, dt); }
        let mut fall_acc = StepTimings::default();
        for _ in 0..20 { add_timings(&mut fall_acc, w.step_timed(&pool, dt)); }
        let fall_avg = avg_timings(fall_acc, 20);

        // Awake piled phase (disable sleeping temporarily to measure touching awake pile).
        for _ in 0..90 { w.step(&pool, dt); }
        let mut w_awake = World::new(WorldSettings { enable_sleeping: false, ..WorldSettings::default() });
        let f_a = w_awake.add_shape(Shape::cuboid(Vec3::new(100.0, 0.5, 100.0)).unwrap());
        w_awake.add_body(BodyDesc::static_body(f_a, Vec3::new(0.0, -0.5, 0.0))).unwrap();
        let b_a = w_awake.add_shape(Shape::cuboid(Vec3::splat(0.5)).unwrap());
        let mut rng_a = Rng::new(77);
        for i in 0..5000 {
            let x = (i % 25) as f32 * 1.15 - 13.8;
            let z = ((i / 25) % 25) as f32 * 1.15 - 13.8;
            let y = 0.6 + (i / 625) as f32 * 1.2 + rng_a.range(0.0, 0.05);
            let mut bd = BodyDesc::dynamic(b_a, Vec3::new(x, y, z));
            bd.rotation = Quat::from_euler(
                rng_a.range(-0.02, 0.02), rng_a.range(-0.2, 0.2), rng_a.range(-0.02, 0.02),
            );
            w_awake.add_body(bd).unwrap();
        }
        for _ in 0..180 { w_awake.step(&pool, dt); }
        let mut awake_acc = StepTimings::default();
        for _ in 0..30 { add_timings(&mut awake_acc, w_awake.step_timed(&pool, dt)); }
        let awake_avg = avg_timings(awake_acc, 30);

        // Sleep-enabled piled phase (ticks 180..240).
        for _ in 0..140 { w.step(&pool, dt); }
        let asleep = (1..=5000)
            .filter(|&i| w.is_asleep(BodyId { index: i, gen: 1 }) == Some(true))
            .count();
        println!(
            "5000 boxes ({threads}t): falling {:.2} ms | awake_pile {:.2} ms | sleep {asleep}/5000 @4s",
            fall_avg.total_ms, awake_avg.total_ms,
        );
        if threads == 6 {
            print_phases("falling  (6t)", &fall_avg);
            print_phases("piled    (6t)", &awake_avg);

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
            w_awake.raycast_batch(&pool, &rays, &f, &mut out);
            let ray_ms = tr.elapsed().as_secs_f64() * 1000.0;
            let hits = out.iter().filter(|h| h.is_some()).count();
            println!("10000 raycasts (6t): {ray_ms:.2} ms ({hits} hits)");

            // Dense interlocked brick-pattern pile of 5,000 boxes (awake + sleep).
            let mut wd = World::new(WorldSettings { enable_sleeping: false, ..WorldSettings::default() });
            let fd = wd.add_shape(Shape::cuboid(Vec3::new(100.0, 0.5, 100.0)).unwrap());
            wd.add_body(BodyDesc::static_body(fd, Vec3::new(0.0, -0.5, 0.0))).unwrap();
            let bd_sh = wd.add_shape(Shape::cuboid(Vec3::new(0.65, 0.45, 0.45)).unwrap());
            let mut rd = Rng::new(314);
            for i in 0..5000 {
                let layer = i / 500;
                let row = (i % 500) / 25;
                let col = i % 25;
                let stagger = if (layer & 1) == 1 { 0.65 } else { 0.0 };
                let x = col as f32 * 1.32 - 16.0 + stagger;
                let z = row as f32 * 0.94 - 9.0 + if (layer & 2) != 0 { 0.35 } else { 0.0 };
                let y = 0.45 + layer as f32 * 0.905;
                let mut bd = BodyDesc::dynamic(bd_sh, Vec3::new(x, y, z));
                bd.rotation = Quat::from_euler(0.0, rd.range(-0.01, 0.01), 0.0);
                wd.add_body(bd).unwrap();
            }
            for _ in 0..180 { wd.step(&pool, dt); }
            let mut d_acc = StepTimings::default();
            for _ in 0..30 { add_timings(&mut d_acc, wd.step_timed(&pool, dt)); }
            let d_avg = avg_timings(d_acc, 30);
            print_phases("dense_pile(6t)", &d_avg);
        }
    }

    // 1,000 ragdolls (11,000 bodies, 10,000 joints).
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
    println!(
        "1000 ragdolls (11000 bodies, 6t): awake {rag_awake_ms:.2} ms/tick \
| asleep {rag_asleep_ms:.4} ms/tick"
    );

    // Single ragdoll 2 m drop check (4 s).
    for (label, rot) in [("upright", Quat::IDENTITY), ("tilted", Quat::from_euler(0.25, 0.0, 0.15))] {
        let mut ws = World::new(WorldSettings::default());
        let f = ws.add_shape(Shape::cuboid(Vec3::new(40.0, 0.5, 40.0)).unwrap());
        ws.add_body(BodyDesc::static_body(f, Vec3::new(0.0, -0.5, 0.0))).unwrap();
        let rag = Ragdoll::build(&mut ws, &tmpl, Vec3::new(0.0, 2.0, 0.0), rot, 1).unwrap();
        let mut slept_at = None;
        for step in 1..=240 {
            ws.step(&pool, dt);
            if slept_at.is_none() && rag.bodies.iter().all(|&b| ws.is_asleep(b) == Some(true)) {
                slept_at = Some(step as f32 * dt);
            }
        }
        let asleep = rag.bodies.iter().filter(|&&b| ws.is_asleep(b) == Some(true)).count();
        let max_v = rag.bodies.iter()
            .map(|&b| ws.linear_velocity(b).unwrap().length()).fold(0.0f32, f32::max);
        let max_w = rag.bodies.iter()
            .map(|&b| ws.angular_velocity(b).unwrap().length()).fold(0.0f32, f32::max);
        println!(
            "ragdoll 2m drop ({label}): {asleep}/11 asleep @4s | slept_at={slept_at:?} \
| max_v={max_v:.4} max_w={max_w:.4}"
        );
    }
}
