//! Benchmark for 1,000 steered walkers in `aero-minds` on 1 and 6 threads.

use aero_jobs::Pool;
use aero_math::Vec3;
use aero_minds::{minds_schemas, Goal, Minds};
use aero_script::components::engine_schemas;
use aero_script::Component;
use aero_world::{Value, World};
use std::time::Instant;

fn main() {
    let dt = 1.0 / 60.0;
    for threads in [1usize, 6] {
        let pool = Pool::new(threads);
        let mut w = World::new();
        for s in engine_schemas() { w.define(s).unwrap(); }
        for s in minds_schemas() { w.define(s).unwrap(); }
        let pt = w.table_number("place").unwrap();
        let bt = w.table_number("body").unwrap();
        let wt = w.table_number("walker").unwrap();
        let gt = w.table_number(Goal::NAME).unwrap();

        let floor = w.spawn(Some("floor"));
        w.add(floor, pt).unwrap();
        w.add(floor, bt).unwrap();
        w.set(floor, "place", "position", &Value::Vec3(Vec3::new(0.0, -0.5, 0.0))).unwrap();
        w.set(floor, "body", "kind", &Value::U32(0)).unwrap();
        w.set(floor, "body", "shape", &Value::U32(1)).unwrap();
        w.set(floor, "body", "half", &Value::Vec3(Vec3::new(40.0, 0.5, 40.0))).unwrap();

        for i in 0..1000 {
            let e = w.spawn(None);
            w.add(e, pt).unwrap();
            w.add(e, wt).unwrap();
            w.add(e, gt).unwrap();
            let x = (i % 40) as f32 * 1.5 - 30.0;
            let z = (i / 40) as f32 * 1.5 - 18.0;
            w.set(e, "place", "position", &Value::Vec3(Vec3::new(x, 0.0, z))).unwrap();
            w.set(e, "goal", "position", &Value::Vec3(Vec3::new(-x, 0.0, -z))).unwrap();
            w.set(e, "goal", "speed", &Value::F32(3.5)).unwrap();
        }

        let mut minds = Minds::new();
        minds.flush_nav(&w, &pool);
        // Warm up initial repaths in batches so steady-state steering is measured cleanly.
        for _ in 0..12 { minds.step(&mut w, &pool, dt); }
        let t0 = Instant::now();
        for _ in 0..60 { minds.step(&mut w, &pool, dt); }
        let ms = t0.elapsed().as_secs_f64() * 1000.0 / 60.0;
        println!("aero-minds 1000 walkers ({threads}t): {ms:.3} ms/tick");
    }
}
