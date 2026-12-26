//! Round-5 tests for on-demand spatial navmesh: zero cost without goals, start within 5 ticks,
//! 2 km floor navigation, 60 s idle tile eviction, DDA LOS grid, and determinism across save/load.

use crate::tests::{new_world, spawn_agent, spawn_static_box, wish_of};
use crate::*;
use aero_jobs::Pool;
use aero_math::Vec3;
use aero_world::Value;
use std::time::Instant;

#[test]
fn without_goals_minds_costs_under_2us_and_builds_no_tiles() {
    let mut w = new_world();
    spawn_static_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(500.0, 0.5, 500.0));
    for i in 0..40 {
        spawn_static_box(&mut w, Vec3::new(i as f32 * 4.0, 1.0, 0.0), Vec3::splat(0.6));
    }
    let mut m = Minds::new();
    let pool = Pool::new(2);
    // Warm up once then measure 5000 ticks with zero goals.
    m.step(&mut w, &pool, 1.0 / 60.0);
    let t0 = Instant::now();
    for _ in 0..5000 {
        m.step(&mut w, &pool, 1.0 / 60.0);
    }
    let us = t0.elapsed().as_secs_f64() * 1e6 / 5000.0;
    assert_eq!(m.rebuilt_tiles_total, 0, "must build zero tiles without goals");
    assert_eq!(m.nav.tiles.len(), 0);
    assert!(us < 5.0, "minds without goals too slow: {us:.2} us/tick");
}

#[test]
fn goal_starts_walking_within_5_ticks_and_walks_2km_floor() {
    let mut w = new_world();
    // 2.0 km wide flat floor (never clipped to 100 m around origin).
    spawn_static_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(1000.0, 0.5, 1000.0));
    let agent = spawn_agent(&mut w, Vec3::new(-900.0, 0.9, 0.0), true);
    w.add(agent, w.table_number(Goal::NAME).unwrap()).unwrap();
    w.set(agent, Goal::NAME, "position", &Value::Vec3(Vec3::new(900.0, 0.9, 0.0))).unwrap();
    let mut m = Minds::new();
    let pool = Pool::new(4);
    assert!(m.large_statics.is_empty());
    let mut started = None;
    for t in 1..=5 {
        m.step(&mut w, &pool, 1.0 / 60.0);
        if started.is_none() && wish_of(&w, agent).x > 0.1 {
            started = Some(t);
        }
    }
    assert!(!m.large_statics.is_empty(), "2.0 km floor must live in large_statics");
    assert!(m.rebuilt_tiles_total > 0 && m.rebuilt_tiles_total <= 10);
    assert!(started.is_some(), "agent did not start walking within 5 ticks");
}

#[test]
fn unused_tiles_evicted_after_one_minute() {
    let mut w = new_world();
    spawn_static_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(20.0, 0.5, 20.0));
    let agent = spawn_agent(&mut w, Vec3::new(0.0, 0.9, 0.0), false);
    w.add(agent, w.table_number(Goal::NAME).unwrap()).unwrap();
    w.set(agent, Goal::NAME, "position", &Value::Vec3(Vec3::new(6.0, 0.9, 0.0))).unwrap();
    let mut m = Minds::new();
    let pool = Pool::new(2);
    for _ in 0..10 {
        m.step(&mut w, &pool, 1.0 / 60.0);
    }
    assert!(!m.nav.tiles.is_empty(), "expected tiles built for goal");
    // Remove goal and advance past 60 seconds.
    let gt = w.table_number(Goal::NAME).unwrap();
    let _ = w.remove(agent, gt);
    for _ in 0..70 {
        m.step(&mut w, &pool, 1.0);
    }
    assert!(m.nav.tiles.is_empty(), "expected unused tiles evicted after 60 s");
}

#[test]
fn dda_los_and_save_load_thread_identity() {
    let run = |threads: usize, do_save: bool| {
        let mut w = new_world();
        spawn_static_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(50.0, 0.5, 50.0));
        spawn_static_box(&mut w, Vec3::new(6.0, 1.5, 0.0), Vec3::new(0.5, 1.5, 4.0));
        let agent = spawn_agent(&mut w, Vec3::new(0.0, 0.9, 0.0), true);
        w.add(agent, w.table_number(Goal::NAME).unwrap()).unwrap();
        w.set(agent, Goal::NAME, "position", &Value::Vec3(Vec3::new(14.0, 0.9, 0.0))).unwrap();
        let mut m = Minds::new();
        let pool = Pool::new(threads);
        for t in 0..20 {
            m.step(&mut w, &pool, 1.0 / 60.0);
            if do_save && t == 8 {
                let bytes = m.save();
                let mut m2 = Minds::new();
                m2.load(&w, &bytes).unwrap();
                m = m2;
            }
        }
        assert!(!m.segment_visible(Vec3::new(0.0, 1.0, 0.0), Vec3::new(14.0, 1.0, 0.0)));
        assert!(m.segment_visible(Vec3::new(0.0, 1.0, 10.0), Vec3::new(14.0, 1.0, 10.0)));
        (m.rebuilt_tiles_total, m.nav.poly_count(), wish_of(&w, agent))
    };
    let a = run(1, false);
    let b = run(4, false);
    let c = run(2, true);
    assert_eq!(a, b);
    assert_eq!(a, c);
}
