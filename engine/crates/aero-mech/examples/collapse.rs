//! Times what a street of houses costs while blasts take it apart: `cargo run --release -p aero-mech --example collapse [HOUSES] [THREADS]`.
use aero_jobs::Pool;
use aero_math::Vec3;
use aero_mech::Mechanics;
use aero_world::{Entity, Value, World};
use std::time::Instant;

fn put(w: &mut World, at: Vec3, half: Vec3, breaks: Option<&str>) -> Entity {
    let e = w.spawn(None);
    for t in ["place", "body"] {
        w.add(e, w.table_number(t).unwrap()).unwrap();
    }
    w.set(e, "place", "position", &Value::Vec3(at)).unwrap();
    w.set(e, "body", "kind", &Value::U32(0)).unwrap();
    w.set(e, "body", "shape", &Value::U32(1)).unwrap();
    w.set(e, "body", "half", &Value::Vec3(half)).unwrap();
    w.set(e, "body", "density", &Value::F32(2000.0)).unwrap();
    if let Some(kind) = breaks {
        w.add(e, w.table_number("breakable").unwrap()).unwrap();
        let kind = w.texts.put(kind);
        w.set(e, "breakable", "kind", &Value::Text(kind)).unwrap();
        w.set(e, "breakable", "strength", &Value::F32(3.0)).unwrap();
    }
    e
}

fn main() {
    let mut args = std::env::args().skip(1).filter_map(|a| a.parse().ok());
    let houses: usize = args.next().unwrap_or(12);
    let pool = Pool::new(args.next().unwrap_or(6));
    let mut w = World::new();
    for s in aero_script::components::engine_schemas() {
        w.define(s).unwrap();
    }
    for s in aero_mech::mech_schemas() {
        w.define(s).unwrap();
    }
    put(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(300.0, 0.5, 300.0), None);
    let spot = |i: usize| Vec3::new((i % 4) as f32 * 9.0, 0.0, (i / 4) as f32 * 9.0);
    for i in 0..houses {
        let at = spot(i);
        for (p, h) in [
            (Vec3::new(-2.0, 1.5, 0.0), Vec3::new(0.15, 1.5, 2.5)),
            (Vec3::new(2.0, 1.5, 0.0), Vec3::new(0.15, 1.5, 2.5)),
            (Vec3::new(0.0, 1.5, 2.35), Vec3::new(1.85, 1.5, 0.15)),
            (Vec3::new(0.0, 3.1, 0.0), Vec3::new(2.15, 0.1, 2.5)),
        ] {
            put(&mut w, at + p, h, Some(["stone", "brick"][i % 2]));
        }
    }
    let mut m = Mechanics::new();
    let run = |w: &mut World, m: &mut Mechanics, name: &str, ticks: usize| {
        let (mut all, mut worst) = (0.0, 0.0f64);
        let mut parts = [0.0f64; 9];
        for _ in 0..ticks {
            let start = Instant::now();
            m.step(w, &pool, 1.0 / 60.0);
            w.end_tick();
            let ms = start.elapsed().as_secs_f64() * 1e3;
            all += ms;
            worst = worst.max(ms);
            let t = m.timings;
            let now = [ms - t.total_ms, t.total_ms, t.broadphase_ms, t.pair_cache_ms, t.narrowphase_ms, t.coloring_ms, t.solver_ms, t.tree_update_ms, t.sleeping_ms];
            parts.iter_mut().zip(now).for_each(|(p, n)| *p += n / ticks as f64);
        }
        let (bodies, moving) = m.body_counts();
        println!("{name}: mean {:.2} ms, worst {worst:.2} ms, {bodies} bodies, {moving} moving", all / ticks as f64);
        println!("    own {:.2}, physics {:.2}: broad {:.2} cache {:.2} contacts {:.2} colours {:.2} solver {:.2} tree {:.2} sleep {:.2}",
            parts[0], parts[1], parts[2], parts[3], parts[4], parts[5], parts[6], parts[7], parts[8]);
    };
    run(&mut w, &mut m, "first", 1);
    run(&mut w, &mut m, "standing", 60);
    for i in 0..houses {
        for x in [-1.5, 1.5] {
            let e = w.spawn(None);
            for t in ["place", "blast"] {
                w.add(e, w.table_number(t).unwrap()).unwrap();
            }
            w.set(e, "place", "position", &Value::Vec3(spot(i) + Vec3::new(x, 0.8, 0.0))).unwrap();
            w.set(e, "blast", "power", &Value::F32(30.0)).unwrap();
            w.set(e, "blast", "go", &Value::U32(1)).unwrap();
        }
    }
    for k in 0..8 {
        run(&mut w, &mut m, &format!("blast {k}"), 1);
    }
    for k in 0..4 {
        run(&mut w, &mut m, &format!("after {}", k * 60), 60);
    }
}
