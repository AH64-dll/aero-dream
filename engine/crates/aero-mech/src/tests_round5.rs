//! Round-5 integration tests: walker sensors (incl. save/load), sleep zeroing, idle cost,
//! rubble sleeping, blast-triggered ragdolls without dynamic bodies, and water in dug pits.

use crate::*;
use aero_jobs::Pool;
use aero_math::Vec3;
use aero_script::components::engine_schemas;
use aero_script::{Component, Place};
use aero_world::{Entity, Value, World};
use std::time::Instant;

const DT: f32 = 1.0 / 60.0;

fn new_world() -> World {
    let mut w = World::new();
    for s in engine_schemas() { w.define(s).unwrap(); }
    for s in mech_schemas() { w.define(s).unwrap(); }
    w
}

fn spawn_box(w: &mut World, pos: Vec3, half: Vec3, kind: u32) -> Entity {
    let e = w.spawn(None);
    w.add(e, w.table_number("place").unwrap()).unwrap();
    w.add(e, w.table_number("body").unwrap()).unwrap();
    w.set(e, "place", "position", &Value::Vec3(pos)).unwrap();
    w.set(e, "body", "kind", &Value::U32(kind)).unwrap();
    w.set(e, "body", "shape", &Value::U32(1)).unwrap();
    w.set(e, "body", "half", &Value::Vec3(half)).unwrap();
    e
}

#[test]
fn walker_sets_off_sensors_and_persists_across_save_load() {
    for threads in [1, 4] {
        let pool = Pool::new(threads);
        let mut w = new_world();
        let mut m = Mechanics::new();
        spawn_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(60.0, 0.5, 60.0), 0);
        let sens = spawn_box(&mut w, Vec3::new(3.0, 1.0, 0.0), Vec3::new(1.0, 1.5, 2.0), 0);
        w.set(sens, "body", "sensor", &Value::U32(1)).unwrap();
        let walker = w.spawn(None);
        w.add(walker, w.table_number("place").unwrap()).unwrap();
        w.add(walker, w.table_number("walker").unwrap()).unwrap();
        w.set(walker, "place", "position", &Value::Vec3(Vec3::new(0.0, 0.9, 0.0))).unwrap();
        w.set(walker, "walker", "wish", &Value::Vec3(Vec3::new(4.0, 0.0, 0.0))).unwrap();

        let (mut enters, mut leaves) = (0usize, 0usize);
        let mut saved = None;
        for t in 0..90 {
            m.step(&mut w, &pool, DT);
            for ev in w.events.now() {
                let name = w.texts.get(ev.kind);
                if name == "enter" && ev.source == sens && ev.target == walker { enters += 1; }
                if name == "leave" && ev.source == sens && ev.target == walker { leaves += 1; }
            }
            w.end_tick();
            if enters == 1 && leaves == 0 && saved.is_none() && t > 30 {
                saved = Some((w.clone(), m.save()));
            }
        }
        assert_eq!(enters, 1, "t={threads}: expected 1 enter (source=sensor,target=walker), got {enters}");
        assert_eq!(leaves, 1, "t={threads}: expected 1 leave (source=sensor,target=walker), got {leaves}");

        // Load while inside the sensor: must NOT re-emit enter, MUST emit leave on exit.
        let (mut w2, bytes) = saved.expect("never captured mid-sensor save");
        let mut m2 = Mechanics::new();
        m2.load(&w2, &bytes).unwrap();
        let (mut e2, mut l2) = (0usize, 0usize);
        for _ in 0..60 {
            m2.step(&mut w2, &pool, DT);
            for ev in w2.events.now() {
                let name = w2.texts.get(ev.kind);
                if name == "enter" && ev.source == sens && ev.target == walker { e2 += 1; }
                if name == "leave" && ev.source == sens && ev.target == walker { l2 += 1; }
            }
            w2.end_tick();
        }
        assert_eq!(e2, 0, "t={threads}: re-emitted enter after load while still inside");
        assert_eq!(l2, 1, "t={threads}: missing leave after load when walking out");

        // Despawning a sensor OR a walker while overlapping must emit `leave` with source=sensor.
        for despawn_sensor in [true, false] {
            let mut wd = new_world();
            let mut md = Mechanics::new();
            spawn_box(&mut wd, Vec3::new(0.0, -0.5, 0.0), Vec3::new(20.0, 0.5, 20.0), 0);
            let sd = spawn_box(&mut wd, Vec3::new(0.0, 1.0, 0.0), Vec3::new(2.0, 2.0, 2.0), 0);
            wd.set(sd, "body", "sensor", &Value::U32(1)).unwrap();
            let wk = wd.spawn(None);
            wd.add(wk, wd.table_number("place").unwrap()).unwrap();
            wd.add(wk, wd.table_number("walker").unwrap()).unwrap();
            wd.set(wk, "place", "position", &Value::Vec3(Vec3::new(0.0, 0.9, 0.0))).unwrap();
            md.step(&mut wd, &pool, DT);
            wd.end_tick();
            if despawn_sensor { wd.despawn(sd); } else { wd.despawn(wk); }
            md.step(&mut wd, &pool, DT);
            let got_leave = wd.events.now().iter().any(|ev| {
                wd.texts.get(ev.kind) == "leave" && ev.source == sd && ev.target == wk
            });
            assert!(got_leave, "t={threads} despawn_sensor={despawn_sensor}: missing leave");
        }
    }
}

#[test]
fn sleeping_bodies_have_exact_zero_velocity_and_spin_in_world() {
    for threads in [1, 4] {
        let pool = Pool::new(threads);
        let mut w = new_world();
        let mut m = Mechanics::new();
        spawn_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(60.0, 0.5, 60.0), 0);
        let b = spawn_box(&mut w, Vec3::new(0.0, 0.5, 0.0), Vec3::splat(0.4), 2);
        let mut slept_tick = None;
        for t in 0..90 {
            m.step(&mut w, &pool, DT);
            if slept_tick.is_none() && m.body_of(b).and_then(|id| m.phys.is_asleep(id)) == Some(true) {
                slept_tick = Some(t);
            }
            w.end_tick();
        }
        let bid = m.body_of(b).unwrap();
        assert!(slept_tick.is_some_and(|t| t <= 75), "t={threads}: box slept too late: {slept_tick:?}");
        assert_eq!(m.phys.is_asleep(bid), Some(true), "box did not sleep");
        assert_eq!(m.phys.linear_velocity(bid), Some(Vec3::ZERO));
        assert_eq!(m.phys.angular_velocity(bid), Some(Vec3::ZERO));
        let v = match w.get(b, "body", "velocity").unwrap() { Value::Vec3(v) => v, _ => panic!() };
        let sp = match w.get(b, "body", "spin").unwrap() { Value::Vec3(v) => v, _ => panic!() };
        assert_eq!(v, Vec3::ZERO, "world Body.velocity non-zero after sleep: {v:?}");
        assert_eq!(sp, Vec3::ZERO, "world Body.spin non-zero after sleep: {sp:?}");
    }
}

#[test]
fn blast_triggers_ragdoll_even_without_dynamic_bodies() {
    let pool = Pool::new(2);
    let mut w = new_world();
    let mut m = Mechanics::new();
    spawn_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(60.0, 0.5, 60.0), 0);
    let hero = w.spawn(None);
    w.add(hero, w.table_number("place").unwrap()).unwrap();
    w.add(hero, w.table_number("walker").unwrap()).unwrap();
    w.add(hero, w.table_number(RagdollRig::NAME).unwrap()).unwrap();
    w.set(hero, "place", "position", &Value::Vec3(Vec3::new(0.0, 0.9, 0.0))).unwrap();
    let bomb = w.spawn(None);
    w.add(bomb, w.table_number("place").unwrap()).unwrap();
    w.add(bomb, w.table_number(Blast::NAME).unwrap()).unwrap();
    w.set(bomb, "place", "position", &Value::Vec3(Vec3::new(-2.2, 0.5, 0.0))).unwrap();
    w.set(bomb, Blast::NAME, "power", &Value::F32(25.0)).unwrap();
    m.step(&mut w, &pool, DT);
    w.end_tick();
    w.set(bomb, Blast::NAME, "go", &Value::U32(1)).unwrap();
    m.step(&mut w, &pool, DT);
    w.end_tick();
    assert!(m.ragdoll_bone_poses(hero).is_some(), "blast failed to spawn ragdoll");
    let poses = m.ragdoll_bone_poses(hero).unwrap();
    assert!(poses[0].0.y < 1.35, "pelvis spawned too high: {:?}", poses[0].0);
    for _ in 0..240 { m.step(&mut w, &pool, DT); w.end_tick(); }
    assert_eq!(m.rubble_version(), 0);
    w.set(hero, RagdollRig::NAME, "active", &Value::U32(0)).unwrap();
    m.step(&mut w, &pool, DT);
    assert!(m.is_standing_up(hero));
    for _ in 0..30 { m.step(&mut w, &pool, DT); w.end_tick(); }
    assert!(!m.is_standing_up(hero));
    let py = match w.get(hero, Place::NAME, "position").unwrap() { Value::Vec3(v) => v.y, _ => 0.0 };
    assert!((py - 0.9).abs() < 0.25, "did not stand upright on floor: y={py}");
}

#[test]
fn water_fills_valley_flows_down_slope_and_fills_dug_pit() {
    let pool = Pool::new(2);
    let mut w = new_world();
    let mut m = Mechanics::new();
    let land = w.spawn(None);
    let make_heights = |pit_depth: f32| -> Vec<f32> {
        let size = 33usize;
        let mut h = Vec::with_capacity(size * size);
        for iz in 0..size {
            let z = iz as f32 - 16.0;
            for ix in 0..size {
                let x = ix as f32 - 16.0;
                // Gentle slope downward toward +X plus a basin at x=4, z=0 and a diggable pit at x=-4, z=0.
                let mut y = 2.0 - x * 0.06;
                let basin_d2 = (x - 4.0) * (x - 4.0) + z * z;
                if basin_d2 < 16.0 { y -= (1.0 - basin_d2 / 16.0) * 1.5; }
                let pit_d2 = (x + 4.0) * (x + 4.0) + z * z;
                if pit_d2 < 9.0 { y -= (1.0 - pit_d2 / 9.0) * pit_depth; }
                h.push(y);
            }
        }
        h
    };
    let h0 = make_heights(0.0);
    m.set_ground(land, std::iter::once(GroundSquare {
        key: [0, 0], stamp: 1, corner: Vec3::new(-16.0, 0.0, -16.0), cell: 1.0, size: 33, heights: &h0,
    }));
    let wat = w.spawn(None);
    w.add(wat, w.table_number("place").unwrap()).unwrap();
    w.add(wat, w.table_number(Water::NAME).unwrap()).unwrap();
    w.set(wat, "place", "position", &Value::Vec3(Vec3::new(0.0, 1.5, 0.0))).unwrap();
    w.set(wat, Water::NAME, "half", &Value::Vec3(Vec3::new(14.0, 3.0, 14.0))).unwrap();
    // Water level = -1.5 + 4.0 = 2.5 m (above the slope at x=-4 where ground is 2.24 m).
    w.set(wat, Water::NAME, "full", &Value::F32(4.0)).unwrap();
    for _ in 0..120 { m.step(&mut w, &pool, DT); w.end_tick(); }
    let (depth_pit_before, depth_basin) = {
        let vw = m.waters().next().expect("water missing");
        let g = vw.grid;
        let sample = |wx: f32, wz: f32| {
            let c = g.cells_in([wx, wz], [wx, wz]).unwrap().0;
            g.depth[g.at(c[0], c[1])]
        };
        (sample(-4.0, 0.0), sample(4.0, 0.0))
    };
    assert!(depth_basin > depth_pit_before + 0.5, "water should collect deeper in valley basin: basin={depth_basin:.2} before={depth_pit_before:.2}");

    // Now dig a 2.5 m deep pit at x=-4, z=0 and verify water flows in and fills it!
    let h1 = make_heights(2.5);
    m.set_ground(land, std::iter::once(GroundSquare {
        key: [0, 0], stamp: 2, corner: Vec3::new(-16.0, 0.0, -16.0), cell: 1.0, size: 33, heights: &h1,
    }));
    for _ in 0..120 { m.step(&mut w, &pool, DT); w.end_tick(); }
    let (depth_pit_after, ground_pit_after) = {
        let vw = m.waters().next().expect("water missing");
        let g = vw.grid;
        let c = g.cells_in([-4.0, 0.0], [-4.0, 0.0]).unwrap().0;
        let idx = g.at(c[0], c[1]);
        (g.depth[idx], g.ground[idx])
    };
    assert!(ground_pit_after < 0.5, "water bed did not update to dug pit height: {ground_pit_after:.2}");
    assert!(depth_pit_after > depth_pit_before + 1.0, "water did not fill newly dug pit: before={depth_pit_before:.2} after={depth_pit_after:.2}");
}

#[test]
fn idle_ten_thousand_still_bodies_cost_near_zero() {
    let pool = Pool::new(4);
    let mut w = new_world();
    let mut m = Mechanics::new();
    spawn_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(400.0, 0.5, 400.0), 0);
    for i in 0..10_000 {
        let x = (i % 100) as f32 * 2.0 - 100.0;
        let z = (i / 100) as f32 * 2.0 - 100.0;
        spawn_box(&mut w, Vec3::new(x, 0.5, z), Vec3::splat(0.5), 0);
    }
    m.step(&mut w, &pool, DT);
    w.end_tick();
    let t0 = Instant::now();
    for _ in 0..300 {
        m.step(&mut w, &pool, DT);
        w.end_tick();
    }
    let us = t0.elapsed().as_secs_f64() * 1e6 / 300.0;
    eprintln!("10,000 still bodies: {us:.2} us/tick");
    assert!(!m.has_awake_rubble());
    assert!(us < 40.0, "idle cost too high with 10k still things: {us:.2} us/tick");
}

#[test]
fn street_rubble_sleeps_and_reports_stats() {
    let pool = Pool::new(6);
    let mut w = new_world();
    spawn_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(300.0, 0.5, 300.0), 0);
    let spot = |i: usize| Vec3::new((i % 4) as f32 * 9.0, 0.0, (i / 4) as f32 * 9.0);
    for i in 0..12 {
        let at = spot(i);
        for (p, h) in [
            (Vec3::new(-2.0, 1.5, 0.0), Vec3::new(0.15, 1.5, 2.5)),
            (Vec3::new(2.0, 1.5, 0.0), Vec3::new(0.15, 1.5, 2.5)),
            (Vec3::new(0.0, 1.5, 2.35), Vec3::new(1.85, 1.5, 0.15)),
            (Vec3::new(0.0, 3.1, 0.0), Vec3::new(2.15, 0.1, 2.5)),
        ] {
            let e = spawn_box(&mut w, at + p, h, 0);
            w.add(e, w.table_number(Breakable::NAME).unwrap()).unwrap();
            let k = w.texts.put(["stone", "brick"][i % 2]);
            w.set(e, Breakable::NAME, "kind", &Value::Text(k)).unwrap();
            w.set(e, Breakable::NAME, "strength", &Value::F32(3.0)).unwrap();
        }
    }
    let mut m = Mechanics::new();
    for _ in 0..5 { m.step(&mut w, &pool, DT); w.end_tick(); }
    for i in 0..12 {
        for x in [-1.5, 1.5] {
            let e = w.spawn(None);
            w.add(e, w.table_number("place").unwrap()).unwrap();
            w.add(e, w.table_number(Blast::NAME).unwrap()).unwrap();
            w.set(e, "place", "position", &Value::Vec3(spot(i) + Vec3::new(x, 0.8, 0.0))).unwrap();
            w.set(e, Blast::NAME, "power", &Value::F32(30.0)).unwrap();
            w.set(e, Blast::NAME, "go", &Value::U32(1)).unwrap();
        }
    }
    let t0 = Instant::now();
    for tick in 1..=600 {
        m.step(&mut w, &pool, DT);
        w.end_tick();
        if tick % 60 == 0 {
            let (total, awake) = m.body_counts();
            let mut max_v = 0.0f32;
            let mut max_w = 0.0f32;
            let mut slow = 0usize;
            let mut mid = 0usize;
            let mut fast = 0usize;
            let mut touching_off = 0usize;
            let mut airborne = 0usize;
            let mut max_y = 0.0f32;
            let mut v_on_ground = 0.0f32;
            for &bi in m.phys.awake_indices() {
                let i = bi as usize;
                let v = m.phys.bodies.vel(i).length();
                let w = m.phys.bodies.ang_vel(i).length();
                let y = m.phys.bodies.pos(i).y;
                max_v = max_v.max(v);
                max_w = max_w.max(w);
                max_y = max_y.max(y);
                if y > 1.5 { airborne += 1; } else if y >= -0.5 { v_on_ground = v_on_ground.max(v); }
                if v < 0.05 && w < 0.05 { slow += 1; }
                else if v < 0.5 && w < 0.5 { mid += 1; }
                else { fast += 1; }
                if y < -1.0 { touching_off += 1; }
            }
            eprintln!("t={}s: total={total} awake={awake} (air={airborne} slow={slow} mid={mid} fast={fast} fallen={touching_off}) max_y={max_y:.1} v_gnd={v_on_ground:.2} max_v={max_v:.1} max_w={max_w:.1} ms={:.2}",
                tick / 60, m.timings.total_ms);
        }
    }
    let _ = t0;
    let (_, awake_10s) = m.body_counts();
    assert!(awake_10s < 50, "too many rubble bodies still awake at 10s: {awake_10s}");
}
