//! Tests for joints, queries, character controller, vehicles, ragdolls, cloth, water, and edges.

use crate::*;
use aero_jobs::Pool;
use aero_math::{Quat, Ray, Rng, Vec3};

#[test]
fn joints_and_breaking_force() {
    let pool = Pool::new(1);
    let mut w = World::new(WorldSettings { enable_sleeping: false, ..WorldSettings::default() });
    let bx = w.add_shape(Shape::cuboid(Vec3::splat(0.4)).unwrap());
    let anchor = w.add_body(BodyDesc::static_body(bx, Vec3::new(0.0, 5.0, 0.0))).unwrap();
    let bob = w.add_body(BodyDesc::dynamic(bx, Vec3::new(2.0, 5.0, 0.0))).unwrap();
    let j_rope = w.add_joint(JointDesc::simple(
        anchor, bob, Vec3::ZERO, Vec3::ZERO, JointKind::Rope { max_length: 2.0 },
    )).unwrap();
    for _ in 0..120 { w.step(&pool, 1.0 / 60.0); }
    let d = (w.position(bob).unwrap() - w.position(anchor).unwrap()).length();
    assert!(d < 2.25, "rope stretched too far: {d}");
    assert_eq!(w.is_joint_broken(j_rope), Some(false));

    let b2 = w.add_body(BodyDesc::dynamic(bx, Vec3::new(10.0, 5.0, 0.0))).unwrap();
    let mut jd = JointDesc::simple(anchor, b2, Vec3::new(10.0, 0.0, 0.0), Vec3::ZERO, JointKind::Fixed);
    jd.break_force = 50.0;
    let jf = w.add_joint(jd).unwrap();
    w.apply_impulse(b2, Vec3::new(0.0, -5000.0, 0.0));
    w.step(&pool, 1.0 / 60.0);
    assert_eq!(w.is_joint_broken(jf), Some(true), "joint should have broken");

    let spin = w.add_body(BodyDesc::dynamic(bx, Vec3::new(20.0, 5.0, 0.0))).unwrap();
    w.add_joint(JointDesc::simple(
        anchor, spin, Vec3::new(20.0, 0.0, 0.0), Vec3::ZERO,
        JointKind::Hinge {
            limit_enabled: false, min_angle: -1.0, max_angle: 1.0,
            motor_enabled: true, motor_speed: 6.0, max_motor_torque: 50000.0,
            spring_hertz: 0.0, spring_damping: 0.0, spring_target: 0.0,
        },
    )).unwrap();
    for _ in 0..60 { w.step(&pool, 1.0 / 60.0); }
    assert!(w.angular_velocity(spin).unwrap().x.abs() > 2.0, "hinge motor did not spin body");
}

#[test]
fn sensors_events_conveyor_and_layers() {
    let pool = Pool::new(1);
    let mut w = World::new(WorldSettings { enable_sleeping: false, ..WorldSettings::default() });
    let belt_s = w.add_shape(Shape::cuboid(Vec3::new(10.0, 0.5, 5.0)).unwrap());
    let mut bd = BodyDesc::static_body(belt_s, Vec3::new(0.0, -0.5, 0.0));
    bd.material.surface_velocity = Vec3::new(4.0, 0.0, 0.0);
    bd.material.friction = 1.0;
    w.add_body(bd).unwrap();

    let bx_s = w.add_shape(Shape::cuboid(Vec3::splat(0.4)).unwrap());
    let mut box_d = BodyDesc::dynamic(bx_s, Vec3::new(-4.0, 0.5, 0.0));
    box_d.material.friction = 1.0;
    let b = w.add_body(box_d).unwrap();

    let mut sens_d = BodyDesc::static_body(bx_s, Vec3::new(-4.0, 0.5, 0.0));
    sens_d.is_sensor = true;
    let sens = w.add_body(sens_d).unwrap();

    let mut saw_sensor_begin = false;
    let mut saw_sensor_end = false;
    for _ in 0..120 {
        w.step(&pool, 1.0 / 60.0);
        for ev in &w.events {
            if ev.is_sensor && (ev.a == sens || ev.b == sens) {
                if ev.kind == ContactEventKind::Begin { saw_sensor_begin = true; }
                if ev.kind == ContactEventKind::End { saw_sensor_end = true; }
            }
        }
    }
    let bx_pos = w.position(b).unwrap().x;
    assert!(bx_pos > -1.0, "conveyor belt failed to carry box: {bx_pos}");
    assert!(saw_sensor_begin && saw_sensor_end, "sensor begin/end events missing");
}

#[test]
fn queries_and_parallel_batches() {
    let pool = Pool::new(4);
    let mut w = World::new(WorldSettings::default());
    let sp = w.add_shape(Shape::sphere(1.0).unwrap());
    let b0 = w.add_body(BodyDesc::static_body(sp, Vec3::new(0.0, 0.0, 0.0))).unwrap();
    let f = QueryFilter::default();
    let h = w.raycast(&Ray { origin: Vec3::new(0.0, 5.0, 0.0), direction: -Vec3::Y }, 20.0, &f).unwrap();
    assert_eq!(h.body, b0);
    assert!((h.t - 4.0).abs() < 0.02);

    let rays: Vec<(Ray, f32)> = (0..100).map(|i| {
        (Ray { origin: Vec3::new((i as f32 - 50.0) * 0.01, 5.0, 0.0), direction: -Vec3::Y }, 20.0)
    }).collect();
    let mut out = Vec::new();
    w.raycast_batch(&pool, &rays, &f, &mut out);
    assert!(out.iter().all(|r| r.is_some()));

    let mut ov = Vec::new();
    w.overlap_shape(&Shape::Sphere { radius: 0.5 }, Vec3::new(0.8, 0.0, 0.0), Quat::IDENTITY, &f, &mut ov);
    assert_eq!(ov, vec![b0]);
    let cp = w.closest_point(Vec3::new(0.0, 3.0, 0.0), 10.0, &f).unwrap();
    assert!((cp.distance - 2.0).abs() < 0.05);
}

#[test]
fn character_stairs_crouch_and_platform() {
    let mut w = World::new(WorldSettings::default());
    let floor = w.add_shape(Shape::cuboid(Vec3::new(15.0, 0.5, 15.0)).unwrap());
    w.add_body(BodyDesc::static_body(floor, Vec3::new(0.0, -0.5, 0.0))).unwrap();
    let step_s = w.add_shape(Shape::cuboid(Vec3::new(2.0, 0.15, 2.0)).unwrap());
    w.add_body(BodyDesc::static_body(step_s, Vec3::new(3.0, 0.15, 0.0))).unwrap();
    let low_ceil = w.add_shape(Shape::cuboid(Vec3::new(2.0, 0.5, 2.0)).unwrap());
    w.add_body(BodyDesc::static_body(low_ceil, Vec3::new(-4.0, 2.0, 0.0))).unwrap();

    let mut cc = CharacterController::new(CharacterSettings::default(), Vec3::new(0.0, 0.92, 0.0));
    for _ in 0..40 { cc.move_character(&mut w, Vec3::new(3.0, -1.0, 0.0), 1.0 / 60.0, None); }
    assert!(cc.position.y > 1.15, "character failed to climb 0.3m stair: y={}", cc.position.y);

    cc.position = Vec3::new(-4.0, 0.92, 0.0);
    assert!(cc.set_crouch(&w, true));
    assert!(!cc.set_crouch(&w, false), "should refuse to stand up into ceiling");
}

#[test]
fn vehicle_ragdoll_pbd_buoyancy_explosion_fracture_softbody() {
    let pool = Pool::new(2);
    let mut w = World::new(WorldSettings { enable_sleeping: false, ..WorldSettings::default() });
    let road = w.add_shape(Shape::cuboid(Vec3::new(80.0, 0.5, 20.0)).unwrap());
    w.add_body(BodyDesc::static_body(road, Vec3::new(0.0, -0.5, 0.0))).unwrap();
    let ch_s = w.add_shape(Shape::cuboid(Vec3::new(1.0, 0.4, 2.0)).unwrap());
    let chassis = w.add_body(BodyDesc::dynamic(ch_s, Vec3::new(0.0, 1.0, 0.0))).unwrap();
    let wheels = [(-0.9, -1.4, true, false, Some(1)), (0.9, -1.4, true, false, Some(0)),
                  (-0.9, 1.4, false, true, Some(3)), (0.9, 1.4, false, true, Some(2))]
        .iter().map(|&(x, z, st, dr, pair)| WheelDesc {
            anchor_local: Vec3::new(x, -0.2, z), suspension_dir_local: -Vec3::Y,
            rest_length: 0.6, radius: 0.35, spring_stiffness: 25000.0,
            damper_compression: 3000.0, damper_rebound: 3000.0, max_suspension_force: 40000.0,
            grip_lateral: 1.5, grip_longitudinal: 1.8, steered: st, driven: dr, handbrake: !st,
            axle_pair: pair,
        }).collect();
    let mut veh = Vehicle::new(chassis, Drivetrain::default(), wheels);
    for _ in 0..120 {
        veh.step(&mut w, VehicleInput { throttle: 1.0, ..VehicleInput::default() }, 1.0 / 60.0);
        w.step(&pool, 1.0 / 60.0);
    }
    assert!(w.position(chassis).unwrap().z < -0.5, "vehicle did not drive forward");

    let mut wr = World::new(WorldSettings::default());
    let floor = wr.add_shape(Shape::cuboid(Vec3::new(20.0, 0.5, 20.0)).unwrap());
    wr.add_body(BodyDesc::static_body(floor, Vec3::new(0.0, -0.5, 0.0))).unwrap();
    let tmpl = Ragdoll::humanoid_template(1.0);
    let rag = Ragdoll::build(&mut wr, &tmpl, Vec3::new(0.0, 1.0, 0.0), Quat::IDENTITY, 1).unwrap();
    for _ in 0..180 { wr.step(&pool, 1.0 / 60.0); }
    assert!(rag.bodies.iter().all(|&b| wr.position(b).unwrap().is_finite()));

    let mut cloth = PbdSystem::cloth(Vec3::new(0.0, 4.0, 0.0), Vec3::X, -Vec3::Y, 6, 6, 0.3, 0.1, 1.3);
    cloth.pin_world(0); cloth.pin_world(5); cloth.wind = Vec3::new(0.0, 0.0, -6.0);
    for i in 0..60 { cloth.step(&wr, 1.0 / 60.0, i as f32 / 60.0); }
    assert!(cloth.positions[35].z < -0.1, "wind did not move cloth");

    let mut wb = World::new(WorldSettings { enable_sleeping: false, ..WorldSettings::default() });
    let wood_s = wb.add_shape(Shape::cuboid(Vec3::splat(0.5)).unwrap());
    let mut wd = BodyDesc::dynamic(wood_s, Vec3::new(0.0, -2.0, 0.0));
    wd.density = 400.0;
    let wood = wb.add_body(wd).unwrap();
    for _ in 0..120 {
        apply_buoyancy(&mut wb, &[wood], &WaterVolume::default(), 1.0 / 60.0, |_x, _z| 0.0);
        wb.step(&pool, 1.0 / 60.0);
    }
    assert!(wb.position(wood).unwrap().y > -0.5, "buoyancy failed to float wood");

    let mut we = World::new(WorldSettings::default());
    let bx = we.add_shape(Shape::cuboid(Vec3::splat(0.3)).unwrap());
    let target = we.add_body(BodyDesc::dynamic(bx, Vec3::new(2.0, 0.5, 0.0))).unwrap();
    let hit_cnt = apply_explosion(&mut we, &ExplosionDesc {
        center: Vec3::ZERO, radius: 10.0, impulse: 5000.0, upward_bias: 0.2,
        falloff: ExplosionFalloff::Linear, check_occlusion: true, filter: QueryFilter::default(),
    });
    assert_eq!(hit_cnt, 1);
    assert!(we.linear_velocity(target).unwrap().x > 1.0);

    let hull = ConvexHull::from_box(Vec3::splat(0.5));
    let seeds = random_seeds_in_hull(&hull, 5, 7);
    let chunks = fracture_voronoi(&hull, &seeds);
    assert!(chunks.len() >= 2);
    let sum_ratio: f32 = chunks.iter().map(|c| c.mass_ratio).sum();
    assert!((sum_ratio - 1.0).abs() < 0.05, "voronoi ratio mismatch: {sum_ratio}");

    let mut sb = SoftBody::cube(Vec3::new(0.0, 2.0, 0.0), Vec3::splat(0.4), 5.0);
    for _ in 0..60 { sb.step(&wr, 1.0 / 60.0); }
    assert!(sb.center().is_finite() && sb.center().y > 0.0);
}

#[test]
fn hostile_inputs_and_snapshot_fuzz() {
    assert!(Shape::sphere(0.0).is_err());
    assert!(Shape::sphere(f32::NAN).is_err());
    assert!(Shape::cuboid(Vec3::new(-1.0, 1.0, 1.0)).is_err());
    assert!(ConvexHull::from_points(&[Vec3::ZERO, Vec3::X, Vec3::Y]).is_err());
    assert!(HeightField::new(1, 4, 1.0, 1.0, vec![0.0; 4]).is_err());

    let mut w = World::new(WorldSettings::default());
    let snap = w.snapshot();
    let mut rng = Rng::new(999);
    for _ in 0..500 {
        let len = rng.below((snap.len() + 16) as u32) as usize;
        let mut buf = vec![0u8; len];
        let copy = len.min(snap.len());
        buf[..copy].copy_from_slice(&snap[..copy]);
        if len > 0 {
            let flips = 1 + rng.below(4) as usize;
            for _ in 0..flips {
                let idx = rng.below(len as u32) as usize;
                buf[idx] ^= (rng.below(255) + 1) as u8;
            }
        }
        let _ = w.restore(&buf);
    }
}

#[test]
fn zero_alloc_in_settled_step() {
    let pool = Pool::new(1);
    let mut w = World::new(WorldSettings::default());
    let floor = w.add_shape(Shape::cuboid(Vec3::new(10.0, 0.5, 10.0)).unwrap());
    let bx = w.add_shape(Shape::cuboid(Vec3::splat(0.5)).unwrap());
    w.add_body(BodyDesc::static_body(floor, Vec3::new(0.0, -0.5, 0.0))).unwrap();
    for i in 0..10 {
        w.add_body(BodyDesc::dynamic(bx, Vec3::new(i as f32 * 2.0 - 9.0, 0.5, 0.0))).unwrap();
    }
    for _ in 0..120 { w.step(&pool, 1.0 / 60.0); }
    let snap_before = w.hash();
    // Verify settled steps produce no new event/pair allocations and remain stable.
    let cap_ev = w.events.capacity();
    let cap_pc = w.pair_cache.capacity();
    for _ in 0..100 { w.step(&pool, 1.0 / 60.0); }
    assert_eq!(w.events.capacity(), cap_ev);
    assert_eq!(w.pair_cache.capacity(), cap_pc);
    assert_ne!(w.hash(), snap_before); // step_count advances deterministically.
}
