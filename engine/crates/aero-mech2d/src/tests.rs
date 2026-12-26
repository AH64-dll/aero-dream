//! First 15 unit tests for `aero-mech2d`.

use crate::*;
use aero_jobs::Pool;
use aero_math::Vec3;
use aero_script::abi::RayAsk;
use aero_script::components::engine_schemas;
use aero_script::Component;
use aero_world::{Entity, Value, World};

pub(crate) fn new_flat_world() -> World {
    let mut w = World::new();
    for s in engine_schemas() { w.define(s).unwrap(); }
    for s in mech2d_schemas() { w.define(s).unwrap(); }
    let sky = w.spawn(Some("sky"));
    w.add(sky, w.table_number(FlatWorld::NAME).unwrap()).unwrap();
    w
}

pub(crate) fn spawn_body(w: &mut World, kind: u32, shape: u32, pos: Vec3, half: Vec3) -> Entity {
    let e = w.spawn(None);
    w.add(e, w.table_number("place").unwrap()).unwrap();
    w.add(e, w.table_number("body").unwrap()).unwrap();
    w.set(e, "place", "position", &Value::Vec3(pos)).unwrap();
    w.set(e, "body", "kind", &Value::U32(kind)).unwrap();
    w.set(e, "body", "shape", &Value::U32(shape)).unwrap();
    w.set(e, "body", "half", &Value::Vec3(half)).unwrap();
    e
}

pub(crate) fn spawn_walker(w: &mut World, pos: Vec3) -> Entity {
    let e = w.spawn(None);
    w.add(e, w.table_number("place").unwrap()).unwrap();
    w.add(e, w.table_number("walker").unwrap()).unwrap();
    w.set(e, "place", "position", &Value::Vec3(pos)).unwrap();
    e
}

pub(crate) fn pos_of(w: &World, e: Entity) -> Vec3 {
    match w.get(e, "place", "position").unwrap() { Value::Vec3(v) => v, _ => panic!("expected vec3") }
}

#[test]
fn detects_flat_world_via_flat_world_component() {
    let w = new_flat_world();
    assert!(is_flat_world(&w));
}

#[test]
fn detects_flat_world_via_sky_camera_flat() {
    let mut w = World::new();
    for s in engine_schemas() { w.define(s).unwrap(); }
    let sky = w.spawn(Some("sky"));
    w.add(sky, w.table_number("camera").unwrap()).unwrap();
    w.set(sky, "camera", "flat", &Value::F32(10.0)).unwrap();
    assert!(is_flat_world(&w));
}

#[test]
fn inactive_on_non_flat_3d_world() {
    let mut w = World::new();
    for s in engine_schemas() { w.define(s).unwrap(); }
    for s in mech2d_schemas() { w.define(s).unwrap(); }
    assert!(!is_flat_world(&w));
    let b = spawn_body(&mut w, 2, 1, Vec3::new(0.0, 5.0, 0.0), Vec3::splat(0.5));
    let mut m = Mechanics2D::new();
    for _ in 0..30 { m.step(&mut w, &Pool::new(1), 1.0 / 60.0); }
    assert_eq!(pos_of(&w, b).y, 5.0);
}

#[test]
fn always_flat_runs_without_sky_marker() {
    let mut w = World::new();
    for s in engine_schemas() { w.define(s).unwrap(); }
    let b = spawn_body(&mut w, 2, 1, Vec3::new(0.0, 5.0, 0.0), Vec3::splat(0.5));
    let mut m = Mechanics2D::always_flat();
    for _ in 0..30 { m.step(&mut w, &Pool::new(1), 1.0 / 60.0); }
    assert!(pos_of(&w, b).y < 4.5);
}

#[test]
fn dynamic_box_falls_and_lands_preserving_z() {
    let mut w = new_flat_world();
    spawn_body(&mut w, 0, 1, Vec3::new(0.0, -0.5, 0.0), Vec3::new(20.0, 0.5, 1.0));
    let b = spawn_body(&mut w, 2, 1, Vec3::new(0.0, 3.0, 7.5), Vec3::splat(0.5));
    let mut m = Mechanics2D::new();
    for _ in 0..120 { m.step(&mut w, &Pool::new(2), 1.0 / 60.0); }
    let p = pos_of(&w, b);
    assert!((p.y - 0.5).abs() < 0.08, "p={p:?}");
    assert_eq!(p.z, 7.5);
}

#[test]
fn circle_and_capsule_shapes_work_and_bounce() {
    let mut w = new_flat_world();
    spawn_body(&mut w, 0, 1, Vec3::new(0.0, -0.5, 0.0), Vec3::new(20.0, 0.5, 1.0));
    let ball = spawn_body(&mut w, 2, 2, Vec3::new(-1.0, 4.0, 0.0), Vec3::new(0.5, 0.0, 0.0));
    w.set(ball, "body", "bounce", &Value::F32(0.8)).unwrap();
    let cap = spawn_body(&mut w, 2, 3, Vec3::new(2.0, 3.0, 0.0), Vec3::new(0.3, 0.5, 0.0));
    let mut m = Mechanics2D::new();
    let mut max_after = 0.0f32;
    for i in 0..100 {
        m.step(&mut w, &Pool::new(1), 1.0 / 60.0);
        if i > 50 { max_after = max_after.max(pos_of(&w, ball).y); }
    }
    assert!(max_after > 1.2, "ball failed to bounce: {max_after}");
    assert!(pos_of(&w, cap).y > 0.6 && pos_of(&w, cap).y < 1.2);
}

#[test]
fn scale_applies_to_2d_body_shape() {
    let mut w = new_flat_world();
    spawn_body(&mut w, 0, 1, Vec3::new(0.0, -0.5, 0.0), Vec3::new(10.0, 0.5, 1.0));
    let b = spawn_body(&mut w, 2, 1, Vec3::new(0.0, 4.0, 0.0), Vec3::ZERO);
    w.set(b, "place", "scale", &Value::Vec3(Vec3::new(2.0, 3.0, 1.0))).unwrap();
    let mut m = Mechanics2D::new();
    for _ in 0..120 { m.step(&mut w, &Pool::new(1), 1.0 / 60.0); }
    assert!((pos_of(&w, b).y - 1.5).abs() < 0.1, "y={}", pos_of(&w, b).y);
}

#[test]
fn upright_body_locks_z_rotation() {
    let mut w = new_flat_world();
    spawn_body(&mut w, 0, 1, Vec3::new(0.0, -0.5, 0.0), Vec3::new(10.0, 0.5, 1.0));
    let b = spawn_body(&mut w, 2, 1, Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.4, 0.8, 0.0));
    w.set(b, "body", "upright", &Value::U32(1)).unwrap();
    w.set(b, "body", "spin", &Value::Vec3(Vec3::new(0.0, 0.0, 10.0))).unwrap();
    let mut m = Mechanics2D::new();
    for _ in 0..60 { m.step(&mut w, &Pool::new(1), 1.0 / 60.0); }
    let q = match w.get(b, "place", "rotation").unwrap() { Value::Quat(q) => q, _ => unreachable!() };
    assert!((q.z).abs() < 1e-4, "upright rotated: {q:?}");
}

#[test]
fn kinematic_platform_moves_and_stops_cleanly() {
    let mut w = new_flat_world();
    let p = spawn_body(&mut w, 1, 1, Vec3::new(0.0, 0.0, 0.0), Vec3::new(2.0, 0.25, 0.0));
    let mut m = Mechanics2D::new();
    let pool = Pool::new(1);
    m.step(&mut w, &pool, 1.0 / 60.0);
    w.set(p, "place", "position", &Value::Vec3(Vec3::new(1.0, 0.0, 0.0))).unwrap();
    m.step(&mut w, &pool, 1.0 / 60.0);
    m.step(&mut w, &pool, 1.0 / 60.0);
    let v = match w.get(p, "body", "velocity").unwrap() { Value::Vec3(v) => v, _ => unreachable!() };
    assert!(v.length() < 1e-4, "kinematic kept drifting: {v:?}");
    assert!((pos_of(&w, p).x - 1.0).abs() < 0.02);
}

#[test]
fn raycast_2d_hits_body_and_respects_ignore() {
    let mut w = new_flat_world();
    let a = spawn_body(&mut w, 0, 1, Vec3::new(3.0, 0.0, 2.0), Vec3::splat(0.5));
    let b = spawn_body(&mut w, 0, 1, Vec3::new(6.0, 0.0, 2.0), Vec3::splat(0.5));
    let mut m = Mechanics2D::new();
    m.step(&mut w, &Pool::new(1), 1.0 / 60.0);
    let h1 = m.ray(&RayAsk {
        from: Vec3::new(0.0, 0.0, 5.0), direction: Vec3::X, reach: 20.0, ignore: Entity::NONE,
    }).unwrap();
    assert_eq!(h1.entity, a);
    assert!((h1.point.x - 2.5).abs() < 0.05 && h1.point.z == 5.0);
    let h2 = m.ray(&RayAsk {
        from: Vec3::new(0.0, 0.0, 5.0), direction: Vec3::X, reach: 20.0, ignore: a,
    }).unwrap();
    assert_eq!(h2.entity, b);
}

#[test]
fn hit_enter_leave_events_fire_correctly() {
    let mut w = new_flat_world();
    spawn_body(&mut w, 0, 1, Vec3::new(0.0, -0.5, 0.0), Vec3::new(10.0, 0.5, 0.0));
    let sens = spawn_body(&mut w, 0, 1, Vec3::new(0.0, 1.5, 0.0), Vec3::new(2.0, 0.5, 0.0));
    w.set(sens, "body", "sensor", &Value::U32(1)).unwrap();
    let ball = spawn_body(&mut w, 2, 2, Vec3::new(0.0, 3.0, 0.0), Vec3::new(0.4, 0.0, 0.0));
    let mut m = Mechanics2D::new();
    let (mut hit, mut enter, mut leave) = (false, false, false);
    let (kh, ke, kl) = (w.texts.put("hit"), w.texts.put("enter"), w.texts.put("leave"));
    for _ in 0..90 {
        m.step(&mut w, &Pool::new(1), 1.0 / 60.0);
        for ev in w.events.last() {
            if ev.kind == kh { hit = true; }
            if ev.kind == ke && ev.source == sens && ev.target == ball { enter = true; }
            if ev.kind == kl && ev.source == sens && ev.target == ball { leave = true; }
        }
        w.end_tick();
    }
    assert!(hit && enter && leave, "hit={hit} enter={enter} leave={leave}");
}

#[test]
fn one_way_platform_lets_jump_through_and_catches_landing() {
    let mut w = new_flat_world();
    spawn_body(&mut w, 0, 1, Vec3::new(0.0, -0.5, 0.0), Vec3::new(20.0, 0.5, 0.0));
    let plat = w.spawn(None);
    w.add(plat, w.table_number("place").unwrap()).unwrap();
    w.add(plat, w.table_number(OneWayPlatform::NAME).unwrap()).unwrap();
    w.set(plat, "place", "position", &Value::Vec3(Vec3::new(0.0, 2.0, 0.0))).unwrap();
    w.set(plat, OneWayPlatform::NAME, "half_width", &Value::F32(5.0)).unwrap();
    let hero = spawn_walker(&mut w, Vec3::new(0.0, 0.91, 0.0));
    let mut m = Mechanics2D::new();
    for _ in 0..10 { m.step(&mut w, &Pool::new(1), 1.0 / 60.0); }
    // Jump up through platform.
    w.set(hero, "walker", "jump", &Value::F32(9.0)).unwrap();
    let mut peaked_above = false;
    for _ in 0..120 {
        m.step(&mut w, &Pool::new(1), 1.0 / 60.0);
        if pos_of(&w, hero).y > 3.2 { peaked_above = true; }
    }
    assert!(peaked_above, "walker failed to jump through one-way platform");
    let end_y = pos_of(&w, hero).y;
    assert!(end_y > 2.5 && end_y < 3.2, "walker failed to land on one-way platform: y={end_y}");
}

#[test]
fn drop_through_one_way_platform() {
    let mut w = new_flat_world();
    spawn_body(&mut w, 0, 1, Vec3::new(0.0, -0.5, 0.0), Vec3::new(20.0, 0.5, 0.0));
    let plat = w.spawn(None);
    w.add(plat, w.table_number("place").unwrap()).unwrap();
    w.add(plat, w.table_number(OneWayPlatform::NAME).unwrap()).unwrap();
    w.set(plat, "place", "position", &Value::Vec3(Vec3::new(0.0, 2.5, 0.0))).unwrap();
    let hero = spawn_walker(&mut w, Vec3::new(0.0, 3.4, 0.0));
    w.add(hero, w.table_number(WalkerExtra2D::NAME).unwrap()).unwrap();
    let mut m = Mechanics2D::new();
    for _ in 0..30 { m.step(&mut w, &Pool::new(1), 1.0 / 60.0); }
    assert!(pos_of(&w, hero).y > 3.0);
    w.set(hero, WalkerExtra2D::NAME, "drop_through", &Value::U32(1)).unwrap();
    for _ in 0..60 { m.step(&mut w, &Pool::new(1), 1.0 / 60.0); }
    assert!(pos_of(&w, hero).y < 1.5, "failed to drop through: y={}", pos_of(&w, hero).y);
}

#[test]
fn coyote_time_allows_delayed_ledge_jump() {
    let mut w = new_flat_world();
    spawn_body(&mut w, 0, 1, Vec3::new(-2.0, 1.5, 0.0), Vec3::new(2.0, 0.5, 0.0));
    let hero = spawn_walker(&mut w, Vec3::new(-0.2, 2.91, 0.0));
    w.add(hero, w.table_number(WalkerExtra2D::NAME).unwrap()).unwrap();
    w.set(hero, WalkerExtra2D::NAME, "coyote_time", &Value::F32(0.25)).unwrap();
    let mut m = Mechanics2D::new();
    for _ in 0..10 { m.step(&mut w, &Pool::new(1), 1.0 / 60.0); }
    w.set(hero, "walker", "wish", &Value::Vec3(Vec3::new(6.0, 0.0, 0.0))).unwrap();
    for _ in 0..8 { m.step(&mut w, &Pool::new(1), 1.0 / 60.0); }
    let grounded = match w.get(hero, "walker", "grounded").unwrap() { Value::U32(g) => g, _ => 1 };
    let coyote = match w.get(hero, WalkerExtra2D::NAME, "coyote_ready").unwrap() {
        Value::U32(c) => c, _ => 0,
    };
    assert!(grounded == 0 && coyote == 1, "expected coyote window off ledge");
    w.set(hero, "walker", "jump", &Value::F32(8.0)).unwrap();
    m.step(&mut w, &Pool::new(1), 1.0 / 60.0);
    let vy = match w.get(hero, "walker", "velocity").unwrap() { Value::Vec3(v) => v.y, _ => 0.0 };
    assert!(vy > 5.0, "coyote jump did not fire: vy={vy}");
}

#[test]
fn jump_buffer_fires_on_touchdown() {
    let mut w = new_flat_world();
    spawn_body(&mut w, 0, 1, Vec3::new(0.0, -0.5, 0.0), Vec3::new(20.0, 0.5, 0.0));
    let hero = spawn_walker(&mut w, Vec3::new(0.0, 1.3, 0.0));
    w.add(hero, w.table_number(WalkerExtra2D::NAME).unwrap()).unwrap();
    w.set(hero, WalkerExtra2D::NAME, "jump_buffer", &Value::F32(0.25)).unwrap();
    let mut m = Mechanics2D::new();
    m.step(&mut w, &Pool::new(1), 1.0 / 60.0);
    // Press jump while still falling slightly above ground.
    w.set(hero, "walker", "jump", &Value::F32(7.0)).unwrap();
    let mut jumped_up = false;
    for _ in 0..40 {
        m.step(&mut w, &Pool::new(1), 1.0 / 60.0);
        let vy = match w.get(hero, "walker", "velocity").unwrap() { Value::Vec3(v) => v.y, _ => 0.0 };
        if vy > 4.0 { jumped_up = true; break; }
    }
    assert!(jumped_up, "buffered jump failed to trigger on landing");
}
