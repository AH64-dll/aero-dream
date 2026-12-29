use crate::*;
use aero_math::{Affine, Vec3};

#[test]
fn jump_gathers_the_trailing_leg_and_opens_for_landing() {
    let (skel, _) = humanoid_skeleton();
    let mut pose = skel.rest_soa.clone();
    let mut model = vec![Affine::IDENTITY; skel.joint_count()];
    for (phase, lead, trail) in [(0.25, H_FOOT_L, H_FOOT_R), (0.75, H_FOOT_R, H_FOOT_L)] {
        let mut feet = |climb: f32| {
            let g = HumanoidGait {
                forward_speed: 4.5, walk_speed: 1.6, run_speed: 4.5, phase,
                grounded: false, climb, air_time: (4.5 - climb) / 9.81, ..Default::default()
            };
            evaluate_humanoid(&skel, &g, &mut pose);
            skel.compute_model(&pose, &mut model);
            (model[lead].position, model[trail].position)
        };
        let up = feet(4.5);
        let apex = feet(0.0);
        let down = feet(-4.5);
        assert!(apex.1.z < up.1.z - 0.10);
        assert!(apex.1.y > down.1.y + 0.06);
        assert!(apex.0.y > down.0.y + 0.15);
        assert!(down.0.z < down.1.z);
    }
}

#[test]
fn humanoid_walk_arms_down_knees_bend_back() {
    let (skel, anchors) = humanoid_skeleton();
    let mut pose = Pose::new(skel.joint_count(), 0);
    let mut model = vec![Affine::IDENTITY; skel.joint_count()];
    let mut deltas = Vec::with_capacity(HUMANOID_BONES);

    // Rest pose produces identity bone deltas.
    bone_deltas_from_pose(&skel, &skel.rest_soa, &anchors, &mut model, &mut deltas);
    for d in &deltas {
        assert!(d.position.length() < 1e-5, "rest delta pos {:?}", d.position);
        assert!((d.rotation.w.abs() - 1.0).abs() < 1e-5);
    }

    // Check across a full walking cycle: hands stay below shoulders, knees never bend forward!
    for step in 0..16 {
        let phase = step as f32 / 16.0;
        let g = HumanoidGait {
            forward_speed: 1.6,
            walk_speed: 1.6,
            run_speed: 4.5,
            phase,
            grounded: true,
            time: phase,
            ..Default::default()
        };
        evaluate_humanoid(&skel, &g, &mut pose);
        skel.compute_model(&pose, &mut model);

        assert!(model[H_HAND_L].position.y < model[H_UPPER_ARM_L].position.y, "left arm up at {phase}");
        assert!(model[H_HAND_R].position.y < model[H_UPPER_ARM_R].position.y, "right arm up at {phase}");

        // Knee angle check: local shin relative to thigh must bend foot toward +Z (behind thigh line).
        let shin_local_l = pose.joint(H_SHIN_L).rotation * -Vec3::Y;
        let shin_local_r = pose.joint(H_SHIN_R).rotation * -Vec3::Y;
        assert!(shin_local_l.z >= -1e-4, "left knee hyperextended forward: {shin_local_l:?} at {phase}");
        assert!(shin_local_r.z >= -1e-4, "right knee hyperextended forward: {shin_local_r:?} at {phase}");
        assert!(model[H_FOOT_L].position.y > -1.05 && model[H_FOOT_L].position.y < -0.55);
    }
}

#[test]
fn humanoid_crouch_lowers_pelvis_and_stride_matches() {
    let (skel, _) = humanoid_skeleton();
    let mut stand = Pose::new(skel.joint_count(), 0);
    let mut crouch = Pose::new(skel.joint_count(), 0);
    evaluate_humanoid(
        &skel,
        &HumanoidGait { grounded: true, walk_speed: 1.6, run_speed: 4.5, ..Default::default() },
        &mut stand,
    );
    evaluate_humanoid(
        &skel,
        &HumanoidGait {
            grounded: true,
            crouching: true,
            walk_speed: 1.6,
            run_speed: 4.5,
            ..Default::default()
        },
        &mut crouch,
    );
    assert!(crouch.py[H_PELVIS] < stand.py[H_PELVIS] - 0.18);
    let s_walk = humanoid_stride(1.6, 1.6, 4.5);
    let s_run = humanoid_stride(4.5, 1.6, 4.5);
    assert!(s_run > s_walk && s_walk > 1.0 && s_run < 3.5, "walk={s_walk} run={s_run}");
}

#[test]
fn foot_ik_drops_hips_and_keeps_knee_forward() {
    let (skel, _) = humanoid_skeleton();
    let mut pose = Pose::new(skel.joint_count(), 0);
    let mut scratch = vec![Affine::IDENTITY; skel.joint_count()];
    evaluate_humanoid(
        &skel,
        &HumanoidGait { grounded: true, walk_speed: 1.6, run_speed: 4.5, ..Default::default() },
        &mut pose,
    );
    let pelvis_before = pose.py[H_PELVIS];
    apply_foot_ik_and_hip_drop(
        &skel, &mut pose, H_PELVIS, H_THIGH_L, H_SHIN_L, H_FOOT_L,
        H_THIGH_R, H_SHIN_R, H_FOOT_R, -0.20, 0.05, -Vec3::Z * 0.5, &mut scratch,
    );
    assert!((pose.py[H_PELVIS] - (pelvis_before - 0.20)).abs() < 1e-4);
    skel.compute_model(&pose, &mut scratch);
    let knee_l = scratch[H_SHIN_L].position;
    let hip_l = scratch[H_THIGH_L].position;
    let foot_l = scratch[H_FOOT_L].position;
    let mid_z = (hip_l.z + foot_l.z) * 0.5;
    assert!(knee_l.z <= mid_z + 1e-3, "knee bent backward: knee={knee_l:?} mid_z={mid_z}");
}

#[test]
fn auto_clips_look_at_and_joint_chain() {
    let names = ["Hero_Idle", "Walk_Fwd", "Sprint", "Strafe_Left", "Jump_Start", "Land_Soft", "Crouch_Idle"];
    let c = match_locomotion_clips(&names);
    assert_eq!(c.idle, Some(0));
    assert_eq!(c.walk, Some(1));
    assert_eq!(c.run, Some(2));
    assert_eq!(c.strafe_left, Some(3));
    assert_eq!(c.jump, Some(4));
    assert_eq!(c.land, Some(5));
    assert_eq!(c.crouch, Some(6));

    let (skel, _) = humanoid_skeleton();
    assert_eq!(find_joint_chain(&skel, "upper_arm_r", 4), vec![H_UPPER_ARM_R, H_FOREARM_R, H_HAND_R, H_FINGERS_R]);
    assert_eq!(find_joint_by_name(&skel, "HAND_R"), Some(H_HAND_R));

    let mut pose = skel.rest_soa.clone();
    let mut scratch = vec![Affine::IDENTITY; skel.joint_count()];
    apply_look_at_chain(
        &skel, &mut pose, H_HEAD, Some(H_TORSO), Vec3::new(3.0, 1.0, -2.0), 1.0, 0.7, &mut scratch,
    );
    skel.compute_model(&pose, &mut scratch);
    let fwd = scratch[H_HEAD].rotation * -Vec3::Z;
    assert!(fwd.x > 0.1 && fwd.z < 0.0, "head did not turn right: {fwd:?}");
}
