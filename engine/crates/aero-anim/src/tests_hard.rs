use super::*;
use aero_jobs::Pool;
use aero_math::{sin, Affine, Mat4, Quat, Vec2, Vec3, TAU};

fn humanoid(count: usize, scale_y: f32) -> Skeleton {
    let mut joints = Vec::with_capacity(count);
    for i in 0..count {
        joints.push(JointDesc {
            name: format!("bone_{i}"),
            parent: if i == 0 { NO_PARENT } else { (i - 1) as u32 },
            bind_local: Affine::at(if i == 0 { Vec3::new(0.0, scale_y, 0.0) } else { Vec3::new(0.0, 0.1 * scale_y, 0.0) }),
        });
    }
    Skeleton::new(&joints, vec!["blink".into(), "smile".into()]).unwrap()
}

#[test]
fn half_moving_clip_hits_high_compression_ratio() {
    let skel = humanoid(60, 1.0);
    let frames = 61;
    let dur = 1.0f32;
    let mut tracks = Vec::new();
    for j in 0..60 {
        let mut times = Vec::with_capacity(frames);
        let mut pos = Vec::with_capacity(frames);
        let mut rot = Vec::with_capacity(frames);
        let moving = j < 30 && j % 2 == 0;
        for f in 0..frames {
            let t = dur * f as f32 / (frames - 1) as f32;
            times.push(t);
            let a = if moving { sin(t * TAU) * 0.25 } else { 0.0 };
            pos.push(skel.bind_local[j].position);
            rot.push(Quat::from_axis_angle(Vec3::Z, a));
        }
        tracks.push(JointTrack {
            joint: j as u32,
            translation: Vec3Track { times: times.clone(), values: pos },
            rotation: QuatTrack { times, values: rot },
            scale: Vec3Track { times: vec![], values: vec![] },
        });
    }
    let clip = Clip::new("half", dur, 60, 2, tracks, vec![], vec![], None).unwrap();
    let comp = CompressedClip::compress(&clip, &skel, 2.0).unwrap();
    assert!(comp.stats.max_skin_error_mm <= 2.0, "err={}", comp.stats.max_skin_error_mm);
    assert!(comp.stats.ratio >= 10.0, "ratio={:.2}x comp={} raw={}", comp.stats.ratio, comp.stats.compressed_bytes, comp.stats.raw_bytes);
}

#[test]
fn linear_track_compresses_without_keyframes() {
    let skel = humanoid(4, 1.0);
    let mut times = Vec::new();
    let mut pos = Vec::new();
    for f in 0..61 {
        let t = f as f32 / 60.0;
        times.push(t);
        pos.push(Vec3::new(t * 2.0, 1.0, 0.0));
    }
    let tr = JointTrack {
        joint: 0,
        translation: Vec3Track { times, values: pos },
        rotation: QuatTrack { times: vec![], values: vec![] },
        scale: Vec3Track { times: vec![], values: vec![] },
    };
    let clip = Clip::new("lin", 1.0, 4, 2, vec![tr], vec![], vec![], None).unwrap();
    let comp = CompressedClip::compress(&clip, &skel, 1.0).unwrap();
    assert!(comp.stats.compressed_bytes < 40, "bytes={}", comp.stats.compressed_bytes);
}

#[test]
fn spring_bone_capsule_and_plane_colliders() {
    let skel = humanoid(4, 1.0);
    let mut pose = skel.rest_soa.clone();
    let mut scratch = vec![Affine::IDENTITY; 4];
    let mut sb = SpringBoneChain::new(&skel, vec![0, 1, 2, 3], 1.0, 0.1);
    let cap = CapsuleCollider { a: Vec3::new(0.0, 1.1, 0.0), b: Vec3::new(0.0, 1.5, 0.0), radius: 0.3 };
    let plane = PlaneCollider { point: Vec3::new(0.0, 1.05, 0.0), normal: Vec3::Y };
    for _ in 0..60 {
        sb.step_all(&skel, &mut pose, 1.0 / 60.0, Vec3::ZERO, &[], &[cap], &[plane], &mut scratch);
    }
    for &p in &sb.positions[1..] {
        assert!(p.y >= 1.04, "particle pierced plane: {:?}", p);
    }
}

#[test]
fn retargeting_scales_proportions_and_maps_names() {
    let src = humanoid(4, 1.0);
    let dst_joints = [
        JointDesc { name: "hips".into(), parent: NO_PARENT, bind_local: Affine::at(Vec3::new(0.0, 2.0, 0.0)) },
        JointDesc { name: "spine".into(), parent: 0, bind_local: Affine::at(Vec3::new(0.0, 0.5, 0.0)) },
    ];
    let dst = Skeleton::new(&dst_joints, vec![]).unwrap();
    let map = RetargetMap::from_names(&src, &dst, &[("bone_0", "hips"), ("bone_1", "spine")], "bone_0", "hips");
    assert!((map.height_scale - 2.0).abs() < 1e-4);
    let mut src_pose = src.rest_soa.clone();
    src_pose.py[0] = 1.5; // +0.5m jump -> +1.0m on 2x skeleton.
    let q = Quat::from_axis_angle(Vec3::Z, 0.5);
    src_pose.rx[1] = q.x; src_pose.ry[1] = q.y; src_pose.rz[1] = q.z; src_pose.rw[1] = q.w;
    let mut dst_pose = dst.rest_soa.clone();
    map.retarget(&src, &dst, &src_pose, &mut dst_pose, &mut vec![Affine::IDENTITY; 4], &mut vec![Affine::IDENTITY; 2]);
    assert!((dst_pose.py[0] - 3.0).abs() < 1e-4, "py={}", dst_pose.py[0]);
    assert!(dst_pose.joint(1).rotation.dot(q).abs() > 0.999);
}

#[test]
fn additive_authoring_roundtrip_and_morph_curves() {
    let skel = humanoid(3, 1.0);
    let mut authored = skel.rest_soa.clone();
    authored.py[1] += 0.25;
    let q = Quat::from_axis_angle(Vec3::X, 0.4);
    authored.rx[1] = q.x; authored.ry[1] = q.y; authored.rz[1] = q.z; authored.rw[1] = q.w;
    let mut clip = Clip::from_rest("auth", &skel);
    clip.tracks[1].translation.values[0].y += 0.25;
    clip.tracks[1].rotation.values[0] = q;
    let add_clip = extract_additive_clip(&clip, &skel.rest_soa, &skel).unwrap();
    let mut sampled = Pose::new(3, 2);
    let mut out = Pose::new(3, 2);
    add_clip.sample_into(&skel.rest_soa, 0.0, false, false, &mut sampled);
    blend_additive(&skel.rest_soa, &sampled, &skel.rest_soa, None, 1.0, &mut out);
    assert!((out.py[1] - authored.py[1]).abs() < 1e-5);
    assert!(out.joint(1).rotation.dot(q).abs() > 0.999);

    let set = MorphCurveSet {
        curves: vec![MorphCurve {
            morph_index: 0,
            keys: vec![
                MorphKey { time: 0.0, value: 0.0, in_tangent: 0.0, out_tangent: 2.0 },
                MorphKey { time: 1.0, value: 1.0, in_tangent: 0.0, out_tangent: 0.0 },
            ],
        }],
    };
    set.apply(0.5, 1.0, &mut out);
    assert!(out.morphs[0] > 0.5 && out.morphs[0] <= 1.0);
}

#[test]
fn all_easings_hit_endpoints() {
    let curves = [
        Easing::Linear, Easing::Step,
        Easing::QuadIn, Easing::QuadOut, Easing::QuadInOut,
        Easing::CubicIn, Easing::CubicOut, Easing::CubicInOut,
        Easing::QuartIn, Easing::QuartOut, Easing::QuartInOut,
        Easing::QuintIn, Easing::QuintOut, Easing::QuintInOut,
        Easing::SineIn, Easing::SineOut, Easing::SineInOut,
        Easing::ExpoIn, Easing::ExpoOut, Easing::ExpoInOut,
        Easing::CircIn, Easing::CircOut, Easing::CircInOut,
        Easing::BackIn, Easing::BackOut, Easing::BackInOut,
        Easing::ElasticIn, Easing::ElasticOut, Easing::ElasticInOut,
        Easing::BounceIn, Easing::BounceOut, Easing::BounceInOut,
        Easing::CubicBezier(0.25, 0.1, 0.25, 1.0),
    ];
    for c in curves {
        assert!(c.eval(0.0).abs() < 1e-3, "{c:?} at 0");
        assert!((c.eval(1.0) - 1.0).abs() < 1e-3, "{c:?} at 1");
    }
}

#[test]
fn blend_three_normalization_and_hemisphere_flip() {
    let skel = humanoid(8, 1.0);
    let a = skel.rest_soa.clone();
    let mut b = skel.rest_soa.clone();
    b.rx[0] = 0.0; b.ry[0] = 0.0; b.rz[0] = 0.0; b.rw[0] = -1.0; // Antipodal identity.
    b.px[0] = 10.0;
    let mut out = Pose::new(8, 2);
    blend_three(&a, &b, &a, 1.0, 2.0, 1.0, &mut out);
    assert!((out.px[0] - 5.0).abs() < 1e-4);
    assert!(out.joint(0).rotation.w.abs() > 0.999);
}

#[test]
fn blend_space_2d_hull_and_outside_fallback() {
    let bs = BlendSpace2D::new(vec![
        (Vec2::new(0.0, 0.0), 0), (Vec2::new(1.0, 0.0), 1),
        (Vec2::new(1.0, 1.0), 2), (Vec2::new(0.0, 1.0), 3),
    ]).unwrap();
    let inside = bs.weights(Vec2::new(0.5, 0.5));
    let sum_in: f32 = inside.iter().map(|x| x.1).sum();
    assert!((sum_in - 1.0).abs() < 1e-4);
    let outside = bs.weights(Vec2::new(5.0, 5.0));
    assert!((outside.iter().map(|x| x.1).sum::<f32>() - 1.0).abs() < 1e-4);
    assert_eq!(outside[0].0, 2);
}

#[test]
fn sync_group_wraps_phase_deterministically() {
    let mut sg = SyncGroup::default();
    sg.advance(0.5, 2.0);
    assert!((sg.phase - 0.25).abs() < 1e-5);
    assert!((sg.clip_time(4.0) - 1.0).abs() < 1e-5);
    sg.advance(2.0, 2.0);
    assert!((sg.phase - 0.25).abs() < 1e-5);
}

#[test]
fn skin_matrices_match_model_times_inv_bind() {
    let skel = humanoid(5, 1.0);
    let mut pose = skel.rest_soa.clone();
    pose.px[0] = 2.0;
    let q = Quat::from_axis_angle(Vec3::Y, 0.7);
    pose.rx[2] = q.x; pose.ry[2] = q.y; pose.rz[2] = q.z; pose.rw[2] = q.w;
    let mut model = vec![Mat4::IDENTITY; 5];
    let mut skin = vec![Mat4::IDENTITY; 5];
    skel.compute_skinning(&pose, &mut model, &mut skin);
    for j in 0..5 {
        let want = model[j] * skel.inverse_bind[j];
        let (sa, wa) = (skin[j].to_array(), want.to_array());
        for k in 0..16 { assert!((sa[k] - wa[k]).abs() < 1e-4); }
    }
}

#[test]
fn parallel_batch_eval_matches_single_thread() {
    let skel = humanoid(16, 1.0);
    let mut c = CompressedClip::compress(&Clip::from_rest("r", &skel), &skel, 2.0).unwrap();
    c.build_fast_soa(30.0);
    let jobs: Vec<BlendJob3> = (0..32).map(|i| BlendJob3 {
        clip_a: 0, clip_b: 0, clip_c: 0,
        time_a: 0.0, time_b: 0.0, time_c: 0.0,
        weight_a: 0.3, weight_b: 0.3, weight_c: 0.4 + (i as f32 * 0.01),
    }).collect();
    let (mut o1, mut o6) = (vec![Pose::new(16, 2); 32], vec![Pose::new(16, 2); 32]);
    let (mut s1, mut s6) = (vec![Pose::new(16, 2); 96], vec![Pose::new(16, 2); 96]);
    evaluate_blended_batch(&Pool::new(1), &[c.clone()], &jobs, &mut o1, &mut s1).unwrap();
    evaluate_blended_batch(&Pool::new(6), &[c], &jobs, &mut o6, &mut s6).unwrap();
    for i in 0..32 {
        assert_eq!(o1[i].px, o6[i].px);
        assert_eq!(o1[i].rw, o6[i].rw);
    }
}

#[test]
fn graph_rejects_cycles_and_bad_types() {
    let skel = humanoid(4, 1.0);
    let bad = GraphDesc {
        params: vec![ParamDesc { name: "b".into(), default: ParamValue::Bool(false) }],
        layers: vec![LayerDesc {
            name: "base".into(), default_state: 0, weight: 1.0, additive: false, mask_root: None,
            states: vec![StateDesc { name: "s0".into(), kind: StateKind::Clip(0), speed: 1.0, looping: true }],
            transitions: vec![TransitionDesc {
                from: 0, to: 0, duration: 0.1, inertial: false, priority: 0,
                interruption: InterruptionRule::None, can_transition_to_self: false,
                conditions: vec![Condition::Param { index: 0, op: CompareOp::Eq, value: ParamValue::Int(1) }],
            }],
        }],
        sub_graphs: vec![],
    };
    assert!(CompiledGraph::compile(&bad, 1, &skel).is_err());
}

#[test]
fn graph_trigger_consumes_and_subgraph_runs() {
    let skel = humanoid(4, 1.0);
    let c0 = CompressedClip::compress(&Clip::from_rest("i", &skel), &skel, 2.0).unwrap();
    let sub = GraphDesc {
        params: vec![],
        layers: vec![LayerDesc {
            name: "sub".into(), default_state: 0, weight: 1.0, additive: false, mask_root: None,
            states: vec![StateDesc { name: "a".into(), kind: StateKind::Clip(0), speed: 1.0, looping: true }],
            transitions: vec![],
        }],
        sub_graphs: vec![],
    };
    let root = GraphDesc {
        params: vec![ParamDesc { name: "fire".into(), default: ParamValue::Trigger(false) }],
        layers: vec![LayerDesc {
            name: "base".into(), default_state: 0, weight: 1.0, additive: false, mask_root: None,
            states: vec![
                StateDesc { name: "idle".into(), kind: StateKind::Clip(0), speed: 1.0, looping: true },
                StateDesc { name: "sg".into(), kind: StateKind::SubGraph(0), speed: 1.0, looping: true },
            ],
            transitions: vec![TransitionDesc {
                from: 0, to: 1, duration: 0.0, inertial: false, priority: 1,
                interruption: InterruptionRule::None, can_transition_to_self: false,
                conditions: vec![Condition::Param { index: 0, op: CompareOp::Eq, value: ParamValue::Trigger(true) }],
            }],
        }],
        sub_graphs: vec![sub],
    };
    let compiled = CompiledGraph::compile(&root, 1, &skel).unwrap();
    let mut inst = GraphInstance::new(&compiled, &skel);
    inst.fire_trigger(0);
    let mut out = Pose::new(4, 2);
    inst.update(&compiled, &[c0], &skel.rest_soa, 0.016, &mut out);
    assert_eq!(inst.current_state(0), Some(1));
    assert_eq!(inst.params[0], ParamValue::Trigger(false));
}

#[test]
fn fabrik_unreachable_clamps_straight_toward_target() {
    let skel = humanoid(4, 1.0);
    let mut pose = skel.rest_soa.clone();
    let mut scr = vec![Affine::IDENTITY; 4];
    solve_fabrik(&skel, &mut pose, &[0, 1, 2, 3], Vec3::new(100.0, 1.0, 0.0), 0.01, 10, &mut scr);
    skel.compute_model(&pose, &mut scr);
    // Three 0.1 m segments with the root at (0, 1, 0).
    for (i, joint) in scr.iter().enumerate() {
        assert!(joint.position.distance(Vec3::new(i as f32 * 0.1, 1.0, 0.0)) < 1e-5);
    }
}

#[test]
fn look_at_clamps_to_yaw_limit() {
    let skel = humanoid(2, 1.0);
    let mut pose = skel.rest_soa.clone();
    let mut scr = vec![Affine::IDENTITY; 2];
    solve_look_at(&skel, &mut pose, 1, -Vec3::Z, Vec3::new(0.0, 1.1, 10.0), 0.4, 0.2, 1.0, &mut scr);
    let fwd = pose.joint(1).rotation * -Vec3::Z;
    let yaw = aero_math::atan2(fwd.x, -fwd.z).abs();
    assert!(yaw <= 0.45, "yaw={yaw}");
}

#[test]
fn morph_track_samples_and_compresses() {
    let skel = humanoid(2, 1.0);
    let mut times = Vec::new();
    let mut vals = Vec::new();
    for f in 0..21 { let t = f as f32 / 20.0; times.push(t); vals.push(t); }
    let clip = Clip::new(
        "m", 1.0, 2, 2, vec![], vec![(1, ScalarTrack { times, values: vals })], vec![], None,
    ).unwrap();
    let comp = CompressedClip::compress(&clip, &skel, 2.0).unwrap();
    let mut p = Pose::new(2, 2);
    comp.sample_into(0.5, false, &mut p);
    assert!((p.morphs[1] - 0.5).abs() < 0.02);
}

#[test]
fn root_motion_non_looping_clamps_to_duration() {
    let tr = JointTrack {
        joint: 0,
        translation: Vec3Track { times: vec![0.0, 1.0], values: vec![Vec3::ZERO, Vec3::new(3.0, 0.0, 0.0)] },
        rotation: QuatTrack { times: vec![], values: vec![] },
        scale: Vec3Track { times: vec![], values: vec![] },
    };
    let clip = Clip::new("mv", 1.0, 1, 0, vec![tr], vec![], vec![], Some(0)).unwrap();
    let rm = clip.extract_root_motion(0.5, 5.0, false);
    assert!((rm.delta_position - Vec3::new(1.5, 0.0, 0.0)).length() < 1e-4);
}

#[test]
fn clip_events_reverse_wrap_and_span_full_loop() {
    let evs = vec![
        ClipEvent { time: 0.2, name: "a".into(), payload: 0.0 },
        ClipEvent { time: 0.8, name: "b".into(), payload: 1.0 },
    ];
    let clip = Clip::new("ev", 1.0, 1, 0, vec![], vec![], evs, None).unwrap();
    let mut out = Vec::new();
    clip.collect_events(0.1, -0.3, true, &mut out);
    assert_eq!(out, vec![1]); // Crosses only 0.8 in the previous cycle.
    out.clear();
    clip.collect_events(0.3, -0.3, true, &mut out);
    assert_eq!(out, vec![0, 1]);
    out.clear();
    clip.collect_events(0.0, 2.5, true, &mut out);
    assert_eq!(out, vec![0, 1]);
}

#[test]
fn sprite_anim_once_and_loop_exact() {
    let frames = vec![
        SpriteFrame { uv_min: Vec2::ZERO, uv_max: Vec2::ONE, pivot: Vec2::ZERO, duration: 0.2 },
        SpriteFrame { uv_min: Vec2::ZERO, uv_max: Vec2::ONE, pivot: Vec2::ZERO, duration: 0.3 },
    ];
    let once = SpriteAnim::new("o", frames.clone(), SpriteLoop::Once);
    assert_eq!(once.sample(9.0).unwrap().0, 1);
    assert_eq!(once.sample(-1.0).unwrap().0, 0);
    let lp = SpriteAnim::new("l", frames, SpriteLoop::Loop);
    assert_eq!(lp.sample(0.6).unwrap().0, 0);
}

#[test]
fn anim2d_multi_bone_blend_skinning() {
    let skel = Skeleton2D::new(
        vec![u32::MAX, 0],
        vec![Transform2D::default(), Transform2D { pos: Vec2::new(2.0, 0.0), angle: 0.0, scale: Vec2::ONE }],
    );
    let mesh = SkinnedMesh2D {
        vertices: vec![SkinVertex2D { bind_pos: Vec2::new(2.0, 0.0), joints: [0, 1, 0, 0], weights: [0.5, 0.5, 0.0, 0.0] }],
        indices: vec![],
    };
    let mut locals = skel.bind_local.clone();
    locals[1].pos = Vec2::new(4.0, 0.0);
    let mut model = vec![Transform2D::default(); 2];
    skel.compute_model(&locals, &mut model);
    let mut out = [Vec2::ZERO];
    mesh.skin_into(&skel, &model, &mut out);
    assert!((out[0].x - 3.0).abs() < 1e-4);
}

#[test]
fn timeline_speed_negative_and_quat_slerp() {
    let tl = Timeline {
        name: "rev".into(), duration: 2.0, loop_mode: LoopMode::Repeat, speed: -1.0,
        tracks: vec![PropertyTrack {
            name: "q".into(),
            keys: vec![
                TimelineKey { time: 0.0, value: PropValue::Quat(Quat::IDENTITY), easing: Easing::Linear },
                TimelineKey { time: 2.0, value: PropValue::Quat(Quat::from_axis_angle(Vec3::Y, 1.0)), easing: Easing::Linear },
            ],
        }],
        markers: vec![], nested: vec![],
    };
    let mut props = Vec::new();
    tl.evaluate(1.0, &mut props); // folds to 1.0
    if let PropValue::Quat(q) = props[0].1 {
        assert!(q.dot(Quat::from_axis_angle(Vec3::Y, 0.5)).abs() > 0.9999);
    } else {
        panic!("expected quat");
    }
}

#[test]
fn active_ragdoll_pd_resists_velocity_and_tracks_angle() {
    let skel = humanoid(2, 1.0);
    let mut tgt = skel.rest_soa.clone();
    let q = Quat::from_axis_angle(Vec3::Z, 0.5);
    tgt.rx[0] = q.x; tgt.ry[0] = q.y; tgt.rz[0] = q.z; tgt.rw[0] = q.w;
    let mut torque = [Vec3::ZERO; 2];
    compute_active_ragdoll_targets(&tgt, &[Quat::IDENTITY, Quat::IDENTITY], &[Vec3::ZERO, Vec3::ZERO], 10.0, 2.0, &mut torque);
    assert!((torque[0].z - 5.0).abs() < 1e-3);
    compute_active_ragdoll_targets(&tgt, &[q, Quat::IDENTITY], &[Vec3::Z * 2.0, Vec3::ZERO], 10.0, 2.0, &mut torque);
    assert!((torque[0].z + 4.0).abs() < 1e-3);
}

#[test]
fn cached_pose_reuse_restores_constant_and_untracked_morphs() {
    let s = humanoid(2, 1.0);
    let track = ScalarTrack { times: vec![0.0], values: vec![0.75] };
    let raw = Clip::new("blink", 1.0, 2, 2, vec![], vec![(0, track)], vec![], None).unwrap();
    let mut clip = CompressedClip::compress(&raw, &s, 1.0).unwrap();
    let mut pose = s.rest_soa.clone();
    for hz in [60.0, f32::NAN, f32::MAX] {
        clip.build_fast_soa(hz);
        pose.morphs.fill(-1.0);
        clip.sample_into(0.5, false, &mut pose);
        assert_eq!(pose.morphs, [0.75, 0.0]);
    }
}

#[test]
fn batch_rejects_short_scratch_before_dispatch() {
    let s = humanoid(1, 1.0);
    let clip = CompressedClip::compress(&Clip::from_rest("rest", &s), &s, 2.0).unwrap();
    let job = BlendJob3 {
        clip_a: 0, clip_b: 0, clip_c: 0, time_a: 0.0, time_b: 0.0, time_c: 0.0,
        weight_a: 1.0, weight_b: 0.0, weight_c: 0.0,
    };
    let result = evaluate_blended_batch(&Pool::new(2), &[clip], &[job], &mut [s.rest_soa], &mut []);
    assert!(result.is_err());
}

#[test]
fn clip_rejects_bad_input_before_sampling() {
    assert!(Clip::new("huge", 1.0, usize::MAX, 0, vec![], vec![], vec![], None).is_err());
    let bad = ScalarTrack { times: vec![0.0], values: vec![f32::NAN] };
    assert!(Clip::new("bad", 1.0, 1, 1, vec![], vec![(0, bad)], vec![], None).is_err());
}

#[test]
fn root_motion_handles_more_than_sixteen_cycles_in_both_directions() {
    let track = JointTrack {
        joint: 0,
        translation: Vec3Track { times: vec![], values: vec![] },
        rotation: QuatTrack {
            times: vec![0.0, 1.0],
            values: vec![Quat::IDENTITY, Quat::from_axis_angle(Vec3::Y, 0.05)],
        },
        scale: Vec3Track { times: vec![], values: vec![] },
    };
    let clip = Clip::new("spin", 1.0, 1, 0, vec![track], vec![], vec![], Some(0)).unwrap();
    for t in [-50.0, 50.0] {
        let delta = clip.extract_root_motion(0.0, t, true);
        let expected = Quat::from_axis_angle(Vec3::Y, t * 0.05);
        assert!(expected.dot(delta.delta_rotation).abs() > 0.99999);
    }
}
