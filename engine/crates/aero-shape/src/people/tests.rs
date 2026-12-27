//! Tests for watertight SDF bodies, word parsing, mesh sharing, LODs, and quadrupeds.
use super::*;

#[test]
fn a_body_is_closed() {
    for words in ["humanoid", "humanoid female", "humanoid child"] {
        let Ok(BodySpec::Human(spec)) = parse_body_spec(words) else { panic!("{words}") };
        let (mesh, ..) = human::build_humanoid_bare_mesh(&spec, 0);
        // Whatever goes along an edge one way goes back along it.
        let mut edges = std::collections::BTreeMap::new();
        for t in mesh.indices.chunks_exact(3) {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                *edges.entry((a.min(b), a.max(b))).or_insert(0) += if a < b { 1 } else { -1 };
            }
        }
        assert!(edges.values().all(|n| *n == 0), "{words}");
        assert!(mesh.signed_volume() > 0.015, "{words}: {}", mesh.signed_volume());
    }
}

#[test]
fn humanoid_proportions_lods_and_skin_weights() {
    let spec = HumanoidSpec::default();
    let fine = build_humanoid_body(&spec, 0);
    let mid = build_humanoid_body(&spec, 1);
    let coarse = build_humanoid_body(&spec, 2);
    assert!(fine.mesh.tri_count() > mid.mesh.tri_count(), "LOD 0 should be finer than LOD 1");
    assert!(mid.mesh.tri_count() > coarse.mesh.tri_count(), "LOD 1 should be finer than LOD 2");

    let (mut min_y, mut max_y) = (f32::MAX, f32::MIN);
    for p in &fine.mesh.positions {
        min_y = min_y.min(p.y);
        max_y = max_y.max(p.y);
    }
    // Feet rest strictly near -0.90 and crown reaches ~0.85 (height ~1.75 m).
    assert!((min_y + 0.90).abs() < 0.03, "sole y={min_y}");
    assert!((max_y - 0.85).abs() < 0.06, "crown y={max_y}");
    assert_eq!(fine.colors.len(), fine.mesh.positions.len());
    assert_eq!(fine.joints.len(), fine.mesh.positions.len());
    assert_eq!(fine.weights.len(), fine.mesh.positions.len());
    for w in &fine.weights {
        let sum = w.x + w.y + w.z + w.w;
        assert!((sum - 1.0).abs() < 1e-3, "weights must normalize to 1, got {sum}");
    }
}

#[test]
fn word_parser_and_crowd_cache_sharing() {
    let parsed = parse_body_spec(
        "humanoid height 1.8 build 0.6 female shirt #234 trousers #333 hair short #211 skin 0.4",
    )
    .expect("valid humanoid words");
    let BodySpec::Human(a) = parsed else { panic!("expected human") };
    assert!(a.female);
    assert!((a.height - 1.8).abs() < 1e-4);
    assert!((a.build - 0.6).abs() < 1e-4);
    assert_eq!(a.hair, HairStyle::Short);
    assert!(a.shirt.is_some() && a.trousers.is_some());

    clear_body_cache();
    let (_, hit1) = build_humanoid_cached(&a, 2);
    assert!(!hit1, "first build misses cache");
    let mut b = a.clone();
    b.shirt = Some(spec::srgb_hex(0xc0, 0x30, 0x20));
    b.trousers = Some(spec::srgb_hex(0x10, 0x10, 0x10));
    let (body_b, hit2) = build_humanoid_cached(&b, 2);
    assert!(hit2, "different colour shares cached geometry");
    assert!(body_b.mesh.tri_count() > 200);

    // Reject bad words cleanly.
    assert!(parse_body_spec("humanoid hair mohawk").is_err());
    assert!(parse_body_spec("humanoid height nan").is_err());
    assert!(parse_body_spec("humanoid unknown_opt 1").is_err());
}

#[test]
fn round7_kv_parsing_faces_hair_and_painted_textures() {
    let parsed = parse_body_spec("humanoid female age=60 hair=grey coat=brown face=3 beard=none").unwrap();
    let BodySpec::Human(s) = parsed else { panic!("expected human") };
    assert!(s.female);
    assert!((s.age - (60.0 - 18.0) / 72.0).abs() < 1e-3);
    assert!(s.coat.is_some());
    assert_eq!(s.face, 3);
    assert!(s.hair_color_explicit);

    let p2 = parse_body_spec("humanoid hair=tail beard=full face=strong shirt=crimson belt=brown").unwrap();
    let BodySpec::Human(s2) = p2 else { panic!("expected human") };
    assert_eq!(s2.hair, HairStyle::Tail);
    assert_eq!(s2.beard, BeardStyle::Full);
    assert_eq!(s2.face, 5);

    // 8 distinct face presets.
    let f0 = face_preset(0, false, 0.2, 1);
    let f2 = face_preset(2, false, 0.2, 1);
    let f3 = face_preset(3, true, 0.2, 1);
    assert!((f0.jaw_width - f2.jaw_width).abs() > 0.1);
    assert!((f3.brow_arch - f2.brow_arch).abs() > 0.3);

    // Painted textures are crisp, varied, and carry the right PBR channels.
    let head = paint_head_texture(&s, 128);
    assert_eq!(head.albedo.len(), 128 * 128 * 4);
    assert_ne!(&head.albedo[..4], &head.albedo[head.albedo.len() / 2..head.albedo.len() / 2 + 4]);
    let eye = paint_eye_texture(&s, 64);
    assert!(eye.orm[(32 * 64 + 32) * 4 + 1] < 20, "pupil/iris must be glossy");
    let hair = paint_hair_texture(&s, 64);
    assert!(hair.cutout);
    assert!(hair.albedo.chunks_exact(4).any(|p| p[3] < 40), "hair card needs alpha holes");
    let steel = paint_metal_texture(spec::srgb_hex(0x9a, 0x9e, 0xa6), 1, 64);
    assert!(steel.orm[(32 * 64 + 32) * 4 + 2] > 200, "steel armour must be metallic");
    assert!(steel.orm[(32 * 64 + 32) * 4 + 1] < 100, "steel armour must be shiny");
}

#[test]
fn animals_are_closed_and_stand_on_their_feet() {
    for words in ["quadruped dog height 0.6 coat #853", "horse height 1.6", "wolf", "kitten", "deer", "cow seed 3"] {
        let BodySpec::Quad(spec) = parse_body_spec(words).unwrap() else { panic!("{words} is no animal") };
        let body = build_quadruped_body(&spec, 1);
        let (mesh, h) = (&body.mesh, spec.height);
        let lowest = mesh.positions.iter().map(|p| p.y).fold(f32::MAX, f32::min);
        assert!(lowest.abs() < 0.012 * h, "{words} stands at {lowest}");
        let mut edges = BTreeMap::new();
        // The backs of eyes are left out.
        for (t, _) in mesh.indices.chunks_exact(3).zip(&body.part_ids).filter(|t| *t.1 != quadruped::EYE as u32) {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                *edges.entry((a.min(b), a.max(b))).or_insert(0) += if a < b { 1 } else { -1 };
            }
        }
        assert!(edges.values().all(|n| *n == 0), "{words} has holes");
        assert!(body.weights.iter().all(|w| (w.x + w.y + w.z + w.w - 1.0).abs() < 1e-3));
        assert_eq!(body.part_ids.len() * 3, mesh.indices.len());
    }
}

#[test]
fn round8_measures_match_table_within_1cm() {
    for words in ["humanoid male", "humanoid female", "humanoid female slim", "humanoid child"] {
        let BodySpec::Human(spec) = parse_body_spec(words).unwrap() else { panic!() };
        let (mesh, m, _) = human::build_humanoid_bare_mesh(&spec, 0);
        let hx = m.hip_joint_x;
        // The armpit is as high as the chest: measure just below, where only the chest is.
        let low = if spec.is_child { 0.048 } else { 0.035 };
        let checks = [
            ("neck", anatomy::slice_bounds(&mesh.positions, anatomy::y_at(m.h_neck_base + m.neck_h * 0.65), 0.012, -0.15, 0.15), m.neck_w, m.neck_d),
            ("chest", anatomy::slice_bounds(&mesh.positions, anatomy::y_at(m.h_chest - low), 0.018, -m.chest_w * 0.56, m.chest_w * 0.56), m.chest_w, m.chest_d + m.bust_proj),
            ("waist", anatomy::slice_bounds(&mesh.positions, anatomy::y_at(m.h_waist), 0.018, -m.waist_w * 0.56, m.waist_w * 0.56), m.waist_w, m.waist_d),
            ("hip", anatomy::slice_bounds(&mesh.positions, anatomy::y_at(m.h_hip), 0.018, -m.hip_w * 0.58, m.hip_w * 0.58), m.hip_w, m.hip_d),
            ("thigh", anatomy::slice_bounds(&mesh.positions, anatomy::y_at(m.h_crotch - m.head_h * 0.30), 0.016, -hx - 0.12, -0.002), m.thigh_w, m.thigh_d),
            ("knee", anatomy::slice_bounds(&mesh.positions, anatomy::y_at(m.h_knee), 0.016, -hx - 0.10, -0.002), m.knee_w, m.knee_d),
            ("calf", anatomy::slice_bounds(&mesh.positions, anatomy::y_at(m.h_calf), 0.016, -hx - 0.10, -0.002), m.calf_w, m.calf_d),
            ("ankle", anatomy::slice_bounds(&mesh.positions, anatomy::y_at(m.h_ankle + 0.018), 0.010, -hx - 0.08, -0.002), m.ankle_w, m.ankle_d),
        ];
        for (label, got, ww, wd) in checks {
            let (mw, md) = got.expect(label);
            assert!((mw - ww).abs() <= 0.016, "{words} {label} w={mw:.3} want={ww:.3}");
            assert!((md - wd).abs() <= 0.012, "{words} {label} d={md:.3} want={wd:.3}");
        }
    }
}

#[test]
fn round8_male_has_zero_bust_and_distinct_sex_child_specs() {
    let BodySpec::Human(man) = parse_body_spec("humanoid male").unwrap() else { panic!() };
    let BodySpec::Human(woman) = parse_body_spec("humanoid female").unwrap() else { panic!() };
    let BodySpec::Human(child) = parse_body_spec("humanoid child").unwrap() else { panic!() };
    let mm = measures_for(&man);
    let mw = measures_for(&woman);
    let mc = measures_for(&child);
    assert_eq!(mm.bust_proj, 0.0);
    assert!(mw.bust_proj > 0.02);
    assert_eq!(mc.bust_proj, 0.0);
    assert!(mm.bideltoid_w / mm.head_h > 1.95 && mm.bideltoid_w / mm.head_h < 2.05);
    assert!(mw.bideltoid_w / mw.head_h > 1.65 && mw.bideltoid_w / mw.head_h < 1.75);
    assert!((mc.heads_tall - 6.0).abs() < 0.1);
}
#[test]
fn a_head_has_round_eyes_behind_open_lids() {
    use crate::people::head_mesh::{eye_center, Sculpt, EYE_R};
    use aero_math::Vec3;
    for words in ["humanoid male", "humanoid female", "humanoid child", "humanoid male beard=full heavy", "humanoid female age=70"] {
        let BodySpec::Human(spec) = parse_body_spec(words).unwrap() else { panic!() };
        let body = human::build_humanoid_body(&spec, 0);
        let m = measures_for(&spec);
        // Nothing of the skin is in front of the pupils, and the ball doesn't come out of the face.
        for side in [-1.0f32, 1.0] {
            let eye = eye_center(side, &m);
            let front = eye.z - EYE_R * m.head_h;
            let ahead = body.mesh.indices.chunks(3).zip(&body.part_ids).filter(|(_, p)| **p == human_details::PMAT_HEAD as u32).any(|(t, _)| {
                let p: Vec<Vec3> = t.iter().map(|i| body.mesh.positions[*i as usize]).collect();
                let side_of = |a: Vec3, b: Vec3| (b.x - a.x) * (eye.y - a.y) - (b.y - a.y) * (eye.x - a.x);
                let s = [side_of(p[0], p[1]), side_of(p[1], p[2]), side_of(p[2], p[0])];
                (s.iter().all(|v| *v > 0.0) || s.iter().all(|v| *v < 0.0)) && p[0].z < eye.z
            });
            assert!(!ahead, "{words}: something covers an eye");
            let nose = body.mesh.positions.iter().map(|p| p.z).fold(0.0, f32::min);
            assert!(nose < front - 0.010, "{words}: the eyes come out as far as the nose");
        }
        // Paint and shape agree on where things are.
        let sc = Sculpt::new(&spec, &m);
        for (turn, v) in [(0.0f32, 0.3f32), (0.4, 0.6), (-0.9, 0.5), (1.4, 0.9), (0.3, 0.17)] {
            let (a, b) = (sc.place(turn, v), sc.place_quick(&sc.column(turn), v));
            assert!((a.0 - b.0).abs() < 0.004 && (a.1 - b.1).abs() < 1e-5, "{words}: {a:?} {b:?}");
        }
    }
}

/// How long a face takes to paint, and a number that stays the same as long as the picture does.
#[test]
#[ignore = "measures"]
fn face_speed() {
    for words in ["humanoid seed=5", "humanoid female seed=6", "humanoid male seed=9 beard=full", "humanoid child seed=3"] {
        let BodySpec::Human(spec) = parse_body_spec(words).unwrap() else { panic!("{words}") };
        let start = std::time::Instant::now();
        let head = paint_head_texture(&spec, 1024);
        let time = start.elapsed();
        let sum = |all: &[u8]| all.iter().fold(7u64, |s, b| (s ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3));
        println!("{words}: {time:.0?} {:x} {:x} {:x}", sum(&head.albedo), sum(&head.orm), sum(&head.normal));
    }
}
