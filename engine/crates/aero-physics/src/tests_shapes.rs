//! 3D shape-vs-shape contact truth tests (normals, depths, symmetry) and rays vs sampled SDF.

use crate::collide::collide_shapes;
use crate::gjk::gjk_epa;
use crate::heightfield::HeightField;
use crate::hull::ConvexHull;
use crate::queries::raycast_shape;
use crate::shape::{CompoundChild, Shape};
use crate::trimesh::TriMesh;
use aero_math::{Quat, Ray, Vec3};

fn make_hull() -> Shape {
    let pts = [
        Vec3::new(-0.5, -0.4, -0.5), Vec3::new(0.5, -0.4, -0.5),
        Vec3::new(0.5, -0.4, 0.5), Vec3::new(-0.5, -0.4, 0.5),
        Vec3::new(-0.35, 0.5, -0.35), Vec3::new(0.35, 0.5, -0.35),
        Vec3::new(0.35, 0.5, 0.35), Vec3::new(-0.35, 0.5, 0.35),
    ];
    Shape::ConvexHull(ConvexHull::from_points(&pts).unwrap().into())
}

fn make_flat_mesh() -> Shape {
    let verts = vec![
        Vec3::new(-3.0, 0.0, -3.0), Vec3::new(3.0, 0.0, -3.0),
        Vec3::new(3.0, 0.0, 3.0), Vec3::new(-3.0, 0.0, 3.0),
    ];
    let tris = vec![[0, 3, 2], [0, 2, 1]];
    Shape::TriMesh(TriMesh::new(verts, tris).unwrap())
}

fn make_flat_hf() -> Shape {
    Shape::HeightField(HeightField::new(4, 4, 2.0, 2.0, vec![0.0; 16]).unwrap())
}

fn make_compound() -> Shape {
    Shape::Compound(vec![
        CompoundChild {
            shape: Shape::Sphere { radius: 0.35 },
            offset: Vec3::new(-0.25, 0.0, 0.0),
            rotation: Quat::IDENTITY,
        },
        CompoundChild {
            shape: Shape::Box { half: Vec3::splat(0.3) },
            offset: Vec3::new(0.3, 0.0, 0.0),
            rotation: Quat::from_axis_angle(Vec3::Y, 0.3),
        },
    ])
}

/// Slow signed distance for convex shapes (used to validate raycasts).
fn sdf_convex(sh: &Shape, p: Vec3, pos: Vec3, rot: Quat) -> f32 {
    let lp = rot.conjugate() * (p - pos);
    match *sh {
        Shape::Sphere { radius } => lp.length() - radius,
        Shape::Box { half } => {
            let q = Vec3::new(lp.x.abs() - half.x, lp.y.abs() - half.y, lp.z.abs() - half.z);
            let outside = Vec3::new(q.x.max(0.0), q.y.max(0.0), q.z.max(0.0)).length();
            let inside = q.x.max(q.y).max(q.z).min(0.0);
            outside + inside
        }
        Shape::Capsule { half_height, radius } => {
            let cy = lp.y.clamp(-half_height, half_height);
            (lp - Vec3::new(0.0, cy, 0.0)).length() - radius
        }
        Shape::Cylinder { half_height, radius } => {
            let r = (lp.x * lp.x + lp.z * lp.z).sqrt() - radius;
            let y = lp.y.abs() - half_height;
            Vec3::new(r.max(0.0), y.max(0.0), 0.0).length() + r.max(y).min(0.0)
        }
        Shape::ConvexHull(ref h) => {
            let mut max_d = f32::MIN;
            for i in 0..h.normals.len() {
                let d = h.normals[i].dot(lp) - h.offsets[i];
                if d > max_d { max_d = d; }
            }
            max_d
        }
        _ => f32::MAX,
    }
}

/// Checks `collide(A,B)` vs negated `collide(B,A)` (presence, depth, unit normal, direction).
fn check_pair_symmetry(sa: &Shape, pa: Vec3, ra: Quat, sb: &Shape, pb: Vec3, rb: Quat) {
    let mut m_ab = Vec::new();
    let mut m_ba = Vec::new();
    collide_shapes(sa, pa, ra, sb, pb, rb, 0.0, &mut m_ab);
    collide_shapes(sb, pb, rb, sa, pa, ra, 0.0, &mut m_ba);
    assert_eq!(m_ab.is_empty(), m_ba.is_empty(), "symmetry presence mismatch");
    if m_ab.is_empty() { return; }
    let d_ab = m_ab.iter().flat_map(|m| m.points[..m.count].iter().map(|p| p.separation))
        .fold(f32::MAX, f32::min);
    let d_ba = m_ba.iter().flat_map(|m| m.points[..m.count].iter().map(|p| p.separation))
        .fold(f32::MAX, f32::min);
    assert!((d_ab - d_ba).abs() < 0.04, "depth symmetry mismatch: {d_ab} vs {d_ba}");
    assert!((m_ab[0].normal.dot(m_ba[0].normal) + 1.0).abs() < 0.2, "normal not negated");
    assert!((m_ab[0].normal.length() - 1.0).abs() < 1e-3, "normal not unit length");
}

/// Checks analytical/narrowphase pair depth and normal against plain GJK/EPA reference.
fn check_pair_vs_gjk(sa: &Shape, pa: Vec3, ra: Quat, sb: &Shape, pb: Vec3, rb: Quat) {
    check_pair_symmetry(sa, pa, ra, sb, pb, rb);
    let mut ms = Vec::new();
    collide_shapes(sa, pa, ra, sb, pb, rb, 0.0, &mut ms);
    let ref_g = gjk_epa(sa, pa, ra, sb, pb, rb);
    assert!(!ms.is_empty(), "narrowphase missed contact (gjk d={})", ref_g.distance);
    let d = ms[0].points[..ms[0].count].iter().map(|p| p.separation).fold(f32::MAX, f32::min);
    assert!(
        (d - ref_g.distance).abs() < 0.05,
        "depth mismatch: np={d} vs gjk={}", ref_g.distance,
    );
    assert!(
        ms[0].normal.dot(ref_g.normal) > 0.85,
        "normal mismatch: np={:?} vs gjk={:?}", ms[0].normal, ref_g.normal,
    );
}

fn check_ray_vs_sdf(sh: &Shape, pos: Vec3, rot: Quat, orig: Vec3, dir: Vec3, max_t: f32) {
    let ray = Ray { origin: orig, direction: dir };
    let got = raycast_shape(sh, pos, rot, &ray, max_t);
    let steps = 4000;
    let mut ref_t = None;
    for k in 0..=steps {
        let t = k as f32 / steps as f32 * max_t;
        if sdf_convex(sh, orig + dir * t, pos, rot) <= 0.0 {
            ref_t = Some(t);
            break;
        }
    }
    match (got, ref_t) {
        (Some((gt, gn)), Some(rt)) => {
            assert!((gt - rt).abs() < 0.04, "ray t mismatch: got {gt}, ref {rt}");
            assert!((gn.length() - 1.0).abs() < 1e-3);
        }
        (None, None) => {}
        (g, r) => panic!("ray hit mismatch: got {g:?}, ref {r:?}"),
    }
}

#[test]
fn pair_sphere_sphere_vs_gjk() {
    let a = Shape::sphere(0.5).unwrap();
    let b = Shape::sphere(0.6).unwrap();
    check_pair_vs_gjk(&a, Vec3::ZERO, Quat::IDENTITY, &b, Vec3::new(0.9, 0.0, 0.0), Quat::IDENTITY);
}

#[test]
fn pair_sphere_box_vs_gjk() {
    let s = Shape::sphere(0.4).unwrap();
    let b = Shape::cuboid(Vec3::new(0.6, 0.5, 0.4)).unwrap();
    let r = Quat::from_euler(0.2, 0.4, -0.1);
    check_pair_vs_gjk(&s, Vec3::new(0.0, 0.72, 0.0), Quat::IDENTITY, &b, Vec3::ZERO, r);
}

#[test]
fn pair_sphere_capsule_vs_gjk() {
    let s = Shape::sphere(0.4).unwrap();
    let c = Shape::capsule(0.6, 0.3).unwrap();
    let r = Quat::from_euler(0.3, 0.0, 0.2);
    check_pair_vs_gjk(&s, Vec3::new(0.55, 0.1, 0.0), Quat::IDENTITY, &c, Vec3::ZERO, r);
}

#[test]
fn pair_sphere_cylinder_vs_gjk() {
    let s = Shape::sphere(0.4).unwrap();
    let cy = Shape::cylinder(0.5, 0.4).unwrap();
    check_pair_vs_gjk(&s, Vec3::new(0.65, 0.0, 0.0), Quat::IDENTITY, &cy, Vec3::ZERO, Quat::IDENTITY);
}

#[test]
fn pair_sphere_hull_vs_gjk() {
    let s = Shape::sphere(0.35).unwrap();
    let h = make_hull();
    check_pair_vs_gjk(&s, Vec3::new(0.0, 0.7, 0.0), Quat::IDENTITY, &h, Vec3::ZERO, Quat::IDENTITY);
}

#[test]
fn pair_box_box_vs_gjk() {
    let a = Shape::cuboid(Vec3::splat(0.5)).unwrap();
    let b = Shape::cuboid(Vec3::new(0.6, 0.4, 0.5)).unwrap();
    check_pair_vs_gjk(&a, Vec3::new(0.0, 0.75, 0.0), Quat::IDENTITY, &b, Vec3::ZERO, Quat::IDENTITY);
    let r = Quat::from_euler(0.25, 0.35, -0.15);
    check_pair_vs_gjk(&a, Vec3::new(0.2, 0.85, 0.1), r, &b, Vec3::ZERO, Quat::IDENTITY);
}

#[test]
fn pair_box_capsule_vs_gjk() {
    let b = Shape::cuboid(Vec3::splat(0.5)).unwrap();
    let c = Shape::capsule(0.5, 0.25).unwrap();
    let r = Quat::from_euler(0.1, 0.2, 0.3);
    check_pair_vs_gjk(&b, Vec3::ZERO, Quat::IDENTITY, &c, Vec3::new(0.6, 0.1, 0.0), r);
}

#[test]
fn pair_box_cylinder_vs_gjk() {
    let b = Shape::cuboid(Vec3::splat(0.5)).unwrap();
    let cy = Shape::cylinder(0.5, 0.35).unwrap();
    check_pair_vs_gjk(&b, Vec3::ZERO, Quat::IDENTITY, &cy, Vec3::new(0.0, 0.85, 0.0), Quat::IDENTITY);
}

#[test]
fn pair_box_hull_vs_gjk() {
    let b = Shape::cuboid(Vec3::splat(0.5)).unwrap();
    let h = make_hull();
    let r = Quat::from_euler(0.0, 0.4, 0.1);
    check_pair_vs_gjk(&b, Vec3::new(0.0, 0.82, 0.0), Quat::IDENTITY, &h, Vec3::ZERO, r);
}

#[test]
fn pair_capsule_capsule_vs_gjk() {
    let a = Shape::capsule(0.5, 0.25).unwrap();
    let b = Shape::capsule(0.4, 0.3).unwrap();
    let ra = Quat::from_euler(0.2, 0.0, 0.1);
    let rb = Quat::from_euler(-0.1, 0.3, 0.2);
    check_pair_vs_gjk(&a, Vec3::ZERO, ra, &b, Vec3::new(0.4, 0.05, 0.0), rb);
}

#[test]
fn pair_capsule_cylinder_vs_gjk() {
    let cap = Shape::capsule(0.4, 0.25).unwrap();
    let cy = Shape::cylinder(0.5, 0.35).unwrap();
    check_pair_vs_gjk(&cap, Vec3::new(0.48, 0.0, 0.0), Quat::IDENTITY, &cy, Vec3::ZERO, Quat::IDENTITY);
}

#[test]
fn pair_capsule_hull_vs_gjk() {
    let cap = Shape::capsule(0.4, 0.25).unwrap();
    let h = make_hull();
    check_pair_vs_gjk(&cap, Vec3::new(0.0, 0.9, 0.0), Quat::IDENTITY, &h, Vec3::ZERO, Quat::IDENTITY);
}

#[test]
fn pair_cylinder_cylinder_vs_gjk() {
    let a = Shape::cylinder(0.5, 0.4).unwrap();
    let b = Shape::cylinder(0.4, 0.45).unwrap();
    check_pair_vs_gjk(&a, Vec3::ZERO, Quat::IDENTITY, &b, Vec3::new(0.7, 0.0, 0.0), Quat::IDENTITY);
}

#[test]
fn pair_cylinder_hull_vs_gjk() {
    let cy = Shape::cylinder(0.5, 0.35).unwrap();
    let h = make_hull();
    check_pair_vs_gjk(&cy, Vec3::new(0.0, 0.85, 0.0), Quat::IDENTITY, &h, Vec3::ZERO, Quat::IDENTITY);
}

#[test]
fn pair_hull_hull_vs_gjk() {
    let h = make_hull();
    let r = Quat::from_euler(0.15, 0.3, -0.1);
    check_pair_vs_gjk(&h, Vec3::new(0.0, 0.72, 0.0), r, &h, Vec3::ZERO, Quat::IDENTITY);
}

#[test]
fn pair_convex_vs_trimesh_symmetry_and_depth() {
    let mesh = make_flat_mesh();
    let shapes = [
        (Shape::sphere(0.4).unwrap(), 0.25f32, -0.15f32),
        (Shape::cuboid(Vec3::splat(0.4)).unwrap(), 0.25, -0.15),
        (Shape::capsule(0.3, 0.2).unwrap(), 0.35, -0.15),
        (Shape::cylinder(0.4, 0.3).unwrap(), 0.25, -0.15),
        (make_hull(), 0.25, -0.15),
    ];
    for (sh, y, expect_d) in shapes {
        check_pair_symmetry(&sh, Vec3::new(0.0, y, 0.0), Quat::IDENTITY, &mesh, Vec3::ZERO, Quat::IDENTITY);
        let mut ms = Vec::new();
        let pos = Vec3::new(0.0, y, 0.0);
        collide_shapes(&sh, pos, Quat::IDENTITY, &mesh, Vec3::ZERO, Quat::IDENTITY, 0.0, &mut ms);
        let d = ms.iter().flat_map(|m| m.points[..m.count].iter().map(|p| p.separation))
            .fold(f32::MAX, f32::min);
        assert!((d - expect_d).abs() < 0.05, "trimesh depth {d} vs {expect_d}");
        assert!(ms[0].normal.y < -0.95, "expected downward normal A->B, got {:?}", ms[0].normal);
    }
}

#[test]
fn pair_convex_vs_heightfield_symmetry_and_depth() {
    let hf = make_flat_hf();
    let shapes = [
        (Shape::sphere(0.4).unwrap(), 0.25f32, -0.15f32),
        (Shape::cuboid(Vec3::splat(0.4)).unwrap(), 0.25, -0.15),
        (Shape::capsule(0.3, 0.2).unwrap(), 0.35, -0.15),
        (Shape::cylinder(0.4, 0.3).unwrap(), 0.25, -0.15),
        (make_hull(), 0.25, -0.15),
    ];
    for (sh, y, expect_d) in shapes {
        check_pair_symmetry(&sh, Vec3::new(0.0, y, 0.0), Quat::IDENTITY, &hf, Vec3::ZERO, Quat::IDENTITY);
        let mut ms = Vec::new();
        let pos = Vec3::new(0.0, y, 0.0);
        collide_shapes(&sh, pos, Quat::IDENTITY, &hf, Vec3::ZERO, Quat::IDENTITY, 0.0, &mut ms);
        let d = ms.iter().flat_map(|m| m.points[..m.count].iter().map(|p| p.separation))
            .fold(f32::MAX, f32::min);
        assert!((d - expect_d).abs() < 0.05, "hf depth {d} vs {expect_d}");
        assert!(ms[0].normal.y < -0.95, "expected downward normal A->B, got {:?}", ms[0].normal);
    }
}

#[test]
fn pair_compound_vs_compound_and_world_shapes() {
    let c = make_compound();
    check_pair_symmetry(&c, Vec3::ZERO, Quat::IDENTITY, &c, Vec3::new(0.7, 0.0, 0.0), Quat::IDENTITY);
    let mesh = make_flat_mesh();
    let hf = make_flat_hf();
    check_pair_symmetry(&c, Vec3::new(0.0, 0.15, 0.0), Quat::IDENTITY, &mesh, Vec3::ZERO, Quat::IDENTITY);
    check_pair_symmetry(&c, Vec3::new(0.0, 0.15, 0.0), Quat::IDENTITY, &hf, Vec3::ZERO, Quat::IDENTITY);
}

#[test]
fn ray_sphere_vs_sampled() {
    let s = Shape::sphere(0.8).unwrap();
    check_ray_vs_sdf(&s, Vec3::new(1.0, -0.5, 0.2), Quat::IDENTITY, Vec3::new(-3.0, -0.3, 0.1), Vec3::X, 8.0);
    check_ray_vs_sdf(&s, Vec3::new(1.0, -0.5, 0.2), Quat::IDENTITY, Vec3::new(-3.0, 2.0, 0.0), Vec3::X, 8.0);
}

#[test]
fn ray_box_vs_sampled() {
    let b = Shape::cuboid(Vec3::new(0.6, 0.8, 0.5)).unwrap();
    let r = Quat::from_euler(0.3, 0.5, -0.2);
    check_ray_vs_sdf(&b, Vec3::new(0.5, 0.1, -0.2), r, Vec3::new(-3.0, 0.2, 0.0), Vec3::X, 8.0);
    check_ray_vs_sdf(&b, Vec3::new(0.5, 0.1, -0.2), r, Vec3::new(-3.0, 3.0, 0.0), Vec3::X, 8.0);
}

#[test]
fn ray_capsule_vs_sampled() {
    let cap = Shape::capsule(0.6, 0.35).unwrap();
    let r = Quat::from_euler(0.4, 0.2, 0.1);
    check_ray_vs_sdf(&cap, Vec3::ZERO, r, Vec3::new(-3.0, 0.2, 0.0), Vec3::X, 8.0);
    check_ray_vs_sdf(&cap, Vec3::ZERO, r, Vec3::new(0.0, 3.0, 0.1), -Vec3::Y, 8.0);
}

#[test]
fn ray_cylinder_vs_sampled() {
    let cy = Shape::cylinder(0.7, 0.4).unwrap();
    let r = Quat::from_euler(0.2, -0.3, 0.25);
    check_ray_vs_sdf(&cy, Vec3::ZERO, r, Vec3::new(-3.0, 0.1, 0.0), Vec3::X, 8.0);
    check_ray_vs_sdf(&cy, Vec3::ZERO, r, Vec3::new(0.0, 3.0, 0.0), -Vec3::Y, 8.0);
}

#[test]
fn ray_hull_vs_sampled() {
    let h = make_hull();
    let r = Quat::from_euler(0.3, 0.4, -0.2);
    check_ray_vs_sdf(&h, Vec3::new(0.2, 0.1, 0.0), r, Vec3::new(-3.0, 0.2, 0.0), Vec3::X, 8.0);
    check_ray_vs_sdf(&h, Vec3::new(0.2, 0.1, 0.0), r, Vec3::new(-3.0, 3.0, 0.0), Vec3::X, 8.0);
}

#[test]
fn ray_trimesh_and_heightfield() {
    let mesh = make_flat_mesh();
    let r = Ray { origin: Vec3::new(0.5, 4.0, -0.5), direction: -Vec3::Y };
    let hm = raycast_shape(&mesh, Vec3::ZERO, Quat::IDENTITY, &r, 10.0).unwrap();
    assert!((hm.0 - 4.0).abs() < 1e-3 && hm.1.y > 0.99);
    let hf = make_flat_hf();
    let hh = raycast_shape(&hf, Vec3::ZERO, Quat::IDENTITY, &r, 10.0).unwrap();
    assert!((hh.0 - 4.0).abs() < 1e-3 && hh.1.y > 0.99);
}

#[test]
fn ray_compound_and_ignore_filter() {
    let mut w = crate::World::new(crate::WorldSettings::default());
    let sh = w.add_shape(make_compound());
    let b = w.add_body(crate::BodyDesc::static_body(sh, Vec3::ZERO)).unwrap();
    let f = crate::QueryFilter::default();
    let h = w.raycast(&Ray { origin: Vec3::new(-4.0, 0.0, 0.0), direction: Vec3::X }, 10.0, &f).unwrap();
    assert_eq!(h.body, b);
    assert!((h.t - 3.4).abs() < 0.02);
    let mut fi = f;
    fi.ignore_body = b;
    assert!(w.raycast(&Ray { origin: Vec3::new(-4.0, 0.0, 0.0), direction: Vec3::X }, 10.0, &fi).is_none());
}

#[test]
fn edges_that_meet_are_found_as_well_as_by_trying_all() {
    // Two turned boxes, once as boxes and once as hulls, come together from every side. How far apart they are has to
    // be the most that any direction shows.
    use crate::collide::collide_shapes;
    let half = Vec3::new(0.5, 0.3, 0.2);
    let hull = Shape::ConvexHull(ConvexHull::from_points(&(0..8).map(|i| Vec3::new([-0.5, 0.5][i & 1], [-0.3, 0.3][i >> 1 & 1], [-0.2, 0.2][i >> 2])).collect::<Vec<_>>()).unwrap().into());
    let mut out = Vec::new();
    let mut by_edge = 0;
    for i in 0..4000u32 {
        let r = |k: u32| ((i.wrapping_mul(2_654_435_761).wrapping_add(k.wrapping_mul(40_503)) >> 7) % 2000) as f32 / 1000.0 - 1.0;
        let turn = |k: u32| Quat { x: r(k), y: r(k + 1), z: r(k + 2), w: r(k + 3) + 0.01 }.normalize();
        let (ta, tb) = (turn(1), turn(5));
        let way = Vec3::new(r(9), r(10), r(11)).normalize_or(Vec3::X);
        let at = way * (0.5 + 0.2 * r(12));
        let reach = |t: Quat, d: Vec3| { let l = t.conjugate() * d; half.x * l.x.abs() + half.y * l.y.abs() + half.z * l.z.abs() };
        let axes = |t: Quat| [t * Vec3::X, t * Vec3::Y, t * Vec3::Z];
        let mut all: Vec<Vec3> = axes(ta).into_iter().chain(axes(tb)).collect();
        let faces = all.iter().map(|d| at.dot(*d).abs() - reach(ta, *d) - reach(tb, *d)).fold(f32::MIN, f32::max);
        for a in axes(ta) {
            all.extend(axes(tb).map(|b| a.cross(b)).into_iter().filter(|c| c.length() > 0.05).map(|c| c.normalize()));
        }
        let most = all.iter().map(|d| at.dot(*d).abs() - reach(ta, *d) - reach(tb, *d)).fold(f32::MIN, f32::max);
        if most > 0.03 || most < -0.15 {
            continue;
        }
        out.clear();
        collide_shapes(&hull, Vec3::ZERO, ta, &hull, at, tb, 0.04, &mut out);
        assert!(!out.is_empty(), "{i}: nothing at {most}");
        let least = out[0].points[..out[0].count].iter().map(|p| p.separation).fold(f32::MAX, f32::min);
        // Faces are preferred a little.
        assert!((least - most).abs() < 0.004 + 0.06 * most.abs() + (most - faces).min(0.01), "{i}: {least} instead of {most}, faces {faces}");
        by_edge += (most > faces + 0.01) as u32;
    }
    assert!(by_edge > 100, "{by_edge}");
}

#[test]
fn a_capsule_deep_in_a_box_goes_out_through_the_nearest_side() {
    let limb = Shape::Capsule { half_height: 0.12, radius: 0.05 };
    let flat = Quat::from_axis_angle(Vec3::Z, 1.5);
    for half in [Vec3::new(1.0, 0.5, 1.0), Vec3::new(2000.0, 0.5, 2000.0)] {
        let floor = Shape::cuboid(half).unwrap();
        let mut all = Vec::new();
        collide_shapes(&limb, Vec3::new(0.3, 0.47, 0.2), flat, &floor, Vec3::ZERO, Quat::IDENTITY, 0.02, &mut all);
        let m = &all[0];
        assert!(m.normal.dot(-Vec3::Y) > 0.999 && m.count == 2, "{:?} with {}", m.normal, m.count);
        let deepest = m.points[..2].iter().map(|p| p.separation).fold(0.0, f32::min);
        assert!((-0.1..-0.08).contains(&deepest), "{deepest}");
    }
}

#[test]
fn deep_overlaps_of_all_shapes_are_found_quickly() {
    let shapes = [
        Shape::Cylinder { half_height: 3.0, radius: 0.3 },
        Shape::Cylinder { half_height: 0.05, radius: 2.0 },
        Shape::Capsule { half_height: 1.0, radius: 0.3 },
        Shape::cuboid(Vec3::new(1.0, 0.1, 3.0)).unwrap(),
        Shape::Sphere { radius: 0.5 },
        make_hull(),
    ];
    let mut seed = 7u32;
    let mut some = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / (1 << 24) as f32 * 2.0 - 1.0
    };
    let start = std::time::Instant::now();
    let mut slowest = 0.0f64;
    for i in 0..60_000 {
        let (a, b) = (&shapes[i % 6], &shapes[i / 6 % 6]);
        // Many lie exactly along each other, where rounding is at its worst.
        let snap = |v: f32| if i % 3 == 0 { (v * 2.0).round() * 0.5 } else { v };
        let at = Vec3::new(snap(some()), snap(some()), snap(some())) * 0.8;
        let turn = Quat::from_euler(snap(some()) * 3.14159, snap(some()) * 3.14159, snap(some()) * 3.14159);
        let mut hit = gjk_epa(a, at, turn, b, Vec3::ZERO, Quat::IDENTITY);
        // The best of a few, since the computer may do something else in between.
        let mut time = f64::MAX;
        for _ in 0..5 {
            let one = std::time::Instant::now();
            hit = gjk_epa(a, at, turn, b, Vec3::ZERO, Quat::IDENTITY);
            time = time.min(one.elapsed().as_secs_f64());
            if time < 0.002 {
                break;
            }
        }
        slowest = slowest.max(time);
        assert!(hit.distance.is_finite() && (hit.normal.length() - 1.0).abs() < 1e-3, "{hit:?}");
    }
    assert!(slowest < 0.02 && start.elapsed().as_secs_f64() < 20.0, "slowest {slowest} s");
    eprintln!("mean {:.2} us, slowest {:.0} us", start.elapsed().as_secs_f64() / 0.06, slowest * 1e6);
}
