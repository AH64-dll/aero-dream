use super::*;
use aero_math::{Affine, Quat, Rng, Vec2, Vec3};

#[test]
fn motion_matching_matches_brute_force() {
    let mut rng = Rng::new(12345);
    let mut frames = Vec::new();
    for i in 0..120 {
        let mut f = [0.0f32; MAX_FEATURES];
        for d in 0..10 {
            f[d] = rng.range(-5.0, 5.0);
        }
        frames.push(MotionFrame { clip_index: i % 3, time: i as f32 * 0.05, features: f });
    }
    let weights = [1.0, 2.0, 0.5, 1.5, 1.0, 3.0, 0.2, 1.0, 1.2, 0.8];
    let db = MotionDatabase::new(10, &weights, frames.clone());
    for _ in 0..30 {
        let mut q = [0.0f32; 10];
        for slot in &mut q {
            *slot = rng.range(-6.0, 6.0);
        }
        let fast = db.search(&q).unwrap();
        let mut slow_idx = 0;
        let mut slow_cost = f32::MAX;
        for (i, fr) in frames.iter().enumerate() {
            let mut c = 0.0;
            for d in 0..10 {
                let diff = fr.features[d] - q[d];
                c += diff * diff * weights[d];
            }
            if c < slow_cost {
                slow_cost = c;
                slow_idx = i;
            }
        }
        assert_eq!(fast.frame_index, slow_idx);
        assert!((fast.cost - slow_cost).abs() < 1e-3);
    }
}

#[test]
fn adversarial_clips_ik_sprites_and_long_runs() {
    let joints = [
        JointDesc { name: "pelvis".into(), parent: NO_PARENT, bind_local: Affine::at(Vec3::Y) },
        JointDesc { name: "hip".into(), parent: 0, bind_local: Affine::at(Vec3::new(0.2, 0.0, 0.0)) },
        JointDesc { name: "knee".into(), parent: 1, bind_local: Affine::at(Vec3::new(0.0, -0.5, 0.0)) },
        JointDesc { name: "ankle".into(), parent: 2, bind_local: Affine::at(Vec3::new(0.0, -0.5, 0.0)) },
        JointDesc { name: "head".into(), parent: 0, bind_local: Affine::at(Vec3::new(0.0, 0.6, 0.0)) },
    ];
    let skel = Skeleton::new(&joints, vec![]).unwrap();
    // Reject unsorted keys, negative durations, duplicate joints, NaN duration.
    let bad_dur = Clip::new("bad", -1.0, 5, 0, vec![], vec![], vec![], None);
    assert!(bad_dur.is_err());
    let nan_dur = Clip::new("nan", f32::NAN, 5, 0, vec![], vec![], vec![], None);
    assert!(nan_dur.is_err());
    let bad_sort = Clip::new(
        "unsorted",
        1.0,
        5,
        0,
        vec![JointTrack {
            joint: 0,
            translation: Vec3Track { times: vec![0.5, 0.2], values: vec![Vec3::ZERO, Vec3::Y] },
            rotation: QuatTrack { times: vec![], values: vec![] },
            scale: Vec3Track { times: vec![], values: vec![] },
        }],
        vec![],
        vec![],
        None,
    );
    assert!(bad_sort.is_err());

    let mut pose = skel.rest_soa.clone();
    let mut scratch = vec![Affine::IDENTITY; 5];
    solve_ccd(&skel, &mut pose, &[1, 2, 3], Vec3::new(0.4, 0.4, 0.0), 0.5, 0.02, 20, &mut scratch);
    solve_look_at(&skel, &mut pose, 4, -Vec3::Z, Vec3::new(10.0, 1.6, 0.0), 0.5, 0.3, 1.0, &mut scratch);
    solve_hand_target(
        &skel, &mut pose, 1, 2, 3, Vec3::new(0.3, 0.3, 0.0), Quat::IDENTITY, Vec3::Z, &mut scratch,
    );
    let leg = LegChain { hip: 1, knee: 2, ankle: 3, pole_offset: -Vec3::Z, foot_height: 0.05 };
    place_feet(
        &skel, &mut pose, 0, leg, leg, 2.0,
        |p, _| Some((Vec3::new(p.x, 0.2, p.z), Vec3::Y)),
        &mut scratch,
    );
    assert!(pose.px.iter().all(|v| v.is_finite()));

    // 2,000 steps of inertial blending and spring bones stay finite.
    let mut inert = InertialBlender::new(5, 0, 0.1);
    let mut sb = SpringBoneChain::new(&skel, vec![1, 2, 3], 6.0, 0.25);
    let mut other = skel.rest_soa.clone();
    other.px[0] = 3.0;
    inert.transition(&pose, &other);
    for _ in 0..2_000 {
        let mut p = other.clone();
        inert.update_and_apply(1.0 / 60.0, &mut p);
        sb.step(&skel, &mut p, 1.0 / 60.0, Vec3::X, &[], &mut scratch);
        assert!(p.px[0].is_finite() && sb.positions[2].is_finite());
    }

    let anim = SpriteAnim::new(
        "walk",
        vec![
            SpriteFrame { uv_min: Vec2::ZERO, uv_max: Vec2::new(0.5, 1.0), pivot: Vec2::ZERO, duration: 0.1 },
            SpriteFrame { uv_min: Vec2::new(0.5, 0.0), uv_max: Vec2::ONE, pivot: Vec2::ZERO, duration: 0.1 },
        ],
        SpriteLoop::PingPong,
    );
    assert_eq!(anim.sample(0.05).unwrap().0, 0);
    assert_eq!(anim.sample(0.15).unwrap().0, 1);
    assert_eq!(anim.sample(0.25).unwrap().0, 1);
    assert!(anim.sample(f32::NAN).is_none());
    let empty_anim = SpriteAnim::new("empty", vec![], SpriteLoop::Loop);
    assert!(empty_anim.sample(0.0).is_none());

    // Nested timeline evaluation and reverse scrubbing.
    let inner = Timeline {
        name: "sub".into(), duration: 1.0, loop_mode: LoopMode::None, speed: 1.0,
        tracks: vec![PropertyTrack {
            name: "alpha".into(),
            keys: vec![
                TimelineKey { time: 0.0, value: PropValue::Float(0.0), easing: Easing::Linear },
                TimelineKey { time: 1.0, value: PropValue::Float(1.0), easing: Easing::Linear },
            ],
        }],
        markers: vec![], nested: vec![],
    };
    let outer = Timeline {
        name: "root".into(), duration: 4.0, loop_mode: LoopMode::None, speed: 1.0,
        tracks: vec![],
        markers: vec![TimelineMarker { time: 2.0, name: "cue".into() }],
        nested: vec![SubTimelineClip { start: 1.0, duration: 2.0, speed: 0.5, offset: 0.0, timeline: inner }],
    };
    let mut props = Vec::new();
    outer.evaluate(2.0, &mut props);
    assert_eq!(props.len(), 1);
    if let PropValue::Float(v) = props[0].1 { assert!((v - 0.5).abs() < 1e-4); }
    let mut mk = Vec::new();
    outer.collect_markers(3.0, 1.0, &mut mk);
    assert_eq!(mk, vec!["cue"]);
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
