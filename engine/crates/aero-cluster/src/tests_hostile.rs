//! Hostile input tests for `aero-cluster`: degenerate, duplicates, huge fan, NaN, non-manifold.
use crate::types::Shape;
use aero_jobs::Pool;
use aero_math::{Vec2, Vec3, Vec4};

#[test]
fn rejects_empty_and_nan_positions_and_bad_indices() {
    assert!(Shape::default().cut().is_err());

    let mut s = Shape::new(
        vec![Vec3::ZERO, Vec3::new(f32::NAN, 0.0, 0.0), Vec3::Y],
        vec![Vec3::Z; 3],
        vec![Vec2::ZERO; 3],
        vec![[0, 1, 2]],
    );
    assert!(s.cut().is_err());

    s.positions[1] = Vec3::X;
    s.triangles[0] = [0, 1, 99];
    assert!(s.cut().is_err());

    s.triangles[0] = [0, 1, 2];
    s.normals.pop();
    assert!(s.cut().is_err());
}

#[test]
fn handles_single_triangle_zero_area_duplicates_and_nan_attrs() {
    // One triangle with NaN normal, NaN uv, NaN color, NaN skin weights.
    let mut one = Shape::new(
        vec![Vec3::ZERO, Vec3::X, Vec3::Y],
        vec![Vec3::new(f32::NAN, 0.0, 0.0), Vec3::ZERO, Vec3::Z],
        vec![Vec2::new(f32::INFINITY, 0.0), Vec2::X, Vec2::Y],
        vec![[0, 1, 2]],
    );
    one.colors = vec![Vec4::new(f32::NAN, 0.5, 0.5, 1.0); 3];
    one.joints = vec![[0, 1, 0, 0]; 3];
    one.weights = vec![Vec4::new(f32::NAN, -1.0, 0.0, 0.0); 3];
    let cut = one.cut().unwrap();
    assert_eq!(cut.clusters.len(), 1);
    assert!(cut.clusters[0].sphere.is_finite());
    assert!(cut.weights[0].is_finite());

    // Zero-area and duplicate-vertex triangles mixed with one valid triangle.
    let deg = Shape::new(
        vec![Vec3::ZERO, Vec3::ZERO, Vec3::X, Vec3::new(2.0, 0.0, 0.0), Vec3::Y],
        vec![Vec3::Z; 5],
        vec![Vec2::ZERO; 5],
        vec![[0, 0, 0], [0, 1, 2], [0, 2, 3], [0, 2, 4]],
    );
    let dcut = deg.cut().unwrap();
    assert!(!dcut.clusters.is_empty());
    assert!(dcut.clusters.iter().all(|c| c.sphere.is_finite()));
}

#[test]
fn handles_huge_vertex_fan_and_non_manifold_edges() {
    // Huge fan: 4096 triangles all sharing vertex 0.
    let fan_n = 4096u32;
    let mut pos = vec![Vec3::ZERO];
    for i in 0..=fan_n {
        let a = i as f32 * aero_math::TAU / fan_n as f32;
        pos.push(Vec3::new(aero_math::cos(a), aero_math::sin(a), 0.0));
    }
    let mut tris = Vec::with_capacity(fan_n as usize);
    for i in 0..fan_n {
        tris.push([0, i + 1, i + 2]);
    }
    let fan = Shape::new(
        pos.clone(),
        vec![Vec3::Z; pos.len()],
        vec![Vec2::ZERO; pos.len()],
        tris,
    );
    let fcut = fan.cut_parallel(&Pool::new(4)).unwrap();
    assert!(!fcut.clusters.is_empty());
    assert!(fcut.clusters.iter().all(|c| c.sphere.is_finite()));

    // Non-manifold edge: 4 triangles sharing edge (0, 1).
    let nm = Shape::new(
        vec![
            Vec3::ZERO,
            Vec3::X,
            Vec3::new(0.5, 1.0, 0.0),
            Vec3::new(0.5, -1.0, 0.0),
            Vec3::new(0.5, 0.0, 1.0),
            Vec3::new(0.5, 0.0, -1.0),
        ],
        vec![Vec3::Z; 6],
        vec![Vec2::ZERO; 6],
        vec![[0, 1, 2], [0, 1, 3], [0, 1, 4], [0, 1, 5]],
    );
    let ncut = nm.cut().unwrap();
    assert!(!ncut.clusters.is_empty());
    assert!(ncut.clusters.iter().all(|c| c.sphere.is_finite()));
}
