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

#[test]
fn a_heap_of_ragdolls_comes_to_rest_in_one_piece_each() {
    let (mut w, all) = heap(30);
    let pool = Pool::new(4);
    for _ in 0..900 {
        w.step(&pool, DT);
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
        let kind = JointKind::Ball { cone_limit: 4.0, twist_limit: 4.0 };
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
