//! Additional unit tests (16..27) for `aero-mech2d`: tile chains, ladders, joints, conveyors,
//! gravity, NaN safety, snapshot corruption, 500-tick exact hash, and thread identity.

use crate::tests::{new_flat_world, pos_of, spawn_body, spawn_walker};
use crate::*;
use aero_jobs::Pool;
use aero_math::Vec3;
use aero_script::Component;
use aero_world::{Entity, Value, World};

#[test]
fn tilemap_builds_smooth_chain_without_seam_bumps() {
    let mut w = new_flat_world();
    let tm = w.spawn(Some("tiles"));
    w.add(tm, w.table_number("place").unwrap()).unwrap();
    w.add(tm, w.table_number(TileMap2D::NAME).unwrap()).unwrap();
    let mut m = Mechanics2D::new();
    // 10x4 tile map with solid bottom row.
    let mut solid = vec![0u8; 40];
    for x in 0..10 { solid[x] = 1; }
    m.set_tile_map(tm, 10, 4, 1.0, solid);
    let box_e = spawn_body(&mut w, 2, 1, Vec3::new(1.0, 1.5, 0.0), Vec3::splat(0.4));
    w.set(box_e, "body", "friction", &Value::F32(0.0)).unwrap();
    w.set(box_e, "body", "velocity", &Value::Vec3(Vec3::new(6.0, 0.0, 0.0))).unwrap();
    let mut max_vy = 0.0f32;
    for i in 0..60 {
        m.step(&mut w, &Pool::new(1), 1.0 / 60.0);
        if i > 20 {
            let v = match w.get(box_e, "body", "velocity").unwrap() { Value::Vec3(v) => v, _ => Vec3::ZERO };
            max_vy = max_vy.max(v.y);
        }
    }
    assert!(pos_of(&w, box_e).x > 4.0, "box stopped on tile seam: {:?}", pos_of(&w, box_e));
    assert!(max_vy < 0.25, "seam bump detected: max_vy={max_vy}");
}

#[test]
fn rows_of_letters_are_solid() {
    let mut w = new_flat_world();
    let tm = w.spawn(Some("level"));
    w.add(tm, w.table_number("place").unwrap()).unwrap();
    w.add(tm, w.table_number(TileMap2D::NAME).unwrap()).unwrap();
    let rows = |w: &mut World, text: &str| {
        let text = w.texts.put(text);
        w.set(tm, TileMap2D::NAME, "rows", &Value::Text(text)).unwrap();
    };
    rows(&mut w, "....|....|####");
    let mut m = Mechanics2D::new();
    let b = spawn_body(&mut w, 2, 1, Vec3::new(2.0, 2.0, 0.0), Vec3::splat(0.4));
    for _ in 0..60 { m.step(&mut w, &Pool::new(1), 1.0 / 60.0); }
    assert!((pos_of(&w, b).y - 1.4).abs() < 0.05, "{:?}", pos_of(&w, b));
    rows(&mut w, "....|....|#..#");
    for _ in 0..60 { m.step(&mut w, &Pool::new(1), 1.0 / 60.0); }
    assert!(pos_of(&w, b).y < 0.0, "it should fall through the gap");
}

#[test]
fn tilemap_rebuilds_when_edited() {
    let mut w = new_flat_world();
    let tm = w.spawn(None);
    w.add(tm, w.table_number("place").unwrap()).unwrap();
    w.add(tm, w.table_number(TileMap2D::NAME).unwrap()).unwrap();
    let mut m = Mechanics2D::new();
    m.set_tile_map(tm, 4, 4, 1.0, vec![1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    let b = spawn_body(&mut w, 2, 1, Vec3::new(2.0, 2.0, 0.0), Vec3::splat(0.4));
    for _ in 0..60 { m.step(&mut w, &Pool::new(1), 1.0 / 60.0); }
    assert!(pos_of(&w, b).y > 1.2, "box fell through solid tile floor");
    m.set_tile_map(tm, 4, 4, 1.0, vec![0u8; 16]);
    for _ in 0..60 { m.step(&mut w, &Pool::new(1), 1.0 / 60.0); }
    assert!(pos_of(&w, b).y < 0.0, "box failed to fall after removing tiles");
}

#[test]
fn ladder_allows_climbing_against_gravity() {
    let mut w = new_flat_world();
    let lad = w.spawn(None);
    w.add(lad, w.table_number("place").unwrap()).unwrap();
    w.add(lad, w.table_number(Ladder::NAME).unwrap()).unwrap();
    w.set(lad, "place", "position", &Value::Vec3(Vec3::new(0.0, 3.0, 0.0))).unwrap();
    let hero = spawn_walker(&mut w, Vec3::new(0.0, 1.0, 0.0));
    w.add(hero, w.table_number(WalkerExtra2D::NAME).unwrap()).unwrap();
    w.set(hero, "walker", "wish", &Value::Vec3(Vec3::new(0.0, 3.0, 0.0))).unwrap();
    let mut m = Mechanics2D::new();
    for _ in 0..60 { m.step(&mut w, &Pool::new(1), 1.0 / 60.0); }
    let on_lad = match w.get(hero, WalkerExtra2D::NAME, "on_ladder").unwrap() { Value::U32(x) => x, _ => 0 };
    assert_eq!(on_lad, 1);
    assert!(pos_of(&w, hero).y > 3.0, "failed to climb ladder: y={}", pos_of(&w, hero).y);
}

#[test]
fn ladder_jump_exits_upward() {
    let mut w = new_flat_world();
    let lad = w.spawn(None);
    w.add(lad, w.table_number("place").unwrap()).unwrap();
    w.add(lad, w.table_number(Ladder::NAME).unwrap()).unwrap();
    w.set(lad, "place", "position", &Value::Vec3(Vec3::new(0.0, 2.0, 0.0))).unwrap();
    let hero = spawn_walker(&mut w, Vec3::new(0.0, 2.0, 0.0));
    w.set(hero, "walker", "jump", &Value::F32(7.0)).unwrap();
    let mut m = Mechanics2D::new();
    m.step(&mut w, &Pool::new(1), 1.0 / 60.0);
    let vy = match w.get(hero, "walker", "velocity").unwrap() { Value::Vec3(v) => v.y, _ => 0.0 };
    let jmp = match w.get(hero, "walker", "jump").unwrap() { Value::F32(j) => j, _ => 1.0 };
    assert!(vy > 5.0 && jmp == 0.0);
}

#[test]
fn joint_fixed_2d_holds_body() {
    let mut w = new_flat_world();
    let a = spawn_body(&mut w, 0, 1, Vec3::new(0.0, 4.0, 0.0), Vec3::splat(0.3));
    let b = spawn_body(&mut w, 2, 1, Vec3::new(1.5, 4.0, 0.0), Vec3::splat(0.3));
    w.add(a, w.table_number(JointLink2D::NAME).unwrap()).unwrap();
    w.set(a, JointLink2D::NAME, "target", &Value::Entity(b)).unwrap();
    w.set(a, JointLink2D::NAME, "kind", &Value::U32(0)).unwrap();
    w.set(a, JointLink2D::NAME, "anchor_a", &Value::Vec2(aero_math::Vec2::new(0.75, 0.0))).unwrap();
    w.set(a, JointLink2D::NAME, "anchor_b", &Value::Vec2(aero_math::Vec2::new(-0.75, 0.0))).unwrap();
    let mut m = Mechanics2D::new();
    for _ in 0..90 { m.step(&mut w, &Pool::new(1), 1.0 / 60.0); }
    assert!((pos_of(&w, b).x - 1.5).abs() < 0.15 && (pos_of(&w, b).y - 4.0).abs() < 0.15);
}

#[test]
fn joint_hinge_motor_and_limit_2d() {
    let mut w = new_flat_world();
    let a = spawn_body(&mut w, 0, 1, Vec3::new(0.0, 3.0, 0.0), Vec3::splat(0.2));
    let b = spawn_body(&mut w, 2, 1, Vec3::new(0.0, 3.0, 0.0), Vec3::new(0.8, 0.2, 0.0));
    w.add(a, w.table_number(JointLink2D::NAME).unwrap()).unwrap();
    w.set(a, JointLink2D::NAME, "target", &Value::Entity(b)).unwrap();
    w.set(a, JointLink2D::NAME, "kind", &Value::U32(1)).unwrap();
    w.set(a, JointLink2D::NAME, "limit_on", &Value::U32(1)).unwrap();
    w.set(a, JointLink2D::NAME, "min_val", &Value::F32(0.0)).unwrap();
    w.set(a, JointLink2D::NAME, "max_val", &Value::F32(1.0)).unwrap();
    w.set(a, JointLink2D::NAME, "motor_on", &Value::U32(1)).unwrap();
    w.set(a, JointLink2D::NAME, "motor_speed", &Value::F32(5.0)).unwrap();
    w.set(a, JointLink2D::NAME, "motor_force", &Value::F32(100.0)).unwrap();
    let mut m = Mechanics2D::new();
    for _ in 0..60 { m.step(&mut w, &Pool::new(1), 1.0 / 60.0); }
    let q = match w.get(b, "place", "rotation").unwrap() { Value::Quat(q) => q, _ => unreachable!() };
    let ang = 2.0 * aero_math::atan2(q.z, q.w);
    assert!(ang > 0.6 && ang < 1.2, "hinge2d angle={ang}");
}

#[test]
fn joint_slider_rope_and_spring_2d() {
    let mut w = new_flat_world();
    let s0 = spawn_body(&mut w, 0, 1, Vec3::new(-5.0, 4.0, 0.0), Vec3::splat(0.2));
    let s1 = spawn_body(&mut w, 2, 1, Vec3::new(-5.0, 4.0, 0.0), Vec3::splat(0.2));
    w.add(s0, w.table_number(JointLink2D::NAME).unwrap()).unwrap();
    w.set(s0, JointLink2D::NAME, "target", &Value::Entity(s1)).unwrap();
    w.set(s0, JointLink2D::NAME, "kind", &Value::U32(2)).unwrap();
    w.set(s0, JointLink2D::NAME, "limit_on", &Value::U32(1)).unwrap();
    w.set(s0, JointLink2D::NAME, "min_val", &Value::F32(0.0)).unwrap();
    w.set(s0, JointLink2D::NAME, "max_val", &Value::F32(2.0)).unwrap();
    w.set(s0, JointLink2D::NAME, "motor_on", &Value::U32(1)).unwrap();
    w.set(s0, JointLink2D::NAME, "motor_speed", &Value::F32(4.0)).unwrap();
    w.set(s0, JointLink2D::NAME, "motor_force", &Value::F32(100.0)).unwrap();
    let r0 = spawn_body(&mut w, 0, 1, Vec3::new(0.0, 6.0, 0.0), Vec3::splat(0.2));
    let r1 = spawn_body(&mut w, 2, 2, Vec3::new(0.0, 4.0, 0.0), Vec3::new(0.3, 0.0, 0.0));
    w.add(r0, w.table_number(JointLink2D::NAME).unwrap()).unwrap();
    w.set(r0, JointLink2D::NAME, "target", &Value::Entity(r1)).unwrap();
    w.set(r0, JointLink2D::NAME, "kind", &Value::U32(4)).unwrap();
    w.set(r0, JointLink2D::NAME, "max_val", &Value::F32(2.2)).unwrap();
    let d0 = spawn_body(&mut w, 0, 1, Vec3::new(5.0, 6.0, 0.0), Vec3::splat(0.2));
    let d1 = spawn_body(&mut w, 2, 2, Vec3::new(5.0, 3.0, 0.0), Vec3::new(0.3, 0.0, 0.0));
    w.add(d0, w.table_number(JointLink2D::NAME).unwrap()).unwrap();
    w.set(d0, JointLink2D::NAME, "target", &Value::Entity(d1)).unwrap();
    w.set(d0, JointLink2D::NAME, "kind", &Value::U32(5)).unwrap();
    w.set(d0, JointLink2D::NAME, "rest_len", &Value::F32(2.0)).unwrap();
    w.set(d0, JointLink2D::NAME, "spring_hz", &Value::F32(4.0)).unwrap();
    let mut m = Mechanics2D::new();
    for _ in 0..90 { m.step(&mut w, &Pool::new(1), 1.0 / 60.0); }
    assert!(pos_of(&w, s1).x > -3.5 && pos_of(&w, s1).x < -2.8);
    assert!((pos_of(&w, r1) - pos_of(&w, r0)).length() < 2.5);
    assert!(pos_of(&w, d1).y > 3.2 && pos_of(&w, d1).y < 4.5);
}

#[test]
fn conveyor_2d_moves_box_horizontally() {
    let mut w = new_flat_world();
    let belt = spawn_body(&mut w, 0, 1, Vec3::new(0.0, -0.5, 0.0), Vec3::new(20.0, 0.5, 0.0));
    w.add(belt, w.table_number(Conveyor2D::NAME).unwrap()).unwrap();
    w.set(belt, Conveyor2D::NAME, "speed", &Value::F32(4.0)).unwrap();
    let bx = spawn_body(&mut w, 2, 1, Vec3::new(0.0, 0.5, 0.0), Vec3::splat(0.5));
    let mut m = Mechanics2D::new();
    for _ in 0..90 { m.step(&mut w, &Pool::new(1), 1.0 / 60.0); }
    assert!(pos_of(&w, bx).x > 2.0, "conveyor did not carry box: {:?}", pos_of(&w, bx));
}

#[test]
fn flat_world_gravity_override_and_zero_g() {
    let mut w = new_flat_world();
    let sky = w.find("sky").unwrap();
    w.set(sky, FlatWorld::NAME, "gravity", &Value::F32(0.0)).unwrap();
    let bx = spawn_body(&mut w, 2, 1, Vec3::new(0.0, 5.0, 0.0), Vec3::splat(0.5));
    let mut m = Mechanics2D::new();
    for _ in 0..60 { m.step(&mut w, &Pool::new(1), 1.0 / 60.0); }
    assert!((pos_of(&w, bx).y - 5.0).abs() < 1e-4);
}

#[test]
fn hostile_nan_and_inf_words_refused_safely() {
    let mut w = new_flat_world();
    let bx = spawn_body(&mut w, 2, 1, Vec3::new(0.0, 2.0, 0.0), Vec3::splat(0.5));
    let mut m = Mechanics2D::new();
    let p = Pool::new(1);
    m.step(&mut w, &p, 1.0 / 60.0);
    let pt = w.table_number("place").unwrap();
    let bt = w.table_number("body").unwrap();
    let pr = w.tables()[pt].row_of(bx.index).unwrap();
    let ps = w.tables()[pt].stride();
    w.tables_mut()[pt].words_mut()[pr * ps] = f32::NAN.to_bits();
    w.tables_mut()[pt].words_mut()[pr * ps + 1] = f32::INFINITY.to_bits();
    let br = w.tables()[bt].row_of(bx.index).unwrap();
    let bs = w.tables()[bt].stride();
    let vo = w.tables()[bt].schema().fields.iter()
        .find(|f| f.name == "velocity").unwrap().offset as usize / 4;
    w.tables_mut()[bt].words_mut()[br * bs + vo] = f32::NEG_INFINITY.to_bits();
    w.tables_mut()[bt].words_mut()[br * bs + vo + 1] = f32::NAN.to_bits();
    m.step(&mut w, &p, f32::NAN);
    m.step(&mut w, &p, 1.0 / 60.0);
    let pos = pos_of(&w, bx);
    assert!(pos.x.is_finite() && pos.y.is_finite());
}

#[test]
fn entity_removal_cleans_up_2d_body() {
    let mut w = new_flat_world();
    let b = spawn_body(&mut w, 2, 1, Vec3::new(0.0, 2.0, 0.0), Vec3::splat(0.5));
    let mut m = Mechanics2D::new();
    m.step(&mut w, &Pool::new(1), 1.0 / 60.0);
    assert!(w.despawn(b));
    m.step(&mut w, &Pool::new(1), 1.0 / 60.0);
    assert!(m.ray(&aero_script::abi::RayAsk {
        from: Vec3::new(-5.0, 2.0, 0.0), direction: Vec3::X, reach: 10.0, ignore: Entity::NONE,
    }).is_none());
}

#[test]
fn snapshot_rejects_corrupted_bytes_atomically() {
    let mut w = new_flat_world();
    let b = spawn_body(&mut w, 2, 1, Vec3::new(0.0, 3.0, 0.0), Vec3::splat(0.5));
    let mut m = Mechanics2D::new();
    m.step(&mut w, &Pool::new(1), 1.0 / 60.0);
    let mut bytes = m.save();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xFF;
    assert!(m.load(&w, &bytes).is_err());
    m.step(&mut w, &Pool::new(1), 1.0 / 60.0);
    assert!(pos_of(&w, b).y < 3.0);
}

#[test]
fn save_load_500_ticks_exact_hash_and_thread_identity() {
    let setup = || -> (World, Mechanics2D) {
        let mut w = new_flat_world();
        spawn_body(&mut w, 0, 1, Vec3::new(0.0, -0.5, 0.0), Vec3::new(30.0, 0.5, 0.0));
        for i in 0..12 {
            let b = spawn_body(&mut w, 2, if i % 2 == 0 { 1 } else { 2 },
                Vec3::new((i as f32 - 6.0) * 1.1, 1.5 + i as f32 * 0.4, 0.0), Vec3::splat(0.4));
            w.set(b, "body", "bounce", &Value::F32(0.3)).unwrap();
        }
        let hero = spawn_walker(&mut w, Vec3::new(0.0, 2.0, 0.0));
        w.set(hero, "walker", "wish", &Value::Vec3(Vec3::new(1.5, 0.0, 0.0))).unwrap();
        (w, Mechanics2D::new())
    };
    let (mut w1, mut m1) = setup();
    let p1 = Pool::new(1);
    for _ in 0..30 { m1.step(&mut w1, &p1, 1.0 / 60.0); w1.end_tick(); }
    let ws = w1.save();
    let ms = m1.save();
    let mut w2 = World::load(&ws).unwrap();
    let mut m2 = Mechanics2D::new();
    m2.load(&w2, &ms).unwrap();
    let p6 = Pool::new(6);
    for _ in 0..500 {
        m1.step(&mut w1, &p1, 1.0 / 60.0); w1.end_tick();
        m2.step(&mut w2, &p6, 1.0 / 60.0); w2.end_tick();
    }
    assert_eq!(w1.hash(), w2.hash());
}

#[test]
fn walker_sets_off_sensors_2d_and_persists_across_save_load() {
    for threads in [1, 4] {
        let pool = Pool::new(threads);
        let mut w = new_flat_world();
        let mut m = Mechanics2D::always_flat();
        spawn_body(&mut w, 0, 1, Vec3::new(0.0, -0.5, 0.0), Vec3::new(20.0, 0.5, 0.5));
        let sens = spawn_body(&mut w, 0, 1, Vec3::new(3.0, 1.0, 0.0), Vec3::new(1.0, 1.5, 0.5));
        w.set(sens, "body", "sensor", &Value::U32(1)).unwrap();
        let walker = w.spawn(None);
        w.add(walker, w.table_number("place").unwrap()).unwrap();
        w.add(walker, w.table_number("walker").unwrap()).unwrap();
        w.set(walker, "place", "position", &Value::Vec3(Vec3::new(0.0, 0.9, 0.0))).unwrap();
        w.set(walker, "walker", "wish", &Value::Vec3(Vec3::new(4.0, 0.0, 0.0))).unwrap();

        let (mut enters, mut leaves) = (0usize, 0usize);
        let mut saved = None;
        for t in 0..90 {
            m.step(&mut w, &pool, 1.0 / 60.0);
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
        assert_eq!(enters, 1, "t={threads}: expected 1 enter in 2D (source=sensor), got {enters}");
        assert_eq!(leaves, 1, "t={threads}: expected 1 leave in 2D (source=sensor), got {leaves}");

        let (mut w2, bytes) = saved.expect("never saved while inside 2D sensor");
        let mut m2 = Mechanics2D::always_flat();
        m2.load(&w2, &bytes).unwrap();
        let (mut e2, mut l2) = (0usize, 0usize);
        for _ in 0..60 {
            m2.step(&mut w2, &pool, 1.0 / 60.0);
            for ev in w2.events.now() {
                let name = w2.texts.get(ev.kind);
                if name == "enter" && ev.source == sens && ev.target == walker { e2 += 1; }
                if name == "leave" && ev.source == sens && ev.target == walker { l2 += 1; }
            }
            w2.end_tick();
        }
        assert_eq!(e2, 0, "t={threads}: duplicate enter after 2D load");
        assert_eq!(l2, 1, "t={threads}: missing leave after 2D load");

        for despawn_sensor in [true, false] {
            let mut wd = new_flat_world();
            let mut md = Mechanics2D::always_flat();
            spawn_body(&mut wd, 0, 1, Vec3::new(0.0, -0.5, 0.0), Vec3::new(20.0, 0.5, 0.5));
            let sd = spawn_body(&mut wd, 0, 1, Vec3::new(0.0, 1.0, 0.0), Vec3::new(2.0, 2.0, 0.5));
            wd.set(sd, "body", "sensor", &Value::U32(1)).unwrap();
            let wk = wd.spawn(None);
            wd.add(wk, wd.table_number("place").unwrap()).unwrap();
            wd.add(wk, wd.table_number("walker").unwrap()).unwrap();
            wd.set(wk, "place", "position", &Value::Vec3(Vec3::new(0.0, 0.9, 0.0))).unwrap();
            md.step(&mut wd, &pool, 1.0 / 60.0);
            wd.end_tick();
            if despawn_sensor { wd.despawn(sd); } else { wd.despawn(wk); }
            md.step(&mut wd, &pool, 1.0 / 60.0);
            let got_leave = wd.events.now().iter().any(|ev| {
                wd.texts.get(ev.kind) == "leave" && ev.source == sd && ev.target == wk
            });
            assert!(got_leave, "t={threads} despawn_sensor={despawn_sensor}: missing 2D leave");
        }
    }
}

#[test]
fn sleeping_bodies_have_zero_velocity_and_spin_2d() {
    for threads in [1, 4] {
        let pool = Pool::new(threads);
        let mut w = new_flat_world();
        let mut m = Mechanics2D::always_flat();
        spawn_body(&mut w, 0, 1, Vec3::new(0.0, -0.5, 0.0), Vec3::new(20.0, 0.5, 0.5));
        let b = spawn_body(&mut w, 2, 1, Vec3::new(0.0, 0.5, 0.0), Vec3::new(0.4, 0.4, 0.5));
        let mut slept = false;
        for _ in 0..90 {
            m.step(&mut w, &pool, 1.0 / 60.0);
            w.end_tick();
            let v = match w.get(b, "body", "velocity").unwrap() { Value::Vec3(v) => v, _ => panic!() };
            let sp = match w.get(b, "body", "spin").unwrap() { Value::Vec3(v) => v, _ => panic!() };
            if v == Vec3::ZERO && sp == Vec3::ZERO { slept = true; }
        }
        let v = match w.get(b, "body", "velocity").unwrap() { Value::Vec3(v) => v, _ => panic!() };
        let sp = match w.get(b, "body", "spin").unwrap() { Value::Vec3(v) => v, _ => panic!() };
        assert!(slept, "t={threads}: 2D box did not sleep within 1.5s");
        assert_eq!(v, Vec3::ZERO, "2D world Body.velocity non-zero after sleep: {v:?}");
        assert_eq!(sp, Vec3::ZERO, "2D world Body.spin non-zero after sleep: {sp:?}");
    }
}
