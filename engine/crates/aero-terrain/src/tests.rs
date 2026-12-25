//! Thorough verification tests for `aero-terrain`.
use super::*;
use aero_jobs::Pool;
use aero_math::{Vec2, Vec3};
use aero_shape::{Spline, SplineKind};

#[test]
fn adjacent_tiles_share_exact_border_heights() {
    let pool = Pool::new(2);
    let layers = [NoiseLayer { freq: 0.02, amp: 12.0, octaves: 4, seed: 7, ridge: false }];
    let t0 = TerrainTile::generate(0, 0, 65, 1.0, &layers, None, &[], &pool);
    let t1 = TerrainTile::generate(1, 0, 65, 1.0, &layers, None, &[], &pool);
    for z in 0..65 {
        assert_eq!(t0.sample_grid(64, z), t1.sample_grid(0, z), "seam mismatch at z={z}");
    }
}

#[test]
fn parallel_generation_identical_across_thread_counts() {
    let layers = [
        NoiseLayer { freq: 0.015, amp: 20.0, octaves: 4, seed: 3, ridge: true },
        NoiseLayer { freq: 0.05, amp: 3.0, octaves: 3, seed: 9, ridge: false },
    ];
    let stamps = [Stamp { center: Vec2::new(15.0, 20.0), radius: 10.0, height: 30.0, additive: false }];
    let a = TerrainTile::generate(0, 0, 65, 1.0, &layers, Some(Terrace { step: 4.0, sharpness: 0.5 }), &stamps, &Pool::new(1));
    let b = TerrainTile::generate(0, 0, 65, 1.0, &layers, Some(Terrace { step: 4.0, sharpness: 0.5 }), &stamps, &Pool::new(2));
    let c = TerrainTile::generate(0, 0, 65, 1.0, &layers, Some(Terrace { step: 4.0, sharpness: 0.5 }), &stamps, &Pool::new(6));
    assert_eq!(a.heights, b.heights);
    assert_eq!(a.heights, c.heights);
}

#[test]
fn exact_bilinear_height_normal_and_raycast() {
    let mut tile = TerrainTile::flat(0, 0, 9, 2.0, 0.0);
    // Plane h(x, z) = 0.5 * x.
    for iz in 0..9 {
        for ix in 0..9 {
            tile.heights[iz * 9 + ix] = (ix as f32 * 2.0) * 0.5;
        }
    }
    assert!((tile.height_at_local(5.5, 3.3) - 2.75).abs() < 1e-4);
    let n = tile.normal_at_local(4.0, 4.0);
    let expected = Vec3::new(-0.5, 1.0, 0.0).normalize();
    assert!((n - expected).length() < 1e-3, "n={n:?} exp={expected:?}");
    let hit = tile.raycast(Vec3::new(6.0, 10.0, 4.0), -Vec3::Y, 20.0).unwrap();
    assert!((hit.0 - 7.0).abs() < 0.05, "expected hit dist 7.0, got {}", hit.0);
}

#[test]
fn thermal_erosion_conserves_interior_mass_and_matches_threads() {
    let layers = [NoiseLayer { freq: 0.06, amp: 20.0, octaves: 3, seed: 5, ridge: false }];
    let mut t1 = TerrainTile::generate(0, 0, 65, 1.0, &layers, None, &[], &Pool::new(1));
    let mut t6 = t1.clone();
    let mass_before: f64 = t1.heights.iter().map(|&h| h as f64).sum();
    thermal_erosion(&mut t1, 12, 0.35, 0.4, &Pool::new(1));
    thermal_erosion(&mut t6, 12, 0.35, 0.4, &Pool::new(6));
    assert_eq!(t1.heights, t6.heights, "thermal erosion must be thread-count invariant");
    let mass_after: f64 = t1.heights.iter().map(|&h| h as f64).sum();
    assert!((mass_after - mass_before).abs() < 1e-2, "mass drift: {mass_before} -> {mass_after}");
}

#[test]
fn hydraulic_erosion_carves_wetness_and_matches_threads() {
    let layers = [NoiseLayer { freq: 0.03, amp: 25.0, octaves: 3, seed: 11, ridge: true }];
    let mut t1 = TerrainTile::generate(0, 0, 65, 1.0, &layers, None, &[], &Pool::new(1));
    let mut t2 = t1.clone();
    let mut t6 = t1.clone();
    hydraulic_erosion(&mut t1, 1024, 99, &Pool::new(1));
    hydraulic_erosion(&mut t2, 1024, 99, &Pool::new(2));
    hydraulic_erosion(&mut t6, 1024, 99, &Pool::new(6));
    assert_eq!(t1.heights, t2.heights);
    assert_eq!(t1.heights, t6.heights);
    assert!(t1.wetness.iter().any(|&w| w > 0.05), "hydraulic erosion must populate wetness");
}

#[test]
fn brushes_raise_flatten_smooth_and_paint() {
    let mut tile = TerrainTile::flat(0, 0, 33, 1.0, 2.0);
    apply_brush(&mut tile, Vec2::new(16.0, 16.0), 6.0, 1.0, BrushKind::Raise(5.0));
    assert!((tile.height_at_local(16.0, 16.0) - 7.0).abs() < 0.05);
    apply_brush(&mut tile, Vec2::new(16.0, 16.0), 6.0, 1.0, BrushKind::Smooth);
    assert!(tile.height_at_local(16.0, 16.0) < 7.0);
    apply_brush(&mut tile, Vec2::new(16.0, 16.0), 4.0, 1.0, BrushKind::Flatten(1.0));
    assert!((tile.height_at_local(16.0, 16.0) - 1.0).abs() < 0.05);
    apply_brush(&mut tile, Vec2::new(16.0, 16.0), 4.0, 1.0, BrushKind::Paint(5));
    assert_eq!(tile.paint_layer[16 * 33 + 16], 5);
}

#[test]
fn splat_weights_cover_eight_materials_and_sum_to_one() {
    let mut tile = TerrainTile::flat(0, 0, 17, 1.0, 0.0);
    for z in 0..17 {
        for x in 0..17 {
            tile.heights[z * 17 + x] = x as f32 * 2.0;
        }
    }
    tile.wetness[0] = 1.0;
    tile.paint_layer[10] = 7;
    tile.paint_amount[10] = 1.0;
    let rules = [
        MaterialRule { min_height: -5.0, max_height: 8.0, ..MaterialRule::default() },
        MaterialRule { min_height: 6.0, max_height: 18.0, ..MaterialRule::default() },
        MaterialRule { min_height: 16.0, max_height: 40.0, ..MaterialRule::default() },
        MaterialRule { min_slope: 0.4, max_slope: 1.0, ..MaterialRule::default() },
        MaterialRule { min_wetness: 0.5, ..MaterialRule::default() },
        MaterialRule::default(),
        MaterialRule::default(),
        MaterialRule { weight: 0.0, ..MaterialRule::default() },
    ];
    let w = compute_splat_weights(&tile, &rules);
    for row in &w {
        let sum: f32 = row.iter().sum();
        assert!((sum - 1.0).abs() < 1e-4, "splat sum={sum}");
    }
    assert!((w[10][7] - 1.0).abs() < 1e-5, "paint layer 7 override failed");
    assert!(w[0][4] > 0.1, "wetness layer missing");
}

#[test]
fn river_and_road_splines_carve_ground_and_wetness() {
    let mut tile = TerrainTile::flat(0, 0, 65, 1.0, 5.0);
    let sp = Spline::new(
        SplineKind::CatmullRom,
        vec![Vec3::new(0.0, 5.0, 32.0), Vec3::new(32.0, 5.0, 30.0), Vec3::new(64.0, 5.0, 34.0)],
        false,
        16,
    );
    carve_spline(&mut tile, &sp, &PathSpec { width: 4.0, bank_width: 4.0, depth: 3.0, paint_layer: 2, is_river: true });
    assert!(tile.height_at_local(32.0, 30.0) < 2.5);
    assert!(tile.wetness[30 * 65 + 32] > 0.9);
    assert_eq!(tile.paint_layer[30 * 65 + 32], 2);

    let road = Spline::new(
        SplineKind::CatmullRom,
        vec![Vec3::new(10.0, 8.0, 0.0), Vec3::new(10.0, 8.0, 64.0)],
        false,
        16,
    );
    carve_spline(&mut tile, &road, &PathSpec { width: 4.0, bank_width: 2.0, depth: 0.0, paint_layer: 3, is_river: false });
    assert!((tile.height_at_local(10.0, 10.0) - 8.0).abs() < 0.2);
}

#[test]
fn lod_tiles_meet_without_cracks_at_shared_edge() {
    let layers = [NoiseLayer { freq: 0.05, amp: 14.0, octaves: 4, seed: 42, ridge: false }];
    let t0 = TerrainTile::generate(0, 0, 33, 1.0, &layers, None, &[], &Pool::new(1));
    let t1 = TerrainTile::generate(1, 0, 33, 1.0, &layers, None, &[], &Pool::new(1));
    // East edge of t0 (LOD 0) meets West edge of t1 (LOD 1) => pass neighbor LOD 1 on east (idx 1).
    let fine = build_lod_shape(&t0, 0, [0, 1, 0, 0], 0.0);
    let coarse = build_lod_shape(&t1, 1, [1, 1, 1, 1], 0.0);
    let seam_x = 32.0f32;
    let fine_east: Vec<Vec3> = fine.positions.iter().copied().filter(|p| (p.x - seam_x).abs() < 1e-4).collect();
    let coarse_west: Vec<Vec3> = coarse.positions.iter().copied().filter(|p| (p.x - seam_x).abs() < 1e-4).collect();
    assert_eq!(fine_east.len(), 33);
    assert_eq!(coarse_west.len(), 17);
    // Every midpoint on fine_east must lie exactly on the straight segment between coarse_west endpoints!
    for j in 0..16 {
        let a = coarse_west[j].y;
        let b = coarse_west[j + 1].y;
        let mid = fine_east[j * 2 + 1].y;
        assert!((mid - 0.5 * (a + b)).abs() < 1e-4, "LOD crack at j={j}: mid={mid} expected={}", 0.5 * (a + b));
    }
    assert!(t0.export_heights().heights.len() == 33 * 33);
}

#[test]
fn scatter_is_blue_noise_deterministic_and_order_independent() {
    let layers = [NoiseLayer { freq: 0.03, amp: 4.0, octaves: 2, seed: 2, ridge: false }];
    let t0 = TerrainTile::generate(0, 0, 65, 1.0, &layers, None, &[], &Pool::new(1));
    let t1 = TerrainTile::generate(1, 0, 65, 1.0, &layers, None, &[], &Pool::new(1));
    let rules = [ScatterRule { id: 1, min_dist: 4.0, clearance: 1.0, max_slope: 0.6, density: 0.9, ..ScatterRule::default() }];
    let s0a = scatter_tile(&t0, &rules, None, 12345);
    let _s1 = scatter_tile(&t1, &rules, None, 12345);
    let s0b = scatter_tile(&t0, &rules, None, 12345);
    assert_eq!(s0a, s0b);
    assert!(s0a.len() > 20, "expected plenty of scattered props, got {}", s0a.len());
    for i in 0..s0a.len() {
        for j in i + 1..s0a.len() {
            let d = (s0a[i].position - s0a[j].position).length();
            assert!(d >= 3.99, "blue-noise min_dist violated: {d}");
        }
    }
}
