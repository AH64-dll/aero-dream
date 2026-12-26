//! Ragdolls come to rest, hold together and end the same on one core and on many.
use crate::{BodyDesc, BodyId, JointDesc, JointKind, Ragdoll, Shape, World, WorldSettings};
use aero_jobs::Pool;
use aero_math::{Quat, Vec3};

const DT: f32 = 1.0 / 60.0;

fn heap(count: u32) -> (World, Vec<Ragdoll>) {
    let bones = Ragdoll::humanoid_template(1.0);
    let mut w = World::new(WorldSettings::default());
    let floor = w.add_shape(Shape::cuboid(Vec3::new(60.0, 0.5, 60.0)).unwrap());
    w.add_body(BodyDesc::static_body(floor, Vec3::new(0.0, -0.5, 0.0))).unwrap();
    let all = (0..count).map(|i| {
        let k = i as f32;
        let at = Vec3::new(k % 6.0 * 1.2, 2.0 + k * 0.1, (i / 6) as f32 * 1.2);
        Ragdoll::build(&mut w, &bones, at, Quat::from_euler(k * 0.37, k * 0.61, k * 0.83), i + 1).unwrap()
    });
    let all = all.collect();
    (w, all)
}

/// One that starts on its feet folds up first and may take 5 s, most need less than 3 s.
#[test]
fn every_fallen_body_goes_to_sleep() {
    let bones = Ragdoll::humanoid_template(1.0);
    let pool = Pool::new(1);
    let mut all = 0;
    for k in 0..12 {
        let mut w = World::new(WorldSettings::default());
        let floor = w.add_shape(Shape::cuboid(Vec3::new(30.0, 0.5, 30.0)).unwrap());
        w.add_body(BodyDesc::static_body(floor, Vec3::new(0.0, -0.5, 0.0))).unwrap();
        let (up, turn) = match k {
            0 => (0.2, Quat::from_euler(0.45, 0.0, 0.25)),
            _ => (2.0, Quat::from_euler(k as f32 * 0.37, k as f32 * 0.6, 0.25)),
        };
        let rag = Ragdoll::build(&mut w, &bones, Vec3::new(0.0, up, 0.0), turn, 1).unwrap();
        let ticks = (0..300).find(|_| {
            w.step(&pool, DT);
            rag.bodies.iter().all(|&b| w.is_asleep(b) == Some(true))
        });
        all += ticks.unwrap_or_else(|| panic!("fall {k} never rests"));
    }
    assert!(all < 12 * 180, "{} ticks until they rest", all / 12);
}

#[test]
fn a_heap_of_ragdolls_comes_to_rest_in_one_piece_each() {
    let (mut w, all) = heap(30);
    let pool = Pool::new(4);
    for t in 0..900 {
        w.step(&pool, DT);
        // Limbs under others are not pressed into the floor.
        let is_sunk = |b: &BodyId| w.position(*b).unwrap().y < 0.0;
        assert!(t < 120 || !all.iter().flat_map(|r| &r.bodies).any(is_sunk), "a limb in the floor in tick {t}");
    }
    let bones = all.iter().flat_map(|r| &r.bodies);
    let awake = bones.clone().filter(|b| w.is_asleep(**b) == Some(false)).count();
    assert!(awake <= 22, "{awake} bones never rest");
    assert!(bones.clone().all(|b| w.position(*b).unwrap().y > 0.0));
    for r in &all {
        let [pelvis, torso] = [0, 1].map(|i| w.position(r.bodies[i]).unwrap());
        let far = (pelvis - torso).length();
        assert!((0.25..0.45).contains(&far), "the back is {far} m long");
    }
}

#[test]
fn joints_end_the_same_on_any_number_of_cores() {
    let ends = [1, 2, 5].map(|threads| {
        let (mut w, all) = heap(48);
        let pool = Pool::new(threads);
        for _ in 0..120 {
            w.step(&pool, DT);
        }
        let bits = |b: &BodyId| {
            let (p, v) = (w.position(*b).unwrap(), w.angular_velocity(*b).unwrap());
            [p.x, p.y, p.z, v.x, v.y, v.z].map(f32::to_bits)
        };
        all.iter().flat_map(|r| r.bodies.iter().map(bits)).collect::<Vec<_>>()
    });
    assert!(ends[0] == ends[1] && ends[1] == ends[2]);
}

#[test]
fn a_chain_hangs_and_breaks_when_it_is_pulled_too_hard() {
    let mut w = World::new(WorldSettings::default());
    let pool = Pool::new(2);
    let ball = w.add_shape(Shape::Sphere { radius: 0.1 });
    let hook = w.add_body(BodyDesc::static_body(ball, Vec3::ZERO)).unwrap();
    let mut last = hook;
    let mut links = Vec::new();
    for i in 1..=8 {
        let next = w.add_body(BodyDesc::dynamic(ball, Vec3::new(i as f32 * 0.3, 0.0, 0.0))).unwrap();
        let kind = JointKind::Ball { cone_limit: 4.0, twist_limit: 4.0, side_limit: 4.0 };
        let mut joint = JointDesc::simple(last, next, Vec3::X * 0.15, Vec3::X * -0.15, kind);
        joint.break_force = 5000.0;
        links.push(w.add_joint(joint).unwrap());
        last = next;
    }
    for _ in 0..1500 {
        w.step(&pool, DT);
    }
    let end = w.position(last).unwrap();
    assert!((end.y + 2.4).abs() < 0.15 && end.x.abs() < 0.8, "{end:?}");
    assert!(links.iter().all(|l| w.is_joint_broken(*l) == Some(false)));
    w.set_velocity(last, Vec3::Y * -400.0, Vec3::ZERO);
    w.step(&pool, DT);
    assert!(links.iter().any(|l| w.is_joint_broken(*l) == Some(true)));
}

#[test]
fn hinge_chain_100_links_holds_together_and_matches_across_threads() {
    let hinge_frame = Quat::from_to(Vec3::X, Vec3::Z).normalize();
    let build = |threads: usize| {
        let mut w = World::new(WorldSettings::default());
        let pool = Pool::new(threads);
        let seg = w.add_shape(Shape::cuboid(Vec3::new(0.25, 0.08, 0.08)).unwrap());
        let anchor = w.add_body(BodyDesc::static_body(seg, Vec3::ZERO)).unwrap();
        let mut prev = anchor;
        let mut bodies = Vec::with_capacity(100);
        let mut joints = Vec::with_capacity(100);
        for i in 1..=100 {
            let b = w.add_body(BodyDesc::dynamic(seg, Vec3::new(i as f32 * 0.55, 0.0, 0.0))).unwrap();
            let mut jd = JointDesc::simple(
                prev, b,
                Vec3::new(0.275, 0.0, 0.0), Vec3::new(-0.275, 0.0, 0.0),
                JointKind::Hinge {
                    limit_enabled: false, min_angle: -3.0, max_angle: 3.0,
                    motor_enabled: false, motor_speed: 0.0, max_motor_torque: 0.0,
                    spring_hertz: 0.0, spring_damping: 0.0, spring_target: 0.0,
                },
            );
            jd.frame_a = hinge_frame;
            jd.frame_b = hinge_frame;
            jd.break_force = 0.0;
            joints.push(w.add_joint(jd).unwrap());
            bodies.push(b);
            prev = b;
        }
        for _ in 0..180 {
            w.step(&pool, DT);
        }
        // Every adjacent link pair must stay joined without exploding or pulling apart.
        let mut max_gap = 0.0f32;
        let mut prev_id = anchor;
        for &bid in &bodies {
            let (pa, ra) = (w.position(prev_id).unwrap(), w.rotation(prev_id).unwrap());
            let (pb, rb) = (w.position(bid).unwrap(), w.rotation(bid).unwrap());
            let gap = ((pa + ra * Vec3::new(0.275, 0.0, 0.0)) - (pb + rb * Vec3::new(-0.275, 0.0, 0.0))).length();
            assert!(pa.is_finite() && pb.is_finite() && gap < 0.25, "hinge chain gap {gap}");
            max_gap = max_gap.max(gap);
            prev_id = bid;
        }
        assert!(joints.iter().all(|j| w.is_joint_broken(*j) == Some(false)));
        let bits: Vec<[u32; 3]> = bodies.iter().map(|b| {
            let p = w.position(*b).unwrap();
            [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()]
        }).collect();
        (bits, max_gap)
    };
    let (b1, g1) = build(1);
    let (b4, _) = build(4);
    assert_eq!(b1, b4, "100-link hinge chain differs between 1 and 4 threads");
    assert!(g1 < 0.25, "max hinge gap {g1}");
}

#[test]
fn bridge_of_planks_holds_heavy_load_under_hinges() {
    let hinge_frame = Quat::from_to(Vec3::X, Vec3::Z).normalize();
    let mut w = World::new(WorldSettings::default());
    let pool = Pool::new(4);
    let floor = w.add_shape(Shape::cuboid(Vec3::new(40.0, 0.5, 40.0)).unwrap());
    w.add_body(BodyDesc::static_body(floor, Vec3::new(0.0, -5.0, 0.0))).unwrap();
    let plank = w.add_shape(Shape::cuboid(Vec3::new(0.45, 0.08, 0.8)).unwrap());
    let n = 16usize;
    let left_post = w.add_body(BodyDesc::static_body(plank, Vec3::new(0.0, 0.0, 0.0))).unwrap();
    let right_post = w.add_body(BodyDesc::static_body(plank, Vec3::new((n + 1) as f32 * 0.95, 0.0, 0.0))).unwrap();
    let mut prev = left_post;
    let mut planks = Vec::with_capacity(n);
    let hk = JointKind::Hinge {
        limit_enabled: false, min_angle: -1.0, max_angle: 1.0,
        motor_enabled: false, motor_speed: 0.0, max_motor_torque: 0.0,
        spring_hertz: 0.0, spring_damping: 0.0, spring_target: 0.0,
    };
    for i in 1..=n {
        let mut bd = BodyDesc::dynamic(plank, Vec3::new(i as f32 * 0.95, 0.0, 0.0));
        bd.density = 800.0;
        let b = w.add_body(bd).unwrap();
        let mut jd = JointDesc::simple(prev, b, Vec3::new(0.475, 0.0, 0.0), Vec3::new(-0.475, 0.0, 0.0), hk);
        jd.frame_a = hinge_frame;
        jd.frame_b = hinge_frame;
        w.add_joint(jd).unwrap();
        planks.push(b);
        prev = b;
    }
    let mut jd = JointDesc::simple(prev, right_post, Vec3::new(0.475, 0.0, 0.0), Vec3::new(-0.475, 0.0, 0.0), hk);
    jd.frame_a = hinge_frame;
    jd.frame_b = hinge_frame;
    w.add_joint(jd).unwrap();
    let crate_s = w.add_shape(Shape::cuboid(Vec3::splat(0.4)).unwrap());
    let mut cbd = BodyDesc::dynamic(crate_s, Vec3::new((n as f32 * 0.5) * 0.95, 1.0, 0.0));
    cbd.density = 600.0;
    let load = w.add_body(cbd).unwrap();
    for _ in 0..240 {
        w.step(&pool, DT);
    }
    let ly = w.position(load).unwrap().y;
    assert!(ly > -2.5 && ly < 1.5, "bridge failed to hold load: y={ly}");
    for &p in &planks {
        let py = w.position(p).unwrap().y;
        assert!(py > -3.0 && py < 1.0, "plank dropped through: y={py}");
    }
}

/// Elbows and knees only bend the way they do in people, and no arm ends up behind the neck.
#[test]
fn limbs_bend_the_way_they_do_in_people() {
    let bones = Ragdoll::humanoid_template(1.0);
    let pool = Pool::new(2);
    for k in 0..12u32 {
        let mut w = World::new(WorldSettings::default());
        let floor = w.add_shape(Shape::cuboid(Vec3::new(60.0, 0.5, 60.0)).unwrap());
        w.add_body(BodyDesc::static_body(floor, Vec3::new(0.0, -0.5, 0.0))).unwrap();
        let k = k as f32;
        let turn = Quat::from_euler(k * 0.3, k * 0.9, k * 0.2);
        let r = Ragdoll::build(&mut w, &bones, Vec3::Y * 1.5, turn, 1).unwrap();
        for b in &r.bodies {
            w.set_velocity(*b, Vec3::new(k - 6.0, 0.0, 3.0), Vec3::new(0.0, 2.0, k * 0.4));
        }
        for t in 0..150 {
            w.step(&pool, DT);
            if t < 20 {
                continue;
            }
            // How each bone is turned from its rest.
            let turned = |i: usize| w.rotation(r.bodies[i]).unwrap() * bones[i].rotation.conjugate();
            let along = |i: usize| (bones[i].position - bones[i].joint_anchor).normalize_or(Vec3::Y);
            for i in [4, 6, 8, 10] {
                let above = bones[i].parent.unwrap();
                let now = turned(above).conjugate() * turned(i) * along(i);
                let (straight, axis) = (along(above), bones[i].hinge.unwrap());
                let ahead = bones[i].middle - straight * bones[i].middle.dot(straight);
                assert!(now.dot(ahead) > -0.3, "{} bends the wrong way in tick {t} of fall {k}", bones[i].name);
                assert!(now.dot(axis).abs() < 0.45, "{} bends sideways in tick {t} of fall {k}", bones[i].name);
            }
            for i in [3, 5] {
                let now = turned(1).conjugate() * turned(i) * along(i);
                assert!(now.y < 0.8, "{} points straight up in tick {t} of fall {k}", bones[i].name);
            }
        }
    }
}
