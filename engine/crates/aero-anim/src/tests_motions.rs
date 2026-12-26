use super::*;
use crate::character::humanoid_skeleton;

#[test]
fn a_packed_turn_is_the_same_turn() {
    let mut rng = aero_math::Rng::new(5);
    for _ in 0..2000 {
        let q = Quat::new(rng.range(-1.0, 1.0), rng.range(-1.0, 1.0), rng.range(-1.0, 1.0), rng.range(-1.0, 1.0)).normalize();
        assert!(q.dot(unpack_turn(pack_turn(q))).abs() > 0.99999);
    }
    assert!(unpack_turn(pack_turn(Quat::IDENTITY)).dot(Quat::IDENTITY) > 0.999999);
}

/// Somebody with a skeleton like that of a common suit, who goes two seconds straight on along +Z with stiff legs, faster or slower with time.
pub(crate) fn walker(from: f32, to: f32) -> Bvh {
    let mut text = String::from("HIERARCHY\nROOT Hips\n{\nOFFSET 0 0 0\nCHANNELS 6 Xposition Yposition Zposition Yrotation Xrotation Zrotation\n");
    let joint = |name: &str, x: f32, y: f32, z: f32, inner: &str| {
        format!("JOINT {name}\n{{\nOFFSET {x} {y} {z}\nCHANNELS 3 Yrotation Xrotation Zrotation\n{}}}\n", if inner.is_empty() { "End Site\n{\nOFFSET 0 1 0\n}\n" } else { inner })
    };
    let arm = |side: &str, s: f32| {
        let hand = joint(&format!("{side}Wrist"), 25.0 * s, 0.0, 0.0, "");
        let low = joint(&format!("{side}Elbow"), 28.0 * s, 0.0, 0.0, &hand);
        let up = joint(&format!("{side}Shoulder"), 15.0 * s, 0.0, 0.0, &low);
        joint(&format!("{side}Collar"), 3.0 * s, 15.0, 0.0, &up)
    };
    let leg = |side: &str, s: f32| {
        let toe = joint(&format!("{side}Toe"), 0.0, -8.0, 15.0, "");
        let foot = joint(&format!("{side}Ankle"), 0.0, -40.0, 0.0, &toe);
        let shin = joint(&format!("{side}Knee"), 0.0, -42.0, 0.0, &foot);
        joint(&format!("{side}Hip"), 9.0 * s, 0.0, 0.0, &shin)
    };
    let head = joint("Neck", 0.0, 20.0, 0.0, &joint("Head", 0.0, 10.0, 0.0, ""));
    let chest = joint("Chest2", 0.0, 10.0, 0.0, &joint("Chest4", 0.0, 15.0, 0.0, &(head + &arm("Right", -1.0) + &arm("Left", 1.0))));
    text += &chest;
    text += &leg("Right", -1.0);
    text += &leg("Left", 1.0);
    let joints = text.matches("OFFSET").count() - text.matches("End Site").count();
    text += &format!("}}\nMOTION\nFrames: 121\nFrame Time: 0.0166667\n");
    for i in 0..121 {
        text += &format!("0 91 {} ", { let t = i as f32 / 60.0; (from * t + (to - from) * t * t * 0.25) * 100.0 });
        for _ in 0..joints {
            text += "0 0 0 ";
        }
        text += "\n";
    }
    Bvh::parse(&text).unwrap()
}

#[test]
fn a_recording_fits_our_body() {
    let (skeleton, _) = humanoid_skeleton();
    let mut motions = Motions::default();
    motions.add("test_fw", &walker(1.2, 1.2), 0, 121, &skeleton).unwrap();
    assert_eq!(motions.len(), 61);
    // Theirs goes along +Z and looks there. Ours looks along -Z.
    let ([ax, az, heading], [bx, bz, _]) = (motions.path_at(5), motions.path_at(35));
    assert!(heading.abs() < 0.01 && (bx - ax).abs() < 0.01 && bz - az < -1.0, "{heading} {ax} {az} {bx} {bz}");
    let mut pose = skeleton.rest_soa.clone();
    let mut model = vec![aero_math::Affine::IDENTITY; skeleton.joint_count()];
    motions.sample(10, 0.5, &mut pose);
    skeleton.compute_model(&pose, &mut model);
    assert!((model[H_FOOT_L].position.y - skeleton.bind_model[H_FOOT_L].position.y).abs() < 0.01);
    // Its arms are stretched to the sides.
    let arm = model[H_HAND_L].position - model[H_UPPER_ARM_L].position;
    assert!(arm.x < -0.4 && arm.y.abs() < 0.03, "{arm:?}");
    assert!(model[H_FOOT_L].position.x < 0.0 && model[H_HEAD].position.y > 0.4);

    motions.add_mirrored(0, "test_mirrored").unwrap();
    let mut other = skeleton.rest_soa.clone();
    let mut across = model.clone();
    motions.sample(61 + 10, 0.5, &mut other);
    skeleton.compute_model(&other, &mut across);
    let (a, b) = (model[H_HAND_L].position, across[H_HAND_R].position);
    assert!((a.x + b.x).abs() < 0.01 && (a.y - b.y).abs() < 0.01 && (a.z - b.z).abs() < 0.01, "{a:?} {b:?}");

    let back = Motions::from_bytes(&motions.to_bytes()).unwrap();
    assert_eq!((back.takes.clone(), back.turns.clone(), back.path.clone()), (motions.takes.clone(), motions.turns.clone(), motions.path.clone()));
    let bytes = motions.to_bytes();
    for cut in [0, 3, 19, 30, bytes.len() - 1] {
        assert!(Motions::from_bytes(&bytes[..cut]).is_err());
    }
    for at in 0..60 {
        let mut wrong = bytes.clone();
        wrong[at] ^= 0x91;
        let _ = Motions::from_bytes(&wrong);
    }
}

#[test]
fn a_take_goes_round_without_a_jump_and_can_be_one_of_many() {
    let (skeleton, _) = humanoid_skeleton();
    let mut motions = Motions { stays: true, facing: 0.5, ..Motions::default() };
    motions.add("other", &walker(1.0, 1.0), 0, 121, &skeleton).unwrap();
    motions.facing = 0.0;
    motions.add("step", &walker(0.3, 0.3), 0, 121, &skeleton).unwrap();
    // Who stays is where it is, and all of the way is in the pose.
    let first = motions.takes[1].first as usize;
    assert_eq!(motions.path_at(first), motions.path_at(first + 60));
    assert!(motions.pelvis_at(first + 60).z < motions.pelvis_at(first).z - 0.4);
    assert!((motions.path_at(0)[2] + 0.5).abs() < 0.01);
    motions.round(9).unwrap();
    let t = motions.takes[1].clone();
    assert_eq!((motions.takes.len(), t.name.as_str(), t.first, t.count), (2, "step", 61, 52));
    let (start, end) = (t.first as usize, (t.first + t.count) as usize - 1);
    assert!((motions.pelvis_at(start) - motions.pelvis_at(end)).length() < 1e-3);
    assert!((0..MOVED).all(|bone| motions.turn_at(start, bone).dot(motions.turn_at(end, bone)).abs() > 0.99999));
    assert!(motions.is_round(&t) && !motions.is_round(&motions.takes[0]));

    let mut all = Motions::default();
    all.stays = true;
    all.add("step", &walker(1.0, 1.0), 0, 61, &skeleton).unwrap();
    all.add("last", &walker(1.0, 1.0), 0, 61, &skeleton).unwrap();
    all.append(&motions);
    let names: Vec<_> = all.takes.iter().map(|t| (t.name.as_str(), t.first, t.count)).collect();
    assert_eq!(names, [("last", 0, 31), ("other", 31, 61), ("step", 92, 52)]);
    let again = Motions::from_bytes(&all.to_bytes()).unwrap();
    assert!(again.is_round(&again.takes[2]) && again.len() == 144);
    // Too short to go round.
    assert!(all.round(60).is_err() && all.split(&["a", "b"], &[52]).is_err());
}
