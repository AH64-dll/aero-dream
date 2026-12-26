//! Animation: skeletons, compressed clips in 8-joint SoA batches, blending, graphs, IK, and timelines.
//!
//! ```
//! use aero_anim::{Clip, JointDesc, Pose, Skeleton, NO_PARENT};
//! use aero_math::Affine;
//! let skel = Skeleton::new(&[JointDesc {
//!     name: "root".into(), parent: NO_PARENT, bind_local: Affine::IDENTITY,
//! }], Vec::new()).unwrap();
//! let clip = Clip::from_rest("idle", &skel);
//! let mut pose = Pose::new(skel.joint_count(), 0);
//! clip.sample_into(&skel.rest_soa, 0.0, true, false, &mut pose);
//! assert_eq!(pose.joint_count, 1);
//! ```
pub mod anim2d;
pub mod author;
pub mod blend;
pub mod blend_space;
pub mod character;
pub mod clip;
pub mod compress;
pub mod compress_soa;
pub mod graph;
pub mod ik;
pub mod inertial;
pub mod motion_match;
pub mod moves;
pub mod quadruped;
pub mod retarget;
pub mod skeleton;
pub mod skin;
pub mod timeline;

pub use anim2d::{Skeleton2D, SkinVertex2D, SkinnedMesh2D, SpriteAnim, SpriteFrame, SpriteLoop, Transform2D};
pub use author::{extract_additive_clip, extract_additive_pose, MorphCurve, MorphCurveSet, MorphKey};
pub use blend::{
    blend_additive, blend_masked, blend_three, crossfade, evaluate_blended_batch, BlendJob3, BoneMask,
};
pub use blend_space::{BlendSpace1D, BlendSpace2D, SyncGroup};
pub use character::{
    apply_foot_ik_and_hip_drop, apply_look_at_chain, arm_rot_apose, blink_amount,
    bone_deltas_from_pose, elbow_rot_apose, evaluate_humanoid, find_joint_by_name,
    find_joint_chain, humanoid_skeleton, humanoid_skeleton_from_anchors, humanoid_stride,
    match_locomotion_clips, measure_foot_slide_mm, AutoClips, HumanoidGait, APOSE_ARM_FROM_VERT,
    APOSE_ELBOW_BEND, HUMANOID_BONES, H_EYE_L, H_EYE_R, H_EYELID_L, H_EYELID_R, H_FINGERS_L,
    H_FINGERS_R, H_FOOT_L, H_FOOT_R, H_FOREARM_L, H_FOREARM_R, H_HAIR, H_HAND_L, H_HAND_R,
    H_HEAD, H_JAW, H_PELVIS, H_SHIN_L, H_SHIN_R, H_SOLE_L, H_SOLE_R, H_THIGH_L, H_THIGH_R,
    H_THUMB_L, H_THUMB_R, H_TORSO, H_UPPER_ARM_L, H_UPPER_ARM_R,
};
pub use moves::{evaluate_move, move_info, MOVE_NAMES};
pub use quadruped::{
    evaluate_quadruped, quadruped_bone_deltas, quadruped_gait_kind, quadruped_skeleton,
    quadruped_stride, QuadGaitKind, QuadrupedGait, QUADRUPED_BONES, Q_BL_LOWER, Q_BL_UPPER,
    Q_BR_LOWER, Q_BR_UPPER, Q_CHEST, Q_FL_LOWER, Q_FL_UPPER, Q_FR_LOWER, Q_FR_UPPER, Q_HEAD,
    Q_NECK, Q_PAW_BL, Q_PAW_BR, Q_PAW_FL, Q_PAW_FR, Q_PELVIS, Q_SPINE, Q_TAIL_0, Q_TAIL_1,
};
pub use skin::{make_joint_tube, mesh_signed_volume, skin_positions_dqs, skin_positions_lbs, DualQuat};
pub use clip::{
    Clip, ClipEvent, JointTrack, QuatTrack, RootMotion, ScalarTrack, Vec3Track, wrap_time,
};
pub use compress::{measure_skin_error_mm, CompressedClip, CompressionStats};
pub use graph::{
    CompareOp, CompiledGraph, Condition, GraphDesc, GraphInstance, InterruptionRule, LayerDesc,
    ParamDesc, ParamKind, ParamValue, StateDesc, StateKind, TransitionDesc, ANY_STATE,
};
pub use ik::{
    compute_active_ragdoll_targets, place_feet, solve_ccd, solve_fabrik, solve_hand_target,
    solve_look_at, solve_two_bone_ik, CapsuleCollider, LegChain, PlaneCollider, SphereCollider,
    SpringBoneChain,
};
pub use inertial::InertialBlender;
pub use motion_match::{
    MatchResult, MotionDatabase, MotionFrame, MotionMatcher, TrajectoryPredictor, MAX_FEATURES,
};
pub use retarget::{JointPair, RetargetMap};
pub use skeleton::{AnimError, JointDesc, Pose, Skeleton, MAX_JOINTS, MAX_MORPHS, NO_PARENT, pad8};
pub use timeline::{
    Easing, LoopMode, PropValue, PropertyTrack, SubTimelineClip, Timeline, TimelineKey,
    TimelineMarker,
};

#[cfg(test)]
mod tests_audit;
#[cfg(test)]
mod tests_character;
#[cfg(test)]
mod tests_edge;
#[cfg(test)]
mod tests_hard;
#[cfg(test)]
mod tests_people;

#[cfg(test)]
mod tests {
    use super::*;
    use aero_math::{Affine, Mat4, Quat, Vec2, Vec3};

    fn test_chain(count: usize) -> Skeleton {
        let mut joints = Vec::with_capacity(count);
        for i in 0..count {
            joints.push(JointDesc {
                name: format!("j{i}"),
                parent: if i == 0 { NO_PARENT } else { (i - 1) as u32 },
                bind_local: Affine::at(if i == 0 { Vec3::ZERO } else { Vec3::new(0.0, 0.3, 0.0) }),
            });
        }
        Skeleton::new(&joints, vec!["blink".into()]).unwrap()
    }

    #[test]
    fn skeleton_validates_and_skins() {
        let bad = Skeleton::new(
            &[JointDesc { name: "a".into(), parent: 0, bind_local: Affine::IDENTITY }],
            Vec::new(),
        );
        assert!(bad.is_err());

        let zero_scale = Skeleton::new(
            &[JointDesc {
                name: "a".into(),
                parent: NO_PARENT,
                bind_local: Affine { scale: Vec3::ZERO, ..Affine::IDENTITY },
            }],
            Vec::new(),
        );
        assert!(zero_scale.is_err());

        let joints = [
            JointDesc { name: "root".into(), parent: NO_PARENT, bind_local: Affine::IDENTITY },
            JointDesc { name: "arm".into(), parent: 0, bind_local: Affine::at(Vec3::Y) },
            JointDesc { name: "hand".into(), parent: 1, bind_local: Affine::at(Vec3::X) },
        ];
        let skel = Skeleton::new(&joints, vec!["smile".into()]).unwrap();
        let mut model = vec![Mat4::IDENTITY; 3];
        let mut skin = vec![Mat4::IDENTITY; 3];
        skel.compute_skinning(&skel.rest_soa, &mut model, &mut skin);
        for s in &skin {
            for (i, v) in s.to_array().iter().enumerate() {
                let want = if i % 5 == 0 { 1.0 } else { 0.0 };
                assert!((v - want).abs() < 1e-5);
            }
        }
        let mut pose = skel.rest_soa.clone();
        let rot = Quat::from_axis_angle(Vec3::Z, aero_math::PI * 0.5);
        pose.rx[1] = rot.x;
        pose.ry[1] = rot.y;
        pose.rz[1] = rot.z;
        pose.rw[1] = rot.w;
        let mut m_aff = vec![Affine::IDENTITY; 3];
        skel.compute_model(&pose, &mut m_aff);
        assert!((m_aff[2].position - Vec3::new(0.0, 2.0, 0.0)).length() < 1e-5);
    }

    #[test]
    fn clip_events_and_root_motion() {
        let root_track = JointTrack {
            joint: 0,
            translation: Vec3Track {
                times: vec![0.0, 1.0],
                values: vec![Vec3::ZERO, Vec3::new(0.0, 0.0, -2.0)],
            },
            rotation: QuatTrack {
                times: vec![0.0, 1.0],
                values: vec![Quat::IDENTITY, Quat::from_axis_angle(Vec3::Y, 0.5)],
            },
            scale: Vec3Track { times: vec![], values: vec![] },
        };
        let events = vec![
            ClipEvent { time: 0.75, name: "rstep".into(), payload: 1.0 },
            ClipEvent { time: 0.25, name: "lstep".into(), payload: 0.0 },
        ];
        let clip = Clip::new("walk", 1.0, 1, 0, vec![root_track], vec![], events, Some(0)).unwrap();
        let mut fired = Vec::new();
        clip.collect_events(0.6, 1.3, true, &mut fired);
        assert_eq!(fired, vec![1, 0]);
        fired.clear();
        clip.collect_events(0.3, 0.1, false, &mut fired);
        assert_eq!(fired, vec![0]);
        let rm = clip.extract_root_motion(0.8, 1.2, true);
        assert!((rm.delta_position - Vec3::new(0.0, 0.0, -0.8)).length() < 1e-5);
        assert!(clip.extract_root_motion(f32::NAN, 0.5, true).delta_position == Vec3::ZERO);
    }

    #[test]
    fn compression_respects_mm_bound() {
        let skel = test_chain(10);
        let frames = 61;
        let dur = 1.0f32;
        let mut tracks = Vec::new();
        for j in [0u32, 3, 6] {
            let mut times = Vec::with_capacity(frames);
            let mut rots = Vec::with_capacity(frames);
            let mut pos = Vec::with_capacity(frames);
            for f in 0..frames {
                let t = dur * f as f32 / (frames - 1) as f32;
                times.push(t);
                let a = aero_math::sin(t * aero_math::TAU) * 0.4;
                rots.push(Quat::from_axis_angle(Vec3::Z, a));
                pos.push(skel.bind_local[j as usize].position + Vec3::new(0.0, a * 0.05, 0.0));
            }
            tracks.push(JointTrack {
                joint: j,
                translation: Vec3Track { times: times.clone(), values: pos },
                rotation: QuatTrack { times, values: rots },
                scale: Vec3Track { times: vec![], values: vec![] },
            });
        }
        let clip = Clip::new("swing", dur, 10, 1, tracks, vec![], vec![], None).unwrap();
        let mut comp = CompressedClip::compress(&clip, &skel, 2.0).unwrap();
        assert!(comp.stats.max_skin_error_mm <= 2.0, "err={}", comp.stats.max_skin_error_mm);
        assert!(comp.stats.ratio > 1.5, "ratio={}", comp.stats.ratio);
        comp.build_fast_soa(60.0);
        let mut pose = Pose::new(10, 1);
        comp.sample_into(0.25, true, &mut pose);
        assert!(pose.joint(3).rotation.dot(pose.joint(3).rotation) > 0.99);
    }

    #[test]
    fn blending_masks_inertial_and_spaces() {
        let skel = test_chain(8);
        let mut a = skel.rest_soa.clone();
        let mut b = skel.rest_soa.clone();
        b.px[0] = 2.0;
        b.py[4] = 1.0;
        b.morphs[0] = 1.0;
        let mut out = Pose::new(8, 1);
        crossfade(&a, &b, 0.5, &mut out);
        assert!((out.px[0] - 1.0).abs() < 1e-5 && (out.morphs[0] - 0.5).abs() < 1e-5);

        let mask = BoneMask::from_subtree(&skel, 4, 1.0).unwrap();
        blend_masked(&a, &b, &mask, 1.0, &mut out);
        assert!(out.px[0].abs() < 1e-5 && (out.py[4] - 1.0).abs() < 1e-5);

        blend_additive(&a, &a, &a, None, 1.0, &mut out);
        assert!((out.py[4] - a.py[4]).abs() < 1e-5);

        a.px[0] = 1.0;
        let mut inert = InertialBlender::new(8, 1, 0.1);
        inert.transition(&a, &b);
        let mut target = b.clone();
        inert.update_and_apply(0.0, &mut target);
        assert!((target.px[0] - 1.0).abs() < 1e-4);
        for _ in 0..120 {
            target.reset_from(&b);
            inert.update_and_apply(1.0 / 60.0, &mut target);
        }
        assert!((target.px[0] - 2.0).abs() < 1e-3);

        let bs1 = BlendSpace1D::new(vec![(0.0, 0), (1.0, 1), (2.0, 2)]).unwrap();
        let w1 = bs1.weights(1.25);
        assert_eq!(w1[0].0, 1);
        assert!((w1[0].1 - 0.75).abs() < 1e-5 && (w1[1].1 - 0.25).abs() < 1e-5);

        let bs2 = BlendSpace2D::new(vec![
            (Vec2::new(0.0, 0.0), 0),
            (Vec2::new(1.0, 0.0), 1),
            (Vec2::new(0.0, 1.0), 2),
        ]).unwrap();
        let w2 = bs2.weights(Vec2::new(0.25, 0.25));
        assert!((w2[0].1 + w2[1].1 + w2[2].1 - 1.0).abs() < 1e-5);
    }

    #[test]
    fn state_graph_validates_and_transitions() {
        let skel = test_chain(8);
        let c0 = CompressedClip::compress(&Clip::from_rest("idle", &skel), &skel, 2.0).unwrap();
        let mut run = Clip::from_rest("run", &skel);
        run.tracks[0].translation.values[0] = Vec3::new(0.0, 1.0, 0.0);
        let c1 = CompressedClip::compress(&run, &skel, 2.0).unwrap();
        let desc = GraphDesc {
            params: vec![ParamDesc { name: "speed".into(), default: ParamValue::Float(0.0) }],
            layers: vec![LayerDesc {
                name: "base".into(), default_state: 0, weight: 1.0, additive: false, mask_root: None,
                states: vec![
                    StateDesc { name: "idle".into(), kind: StateKind::Clip(0), speed: 1.0, looping: true },
                    StateDesc { name: "run".into(), kind: StateKind::Clip(1), speed: 1.0, looping: true },
                ],
                transitions: vec![TransitionDesc {
                    from: ANY_STATE, to: 1, duration: 0.1, inertial: true, priority: 1,
                    interruption: InterruptionRule::Both, can_transition_to_self: false,
                    conditions: vec![Condition::Param {
                        index: 0, op: CompareOp::Gt, value: ParamValue::Float(1.0),
                    }],
                }],
            }],
            sub_graphs: Vec::new(),
        };
        let compiled = CompiledGraph::compile(&desc, 2, &skel).unwrap();
        assert!(CompiledGraph::compile(&desc, 1, &skel).is_err());
        let mut inst = GraphInstance::new(&compiled, &skel);
        inst.set_param(0, ParamValue::Float(2.0));
        let mut out = Pose::new(8, 1);
        inst.update(&compiled, &[c0, c1], &skel.rest_soa, 0.016, &mut out);
        assert_eq!(inst.current_state(0), Some(1));
    }

    #[test]
    fn ik_spring_ragdoll_and_motion_matching() {
        let skel = test_chain(4);
        let mut pose = skel.rest_soa.clone();
        let mut scratch = vec![Affine::IDENTITY; 4];
        let target = Vec3::new(0.4, 0.4, 0.0);
        solve_two_bone_ik(&skel, &mut pose, 0, 1, 2, target, Vec3::new(0.0, 0.3, 1.0), &mut scratch);
        skel.compute_model(&pose, &mut scratch);
        assert!((scratch[2].position - target).length() < 0.02, "pos={:?}", scratch[2].position);

        let mut pose2 = skel.rest_soa.clone();
        solve_fabrik(&skel, &mut pose2, &[0, 1, 2, 3], Vec3::new(0.5, 0.5, 0.0), 0.005, 16, &mut scratch);
        skel.compute_model(&pose2, &mut scratch);
        assert!((scratch[3].position - Vec3::new(0.5, 0.5, 0.0)).length() < 0.03);

        let mut sb = SpringBoneChain::new(&skel, vec![0, 1, 2], 4.0, 0.2);
        sb.step(&skel, &mut pose2, 1.0 / 60.0, Vec3::X * 2.0, &[], &mut scratch);
        assert!(sb.positions.iter().all(|p| p.is_finite()));

        let mut torques = vec![Vec3::ZERO; 4];
        let rots = vec![Quat::IDENTITY; 4];
        let vels = vec![Vec3::ZERO; 4];
        compute_active_ragdoll_targets(&pose, &rots, &vels, 10.0, 2.0, &mut torques);
        assert!(torques.iter().all(|t| t.is_finite()));

        let mut frames = Vec::new();
        for i in 0..24 {
            let mut f = [0.0f32; MAX_FEATURES];
            f[0] = i as f32 * 0.5;
            frames.push(MotionFrame { clip_index: 0, time: i as f32 * 0.1, features: f });
        }
        let db = MotionDatabase::new(2, &[1.0, 1.0], frames);
        let m = db.search(&[5.1, 0.0]).unwrap();
        assert_eq!(m.frame_index, 10);
        let mut pred = TrajectoryPredictor::new(5.0, 0.2);
        pred.step(Vec2::new(1.0, 0.0), 0.1);
        assert!(pred.vel.x > 0.0 && pred.pos.x > 0.0);
    }

    #[test]
    fn anim2d_and_timeline_exact() {
        let skel2 = Skeleton2D::new(
            vec![u32::MAX, 0],
            vec![
                Transform2D::default(),
                Transform2D { pos: Vec2::new(1.0, 0.0), angle: 0.0, scale: Vec2::ONE },
            ],
        );
        let mesh = SkinnedMesh2D {
            vertices: vec![SkinVertex2D {
                bind_pos: Vec2::new(2.0, 0.0),
                joints: [1, 0, 0, 0],
                weights: [1.0, 0.0, 0.0, 0.0],
            }],
            indices: vec![],
        };
        let mut locals = skel2.bind_local.clone();
        locals[0].angle = aero_math::PI * 0.5;
        let mut model = vec![Transform2D::default(); 2];
        skel2.compute_model(&locals, &mut model);
        let mut out_v = [Vec2::ZERO];
        mesh.skin_into(&skel2, &model, &mut out_v);
        assert!((out_v[0] - Vec2::new(0.0, 2.0)).length() < 1e-4);

        let tl = Timeline {
            name: "cin".into(), duration: 2.0, loop_mode: LoopMode::PingPong, speed: 1.0,
            tracks: vec![PropertyTrack {
                name: "x".into(),
                keys: vec![
                    TimelineKey {
                        time: 0.0,
                        value: PropValue::Float(0.0),
                        easing: Easing::CubicBezier(0.42, 0.0, 0.58, 1.0),
                    },
                    TimelineKey { time: 2.0, value: PropValue::Float(10.0), easing: Easing::Linear },
                ],
            }],
            markers: vec![TimelineMarker { time: 1.0, name: "mid".into() }],
            nested: vec![],
        };
        let mut props = Vec::new();
        tl.evaluate(1.0, &mut props);
        assert_eq!(props.len(), 1);
        if let PropValue::Float(v) = props[0].1 { assert!((v - 5.0).abs() < 0.1); }
        tl.evaluate(3.0, &mut props);
        if let PropValue::Float(v) = props[0].1 { assert!((v - 5.0).abs() < 0.1); }
        let mut mk = Vec::new();
        tl.collect_markers(0.5, 1.5, &mut mk);
        assert_eq!(mk, vec!["mid"]);
        assert!(Easing::Spring { stiffness: 180.0, damping: 14.0 }.eval(1.0) > 0.7);
    }
}
