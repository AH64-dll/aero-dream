//! Benchmark for 10,000 resting bodies synced through `aero-mech`.

use aero_jobs::Pool;
use aero_math::Vec3;
use aero_mech::Mechanics;
use aero_script::components::engine_schemas;
use aero_world::{Value, World};
use std::time::Instant;

fn main() {
    let pool = Pool::new(6);
    let mut w = World::new();
    for s in engine_schemas() {
        w.define(s).unwrap();
    }
    let pt = w.table_number("place").unwrap();
    let bt = w.table_number("body").unwrap();
    let floor = w.spawn(Some("floor"));
    w.add(floor, pt).unwrap();
    w.add(floor, bt).unwrap();
    w.set(floor, "place", "position", &Value::Vec3(Vec3::new(0.0, -0.5, 0.0))).unwrap();
    w.set(floor, "body", "kind", &Value::U32(0)).unwrap();
    w.set(floor, "body", "shape", &Value::U32(1)).unwrap();
    w.set(floor, "body", "half", &Value::Vec3(Vec3::new(300.0, 0.5, 300.0))).unwrap();

    for i in 0..10_000 {
        let e = w.spawn(None);
        w.add(e, pt).unwrap();
        w.add(e, bt).unwrap();
        let x = (i % 100) as f32 * 2.0 - 100.0;
        let z = (i / 100) as f32 * 2.0 - 100.0;
        w.set(e, "place", "position", &Value::Vec3(Vec3::new(x, 0.5, z))).unwrap();
        w.set(e, "body", "kind", &Value::U32(2)).unwrap();
        w.set(e, "body", "shape", &Value::U32(1)).unwrap();
        w.set(e, "body", "half", &Value::Vec3(Vec3::splat(0.5))).unwrap();
    }

    let mut mech = Mechanics::new();
    let dt = 1.0 / 60.0;
    for _ in 0..90 {
        mech.step(&mut w, &pool, dt);
    }
    let t0 = Instant::now();
    for _ in 0..200 {
        mech.step(&mut w, &pool, dt);
    }
    let rest_ms = t0.elapsed().as_secs_f64() * 1000.0 / 200.0;
    println!("aero-mech 10000 bodies at rest (no script edits): {rest_ms:.4} ms/tick");

    // Also measure worst case where a script touches 1 unrelated Place entity every tick.
    let marker = w.spawn(Some("marker"));
    w.add(marker, pt).unwrap();
    let t1 = Instant::now();
    for k in 0..60 {
        w.set(marker, "place", "position", &Value::Vec3(Vec3::new(k as f32, 10.0, 0.0))).unwrap();
        mech.step(&mut w, &pool, dt);
    }
    let dirty_ms = t1.elapsed().as_secs_f64() * 1000.0 / 60.0;
    println!("aero-mech 10000 bodies at rest (1 unrelated Place edit/tick): {dirty_ms:.4} ms/tick");

    // 100 edited Place entities per tick (unrelated props) alongside 10,000 resting bodies.
    let mut markers = Vec::with_capacity(100);
    for _ in 0..100 {
        let m = w.spawn(None);
        w.add(m, pt).unwrap();
        markers.push(m);
    }
    mech.step(&mut w, &pool, dt);
    let t2 = Instant::now();
    for k in 0..100 {
        for (i, &m) in markers.iter().enumerate() {
            w.set(m, "place", "position", &Value::Vec3(Vec3::new((k + i) as f32, 10.0, i as f32)))
                .unwrap();
        }
        mech.step(&mut w, &pool, dt);
    }
    let dirty100_ms = t2.elapsed().as_secs_f64() * 1000.0 / 100.0;
    println!("aero-mech 10000 bodies at rest (100 Place edits/tick): {dirty100_ms:.4} ms/tick");
}
