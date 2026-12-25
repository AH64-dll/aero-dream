//! Extended 2D tests: mass ratios, restitution, conveyors, joints, churn, snapshots, and NaN safety.

use crate::*;
use aero_jobs::Pool;
use aero_math::{Rng, Vec2};

#[test]
fn mass_ratio_1_to_100_stack_2d() {
    let pool = Pool::new(2);
    let mut w = World2D::new(WorldSettings2D::default());
    let fl = w.add_shape(Shape2D::box_shape(Vec2::new(15.0, 0.5)).unwrap());
    w.add_body(BodyDesc2D::static_body(fl, Vec2::new(0.0, -0.5))).unwrap();
    let bx = w.add_shape(Shape2D::box_shape(Vec2::splat(0.5)).unwrap());
    let mut d0 = BodyDesc2D::dynamic(bx, Vec2::new(0.0, 0.5));
    d0.mass_override = 1.0;
    let light = w.add_body(d0).unwrap();
    let mut d1 = BodyDesc2D::dynamic(bx, Vec2::new(0.0, 1.5));
    d1.mass_override = 100.0;
    let heavy = w.add_body(d1).unwrap();
    for _ in 0..240 { w.step(&pool, 1.0 / 60.0); }
    assert!(w.position(light).unwrap().y > 0.25, "light base crushed");
    assert!(w.position(heavy).unwrap().y > 1.15, "heavy top collapsed");
}

#[test]
fn restitution_heights_2d() {
    let pool = Pool::new(1);
    for e in [0.0f32, 0.5, 0.85] {
        let mut w = World2D::new(WorldSettings2D { enable_sleeping: false, ..WorldSettings2D::default() });
        let fl = w.add_shape(Shape2D::box_shape(Vec2::new(10.0, 0.5)).unwrap());
        w.add_body(BodyDesc2D::static_body(fl, Vec2::new(0.0, -0.5))).unwrap();
        let sp = w.add_shape(Shape2D::circle(0.3).unwrap());
        let mut bd = BodyDesc2D::dynamic(sp, Vec2::new(0.0, 4.3));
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
fn conveyor_belt_2d() {
    let pool = Pool::new(1);
    let mut w = World2D::new(WorldSettings2D { enable_sleeping: false, ..WorldSettings2D::default() });
    let belt = w.add_shape(Shape2D::box_shape(Vec2::new(12.0, 0.5)).unwrap());
    let mut bd = BodyDesc2D::static_body(belt, Vec2::new(0.0, -0.5));
    bd.material.surface_speed = 4.0;
    bd.material.friction = 1.0;
    w.add_body(bd).unwrap();
    let bx = w.add_shape(Shape2D::box_shape(Vec2::splat(0.4)).unwrap());
    let mut box_d = BodyDesc2D::dynamic(bx, Vec2::new(-5.0, 0.42));
    box_d.material.friction = 1.0;
    let b = w.add_body(box_d).unwrap();
    for _ in 0..120 { w.step(&pool, 1.0 / 60.0); }
    assert!(w.position(b).unwrap().x > -1.0, "conveyor did not carry 2D box");
}

#[test]
fn door_hinge_motor_2d() {
    let pool = Pool::new(1);
    let mut w = World2D::new(WorldSettings2D {
        gravity: Vec2::ZERO, enable_sleeping: false, ..WorldSettings2D::default()
    });
    let s = w.add_shape(Shape2D::box_shape(Vec2::new(0.8, 0.1)).unwrap());
    let pin = w.add_body(BodyDesc2D::static_body(s, Vec2::ZERO)).unwrap();
    let door = w.add_body(BodyDesc2D::dynamic(s, Vec2::new(0.8, 0.0))).unwrap();
    w.add_joint(JointDesc2D {
        a: pin, b: door, anchor_a: Vec2::ZERO, anchor_b: Vec2::new(-0.8, 0.0),
        kind: JointKind2D::Hinge {
            limit_enabled: false, min_angle: -1.0, max_angle: 1.0,
            motor_enabled: true, motor_speed: 3.0, max_motor_torque: 5000.0,
        },
        break_force: 0.0, break_torque: 0.0,
    }).unwrap();
    for _ in 0..60 { w.step(&pool, 1.0 / 60.0); }
    assert!(w.angular_velocity(door).unwrap() > 1.5, "door motor did not spin");
}

#[test]
fn hinge_limits_2d() {
    let pool = Pool::new(1);
    let mut w = World2D::new(WorldSettings2D {
        gravity: Vec2::ZERO, enable_sleeping: false, ..WorldSettings2D::default()
    });
    let s = w.add_shape(Shape2D::box_shape(Vec2::splat(0.3)).unwrap());
    let a = w.add_body(BodyDesc2D::static_body(s, Vec2::ZERO)).unwrap();
    let b = w.add_body(BodyDesc2D::dynamic(s, Vec2::ZERO)).unwrap();
    w.add_joint(JointDesc2D {
        a, b, anchor_a: Vec2::ZERO, anchor_b: Vec2::ZERO,
        kind: JointKind2D::Hinge {
            limit_enabled: true, min_angle: -0.5, max_angle: 0.5,
            motor_enabled: true, motor_speed: 10.0, max_motor_torque: 5000.0,
        },
        break_force: 0.0, break_torque: 0.0,
    }).unwrap();
    for _ in 0..90 { w.step(&pool, 1.0 / 60.0); }
    assert!(w.angle(b).unwrap() < 0.7, "hinge escaped upper limit: {}", w.angle(b).unwrap());
}

#[test]
fn slider_motor_and_limits_2d() {
    let pool = Pool::new(1);
    let mut w = World2D::new(WorldSettings2D {
        gravity: Vec2::ZERO, enable_sleeping: false, ..WorldSettings2D::default()
    });
    let s = w.add_shape(Shape2D::box_shape(Vec2::splat(0.3)).unwrap());
    let a = w.add_body(BodyDesc2D::static_body(s, Vec2::ZERO)).unwrap();
    let b = w.add_body(BodyDesc2D::dynamic(s, Vec2::ZERO)).unwrap();
    w.add_joint(JointDesc2D {
        a, b, anchor_a: Vec2::ZERO, anchor_b: Vec2::ZERO,
        kind: JointKind2D::Slider {
            axis_a: Vec2::X, limit_enabled: true, min_pos: -1.0, max_pos: 1.5,
            motor_enabled: true, motor_speed: 5.0, max_motor_force: 5000.0,
        },
        break_force: 0.0, break_torque: 0.0,
    }).unwrap();
    for _ in 0..90 { w.step(&pool, 1.0 / 60.0); }
    let x = w.position(b).unwrap().x;
    assert!(x > 1.2 && x < 1.7, "slider limit failed: x={x}");
}

#[test]
fn distance_spring_and_rope_2d() {
    let pool = Pool::new(1);
    let mut w = World2D::new(WorldSettings2D { enable_sleeping: false, ..WorldSettings2D::default() });
    let s = w.add_shape(Shape2D::circle(0.25).unwrap());
    let a = w.add_body(BodyDesc2D::static_body(s, Vec2::new(0.0, 5.0))).unwrap();
    let b = w.add_body(BodyDesc2D::dynamic(s, Vec2::new(0.0, 3.0))).unwrap();
    let c = w.add_body(BodyDesc2D::dynamic(s, Vec2::new(4.0, 3.0))).unwrap();
    w.add_joint(JointDesc2D {
        a, b, anchor_a: Vec2::ZERO, anchor_b: Vec2::ZERO,
        kind: JointKind2D::Distance { length: 2.0, hertz: 4.0, damping: 0.5 },
        break_force: 0.0, break_torque: 0.0,
    }).unwrap();
    w.add_joint(JointDesc2D {
        a, b: c, anchor_a: Vec2::new(4.0, 0.0), anchor_b: Vec2::ZERO,
        kind: JointKind2D::Rope { max_length: 2.0 },
        break_force: 0.0, break_torque: 0.0,
    }).unwrap();
    for _ in 0..120 { w.step(&pool, 1.0 / 60.0); }
    assert!((w.position(b).unwrap().y - 2.9).abs() < 0.8);
    let dist_rope = (w.position(c).unwrap() - Vec2::new(4.0, 5.0)).length();
    assert!(dist_rope < 2.25, "rope stretched: {dist_rope}");
}

#[test]
fn wheel_gear_mouse_and_fixed_joints_2d() {
    let pool = Pool::new(1);
    let mut w = World2D::new(WorldSettings2D {
        gravity: Vec2::ZERO, enable_sleeping: false, ..WorldSettings2D::default()
    });
    let s = w.add_shape(Shape2D::circle(0.3).unwrap());
    let a = w.add_body(BodyDesc2D::static_body(s, Vec2::ZERO)).unwrap();
    let b = w.add_body(BodyDesc2D::dynamic(s, Vec2::new(1.0, 0.0))).unwrap();
    let c = w.add_body(BodyDesc2D::dynamic(s, Vec2::new(3.0, 0.0))).unwrap();
    let d = w.add_body(BodyDesc2D::dynamic(s, Vec2::new(6.0, 0.0))).unwrap();
    w.add_joint(JointDesc2D {
        a, b, anchor_a: Vec2::new(1.0, 0.0), anchor_b: Vec2::ZERO,
        kind: JointKind2D::Fixed { ref_angle: 0.0 }, break_force: 0.0, break_torque: 0.0,
    }).unwrap();
    w.add_joint(JointDesc2D {
        a: b, b: c, anchor_a: Vec2::ZERO, anchor_b: Vec2::ZERO,
        kind: JointKind2D::Gear { ratio: 2.0 }, break_force: 0.0, break_torque: 0.0,
    }).unwrap();
    w.add_joint(JointDesc2D {
        a: d, b: BodyId2D::INVALID, anchor_a: Vec2::ZERO, anchor_b: Vec2::ZERO,
        kind: JointKind2D::Mouse {
            target: Vec2::new(8.0, 0.0), hertz: 5.0, damping: 0.8, max_force: 5000.0,
        },
        break_force: 0.0, break_torque: 0.0,
    }).unwrap();
    let e = w.add_body(BodyDesc2D::dynamic(s, Vec2::new(0.0, -3.0))).unwrap();
    w.add_joint(JointDesc2D {
        a, b: e, anchor_a: Vec2::new(0.0, -3.0), anchor_b: Vec2::ZERO,
        kind: JointKind2D::Wheel {
            axis_a: Vec2::Y, spring_hertz: 4.0, spring_damping: 0.7,
            motor_enabled: true, motor_speed: 3.0, max_motor_torque: 5000.0,
        },
        break_force: 0.0, break_torque: 0.0,
    }).unwrap();
    for _ in 0..60 { w.step(&pool, 1.0 / 60.0); }
    assert!((w.position(d).unwrap().x - 8.0).abs() < 0.5, "mouse joint failed");
    assert!(w.angular_velocity(e).unwrap().abs() > 1.0, "wheel motor failed");
}

#[test]
fn breaking_force_and_torque_2d() {
    let pool = Pool::new(1);
    let mut w = World2D::new(WorldSettings2D { enable_sleeping: false, ..WorldSettings2D::default() });
    let s = w.add_shape(Shape2D::box_shape(Vec2::splat(0.3)).unwrap());
    let a = w.add_body(BodyDesc2D::static_body(s, Vec2::ZERO)).unwrap();
    let b = w.add_body(BodyDesc2D::dynamic(s, Vec2::new(1.0, 0.0))).unwrap();
    let j = w.add_joint(JointDesc2D {
        a, b, anchor_a: Vec2::new(1.0, 0.0), anchor_b: Vec2::ZERO,
        kind: JointKind2D::Fixed { ref_angle: 0.0 }, break_force: 20.0, break_torque: 0.0,
    }).unwrap();
    w.apply_impulse(b, Vec2::new(0.0, -5000.0));
    w.step(&pool, 1.0 / 60.0);
    assert_eq!(w.is_joint_broken(j), Some(true));
}

#[test]
fn sensors_events_layers_and_ignore_groups_2d() {
    let pool = Pool::new(1);
    let mut w = World2D::new(WorldSettings2D { enable_sleeping: false, ..WorldSettings2D::default() });
    let s = w.add_shape(Shape2D::box_shape(Vec2::splat(0.4)).unwrap());
    let mut sd = BodyDesc2D::static_body(s, Vec2::ZERO);
    sd.is_sensor = true;
    let sens = w.add_body(sd).unwrap();
    let mut bd = BodyDesc2D::dynamic(s, Vec2::new(0.0, 1.5));
    bd.layer = 1;
    let ball = w.add_body(bd).unwrap();
    let mut ghost = BodyDesc2D::dynamic(s, Vec2::new(0.0, 1.5));
    ghost.layer = 2; ghost.mask = 2;
    let _g = w.add_body(ghost).unwrap();
    let (mut enter, mut leave) = (false, false);
    for _ in 0..90 {
        w.step(&pool, 1.0 / 60.0);
        for ev in &w.events {
            if ev.is_sensor && (ev.a == sens || ev.b == sens) && (ev.a == ball || ev.b == ball) {
                if ev.kind == ContactEventKind2D::Begin { enter = true; }
                if ev.kind == ContactEventKind2D::End { leave = true; }
            }
        }
    }
    assert!(enter && leave, "2d sensor events missing: {enter}/{leave}");
}

#[test]
fn random_add_remove_10000_ticks_2d() {
    let pool = Pool::new(2);
    let mut w = World2D::new(WorldSettings2D::default());
    let fl = w.add_shape(Shape2D::box_shape(Vec2::new(20.0, 0.5)).unwrap());
    w.add_body(BodyDesc2D::static_body(fl, Vec2::new(0.0, -0.5))).unwrap();
    let bx = w.add_shape(Shape2D::box_shape(Vec2::splat(0.3)).unwrap());
    let ci = w.add_shape(Shape2D::circle(0.28).unwrap());
    let mut live: Vec<BodyId2D> = Vec::new();
    let mut rng = Rng::new(2026_0002);
    for t in 0..10_000 {
        if live.len() < 12 && (live.is_empty() || rng.below(3) == 0) {
            let sid = if rng.below(2) == 0 { bx } else { ci };
            let p = Vec2::new(rng.range(-4.0, 4.0), rng.range(1.0, 4.0));
            live.push(w.add_body(BodyDesc2D::dynamic(sid, p)).unwrap());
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
fn snapshot_mid_run_restore_1000_ticks_exact_2d() {
    let pool = Pool::new(2);
    let mut w = World2D::new(WorldSettings2D::default());
    let fl = w.add_shape(Shape2D::box_shape(Vec2::new(15.0, 0.5)).unwrap());
    w.add_body(BodyDesc2D::static_body(fl, Vec2::new(0.0, -0.5))).unwrap();
    let bx = w.add_shape(Shape2D::box_shape(Vec2::splat(0.35)).unwrap());
    for i in 0..10 {
        let p = Vec2::new((i % 5) as f32 * 0.8 - 1.6, 1.0 + (i / 5) as f32 * 0.9);
        w.add_body(BodyDesc2D::dynamic(bx, p)).unwrap();
    }
    for _ in 0..100 { w.step(&pool, 1.0 / 60.0); }
    let snap = w.snapshot();
    let mut w2 = World2D::new(WorldSettings2D::default());
    w2.restore(&snap).unwrap();
    assert_eq!(w.hash(), w2.hash());
    for _ in 0..1000 {
        w.step(&pool, 1.0 / 60.0);
        w2.step(&pool, 1.0 / 60.0);
    }
    assert_eq!(w.hash(), w2.hash());
}

#[test]
fn nan_inf_inputs_refused_2d() {
    let pool = Pool::new(1);
    let mut w = World2D::new(WorldSettings2D::default());
    let fl = w.add_shape(Shape2D::box_shape(Vec2::new(10.0, 0.5)).unwrap());
    w.add_body(BodyDesc2D::static_body(fl, Vec2::new(0.0, -0.5))).unwrap();
    let sp = w.add_shape(Shape2D::circle(0.4).unwrap());
    let mut bd = BodyDesc2D::dynamic(sp, Vec2::new(f32::NAN, f32::INFINITY));
    bd.linear_velocity = Vec2::new(f32::INFINITY, f32::NAN);
    bd.angular_velocity = f32::NAN;
    let id = w.add_body(bd).unwrap();
    w.set_transform(id, Vec2::new(f32::NAN, 1.0), f32::INFINITY);
    w.set_velocity(id, Vec2::new(f32::NAN, 0.0), f32::INFINITY);
    w.apply_force(id, Vec2::new(f32::INFINITY, f32::NAN));
    w.apply_impulse(id, Vec2::new(f32::NAN, f32::NEG_INFINITY));
    w.step(&pool, f32::NAN);
    w.step(&pool, -1.0);
    w.step(&pool, 1.0 / 60.0);
    assert!(w.position(id).unwrap().is_finite());
    assert!(w.linear_velocity(id).unwrap().is_finite());
}

#[test]
fn overlap_closest_point_and_raycast_batch_2d() {
    let pool = Pool::new(4);
    let mut w = World2D::new(WorldSettings2D::default());
    let sp = w.add_shape(Shape2D::circle(1.0).unwrap());
    let b = w.add_body(BodyDesc2D::static_body(sp, Vec2::ZERO)).unwrap();
    let f = QueryFilter2D::default();
    let mut ov = Vec::new();
    w.overlap_shape(&Shape2D::Circle { radius: 0.5 }, Vec2::new(1.2, 0.0), 0.0, &f, &mut ov);
    assert_eq!(ov, vec![b]);
    let cp = w.closest_point(Vec2::new(0.0, 3.0), 10.0, &f).unwrap();
    assert!((cp.distance - 2.0).abs() < 0.05);
    let rays: Vec<(Vec2, Vec2, f32)> = (0..64)
        .map(|i| (Vec2::new((i as f32 - 32.0) * 0.02, 4.0), -Vec2::Y, 10.0))
        .collect();
    let mut out = Vec::new();
    w.raycast_batch(&pool, &rays, &f, &mut out);
    assert!(out.iter().all(|h| h.is_some()));
}

#[test]
fn diagonal_joint_break_force_uses_l2_norm_2d() {
    let pool = Pool::new(2);
    // Test 0.85 * F holds while 1.15 * F breaks when pulled at 45 degrees (L1 would break 0.85*F!).
    for (scale, expect_broken) in [(0.85f32, false), (1.15f32, true)] {
        let mut w = World2D::new(WorldSettings2D {
            gravity: Vec2::ZERO,
            sub_steps: 1,
            ..WorldSettings2D::default()
        });
        let s = w.add_shape(Shape2D::circle(0.25).unwrap());
        let a = w.add_body(BodyDesc2D::static_body(s, Vec2::ZERO)).unwrap();
        let mut bd = BodyDesc2D::dynamic(s, Vec2::ZERO);
        bd.mass_override = 1.0;
        let b = w.add_body(bd).unwrap();
        let f_limit = 600.0;
        let jid = w.add_joint(JointDesc2D {
            a, b, anchor_a: Vec2::ZERO, anchor_b: Vec2::ZERO,
            kind: JointKind2D::Hinge {
                limit_enabled: false, min_angle: -3.0, max_angle: 3.0,
                motor_enabled: false, motor_speed: 0.0, max_motor_torque: 0.0,
            },
            break_force: f_limit, break_torque: 0.0,
        }).unwrap();
        let diag = Vec2::new(1.0, 1.0).normalize();
        // Force applied over one tick must match impulse = F * dt.
        let dt = 1.0 / 60.0;
        w.apply_impulse(b, diag * (f_limit * scale * dt));
        w.step(&pool, dt);
        assert_eq!(
            w.is_joint_broken(jid),
            Some(expect_broken),
            "scale={scale} broken={:?}", w.is_joint_broken(jid)
        );
    }
}

#[test]
fn hinge_chain_100_links_and_thread_identity_2d() {
    let build = |threads: usize| {
        let mut w = World2D::new(WorldSettings2D::default());
        let pool = Pool::new(threads);
        let seg = w.add_shape(Shape2D::box_shape(Vec2::new(0.25, 0.08)).unwrap());
        let anchor = w.add_body(BodyDesc2D::static_body(seg, Vec2::ZERO)).unwrap();
        let mut prev = anchor;
        let mut bodies = Vec::with_capacity(100);
        for i in 1..=100 {
            let b = w.add_body(BodyDesc2D::dynamic(seg, Vec2::new(i as f32 * 0.55, 0.0))).unwrap();
            w.add_joint(JointDesc2D {
                a: prev, b, anchor_a: Vec2::new(0.275, 0.0), anchor_b: Vec2::new(-0.275, 0.0),
                kind: JointKind2D::Hinge {
                    limit_enabled: false, min_angle: -3.0, max_angle: 3.0,
                    motor_enabled: false, motor_speed: 0.0, max_motor_torque: 0.0,
                },
                break_force: 0.0, break_torque: 0.0,
            }).unwrap();
            bodies.push(b);
            prev = b;
        }
        for _ in 0..180 {
            w.step(&pool, 1.0 / 60.0);
        }
        let mut prev_id = anchor;
        for &bid in &bodies {
            let (pa, ra) = (w.position(prev_id).unwrap(), w.angle(prev_id).unwrap());
            let (pb, rb) = (w.position(bid).unwrap(), w.angle(bid).unwrap());
            let (sa, ca) = aero_math::sin_cos(ra);
            let (sb, cb) = aero_math::sin_cos(rb);
            let aa = pa + Vec2::new(0.275 * ca, 0.275 * sa);
            let ab = pb + Vec2::new(-0.275 * cb, -0.275 * sb);
            let gap = (aa - ab).length();
            assert!(pa.is_finite() && pb.is_finite() && gap < 0.25, "2d chain gap {gap}");
            prev_id = bid;
        }
        bodies.iter().map(|b| {
            let p = w.position(*b).unwrap();
            [p.x.to_bits(), p.y.to_bits()]
        }).collect::<Vec<_>>()
    };
    assert_eq!(build(1), build(4));
}
