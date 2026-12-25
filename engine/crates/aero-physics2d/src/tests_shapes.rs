//! Shape-vs-shape contact truth tests and raycast tests against dense sampled 2D shapes.

use crate::collide::collide_shapes_2d;
use crate::queries::raycast_shape_2d;
use crate::shape::{CompoundChild2D, Polygon2D, Shape2D};
use crate::types::rot2;
use aero_math::{sin_cos, Vec2};

/// Signed distance to a convex 2D shape for dense slow reference checks.
fn sdf_convex(sh: &Shape2D, p: Vec2, pos: Vec2, angle: f32) -> f32 {
    let (s, c) = sin_cos(-angle);
    let lp = rot2(p - pos, c, s);
    match *sh {
        Shape2D::Circle { radius } => lp.length() - radius,
        Shape2D::Capsule { half_height, radius } => {
            let cy = lp.y.clamp(-half_height, half_height);
            (lp - Vec2::new(0.0, cy)).length() - radius
        }
        Shape2D::Polygon(ref poly) => {
            let mut max_d = f32::MIN;
            for i in 0..poly.normals.len() {
                let d = poly.normals[i].dot(lp - poly.vertices[i]);
                if d > max_d { max_d = d; }
            }
            max_d
        }
        _ => f32::MAX,
    }
}

/// Checks symmetry (`collide(A,B)` matches negated `collide(B,A)`) and normal unit length.
fn assert_pair_symmetry(
    sa: &Shape2D, pa: Vec2, aa: f32, sb: &Shape2D, pb: Vec2, ab: f32,
) {
    let (ssa, ca) = sin_cos(aa);
    let (ssb, cb) = sin_cos(ab);
    let mut m_ab = Vec::new();
    let mut m_ba = Vec::new();
    collide_shapes_2d(sa, pa, ca, ssa, sb, pb, cb, ssb, 0.0, &mut m_ab);
    collide_shapes_2d(sb, pb, cb, ssb, sa, pa, ca, ssa, 0.0, &mut m_ba);
    assert_eq!(m_ab.is_empty(), m_ba.is_empty(), "symmetry presence mismatch");
    if m_ab.is_empty() { return; }
    let d_ab = m_ab.iter().flat_map(|m| m.points[..m.count].iter().map(|p| p.separation))
        .fold(f32::MAX, f32::min);
    let d_ba = m_ba.iter().flat_map(|m| m.points[..m.count].iter().map(|p| p.separation))
        .fold(f32::MAX, f32::min);
    assert!((d_ab - d_ba).abs() < 0.03, "depth symmetry mismatch: {d_ab} vs {d_ba}");
    assert!((m_ab[0].normal.dot(m_ba[0].normal) + 1.0).abs() < 0.15, "normal not negated");
    assert!((m_ab[0].normal.length() - 1.0).abs() < 1e-3);
}

fn check_ray_vs_sdf(sh: &Shape2D, pos: Vec2, angle: f32, orig: Vec2, dir: Vec2, max_t: f32) {
    let (s, c) = sin_cos(angle);
    let got = raycast_shape_2d(sh, pos, c, s, orig, dir, max_t);
    let steps = 4000;
    let mut ref_t = None;
    for k in 0..=steps {
        let t = k as f32 / steps as f32 * max_t;
        if sdf_convex(sh, orig + dir * t, pos, angle) <= 0.0 {
            ref_t = Some(t);
            break;
        }
    }
    match (got, ref_t) {
        (Some((gt, gn)), Some(rt)) => {
            assert!((gt - rt).abs() < 0.03, "ray t mismatch: got {gt}, ref {rt}");
            assert!((gn.length() - 1.0).abs() < 1e-3);
        }
        (None, None) => {}
        (g, r) => panic!("ray hit mismatch: got {g:?}, ref {r:?}"),
    }
}

#[test]
fn pair_circle_circle_vs_reference() {
    let a = Shape2D::circle(0.5).unwrap();
    let b = Shape2D::circle(0.7).unwrap();
    assert_pair_symmetry(&a, Vec2::ZERO, 0.0, &b, Vec2::new(1.0, 0.0), 0.0);
    let mut ms = Vec::new();
    collide_shapes_2d(&a, Vec2::ZERO, 1.0, 0.0, &b, Vec2::new(1.0, 0.0), 1.0, 0.0, 0.0, &mut ms);
    assert!((ms[0].points[0].separation - (-0.2)).abs() < 1e-4);
    assert!((ms[0].normal - Vec2::X).length() < 1e-4);
}

#[test]
fn pair_circle_capsule_vs_reference() {
    let a = Shape2D::circle(0.4).unwrap();
    let b = Shape2D::capsule(0.6, 0.3).unwrap();
    assert_pair_symmetry(&a, Vec2::new(0.5, 0.2), 0.0, &b, Vec2::ZERO, 0.3);
    let mut ms = Vec::new();
    collide_shapes_2d(&a, Vec2::new(0.55, 0.0), 1.0, 0.0, &b, Vec2::ZERO, 1.0, 0.0, 0.0, &mut ms);
    assert!((ms[0].points[0].separation - (-0.15)).abs() < 1e-3);
    assert!(ms[0].normal.x < -0.99);
}

#[test]
fn pair_capsule_capsule_vs_reference() {
    let a = Shape2D::capsule(0.5, 0.25).unwrap();
    let b = Shape2D::capsule(0.5, 0.3).unwrap();
    assert_pair_symmetry(&a, Vec2::ZERO, 0.2, &b, Vec2::new(0.4, 0.1), -0.4);
    let mut ms = Vec::new();
    collide_shapes_2d(&a, Vec2::ZERO, 1.0, 0.0, &b, Vec2::new(0.45, 0.0), 1.0, 0.0, 0.0, &mut ms);
    assert!((ms[0].points[0].separation - (-0.1)).abs() < 1e-3);
}

#[test]
fn pair_circle_polygon_vs_reference() {
    let c = Shape2D::circle(0.4).unwrap();
    let p = Shape2D::box_shape(Vec2::new(0.8, 0.5)).unwrap();
    assert_pair_symmetry(&c, Vec2::new(0.0, 0.75), 0.0, &p, Vec2::ZERO, 0.0);
    assert_pair_symmetry(&c, Vec2::new(0.9, 0.6), 0.0, &p, Vec2::ZERO, 0.4);
    let mut ms = Vec::new();
    collide_shapes_2d(&c, Vec2::new(0.0, 0.75), 1.0, 0.0, &p, Vec2::ZERO, 1.0, 0.0, 0.0, &mut ms);
    assert!((ms[0].points[0].separation - (-0.15)).abs() < 1e-3);
    assert!(ms[0].normal.y < -0.99);
}

#[test]
fn pair_capsule_polygon_vs_reference() {
    let cap = Shape2D::capsule(0.4, 0.25).unwrap();
    let poly = Shape2D::Polygon(Polygon2D::from_points(&[
        Vec2::new(-0.7, -0.5), Vec2::new(0.7, -0.5),
        Vec2::new(0.9, 0.2), Vec2::new(0.0, 0.6), Vec2::new(-0.8, 0.2),
    ]).unwrap());
    assert_pair_symmetry(&cap, Vec2::new(0.1, 0.9), 0.5, &poly, Vec2::ZERO, 0.1);
}

#[test]
fn pair_polygon_polygon_vs_reference() {
    let a = Shape2D::box_shape(Vec2::new(0.5, 0.5)).unwrap();
    let b = Shape2D::Polygon(Polygon2D::from_points(&[
        Vec2::new(-0.6, -0.4), Vec2::new(0.6, -0.4),
        Vec2::new(0.4, 0.5), Vec2::new(-0.5, 0.4),
    ]).unwrap());
    assert_pair_symmetry(&a, Vec2::new(0.0, 0.75), 0.0, &b, Vec2::ZERO, 0.0);
    assert_pair_symmetry(&a, Vec2::new(0.2, 0.7), 0.25, &b, Vec2::ZERO, -0.15);
    let mut ms = Vec::new();
    collide_shapes_2d(&a, Vec2::new(0.0, 0.8), 1.0, 0.0, &a, Vec2::ZERO, 1.0, 0.0, 0.0, &mut ms);
    assert_eq!(ms[0].count, 2, "stacked boxes need 2 manifold points");
    assert!((ms[0].points[0].separation - (-0.2)).abs() < 1e-3);
}

#[test]
fn pair_circle_segment_vs_reference() {
    let c = Shape2D::circle(0.5).unwrap();
    let s = Shape2D::Segment { a: Vec2::new(-2.0, 0.0), b: Vec2::new(2.0, 0.0) };
    assert_pair_symmetry(&c, Vec2::new(0.0, 0.35), 0.0, &s, Vec2::ZERO, 0.0);
    let mut ms = Vec::new();
    collide_shapes_2d(&c, Vec2::new(0.0, 0.35), 1.0, 0.0, &s, Vec2::ZERO, 1.0, 0.0, 0.0, &mut ms);
    assert!((ms[0].points[0].separation - (-0.15)).abs() < 1e-3);
}

#[test]
fn pair_capsule_segment_vs_reference() {
    let cap = Shape2D::capsule(0.4, 0.2).unwrap();
    let seg = Shape2D::Segment { a: Vec2::new(-2.0, 0.0), b: Vec2::new(2.0, 0.0) };
    assert_pair_symmetry(&cap, Vec2::new(0.0, 0.5), 0.0, &seg, Vec2::ZERO, 0.0);
}

#[test]
fn pair_polygon_segment_vs_reference() {
    let bx = Shape2D::box_shape(Vec2::splat(0.5)).unwrap();
    let seg = Shape2D::Segment { a: Vec2::new(-2.0, 0.0), b: Vec2::new(2.0, 0.0) };
    assert_pair_symmetry(&bx, Vec2::new(0.0, 0.4), 0.0, &seg, Vec2::ZERO, 0.0);
}

#[test]
fn pair_convex_chain_vs_reference() {
    let chain = Shape2D::chain(
        &[Vec2::new(-2.0, 0.0), Vec2::new(0.0, 0.0), Vec2::new(2.0, 0.0)],
        false, true,
    ).unwrap();
    for sh in [
        Shape2D::circle(0.3).unwrap(),
        Shape2D::capsule(0.25, 0.2).unwrap(),
        Shape2D::box_shape(Vec2::splat(0.3)).unwrap(),
    ] {
        assert_pair_symmetry(&sh, Vec2::new(0.0, 0.2), 0.0, &chain, Vec2::ZERO, 0.0);
    }
}

#[test]
fn pair_convex_one_way_vs_reference() {
    let ow = Shape2D::one_way(Vec2::new(-2.0, 0.0), Vec2::new(2.0, 0.0)).unwrap();
    let c = Shape2D::circle(0.3).unwrap();
    assert_pair_symmetry(&c, Vec2::new(0.0, 0.2), 0.0, &ow, Vec2::ZERO, 0.0);
    let mut ms = Vec::new();
    collide_shapes_2d(&c, Vec2::new(0.0, -0.4), 1.0, 0.0, &ow, Vec2::ZERO, 1.0, 0.0, 0.0, &mut ms);
    assert!(ms.is_empty(), "one-way platform should ignore shapes deeply below");
}

#[test]
fn pair_compound_vs_compound_symmetry() {
    let mk = || Shape2D::Compound(vec![
        CompoundChild2D {
            shape: Shape2D::circle(0.3).unwrap(), offset: Vec2::new(-0.2, 0.0), angle: 0.0,
        },
        CompoundChild2D {
            shape: Shape2D::box_shape(Vec2::splat(0.25)).unwrap(),
            offset: Vec2::new(0.3, 0.0),
            angle: 0.2,
        },
    ]);
    let (a, b) = (mk(), mk());
    assert_pair_symmetry(&a, Vec2::ZERO, 0.1, &b, Vec2::new(0.6, 0.1), -0.2);
}

#[test]
fn ray_circle_vs_sampled() {
    let c = Shape2D::circle(0.8).unwrap();
    check_ray_vs_sdf(&c, Vec2::new(1.0, -0.5), 0.0, Vec2::new(-3.0, -0.3), Vec2::X, 8.0);
    check_ray_vs_sdf(&c, Vec2::new(1.0, -0.5), 0.0, Vec2::new(-3.0, 2.0), Vec2::X, 8.0);
}

#[test]
fn ray_capsule_vs_sampled() {
    let cap = Shape2D::capsule(0.7, 0.35).unwrap();
    check_ray_vs_sdf(&cap, Vec2::ZERO, 0.5, Vec2::new(-3.0, 0.2), Vec2::X, 8.0);
    check_ray_vs_sdf(&cap, Vec2::ZERO, 0.5, Vec2::new(0.0, 3.0), -Vec2::Y, 8.0);
}

#[test]
fn ray_polygon_vs_sampled() {
    let p = Shape2D::Polygon(Polygon2D::from_points(&[
        Vec2::new(-1.0, -0.5), Vec2::new(1.0, -0.6),
        Vec2::new(0.8, 0.7), Vec2::new(-0.7, 0.9),
    ]).unwrap());
    check_ray_vs_sdf(&p, Vec2::new(0.5, 0.2), 0.6, Vec2::new(-4.0, 0.3), Vec2::X, 10.0);
    check_ray_vs_sdf(&p, Vec2::new(0.5, 0.2), 0.6, Vec2::new(-4.0, 5.0), Vec2::X, 10.0);
}

#[test]
fn ray_segment_chain_one_way_vs_sampled() {
    let seg = Shape2D::Segment { a: Vec2::new(-2.0, 0.0), b: Vec2::new(2.0, 0.0) };
    let h = raycast_shape_2d(&seg, Vec2::ZERO, 1.0, 0.0, Vec2::new(0.5, 3.0), -Vec2::Y, 10.0).unwrap();
    assert!((h.0 - 3.0).abs() < 1e-4 && h.1.y > 0.99);
    let ch = Shape2D::chain(&[Vec2::new(-2.0, 0.0), Vec2::ZERO, Vec2::new(2.0, 1.0)], false, true).unwrap();
    let hc = raycast_shape_2d(&ch, Vec2::ZERO, 1.0, 0.0, Vec2::new(1.0, 3.0), -Vec2::Y, 10.0).unwrap();
    assert!((hc.0 - 2.5).abs() < 1e-3);
    let ow = Shape2D::one_way(Vec2::new(-2.0, 1.0), Vec2::new(2.0, 1.0)).unwrap();
    let ho = raycast_shape_2d(&ow, Vec2::ZERO, 1.0, 0.0, Vec2::new(0.0, 4.0), -Vec2::Y, 10.0).unwrap();
    assert!((ho.0 - 3.0).abs() < 1e-4);
}

#[test]
fn ray_compound_and_filter() {
    let mut w = crate::World2D::new(crate::WorldSettings2D::default());
    let sh = w.add_shape(Shape2D::Compound(vec![
        CompoundChild2D { shape: Shape2D::circle(0.5).unwrap(), offset: Vec2::new(-1.0, 0.0), angle: 0.0 },
        CompoundChild2D { shape: Shape2D::circle(0.5).unwrap(), offset: Vec2::new(1.0, 0.0), angle: 0.0 },
    ]));
    let b = w.add_body(crate::BodyDesc2D::static_body(sh, Vec2::ZERO)).unwrap();
    let f = crate::QueryFilter2D::default();
    let h = w.raycast(Vec2::new(-4.0, 0.0), Vec2::X, 10.0, &f).unwrap();
    assert_eq!(h.body, b);
    assert!((h.t - 2.5).abs() < 1e-3);
    let mut fi = f;
    fi.ignore_body = b;
    assert!(w.raycast(Vec2::new(-4.0, 0.0), Vec2::X, 10.0, &fi).is_none());
}
