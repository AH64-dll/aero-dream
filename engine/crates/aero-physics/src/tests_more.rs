//! Extended 3D tests: mass ratios, restitution, conveyors, joints, churn, snapshots, and NaN safety.

use crate::*;
use aero_jobs::Pool;
use aero_math::{Aabb, Quat, Ray, Rng, Vec3};

#[test]
fn mass_ratio_1_to_100_stack_3d() {
    let pool = Pool::new(2);
    let mut w = World::new(WorldSettings::default());
    let fl = w.add_shape(Shape::cuboid(Vec3::new(15.0, 0.5, 15.0)).unwrap());
    w.add_body(BodyDesc::static_body(fl, Vec3::new(0.0, -0.5, 0.0))).unwrap();
    let bx = w.add_shape(Shape::cuboid(Vec3::splat(0.5)).unwrap());
    let mut d0 = BodyDesc::dynamic(bx, Vec3::new(0.0, 0.5, 0.0));
    d0.mass_override = 1.0;
    let light = w.add_body(d0).unwrap();
    let mut d1 = BodyDesc::dynamic(bx, Vec3::new(0.0, 1.5, 0.0));
    d1.mass_override = 100.0;
    let heavy = w.add_body(d1).unwrap();
    for _ in 0..240 { w.step(&pool, 1.0 / 60.0); }
    assert!(w.position(light).unwrap().y > 0.2, "light base crushed: {:?}", w.position(light));
    assert!(w.position(heavy).unwrap().y > 1.1, "heavy top collapsed: {:?}", w.position(heavy));
}

#[test]
fn restitution_heights_3d() {
    let pool = Pool::new(1);
    for e in [0.0f32, 0.5, 0.85] {
        let mut w = World::new(WorldSettings { enable_sleeping: false, ..WorldSettings::default() });
        let fl = w.add_shape(Shape::cuboid(Vec3::new(10.0, 0.5, 10.0)).unwrap());
        w.add_body(BodyDesc::static_body(fl, Vec3::new(0.0, -0.5, 0.0))).unwrap();
        let sp = w.add_shape(Shape::sphere(0.3).unwrap());
        let mut bd = BodyDesc::dynamic(sp, Vec3::new(0.0, 4.3, 0.0));
        bd.material.restitution = e;
        bd.linear_damping = 0.0;
        let b = w.add_body(bd).unwrap();
        let mut hit = false;
        let mut peak = 0.3f32;
        for _ in 0..180 {
            w.step(&pool, 1.0 / 60.0);
            let y = w.position(b).unwrap().y;
            if y < 0.35 { hit = true; }
            if hit && y > peak { peak = y; }
        }
        let expect = 0.3 + e * e * 4.0;
        assert!((peak - expect).abs() < 0.45, "e={e}: peak {peak} vs expect {expect}");
    }
}

#[test]
fn conveyor_belt_3d() {
    let pool = Pool::new(1);
    let mut w = World::new(WorldSettings { enable_sleeping: false, ..WorldSettings::default() });
    let belt = w.add_shape(Shape::cuboid(Vec3::new(12.0, 0.5, 4.0)).unwrap());
    let mut bd = BodyDesc::static_body(belt, Vec3::new(0.0, -0.5, 0.0));
    bd.material.surface_velocity = Vec3::new(4.0, 0.0, 0.0);
    bd.material.friction = 1.0;
    w.add_body(bd).unwrap();
    let bx = w.add_shape(Shape::cuboid(Vec3::splat(0.4)).unwrap());
    let mut box_d = BodyDesc::dynamic(bx, Vec3::new(-5.0, 0.42, 0.0));
    box_d.material.friction = 1.0;
    let b = w.add_body(box_d).unwrap();
    for _ in 0..120 { w.step(&pool, 1.0 / 60.0); }
    assert!(w.position(b).unwrap().x > -1.0, "conveyor failed: {:?}", w.position(b));
}

#[test]
fn door_hinge_motor_3d() {
    let pool = Pool::new(1);
    let mut w = World::new(WorldSettings {
        gravity: Vec3::ZERO, enable_sleeping: false, ..WorldSettings::default()
    });
    let s = w.add_shape(Shape::cuboid(Vec3::new(0.1, 0.8, 0.5)).unwrap());
    let mut pd = BodyDesc::static_body(s, Vec3::ZERO);
    pd.ignore_group = 7;
    let pin = w.add_body(pd).unwrap();
    let mut dd = BodyDesc::dynamic(s, Vec3::new(0.0, 0.8, 0.0));
    dd.ignore_group = 7;
    let door = w.add_body(dd).unwrap();
    w.add_joint(JointDesc::simple(
        pin, door, Vec3::ZERO, Vec3::new(0.0, -0.8, 0.0),
        JointKind::Hinge {
            limit_enabled: false, min_angle: -1.0, max_angle: 1.0,
            motor_enabled: true, motor_speed: 3.0, max_motor_torque: 5000.0,
            spring_hertz: 0.0, spring_damping: 0.0, spring_target: 0.0,
        },
    )).unwrap();
    for _ in 0..60 { w.step(&pool, 1.0 / 60.0); }
    assert!(w.angular_velocity(door).unwrap().x > 1.5, "door motor failed");
}

#[test]
fn hinge_limits_and_spring_3d() {
    let pool = Pool::new(1);
    let mut w = World::new(WorldSettings {
        gravity: Vec3::ZERO, enable_sleeping: false, ..WorldSettings::default()
    });
    let s = w.add_shape(Shape::cuboid(Vec3::splat(0.3)).unwrap());
    let a = w.add_body(BodyDesc::static_body(s, Vec3::ZERO)).unwrap();
    let b = w.add_body(BodyDesc::dynamic(s, Vec3::ZERO)).unwrap();
    w.add_joint(JointDesc::simple(
        a, b, Vec3::ZERO, Vec3::ZERO,
        JointKind::Hinge {
            limit_enabled: true, min_angle: -0.5, max_angle: 0.5,
            motor_enabled: true, motor_speed: 10.0, max_motor_torque: 5000.0,
            spring_hertz: 0.0, spring_damping: 0.0, spring_target: 0.0,
        },
    )).unwrap();
    for _ in 0..90 { w.step(&pool, 1.0 / 60.0); }
    let q = w.rotation(b).unwrap();
    let ang = 2.0 * aero_math::atan2(q.x, q.w).abs();
    assert!(ang < 0.75, "hinge escaped upper limit: ang={ang}");

    let c = w.add_body(BodyDesc::dynamic(s, Vec3::new(0.0, 3.0, 0.0))).unwrap();
    w.add_joint(JointDesc::simple(
        a, c, Vec3::new(0.0, 3.0, 0.0), Vec3::ZERO,
        JointKind::Hinge {
            limit_enabled: false, min_angle: 0.0, max_angle: 0.0,
            motor_enabled: false, motor_speed: 0.0, max_motor_torque: 0.0,
            spring_hertz: 3.0, spring_damping: 0.8, spring_target: 0.8,
        },
    )).unwrap();
    for _ in 0..90 { w.step(&pool, 1.0 / 60.0); }
    let qc = w.rotation(c).unwrap();
    let ang_c = 2.0 * aero_math::atan2(qc.x, qc.w);
    assert!((ang_c - 0.8).abs() < 0.35, "hinge spring missed target: {ang_c}");
}

#[test]
fn slider_motor_limits_and_spring_3d() {
    let pool = Pool::new(1);
    let mut w = World::new(WorldSettings {
        gravity: Vec3::ZERO, enable_sleeping: false, ..WorldSettings::default()
    });
    let s = w.add_shape(Shape::cuboid(Vec3::splat(0.3)).unwrap());
    let a = w.add_body(BodyDesc::static_body(s, Vec3::ZERO)).unwrap();
    let b = w.add_body(BodyDesc::dynamic(s, Vec3::ZERO)).unwrap();
    w.add_joint(JointDesc::simple(
        a, b, Vec3::ZERO, Vec3::ZERO,
        JointKind::Slider {
            limit_enabled: true, min_pos: -1.0, max_pos: 1.5,
            motor_enabled: true, motor_speed: 5.0, max_motor_force: 5000.0,
            spring_hertz: 0.0, spring_damping: 0.0, spring_target: 0.0,
        },
    )).unwrap();
    for _ in 0..90 { w.step(&pool, 1.0 / 60.0); }
    let x = w.position(b).unwrap().x;
    assert!(x > 1.2 && x < 1.8, "slider limit failed: x={x}");

    let c = w.add_body(BodyDesc::dynamic(s, Vec3::new(0.0, 3.0, 0.0))).unwrap();
    w.add_joint(JointDesc::simple(
        a, c, Vec3::new(0.0, 3.0, 0.0), Vec3::ZERO,
        JointKind::Slider {
            limit_enabled: false, min_pos: 0.0, max_pos: 0.0,
            motor_enabled: false, motor_speed: 0.0, max_motor_force: 0.0,
            spring_hertz: 3.0, spring_damping: 0.9, spring_target: 1.0,
        },
    )).unwrap();
    for _ in 0..120 { w.step(&pool, 1.0 / 60.0); }
    let xc = w.position(c).unwrap().x;
    assert!((xc - 1.0).abs() < 0.3, "slider spring missed target: {xc}");
}

#[test]
fn ball_cone_and_twist_limits_3d() {
    let pool = Pool::new(1);
    let mut w = World::new(WorldSettings {
        gravity: Vec3::ZERO, enable_sleeping: false, ..WorldSettings::default()
    });
    let s = w.add_shape(Shape::cuboid(Vec3::splat(0.3)).unwrap());
    let a = w.add_body(BodyDesc::static_body(s, Vec3::ZERO)).unwrap();
    let b = w.add_body(BodyDesc::dynamic(s, Vec3::new(1.0, 0.0, 0.0))).unwrap();
    w.add_joint(JointDesc::simple(
        a, b, Vec3::new(0.5, 0.0, 0.0), Vec3::new(-0.5, 0.0, 0.0),
        JointKind::Ball { cone_limit: 0.4, twist_limit: 0.3, side_limit: 4.0 },
    )).unwrap();
    w.apply_torque(b, Vec3::new(0.0, 0.0, 5000.0));
    for _ in 0..60 { w.step(&pool, 1.0 / 60.0); }
    let axis_b = w.rotation(b).unwrap() * Vec3::X;
    let angle = aero_math::acos(axis_b.dot(Vec3::X).clamp(-1.0, 1.0));
    assert!(angle < 0.75, "ball cone escaped: {angle}");

    let c = w.add_body(BodyDesc::dynamic(s, Vec3::new(1.0, 3.0, 0.0))).unwrap();
    w.add_joint(JointDesc::simple(
        a, c, Vec3::new(0.5, 3.0, 0.0), Vec3::new(-0.5, 0.0, 0.0),
        JointKind::Ball { cone_limit: 0.4, twist_limit: 0.3, side_limit: 4.0 },
    )).unwrap();
    w.set_velocity(c, Vec3::ZERO, Vec3::new(8.0, 0.0, 0.0));
    for _ in 0..60 { w.step(&pool, 1.0 / 60.0); }
    let qc = w.rotation(c).unwrap();
    let twist = 2.0 * aero_math::atan2(qc.x, qc.w).abs();
    assert!(twist < 0.75, "ball twist escaped: {twist}");
}

#[test]
fn fixed_joint_holds_rigid_3d() {
    let pool = Pool::new(1);
    let mut w = World::new(WorldSettings { enable_sleeping: false, ..WorldSettings::default() });
    let s = w.add_shape(Shape::cuboid(Vec3::splat(0.3)).unwrap());
    let a = w.add_body(BodyDesc::static_body(s, Vec3::new(0.0, 4.0, 0.0))).unwrap();
    let b = w.add_body(BodyDesc::dynamic(s, Vec3::new(1.5, 4.0, 0.0))).unwrap();
    w.add_joint(JointDesc::simple(
        a, b, Vec3::new(1.5, 0.0, 0.0), Vec3::ZERO, JointKind::Fixed,
    )).unwrap();
    for _ in 0..90 { w.step(&pool, 1.0 / 60.0); }
    assert!((w.position(b).unwrap() - Vec3::new(1.5, 4.0, 0.0)).length() < 0.1);
}

#[test]
fn distance_rigid_and_spring_3d() {
    let pool = Pool::new(1);
    let mut w = World::new(WorldSettings { enable_sleeping: false, ..WorldSettings::default() });
    let s = w.add_shape(Shape::sphere(0.25).unwrap());
    let a = w.add_body(BodyDesc::static_body(s, Vec3::new(0.0, 5.0, 0.0))).unwrap();
    let b = w.add_body(BodyDesc::dynamic(s, Vec3::new(0.0, 3.0, 0.0))).unwrap();
    let c = w.add_body(BodyDesc::dynamic(s, Vec3::new(3.0, 3.0, 0.0))).unwrap();
    w.add_joint(JointDesc::simple(
        a, b, Vec3::ZERO, Vec3::ZERO, JointKind::Distance { length: 2.0, hertz: 0.0, damping: 0.0 },
    )).unwrap();
    w.add_joint(JointDesc::simple(
        a, c, Vec3::new(3.0, 0.0, 0.0), Vec3::ZERO,
        JointKind::Distance { length: 2.0, hertz: 4.0, damping: 0.8 },
    )).unwrap();
    for _ in 0..120 { w.step(&pool, 1.0 / 60.0); }
    assert!((w.position(b).unwrap().y - 3.0).abs() < 0.15);
    assert!((w.position(c).unwrap().y - 2.9).abs() < 0.6);
}

#[test]
fn wheel_gear_and_mouse_joints_3d() {
    let pool = Pool::new(1);
    let mut w = World::new(WorldSettings {
        gravity: Vec3::ZERO, enable_sleeping: false, ..WorldSettings::default()
    });
    let s = w.add_shape(Shape::sphere(0.3).unwrap());
    let a = w.add_body(BodyDesc::static_body(s, Vec3::ZERO)).unwrap();
    let wh = w.add_body(BodyDesc::dynamic(s, Vec3::new(0.0, -2.0, 0.0))).unwrap();
    w.add_joint(JointDesc::simple(
        a, wh, Vec3::new(0.0, -2.0, 0.0), Vec3::ZERO,
        JointKind::Wheel {
            suspension_min: -0.5, suspension_max: 0.5,
            spring_hertz: 4.0, spring_damping: 0.8,
            motor_enabled: true, motor_speed: 4.0, max_motor_torque: 5000.0,
        },
    )).unwrap();
    let g1 = w.add_body(BodyDesc::dynamic(s, Vec3::new(2.0, 0.0, 0.0))).unwrap();
    let g2 = w.add_body(BodyDesc::dynamic(s, Vec3::new(4.0, 0.0, 0.0))).unwrap();
    w.add_joint(JointDesc::simple(a, g1, Vec3::new(2.0, 0.0, 0.0), Vec3::ZERO, JointKind::Fixed)).unwrap();
    w.add_joint(JointDesc::simple(g1, g2, Vec3::ZERO, Vec3::ZERO, JointKind::Gear { ratio: 2.0 })).unwrap();
    let m = w.add_body(BodyDesc::dynamic(s, Vec3::new(6.0, 0.0, 0.0))).unwrap();
    w.add_joint(JointDesc::simple(
        m, BodyId::INVALID, Vec3::ZERO, Vec3::ZERO,
        JointKind::Mouse {
            target: Vec3::new(8.0, 1.0, 0.0), hertz: 5.0, damping: 0.9, max_force: 5000.0,
        },
    )).unwrap();
    for _ in 0..90 { w.step(&pool, 1.0 / 60.0); }
    assert!(w.angular_velocity(wh).unwrap().x.abs() > 1.5, "wheel motor failed");
    assert!((w.position(m).unwrap() - Vec3::new(8.0, 1.0, 0.0)).length() < 0.5, "mouse failed");
}

#[test]
fn breaking_torque_3d() {
    let pool = Pool::new(1);
    let mut w = World::new(WorldSettings { enable_sleeping: false, ..WorldSettings::default() });
    let s = w.add_shape(Shape::cuboid(Vec3::splat(0.3)).unwrap());
    let a = w.add_body(BodyDesc::static_body(s, Vec3::ZERO)).unwrap();
    let b = w.add_body(BodyDesc::dynamic(s, Vec3::new(1.0, 0.0, 0.0))).unwrap();
    let mut jd = JointDesc::simple(a, b, Vec3::new(1.0, 0.0, 0.0), Vec3::ZERO, JointKind::Fixed);
    jd.break_torque = 15.0;
    let j = w.add_joint(jd).unwrap();
    w.set_velocity(b, Vec3::ZERO, Vec3::new(20.0, 0.0, 0.0));
    w.step(&pool, 1.0 / 60.0);
    assert_eq!(w.is_joint_broken(j), Some(true));
}

#[test]
fn gear_couples_dynamic_bodies_3d() {
    let pool = Pool::new(1);
    let mut w = World::new(WorldSettings {
        gravity: Vec3::ZERO, enable_sleeping: false, ..WorldSettings::default()
    });
    let s = w.add_shape(Shape::sphere(0.4).unwrap());
    let mut d1 = BodyDesc::dynamic(s, Vec3::new(-1.0, 0.0, 0.0));
    d1.angular_damping = 0.0; d1.angular_velocity = Vec3::new(3.0, 0.0, 0.0);
    let mut d2 = BodyDesc::dynamic(s, Vec3::new(1.0, 0.0, 0.0));
    d2.angular_damping = 0.0;
    let a = w.add_body(d1).unwrap();
    let b = w.add_body(d2).unwrap();
    w.add_joint(JointDesc::simple(a, b, Vec3::ZERO, Vec3::ZERO, JointKind::Gear { ratio: 2.0 })).unwrap();
    for _ in 0..30 { w.step(&pool, 1.0 / 60.0); }
    let wa = w.angular_velocity(a).unwrap().x;
    let wb = w.angular_velocity(b).unwrap().x;
    assert!((wb - 2.0 * wa).abs() < 0.05, "gear ratio mismatch: wa={wa} wb={wb}");
}

#[test]
fn layers_and_ignore_groups_3d() {
    let pool = Pool::new(1);
    let mut w = World::new(WorldSettings {
        gravity: Vec3::ZERO, enable_sleeping: false, ..WorldSettings::default()
    });
    let s = w.add_shape(Shape::sphere(0.5).unwrap());
    let mut d1 = BodyDesc::dynamic(s, Vec3::ZERO);
    d1.layer = 1; d1.mask = 1;
    let mut d2 = BodyDesc::dynamic(s, Vec3::new(0.4, 0.0, 0.0));
    d2.layer = 2; d2.mask = 2;
    w.add_body(d1).unwrap();
    w.add_body(d2).unwrap();
    w.step(&pool, 1.0 / 60.0);
    assert!(w.events.is_empty(), "disjoint layers collided");

    let mut d3 = BodyDesc::dynamic(s, Vec3::new(3.0, 0.0, 0.0));
    d3.ignore_group = 42;
    let mut d4 = BodyDesc::dynamic(s, Vec3::new(3.4, 0.0, 0.0));
    d4.ignore_group = 42;
    w.add_body(d3).unwrap();
    w.add_body(d4).unwrap();
    w.step(&pool, 1.0 / 60.0);
    assert!(w.events.is_empty(), "same ignore_group collided");
}

#[test]
fn random_add_remove_10000_ticks_3d() {
    let pool = Pool::new(2);
    let mut w = World::new(WorldSettings::default());
    let fl = w.add_shape(Shape::cuboid(Vec3::new(20.0, 0.5, 20.0)).unwrap());
    w.add_body(BodyDesc::static_body(fl, Vec3::new(0.0, -0.5, 0.0))).unwrap();
    let bx = w.add_shape(Shape::cuboid(Vec3::splat(0.3)).unwrap());
    let sp = w.add_shape(Shape::sphere(0.28).unwrap());
    let mut live: Vec<BodyId> = Vec::new();
    let mut rng = Rng::new(2026_0003);
    for t in 0..10_000 {
        if live.len() < 12 && (live.is_empty() || rng.below(3) == 0) {
            let sid = if rng.below(2) == 0 { bx } else { sp };
            let p = Vec3::new(rng.range(-4.0, 4.0), rng.range(1.0, 4.0), rng.range(-4.0, 4.0));
            live.push(w.add_body(BodyDesc::dynamic(sid, p)).unwrap());
        } else if !live.is_empty() && rng.below(4) == 0 {
            let idx = rng.below(live.len() as u32) as usize;
            let id = live.swap_remove(idx);
            assert!(w.remove_body(id));
        }
        w.step(&pool, 1.0 / 60.0);
        if t % 500 == 0 {
            for &id in &live {
                assert!(w.position(id).unwrap().is_finite());
            }
        }
    }
}

#[test]
fn snapshot_mid_run_restore_1000_ticks_exact_3d() {
    let pool = Pool::new(2);
    let mut w = World::new(WorldSettings::default());
    let fl = w.add_shape(Shape::cuboid(Vec3::new(15.0, 0.5, 15.0)).unwrap());
    w.add_body(BodyDesc::static_body(fl, Vec3::new(0.0, -0.5, 0.0))).unwrap();
    let bx = w.add_shape(Shape::cuboid(Vec3::splat(0.35)).unwrap());
    for i in 0..10 {
        let p = Vec3::new((i % 5) as f32 * 0.8 - 1.6, 1.0 + (i / 5) as f32 * 0.9, 0.0);
        w.add_body(BodyDesc::dynamic(bx, p)).unwrap();
    }
    for _ in 0..100 { w.step(&pool, 1.0 / 60.0); }
    let snap = w.snapshot();
    let mut w2 = World::new(WorldSettings::default());
    w2.restore(&snap).unwrap();
    assert_eq!(w.hash(), w2.hash());
    for _ in 0..1000 {
        w.step(&pool, 1.0 / 60.0);
        w2.step(&pool, 1.0 / 60.0);
    }
    assert_eq!(w.hash(), w2.hash());
}

#[test]
fn nan_inf_inputs_refused_3d() {
    let pool = Pool::new(1);
    let mut w = World::new(WorldSettings::default());
    let fl = w.add_shape(Shape::cuboid(Vec3::new(10.0, 0.5, 10.0)).unwrap());
    w.add_body(BodyDesc::static_body(fl, Vec3::new(0.0, -0.5, 0.0))).unwrap();
    let sp = w.add_shape(Shape::sphere(0.4).unwrap());
    assert!(w.add_body(BodyDesc::dynamic(sp, Vec3::new(f32::NAN, 1.0, 0.0))).is_err());
    let mut bad_q = BodyDesc::dynamic(sp, Vec3::ZERO);
    bad_q.rotation = Quat::new(0.0, 0.0, 0.0, 0.0);
    assert!(w.add_body(bad_q).is_err());
    let id = w.add_body(BodyDesc::dynamic(sp, Vec3::new(0.0, 2.0, 0.0))).unwrap();
    w.set_transform(id, Vec3::new(f32::INFINITY, 1.0, 0.0), Quat::IDENTITY);
    w.set_velocity(id, Vec3::new(f32::NAN, 0.0, 0.0), Vec3::new(0.0, f32::INFINITY, 0.0));
    w.set_gravity_scale(id, f32::NAN);
    w.apply_force(id, Vec3::new(f32::INFINITY, f32::NAN, 0.0));
    w.apply_torque(id, Vec3::new(0.0, f32::NAN, 0.0));
    w.apply_impulse(id, Vec3::new(f32::NAN, f32::NEG_INFINITY, 0.0));
    w.apply_impulse_at(id, Vec3::Y, Vec3::new(f32::NAN, 0.0, 0.0));
    w.step(&pool, f32::NAN);
    w.step(&pool, -1.0);
    w.step(&pool, 1.0 / 60.0);
    assert!(w.position(id).unwrap().is_finite());
    assert!(w.linear_velocity(id).unwrap().is_finite());
    assert!(w.angular_velocity(id).unwrap().is_finite());
}

#[test]
fn raycast_all_and_batch_queries_3d() {
    let pool = Pool::new(4);
    let mut w = World::new(WorldSettings::default());
    let sp = w.add_shape(Shape::sphere(0.5).unwrap());
    let b1 = w.add_body(BodyDesc::static_body(sp, Vec3::new(0.0, 0.0, 0.0))).unwrap();
    let b2 = w.add_body(BodyDesc::static_body(sp, Vec3::new(3.0, 0.0, 0.0))).unwrap();
    let f = QueryFilter::default();
    let mut all = Vec::new();
    w.raycast_all(&Ray { origin: Vec3::new(-2.0, 0.0, 0.0), direction: Vec3::X }, 10.0, &f, &mut all);
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].body, b1);
    assert_eq!(all[1].body, b2);

    let casts = [(Shape::Sphere { radius: 0.3 }, Vec3::new(-2.0, 0.0, 0.0), Quat::IDENTITY, Vec3::X * 5.0)];
    let mut cout = Vec::new();
    w.shape_cast_batch(&pool, &[(&casts[0].0, casts[0].1, casts[0].2, casts[0].3)], &f, &mut cout);
    assert_eq!(cout[0].unwrap().body, b1);

    let mut ov = Vec::new();
    w.overlap_batch(&pool, &[Aabb::around(Vec3::ZERO, Vec3::splat(1.0))], &f, &mut ov);
    assert_eq!(ov[0], vec![b1]);

    let mut cp = Vec::new();
    w.closest_point_batch(&pool, &[(Vec3::new(0.0, 2.0, 0.0), 5.0)], &f, &mut cp);
    assert_eq!(cp[0].unwrap().body, b1);
}

#[test]
fn compound_mass_and_dynamic_collision_3d() {
    let pool = Pool::new(1);
    let mut w = World::new(WorldSettings::default());
    let fl = w.add_shape(Shape::cuboid(Vec3::new(10.0, 0.5, 10.0)).unwrap());
    w.add_body(BodyDesc::static_body(fl, Vec3::new(0.0, -0.5, 0.0))).unwrap();
    let comp = w.add_shape(Shape::Compound(vec![
        CompoundChild {
            shape: Shape::Box { half: Vec3::splat(0.5) },
            offset: Vec3::ZERO,
            rotation: Quat::IDENTITY,
        },
        CompoundChild {
            shape: Shape::Box { half: Vec3::splat(0.5) },
            offset: Vec3::new(1.0, 0.0, 0.0),
            rotation: Quat::IDENTITY,
        },
    ]));
    let b = w.add_body(BodyDesc::dynamic(comp, Vec3::new(0.0, 2.0, 0.0))).unwrap();
    assert!((w.mass(b).unwrap() - 2000.0).abs() < 1.0);
    for _ in 0..120 { w.step(&pool, 1.0 / 60.0); }
    assert!(w.position(b).unwrap().y > 0.3 && w.position(b).unwrap().y < 0.7);
}

#[test]
fn partial_island_sleep_allows_quiet_bodies_3d() {
    let pool = Pool::new(2);
    let mut w = World::new(WorldSettings::default());
    let fl = w.add_shape(Shape::cuboid(Vec3::new(30.0, 0.5, 30.0)).unwrap());
    w.add_body(BodyDesc::static_body(fl, Vec3::new(0.0, -0.5, 0.0))).unwrap();
    let bx = w.add_shape(Shape::cuboid(Vec3::splat(0.5)).unwrap());
    let mut quiet = Vec::new();
    for i in 0..12 {
        quiet.push(w.add_body(BodyDesc::dynamic(bx, Vec3::new(i as f32 * 1.01 - 6.0, 0.5, 0.0))).unwrap());
    }
    let mut moving = BodyDesc::dynamic(bx, Vec3::new(6.0, 0.5, 0.0));
    moving.allow_sleep = false;
    moving.linear_velocity = Vec3::new(0.5, 0.0, 0.0);
    w.add_body(moving).unwrap();
    for _ in 0..90 { w.step(&pool, 1.0 / 60.0); }
    let asleep = quiet.iter().filter(|&&b| w.is_asleep(b) == Some(true)).count();
    assert!(asleep >= 6, "quiet bodies failed to sleep alongside moving body: {asleep}/12");
}

/// Whoever sleeps can't be moved by its contacts. When it wakes, the contacts have to know.
#[test]
fn contacts_know_who_woke_up() {
    let pool = Pool::new(1);
    let mut w = World::new(WorldSettings::default());
    let floor = w.add_shape(Shape::cuboid(Vec3::new(10.0, 0.5, 10.0)).unwrap());
    w.add_body(BodyDesc::static_body(floor, Vec3::new(0.0, -0.5, 0.0))).unwrap();
    let mut add = |half: Vec3, y: f32, mass: f32| {
        let s = w.add_shape(Shape::cuboid(half).unwrap());
        w.add_body(BodyDesc { mass_override: mass, ..BodyDesc::dynamic(s, Vec3::new(0.0, y, 0.0)) }).unwrap()
    };
    let heavy = add(Vec3::new(1.0, 0.5, 2.0), 0.5, 1300.0);
    let plank = add(Vec3::new(0.9, 0.08, 0.12), 1.08, 30.0);
    for _ in 0..240 { w.step(&pool, 1.0 / 60.0); }
    assert_eq!((w.is_asleep(plank), w.is_asleep(heavy)), (Some(true), Some(true)));
    // What rests becomes one piece, and that isn't meant here.
    w.break_weld_of(heavy.index as usize);
    for _ in 0..2 {
        w.bodies.wake(heavy.index as usize);
        w.bodies.sleep(plank.index as usize);
        w.step(&pool, 1.0 / 60.0);
        assert_eq!(w.is_asleep(plank), Some(true));
    }
    w.bodies.wake(plank.index as usize);
    w.step(&pool, 1.0 / 60.0);
    let mut seen = 0;
    for g in w.manifold_groups.iter().filter(|g| g.cand != u32::MAX) {
        let touching = w.bodies.inv_mass[g.a as usize] + w.bodies.inv_mass[g.b as usize];
        assert_eq!(w.narrow_cons[g.cand as usize][0].inv_masses, touching);
        seen += 1;
    }
    assert!(seen > 0);
}
