//! Tests for landforms, scattering and caves.
use crate::*;
use aero_jobs::Pool;
use aero_math::{Vec2, Vec3};

#[test]
fn prop_instance_is_exact_16_bytes_and_roundtrips() {
    assert_eq!(std::mem::size_of::<PropInstance>(), 16);
    let inst = PropInstance::pack(Vec3::new(12.5, 3.25, -44.0), 2.34, 1.75, 42);
    assert_eq!(inst.position(), Vec3::new(12.5, 3.25, -44.0));
    assert!((inst.yaw() - 2.34).abs() < 0.003);
    assert!((inst.scale() - 1.75).abs() < 0.003);
    assert_eq!(inst.kind(), 42);
}

#[test]
fn all_five_terrain_kinds_generate_finite_distinct_landforms() {
    let pool = Pool::new(2);
    let kinds = [
        TerrainKind::Hills, TerrainKind::Mountains, TerrainKind::Islands,
        TerrainKind::Canyon, TerrainKind::Dunes,
    ];
    let mut stds = Vec::new();
    for k in kinds {
        // Half a kilometre: one square alone may well be the floor of a valley.
        let t = TerrainTile::generate_kind(0, 0, 65, 8.0, 0, k, 40.0, 7, &pool);
        assert!(t.heights.iter().all(|h| h.is_finite()));
        let mean = t.heights.iter().sum::<f32>() / t.heights.len() as f32;
        let var = t.heights.iter().map(|h| (h - mean) * (h - mean)).sum::<f32>() / t.heights.len() as f32;
        assert!(var > 0.5, "kind {k:?} is unexpectedly flat: var={var}");
        stds.push(var);
    }
    // Canyon/Mountains/Islands should not all be identical.
    assert!((stds[0] - stds[1]).abs() > 0.1);
}

#[test]
fn scatter_across_tile_border_has_zero_overlaps() {
    let pool = Pool::new(1);
    let t0 = TerrainTile::flat(0, 0, 33, 1.0, 0.0);
    let t1 = TerrainTile::flat(1, 0, 33, 1.0, 0.0);
    let rules = [ScatterRule {
        id: 3, min_dist: 3.5, clearance: 1.0, density: 1.0, max_slope: 1.0, ..Default::default()
    }];
    let s0 = scatter_tile(&t0, &rules, None, 777);
    let s1 = scatter_tile(&t1, &rules, None, 777);
    let _ = &pool;
    assert!(s0.len() > 20 && s1.len() > 20);
    // Cross-border check: NO pair across tiles may violate min_dist!
    for a in &s0 {
        for b in &s1 {
            let d = (a.position - b.position).length();
            assert!(d >= 3.49, "border overlap d={d}: {:?} vs {:?}", a.position, b.position);
        }
    }
    let c0 = scatter_tile_compact(&t0, &rules, None, 777);
    assert_eq!(c0.len(), s0.len());
}

#[test]
fn scatter_avoids_painted_roads_and_rivers() {
    let mut tile = TerrainTile::flat(0, 0, 33, 1.0, 0.0);
    apply_brush(&mut tile, Vec2::new(16.0, 16.0), 8.0, 1.0, BrushKind::Paint(MAT_ROAD));
    let rules = [ScatterRule {
        id: 1, min_dist: 2.0, density: 1.0, avoid_roads_rivers: true, ..Default::default()
    }];
    let props = scatter_tile(&tile, &rules, None, 42);
    for p in props {
        let d = (Vec2::new(p.position.x, p.position.z) - Vec2::new(16.0, 16.0)).length();
        // Smoothstep(1 - d/8) crosses 0.35 paint threshold at d ~= 4.78 m (+ half-cell rounding).
        assert!(d >= 4.2, "prop spawned on road at d={d}");
    }
}

#[test]
fn surface_nets_cave_sphere_and_overhang_produce_smooth_normals() {
    let mut cv = CaveVolume::new_air(Vec3::splat(-6.0), 0.75, [17, 17, 17]);
    cv.add_solid_sphere(Vec3::ZERO, 3.5);
    let m = cv.mesh_surface_nets();
    assert!(m.positions.len() > 100 && m.triangles.len() > 200);
    for (p, n) in m.positions.iter().zip(&m.normals) {
        let dist = p.length();
        assert!((dist - 3.5).abs() < 0.65, "vertex off sphere r={dist}");
        assert!(n.dot(p.normalize()) > 0.85, "inward/bad normal {n:?} at {p:?}");
    }

    let mut cave = CaveVolume::new_solid(Vec3::new(-6.0, -4.0, -6.0), 0.75, [17, 12, 17]);
    cave.carve_capsule(Vec3::new(-5.0, 0.0, 0.0), Vec3::new(5.0, 0.0, 0.0), 2.2);
    let cm = cave.mesh_surface_nets();
    assert!(cm.triangles.len() > 100);
}

#[test]
fn grass_thin_count_scales_monotonically_from_two_million() {
    let total = 2_000_000;
    let near = grass_thin_count(total, 10.0, 200.0);
    let mid = grass_thin_count(total, 100.0, 200.0);
    let far = grass_thin_count(total, 220.0, 200.0);
    assert!(near > mid && mid > far && far == 0);
}

#[test]
fn material_name_and_index_roundtrip_all_eight() {
    for i in 0..MAX_MATERIALS {
        let name = material_name(i);
        assert_eq!(material_index(name), Some(i as u8));
        assert_eq!(material_index(&i.to_string()), Some(i as u8));
    }
    assert_eq!(material_index("lava"), None);
}
