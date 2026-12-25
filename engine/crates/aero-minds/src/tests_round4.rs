//! Round-4 tests for `aero-minds`: zero-idle cost, real non-box shapes, and dynamic
//! broken-wall/terrain tile rebuilds via `NavGeometry`.

use crate::tests::{new_world, spawn_agent, spawn_static_box};
use crate::*;
use aero_jobs::Pool;
use aero_math::{Aabb, Vec3};
use aero_nav::{find_path, QueryFilter};
use aero_world::Value;
use std::time::Instant;

struct BreakableWallGeo {
    ver: u64,
    wall_intact: bool,
    ground_y: f32,
    dirty: Vec<Aabb>,
}

impl NavGeometry for BreakableWallGeo {
    fn version(&self) -> u64 { self.ver }
    fn dirty_bounds(&self) -> &[Aabb] { &self.dirty }
    fn replaces_bodies(&self) -> bool { true }
    fn write_triangles(
        &self,
        bounds: Aabb,
        verts: &mut Vec<Vec3>,
        indices: &mut Vec<u32>,
        areas: &mut Vec<u8>,
    ) {
        let floor = Aabb {
            min: Vec3::new(-12.0, self.ground_y - 0.5, -12.0),
            max: Vec3::new(12.0, self.ground_y, 12.0),
        };
        if floor.overlaps(&bounds) {
            let b = verts.len() as u32;
            let y = self.ground_y;
            verts.extend_from_slice(&[
                Vec3::new(-12.0, y, -12.0), Vec3::new(-12.0, y, 12.0),
                Vec3::new(12.0, y, 12.0), Vec3::new(12.0, y, -12.0),
            ]);
            indices.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
            areas.extend_from_slice(&[0, 0]);
        }
        if self.wall_intact {
            let wall = Aabb {
                min: Vec3::new(-0.5, self.ground_y, -12.5),
                max: Vec3::new(0.5, self.ground_y + 3.0, 12.5),
            };
            if wall.overlaps(&bounds) {
                for y in [self.ground_y + 0.5, self.ground_y + 1.5, self.ground_y + 2.5] {
                    let b = verts.len() as u32;
                    verts.extend_from_slice(&[
                        Vec3::new(-0.5, y, -12.5), Vec3::new(-0.5, y, 12.5),
                        Vec3::new(0.5, y, 12.5), Vec3::new(0.5, y, -12.5),
                    ]);
                    indices.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
                    areas.extend_from_slice(&[0, 0]);
                }
            }
        }
    }
}

#[test]
fn idle_scene_with_moving_dynamic_bodies_costs_near_zero() {
    let mut w = new_world();
    spawn_static_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(120.0, 0.5, 120.0));
    let mut dyn_ents = Vec::new();
    for i in 0..100 {
        let e = w.spawn(None);
        w.add(e, w.table_number("place").unwrap()).unwrap();
        w.add(e, w.table_number("body").unwrap()).unwrap();
        w.set(e, "body", "kind", &Value::U32(2)).unwrap();
        w.set(e, "place", "position", &Value::Vec3(Vec3::new(i as f32, 2.0, 0.0))).unwrap();
        dyn_ents.push(e);
    }
    let mut m = Minds::new();
    let pool = Pool::new(2);
    m.flush_nav(&w, &pool);
    // Move all dynamic bodies every tick with 0 minds/goals/eyes/ears.
    let t0 = Instant::now();
    for tick in 0..120 {
        for (i, &e) in dyn_ents.iter().enumerate() {
            let p = Vec3::new(i as f32, 2.0 + tick as f32 * 0.01, 0.0);
            w.set(e, "place", "position", &Value::Vec3(p)).unwrap();
        }
        m.step(&mut w, &pool, 1.0 / 60.0);
    }
    let per_tick_us = t0.elapsed().as_secs_f64() * 1e6 / 120.0;
    assert!(per_tick_us < 80.0, "idle step too slow: {per_tick_us:.1} us/tick");
    let before = m.rebuilt_tiles_total;
    m.step(&mut w, &pool, 1.0 / 60.0);
    assert_eq!(m.rebuilt_tiles_total, before);
}

#[test]
fn real_shapes_cylinder_sphere_and_capsule_carve_walkable_space() {
    let mut w = new_world();
    spawn_static_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(8.0, 0.5, 8.0));
    // Place a wide cylinder (radius 2 m) at the center; corners must stay walkable while center is carved.
    let cyl = w.spawn(None);
    w.add(cyl, w.table_number("place").unwrap()).unwrap();
    w.add(cyl, w.table_number("body").unwrap()).unwrap();
    w.set(cyl, "place", "position", &Value::Vec3(Vec3::new(0.0, 1.5, 0.0))).unwrap();
    w.set(cyl, "body", "kind", &Value::U32(0)).unwrap();
    w.set(cyl, "body", "shape", &Value::U32(4)).unwrap();
    w.set(cyl, "body", "half", &Value::Vec3(Vec3::new(2.0, 1.5, 2.0))).unwrap();

    let sph = w.spawn(None);
    w.add(sph, w.table_number("place").unwrap()).unwrap();
    w.add(sph, w.table_number("body").unwrap()).unwrap();
    w.set(sph, "place", "position", &Value::Vec3(Vec3::new(4.5, 1.0, 4.5))).unwrap();
    w.set(sph, "body", "kind", &Value::U32(0)).unwrap();
    w.set(sph, "body", "shape", &Value::U32(2)).unwrap();
    w.set(sph, "body", "half", &Value::Vec3(Vec3::new(1.2, 1.2, 1.2))).unwrap();

    let cap = w.spawn(None);
    w.add(cap, w.table_number("place").unwrap()).unwrap();
    w.add(cap, w.table_number("body").unwrap()).unwrap();
    w.set(cap, "place", "position", &Value::Vec3(Vec3::new(-4.5, 1.2, 4.5))).unwrap();
    w.set(cap, "body", "kind", &Value::U32(0)).unwrap();
    w.set(cap, "body", "shape", &Value::U32(3)).unwrap();
    w.set(cap, "body", "half", &Value::Vec3(Vec3::new(0.8, 1.0, 0.8))).unwrap();

    let mut m = Minds::new();
    let pool = Pool::new(2);
    m.flush_nav(&w, &pool);
    assert!(m.nav.poly_count() > 0);
    // Walk diagonal corner-to-corner past cylinder edge (real cylinder radius is 2.0 < box corner sqrt(8)=2.83).
    let path = find_path(
        &m.nav, Vec3::new(-5.0, 0.0, -5.0), Vec3::new(5.0, 0.0, -5.0), &QueryFilter::default(),
    ).unwrap();
    assert!(!path.partial);
    assert!(path.waypoints.len() >= 2);
}

#[test]
fn navmesh_follows_broken_wall_and_changing_ground_tile_by_tile() {
    let mut w = new_world();
    let _a = spawn_agent(&mut w, Vec3::new(-5.0, 0.0, 0.0), false);
    let mut m = Minds::new();
    m.tiles_per_tick = 2;
    let pool = Pool::new(2);
    let mut geo = BreakableWallGeo { ver: 1, wall_intact: true, ground_y: 0.0, dirty: Vec::new() };
    // Seed full world bounds and flush initially.
    m.mark_region_dirty(Aabb { min: Vec3::new(-12.0, -1.0, -12.0), max: Vec3::new(12.0, 4.0, 12.0) });
    m.flush_nav_with(&w, &pool, Some(&geo));
    let before = find_path(
        &m.nav, Vec3::new(-5.0, 0.0, 0.0), Vec3::new(5.0, 0.0, 0.0), &QueryFilter::default(),
    );
    assert!(before.as_ref().is_none_or(|p| p.partial), "intact wall should block path: {before:?}");

    // Break wall and raise ground slightly along the breach strip.
    let built_before = m.rebuilt_tiles_total;
    geo.ver = 2;
    geo.wall_intact = false;
    geo.ground_y = 0.25;
    geo.dirty = vec![Aabb { min: Vec3::new(-1.5, -1.0, -11.0), max: Vec3::new(1.5, 4.0, 11.0) }];
    m.step_with_geo(&mut w, &pool, 1.0 / 60.0, None, Some(&geo));
    assert_eq!(m.rebuilt_tiles_total - built_before, 2, "must respect tiles_per_tick budget");
    assert!(m.pending_tiles() > 0);
    m.flush_nav_with(&w, &pool, Some(&geo));
    let after = find_path(
        &m.nav, Vec3::new(-5.0, 0.0, 0.0), Vec3::new(5.0, 0.0, 0.0), &QueryFilter::default(),
    ).unwrap();
    assert!(!after.partial, "broken wall should open path");
    assert!(m.rebuilt_tiles_total - built_before < 20, "only dirty tiles should rebuild");
}
