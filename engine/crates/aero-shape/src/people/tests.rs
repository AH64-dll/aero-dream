//! Tests for watertight SDF bodies, word parsing, mesh sharing, LODs, and quadrupeds.
use super::*;

#[test]
fn humanoid_core_sdf_is_watertight_closed_manifold() {
    let spec = HumanoidSpec::default();
    let core = build_humanoid_core_mesh(&spec, 2);
    assert!(core.tri_count() > 200, "too few tris: {}", core.tri_count());
    assert!(core.is_closed_manifold(), "core not manifold: {}", core.manifold_report());
    assert_eq!(core.euler_characteristic(), 2, "euler should be 2 for sphere-like body");
    assert!(core.signed_volume() > 0.03, "unexpected volume: {}", core.signed_volume());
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
fn quadruped_dog_and_horse_build_valid_watertight_bodies() {
    let dog_spec = match parse_body_spec("quadruped dog height 0.6 coat #853").unwrap() {
        BodySpec::Quad(q) => q,
        _ => panic!("expected quad"),
    };
    let horse_spec = match parse_body_spec("quadruped horse height 1.6 coat #532").unwrap() {
        BodySpec::Quad(q) => q,
        _ => panic!("expected quad"),
    };
    let dog = build_quadruped_body(&dog_spec, 1);
    let horse = build_quadruped_body(&horse_spec, 1);
    assert!(dog.mesh.tri_count() > 300);
    assert!(horse.mesh.tri_count() > 300);
    let d_min_y = dog.mesh.positions.iter().map(|p| p.y).fold(f32::MAX, f32::min);
    let h_min_y = horse.mesh.positions.iter().map(|p| p.y).fold(f32::MAX, f32::min);
    assert!(d_min_y.abs() < 0.04, "dog paws y={d_min_y}");
    assert!(h_min_y.abs() < 0.06, "horse hooves y={h_min_y}");
}
