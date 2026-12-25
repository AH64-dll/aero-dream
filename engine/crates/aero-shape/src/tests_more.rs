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
        "sweep 0.2 0.2 0 0 0",
        "box 1e30 1e30 1e30",
        "box inf 1 1",
        "box 1 1 1 | minus",
        "box 1 1 1 repeat",
        "box 1 1 1 mat",
        "box 1 1 1 part",
    ] {
        let res = shape(bad);
        if bad.starts_with("box 1 1 1 repeat grid") {
            // Bounded safely at 125 copies, never OOMs or panics.
            assert!(res.is_ok());
        } else if bad.starts_with("box 1e30") {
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
        "box 1 1 1 subdiv 1",
    ] {
        let ns = shape(expr).unwrap();
        assert!(ns.mesh.is_closed_manifold(), "{expr}: {}", ns.mesh.manifold_report());
        assert!(ns.mesh.signed_volume() > 0.01, "{expr} non-positive volume");
    }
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
