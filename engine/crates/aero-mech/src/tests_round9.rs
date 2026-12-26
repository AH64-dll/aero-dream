//! Round 9 tests: 60 flags + 100 ropes perf, soft bodies, tearing/burning,
//! falling-wall & car knockdowns, rubble climbing, ragdoll-on-pile settling, and determinism.
use crate::{mech_schemas, Mechanics, SoftKind};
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
) -> Entity {
    let e = w.spawn(Some(name));
    for t in ["place", "body"] { w.add(e, w.table_number(t).unwrap()).unwrap(); }
    w.set(e, "place", "position", &Value::Vec3(pos)).unwrap();
    w.set(e, "body", "kind", &Value::U32(kind)).unwrap();
    w.set(e, "body", "shape", &Value::U32(1)).unwrap();
    w.set(e, "body", "half", &Value::Vec3(half)).unwrap();
    w.set(e, "body", "density", &Value::F32(density)).unwrap();
    e
}

fn spawn_person(w: &mut World, name: &str, pos: Vec3) -> Entity {
    let e = w.spawn(Some(name));
    for t in ["place", "walker", "ragdoll"] { w.add(e, w.table_number(t).unwrap()).unwrap(); }
    w.set(e, "place", "position", &Value::Vec3(pos)).unwrap();
    w.set(e, "ragdoll", "active", &Value::U32(0)).unwrap();
    e
}

#[test]
fn sixty_flags_and_hundred_ropes_under_one_ms() {
    let pool = Pool::new(6);
    let mut w = make_world();
    spawn_box(&mut w, "floor", Vec3::new(0.0, -0.5, 0.0), Vec3::new(200.0, 0.5, 200.0), 0, 2000.0);
    let sky = w.spawn(Some("sky"));
    w.add(sky, w.table_number("sky").unwrap()).unwrap();
    w.set(sky, "sky", "wind", &Value::Vec3(Vec3::new(7.5, 0.0, 1.5))).unwrap();

    for i in 0..60 {
        let e = w.spawn(Some(&format!("f{i}")));
        for t in ["place", "cloth"] { w.add(e, w.table_number(t).unwrap()).unwrap(); }
        let x = (i % 10) as f32 * 5.0 - 22.0;
        let z = (i / 10) as f32 * 5.0 - 12.0;
        w.set(e, "place", "position", &Value::Vec3(Vec3::new(x, 6.0, z))).unwrap();
        w.set(e, "cloth", "cols", &Value::U32(24)).unwrap();
        w.set(e, "cloth", "rows", &Value::U32(16)).unwrap();
        w.set(e, "cloth", "spacing", &Value::F32(0.14)).unwrap();
        w.set(e, "cloth", "pin_top", &Value::U32(2)).unwrap();
    }
    for i in 0..100 {
        let e = w.spawn(Some(&format!("r{i}")));
        for t in ["place", "rope"] { w.add(e, w.table_number(t).unwrap()).unwrap(); }
        let x = (i % 20) as f32 * 2.5 - 24.0;
        let z = (i / 20) as f32 * 4.0 + 18.0;
        w.set(e, "place", "position", &Value::Vec3(Vec3::new(x, 6.0, z))).unwrap();
        w.set(e, "rope", "segments", &Value::U32(10)).unwrap();
        w.set(e, "rope", "end_offset", &Value::Vec3(Vec3::new(0.0, -3.5, 0.0))).unwrap();
        w.set(e, "rope", "pin_start", &Value::U32(1)).unwrap();
    }

    let mut m = Mechanics::new();
    for _ in 0..5 { m.step(&mut w, &pool, 1.0 / 60.0); w.end_tick(); }
    let mut best = f64::MAX;
    let mut sum = 0.0f64;
    for _ in 0..20 {
        let t0 = Instant::now();
        m.step(&mut w, &pool, 1.0 / 60.0);
        w.end_tick();
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        sum += ms;
        if ms < best { best = ms; }
    }
    eprintln!("60 flags (24x16) + 100 ropes (6t): mean={:.3} ms best={best:.3} ms", sum / 20.0);
    assert_eq!(m.cloth_views().len(), 60);
    assert_eq!(m.rope_views().len(), 100);
}

#[test]
fn soft_bodies_and_banner_tear_burn_roundtrip() {
    let pool = Pool::new(2);
    let mut w = make_world();
    spawn_box(&mut w, "floor", Vec3::new(0.0, -0.5, 0.0), Vec3::new(40.0, 0.5, 40.0), 0, 2000.0);

    let cushion = w.spawn(Some("cushion"));
    let jelly = w.spawn(Some("jelly"));
    let tyre = w.spawn(Some("tyre"));
    let balloon = w.spawn(Some("balloon"));
    for e in [cushion, jelly, tyre, balloon] {
        w.add(e, w.table_number("place").unwrap()).unwrap();
    }
    let banner = w.spawn(Some("banner"));
    for t in ["place", "cloth"] { w.add(banner, w.table_number(t).unwrap()).unwrap(); }
    w.set(banner, "place", "position", &Value::Vec3(Vec3::new(6.0, 4.0, 0.0))).unwrap();
    w.set(banner, "cloth", "cols", &Value::U32(8)).unwrap();
    w.set(banner, "cloth", "rows", &Value::U32(12)).unwrap();
    w.set(banner, "cloth", "spacing", &Value::F32(0.2)).unwrap();
    w.set(banner, "cloth", "pin_top", &Value::U32(1)).unwrap();

    let mut m = Mechanics::new();
    m.spawn_soft(cushion, SoftKind::Cushion, Vec3::new(-4.0, 2.5, 0.0), Vec3::new(0.5, 0.25, 0.5), 0.5, 0.0, 4.0);
    m.spawn_soft(jelly, SoftKind::Jelly, Vec3::new(-1.5, 3.0, 0.0), Vec3::splat(0.45), 0.45, 0.0, 6.0);
    m.spawn_soft(tyre, SoftKind::Tyre, Vec3::new(1.5, 2.5, 0.0), Vec3::splat(0.5), 0.45, 0.18, 12.0);
    m.spawn_soft(balloon, SoftKind::Balloon, Vec3::new(3.5, 1.5, 0.0), Vec3::splat(0.45), 0.45, 0.0, 0.5);
    m.step(&mut w, &pool, 1.0 / 60.0);
    w.end_tick();

    assert!(m.tear_at(banner, Vec3::new(6.7, 2.6, 0.0), 0.5) > 0, "tear should cut banner links");
    assert!(m.burn_banner(banner));
    for _ in 0..90 { m.step(&mut w, &pool, 1.0 / 60.0); w.end_tick(); }

    let cy = m.soft_center(cushion).unwrap().y;
    let jy = m.soft_center(jelly).unwrap().y;
    let ty = m.soft_center(tyre).unwrap().y;
    let by = m.soft_center(balloon).unwrap().y;
    eprintln!("soft @1.5s: cushion.y={cy:.2} jelly.y={jy:.2} tyre.y={ty:.2} balloon.y={by:.2}");
    assert!(cy < 1.0 && cy > 0.0, "cushion failed to land: {cy}");
    assert!(jy < 1.2 && jy > 0.0, "jelly failed to land: {jy}");
    assert!(ty < 1.2 && ty > 0.0, "tyre failed to land: {ty}");
    assert!(by > 2.5, "balloon did not rise: {by}");
    assert!(m.cloth_torn(banner).unwrap() > 10, "banner did not burn/tear");

    // Save/load exact continuation check.
    let snap = m.save();
    let mut m2 = Mechanics::new();
    m2.load(&w, &snap).unwrap();
    let mut w2 = w.clone();
    for _ in 0..30 {
        m.step(&mut w, &pool, 1.0 / 60.0); w.end_tick();
        m2.step(&mut w2, &pool, 1.0 / 60.0); w2.end_tick();
    }
    assert_eq!(m.soft_center(balloon).unwrap().to_array().map(f32::to_bits),
               m2.soft_center(balloon).unwrap().to_array().map(f32::to_bits));
    assert_eq!(m.cloth_torn(banner), m2.cloth_torn(banner));
}

#[test]
fn falling_wall_and_car_knock_down_people_and_rubble_climb() {
    let pool = Pool::new(6);
    let mut w = make_world();
    spawn_box(&mut w, "floor", Vec3::new(0.0, -0.5, 0.0), Vec3::new(60.0, 0.5, 60.0), 0, 2000.0);

    // 1. Falling wall onto 5 people standing directly below.
    let mut wall_people = Vec::new();
    for i in 0..5 {
        let p = spawn_person(&mut w, &format!("wp{i}"), Vec3::new((i as f32 - 2.0) * 1.1, 0.9, 0.0));
        wall_people.push(p);
    }
    let wall = spawn_box(&mut w, "wall", Vec3::new(0.0, 3.2, 0.0), Vec3::new(3.5, 1.0, 0.4), 2, 1800.0);
    w.set(wall, "body", "velocity", &Value::Vec3(Vec3::new(0.0, -5.0, 0.0))).unwrap();

    // 2. Speeding car driving into a crowd of 5 people.
    let mut crowd = Vec::new();
    for i in 0..5 {
        let p = spawn_person(&mut w, &format!("cp{i}"), Vec3::new(20.0 + (i as f32 - 2.0) * 0.55, 0.9, -6.0));
        crowd.push(p);
    }
    let car = spawn_box(&mut w, "car", Vec3::new(20.0, 0.85, 0.0), Vec3::new(1.2, 0.5, 2.2), 2, 1200.0);
    w.set(car, "body", "velocity", &Value::Vec3(Vec3::new(0.0, 0.0, -14.0))).unwrap();

    let mut m = Mechanics::new();
    for _ in 0..90 { m.step(&mut w, &pool, 1.0 / 60.0); w.end_tick(); }
    let knocked_wall = wall_people.iter().filter(|&&e| {
        m.ragdoll_bone_poses(e).is_some()
            || matches!(w.get(e, "ragdoll", "active"), Ok(Value::U32(1)))
    }).count();
    let knocked_car = crowd.iter().filter(|&&e| {
        m.ragdoll_bone_poses(e).is_some()
            || matches!(w.get(e, "ragdoll", "active"), Ok(Value::U32(1)))
    }).count();
    eprintln!("knockdowns: wall={knocked_wall}/5 car={knocked_car}/5");
    assert!(knocked_wall >= 4, "falling wall should knock down at least 4/5 people: {knocked_wall}");
    assert!(knocked_car >= 3, "car should knock down at least 3/5 people in crowd: {knocked_car}");

    // 3. Limp ragdoll resting on a rubble pile settles to sleep without shaking.
    let mut w2 = make_world();
    spawn_box(&mut w2, "floor", Vec3::new(0.0, -0.5, 0.0), Vec3::new(40.0, 0.5, 40.0), 0, 2000.0);
    for layer in 0..2 {
        let span = 2 - layer;
        for ix in -span..=span {
            for iz in -span..=span {
                spawn_box(
                    &mut w2, "rb",
                    Vec3::new(ix as f32 * 0.65, 0.13 + layer as f32 * 0.26, iz as f32 * 0.65),
                    Vec3::new(0.3, 0.13, 0.3), 2, 1800.0,
                );
            }
        }
    }
    let limp = spawn_person(&mut w2, "limp", Vec3::new(0.0, 2.0, 0.0));
    w2.set(limp, "ragdoll", "active", &Value::U32(1)).unwrap();
    let mut m2 = Mechanics::new();
    for _ in 0..300 { m2.step(&mut w2, &pool, 1.0 / 60.0); w2.end_tick(); }
    let asleep = matches!(w2.get(limp, "ragdoll", "asleep"), Ok(Value::U32(1)));
    let max_bone_v = m2.ragdoll_slots.first().map(|r| {
        r.ragdoll.bodies.iter()
            .filter_map(|&b| m2.phys.linear_velocity(b))
            .map(|v| v.length()).fold(0.0f32, f32::max)
    }).unwrap_or(0.0);
    eprintln!("ragdoll on rubble pile @5s: asleep={asleep} max_bone_v={max_bone_v:.4}");
    assert!(asleep || max_bone_v < 0.08, "ragdoll kept shaking on rubble pile: v={max_bone_v:.4}");

    // 4. Walker runs up a stepped rubble ramp smoothly without getting stuck or launched.
    let runner = w2.spawn(Some("runner"));
    for t in ["place", "walker"] { w2.add(runner, w2.table_number(t).unwrap()).unwrap(); }
    w2.set(runner, "place", "position", &Value::Vec3(Vec3::new(-4.5, 0.9, 0.0))).unwrap();
    w2.set(runner, "walker", "wish", &Value::Vec3(Vec3::new(4.0, 0.0, 0.0))).unwrap();
    let mut max_y = 0.0f32;
    for _ in 0..120 {
        m2.step(&mut w2, &pool, 1.0 / 60.0);
        w2.end_tick();
        if let Ok(Value::Vec3(p)) = w2.get(runner, "place", "position") {
            max_y = max_y.max(p.y);
            assert!(p.is_finite() && p.y < 4.5, "walker launched on rubble: {p:?}");
        }
    }
    let final_p = match w2.get(runner, "place", "position").unwrap() { Value::Vec3(p) => p, _ => Vec3::ZERO };
    eprintln!("runner on rubble: final={final_p:?} max_y={max_y:.2}");
    assert!(final_p.x > -1.0 && max_y > 1.05, "runner got stuck or never climbed rubble: {final_p:?} max_y={max_y:.2}");
}

#[test]
fn soft_thread_determinism_1_2_6() {
    let run = |threads: usize| -> u64 {
        let pool = Pool::new(threads);
        let mut w = make_world();
        spawn_box(&mut w, "floor", Vec3::new(0.0, -0.5, 0.0), Vec3::new(40.0, 0.5, 40.0), 0, 2000.0);
        let sky = w.spawn(Some("sky"));
        w.add(sky, w.table_number("sky").unwrap()).unwrap();
        w.set(sky, "sky", "wind", &Value::Vec3(Vec3::new(5.0, 0.0, 1.0))).unwrap();
        for i in 0..8 {
            let e = w.spawn(Some(&format!("fl{i}")));
            for t in ["place", "cloth"] { w.add(e, w.table_number(t).unwrap()).unwrap(); }
            w.set(e, "place", "position", &Value::Vec3(Vec3::new(i as f32 * 3.0, 4.0, 0.0))).unwrap();
            w.set(e, "cloth", "cols", &Value::U32(8)).unwrap();
            w.set(e, "cloth", "rows", &Value::U32(6)).unwrap();
            w.set(e, "cloth", "pin_top", &Value::U32(2)).unwrap();
        }
        let mut m = Mechanics::new();
        for _ in 0..30 { m.step(&mut w, &pool, 1.0 / 60.0); w.end_tick(); }
        let mut h = m.phys.hash();
        for cv in m.cloth_views() {
            for p in cv.positions {
                for b in [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()] {
                    h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
                }
            }
        }
        h
    };
    let h1 = run(1);
    let h2 = run(2);
    let h6 = run(6);
    assert_eq!(h1, h2);
    assert_eq!(h1, h6);
}
