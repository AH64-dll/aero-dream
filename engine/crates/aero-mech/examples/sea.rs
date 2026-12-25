//! What many floating things cost: `sea BODIES THREADS`.
use aero_mech::{mech_schemas, Mechanics, Water};
use aero_math::Vec3;
use aero_script::{components::engine_schemas, Component};
use aero_world::{Value, World};
use std::time::Instant;

fn main() {
    let ask: Vec<usize> = std::env::args().skip(1).filter_map(|a| a.parse().ok()).collect();
    let (count, threads) = (ask.first().copied().unwrap_or(1000), ask.get(1).copied().unwrap_or(6));
    let mut w = World::new();
    engine_schemas().into_iter().chain(mech_schemas()).for_each(|s| { w.define(s).unwrap(); });
    let sea = w.spawn(Some("sea"));
    let add = |w: &mut World, e, c: &str| { let t = w.table_number(c).unwrap(); w.add(e, t).unwrap(); };
    add(&mut w, sea, "place");
    add(&mut w, sea, Water::NAME);
    w.set(sea, Water::NAME, "half", &Value::Vec3(Vec3::new(30.0, 2.0, 30.0))).unwrap();
    w.set(sea, Water::NAME, "wave_amp", &Value::F32(0.3)).unwrap();
    for i in 0..count {
        let e = w.spawn(None);
        add(&mut w, e, "place");
        add(&mut w, e, "body");
        let at = Vec3::new((i % 40) as f32 * 1.4 - 28.0, 3.0 + (i / 1600) as f32 * 1.5, (i / 40 % 40) as f32 * 1.4 - 28.0);
        w.set(e, "place", "position", &Value::Vec3(at)).unwrap();
        w.set(e, "body", "half", &Value::Vec3(Vec3::splat(0.3))).unwrap();
        w.set(e, "body", "shape", &Value::U32(1)).unwrap();
        w.set(e, "body", "density", &Value::F32(300.0)).unwrap();
    }
    let (pool, mut m) = (aero_jobs::Pool::new(threads), Mechanics::new());
    for round in 0..4 {
        let start = Instant::now();
        (0..60).for_each(|_| m.step(&mut w, &pool, 1.0 / 60.0));
        println!("second {round}: {:.2} ms a tick", start.elapsed().as_secs_f64() * 1000.0 / 60.0);
    }
}
