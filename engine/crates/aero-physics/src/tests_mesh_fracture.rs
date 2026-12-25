//! Tests and 5,000-triangle benchmark for closed-mesh fracture with hole bridging.

use crate::{fracture_closed_mesh, PatternKind};
use aero_math::{sin_cos, Vec3, TAU};
use std::time::Instant;

fn make_torus(major_segs: usize, minor_segs: usize, big_r: f32, small_r: f32) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let mut verts = Vec::with_capacity(major_segs * minor_segs);
    let mut tris = Vec::with_capacity(major_segs * minor_segs * 2);
    for i in 0..major_segs {
        let u = i as f32 * TAU / major_segs as f32;
        let (su, cu) = sin_cos(u);
        for j in 0..minor_segs {
            let v = j as f32 * TAU / minor_segs as f32;
            let (sv, cv) = sin_cos(v);
            let r = big_r + small_r * cv;
            verts.push(Vec3::new(r * cu, small_r * sv, r * su));
        }
    }
    for i in 0..major_segs {
        let in_ = (i + 1) % major_segs;
        for j in 0..minor_segs {
            let jn = (j + 1) % minor_segs;
            let a = (i * minor_segs + j) as u32;
            let b = (in_ * minor_segs + j) as u32;
            let c = (in_ * minor_segs + jn) as u32;
            let d = (i * minor_segs + jn) as u32;
            tris.push([a, b, c]);
            tris.push([a, c, d]);
        }
    }
    (verts, tris)
}

fn make_box(h: Vec3) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let v = vec![
        Vec3::new(-h.x, -h.y, -h.z), Vec3::new(h.x, -h.y, -h.z),
        Vec3::new(h.x, -h.y, h.z), Vec3::new(-h.x, -h.y, h.z),
        Vec3::new(-h.x, h.y, -h.z), Vec3::new(h.x, h.y, -h.z),
        Vec3::new(h.x, h.y, h.z), Vec3::new(-h.x, h.y, h.z),
    ];
    let t = vec![
        [0, 1, 2], [0, 2, 3], [4, 6, 5], [4, 7, 6],
        [0, 5, 1], [0, 4, 5], [2, 7, 3], [2, 6, 7],
        [0, 4, 7], [0, 7, 3], [1, 6, 2], [1, 5, 6],
    ];
    (v, t)
}

#[test]
fn torus_fractures_with_hole_bridging_and_marked_inside_faces() {
    let (verts, tris) = make_torus(24, 12, 1.0, 0.35);
    let pat = fracture_closed_mesh(&verts, &tris, PatternKind::Stone, 6, 42, None).unwrap();
    assert!(pat.cells.len() >= 2, "expected multiple cells, got {}", pat.cells.len());
    let expected_vol = 2.0 * aero_math::PI * aero_math::PI * 1.0 * 0.35 * 0.35;
    let total_vol: f32 = pat.cells.iter().map(|c| c.volume).sum();
    assert!(
        (total_vol - expected_vol).abs() < expected_vol * 0.2,
        "torus volume mismatch: got {total_vol:.3}, expected ~{expected_vol:.3}"
    );
    let inside_tris = pat.mesh.triangles.iter()
        .filter(|t| pat.mesh.cells[t[0] as usize].1)
        .count();
    let outside_tris = pat.mesh.triangles.len() - inside_tris;
    assert!(inside_tris > 0 && outside_tris > 0, "expected both inside and outside faces");
}

#[test]
fn glass_wood_and_metal_mesh_fracture_modes() {
    let (bv, bt) = make_box(Vec3::new(1.5, 1.0, 0.05));
    let glass = fracture_closed_mesh(
        &bv, &bt, PatternKind::Glass, 8, 7, Some(Vec3::new(0.2, 0.1, 0.0)),
    ).unwrap();
    assert!(glass.cells.len() >= 2);
    let (wv, wt) = make_box(Vec3::new(2.0, 0.2, 0.2));
    let wood = fracture_closed_mesh(&wv, &wt, PatternKind::Wood, 8, 9, None).unwrap();
    assert!(wood.cells.len() >= 2);
    // Wood splinters should be elongated along the longest axis (X).
    let avg_aspect: f32 = wood.cells.iter()
        .map(|c| c.half.x / c.half.y.max(c.half.z).max(1e-3))
        .sum::<f32>() / wood.cells.len() as f32;
    assert!(avg_aspect > 1.2, "wood splinters should stay elongated along grain: {avg_aspect}");
    let metal = fracture_closed_mesh(&bv, &bt, PatternKind::Metal, 6, 11, None).unwrap();
    assert!(metal.cells.len() >= 2);
}

#[test]
fn fracture_closed_mesh_rejects_bad_inputs() {
    assert!(fracture_closed_mesh(&[], &[], PatternKind::Stone, 4, 1, None).is_err());
    let (mut v, t) = make_box(Vec3::splat(1.0));
    let bad = [[0, 1, 99], [0, 1, 2], [0, 2, 3], [1, 2, 3]];
    assert!(fracture_closed_mesh(&v, &bad, PatternKind::Stone, 4, 1, None).is_err());
    v[0].x = f32::NAN;
    assert!(fracture_closed_mesh(&v, &t, PatternKind::Stone, 4, 1, None).is_err());
}

#[test]
fn fracture_5000_triangle_mesh_under_30ms() {
    // 50 x 50 grid torus = 5,000 triangles.
    let (verts, tris) = make_torus(50, 50, 1.5, 0.5);
    assert_eq!(tris.len(), 5000);
    let t0 = Instant::now();
    let pat = fracture_closed_mesh(&verts, &tris, PatternKind::Stone, 8, 123, None).unwrap();
    let ms = t0.elapsed().as_secs_f64() * 1e3;
    println!("5000-tri fracture: {} cells, {} tris, {:.2} ms", pat.cells.len(), pat.mesh.triangles.len(), ms);
    assert!(pat.cells.len() >= 4);
    #[cfg(not(debug_assertions))]
    assert!(ms < 30.0, "5000-tri fracture took {ms:.2} ms (limit 30 ms)");
}
