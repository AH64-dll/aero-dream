//! Tests for `aero-mech` Part B features: joints, doors, lifts, cars, water, ragdolls,
//! cloth, ropes, fight hit sweeps, breakables, save/load 500-tick hash, and thread identity.

use crate::*;
use aero_jobs::Pool;
use aero_math::Vec3;
use aero_script::components::engine_schemas;
use aero_script::Component;
use aero_world::{Entity, Value, World};

fn new_world() -> World {
    let mut w = World::new();
    for s in engine_schemas() { w.define(s).unwrap(); }
    for s in mech_schemas() { w.define(s).unwrap(); }
    w
}

fn spawn_body(w: &mut World, kind: u32, shape: u32, pos: Vec3, half: Vec3) -> Entity {
    let pt = w.table_number("place").unwrap();
    let bt = w.table_number("body").unwrap();
    let e = w.spawn(None);
    w.add(e, pt).unwrap();
    w.add(e, bt).unwrap();
    w.set(e, "place", "position", &Value::Vec3(pos)).unwrap();
    w.set(e, "body", "kind", &Value::U32(kind)).unwrap();
    w.set(e, "body", "shape", &Value::U32(shape)).unwrap();
    w.set(e, "body", "half", &Value::Vec3(half)).unwrap();
    e
}

fn pos_of(w: &World, e: Entity) -> Vec3 {
    match w.get(e, "place", "position").unwrap() {
        Value::Vec3(v) => v,
        _ => panic!("expected vec3"),
    }
}

fn add_joint(w: &mut World, a: Entity, b: Entity, kind: u32) {
    let jt = w.table_number(JointLink::NAME).unwrap();
    w.add(a, jt).unwrap();
    w.set(a, JointLink::NAME, "target", &Value::Entity(b)).unwrap();
    w.set(a, JointLink::NAME, "kind", &Value::U32(kind)).unwrap();
}

#[test]
fn joint_fixed_holds_two_entities_together() {
    let pool = Pool::new(2);
    let mut w = new_world();
    let a = spawn_body(&mut w, 0, 1, Vec3::new(0.0, 4.0, 0.0), Vec3::splat(0.5));
    let b = spawn_body(&mut w, 2, 1, Vec3::new(1.5, 4.0, 0.0), Vec3::splat(0.4));
    add_joint(&mut w, a, b, 0);
    w.set(a, JointLink::NAME, "anchor_a", &Value::Vec3(Vec3::new(0.75, 0.0, 0.0))).unwrap();
    w.set(a, JointLink::NAME, "anchor_b", &Value::Vec3(Vec3::new(-0.75, 0.0, 0.0))).unwrap();
    let mut m = Mechanics::new();
    for _ in 0..90 { m.step(&mut w, &pool, 1.0 / 60.0); }
    let d = (pos_of(&w, b) - pos_of(&w, a)).length();
    assert!((d - 1.5).abs() < 0.15, "fixed joint drifted: d={d}");
}

#[test]
fn joint_hinge_motor_and_limits() {
    let pool = Pool::new(2);
    let mut w = new_world();
    let a = spawn_body(&mut w, 0, 1, Vec3::new(0.0, 3.0, 0.0), Vec3::splat(0.3));
    let b = spawn_body(&mut w, 2, 1, Vec3::new(0.0, 3.0, 0.0), Vec3::new(0.8, 0.2, 0.2));
    add_joint(&mut w, a, b, 1);
    w.set(a, JointLink::NAME, "axis", &Value::Vec3(Vec3::Y)).unwrap();
    w.set(a, JointLink::NAME, "limit_on", &Value::U32(1)).unwrap();
    w.set(a, JointLink::NAME, "min_val", &Value::F32(0.0)).unwrap();
    w.set(a, JointLink::NAME, "max_val", &Value::F32(1.0)).unwrap();
    w.set(a, JointLink::NAME, "motor_on", &Value::U32(1)).unwrap();
    w.set(a, JointLink::NAME, "motor_speed", &Value::F32(4.0)).unwrap();
    w.set(a, JointLink::NAME, "motor_force", &Value::F32(100.0)).unwrap();
    let mut m = Mechanics::new();
    for _ in 0..60 { m.step(&mut w, &pool, 1.0 / 60.0); }
    let q = match w.get(b, "place", "rotation").unwrap() { Value::Quat(q) => q, _ => unreachable!() };
    let ang = 2.0 * aero_math::atan2(q.vector().length(), q.w.abs());
    assert!(ang > 0.5 && ang < 1.25, "hinge motor/limit out of range: ang={ang}");
}

#[test]
fn joint_slider_ball_rope_and_spring() {
    let pool = Pool::new(2);
    let mut w = new_world();
    // Slider
    let s0 = spawn_body(&mut w, 0, 1, Vec3::new(-6.0, 5.0, 0.0), Vec3::splat(0.3));
    let s1 = spawn_body(&mut w, 2, 1, Vec3::new(-6.0, 5.0, 0.0), Vec3::splat(0.3));
    add_joint(&mut w, s0, s1, 2);
    w.set(s0, JointLink::NAME, "axis", &Value::Vec3(Vec3::X)).unwrap();
    w.set(s0, JointLink::NAME, "limit_on", &Value::U32(1)).unwrap();
    w.set(s0, JointLink::NAME, "min_val", &Value::F32(0.0)).unwrap();
    w.set(s0, JointLink::NAME, "max_val", &Value::F32(2.0)).unwrap();
    w.set(s0, JointLink::NAME, "motor_on", &Value::U32(1)).unwrap();
    w.set(s0, JointLink::NAME, "motor_speed", &Value::F32(4.0)).unwrap();
    w.set(s0, JointLink::NAME, "motor_force", &Value::F32(200.0)).unwrap();
    // Ball
    let b0 = spawn_body(&mut w, 0, 1, Vec3::new(0.0, 6.0, 0.0), Vec3::splat(0.2));
    let b1 = spawn_body(&mut w, 2, 2, Vec3::new(0.0, 4.5, 0.0), Vec3::splat(0.3));
    add_joint(&mut w, b0, b1, 3);
    w.set(b0, JointLink::NAME, "anchor_b", &Value::Vec3(Vec3::new(0.0, 1.5, 0.0))).unwrap();
    // Rope
    let r0 = spawn_body(&mut w, 0, 1, Vec3::new(6.0, 6.0, 0.0), Vec3::splat(0.2));
    let r1 = spawn_body(&mut w, 2, 2, Vec3::new(6.0, 4.5, 0.0), Vec3::splat(0.3));
    add_joint(&mut w, r0, r1, 4);
    w.set(r0, JointLink::NAME, "max_val", &Value::F32(2.0)).unwrap();
    // Spring (distance)
    let d0 = spawn_body(&mut w, 0, 1, Vec3::new(12.0, 6.0, 0.0), Vec3::splat(0.2));
    let d1 = spawn_body(&mut w, 2, 2, Vec3::new(12.0, 3.0, 0.0), Vec3::splat(0.3));
    add_joint(&mut w, d0, d1, 5);
    w.set(d0, JointLink::NAME, "rest_len", &Value::F32(2.0)).unwrap();
    w.set(d0, JointLink::NAME, "spring_hz", &Value::F32(4.0)).unwrap();
    w.set(d0, JointLink::NAME, "spring_damp", &Value::F32(0.8)).unwrap();

    let mut m = Mechanics::new();
    for _ in 0..90 { m.step(&mut w, &pool, 1.0 / 60.0); }
    assert!(pos_of(&w, s1).x > -4.3 && pos_of(&w, s1).x < -3.8, "slider={:?}", pos_of(&w, s1));
    assert!((pos_of(&w, b1) - pos_of(&w, b0)).length() < 1.65, "ball drifted");
    assert!((pos_of(&w, r1) - pos_of(&w, r0)).length() < 2.35, "rope stretched");
    assert!(pos_of(&w, d1).y > 3.2 && pos_of(&w, d1).y < 4.5, "spring={:?}", pos_of(&w, d1));
}

#[test]
fn door_opens_and_closes() {
    let pool = Pool::new(1);
    let mut w = new_world();
    let frame = spawn_body(&mut w, 0, 1, Vec3::new(-0.55, 1.0, 0.0), Vec3::new(0.1, 1.0, 0.1));
    let door = spawn_body(&mut w, 2, 1, Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.5, 1.0, 0.08));
    let dtbl = w.table_number(Door::NAME).unwrap();
    w.add(door, dtbl).unwrap();
    w.set(door, Door::NAME, "frame", &Value::Entity(frame)).unwrap();
    w.set(door, Door::NAME, "hinge_offset", &Value::Vec3(Vec3::new(-0.5, 0.0, 0.0))).unwrap();
    w.set(door, Door::NAME, "open_angle", &Value::F32(1.4)).unwrap();
    w.set(door, Door::NAME, "open", &Value::U32(1)).unwrap();
    let mut m = Mechanics::new();
    for _ in 0..90 { m.step(&mut w, &pool, 1.0 / 60.0); }
    let ang_open = match w.get(door, Door::NAME, "angle").unwrap() { Value::F32(v) => v, _ => 0.0 };
    assert!(ang_open > 0.9, "door failed to open: angle={ang_open}");
    w.set(door, Door::NAME, "open", &Value::U32(0)).unwrap();
    for _ in 0..120 { m.step(&mut w, &pool, 1.0 / 60.0); }
    let ang_closed = match w.get(door, Door::NAME, "angle").unwrap() { Value::F32(v) => v, _ => 1.0 };
    assert!(ang_closed.abs() < 0.35, "door failed to close: angle={ang_closed}");
}

#[test]
fn door_opens_away_from_who_comes_and_closes_behind() {
    let pool = Pool::new(1);
    for from in [1.5, -1.5] {
        let mut w = new_world();
        spawn_body(&mut w, 0, 1, Vec3::new(-0.6, 1.0, 0.0), Vec3::new(0.1, 1.0, 0.1));
        let door = spawn_body(&mut w, 2, 1, Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.5, 1.0, 0.04));
        w.add(door, w.table_number(Door::NAME).unwrap()).unwrap();
        w.set(door, Door::NAME, "hinge_offset", &Value::Vec3(Vec3::new(-0.5, 0.0, 0.0))).unwrap();
        w.set(door, Door::NAME, "near", &Value::F32(1.7)).unwrap();
        let who = w.spawn(None);
        for name in ["place", "walker"] {
            w.add(who, w.table_number(name).unwrap()).unwrap();
        }
        w.set(who, "place", "position", &Value::Vec3(Vec3::new(0.0, 0.9, from))).unwrap();
        let mut m = Mechanics::new();
        let mut leaf = |w: &mut World, wish: f32| {
            w.set(who, "walker", "wish", &Value::Vec3(Vec3::new(0.0, 0.0, wish))).unwrap();
            // It only comes here, so that nothing pushes the door open.
            w.set(who, "place", "position", &Value::Vec3(Vec3::new(0.0, 0.9, if wish == 0.0 { from * 4.0 } else { from }))).unwrap();
            m.step(w, &pool, 1.0 / 60.0);
            pos_of(w, door).z
        };
        let open = (0..60).fold(0.0, |_, _| leaf(&mut w, -from));
        assert!(open * from < -0.4, "from {from}: {open}");
        let closed = (0..180).fold(0.0, |_, _| leaf(&mut w, 0.0));
        assert!(closed.abs() < 0.05, "from {from}: {closed}");
    }
}

#[test]
fn lift_travels_to_target_height() {
    let pool = Pool::new(1);
    let mut w = new_world();
    let rail = spawn_body(&mut w, 0, 1, Vec3::new(0.0, 0.0, 0.0), Vec3::splat(0.2));
    let plat = spawn_body(&mut w, 2, 1, Vec3::new(0.0, 0.5, 0.0), Vec3::new(1.5, 0.2, 1.5));
    let lt = w.table_number(Lift::NAME).unwrap();
    w.add(plat, lt).unwrap();
    w.set(plat, Lift::NAME, "rail", &Value::Entity(rail)).unwrap();
    w.set(plat, Lift::NAME, "max_height", &Value::F32(4.0)).unwrap();
    w.set(plat, Lift::NAME, "target", &Value::F32(3.0)).unwrap();
    w.set(plat, Lift::NAME, "force", &Value::F32(50000.0)).unwrap();
    let mut m = Mechanics::new();
    for _ in 0..180 { m.step(&mut w, &pool, 1.0 / 60.0); }
    let p = pos_of(&w, plat).y;
    assert!(p > 2.8 && p < 4.1, "lift missed target height: y={p}");
}

#[test]
fn car_accelerates_forward_on_flat_ground() {
    let pool = Pool::new(2);
    let mut w = new_world();
    let _floor = spawn_body(&mut w, 0, 1, Vec3::new(0.0, -0.5, 0.0), Vec3::new(200.0, 0.5, 200.0));
    let car = spawn_body(&mut w, 2, 1, Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.9, 0.4, 2.0));
    w.set(car, "body", "density", &Value::F32(250.0)).unwrap();
    let ct = w.table_number(Car::NAME).unwrap();
    w.add(car, ct).unwrap();
    w.set(car, Car::NAME, "throttle", &Value::F32(1.0)).unwrap();
    let mut m = Mechanics::new();
    for _ in 0..120 { m.step(&mut w, &pool, 1.0 / 60.0); }
    let p = pos_of(&w, car);
    let grounded = match w.get(car, Car::NAME, "grounded_wheels").unwrap() { Value::U32(n) => n, _ => 0 };
    assert!(grounded >= 2, "car not grounded: {grounded}");
    assert!(p.z < -2.0, "car failed to drive along -Z: pos={p:?}");
    // Backwards it brakes first. The wheel that one sees turns with it, and steers to the right.
    let wheel = w.spawn(None);
    for t in ["place", "wheel"] {
        let t = w.table_number(t).unwrap();
        w.add(wheel, t).unwrap();
    }
    w.set(wheel, "place", "parent", &Value::Entity(car)).unwrap();
    w.set(car, Car::NAME, "throttle", &Value::F32(-1.0)).unwrap();
    w.set(car, Car::NAME, "steer", &Value::F32(1.0)).unwrap();
    let mut turns = Vec::new();
    for _ in 0..360 {
        m.step(&mut w, &pool, 1.0 / 60.0);
        let Value::Quat(q) = w.get(wheel, "place", "rotation").unwrap() else { unreachable!() };
        turns.push(q);
    }
    let speed = |w: &World| match w.get(car, "body", "velocity").unwrap() { Value::Vec3(v) => v, _ => unreachable!() };
    let Value::Quat(heading) = w.get(car, "place", "rotation").unwrap() else { unreachable!() };
    assert!(speed(&w).dot(heading * -Vec3::Z) < -2.0, "{:?}", speed(&w));
    assert!((turns[358] * Vec3::X).z > 0.1, "steers to the right: {:?}", turns[358] * Vec3::X);
    assert!(turns[357].dot(turns[358]).abs() < 0.9999, "it stands still");
    let at = pos_of(&w, wheel);
    assert!((at.x + 0.8).abs() < 1e-3 && (-0.36..0.0).contains(&at.y) && (at.z + 1.3).abs() < 1e-3, "{at:?}");
}

#[test]
fn water_floats_light_box_and_sinks_heavy_box() {
    let pool = Pool::new(1);
    let mut w = new_world();
    let wt = w.table_number(Water::NAME).unwrap();
    let pt = w.table_number("place").unwrap();
    let water = w.spawn(Some("pond"));
    w.add(water, pt).unwrap();
    w.add(water, wt).unwrap();
    w.set(water, "place", "position", &Value::Vec3(Vec3::new(0.0, -2.0, 0.0))).unwrap();
    w.set(water, Water::NAME, "half", &Value::Vec3(Vec3::new(20.0, 2.0, 20.0))).unwrap();
    let wood = spawn_body(&mut w, 2, 1, Vec3::new(-2.0, -1.0, 0.0), Vec3::splat(0.5));
    w.set(wood, "body", "density", &Value::F32(300.0)).unwrap();
    let iron = spawn_body(&mut w, 2, 1, Vec3::new(2.0, -0.2, 0.0), Vec3::splat(0.5));
    w.set(iron, "body", "density", &Value::F32(3000.0)).unwrap();
    let mut m = Mechanics::new();
    for _ in 0..180 { m.step(&mut w, &pool, 1.0 / 60.0); }
    assert!(pos_of(&w, wood).y > -0.2, "light box sank: {:?}", pos_of(&w, wood));
    assert!(pos_of(&w, iron).y < -2.0, "heavy box floated: {:?}", pos_of(&w, iron));
}

#[test]
fn ragdoll_starts_from_animated_pose_and_velocity() {
    let pool = Pool::new(2);
    let mut w = new_world();
    let _floor = spawn_body(&mut w, 0, 1, Vec3::new(0.0, -0.5, 0.0), Vec3::new(40.0, 0.5, 40.0));
    let pt = w.table_number("place").unwrap();
    let rt = w.table_number(RagdollRig::NAME).unwrap();
    let e = w.spawn(Some("hero"));
    w.add(e, pt).unwrap();
    w.add(e, rt).unwrap();
    w.set(e, "place", "position", &Value::Vec3(Vec3::new(0.0, 2.0, 0.0))).unwrap();
    w.set(e, RagdollRig::NAME, "active", &Value::U32(1)).unwrap();
    let mut m = Mechanics::new();
    let shift = Vec3::new(3.0, 2.0, -1.0);
    let tmpl = aero_physics::Ragdoll::humanoid_template(1.0);
    let custom_pelvis = shift + tmpl[0].position;
    let poses: Vec<_> = tmpl.iter().map(|b| (shift + b.position, b.rotation)).collect();
    let vels = vec![(Vec3::new(5.0, 0.0, 0.0), Vec3::ZERO); tmpl.len()];
    m.set_ragdoll_pose(e, poses, Some(vels));
    m.step(&mut w, &pool, 1.0 / 60.0);
    let bones = m.ragdoll_bone_poses(e).expect("ragdoll spawned");
    assert_eq!(bones.len(), 11);
    assert!(
        (bones[0].0.x - custom_pelvis.x).abs() < 0.3 && (bones[0].0.y - custom_pelvis.y).abs() < 0.3,
        "pelvis={:?}", bones[0].0,
    );
    assert!(bones[0].0.x > custom_pelvis.x, "ragdoll ignored initial velocity");
}

#[test]
fn cloth_and_rope_expose_readable_points_and_react_to_wind() {
    let pool = Pool::new(1);
    let mut w = new_world();
    let pt = w.table_number("place").unwrap();
    let sky = w.spawn(Some("sky"));
    w.add(sky, w.table_number("sky").unwrap()).unwrap();
    w.set(sky, "sky", "wind", &Value::Vec3(Vec3::new(8.0, 0.0, 0.0))).unwrap();
    let cloth = w.spawn(Some("flag"));
    w.add(cloth, pt).unwrap();
    w.add(cloth, w.table_number(Cloth::NAME).unwrap()).unwrap();
    w.set(cloth, "place", "position", &Value::Vec3(Vec3::new(0.0, 4.0, 0.0))).unwrap();
    let rope = w.spawn(Some("rope"));
    w.add(rope, pt).unwrap();
    w.add(rope, w.table_number(Rope::NAME).unwrap()).unwrap();
    w.set(rope, "place", "position", &Value::Vec3(Vec3::new(4.0, 4.0, 0.0))).unwrap();
    let mut m = Mechanics::new();
    for _ in 0..60 { m.step(&mut w, &pool, 1.0 / 60.0); }
    let cpts = m.cloth_points(cloth).expect("cloth points");
    let rpts = m.rope_points(rope).expect("rope points");
    assert_eq!(cpts.len(), 36);
    assert_eq!(rpts.len(), 9);
    assert!(cpts[35].x > 0.2, "cloth did not blow in wind: {:?}", cpts[35]);
    assert!(rpts[8].x > 4.1, "rope did not swing in wind: {:?}", rpts[8]);
}

#[test]
fn hit_sweep_reports_each_target_once_with_place_and_direction() {
    let pool = Pool::new(1);
    let mut w = new_world();
    let t1 = spawn_body(&mut w, 0, 1, Vec3::new(0.0, 1.0, -1.5), Vec3::splat(0.5));
    let t2 = spawn_body(&mut w, 0, 1, Vec3::new(0.0, 1.0, -3.5), Vec3::splat(0.5));
    let attacker = w.spawn(Some("sword"));
    w.add(attacker, w.table_number("place").unwrap()).unwrap();
    w.add(attacker, w.table_number(HitSweep::NAME).unwrap()).unwrap();
    w.set(attacker, "place", "position", &Value::Vec3(Vec3::new(0.0, 1.0, 0.0))).unwrap();
    w.set(attacker, HitSweep::NAME, "active", &Value::U32(1)).unwrap();
    w.set(attacker, HitSweep::NAME, "move_vec", &Value::Vec3(Vec3::new(0.0, 0.0, -5.0))).unwrap();
    let mut m = Mechanics::new();
    m.step(&mut w, &pool, 1.0 / 60.0);
    w.end_tick();
    let ev_hit = w.texts.put("sweep_hit");
    let ev_norm = w.texts.put("sweep_normal");
    let hits: Vec<_> = w.events.last().iter().filter(|e| e.kind == ev_hit).collect();
    let norms: Vec<_> = w.events.last().iter().filter(|e| e.kind == ev_norm).collect();
    assert_eq!(hits.len(), 2, "expected 2 unique hits");
    assert_eq!(norms.len(), 2);
    assert!(hits.iter().any(|e| e.target == t1) && hits.iter().any(|e| e.target == t2));
    assert!(norms[0].at.length() > 0.9);
    // Second tick with same trigger must not re-report already hit entities.
    m.step(&mut w, &pool, 1.0 / 60.0);
    w.end_tick();
    assert_eq!(w.events.last().iter().filter(|e| e.kind == ev_hit).count(), 0);
    // Bumping trigger clears history and reports again.
    w.set(attacker, HitSweep::NAME, "trigger", &Value::U32(1)).unwrap();
    m.step(&mut w, &pool, 1.0 / 60.0);
    w.end_tick();
    assert_eq!(w.events.last().iter().filter(|e| e.kind == ev_hit).count(), 2);
}

#[test]
fn a_dropped_vase_breaks_into_pieces() {
    let pool = Pool::new(1);
    let mut w = new_world();
    let _floor = spawn_body(&mut w, 0, 1, Vec3::new(0.0, -0.5, 0.0), Vec3::new(20.0, 0.5, 20.0));
    let vase = spawn_body(&mut w, 2, 1, Vec3::new(0.0, 5.0, 0.0), Vec3::splat(0.5));
    w.add(vase, w.table_number(Breakable::NAME).unwrap()).unwrap();
    let mut m = Mechanics::new();
    for _ in 0..200 {
        m.step(&mut w, &pool, 1.0 / 60.0);
        w.end_tick();
    }
    let Ok(Value::U32(loose)) = w.get(vase, Breakable::NAME, "loose") else { panic!() };
    assert!(loose > 4, "{loose}");
    let views = m.rubble();
    assert_eq!(views.len(), 1);
    for ((turn, shift), cell) in views[0].cells.iter().zip(&views[0].pattern.cells) {
        let at = *turn * cell.at + *shift;
        assert!(at.y > 0.0 && at.y < 1.2, "{at:?}");
    }
}

/// Its pieces must not go back to where they were in the whole thing.
#[test]
fn what_falls_out_of_the_world_is_gone() {
    let mut w = new_world();
    let pool = Pool::new(1);
    spawn_body(&mut w, 0, 1, Vec3::new(0.0, -0.5, 0.0), Vec3::new(20.0, 0.5, 20.0));
    let vase = spawn_body(&mut w, 2, 1, Vec3::new(0.0, 5.0, 0.0), Vec3::splat(0.5));
    w.add(vase, w.table_number(Breakable::NAME).unwrap()).unwrap();
    let mut m = Mechanics::new();
    while m.rubble().is_empty() && w.tick < 200 {
        m.step(&mut w, &pool, 1.0 / 60.0);
        w.end_tick();
    }
    m.fall_limit_y = 100.0;
    m.step(&mut w, &pool, 1.0 / 60.0);
    let views = m.rubble();
    assert!(!views.is_empty() && views[0].cells.iter().all(|c| c.1 == crate::GONE));
}

/// Two walls with a roof on them, and one more wall further away.
fn house() -> (World, [Entity; 4]) {
    let mut w = new_world();
    spawn_body(&mut w, 0, 1, Vec3::new(0.0, -0.5, 0.0), Vec3::new(60.0, 0.5, 60.0));
    let parts = [
        spawn_body(&mut w, 0, 1, Vec3::new(-2.0, 1.5, 0.0), Vec3::new(0.15, 1.5, 2.5)),
        spawn_body(&mut w, 0, 1, Vec3::new(2.0, 1.5, 0.0), Vec3::new(0.15, 1.5, 2.5)),
        spawn_body(&mut w, 0, 1, Vec3::new(0.0, 3.1, 0.0), Vec3::new(2.15, 0.1, 2.5)),
        spawn_body(&mut w, 0, 1, Vec3::new(30.0, 1.5, 0.0), Vec3::new(0.15, 1.5, 2.5)),
    ];
    for p in parts {
        w.add(p, w.table_number(Breakable::NAME).unwrap()).unwrap();
        w.set(p, "body", "density", &Value::F32(2000.0)).unwrap();
        w.set(p, Breakable::NAME, "strength", &Value::F32(3.0)).unwrap();
    }
    (w, parts)
}

fn blast(w: &mut World, at: Vec3, power: f32) -> Entity {
    let e = w.spawn(None);
    for t in ["place", "blast"] {
        w.add(e, w.table_number(t).unwrap()).unwrap();
    }
    w.set(e, "place", "position", &Value::Vec3(at)).unwrap();
    w.set(e, "blast", "power", &Value::F32(power)).unwrap();
    w.set(e, "blast", "go", &Value::U32(1)).unwrap();
    e
}

fn loose(w: &World, e: Entity) -> u32 {
    match w.get(e, Breakable::NAME, "loose") {
        Ok(Value::U32(n)) => n,
        _ => panic!(),
    }
}

#[test]
fn a_house_stands_until_a_blast_takes_its_walls() {
    let pool = Pool::new(4);
    let (mut w, parts) = house();
    let mut m = Mechanics::new();
    for _ in 0..120 {
        m.step(&mut w, &pool, 1.0 / 60.0);
        w.end_tick();
    }
    assert_eq!(parts.map(|p| loose(&w, p)), [0; 4]);
    for x in [-1.5, 1.5] {
        for z in [-1.5, 1.5] {
            blast(&mut w, Vec3::new(x, 0.5, z), 40.0);
        }
    }
    // The state in the middle of a collapse can be saved and goes on in the same way.
    for _ in 0..40 {
        m.step(&mut w, &pool, 1.0 / 60.0);
        w.end_tick();
    }
    let ends = |m: &Mechanics| m.rubble().iter().flat_map(|r| r.cells.clone()).collect::<Vec<_>>();
    let mut w2 = World::load(&w.save()).unwrap();
    let mut m2 = Mechanics::new();
    m2.load(&w2, &m.save()).unwrap();
    for i in 0..200 {
        m.step(&mut w, &pool, 1.0 / 60.0);
        w.end_tick();
        m2.step(&mut w2, &Pool::new(1), 1.0 / 60.0);
        assert!(ends(&m) == ends(&m2), "the loaded one goes another way after {i} ticks");
        w2.end_tick();
    }
    let now = parts.map(|p| loose(&w, p));
    println!("loose {now:?} of {:?}", m.rubble().iter().map(|r| r.cells.len()).collect::<Vec<_>>());
    assert!(now[0] > 40 && now[1] > 40 && now[2] > 60, "{now:?}");
    // Only what flies over to it may hit the one far away.
    assert!(now[3] < 10, "{now:?}");
    assert_eq!(w.hash(), w2.hash());
    let views = m.rubble();
    let roof = views.iter().find(|v| v.entity == parts[2]).unwrap();
    // Roof pieces that fall straight in onto the floor (y ≈ 0.1) are only 3.0 m below y=3.1,
    // so check height directly rather than a 3.5 m sphere around the roof's old center.
    let left = roof.cells.iter().zip(&roof.pattern.cells).filter(|((q, t), c)| (*q * c.at + *t).y > 1.5).count();
    assert!(left * 5 < roof.cells.len(), "{left} pieces of the roof are still up there");
}

#[test]
fn a_shock_wave_takes_its_time_and_can_be_saved_on_its_way() {
    let (pool, (mut w, parts)) = (Pool::new(3), house());
    let mut m = Mechanics::new();
    let tick = |m: &mut Mechanics, w: &mut World| {
        m.step(w, &pool, 1.0 / 60.0);
        w.end_tick();
    };
    tick(&mut m, &mut w);
    // The far wall is at 30 metres, which sound needs five ticks for.
    blast(&mut w, Vec3::new(0.0, 0.5, 0.0), 3000.0);
    (0..3).for_each(|_| tick(&mut m, &mut w));
    assert_eq!(loose(&w, parts[3]), 0);
    assert!(loose(&w, parts[0]) > 50);
    let (mut w2, mut m2) = (World::load(&w.save()).unwrap(), Mechanics::new());
    m2.load(&w2, &m.save()).unwrap();
    for _ in 0..12 {
        tick(&mut m, &mut w);
        tick(&mut m2, &mut w2);
    }
    assert!(loose(&w, parts[3]) > 10, "{}", loose(&w, parts[3]));
    assert_eq!(w.hash(), w2.hash());
}

#[test]
fn a_heavy_ball_goes_through_a_wall() {
    let pool = Pool::new(1);
    let (mut w, parts) = house();
    let ball = spawn_body(&mut w, 2, 2, Vec3::new(36.0, 1.5, 0.0), Vec3::splat(0.4));
    w.set(ball, "body", "density", &Value::F32(7000.0)).unwrap();
    w.set(ball, "body", "velocity", &Value::Vec3(Vec3::new(-30.0, 1.5, 0.0))).unwrap();
    let mut m = Mechanics::new();
    for _ in 0..40 {
        m.step(&mut w, &pool, 1.0 / 60.0);
        w.end_tick();
    }
    let Ok(Value::Vec3(at)) = w.get(ball, "place", "position") else { panic!() };
    println!("ball at {at:?}, loose {}", loose(&w, parts[3]));
    assert!(at.x < 29.0, "{at:?}");
    let off = loose(&w, parts[3]);
    assert!(off > 3 && off < 60, "{off}");
}

#[test]
fn save_load_500_ticks_exact_hash_and_thread_identity() {
    let build = || -> (World, Mechanics) {
        let mut w = new_world();
        let _floor = spawn_body(&mut w, 0, 1, Vec3::new(0.0, -0.5, 0.0), Vec3::new(40.0, 0.5, 40.0));
        let frame = spawn_body(&mut w, 0, 1, Vec3::new(-0.55, 1.0, 0.0), Vec3::new(0.1, 1.0, 0.1));
        let door = spawn_body(&mut w, 2, 1, Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.5, 1.0, 0.08));
        w.add(door, w.table_number(Door::NAME).unwrap()).unwrap();
        w.set(door, Door::NAME, "frame", &Value::Entity(frame)).unwrap();
        w.set(door, Door::NAME, "open", &Value::U32(1)).unwrap();
        let car = spawn_body(&mut w, 2, 1, Vec3::new(6.0, 1.0, 0.0), Vec3::new(0.9, 0.4, 2.0));
        w.add(car, w.table_number(Car::NAME).unwrap()).unwrap();
        w.set(car, Car::NAME, "throttle", &Value::F32(0.5)).unwrap();
        let cloth = w.spawn(None);
        w.add(cloth, w.table_number("place").unwrap()).unwrap();
        w.add(cloth, w.table_number(Cloth::NAME).unwrap()).unwrap();
        w.set(cloth, "place", "position", &Value::Vec3(Vec3::new(-5.0, 4.0, 0.0))).unwrap();
        (w, Mechanics::new())
    };
    let (mut w1, mut m1) = build();
    let p1 = Pool::new(1);
    for _ in 0..30 { m1.step(&mut w1, &p1, 1.0 / 60.0); w1.end_tick(); }
    let w_snap = w1.save();
    let m_snap = m1.save();
    let mut w2 = World::load(&w_snap).unwrap();
    let mut m2 = Mechanics::new();
    m2.load(&w2, &m_snap).unwrap();
    let p6 = Pool::new(6);
    for _ in 0..500 {
        m1.step(&mut w1, &p1, 1.0 / 60.0); w1.end_tick();
        m2.step(&mut w2, &p6, 1.0 / 60.0); w2.end_tick();
    }
    assert_eq!(w1.hash(), w2.hash());
}
