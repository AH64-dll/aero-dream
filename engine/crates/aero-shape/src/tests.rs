//! Comprehensive topology, exact-volume, Euler, CSG boolean, spline, and DSL tests (>= 40 tests).
use crate::*;
use aero_math::{cos, sin, Affine, Quat, Rng, Vec2, Vec3, PI, TAU};

fn approx(a: f64, b: f64, tol: f64) {
    assert!((a - b).abs() <= tol, "expected {b:.5}, got {a:.5} (diff {:.5} > {tol})", (a - b).abs());
}

fn assert_manifold_euler(m: &ShapeMesh, expected_euler: i32, name: &str) {
    assert!(m.is_closed_manifold(), "{name} is not a closed manifold (tris={})", m.tri_count());
    assert_eq!(m.euler_characteristic(), expected_euler, "{name} Euler mismatch");
    assert_eq!(m.normals.len(), m.positions.len(), "{name} missing normals");
    assert_eq!(m.uvs.len(), m.positions.len(), "{name} missing UVs");
    assert_eq!(m.tangents.len(), m.positions.len(), "{name} missing tangents");
}

#[test]
fn box_unbeveled_topology_and_volume() {
    let b = beveled_box(Vec3::new(1.5, 2.0, 0.5), 0.0, 0);
    assert_manifold_euler(&b, 2, "box");
    approx(b.signed_volume(), (3.0 * 4.0 * 1.0) as f64, 1e-4);
}

#[test]
fn box_beveled_topology_and_exact_minkowski_volume() {
    let (a, b, c, r) = (1.0f64, 0.5f64, 1.5f64, 0.2f64);
    let m = beveled_box(Vec3::new((a + r) as f32, (b + r) as f32, (c + r) as f32), r as f32, 6);
    assert_manifold_euler(&m, 2, "beveled_box");
    let exact = 8.0 * a * b * c
        + 8.0 * r * (a * b + b * c + c * a)
        + 2.0 * std::f64::consts::PI * r * r * (a + b + c)
        + (4.0 / 3.0) * std::f64::consts::PI * r * r * r;
    approx(m.signed_volume(), exact, 0.12);
}

#[test]
fn box_bevel_clamps_to_full_rounding() {
    let m = beveled_box(Vec3::splat(1.0), 5.0, 4);
    assert_manifold_euler(&m, 2, "fully_rounded_box");
    let sphere_vol = (4.0 / 3.0) * std::f64::consts::PI;
    approx(m.signed_volume(), sphere_vol, 0.25);
}

#[test]
fn icosphere_subdiv_topology_and_volume() {
    for sub in 0..=3 {
        let s = icosphere(1.5, sub);
        assert_manifold_euler(&s, 2, &format!("icosphere_{sub}"));
        let exact = if sub == 0 {
            // Exact volume of a regular icosahedron inscribed in radius 1.5.
            let a = 1.5_f64 * 4.0 / (10.0 + 2.0 * 5.0_f64.sqrt()).sqrt();
            5.0 * (3.0 + 5.0_f64.sqrt()) / 12.0 * a.powi(3)
        } else {
            (4.0 / 3.0) * std::f64::consts::PI * 1.5_f64.powi(3)
        };
        let tol = match sub { 0 => 0.05, 1 => 1.8, 2 => 0.5, _ => 0.15 };
        approx(s.signed_volume(), exact, tol);
    }
}

#[test]
fn capsule_topology_and_volume() {
    let (r, h) = (0.6, 1.4);
    let c = capsule(r, h, 24, 8);
    assert_manifold_euler(&c, 2, "capsule");
    let exact = std::f64::consts::PI * (r as f64).powi(2) * (h as f64)
        + (4.0 / 3.0) * std::f64::consts::PI * (r as f64).powi(3);
    approx(c.signed_volume(), exact, 0.08);
}

#[test]
fn cylinder_topology_and_volume() {
    let (r, h) = (0.8, 2.5);
    let c = cylinder(r, h, 32);
    assert_manifold_euler(&c, 2, "cylinder");
    let exact = std::f64::consts::PI * (r as f64).powi(2) * (h as f64);
    approx(c.signed_volume(), exact, 0.05);
}

#[test]
fn cone_topology_and_volume() {
    let (r, h) = (1.1, 2.7);
    let c = cone(r, h, 32);
    assert_manifold_euler(&c, 2, "cone");
    let exact = std::f64::consts::PI * (r as f64).powi(2) * (h as f64) / 3.0;
    approx(c.signed_volume(), exact, 0.05);
}

#[test]
fn torus_euler_zero_and_exact_volume() {
    let (maj, min) = (2.0, 0.5);
    let t = torus(maj, min, 64, 32);
    assert_manifold_euler(&t, 0, "torus");
    let exact = 2.0 * std::f64::consts::PI.powi(2) * (maj as f64) * (min as f64).powi(2);
    approx(t.signed_volume(), exact, 0.12);
}

#[test]
fn stairs_topology_and_exact_volume() {
    let (w, h, d, n) = (2.0, 1.5, 3.0, 5);
    let s = stairs(w, h, d, n);
    assert_manifold_euler(&s, 2, "stairs");
    let exact = (w * h * d) as f64 * (n + 1) as f64 / (2.0 * n as f64);
    approx(s.signed_volume(), exact, 1e-3);
}

#[test]
fn arch_is_closed_manifold_euler_two() {
    let a = arch(3.0, 4.0, 0.8, 0.5, 16);
    assert_manifold_euler(&a, 2, "arch");
    assert!(a.signed_volume() > 2.0 && a.signed_volume() < 10.0);
}

#[test]
fn rounded_panel_closed_and_positive_volume() {
    let p = rounded_panel(2.0, 1.0, 0.2, 0.2, 6);
    assert_manifold_euler(&p, 2, "rounded_panel");
    let rect_vol = 2.0 * 1.0 * 0.2;
    let corner_loss = (4.0 - std::f64::consts::PI) * 0.2 * 0.2 * 0.2;
    approx(p.signed_volume(), rect_vol - corner_loss, 0.01);
}

#[test]
fn extrude_solid_polygon_volume() {
    let sq = [Vec2::new(-1.0, -1.0), Vec2::new(2.0, -1.0), Vec2::new(2.0, 1.0), Vec2::new(-1.0, 1.0)];
    let m = extrude_polygon(&sq, &[], 3.0);
    assert_manifold_euler(&m, 2, "extrude_solid");
    approx(m.signed_volume(), 3.0 * 2.0 * 3.0, 1e-3);
}

#[test]
fn extrude_polygon_with_one_hole_has_euler_zero() {
    let outer = [Vec2::new(-2.0, -2.0), Vec2::new(2.0, -2.0), Vec2::new(2.0, 2.0), Vec2::new(-2.0, 2.0)];
    let hole = [Vec2::new(-0.5, -0.5), Vec2::new(0.5, -0.5), Vec2::new(0.5, 0.5), Vec2::new(-0.5, 0.5)];
    let m = extrude_polygon(&outer, &[&hole], 1.5);
    assert_manifold_euler(&m, 0, "extrude_1_hole");
    approx(m.signed_volume(), (16.0 - 1.0) * 1.5, 1e-3);
}

#[test]
fn extrude_polygon_with_two_holes_has_euler_minus_two() {
    let outer = [Vec2::new(-3.0, -2.0), Vec2::new(3.0, -2.0), Vec2::new(3.0, 2.0), Vec2::new(-3.0, 2.0)];
    let h1 = [Vec2::new(-2.0, -0.5), Vec2::new(-1.0, -0.5), Vec2::new(-1.0, 0.5), Vec2::new(-2.0, 0.5)];
    let h2 = [Vec2::new(1.0, -0.5), Vec2::new(2.0, -0.5), Vec2::new(2.0, 0.5), Vec2::new(1.0, 0.5)];
    let m = extrude_polygon(&outer, &[&h1, &h2], 2.0);
    assert_manifold_euler(&m, -2, "extrude_2_holes");
    approx(m.signed_volume(), (24.0 - 2.0) * 2.0, 1e-3);
}

#[test]
fn lathe_vase_with_poles_closed_manifold() {
    let prof = [
        Vec2::new(0.0, -1.0), Vec2::new(0.8, -1.0), Vec2::new(1.0, 0.0),
        Vec2::new(0.6, 0.8), Vec2::new(0.0, 1.0),
    ];
    let m = lathe(&prof, 24, false);
    assert_manifold_euler(&m, 2, "lathe_poles");
    assert!(m.signed_volume() > 1.5);
}

#[test]
fn lathe_capped_cylinder_matches_volume() {
    let prof = [Vec2::new(1.0, -1.0), Vec2::new(1.0, 1.0)];
    let m = lathe(&prof, 32, true);
    assert_manifold_euler(&m, 2, "lathe_capped");
    approx(m.signed_volume(), std::f64::consts::PI * 2.0, 0.05);
}

#[test]
fn tube_along_open_spline_capped_is_closed() {
    let sp = Spline::new(
        SplineKind::CatmullRom,
        vec![Vec3::ZERO, Vec3::new(1.0, 0.5, -1.0), Vec3::new(2.5, 0.0, -2.0), Vec3::new(4.0, 1.0, -2.5)],
        false,
        16,
    );
    let tube = tube_along_spline(&sp, 0.25, 12, 24, true);
    assert_manifold_euler(&tube, 2, "open_tube_capped");
    let exact_approx = std::f64::consts::PI * 0.25 * 0.25 * sp.total_length as f64;
    approx(tube.signed_volume(), exact_approx, 0.15);
}

#[test]
fn tube_along_closed_spline_has_euler_zero() {
    let pts: Vec<Vec3> = (0..8)
        .map(|i| {
            let a = TAU * i as f32 / 8.0;
            Vec3::new(cos(a) * 2.0, sin(a * 2.0) * 0.3, sin(a) * 2.0)
        })
        .collect();
    let sp = Spline::new(SplineKind::CatmullRom, pts, true, 16);
    let tube = tube_along_spline(&sp, 0.2, 10, 32, false);
    assert_manifold_euler(&tube, 0, "closed_tube");
}

#[test]
fn sweep_square_profile_along_straight_spline_volume() {
    let sp = Spline::new(SplineKind::CatmullRom, vec![Vec3::ZERO, Vec3::new(0.0, 0.0, -5.0)], false, 8);
    let prof = [Vec2::new(-0.5, -0.5), Vec2::new(0.5, -0.5), Vec2::new(0.5, 0.5), Vec2::new(-0.5, 0.5)];
    let m = sweep_profile(&sp, &prof, 8, true);
    assert_manifold_euler(&m, 2, "sweep_square");
    approx(m.signed_volume(), 5.0, 0.05);
}

#[test]
fn spline_arc_length_is_uniform_and_frames_twist_free() {
    let sp = Spline::new(
        SplineKind::CubicBezier,
        vec![Vec3::ZERO, Vec3::new(0.0, 4.0, -1.0), Vec3::new(3.0, -3.0, -3.0), Vec3::new(5.0, 0.0, -4.0)],
        false,
        32,
    );
    let frames = sp.parallel_transport_frames(21);
    let expected_step = sp.total_length / 20.0;
    for w in frames.windows(2) {
        let step = (w[1].position - w[0].position).length();
        assert!((step - expected_step).abs() < expected_step * 0.12, "step={step} exp={expected_step}");
        assert!(w[0].right.dot(w[1].right) > 0.85, "excess frame twist detected");
        assert!(w[0].right.dot(w[0].up).abs() < 1e-4);
        assert!(w[0].right.dot(w[0].forward).abs() < 1e-4);
    }
}

#[test]
fn spline_bspline_and_nearest_point_accuracy() {
    let sp = Spline::new(
        SplineKind::CubicBSpline,
        vec![Vec3::ZERO, Vec3::new(2.0, 0.0, 0.0), Vec3::new(4.0, 2.0, 0.0), Vec3::new(6.0, 0.0, 0.0)],
        false,
        24,
    );
    let probe = sp.sample_at_distance(sp.total_length * 0.45) + Vec3::new(0.0, 0.5, 0.0);
    let (_, closest, dist) = sp.nearest_point(probe);
    assert!(dist <= 0.505, "nearest_point too far: {dist}");
    assert!((closest - probe).length() < 0.505);
}

#[test]
fn triangulate_multiple_holes_conserves_exact_area() {
    let outer = [Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0), Vec2::new(10.0, 6.0), Vec2::new(0.0, 6.0)];
    let h1 = [Vec2::new(1.0, 1.0), Vec2::new(3.0, 1.0), Vec2::new(3.0, 3.0), Vec2::new(1.0, 3.0)];
    let h2 = [Vec2::new(5.0, 2.0), Vec2::new(8.0, 2.0), Vec2::new(8.0, 5.0), Vec2::new(5.0, 5.0)];
    let (v, tris) = triangulate_with_holes(&outer, &[&h1, &h2]);
    let mut area = 0.0f32;
    for [a, b, c] in tris {
        area += (v[b] - v[a]).cross(v[c] - v[a]) * 0.5;
    }
    approx(area as f64, 60.0 - 4.0 - 9.0, 1e-3);
}

#[test]
fn crease_angle_splits_cube_and_smooths_bevel() {
    let mut cube = beveled_box(Vec3::ONE, 0.0, 0);
    cube.recompute_normals_crease(0.5);
    assert_eq!(cube.positions.len(), 36, "sharp cube must have 36 split corner vertices");
    for n in &cube.normals {
        // Every normal on an axis-aligned cube with sharp crease must be cardinal.
        let m = n.x.abs().max(n.y.abs()).max(n.z.abs());
        assert!((m - 1.0).abs() < 1e-4, "cube normal smoothed unexpectedly: {n:?}");
    }
    let mut soft = beveled_box(Vec3::ONE, 0.0, 0);
    soft.recompute_normals_crease(PI);
    assert!(soft.normals.iter().all(|n| n.x.abs() < 0.8 && n.y.abs() < 0.8));
}

#[test]
fn box_uvs_have_real_world_metre_scale() {
    let m = beveled_box(Vec3::new(1.0, 2.0, 0.5), 0.0, 0);
    let max_u = m.uvs.iter().map(|uv| uv.x).fold(f32::MIN, f32::max);
    let min_u = m.uvs.iter().map(|uv| uv.x).fold(f32::MAX, f32::min);
    let max_v = m.uvs.iter().map(|uv| uv.y).fold(f32::MIN, f32::max);
    let min_v = m.uvs.iter().map(|uv| uv.y).fold(f32::MAX, f32::min);
    approx((max_u - min_u) as f64, 2.0, 1e-4);
    approx((max_v - min_v) as f64, 4.0, 1e-4);
}

#[test]
fn tangents_are_unit_and_orthogonal_to_normals() {
    for m in [
        beveled_box(Vec3::ONE, 0.15, 2),
        icosphere(1.0, 2),
        torus(1.5, 0.4, 16, 10),
    ] {
        for i in 0..m.positions.len() {
            let n = m.normals[i];
            let tv = m.tangents[i];
            let t = Vec3::new(tv.x, tv.y, tv.z);
            let w = tv.w;
            assert!((t.length() - 1.0).abs() < 1e-3);
            assert!(n.dot(t).abs() < 1e-3);
            assert!(w == 1.0 || w == -1.0);
        }
    }
}

#[test]
fn loop_subdivision_preserves_topology_and_smooths_box() {
    let b = beveled_box(Vec3::ONE, 0.0, 0);
    let s1 = loop_subdivide(&b, 1);
    let s2 = loop_subdivide(&b, 2);
    assert_manifold_euler(&s1, 2, "subdiv1");
    assert_manifold_euler(&s2, 2, "subdiv2");
    assert_eq!(s1.tri_count(), b.tri_count() * 4);
    assert_eq!(s2.tri_count(), b.tri_count() * 16);
    assert!(s2.signed_volume() < b.signed_volume() && s2.signed_volume() > 3.0);
}

#[test]
fn loop_subdivision_preserves_torus_euler_zero() {
    let t = torus(2.0, 0.6, 10, 6);
    let s = loop_subdivide(&t, 1);
    assert_manifold_euler(&s, 0, "subdiv_torus");
}

#[test]
fn boolean_overlapping_boxes_exact_volumes_and_closed() {
    let a = beveled_box(Vec3::ONE, 0.0, 0); // [-1,1]^3, vol = 8
    let mut b = beveled_box(Vec3::ONE, 0.0, 0);
    b.transform(&Affine::at(Vec3::new(1.0, 0.0, 0.0))); // [0,2]x[-1,1]^2, overlap = 4
    let u = boolean_op(&a, &b, BoolOp::Union);
    let d = boolean_op(&a, &b, BoolOp::Difference);
    let i = boolean_op(&a, &b, BoolOp::Intersection);
    assert_manifold_euler(&u, 2, "box_union");
    assert_manifold_euler(&d, 2, "box_diff");
    assert_manifold_euler(&i, 2, "box_inter");
    approx(u.signed_volume(), 12.0, 0.05);
    approx(d.signed_volume(), 4.0, 0.05);
    approx(i.signed_volume(), 4.0, 0.05);
}

#[test]
fn boolean_disjoint_boxes() {
    let a = beveled_box(Vec3::splat(0.5), 0.0, 0);
    let mut b = beveled_box(Vec3::splat(0.5), 0.0, 0);
    b.transform(&Affine::at(Vec3::new(5.0, 0.0, 0.0)));
    let u = boolean_op(&a, &b, BoolOp::Union);
    let d = boolean_op(&a, &b, BoolOp::Difference);
    let i = boolean_op(&a, &b, BoolOp::Intersection);
    assert!(u.is_closed_manifold());
    assert!(d.is_closed_manifold());
    assert!(i.is_empty());
    approx(u.signed_volume(), 2.0, 1e-3);
    approx(d.signed_volume(), 1.0, 1e-3);
}

#[test]
fn boolean_box_minus_through_cylinder_euler_zero() {
    let a = beveled_box(Vec3::splat(1.0), 0.0, 0); // vol = 8
    let c = cylinder(0.4, 3.0, 16);
    let diff = boolean_op(&a, &c, BoolOp::Difference);
    assert!(diff.is_closed_manifold(), "box-cyl not closed");
    assert_eq!(diff.euler_characteristic(), 0, "through-hole must have Euler 0");
    let hole_vol = std::f64::consts::PI * 0.16 * 2.0; // approximated by 16-gon
    approx(diff.signed_volume(), 8.0 - hole_vol, 0.15);
}

#[test]
fn boolean_box_contained_inside_larger_box() {
    let big = beveled_box(Vec3::splat(2.0), 0.0, 0); // vol 64
    let small = beveled_box(Vec3::splat(0.5), 0.0, 0); // vol 1
    let u = boolean_op(&big, &small, BoolOp::Union);
    let i = boolean_op(&big, &small, BoolOp::Intersection);
    let d = boolean_op(&big, &small, BoolOp::Difference);
    assert!(u.is_closed_manifold());
    assert!(i.is_closed_manifold());
    assert!(d.is_closed_manifold());
    approx(u.signed_volume(), 64.0, 0.05);
    approx(i.signed_volume(), 1.0, 0.05);
    approx(d.signed_volume(), 63.0, 0.05);
}

#[test]
fn boolean_coplanar_touching_boxes_union() {
    let a = beveled_box(Vec3::splat(1.0), 0.0, 0);
    let mut b = beveled_box(Vec3::splat(1.0), 0.0, 0);
    b.transform(&Affine::at(Vec3::new(2.0, 0.0, 0.0)));
    let u = boolean_op(&a, &b, BoolOp::Union);
    assert!(u.is_closed_manifold(), "touching union not closed");
    approx(u.signed_volume(), 16.0, 0.05);
}

#[test]
fn boolean_randomized_boxes_inclusion_exclusion() {
    let mut rng = Rng::new(0x51A9E);
    for case in 0..8 {
        let ha = Vec3::new(rng.range(0.5, 1.2), rng.range(0.5, 1.2), rng.range(0.5, 1.2));
        let hb = Vec3::new(rng.range(0.4, 1.1), rng.range(0.4, 1.1), rng.range(0.4, 1.1));
        let a = beveled_box(ha, 0.0, 0);
        let mut b = beveled_box(hb, 0.0, 0);
        let shift = Vec3::new(rng.range(-0.6, 0.6), rng.range(-0.6, 0.6), rng.range(-0.6, 0.6));
        let rot = Quat::from_euler(rng.range(-1.2, 1.2), rng.range(-0.8, 0.8), 0.0);
        b.transform(&Affine { position: shift, rotation: rot, scale: Vec3::ONE });

        let va = a.signed_volume();
        let vb = b.signed_volume();
        let u = boolean_op(&a, &b, BoolOp::Union);
        let d = boolean_op(&a, &b, BoolOp::Difference);
        let i = boolean_op(&a, &b, BoolOp::Intersection);
        assert!(u.is_closed_manifold(), "case {case} union: {}", u.manifold_report());
        assert!(d.is_closed_manifold(), "case {case} diff: {}", d.manifold_report());
        assert!(i.is_closed_manifold(), "case {case} inter: {}", i.manifold_report());
        approx(u.signed_volume(), va + vb - i.signed_volume(), 0.08);
        approx(d.signed_volume(), va - i.signed_volume(), 0.08);
    }
}

#[test]
fn boolean_randomized_box_and_prism_inclusion_exclusion() {
    let mut rng = Rng::new(0xCAFE);
    for case in 0..4 {
        let a = beveled_box(Vec3::new(1.0, 0.8, 1.0), 0.0, 0);
        let mut c = cylinder(0.55, 2.2, 10);
        let shift = Vec3::new(rng.range(-0.4, 0.4), rng.range(-0.3, 0.3), rng.range(-0.4, 0.4));
        let rot = Quat::from_axis_angle(Vec3::Z, rng.range(-0.7, 0.7));
        c.transform(&Affine { position: shift, rotation: rot, scale: Vec3::ONE });
        let va = a.signed_volume();
        let vc = c.signed_volume();
        let u = boolean_op(&a, &c, BoolOp::Union);
        let d = boolean_op(&a, &c, BoolOp::Difference);
        let i = boolean_op(&a, &c, BoolOp::Intersection);
        assert!(u.is_closed_manifold(), "cyl case {case} union: {}", u.manifold_report());
        assert!(d.is_closed_manifold(), "cyl case {case} diff: {}", d.manifold_report());
        assert!(i.is_closed_manifold(), "cyl case {case} inter: {}", i.manifold_report());
        approx(u.signed_volume(), va + vc - i.signed_volume(), 0.12);
        approx(d.signed_volume(), va - i.signed_volume(), 0.12);
    }
}

#[test]
fn boolean_empty_mesh_identities() {
    let a = beveled_box(Vec3::ONE, 0.0, 0);
    let empty = ShapeMesh::new();
    approx(boolean_op(&a, &empty, BoolOp::Union).signed_volume(), 8.0, 1e-4);
    approx(boolean_op(&a, &empty, BoolOp::Difference).signed_volume(), 8.0, 1e-4);
    assert!(boolean_op(&a, &empty, BoolOp::Intersection).is_empty());
    assert!(boolean_op(&empty, &a, BoolOp::Difference).is_empty());
}

#[test]
fn dsl_prompt_example_builds_closed_beveled_box_with_hole() {
    let m = eval_dsl("box 2 1 3 bevel 0.1 | minus cylinder 0.4 2 at 0 0 1").unwrap();
    assert!(m.is_closed_manifold(), "DSL example: {}", m.manifold_report());
    assert!(m.signed_volume() > 4.0 && m.signed_volume() < 6.0);
}

#[test]
fn dsl_chained_union_intersect_and_transforms() {
    let m = eval_dsl("box 2 2 2 | union box 2 2 2 at 1 0 0 | intersect box 4 1 2 rot 0 0 0").unwrap();
    assert!(m.is_closed_manifold());
    approx(m.signed_volume(), 6.0, 0.1);
}

#[test]
fn dsl_supports_all_primitive_keywords() {
    for expr in [
        "box 1 2 3",
        "sphere 0.8 subdiv 1",
        "capsule 0.4 1.0",
        "cylinder 0.5 2.0",
        "cone 0.5 1.5",
        "torus 1.2 0.3",
        "stairs 2 1.5 3 4",
        "arch 3 4 0.6 0.5",
        "panel 2 1 0.2 0.15",
    ] {
        let m = eval_dsl(expr).unwrap();
        assert!(m.is_closed_manifold(), "DSL failed closed check for `{expr}`");
    }
}

#[test]
fn dsl_rejects_bad_syntax_and_hostile_numbers() {
    for bad in [
        "",
        "   ",
        "pyramid 1 2",
        "box -1 1 1",
        "box NaN 1 1",
        "box 1 1",
        "box 1 1 1 | xor sphere 1",
        "box 1 1 1 scale 0 1 1",
        "sphere 1 bogustok",
    ] {
        assert!(eval_dsl(bad).is_err(), "expected error for `{bad}`");
    }
}

#[test]
fn weld_drops_degenerate_triangles() {
    let mut m = ShapeMesh::new();
    m.positions = vec![Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), Vec3::ZERO];
    m.indices = vec![0, 1, 2, 0, 3, 1];
    let w = m.weld(1e-4);
    assert_eq!(w.tri_count(), 1);
}
