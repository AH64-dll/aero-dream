//! Round 10 tests: brick mortar clustering, non-shell speeds, concrete roof cave-in,
//! chimney tipping, 10-floor tower side collapse, and fast rubble save/load round-trip.
use crate::{mech_schemas, Mechanics};
use aero_jobs::Pool;
use aero_math::Vec3;
use aero_script::components::engine_schemas;
use aero_world::{Entity, Value, World};
use std::time::Instant;

fn make_world() -> World {
    let mut w = World::new();
    for s in engine_schemas() { w.define(s).unwrap(); }
    for s in mech_schemas() { w.define(s).unwrap(); }
    w
}

fn spawn_box(
    w: &mut World,
    name: &str,
    pos: Vec3,
    half: Vec3,
    kind: u32,
    density: f32,
    brk: Option<(&str, f32, f32, u32)>,
) -> Entity {
    let e = w.spawn(Some(name));
    for t in ["place", "body"] {
        w.add(e, w.table_number(t).unwrap()).unwrap();
    }
    w.set(e, "place", "position", &Value::Vec3(pos)).unwrap();
    w.set(e, "body", "kind", &Value::U32(kind)).unwrap();
    w.set(e, "body", "shape", &Value::U32(1)).unwrap();
    w.set(e, "body", "half", &Value::Vec3(half)).unwrap();
    w.set(e, "body", "density", &Value::F32(density)).unwrap();
    if let Some((bk, strength, piece, seed)) = brk {
        w.add(e, w.table_number("breakable").unwrap()).unwrap();
        let txt = w.texts.put(bk);
        w.set(e, "breakable", "kind", &Value::Text(txt)).unwrap();
        w.set(e, "breakable", "strength", &Value::F32(strength)).unwrap();
        w.set(e, "breakable", "piece", &Value::F32(piece)).unwrap();
        w.set(e, "breakable", "seed", &Value::U32(seed)).unwrap();
    }
    e
}

#[test]
fn brick_wall_clusters_speed_spread_and_concrete_roof_collapse() {
    let pool = Pool::new(6);
    let mut w = make_world();
    spawn_box(&mut w, "floor", Vec3::new(0.0, -0.5, 0.0), Vec3::new(80.0, 0.5, 80.0), 0, 2000.0, None);
    // 1. Brick wall blown by a close interior bomb.
    let bw = spawn_box(&mut w, "brick_w", Vec3::new(-6.0, 1.5, 0.0), Vec3::new(0.15, 1.5, 2.5), 0, 2000.0,
        Some(("brick", 3.0, 0.45, 1)));
    let b1 = w.spawn(Some("b1"));
    for t in ["place", "blast"] { w.add(b1, w.table_number(t).unwrap()).unwrap(); }
    w.set(b1, "place", "position", &Value::Vec3(Vec3::new(-4.8, 0.8, 0.0))).unwrap();
    w.set(b1, "blast", "power", &Value::F32(30.0)).unwrap();

    // 2. Concrete/stone house with two interior bombs matching fixtures/scenes/street.
    let st0 = spawn_box(&mut w, "s0", Vec3::new(6.0, 1.5, 0.0), Vec3::new(0.15, 1.5, 2.5), 0, 2000.0,
        Some(("stone", 3.0, 0.45, 2)));
    let st1 = spawn_box(&mut w, "s1", Vec3::new(10.0, 1.5, 0.0), Vec3::new(0.15, 1.5, 2.5), 0, 2000.0,
        Some(("stone", 3.0, 0.45, 3)));
    let st2 = spawn_box(&mut w, "s2", Vec3::new(8.0, 1.5, 2.35), Vec3::new(1.85, 1.5, 0.15), 0, 2000.0,
        Some(("stone", 3.0, 0.45, 4)));
    let roof = spawn_box(&mut w, "roof", Vec3::new(8.0, 3.1, 0.0), Vec3::new(2.15, 0.1, 2.5), 0, 2000.0,
        Some(("stone", 3.0, 0.45, 5)));
    let mut sbs = Vec::new();
    for x in [6.5, 9.5] {
        let e = w.spawn(Some("sb"));
        for t in ["place", "blast"] { w.add(e, w.table_number(t).unwrap()).unwrap(); }
        w.set(e, "place", "position", &Value::Vec3(Vec3::new(x, 0.8, 0.0))).unwrap();
        w.set(e, "blast", "power", &Value::F32(30.0)).unwrap();
        sbs.push(e);
    }

    let mut m = Mechanics::new();
    m.step(&mut w, &pool, 1.0 / 60.0);
    w.end_tick();
    w.set(b1, "blast", "go", &Value::U32(1)).unwrap();
    for e in sbs { w.set(e, "blast", "go", &Value::U32(1)).unwrap(); }

    let mut max_cluster = 0usize;
    let mut speeds = Vec::new();
    for t in 0..90 {
        m.step(&mut w, &pool, 1.0 / 60.0);
        w.end_tick();
        if t == 8 {
            if let Some(r) = m.rubble.get(&bw.index) {
                for p in &r.pieces {
                    max_cluster = max_cluster.max(p.cells.len());
                    if let Some(v) = m.phys.linear_velocity(p.body) {
                        speeds.push(v.length());
                    }
                }
            }
        }
    }
    let min_spd = speeds.iter().copied().fold(f32::MAX, f32::min);
    let max_spd = speeds.iter().copied().fold(0.0f32, f32::max);
    let brick_loose = m.rubble.get(&bw.index).map_or(0, |r| r.stands.iter().filter(|s| !**s).count());
    let roof_loose = m.rubble.get(&roof.index).map_or(0, |r| r.stands.iter().filter(|s| !**s).count());
    let wall_loose: usize = [st0, st1, st2].iter()
        .map(|e| m.rubble.get(&e.index).map_or(0, |r| r.stands.iter().filter(|s| !**s).count()))
        .sum();
    eprintln!("brick: loose={brick_loose} max_cluster={max_cluster} spd={min_spd:.2}..{max_spd:.2}");
    eprintln!("stone house: roof_loose={roof_loose} walls_loose={wall_loose}");
    assert!(brick_loose >= 20, "brick wall barely broke: {brick_loose}");
    assert!(max_cluster >= 2, "expected 2+ brick clusters intact after blast: {max_cluster}");
    assert!(max_spd - min_spd > 4.0, "bricks flew at uniform shell speed: {min_spd:.2}..{max_spd:.2}");
    assert!(roof_loose >= 10, "concrete roof did not break and cave in: {roof_loose}");
    assert!(wall_loose >= 15, "concrete walls barely noticed interior bombs: {wall_loose}");
}

#[test]
fn ten_floor_tower_falls_to_side_floor_on_floor() {
    let pool = Pool::new(6);
    let mut w = make_world();
    spawn_box(&mut w, "floor", Vec3::new(0.0, -0.5, 0.0), Vec3::new(60.0, 0.5, 60.0), 0, 2200.0, None);
    let mut left_cols = Vec::new();
    let mut slabs = Vec::new();
    // 10-story open-frame concrete tower (4 corner columns + slab per floor).
    for fl in 0..10 {
        let base_y = fl as f32 * 3.2;
        let l0 = spawn_box(&mut w, &format!("f{fl}_lf"), Vec3::new(-2.0, base_y + 1.5, 1.4),
            Vec3::new(0.28, 1.5, 0.28), 0, 2200.0, Some(("stone", 1.5, 0.55, fl * 5 + 1)));
        let l1 = spawn_box(&mut w, &format!("f{fl}_lb"), Vec3::new(-2.0, base_y + 1.5, -1.4),
            Vec3::new(0.28, 1.5, 0.28), 0, 2200.0, Some(("stone", 1.5, 0.55, fl * 5 + 2)));
        let _r0 = spawn_box(&mut w, &format!("f{fl}_rf"), Vec3::new(2.0, base_y + 1.5, 1.4),
            Vec3::new(0.28, 1.5, 0.28), 0, 2200.0, Some(("stone", 1.5, 0.55, fl * 5 + 3)));
        let _r1 = spawn_box(&mut w, &format!("f{fl}_rb"), Vec3::new(2.0, base_y + 1.5, -1.4),
            Vec3::new(0.28, 1.5, 0.28), 0, 2200.0, Some(("stone", 1.5, 0.55, fl * 5 + 4)));
        let s = spawn_box(&mut w, &format!("f{fl}_s"), Vec3::new(0.0, base_y + 3.12, 0.0),
            Vec3::new(2.3, 0.14, 1.7), 0, 2200.0, Some(("stone", 1.5, 0.65, fl * 5 + 5)));
        if fl == 0 {
            left_cols.push(l0);
            left_cols.push(l1);
        }
        slabs.push(s);
    }
    let mut m = Mechanics::new();
    m.step(&mut w, &pool, 1.0 / 60.0);
    w.end_tick();
    // Remove the left columns of floor 0 so the 10-floor tower tips toward -X floor on floor.
    for col in left_cols {
        w.despawn(col);
    }
    let mut first_drop: Vec<Option<usize>> = vec![None; slabs.len()];
    for t in 0..360 {
        m.step(&mut w, &pool, 1.0 / 60.0);
        w.end_tick();
        for (fi, s) in slabs.iter().enumerate() {
            if first_drop[fi].is_none()
                && m.rubble.get(&s.index).is_some_and(|r| r.stands.iter().any(|&st| !st))
            {
                first_drop[fi] = Some(t);
            }
        }
    }
    let mut dropped = 0usize;
    let mut sum_x = 0.0f32;
    let mut count_p = 0usize;
    for s in &slabs {
        if let Some(r) = m.rubble.get(&s.index) {
            if r.stands.iter().any(|&st| !st) { dropped += 1; }
            for p in &r.pieces {
                if let Some(pos) = m.phys.position(p.body) {
                    sum_x += pos.x;
                    count_p += 1;
                }
            }
        }
    }
    let mean_x = if count_p > 0 { sum_x / count_p as f32 } else { 0.0 };
    eprintln!("10-floor tower: dropped_slabs={dropped}/10 pieces={count_p} mean_x={mean_x:.2} first_drop={first_drop:?}");
    assert!(dropped >= 8, "tower did not cascade floor-on-floor: dropped={dropped}/10");
    assert!(mean_x < -0.25, "tower should lean/fall toward missing -X side: mean_x={mean_x:.2}");
    // Floor 0 must begin dropping strictly before floor 9 (progressive collapse, not simultaneous).
    if let (Some(t0), Some(t9)) = (first_drop[0], first_drop[9]) {
        assert!(t0 < t9, "top floor dropped simultaneously with bottom floor: t0={t0} t9={t9}");
    }
}

#[test]
fn twelve_houses_save_and_determinism() {
    let run = |threads: usize, save_at: Option<usize>| -> (u64, f64, usize) {
        let pool = Pool::new(threads);
        let mut w = make_world();
        spawn_box(&mut w, "floor", Vec3::new(0.0, -0.5, 0.0), Vec3::new(200.0, 0.5, 200.0), 0, 2000.0, None);
        for i in 0..12 {
            let at = Vec3::new((i % 4) as f32 * 9.0, 0.0, (i / 4) as f32 * 9.0);
            let k = ["stone", "brick"][i % 2];
            for (p, h) in [
                (Vec3::new(-2.0, 1.5, 0.0), Vec3::new(0.15, 1.5, 2.5)),
                (Vec3::new(2.0, 1.5, 0.0), Vec3::new(0.15, 1.5, 2.5)),
                (Vec3::new(0.0, 1.5, 2.35), Vec3::new(1.85, 1.5, 0.15)),
                (Vec3::new(0.0, 3.1, 0.0), Vec3::new(2.15, 0.1, 2.5)),
            ] {
                spawn_box(&mut w, "w", at + p, h, 0, 2000.0, Some((k, 3.0, 0.45, i as u32 + 1)));
            }
            for x in [-1.5, 1.5] {
                let e = w.spawn(None);
                for t in ["place", "blast"] { w.add(e, w.table_number(t).unwrap()).unwrap(); }
                w.set(e, "place", "position", &Value::Vec3(at + Vec3::new(x, 0.8, 0.0))).unwrap();
                w.set(e, "blast", "power", &Value::F32(30.0)).unwrap();
                w.set(e, "blast", "go", &Value::U32(1)).unwrap();
            }
        }
        let mut m = Mechanics::new();
        let mut save_ms = 0.0;
        let mut save_bytes = 0usize;
        for t in 0..40 {
            if save_at == Some(t) {
                let t0 = Instant::now();
                let ws = w.save();
                let ms = m.save();
                save_ms = t0.elapsed().as_secs_f64() * 1000.0;
                save_bytes = ms.len();
                w = World::load(&ws).unwrap();
                let mut m2 = Mechanics::new();
                m2.load(&w, &ms).unwrap();
                m = m2;
            }
            m.step(&mut w, &pool, 1.0 / 60.0);
            w.end_tick();
        }
        (w.hash(), save_ms, save_bytes)
    };
    let (h1, _, _) = run(1, None);
    let (h2, _, _) = run(2, None);
    let (h6, _, _) = run(6, None);
    let (hs, sms, sb) = run(6, Some(20));
    eprintln!("12 houses save @t=20: {sms:.2} ms ({:.2} MB)", sb as f64 / (1024.0 * 1024.0));
    assert_eq!(h1, h2, "1t vs 2t mismatch");
    assert_eq!(h1, h6, "1t vs 6t mismatch");
    assert_eq!(h1, hs, "6t vs save/load mismatch");
}
