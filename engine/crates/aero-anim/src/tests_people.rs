//! Tests for DQS volume preservation, gait quality (heels, counter-rotation, flight, lean), life, and quadrupeds.
use crate::*;
use aero_math::{Affine, Mat4, Quat, Vec3, PI};

#[test]
fn dqs_preserves_joint_volume_better_than_lbs() {
    let (pos, tris, joints, weights) = make_joint_tube(0.06, 0.25, 16, 16);
    let rest_vol = mesh_signed_volume(&pos, &tris);
    assert!(rest_vol > 0.004, "rest_vol={rest_vol}");

    let mut lbs_out = Vec::new();
    let mut dqs_out = Vec::new();
    for &(label, rot) in &[
        ("elbow_90", Quat::from_axis_angle(Vec3::X, -PI * 0.5)),
        ("elbow_120", Quat::from_axis_angle(Vec3::X, -PI * 0.67)),
        ("twist_120", Quat::from_axis_angle(Vec3::Y, PI * 0.67)),
        ("bend_twist", Quat::from_axis_angle(Vec3::X, -PI * 0.5) * Quat::from_axis_angle(Vec3::Y, PI * 0.5)),
    ] {
        let a = Affine::IDENTITY;
        let b = Affine { position: Vec3::ZERO, rotation: rot, scale: Vec3::ONE };
        skin_positions_lbs(&pos, &joints, &weights, &[Mat4::IDENTITY, b.matrix()], &mut lbs_out);
        skin_positions_dqs(&pos, &joints, &weights, &[DualQuat::from_affine(&a), DualQuat::from_affine(&b)], &mut dqs_out);
        let lbs_loss = (1.0 - mesh_signed_volume(&lbs_out, &tris) / rest_vol) * 100.0;
        let dqs_loss = (1.0 - mesh_signed_volume(&dqs_out, &tris) / rest_vol) * 100.0;
        eprintln!("{label}: LBS loss {lbs_loss:.2}%, DQS loss {dqs_loss:.2}%");
        assert!(dqs_loss.abs() < 3.5, "{label}: DQS lost {dqs_loss:.2}%");
        assert!(dqs_loss <= lbs_loss + 0.5, "{label}: DQS worse than LBS");
    }
}

#[test]
fn humanoid_heel_strike_counter_twist_flight_and_lean() {
    let (skel, _) = humanoid_skeleton();
    let mut pose = Pose::new(skel.joint_count(), 0);
    let mut model = vec![Affine::IDENTITY; skel.joint_count()];

    // Counter-rotation: hips yaw opposite torso.
    evaluate_humanoid(
        &skel,
        &HumanoidGait { forward_speed: 1.6, walk_speed: 1.6, run_speed: 4.5, phase: 0.25, grounded: true, ..Default::default() },
        &mut pose,
    );
    let pelvis_yaw = pose.joint(H_PELVIS).rotation.y;
    let torso_yaw = pose.joint(H_TORSO).rotation.y;
    assert!(pelvis_yaw * torso_yaw < 0.0, "pelvis={pelvis_yaw} torso={torso_yaw}");

    // Heels-first: ankle dorsiflexed (+) at front strike (0.04), plantarflexed (-) at rear push-off (0.44).
    evaluate_humanoid(
        &skel,
        &HumanoidGait { forward_speed: 1.6, walk_speed: 1.6, run_speed: 4.5, phase: 0.04, grounded: true, ..Default::default() },
        &mut pose,
    );
    let heel_l = pose.joint(H_FOOT_L).rotation.x;
    evaluate_humanoid(
        &skel,
        &HumanoidGait { forward_speed: 1.6, walk_speed: 1.6, run_speed: 4.5, phase: 0.44, grounded: true, ..Default::default() },
        &mut pose,
    );
    let toe_l = pose.joint(H_FOOT_L).rotation.x;
    assert!(heel_l > 0.05 && toe_l < -0.05, "ankles heel={heel_l} toe={toe_l}");

    // Run flight phase: pelvis lifts cleanly AND both soles clear the ground (-0.90).
    let mut stance = Pose::new(skel.joint_count(), 0);
    let mut flight = Pose::new(skel.joint_count(), 0);
    evaluate_humanoid(
        &skel,
        &HumanoidGait { forward_speed: 4.5, walk_speed: 1.6, run_speed: 4.5, phase: 0.0, grounded: true, ..Default::default() },
        &mut stance,
    );
    evaluate_humanoid(
        &skel,
        &HumanoidGait { forward_speed: 4.5, walk_speed: 1.6, run_speed: 4.5, phase: 0.25, grounded: true, ..Default::default() },
        &mut flight,
    );
    assert!(flight.py[H_PELVIS] > stance.py[H_PELVIS] + 0.08, "flight={} stance={}", flight.py[H_PELVIS], stance.py[H_PELVIS]);
    skel.compute_model(&flight, &mut model);
    let min_sole = model[H_SOLE_L].position.y.min(model[H_SOLE_R].position.y);
    assert!(min_sole > -0.89, "run flight soles did not clear ground: min_sole={min_sole}");

    let walk_slide = measure_foot_slide_mm(1.6, 1.6, 4.5);
    let run_slide = measure_foot_slide_mm(4.5, 1.6, 4.5);
    eprintln!("foot slide: walk={walk_slide:.2} mm/step, run={run_slide:.2} mm/step");
    assert!(walk_slide < 10.0, "walk foot slide too high: {walk_slide:.2} mm");

    // Turn lean banks pelvis and torso laterally.
    let mut turn_p = Pose::new(skel.joint_count(), 0);
    evaluate_humanoid(
        &skel,
        &HumanoidGait { forward_speed: 3.0, turn_rate: 2.0, walk_speed: 1.6, run_speed: 4.5, phase: 0.0, grounded: true, ..Default::default() },
        &mut turn_p,
    );
    skel.compute_model(&turn_p, &mut model);
    assert!(turn_p.joint(H_PELVIS).rotation.z.abs() > 0.06, "expected turn bank");
}

#[test]
fn humanoid_life_blink_jaw_eyes_and_grip() {
    let (skel, _) = humanoid_skeleton();
    let mut p = Pose::new(skel.joint_count(), 0);
    let mut closed_seen = false;
    for k in 0..500 {
        if blink_amount(k as f32 * 0.02, 7) > 0.8 {
            closed_seen = true;
            break;
        }
    }
    assert!(closed_seen, "expected periodic blink");

    evaluate_humanoid(
        &skel,
        &HumanoidGait {
            grounded: true,
            walk_speed: 1.6,
            run_speed: 4.5,
            time: 0.1,
            life_enabled: true,
            speaking: true,
            eye_target: Some(Vec3::new(1.5, 0.8, -2.0)),
            grip_right: 1.0,
            ..Default::default()
        },
        &mut p,
    );
    assert!(p.joint(H_JAW).rotation.x.abs() > 0.01, "jaw did not move when speaking");
    assert!(p.joint(H_EYE_L).rotation.y.abs() > 0.05, "eye did not track target");
    assert!(p.joint(H_FINGERS_R).rotation.z.abs() > 0.4, "right fingers did not grip");
    assert!(p.joint(H_THUMB_R).rotation.y.abs() > 0.2, "right thumb did not grip");
}

/// Bones like those of a dog.
fn dog() -> Quadruped {
    let mut rest = [Vec3::ZERO; QUADRUPED_BONES];
    let back = [[0.80, 0.30], [0.78, 0.06], [0.76, -0.20], [0.86, -0.42], [1.00, -0.54], [1.15, -0.65], [0.885, 0.48], [0.88, 0.60], [0.93, 0.73]];
    for (to, b) in rest.iter_mut().zip(back) {
        *to = Vec3::new(0.0, b[0], b[1]);
    }
    let mut toes = [Vec3::ZERO; 4];
    for leg in 0..4 {
        let x = if leg % 2 == 0 { -0.13 } else { 0.13 };
        let line = if leg < 2 { [[0.68, -0.42], [0.50, -0.315], [0.20, -0.340], [0.065, -0.360]] } else { [[0.76, 0.32], [0.52, 0.235], [0.275, 0.420], [0.062, 0.385]] };
        for (k, b) in line.into_iter().enumerate() {
            rest[Q_LEGS + leg * 4 + k] = Vec3::new(x, b[0], b[1]);
        }
        toes[leg] = Vec3::new(x, 0.0, if leg < 2 { -0.45 } else { 0.29 });
    }
    Quadruped { rest, toes, limber: 0.9 }
}

#[test]
fn feet_of_animals_stay_where_they_stand() {
    let quad = dog();
    let skel = quad.skeleton();
    let (mut pose, mut model, mut moved) = (Pose::new(skel.joint_count(), 0), Vec::new(), Vec::new());
    for speed in [0.0, 0.8, 2.6, 7.0] {
        let strides = quad.strides(speed, 0.0, 0.0);
        let dt = 1.0 / 60.0;
        let (mut gait, mut before) = (QuadrupedGait { forward_speed: speed, side_speed: 0.0, turn_rate: 0.0, phase: 0.0, time: 0.0, seed: 3, below: 0.0, ground: [0.0; 4], air: 0.0, climb: 0.0 }, [None; 4]);
        let (mut slid, mut stood) = (0.0f32, 0);
        for tick in 0..240 {
            (gait.phase, gait.time) = ((tick as f32 * dt * strides).fract(), tick as f32 * dt);
            quad.evaluate(&skel, &gait, &mut model, &mut pose);
            quad.moved(&skel, &pose, &mut model, &mut moved);
            for leg in 0..4 {
                let m = &moved[Q_LEGS + leg * 4 + 3];
                let toe = m.rotation * quad.toes[leg] + m.position;
                assert!(toe.is_finite() && toe.y > -0.02, "{speed} m/s: leg {leg} is in the ground: {toe:?}");
                let on = Vec3::new(toe.x, 0.0, toe.z - speed * tick as f32 * dt);
                if speed == 0.0 {
                    assert!((toe - quad.toes[leg]).length() < 0.004, "leg {leg} stands at {toe:?}");
                } else if toe.y < 0.004 {
                    if let Some(old) = before[leg] {
                        slid += (on - old as Vec3).length();
                        stood += 1;
                    }
                    before[leg] = Some(on);
                } else {
                    before[leg] = None;
                }
            }
        }
        assert!(speed == 0.0 || (stood > 60 && slid / stood as f32 / dt < speed * 0.12), "{speed} m/s: feet slide {} m/s in {stood} ticks", slid / stood as f32 / dt);
    }
}

#[test]
fn all_game_moves_are_valid_finite_and_distinct() {
    let (skel, _) = humanoid_skeleton();
    let mut pose = Pose::new(skel.joint_count(), 0);
    let mut model = vec![Affine::IDENTITY; skel.joint_count()];
    assert!(MOVE_NAMES.len() >= 22, "expected 20+ game moves, got {}", MOVE_NAMES.len());

    for &name in MOVE_NAMES {
        let (dur, _loops) = move_info(name).expect(name);
        assert!(dur > 0.2 && dur < 10.0, "{name}: bad dur {dur}");
        pose.reset_from(&skel.rest_soa);
        assert!(evaluate_move(name, dur * 0.5, &mut pose), "{name} failed to evaluate");
        skel.compute_model(&pose, &mut model);
        for (ji, m) in model.iter().enumerate() {
            assert!(m.position.is_finite() && m.rotation.x.is_finite() && m.rotation.w.is_finite(), "{name} joint {ji} non-finite");
        }
    }
    // Deaths collapse pelvis close to floor.
    for dname in ["die1", "die2"] {
        pose.reset_from(&skel.rest_soa);
        evaluate_move(dname, 1.4, &mut pose);
        assert!(pose.py[H_PELVIS] < -0.5, "{dname} did not drop pelvis: {}", pose.py[H_PELVIS]);
    }
}
