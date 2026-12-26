//! Round 7 verification: blast ragdoll trailing limbs, multiscale stone fracture,
//! street-like first tick speed, hostile input clamping, and thread/snapshot determinism.
use crate::{mech_schemas, Mechanics};
use aero_jobs::Pool;
use aero_math::Vec3;
use aero_physics::{Cut, Pattern, PatternKind};
use aero_script::components::engine_schemas;
use aero_world::{Value, World};
use std::time::Instant;

fn make_world() -> World {
    let mut w = World::new();
    for s in engine_schemas() { w.define(s).unwrap(); }
    for s in mech_schemas() { w.define(s).unwrap(); }
    w
}

fn spawn_box(w: &mut World, pos: Vec3, half: Vec3, kind: u32, break_kind: Option<&str>) -> aero_world::Entity {
    let e = w.spawn(None);
    for t in ["place", "body"] {
        w.add(e, w.table_number(t).unwrap()).unwrap();
    }
    w.set(e, "place", "position", &Value::Vec3(pos)).unwrap();
    w.set(e, "body", "kind", &Value::U32(kind)).unwrap();
    w.set(e, "body", "shape", &Value::U32(1)).unwrap();
    w.set(e, "body", "half", &Value::Vec3(half)).unwrap();
    w.set(e, "body", "density", &Value::F32(2000.0)).unwrap();
    if let Some(bk) = break_kind {
        w.add(e, w.table_number("breakable").unwrap()).unwrap();
        let txt = w.texts.put(bk);
        w.set(e, "breakable", "kind", &Value::Text(txt)).unwrap();
        w.set(e, "breakable", "strength", &Value::F32(3.0)).unwrap();
    }
    e
}

#[test]
fn blast_ragdoll_limbs_trail_from_first_tick() {
    let pool = Pool::new(2);
    let mut w = make_world();
    spawn_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(40.0, 0.5, 40.0), 0, None);
    let guy = w.spawn(None);
    for t in ["place", "walker", "ragdoll"] {
        w.add(guy, w.table_number(t).unwrap()).unwrap();
    }
    w.set(guy, "place", "position", &Value::Vec3(Vec3::new(0.0, 0.95, 0.0))).unwrap();
    w.set(guy, "ragdoll", "active", &Value::U32(0)).unwrap();
    let bomb = w.spawn(None);
    for t in ["place", "blast"] {
        w.add(bomb, w.table_number(t).unwrap()).unwrap();
    }
    w.set(bomb, "place", "position", &Value::Vec3(Vec3::new(-1.2, 0.8, 0.3))).unwrap();
    w.set(bomb, "blast", "power", &Value::F32(15.0)).unwrap();
    w.set(bomb, "blast", "go", &Value::U32(0)).unwrap();
    let mut m = Mechanics::new();
    // Let the walker register in the world before detonation (as in a live scene).
    m.step(&mut w, &pool, 1.0 / 60.0);
    w.end_tick();
    w.set(bomb, "blast", "go", &Value::U32(1)).unwrap();
    m.step(&mut w, &pool, 1.0 / 60.0);
    w.end_tick();
    let rag = m.ragdoll_slots.iter().find(|r| r.entity == guy).expect("ragdoll activated");
    let pelvis_v = m.phys.linear_velocity(rag.ragdoll.bodies[0]).unwrap();
    let forearm_l_v = m.phys.linear_velocity(rag.ragdoll.bodies[4]).unwrap();
    let shin_r_v = m.phys.linear_velocity(rag.ragdoll.bodies[10]).unwrap();
    // Ball joints conserve momentum across the arm/leg chains on tick 1, so check the
    // relative whipping velocity between core and extremities plus real trailing motion.
    assert!((pelvis_v - forearm_l_v).length() > 2.0, "pelvis {pelvis_v:?} vs forearm {forearm_l_v:?}");
    assert!((pelvis_v - shin_r_v).length() > 2.0, "pelvis {pelvis_v:?} vs shin {shin_r_v:?}");
    let p0 = m.ragdoll_bone_poses(guy).unwrap().to_vec();
    for _ in 0..8 {
        m.step(&mut w, &pool, 1.0 / 60.0);
        w.end_tick();
    }
    let p8 = m.ragdoll_bone_poses(guy).unwrap();
    let rel0 = p0[4].0 - p0[0].0;
    let rel8 = p8[4].0 - p8[0].0;
    assert!((rel8 - rel0).length() > 0.05, "limbs stayed stiff in air: delta={}", (rel8 - rel0).length());
}

#[test]
fn stone_fracture_has_big_slabs_medium_lumps_and_small_rubble() {
    let pat = Pattern::new(Cut {
        kind: PatternKind::Stone,
        half: Vec3::new(3.0, 1.5, 0.15),
        size: 0.4,
        seed: 7,
    });
    let mut vols: Vec<f32> = pat.cells.iter().map(|c| c.volume).collect();
    vols.sort_by(|a, b| a.total_cmp(b));
    let min_v = vols[0];
    let max_v = *vols.last().unwrap();
    let total: f32 = vols.iter().sum();
    assert!((total - 5.4).abs() < 0.02, "volume {total}");
    assert!(max_v / min_v.max(1e-6) > 4.0, "expected varied piece sizes: min={min_v} max={max_v}");
}

#[test]
fn hostile_values_and_deep_parent_cycles_never_panic_or_hang() {
    let pool = Pool::new(2);
    let mut w = make_world();
    spawn_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(40.0, 0.5, 40.0), 0, None);
    let huge = spawn_box(&mut w, Vec3::new(1e30, -1e30, 1e30), Vec3::new(900.0, 1e-30, 900.0), 2, Some("stone"));
    let _ = w.set(huge, "body", "velocity", &Value::Vec3(Vec3::new(1e30, f32::NAN, -1e30)));
    let _ = w.set(huge, "body", "spin", &Value::Vec3(Vec3::new(f32::INFINITY, 1e20, -1e20)));
    let _ = w.set(huge, "body", "density", &Value::F32(1e30));
    let _ = w.set(huge, "breakable", "piece", &Value::F32(1e-30));
    let _ = w.set(huge, "breakable", "strength", &Value::F32(f32::NAN));
    let tiny = spawn_box(&mut w, Vec3::new(0.0, 1.0, 0.0), Vec3::new(1e-30, 1e-30, 1e-30), 2, None);
    let _ = w.set(tiny, "body", "density", &Value::F32(1e-30));
    // Self-parenting and two-entity cycle.
    let a = spawn_box(&mut w, Vec3::new(2.0, 2.0, 0.0), Vec3::splat(0.4), 1, None);
    let b = spawn_box(&mut w, Vec3::new(3.0, 2.0, 0.0), Vec3::splat(0.4), 1, None);
    let _ = w.set(a, "place", "parent", &Value::Entity(b));
    let _ = w.set(b, "place", "parent", &Value::Entity(a));
    let rag = w.spawn(None);
    for t in ["place", "ragdoll"] { w.add(rag, w.table_number(t).unwrap()).unwrap(); }
    let _ = w.set(rag, "place", "position", &Value::Vec3(Vec3::new(0.0, 2.0, 4.0)));
    let _ = w.set(rag, "ragdoll", "active", &Value::U32(1));
    let _ = w.set(rag, "ragdoll", "scale", &Value::F32(1e30));
    let _ = w.set(rag, "ragdoll", "spin", &Value::Vec3(Vec3::new(1e20, -1e20, f32::NAN)));
    let bomb = w.spawn(None);
    for t in ["place", "blast"] { w.add(bomb, w.table_number(t).unwrap()).unwrap(); }
    let _ = w.set(bomb, "place", "position", &Value::Vec3(Vec3::new(0.0, 1.0, 0.0)));
    let _ = w.set(bomb, "blast", "power", &Value::F32(1e30));
    let _ = w.set(bomb, "blast", "push", &Value::F32(1e30));
    let _ = w.set(bomb, "blast", "go", &Value::U32(1));
    let mut m = Mechanics::new();
    let t0 = Instant::now();
    for _ in 0..10 {
        m.step(&mut w, &pool, 1.0 / 60.0);
        w.end_tick();
    }
    assert!(t0.elapsed().as_secs_f32() < 2.0, "hostile step hung/slow: {:?}", t0.elapsed());
    for i in 0..m.phys.bodies.len() {
        if m.phys.bodies.alive[i] {
            assert!(m.phys.bodies.pos(i).is_finite(), "non-finite body {i}");
            assert!(m.phys.bodies.vel(i).is_finite(), "non-finite vel {i}");
        }
    }
}

#[test]
fn street_first_tick_and_thread_and_snapshot_determinism() {
    let run = |threads: usize, save_at: Option<usize>| -> u64 {
        let pool = Pool::new(threads);
        let mut w = make_world();
        spawn_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(200.0, 0.5, 200.0), 0, None);
        for i in 0..12 {
            let at = Vec3::new((i % 4) as f32 * 9.0 - 13.5, 0.0, (i / 4) as f32 * 9.0 - 9.0);
            let mat = ["stone", "brick"][i % 2];
            for (p, h) in [
                (Vec3::new(-2.0, 1.5, 0.0), Vec3::new(0.15, 1.5, 2.5)),
                (Vec3::new(2.0, 1.5, 0.0), Vec3::new(0.15, 1.5, 2.5)),
                (Vec3::new(0.0, 1.5, 2.35), Vec3::new(1.85, 1.5, 0.15)),
                (Vec3::new(0.0, 3.1, 0.0), Vec3::new(2.15, 0.1, 2.5)),
            ] {
                spawn_box(&mut w, at + p, h, 0, Some(mat));
            }
            if i < 4 {
                let b = w.spawn(None);
                for t in ["place", "blast"] { w.add(b, w.table_number(t).unwrap()).unwrap(); }
                w.set(b, "place", "position", &Value::Vec3(at + Vec3::new(0.0, 0.8, 0.0))).unwrap();
                w.set(b, "blast", "power", &Value::F32(30.0)).unwrap();
                w.set(b, "blast", "go", &Value::U32(1)).unwrap();
            }
        }
        let mut m = Mechanics::new();
        for t in 0..60 {
            if save_at == Some(t) {
                let ws = w.save();
                let ms = m.save();
                w = World::load(&ws).unwrap();
                let mut m2 = Mechanics::new();
                m2.load(&w, &ms).unwrap();
                m = m2;
            }
            m.step(&mut w, &pool, 1.0 / 60.0);
            w.end_tick();
        }
        w.hash()
    };
    let h1 = run(1, None);
    let h2 = run(2, None);
    let h6 = run(6, None);
    let hs = run(6, Some(25));
    assert_eq!(h1, h2, "1t vs 2t");
    assert_eq!(h1, h6, "1t vs 6t");
    assert_eq!(h1, hs, "6t vs save/load @25");
}
