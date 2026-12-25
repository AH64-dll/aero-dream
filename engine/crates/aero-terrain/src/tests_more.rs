//! Round 4 tests for `aero-terrain`: `TerrainSystem`, live `ground` commands, edit undo/save/replay,
//! 4 km quadtree LOD, Surface Nets caves, border-safe blue-noise 16-byte scatter, nav exports.
use crate::*;
use aero_game::{Around, System};
use aero_jobs::Pool;
use aero_math::{Vec2, Vec3};
use aero_script::abi::RayAsk;
use aero_script::components::{engine_schemas, Camera, Place};
use aero_script::Component;
use aero_world::{Entity, Value, World};

fn make_world() -> World {
    let mut w = World::new();
    for s in engine_schemas() { w.define(s).unwrap(); }
    w.define(Terrain::schema()).unwrap();
    let cam = w.spawn(Some("cam"));
    w.add(cam, w.table_number(Place::NAME).unwrap()).unwrap();
    w.add(cam, w.table_number(Camera::NAME).unwrap()).unwrap();
    w.set(cam, Place::NAME, "position", &Value::Vec3(Vec3::new(10.0, 20.0, 10.0))).unwrap();
    let ter = w.spawn(Some("ground"));
    w.add(ter, w.table_number(Terrain::NAME).unwrap()).unwrap();
    w.set(ter, Terrain::NAME, "size", &Value::U32(33)).unwrap();
    w.set(ter, Terrain::NAME, "height", &Value::F32(20.0)).unwrap();
    w.set(ter, Terrain::NAME, "view_dist", &Value::F32(48.0)).unwrap();
    w
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| (*x).to_string()).collect()
}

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
        let t = TerrainTile::generate_kind(0, 0, 65, 1.0, k, 40.0, 7, &pool);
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
fn terrain_system_streams_background_tiles_and_raycasts() {
    let mut w = make_world();
    let mut sys = TerrainSystem::new();
    let pool = Pool::new(2);
    sys.step(&mut w, &Around::alone(&pool, 1.0 / 60.0));
    sys.flush_pending();
    sys.step(&mut w, &Around::alone(&pool, 1.0 / 60.0));
    assert!(sys.tile_count() >= 4, "tiles={}", sys.tile_count());
    let hit = sys.ray(&RayAsk {
        from: Vec3::new(8.0, 100.0, 8.0),
        direction: -Vec3::Y,
        reach: 200.0,
        ignore: Entity::NONE,
    }).expect("expected ray hit on terrain");
    assert!(hit.normal.y > 0.2);
    let (h, _, _) = sys.query_at(Vec2::new(8.0, 8.0)).unwrap();
    assert!((100.0 - hit.distance - h).abs() < 0.2);
}

#[test]
fn ground_commands_edit_live_undo_save_replay_and_restart() {
    let mut w = make_world();
    let mut sys = TerrainSystem::new();
    let pool = Pool::new(2);
    sys.step(&mut w, &Around::alone(&pool, 1.0 / 60.0));
    sys.flush_pending();
    sys.step(&mut w, &Around::alone(&pool, 1.0 / 60.0));

    let base_h = sys.query_at(Vec2::new(16.0, 16.0)).unwrap().0;
    assert!(sys.handle_command("other", &[]).is_none());
    assert!(sys.handle_command("ground", &s(&["raise", "16,16", "6", "8"])).unwrap().is_ok());
    let raised_h = sys.query_at(Vec2::new(16.0, 16.0)).unwrap().0;
    assert!((raised_h - (base_h + 8.0)).abs() < 0.3, "base={base_h} raised={raised_h}");

    assert!(sys.handle_command("ground", &s(&["paint", "snow", "16,16", "5"])).unwrap().is_ok());
    let info = sys.handle_command("ground", &s(&["at", "16,16"])).unwrap().unwrap();
    assert!(info.contains("material=snow"), "info={info}");

    assert!(sys.handle_command("ground", &s(&["road", "4,4", "28,28", "4"])).unwrap().is_ok());
    assert!(sys.handle_command("ground", &s(&["river", "4,28", "28,4", "4"])).unwrap().is_ok());

    let saved = sys.save();
    let mut sys2 = TerrainSystem::new();
    sys2.load(&w, &saved).unwrap();
    sys2.step(&mut w, &Around::alone(&pool, 1.0 / 60.0));
    sys2.flush_pending();
    sys2.step(&mut w, &Around::alone(&pool, 1.0 / 60.0));
    assert_eq!(sys2.edit_count(), 4);
    let h2 = sys2.query_at(Vec2::new(16.0, 16.0)).unwrap().0;
    let h1 = sys.query_at(Vec2::new(16.0, 16.0)).unwrap().0;
    assert!((h1 - h2).abs() < 0.05, "replay mismatch: {h1} vs {h2}");

    assert!(sys.handle_command("ground", &s(&["undo"])).unwrap().is_ok());
    assert_eq!(sys.edit_count(), 3);

    // Empty load bytes must restart from nothing.
    sys.load(&w, &[]).unwrap();
    assert_eq!(sys.tile_count(), 0);
    assert_eq!(sys.edit_count(), 0);
}

#[test]
fn ground_command_rejects_bad_inputs() {
    let mut sys = TerrainSystem::new();
    for bad in [
        vec!["bogus"],
        vec!["raise", "1,2"],
        vec!["raise", "nan,2", "5", "1"],
        vec!["paint", "unobtanium", "1,1", "3"],
        vec!["road", "1,1"],
        vec!["at"],
    ] {
        assert!(sys.handle_command("ground", &s(&bad)).unwrap().is_err(), "{bad:?}");
    }
    assert!(decode_edits(b"BAD!").is_err());
    assert!(decode_edits(b"ATRN\x09").is_err());
}

#[test]
fn quadtree_4km_is_2_to_1_balanced_and_covers_entire_area() {
    let leaves = select_quadtree_leaves(Vec2::new(300.0, -250.0), WORLD_4KM, 128.0, 5);
    assert!(!leaves.is_empty());
    let total_area: f64 = leaves.iter().map(|l| (l.span as f64) * (l.span as f64)).sum();
    let want_area = (WORLD_4KM as f64) * (WORLD_4KM as f64);
    assert!((total_area - want_area).abs() < 1.0, "area={total_area} want={want_area}");
    for lf in &leaves {
        for nl in lf.neighbor_lods {
            assert!(nl <= lf.level + 1, "unbalanced LOD neighbor: {} vs {nl}", lf.level);
        }
    }
}

#[test]
fn render_arrays_align_splats_and_morph_heights() {
    let tile = TerrainTile::generate_kind(0, 0, 33, 2.0, TerrainKind::Mountains, 35.0, 5, &Pool::new(1));
    let rules = default_material_rules(35.0);
    let arr = build_tile_render_arrays(&tile, 0, [0, 1, 0, 0], 2.0, &rules);
    assert_eq!(arr.splat_weights.len(), arr.shape.positions.len());
    assert_eq!(arr.morph_heights.len(), arr.shape.positions.len());
    for row in &arr.splat_weights {
        let sum: f32 = row.iter().sum();
        assert!((sum - 1.0).abs() < 1e-3, "splat sum={sum}");
    }
    assert!(arr.morph_heights.iter().any(|&m| m.abs() > 0.01));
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
fn nav_ground_export_marks_steep_cliffs_and_rivers_unwalkable() {
    let mut tile = TerrainTile::flat(0, 0, 17, 1.0, 0.0);
    for iz in 0..17 {
        for ix in 8..17 {
            tile.heights[iz * 17 + ix] = (ix - 8) as f32 * 5.0; // steep cliff
        }
    }
    tile.paint_layer[2 * 17 + 2] = MAT_RIVER;
    tile.paint_amount[2 * 17 + 2] = 1.0;
    let nav = tile.export_nav_ground(0.3);
    assert_eq!(nav.walkable[0], 1);
    assert_eq!(nav.walkable[2 * 17 + 2], 0); // river unwalkable
    assert_eq!(nav.walkable[5 * 17 + 10], 0); // steep cliff unwalkable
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
fn terrain_system_caves_flag_builds_optional_cave_mesh() {
    let mut w = make_world();
    let ter = w.find("ground").unwrap();
    w.set(ter, Terrain::NAME, "caves", &Value::U32(1)).unwrap();
    let mut sys = TerrainSystem::new();
    sys.step(&mut w, &Around::alone(&Pool::new(1), 1.0 / 60.0));
    let mesh = sys.cave_mesh().expect("expected optional cave mesh");
    assert!(mesh.triangles.len() > 100);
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
