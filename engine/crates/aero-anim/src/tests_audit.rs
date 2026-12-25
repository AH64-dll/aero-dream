use super::*;
use aero_jobs::Pool;
use aero_math::{sin, Affine, Mat4, Quat, Vec2, Vec3, TAU};

fn chain(count: usize, step: f32) -> Skeleton {
    let joints: Vec<JointDesc> = (0..count)
        .map(|i| JointDesc {
            name: format!("j{i}"),
            parent: if i == 0 { NO_PARENT } else { (i - 1) as u32 },
            bind_local: Affine::at(if i == 0 { Vec3::ZERO } else { Vec3::new(0.0, step, 0.0) }),
        })
        .collect();
    Skeleton::new(&joints, vec!["blink".into(), "smile".into()]).unwrap()
}

fn swinging_clip(skel: &Skeleton, name: &str, dur: f32, phase: f32) -> Clip {
    let frames = 61usize;
    let mut tracks = Vec::new();
    for j in 0..skel.joint_count() {
        let mut times = Vec::with_capacity(frames);
        let mut pos = Vec::with_capacity(frames);
        let mut rot = Vec::with_capacity(frames);
        for f in 0..frames {
            let t = dur * f as f32 / (frames - 1) as f32;
            times.push(t);
            let a = sin(t / dur * TAU + phase + j as f32 * 0.25) * 0.15;
            pos.push(skel.bind_local[j].position + Vec3::new(0.0, a * 0.01, 0.0));
            rot.push(Quat::from_axis_angle(Vec3::Z, a));
        }
        tracks.push(JointTrack {
            joint: j as u32,
            translation: Vec3Track { times: times.clone(), values: pos },
            rotation: QuatTrack { times, values: rot },
            scale: Vec3Track { times: vec![], values: vec![] },
        });
    }
    let morphs = if skel.morph_count() > 1 {
        vec![(1, ScalarTrack { times: vec![0.0, dur], values: vec![0.2, 0.9] })]
    } else {
        vec![]
    };
    Clip::new(name, dur, skel.joint_count(), skel.morph_count(), tracks, morphs, vec![], None).unwrap()
}

#[test]
fn raw_packed_and_soa_match_endpoints_offgrid_and_wraps() {
    let skel = chain(12, 0.2);
    let raw = swinging_clip(&skel, "walk", 1.0, 0.3);
    let mut comp = CompressedClip::compress(&raw, &skel, 2.0).unwrap();
    comp.build_fast_soa(60.0);
    let mut p_raw = Pose::new(12, 2);
    let mut p_soa = Pose::new(12, 2);
    let mut p_pk = Pose::new(12, 2);
    let mut m_raw = vec![Mat4::IDENTITY; 12];
    let mut m_soa = vec![Mat4::IDENTITY; 12];
    let mut s_raw = vec![Mat4::IDENTITY; 12];
    let mut s_soa = vec![Mat4::IDENTITY; 12];
    for t in [0.0, 0.1234, 0.5, 0.999, 1.0, -0.25, 2.37] {
        // Poison reused poses first so stale morphs or joints are caught.
        p_raw.morphs.fill(-9.0);
        p_soa.morphs.fill(-9.0);
        p_pk.morphs.fill(-9.0);
        raw.sample_into(&skel.rest_soa, t, true, false, &mut p_raw);
        comp.sample_into(t, true, &mut p_soa);
        comp.sample_packed(t, true, &mut p_pk);
        assert_eq!(p_soa.morphs[0], 0.0);
        assert!((p_soa.morphs[1] - p_raw.morphs[1]).abs() < 0.005);
        assert!((p_pk.morphs[1] - p_raw.morphs[1]).abs() < 0.005);
        skel.compute_skinning(&p_raw, &mut m_raw, &mut s_raw);
        skel.compute_skinning(&p_soa, &mut m_soa, &mut s_soa);
        for j in 0..12 {
            let err_mm = m_raw[j].point(Vec3::X * 0.1).xyz().distance(m_soa[j].point(Vec3::X * 0.1).xyz())
                * 1000.0;
            assert!(err_mm <= 2.5, "t={t} j={j} err={err_mm}");
        }
    }
}

#[test]
fn clip_validation_and_endpoint_event_dedup() {
    let dup_m = ScalarTrack { times: vec![0.0], values: vec![0.5] };
    assert!(Clip::new("dup", 1.0, 1, 1, vec![], vec![(0, dup_m.clone()), (0, dup_m)], vec![], None).is_err());
    let past_dur = Vec3Track { times: vec![0.0, 1.5], values: vec![Vec3::ZERO, Vec3::Y] };
    let tr = JointTrack {
        joint: 0, translation: past_dur,
        rotation: QuatTrack { times: vec![], values: vec![] },
        scale: Vec3Track { times: vec![], values: vec![] },
    };
    assert!(Clip::new("over", 1.0, 1, 0, vec![tr], vec![], vec![], None).is_err());
    let evs = vec![
        ClipEvent { time: 0.0, name: "start".into(), payload: 0.0 },
        ClipEvent { time: 1.0, name: "end".into(), payload: 1.0 },
    ];
    let clip = Clip::new("ev", 1.0, 1, 0, vec![], vec![], evs, None).unwrap();
    let mut out = Vec::new();
    clip.collect_events(0.5, 1.5, false, &mut out);
    assert_eq!(out, vec![1]);
    out.clear();
    clip.collect_events(1.2, 1.8, false, &mut out);
    assert!(out.is_empty());
    clip.collect_events(0.5, -0.5, false, &mut out);
    assert_eq!(out, vec![0]);
    out.clear();
    clip.collect_events(-0.2, -0.8, false, &mut out);
    assert!(out.is_empty());
}

#[test]
fn nonuniform_scale_shear_and_deep_chain_compression() {
    let joints = [
        JointDesc {
            name: "root".into(),
            parent: NO_PARENT,
            bind_local: Affine {
                position: Vec3::ZERO,
                rotation: Quat::IDENTITY,
                scale: Vec3::new(2.0, 0.5, 1.0),
            },
        },
        JointDesc {
            name: "child".into(),
            parent: 0,
            bind_local: Affine {
                position: Vec3::new(0.0, 1.0, 0.0),
                rotation: Quat::from_axis_angle(Vec3::Z, 0.7),
                scale: Vec3::ONE,
            },
        },
    ];
    let skel = Skeleton::new(&joints, vec![]).unwrap();
    let mut model = [Mat4::IDENTITY; 2];
    let mut skin = [Mat4::IDENTITY; 2];
    let mut aff = [Affine::IDENTITY; 2];
    skel.compute_skinning(&skel.rest_soa, &mut model, &mut skin);
    skel.compute_model(&skel.rest_soa, &mut aff);
    let p_full = model[1].point(Vec3::X).xyz();
    let p_aff = aff[1].point(Vec3::X);
    assert!(p_full.distance(p_aff) > 0.1, "expected shear difference");
    let raw = swinging_clip(&skel, "shear", 1.0, 0.0);
    assert!(CompressedClip::compress(&raw, &skel, 2.0).is_ok());

    let deep = chain(20, 0.25);
    let deep_raw = swinging_clip(&deep, "deep", 1.0, 0.2);
    let deep_comp = CompressedClip::compress(&deep_raw, &deep, 1.0).unwrap();
    assert!(deep_comp.stats.max_skin_error_mm <= 1.0, "err={}", deep_comp.stats.max_skin_error_mm);
}

#[test]
fn blend_additive_negative_scale_and_blend_three_bad_weights() {
    let skel = chain(8, 0.1);
    let mut base = skel.rest_soa.clone();
    let mut refp = skel.rest_soa.clone();
    let mut add = skel.rest_soa.clone();
    refp.sx[0] = -1.0;
    add.sx[0] = -1.5;
    base.sx[0] = 2.0;
    let mut out = Pose::new(8, 2);
    blend_additive(&base, &add, &refp, None, 1.0, &mut out);
    assert!((out.sx[0] - 3.0).abs() < 1e-4, "sx={}", out.sx[0]);

    let mut b = skel.rest_soa.clone();
    b.px[0] = 4.0;
    blend_three(&skel.rest_soa, &b, &skel.rest_soa, f32::NAN, 1.0, -5.0, &mut out);
    assert!((out.px[0] - 4.0).abs() < 1e-5);
    assert!(out.px.iter().all(|v| v.is_finite()));
}

#[test]
fn blend_space_2d_grid_and_collinear_and_sync_nan() {
    let mut grid = Vec::new();
    for y in 0..3 {
        for x in 0..3 {
            grid.push((Vec2::new(x as f32, y as f32), y * 3 + x));
        }
    }
    let bs = BlendSpace2D::new(grid).unwrap();
    for py in [0.0, 0.3, 0.5, 1.2, 2.0, 3.5] {
        for px in [-0.5, 0.0, 0.4, 1.0, 1.7, 2.0] {
            let w = bs.weights(Vec2::new(px, py));
            let s: f32 = w.iter().map(|x| x.1).sum();
            assert!((s - 1.0).abs() < 1e-3, "sum={s} at ({px},{py})");
            assert!(w.iter().all(|x| x.1 >= 0.0 && x.1.is_finite()));
        }
    }
    let line = BlendSpace2D::new(vec![
        (Vec2::new(0.0, 0.0), 0), (Vec2::new(1.0, 0.0), 1), (Vec2::new(2.0, 0.0), 2),
    ]).unwrap();
    let lw = line.weights(Vec2::new(0.5, 0.2));
    assert!((lw.iter().map(|x| x.1).sum::<f32>() - 1.0).abs() < 1e-4);

    let mut sg = SyncGroup { phase: f32::NAN };
    sg.advance(0.25, 1.0);
    assert!((sg.phase - 0.25).abs() < 1e-5);
}

#[test]
fn parallel_batch_matches_single_on_varied_clips() {
    let skel = chain(16, 0.15);
    let mut c0 = CompressedClip::compress(&swinging_clip(&skel, "a", 1.0, 0.0), &skel, 2.0).unwrap();
    let mut c1 = CompressedClip::compress(&swinging_clip(&skel, "b", 1.2, 1.0), &skel, 2.0).unwrap();
    let mut c2 = CompressedClip::compress(&swinging_clip(&skel, "c", 0.8, 2.0), &skel, 2.0).unwrap();
    c0.build_fast_soa(60.0);
    c1.build_fast_soa(60.0);
    c2.build_fast_soa(60.0);
    let clips = [c0, c1, c2];
    let jobs: Vec<BlendJob3> = (0..40)
        .map(|i| BlendJob3 {
            clip_a: i % 3, clip_b: (i + 1) % 3, clip_c: (i + 2) % 3,
            time_a: i as f32 * 0.07, time_b: i as f32 * 0.11, time_c: i as f32 * 0.03,
            weight_a: 0.2, weight_b: 0.5, weight_c: 0.3,
        })
        .collect();
    let (mut o1, mut o6) = (vec![Pose::new(16, 2); 40], vec![Pose::new(16, 2); 40]);
    let (mut s1, mut s6) = (vec![Pose::new(16, 2); 120], vec![Pose::new(16, 2); 120]);
    evaluate_blended_batch(&Pool::new(1), &clips, &jobs, &mut o1, &mut s1).unwrap();
    evaluate_blended_batch(&Pool::new(6), &clips, &jobs, &mut o6, &mut s6).unwrap();
    for i in 0..40 {
        assert_eq!(o1[i].px, o6[i].px);
        assert_eq!(o1[i].rx, o6[i].rx);
        assert_eq!(o1[i].morphs, o6[i].morphs);
    }
}

#[test]
fn graph_validation_trigger_ne_and_anystate_crossfade() {
    let skel = chain(8, 0.1);
    let c0 = CompressedClip::compress(&Clip::from_rest("idle", &skel), &skel, 2.0).unwrap();
    let mut run = Clip::from_rest("run", &skel);
    run.tracks[0].translation.values[0] = Vec3::new(0.0, 2.0, 0.0);
    let c1 = CompressedClip::compress(&run, &skel, 2.0).unwrap();

    // Reject Trigger Gt and NaN Float default.
    let bad_op = GraphDesc {
        params: vec![ParamDesc { name: "t".into(), default: ParamValue::Trigger(false) }],
        layers: vec![LayerDesc {
            name: "base".into(), default_state: 0, weight: 1.0, additive: false, mask_root: None,
            states: vec![StateDesc { name: "a".into(), kind: StateKind::Clip(0), speed: 1.0, looping: true }],
            transitions: vec![TransitionDesc {
                from: 0, to: 0, duration: 0.1, inertial: false, priority: 0,
                interruption: InterruptionRule::None, can_transition_to_self: false,
                conditions: vec![Condition::Param {
                    index: 0, op: CompareOp::Gt, value: ParamValue::Trigger(true),
                }],
            }],
        }],
        sub_graphs: vec![],
    };
    assert!(CompiledGraph::compile(&bad_op, 2, &skel).is_err());

    let bad_nan = GraphDesc {
        params: vec![ParamDesc { name: "f".into(), default: ParamValue::Float(f32::NAN) }],
        ..bad_op.clone()
    };
    assert!(CompiledGraph::compile(&bad_nan, 2, &skel).is_err());

    // ANY_STATE crossfade must finish instead of restarting forever every tick.
    let desc = GraphDesc {
        params: vec![
            ParamDesc { name: "go".into(), default: ParamValue::Bool(false) },
            ParamDesc { name: "trig".into(), default: ParamValue::Trigger(false) },
        ],
        layers: vec![LayerDesc {
            name: "base".into(), default_state: 0, weight: 1.0, additive: false, mask_root: None,
            states: vec![
                StateDesc { name: "idle".into(), kind: StateKind::Clip(0), speed: 1.0, looping: true },
                StateDesc { name: "run".into(), kind: StateKind::Clip(1), speed: 1.0, looping: true },
            ],
            transitions: vec![
                TransitionDesc {
                    from: ANY_STATE, to: 1, duration: 0.2, inertial: false, priority: 1,
                    interruption: InterruptionRule::Both, can_transition_to_self: false,
                    conditions: vec![Condition::Param {
                        index: 0, op: CompareOp::Eq, value: ParamValue::Bool(true),
                    }],
                },
                TransitionDesc {
                    from: 1, to: 0, duration: 0.0, inertial: false, priority: 2,
                    interruption: InterruptionRule::None, can_transition_to_self: false,
                    conditions: vec![Condition::Param {
                        index: 1, op: CompareOp::Ne, value: ParamValue::Trigger(false),
                    }],
                },
            ],
        }],
        sub_graphs: vec![],
    };
    let compiled = CompiledGraph::compile(&desc, 2, &skel).unwrap();
    let mut inst = GraphInstance::new(&compiled, &skel);
    inst.set_param(0, ParamValue::Bool(true));
    let mut out = Pose::new(8, 2);
    for _ in 0..30 {
        inst.update(&compiled, &[c0.clone(), c1.clone()], &skel.rest_soa, 0.02, &mut out);
    }
    assert_eq!(inst.current_state(0), Some(1));
    assert!((out.py[0] - 2.0).abs() < 1e-4);

    // Trigger Ne(false) must fire only when true, and consume the trigger.
    inst.set_param(0, ParamValue::Bool(false));
    inst.update(&compiled, &[c0.clone(), c1.clone()], &skel.rest_soa, 0.02, &mut out);
    assert_eq!(inst.current_state(0), Some(1));
    inst.fire_trigger(1);
    inst.update(&compiled, &[c0, c1], &skel.rest_soa, 0.02, &mut out);
    assert_eq!(inst.current_state(0), Some(0));
    assert_eq!(inst.params[1], ParamValue::Trigger(false));
}

#[test]
fn motion_match_nan_loop_and_spring_truncated_buffers() {
    let mut frames = Vec::new();
    let mut f0 = [0.0; MAX_FEATURES];
    f0[0] = f32::NAN;
    frames.push(MotionFrame { clip_index: 0, time: 0.0, features: f0 });
    let mut f1 = [0.0; MAX_FEATURES];
    f1[0] = 1.0;
    frames.push(MotionFrame { clip_index: 0, time: 0.5, features: f1 });
    let db = MotionDatabase::new(2, &[1.0, 1.0], frames);
    assert!(db.search(&[f32::NAN, 0.0]).is_none());
    assert_eq!(db.search(&[1.1, 0.0]).unwrap().frame_index, 1);

    let pred = TrajectoryPredictor::new(5.0, 0.2);
    let (d, v) = pred.predict(Vec2::new(f32::NAN, 0.0), 0.1);
    assert_eq!(d, Vec2::ZERO);
    assert_eq!(v, Vec2::ZERO);

    let skel = chain(4, 0.2);
    let clip = CompressedClip::compress(&swinging_clip(&skel, "loop", 1.0, 0.0), &skel, 2.0).unwrap();
    let mut mm = MotionMatcher::new(4, 2, 0.1, 0.0);
    mm.current_time = 0.98;
    let mut out = Pose::new(4, 2);
    let mut near = [0.0; MAX_FEATURES];
    near[0] = 0.02;
    let db2 = MotionDatabase::new(
        1, &[1.0],
        vec![MotionFrame { clip_index: 0, time: 0.02, features: near }],
    );
    // Wrapping from 0.98 + 0.03 = 0.01 is only 0.01 s from 0.02, not a jump.
    assert!(mm.update(&db2, &[clip], &near, 0.03, &mut out).is_none());

    let mut sb = SpringBoneChain::new(&skel, vec![0, 1, 2], 4.0, 0.2);
    sb.positions.truncate(1);
    let mut scr = vec![Affine::IDENTITY; 4];
    sb.step(&skel, &mut out, 0.016, Vec3::X, &[], &mut scr);
}

#[test]
fn timeline_repeat_pingpong_nested_markers_and_bezier() {
    let inner = Timeline {
        name: "in".into(), duration: 1.0, loop_mode: LoopMode::None, speed: 1.0,
        tracks: vec![],
        markers: vec![TimelineMarker { time: 0.5, name: "inner".into() }],
        nested: vec![],
    };
    let rep = Timeline {
        name: "rep".into(), duration: 2.0, loop_mode: LoopMode::Repeat, speed: 1.0,
        tracks: vec![],
        markers: vec![
            TimelineMarker { time: 0.2, name: "a".into() },
            TimelineMarker { time: 1.8, name: "b".into() },
        ],
        nested: vec![SubTimelineClip { start: 0.0, duration: 1.0, speed: 1.0, offset: 0.0, timeline: inner }],
    };
    let mut mk = Vec::new();
    rep.collect_markers(1.5, 2.6, &mut mk);
    assert_eq!(mk, vec!["b", "a", "inner"]);
    mk.clear();
    rep.collect_markers(2.6, 1.5, &mut mk);
    assert_eq!(mk, vec!["a", "inner", "b"]);

    let pp = Timeline {
        name: "pp".into(), duration: 1.0, loop_mode: LoopMode::PingPong, speed: 1.0,
        tracks: vec![],
        markers: vec![
            TimelineMarker { time: 0.5, name: "mid".into() },
            TimelineMarker { time: 1.0, name: "top".into() },
        ],
        nested: vec![],
    };
    mk.clear();
    pp.collect_markers(0.0, 2.0, &mut mk);
    assert_eq!(mk, vec!["mid", "top", "mid"]);

    // Steep cubic Bezier stays exact at endpoints and monotonic mid-point.
    let bz = Easing::CubicBezier(0.99, 0.0, 0.01, 1.0);
    assert!(bz.eval(0.0).abs() < 1e-5);
    assert!((bz.eval(1.0) - 1.0).abs() < 1e-5);
    assert!((bz.eval(0.5) - 0.5).abs() < 0.02);
    let bad_tl = Timeline {
        name: "nan".into(), duration: 2.0, loop_mode: LoopMode::Repeat, speed: f32::NAN,
        tracks: vec![], markers: vec![], nested: vec![],
    };
    assert_eq!(bad_tl.fold_time(1.0), 0.0);
}

#[test]
fn graph_mid_crossfade_interruption_avoids_pop() {
    let skel = chain(8, 0.1);
    let make_const_clip = |name: &str, y: f32| {
        let mut c = Clip::from_rest(name, &skel);
        c.tracks[0].translation.values[0] = Vec3::new(0.0, y, 0.0);
        CompressedClip::compress(&c, &skel, 2.0).unwrap()
    };
    let clips = [make_const_clip("a", 0.0), make_const_clip("b", 2.0), make_const_clip("c", 4.0)];
    let desc = GraphDesc {
        params: vec![
            ParamDesc { name: "to_b".into(), default: ParamValue::Bool(false) },
            ParamDesc { name: "to_c".into(), default: ParamValue::Bool(false) },
        ],
        layers: vec![LayerDesc {
            name: "base".into(), default_state: 0, weight: 1.0, additive: false, mask_root: None,
            states: vec![
                StateDesc { name: "a".into(), kind: StateKind::Clip(0), speed: 1.0, looping: true },
                StateDesc { name: "b".into(), kind: StateKind::Clip(1), speed: 1.0, looping: true },
                StateDesc { name: "c".into(), kind: StateKind::Clip(2), speed: 1.0, looping: true },
            ],
            transitions: vec![
                TransitionDesc {
                    from: 0, to: 1, duration: 0.2, inertial: false, priority: 1,
                    interruption: InterruptionRule::NextState, can_transition_to_self: false,
                    conditions: vec![Condition::Param {
                        index: 0, op: CompareOp::Eq, value: ParamValue::Bool(true),
                    }],
                },
                TransitionDesc {
                    from: 1, to: 2, duration: 0.2, inertial: false, priority: 2,
                    interruption: InterruptionRule::None, can_transition_to_self: false,
                    conditions: vec![Condition::Param {
                        index: 1, op: CompareOp::Eq, value: ParamValue::Bool(true),
                    }],
                },
            ],
        }],
        sub_graphs: vec![],
    };
    let compiled = CompiledGraph::compile(&desc, 3, &skel).unwrap();
    let mut inst = GraphInstance::new(&compiled, &skel);
    let mut out = Pose::new(8, 2);
    inst.set_param(0, ParamValue::Bool(true));
    inst.update(&compiled, &clips, &skel.rest_soa, 0.1, &mut out);
    let before = out.py[0];
    assert!((before - 1.0).abs() < 0.05, "before={before}");
    inst.set_param(1, ParamValue::Bool(true));
    inst.update(&compiled, &clips, &skel.rest_soa, 0.0, &mut out);
    assert!((out.py[0] - before).abs() < 1e-4, "popped from {before} to {}", out.py[0]);
    for _ in 0..25 {
        inst.update(&compiled, &clips, &skel.rest_soa, 0.02, &mut out);
    }
    assert_eq!(inst.current_state(0), Some(2));
    assert!((out.py[0] - 4.0).abs() < 1e-3, "py={}", out.py[0]);
}
