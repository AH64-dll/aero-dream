//! Round 4 tests for `aero-shape`: all 60 examples, full DSL, caching, errors, and BVH speed.
use crate::*;
use aero_math::{Affine, Vec3};
use std::sync::Arc;

#[test]
fn all_60_examples_are_closed_positive_volume_with_unit_normals() {
    let list = example_shapes();
    assert_eq!(list.len(), 60, "expected exactly 60 example shapes");
    for (name, ns) in &list {
        let m = &ns.mesh;
        assert!(!m.is_empty(), "{name} is empty");
        assert!(
            m.is_closed_manifold(),
            "{name} is not a closed manifold: {}",
            m.manifold_report()
        );
        let vol = m.signed_volume();
        assert!(vol > 1e-4, "{name} has non-positive volume {vol}");
        assert_eq!(m.normals.len(), m.positions.len(), "{name} missing normals");
        assert_eq!(m.uvs.len(), m.positions.len(), "{name} missing uvs");
        assert_eq!(m.tangents.len(), m.positions.len(), "{name} missing tangents");
        for &n in &m.normals {
            assert!(n.is_finite() && (n.length() - 1.0).abs() < 0.02, "{name} bad normal {n:?}");
        }
        assert!(!ns.parts.is_empty(), "{name} missing part metadata");
        let covered: usize = ns.parts.iter().map(|p| p.tri_count).sum();
        assert_eq!(covered, m.tri_count(), "{name} part tri counts don't cover mesh");
    }
}

#[test]
fn dsl_cache_returns_same_arc_instance() {
    clear_shape_cache();
    let expr = "box 1 1 1 bevel 0.05 part body mat oak";
    let a = shape(expr).unwrap();
    let b = shape(expr).unwrap();
    assert!(Arc::ptr_eq(&a, &b));
    assert_eq!(a.parts[0].name, "body");
    assert_eq!(a.parts[0].material, "oak");
}

#[test]
fn dsl_errors_report_line_column_and_never_panic() {
    let err = shape("box 1 2 3\n| minus pyramid 1").unwrap_err();
    assert_eq!(err.line, 2);
    assert!(err.column >= 9, "err={err}");
    assert!(err.message.contains("pyramid"));

    for bad in [
        "|",
        "box 1 1 1 |",
        "box 1 1 1 | union",
        "box 1 1 1 mirror q",
        "box 1 1 1 repeat grid 1000 1000 1000 1 1 1",
        "pipe 0.2 0 0 0",
        "lathe 0.5",
        "plate 0.1 0 0 1 1",
        "sweep 0.2 0.2 0 0 0",
        "box 1e30 1e30 1e30",
        "box inf 1 1",
        "box 1 1 1 | minus",
        "box 1 1 1 repeat",
        "box 1 1 1 mat",
        "box 1 1 1 part",
    ] {
        let res = shape(bad);
        if bad.starts_with("box 1e30") {
            // Finite huge numbers shouldn't panic.
            let _ = res;
        } else {
            assert!(res.is_err(), "expected error for `{bad}`");
        }
    }
}

#[test]
fn dsl_mirror_repeat_join_parts_and_materials() {
    let ns = shape(
        "wedge 1 1 1 mirror x part left mat stone \
         | join box 0.5 0.5 0.5 repeat line 3 1 0 0 at 2 0 0 part row mat brick",
    )
    .unwrap();
    assert_eq!(ns.parts.len(), 2);
    assert_eq!(ns.parts[0].name, "left");
    assert_eq!(ns.parts[0].material, "stone");
    assert_eq!(ns.parts[1].name, "row");
    assert_eq!(ns.parts[1].material, "brick");
    assert!(ns.mesh.is_closed_manifold());
    assert!(ns.mesh.signed_volume() > 0.5);

    let ring = shape("box 0.2 0.2 0.2 repeat ring 6 1.0").unwrap();
    assert_eq!(ring.mesh.tri_count(), 12 * 6);
    assert!(ring.mesh.is_closed_manifold());
}

#[test]
fn dsl_pipe_lathe_sweep_prism_and_subdiv() {
    for expr in [
        "pipe 0.15 0 0 0 1 0 0 1 1 0",
        "pipe 0.12 0 0 0 1 0 0 1 0 1 0 0 1 closed",
        "lathe 0.2 -0.5 0.4 0.0 0.2 0.5 segs 16",
        "sweep 0.2 0.3 0 0 0 0 0 -2 1 0 -3",
        "prism 0.5 1.2 6",
        "plate 0.2 0 0 4 0 4 3 2 1 0 3",
        "plate 0.1 0 0 4 0 4 3 0 3 round ring 0.4",
        "box 1 1 1 subdiv 1",
    ] {
        let ns = shape(expr).unwrap();
        assert!(ns.mesh.is_closed_manifold(), "{expr}: {}", ns.mesh.manifold_report());
        assert!(ns.mesh.signed_volume() > 0.01, "{expr} non-positive volume");
    }
}

#[test]
fn a_round_hole_in_a_wide_floor_is_as_big_as_what_was_cut() {
    let hole = "plate 1 -5 -7 -6 -13 -3 -19 5 -20 8 -12 2 -5 round";
    let [cut, floor, whole] = [format!("box 90 0.2 90 at 0 0 -20 | minus {hole}"), "box 90 0.2 90".into(), hole.into()].map(|w: String| shape(&w).unwrap().mesh.signed_volume());
    assert!((floor - cut - whole * 0.2).abs() < 0.01, "{cut} {floor} {whole}");
}

#[test]
fn bvh_5k_sphere_boolean_volume_matches_analytic() {
    let sa = icosphere(1.0, 4); // 5120 tris
    let mut sb = icosphere(1.0, 4);
    sb.transform(&Affine::at(Vec3::new(0.7, 0.2, 0.1)));
    let d = (0.7_f64 * 0.7 + 0.2 * 0.2 + 0.1 * 0.1).sqrt();
    let exact_inter = std::f64::consts::PI * (2.0 - d).powi(2) * (d + 4.0) / 12.0;
    let exact_sphere = (4.0 / 3.0) * std::f64::consts::PI;

    let inter = boolean_op(&sa, &sb, BoolOp::Intersection);
    let union = boolean_op(&sa, &sb, BoolOp::Union);
    let diff = boolean_op(&sa, &sb, BoolOp::Difference);
    assert!((inter.signed_volume() - exact_inter).abs() < 0.05, "inter={}", inter.signed_volume());
    assert!(
        (union.signed_volume() - (2.0 * exact_sphere - exact_inter)).abs() < 0.08,
        "union={}",
        union.signed_volume()
    );
    assert!(
        (diff.signed_volume() - (exact_sphere - exact_inter)).abs() < 0.05,
        "diff={}",
        diff.signed_volume()
    );
}

#[test]
fn parts_keep_their_materials_when_cut_and_ready_made_things_can_be_put_together() {
    let ns = shape("box 2 1 1 mat oak | join box 1 1 1 at 1.5 0 0 mat #f00 rough 0.2 glow 3 | minus box 9 0.4 0.4").unwrap();
    assert_eq!(ns.parts.len(), 2);
    assert_eq!(ns.parts[1].material, "#f00 rough 0.2 glow 3");
    let red = look(&ns.parts[1].material).unwrap();
    assert_eq!((red.color, red.rough, red.glow), ([1.0, 0.0, 0.0], 0.2, 3.0));
    assert!((ns.mesh.signed_volume() - 3.0 * (1.0 - 0.16)).abs() < 0.01);

    let both = shape("# a place to sit\nready chair scale 2 at 1 0 0\n| join ready table # and to eat\n| join sphere 0.1 mat gold").unwrap();
    assert_eq!(both.mesh.tri_count(), ready_made("chair").unwrap().mesh.tri_count() + ready_made("table").unwrap().mesh.tri_count() + 320);
    assert!(shape("ready chari").unwrap_err().message.contains("chair"));
    assert!(shape("box 1 1 1 mat wod").unwrap_err().message.contains("wood"));
    assert!(shape("box 1 1 1 mat wood rough 7").is_err());
    assert!(shape("box 1 1 1 repeat line 5000 1 0 0").is_err());
    assert!(is_shape("cone 1 2") && !is_shape("cone") && !is_shape("my box.glb"));
}

#[test]
fn every_material_of_the_ready_made_things_is_known() {
    for (name, ns) in example_shapes() {
        for part in &ns.parts {
            assert!(look(&part.material).is_ok(), "{name}: {}", part.material);
        }
    }
}
