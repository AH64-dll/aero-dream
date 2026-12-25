//! First 15 unit tests for `aero-minds`: navmesh tile builds, goals, doors, jumps, and avoidance.

use crate::*;
use aero_jobs::Pool;
use aero_math::{Quat, Vec3};
use aero_script::components::engine_schemas;
use aero_script::Component;
use aero_world::{Entity, Value, World};

pub(crate) fn new_world() -> World {
    let mut w = World::new();
    for s in engine_schemas() { w.define(s).unwrap(); }
    for s in minds_schemas() { w.define(s).unwrap(); }
    w
}

pub(crate) fn spawn_static_box(w: &mut World, pos: Vec3, half: Vec3) -> Entity {
    let e = w.spawn(None);
    w.add(e, w.table_number("place").unwrap()).unwrap();
    w.add(e, w.table_number("body").unwrap()).unwrap();
    w.set(e, "place", "position", &Value::Vec3(pos)).unwrap();
    w.set(e, "body", "kind", &Value::U32(0)).unwrap();
    w.set(e, "body", "shape", &Value::U32(1)).unwrap();
    w.set(e, "body", "half", &Value::Vec3(half)).unwrap();
    e
}

pub(crate) fn spawn_agent(w: &mut World, pos: Vec3, with_walker: bool) -> Entity {
    let e = w.spawn(None);
    w.add(e, w.table_number("place").unwrap()).unwrap();
    w.set(e, "place", "position", &Value::Vec3(pos)).unwrap();
    if with_walker {
        w.add(e, w.table_number("walker").unwrap()).unwrap();
    }
    e
}

pub(crate) fn pos_of(w: &World, e: Entity) -> Vec3 {
    match w.get(e, "place", "position").unwrap() { Value::Vec3(v) => v, _ => panic!("expected vec3") }
}

pub(crate) fn wish_of(w: &World, e: Entity) -> Vec3 {
    match w.get(e, "walker", "wish").unwrap() { Value::Vec3(v) => v, _ => panic!("expected vec3") }
}

#[test]
fn navmesh_builds_from_static_bodies_incrementally() {
    let mut w = new_world();
    spawn_static_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(10.0, 0.5, 10.0));
    let mut m = Minds::new();
    m.tiles_per_tick = 1;
    let pool = Pool::new(2);
    m.step(&mut w, &pool, 1.0 / 60.0);
    assert!(m.rebuilt_tiles_total == 1);
    assert!(m.pending_tiles() > 0, "expected remaining tiles queued");
    m.flush_nav(&w, &pool);
    assert_eq!(m.pending_tiles(), 0);
    assert!(m.nav.poly_count() > 0);
}

#[test]
fn hills_are_walked_on_where_they_are() {
    let mut w = new_world();
    let hill = spawn_static_box(&mut w, Vec3::ZERO, Vec3::ZERO);
    w.add(hill, w.table_number("model").unwrap()).unwrap();
    let name = w.texts.put("land 16");
    w.set(hill, "model", "shape", &aero_world::Value::Text(name)).unwrap();
    w.set(hill, "body", "shape", &aero_world::Value::U32(0)).unwrap();
    // A slope that goes up by 2 metres over 16.
    let positions = vec![
        Vec3::new(-8.0, 0.0, -8.0), Vec3::new(8.0, 2.0, -8.0), Vec3::new(8.0, 2.0, 8.0), Vec3::new(-8.0, 0.0, 8.0),
    ];
    let solid = crate::Solid {
        bounds: aero_math::Aabb::of(&positions), positions, triangles: vec![[0, 3, 1], [1, 3, 2]], is_exact: true,
    };
    let solid = std::sync::Arc::new(solid);
    let mut m = Minds::new();
    m.solids = Some(Box::new(move |name| (name == "land 16").then(|| solid.clone())));
    m.flush_nav(&w, &Pool::new(2));
    let near = |x: f32, y: f32| m.nav.nearest_point(Vec3::new(x, y, 0.0), 0.5).is_some();
    assert!(near(-5.0, 0.4) && near(5.0, 1.6), "the slope can't be walked on");
    assert!(!near(-5.0, 2.0), "it is as high as its box");
    assert!(!m.segment_visible(Vec3::new(3.0, 0.2, 0.0), Vec3::new(3.0, 3.0, 0.0)));
    assert!(m.segment_visible(Vec3::new(-6.0, 1.5, 0.0), Vec3::new(-3.0, 1.5, 0.0)));
}

#[test]
fn untouched_tiles_do_not_rebuild_when_far_body_changes() {
    let mut w = new_world();
    spawn_static_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(14.0, 0.5, 14.0));
    let mut m = Minds::new();
    let pool = Pool::new(2);
    m.flush_nav(&w, &pool);
    let built_before = m.rebuilt_tiles_total;
    // Place a small pillar at one corner.
    spawn_static_box(&mut w, Vec3::new(10.0, 1.0, 10.0), Vec3::splat(0.5));
    m.flush_nav(&w, &pool);
    let rebuilt_delta = m.rebuilt_tiles_total - built_before;
    assert!(rebuilt_delta > 0 && rebuilt_delta <= 4, "too many tiles rebuilt: {rebuilt_delta}");
}

#[test]
fn dynamic_bodies_are_ignored_by_navmesh_builder() {
    let mut w = new_world();
    let dyn_b = w.spawn(None);
    w.add(dyn_b, w.table_number("place").unwrap()).unwrap();
    w.add(dyn_b, w.table_number("body").unwrap()).unwrap();
    w.set(dyn_b, "body", "kind", &Value::U32(2)).unwrap();
    w.set(dyn_b, "body", "half", &Value::Vec3(Vec3::splat(4.0))).unwrap();
    let mut m = Minds::new();
    m.flush_nav(&w, &Pool::new(1));
    assert_eq!(m.nav.poly_count(), 0);
}

#[test]
fn navmesh_removes_tiles_when_static_floor_despawns() {
    let mut w = new_world();
    let fl = spawn_static_box(&mut w, Vec3::new(2.0, -0.5, 2.0), Vec3::new(3.0, 0.5, 3.0));
    let mut m = Minds::new();
    m.flush_nav(&w, &Pool::new(1));
    assert!(m.nav.poly_count() > 0);
    assert!(w.despawn(fl));
    m.flush_nav(&w, &Pool::new(1));
    assert_eq!(m.nav.poly_count(), 0);
}

#[test]
fn goal_steers_walker_and_emits_arrived() {
    let mut w = new_world();
    spawn_static_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(12.0, 0.5, 12.0));
    let a = spawn_agent(&mut w, Vec3::new(-4.0, 0.0, 0.0), true);
    w.add(a, w.table_number(Goal::NAME).unwrap()).unwrap();
    w.set(a, Goal::NAME, "position", &Value::Vec3(Vec3::new(4.0, 0.0, 0.0))).unwrap();
    w.set(a, Goal::NAME, "speed", &Value::F32(4.0)).unwrap();
    let mut m = Minds::new();
    let pool = Pool::new(1);
    m.flush_nav(&w, &pool);
    m.step(&mut w, &pool, 1.0 / 60.0);
    assert!(wish_of(&w, a).x > 1.0, "expected +X wish, got {:?}", wish_of(&w, a));
    // Place agent at goal and confirm `arrived` event fires.
    w.set(a, "place", "position", &Value::Vec3(Vec3::new(3.8, 0.0, 0.0))).unwrap();
    m.step(&mut w, &pool, 1.0 / 60.0);
    w.end_tick();
    let ev_arr = w.texts.put("arrived");
    assert!(w.events.last().iter().any(|e| e.kind == ev_arr && e.source == a));
}

#[test]
fn goal_steers_around_wall_obstacle() {
    let mut w = new_world();
    spawn_static_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(10.0, 0.5, 10.0));
    // Blocking wall leaving a gap around +Z.
    spawn_static_box(&mut w, Vec3::new(0.0, 1.5, -4.0), Vec3::new(0.6, 1.5, 6.0));
    let a = spawn_agent(&mut w, Vec3::new(-4.0, 0.0, -4.0), false);
    w.add(a, w.table_number(Goal::NAME).unwrap()).unwrap();
    w.set(a, Goal::NAME, "position", &Value::Vec3(Vec3::new(4.0, 0.0, -4.0))).unwrap();
    w.set(a, Goal::NAME, "speed", &Value::F32(5.0)).unwrap();
    let mut m = Minds::new();
    let pool = Pool::new(2);
    m.flush_nav(&w, &pool);
    let mut went_around = false;
    for _ in 0..420 {
        m.step(&mut w, &pool, 1.0 / 60.0);
        if pos_of(&w, a).z > 1.5 { went_around = true; }
    }
    assert!(went_around, "agent did not route around wall");
    assert!(pos_of(&w, a).x > 2.5, "agent did not reach far side: {:?}", pos_of(&w, a));
}

#[test]
fn goal_follows_moving_target_entity() {
    let mut w = new_world();
    spawn_static_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(12.0, 0.5, 12.0));
    let target = spawn_agent(&mut w, Vec3::new(4.0, 0.0, 0.0), false);
    let a = spawn_agent(&mut w, Vec3::new(-4.0, 0.0, 0.0), false);
    w.add(a, w.table_number(Goal::NAME).unwrap()).unwrap();
    w.set(a, Goal::NAME, "target", &Value::Entity(target)).unwrap();
    let mut m = Minds::new();
    let pool = Pool::new(1);
    m.flush_nav(&w, &pool);
    for _ in 0..60 { m.step(&mut w, &pool, 1.0 / 60.0); }
    let x1 = pos_of(&w, a).x;
    assert!(x1 > -2.0);
    w.set(target, "place", "position", &Value::Vec3(Vec3::new(0.0, 0.0, 5.0))).unwrap();
    for _ in 0..90 { m.step(&mut w, &pool, 1.0 / 60.0); }
    assert!(pos_of(&w, a).z > 1.0, "agent did not follow moved target: {:?}", pos_of(&w, a));
}

#[test]
fn goal_uses_nav_door_and_stops_when_closed() {
    let mut w = new_world();
    spawn_static_box(&mut w, Vec3::new(-5.0, -0.5, 0.0), Vec3::new(3.0, 0.5, 3.0));
    spawn_static_box(&mut w, Vec3::new(5.0, -0.5, 0.0), Vec3::new(3.0, 0.5, 3.0));
    let door = w.spawn(None);
    w.add(door, w.table_number("place").unwrap()).unwrap();
    w.add(door, w.table_number(NavDoor::NAME).unwrap()).unwrap();
    w.set(door, "place", "position", &Value::Vec3(Vec3::new(-2.5, 0.0, 0.0))).unwrap();
    w.set(door, NavDoor::NAME, "end_offset", &Value::Vec3(Vec3::new(5.0, 0.0, 0.0))).unwrap();
    w.set(door, NavDoor::NAME, "open", &Value::U32(1)).unwrap();
    let a = spawn_agent(&mut w, Vec3::new(-5.0, 0.0, 0.0), false);
    w.add(a, w.table_number(Goal::NAME).unwrap()).unwrap();
    w.set(a, Goal::NAME, "position", &Value::Vec3(Vec3::new(5.0, 0.0, 0.0))).unwrap();
    w.set(a, Goal::NAME, "speed", &Value::F32(5.0)).unwrap();
    let mut m = Minds::new();
    let pool = Pool::new(1);
    m.flush_nav(&w, &pool);
    for _ in 0..240 { m.step(&mut w, &pool, 1.0 / 60.0); }
    assert!(pos_of(&w, a).x > 2.0, "agent failed to cross open nav door: {:?}", pos_of(&w, a));

    // Close door and spawn a second agent on the left side.
    w.set(door, NavDoor::NAME, "open", &Value::U32(0)).unwrap();
    let b = spawn_agent(&mut w, Vec3::new(-5.0, 0.0, 0.0), false);
    w.add(b, w.table_number(Goal::NAME).unwrap()).unwrap();
    w.set(b, Goal::NAME, "position", &Value::Vec3(Vec3::new(5.0, 0.0, 0.0))).unwrap();
    for _ in 0..120 { m.step(&mut w, &pool, 1.0 / 60.0); }
    assert!(pos_of(&w, b).x < -1.0, "agent crossed closed nav door: {:?}", pos_of(&w, b));
}

#[test]
fn goal_triggers_jump_on_nav_jump_link() {
    let mut w = new_world();
    spawn_static_box(&mut w, Vec3::new(-5.0, -0.5, 0.0), Vec3::new(3.0, 0.5, 3.0));
    spawn_static_box(&mut w, Vec3::new(5.0, -0.5, 0.0), Vec3::new(3.0, 0.5, 3.0));
    let jmp = w.spawn(None);
    w.add(jmp, w.table_number("place").unwrap()).unwrap();
    w.add(jmp, w.table_number(NavJump::NAME).unwrap()).unwrap();
    w.set(jmp, "place", "position", &Value::Vec3(Vec3::new(-2.5, 0.0, 0.0))).unwrap();
    w.set(jmp, NavJump::NAME, "end_offset", &Value::Vec3(Vec3::new(5.0, 0.0, 0.0))).unwrap();
    let a = spawn_agent(&mut w, Vec3::new(-2.6, 0.0, 0.0), true);
    w.add(a, w.table_number(Goal::NAME).unwrap()).unwrap();
    w.set(a, Goal::NAME, "position", &Value::Vec3(Vec3::new(5.0, 0.0, 0.0))).unwrap();
    w.set(a, Goal::NAME, "jump_speed", &Value::F32(6.5)).unwrap();
    let mut m = Minds::new();
    let pool = Pool::new(1);
    m.flush_nav(&w, &pool);
    m.step(&mut w, &pool, 1.0 / 60.0);
    let jval = match w.get(a, "walker", "jump").unwrap() { Value::F32(v) => v, _ => 0.0 };
    assert!(jval >= 6.0, "expected jump link to set Walker.jump, got {jval}");
}

#[test]
fn orca_avoids_head_on_collisions_between_agents() {
    let mut w = new_world();
    spawn_static_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(10.0, 0.5, 10.0));
    let a = spawn_agent(&mut w, Vec3::new(-3.0, 0.0, 0.0), false);
    let b = spawn_agent(&mut w, Vec3::new(3.0, 0.0, 0.0), false);
    let gt = w.table_number(Goal::NAME).unwrap();
    w.add(a, gt).unwrap(); w.add(b, gt).unwrap();
    w.set(a, Goal::NAME, "position", &Value::Vec3(Vec3::new(3.0, 0.0, 0.0))).unwrap();
    w.set(b, Goal::NAME, "position", &Value::Vec3(Vec3::new(-3.0, 0.0, 0.0))).unwrap();
    let mut m = Minds::new();
    let pool = Pool::new(2);
    m.flush_nav(&w, &pool);
    let mut min_dist = f32::MAX;
    for _ in 0..180 {
        m.step(&mut w, &pool, 1.0 / 60.0);
        min_dist = min_dist.min((pos_of(&w, a) - pos_of(&w, b)).length());
    }
    assert!(min_dist > 0.5, "agents overlapped head-on: min_dist={min_dist}");
    assert!(pos_of(&w, a).x > 1.5 && pos_of(&w, b).x < -1.5);
}

#[test]
fn stuck_event_fires_when_agent_cannot_progress() {
    let mut w = new_world();
    spawn_static_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(6.0, 0.5, 6.0));
    let a = spawn_agent(&mut w, Vec3::new(0.0, 0.0, 0.0), true);
    w.add(a, w.table_number(Goal::NAME).unwrap()).unwrap();
    w.set(a, Goal::NAME, "position", &Value::Vec3(Vec3::new(4.0, 0.0, 0.0))).unwrap();
    let mut m = Minds::new();
    let pool = Pool::new(1);
    m.flush_nav(&w, &pool);
    let ev_stuck = w.texts.put("stuck");
    let mut saw_stuck = false;
    // Walker entity has no physics updating its Place, so it stays stationary and triggers `stuck`.
    for _ in 0..80 {
        m.step(&mut w, &pool, 1.0 / 60.0);
        if w.events.last().iter().any(|e| e.kind == ev_stuck && e.source == a) {
            saw_stuck = true;
            break;
        }
        w.end_tick();
    }
    assert!(saw_stuck, "stuck event never fired");
}

#[test]
fn goal_repath_flag_resets_to_zero() {
    let mut w = new_world();
    spawn_static_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(6.0, 0.5, 6.0));
    let a = spawn_agent(&mut w, Vec3::new(-2.0, 0.0, 0.0), true);
    w.add(a, w.table_number(Goal::NAME).unwrap()).unwrap();
    w.set(a, Goal::NAME, "position", &Value::Vec3(Vec3::new(2.0, 0.0, 0.0))).unwrap();
    w.set(a, Goal::NAME, "repath", &Value::U32(1)).unwrap();
    let mut m = Minds::new();
    let pool = Pool::new(1);
    m.flush_nav(&w, &pool);
    m.step(&mut w, &pool, 1.0 / 60.0);
    let rep = match w.get(a, Goal::NAME, "repath").unwrap() { Value::U32(v) => v, _ => 1 };
    assert_eq!(rep, 0);
}

#[test]
fn eyes_sees_and_loses_with_cone_and_wall_occlusion() {
    let mut w = new_world();
    let wall = spawn_static_box(&mut w, Vec3::new(0.0, 1.0, -4.0), Vec3::new(3.0, 2.0, 0.5));
    let guard = spawn_agent(&mut w, Vec3::ZERO, false);
    w.add(guard, w.table_number(Eyes::NAME).unwrap()).unwrap();
    w.set(guard, "place", "rotation", &Value::Quat(Quat::IDENTITY)).unwrap();
    let target = spawn_agent(&mut w, Vec3::new(0.0, 0.0, -8.0), false);
    w.add(target, w.table_number(SenseTag::NAME).unwrap()).unwrap();
    let mut m = Minds::new();
    let pool = Pool::new(1);
    m.flush_nav(&w, &pool);
    let ev_sees = w.texts.put("sees");
    let ev_loses = w.texts.put("loses");
    // Blocked by wall.
    m.step(&mut w, &pool, 1.0 / 60.0);
    w.end_tick();
    assert!(w.events.last().iter().all(|e| e.kind != ev_sees));
    // Remove wall -> sees!
    assert!(w.despawn(wall));
    m.flush_nav(&w, &pool);
    m.step(&mut w, &pool, 1.0 / 60.0);
    w.end_tick();
    assert!(w.events.last().iter().any(|e| e.kind == ev_sees && e.source == guard && e.target == target));
    // Move target behind guard -> loses!
    w.set(target, "place", "position", &Value::Vec3(Vec3::new(0.0, 0.0, 8.0))).unwrap();
    m.step(&mut w, &pool, 1.0 / 60.0);
    w.end_tick();
    assert!(w.events.last().iter().any(|e| e.kind == ev_loses && e.source == guard && e.target == target));
}

#[test]
fn eyes_remembers_target_until_memory_decays() {
    let mut w = new_world();
    let guard = spawn_agent(&mut w, Vec3::ZERO, false);
    w.add(guard, w.table_number(Eyes::NAME).unwrap()).unwrap();
    w.set(guard, Eyes::NAME, "memory_time", &Value::F32(0.5)).unwrap();
    let tgt = spawn_agent(&mut w, Vec3::new(0.0, 0.0, -5.0), false);
    w.add(tgt, w.table_number(SenseTag::NAME).unwrap()).unwrap();
    let mut m = Minds::new();
    let pool = Pool::new(1);
    m.step(&mut w, &pool, 1.0 / 60.0);
    w.set(tgt, "place", "position", &Value::Vec3(Vec3::new(0.0, 0.0, 10.0))).unwrap();
    m.step(&mut w, &pool, 1.0 / 60.0);
    let bt_soon = match w.get(guard, Eyes::NAME, "best_target").unwrap() {
        Value::Entity(e) => e, _ => Entity::NONE,
    };
    assert_eq!(bt_soon, tgt, "forgot target immediately");
    for _ in 0..45 { m.step(&mut w, &pool, 1.0 / 60.0); }
    let bt_later = match w.get(guard, Eyes::NAME, "best_target").unwrap() { Value::Entity(e) => e, _ => tgt };
    assert!(bt_later.is_none(), "memory did not expire");
}

#[test]
fn ears_hears_noise_component_and_emitted_sound() {
    let mut w = new_world();
    let guard = spawn_agent(&mut w, Vec3::ZERO, false);
    w.add(guard, w.table_number(Ears::NAME).unwrap()).unwrap();
    let bell = spawn_agent(&mut w, Vec3::new(5.0, 0.0, 0.0), false);
    w.add(bell, w.table_number(Noise::NAME).unwrap()).unwrap();
    w.set(bell, Noise::NAME, "radius", &Value::F32(15.0)).unwrap();
    w.set(bell, Noise::NAME, "trigger", &Value::U32(1)).unwrap();
    let mut m = Minds::new();
    let pool = Pool::new(1);
    m.step(&mut w, &pool, 1.0 / 60.0);
    w.end_tick();
    let ev_hears = w.texts.put("hears");
    assert!(w.events.last().iter().any(|e| e.kind == ev_hears && e.source == guard && e.target == bell));
    m.emit_sound(bell, Vec3::new(2.0, 0.0, 0.0), 10.0, 1.0, 0);
    m.step(&mut w, &pool, 1.0 / 60.0);
    w.end_tick();
    assert!(w.events.last().iter().any(|e| e.kind == ev_hears && e.source == guard));
}
