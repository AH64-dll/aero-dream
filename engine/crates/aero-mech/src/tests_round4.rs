//! Round-4 integration tests: 30-wall storey-by-storey collapse, culling/crumbling,
//! metal bending before tearing, secondary breaks, closed-mesh breakables, glass impact point,
//! and walker->ragdoll velocity preservation + stand-up blending.

use crate::*;
use aero_jobs::Pool;
use aero_math::Vec3;
use aero_script::components::engine_schemas;
use aero_script::Component;
use aero_world::{Entity, Value, World};

const DT: f32 = 1.0 / 60.0;

fn new_world() -> World {
    let mut w = World::new();
    for s in engine_schemas() { w.define(s).unwrap(); }
    for s in mech_schemas() { w.define(s).unwrap(); }
    w
}

fn spawn_box(
    w: &mut World, pos: Vec3, half: Vec3, kind: u32, density: f32, brk: Option<(&str, f32, f32)>,
) -> Entity {
    let e = w.spawn(None);
    w.add(e, w.table_number("place").unwrap()).unwrap();
    w.add(e, w.table_number("body").unwrap()).unwrap();
    w.set(e, "place", "position", &Value::Vec3(pos)).unwrap();
    w.set(e, "body", "kind", &Value::U32(kind)).unwrap();
    w.set(e, "body", "shape", &Value::U32(1)).unwrap();
    w.set(e, "body", "half", &Value::Vec3(half)).unwrap();
    w.set(e, "body", "density", &Value::F32(density)).unwrap();
    if let Some((mat, strength, piece)) = brk {
        w.add(e, w.table_number(Breakable::NAME).unwrap()).unwrap();
        let tid = w.texts.put(mat);
        w.set(e, Breakable::NAME, "kind", &Value::Text(tid)).unwrap();
        w.set(e, Breakable::NAME, "strength", &Value::F32(strength)).unwrap();
        w.set(e, Breakable::NAME, "piece", &Value::F32(piece)).unwrap();
    }
    e
}

fn loose_of(w: &World, e: Entity) -> u32 {
    match w.get(e, Breakable::NAME, "loose") {
        Ok(Value::U32(n)) => n,
        _ => 0,
    }
}

#[test]
fn thirty_wall_building_collapses_storey_by_storey() {
    let pool = Pool::new(2);
    let mut w = new_world();
    spawn_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(40.0, 0.5, 40.0), 0, 2000.0, None);
    // 3 storeys x 10 walls = 30 walls stacked cleanly with linking floor slabs.
    let mut storeys: [Vec<Entity>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    let wall_h = 1.5;
    let slab_h = 0.12;
    let stride_y = wall_h * 2.0 + slab_h * 2.0;
    for s in 0..3 {
        let wy = s as f32 * stride_y + wall_h;
        for i in 0..10 {
            let x = (i as f32 - 4.5) * 1.4;
            let wall = spawn_box(
                &mut w, Vec3::new(x, wy, 0.0), Vec3::new(0.2, wall_h, 0.6),
                0, 2000.0, Some(("brick", 1.5, 0.6)),
            );
            storeys[s].push(wall);
        }
        // Linking slabs across the bay so upper storeys transfer load to lower walls.
        for j in 0..2 {
            let sx = if j == 0 { -3.5 } else { 3.5 };
            spawn_box(
                &mut w, Vec3::new(sx, wy + wall_h + slab_h, 0.0),
                Vec3::new(3.5, slab_h, 0.65), 0, 2000.0, Some(("brick", 1.5, 0.7)),
            );
        }
    }
    let mut m = Mechanics::new();
    for _ in 0..10 { m.step(&mut w, &pool, DT); w.end_tick(); }
    assert_eq!(storeys.iter().flatten().map(|e| loose_of(&w, *e)).sum::<u32>(), 0);

    // Trigger ground-floor blast removing storey 0 walls first.
    let blast = w.spawn(None);
    w.add(blast, w.table_number("place").unwrap()).unwrap();
    w.add(blast, w.table_number(Blast::NAME).unwrap()).unwrap();
    w.set(blast, "place", "position", &Value::Vec3(Vec3::new(0.0, 1.0, 0.0))).unwrap();
    w.set(blast, Blast::NAME, "power", &Value::F32(18.0)).unwrap();
    w.set(blast, Blast::NAME, "go", &Value::U32(1)).unwrap();

    let mut first_fail = [None::<usize>; 3];
    for tick in 0..90 {
        m.step(&mut w, &pool, DT);
        w.end_tick();
        for s in 0..3 {
            let lost: u32 = storeys[s].iter().map(|e| loose_of(&w, *e)).sum();
            if first_fail[s].is_none() && lost > 0 {
                first_fail[s] = Some(tick);
            }
        }
    }
    let t0 = first_fail[0].expect("storey 0 never broke");
    let t1 = first_fail[1].unwrap_or(999);
    let t2 = first_fail[2].unwrap_or(999);
    assert!(t0 <= t1 && t1 <= t2, "should collapse bottom-up, got {first_fail:?}");
    assert!(t0 < t2, "all 3 storeys broke simultaneously at tick {t0}: {first_fail:?}");
    assert!(!m.take_nav_dirty().is_empty(), "broken building must mark nav dirty boxes");
}

#[test]
fn fall_limit_and_loose_budget_crumble_oldest_with_event() {
    let pool = Pool::new(2);
    let mut w = new_world();
    let mut m = Mechanics::new();
    m.fall_limit_y = -5.0;
    m.max_loose_pieces = 6;
    m.set_view_origin(Some(Vec3::new(0.0, 2.0, 5.0)));
    let block = spawn_box(
        &mut w, Vec3::new(0.0, -4.0, 0.0), Vec3::splat(0.6), 2, 1000.0, Some(("stone", 0.2, 0.35)),
    );
    w.set(block, Breakable::NAME, "shatter", &Value::U32(1)).unwrap();
    let ev_crumble = w.texts.put("crumble");
    let mut saw_crumble = false;
    for _ in 0..90 {
        m.step(&mut w, &pool, DT);
        if w.events.now().iter().any(|e| e.kind == ev_crumble) {
            saw_crumble = true;
        }
        w.end_tick();
    }
    assert!(
        saw_crumble,
        "expected crumble event when budget exceeded or pieces fell below fall_limit_y",
    );
    let (_, moving) = m.body_counts();
    assert!(moving <= 6, "loose pieces exceeded budget or were not culled: {moving}");
}

#[test]
fn metal_bends_before_tearing_and_glass_cracks_from_impact() {
    let pool = Pool::new(1);
    let mut w = new_world();
    spawn_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(20.0, 0.5, 20.0), 0, 2000.0, None);
    let plate = spawn_box(
        &mut w, Vec3::new(0.0, 1.5, 0.0), Vec3::new(1.5, 1.5, 0.08),
        0, 7800.0, Some(("metal", 1.0, 0.6)),
    );
    let pane = spawn_box(
        &mut w, Vec3::new(10.0, 1.5, 0.0), Vec3::new(1.5, 1.5, 0.05),
        0, 2500.0, Some(("glass", 1.0, 0.5)),
    );
    let mut m = Mechanics::new();
    m.step(&mut w, &pool, DT);
    // Hit metal plate moderately: should accumulate bend before tearing bonds off.
    let ball = spawn_box(&mut w, Vec3::new(0.0, 1.5, 1.5), Vec3::splat(0.25), 2, 2000.0, None);
    w.set(ball, "body", "velocity", &Value::Vec3(Vec3::new(0.0, 0.0, -4.0))).unwrap();
    for _ in 0..20 { m.step(&mut w, &pool, DT); w.end_tick(); }
    let metal_r = m.rubble.get(&plate.index).expect("metal rubble exists");
    assert!(metal_r.bend.iter().any(|&b| b > 0.0), "metal should accumulate plastic bend");
    assert_eq!(loose_of(&w, plate), 0, "moderate hit should bend metal before tearing pieces off");

    // Second heavy hit tears the already-bent metal apart.
    w.set(ball, "place", "position", &Value::Vec3(Vec3::new(0.0, 1.5, 1.5))).unwrap();
    w.set(ball, "body", "density", &Value::F32(7000.0)).unwrap();
    w.set(ball, "body", "velocity", &Value::Vec3(Vec3::new(0.0, 0.0, -25.0))).unwrap();
    for _ in 0..20 { m.step(&mut w, &pool, DT); w.end_tick(); }
    assert!(loose_of(&w, plate) > 0, "heavy follow-up hit should tear bent metal apart");

    // Hit glass pane off-center: should switch to radial impact pattern recording impact point.
    let dart = spawn_box(&mut w, Vec3::new(10.6, 2.0, 1.0), Vec3::splat(0.15), 2, 5000.0, None);
    w.set(dart, "body", "velocity", &Value::Vec3(Vec3::new(0.0, 0.0, -25.0))).unwrap();
    for _ in 0..20 { m.step(&mut w, &pool, DT); w.end_tick(); }
    let glass_r = m.rubble.get(&pane.index).expect("glass rubble exists");
    assert!(glass_r.impact.is_some(), "glass should record radial impact point");
    assert!(glass_r.links.iter().all(|l| (l.cell as usize) < glass_r.stands.len()) && (glass_r.is_open || !glass_r.links.is_empty() || glass_r.grounded.contains(&true)));
    assert!(loose_of(&w, pane) > 0, "glass should shatter from impact");
}

#[test]
fn walker_ragdoll_keeps_velocity_and_stands_up_with_exact_save_load() {
    let pool = Pool::new(2);
    let mut w = new_world();
    spawn_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(30.0, 0.5, 30.0), 0, 2000.0, None);
    let hero = w.spawn(Some("hero"));
    w.add(hero, w.table_number("place").unwrap()).unwrap();
    w.add(hero, w.table_number("walker").unwrap()).unwrap();
    w.add(hero, w.table_number(RagdollRig::NAME).unwrap()).unwrap();
    w.set(hero, "place", "position", &Value::Vec3(Vec3::new(0.0, 0.92, 0.0))).unwrap();
    w.set(hero, "walker", "wish", &Value::Vec3(Vec3::new(4.5, 0.0, 0.0))).unwrap();
    let mut m = Mechanics::new();
    for _ in 0..20 { m.step(&mut w, &pool, DT); w.end_tick(); }
    let start_x = match w.get(hero, "place", "position").unwrap() { Value::Vec3(v) => v.x, _ => 0.0 };

    // Turn into ragdoll with zero explicit velocity -> must inherit Walker's forward speed!
    w.set(hero, RagdollRig::NAME, "active", &Value::U32(1)).unwrap();
    for _ in 0..10 { m.step(&mut w, &pool, DT); w.end_tick(); }
    let rag_poses = m.ragdoll_bone_poses(hero).expect("ragdoll active");
    assert!(
        rag_poses[0].0.x > start_x + 0.3,
        "ragdoll lost walker speed: {} -> {}", start_x, rag_poses[0].0.x,
    );

    // Trigger stand-up by setting active back to 0 and verify smooth blend + save/load determinism.
    w.set(hero, RagdollRig::NAME, "active", &Value::U32(0)).unwrap();
    m.step(&mut w, &pool, DT);
    w.end_tick();
    assert!(m.is_standing_up(hero), "should enter stand-up blend");
    let w_snap = w.save();
    let m_snap = m.save();
    let mut w2 = World::load(&w_snap).unwrap();
    let mut m2 = Mechanics::new();
    m2.load(&w2, &m_snap).unwrap();
    for _ in 0..30 {
        m.step(&mut w, &pool, DT); w.end_tick();
        m2.step(&mut w2, &pool, DT); w2.end_tick();
    }
    assert_eq!(w.hash(), w2.hash(), "stand-up save/load diverged");
    assert!(!m.is_standing_up(hero), "stand-up should finish within 0.5 s");
    let q = match w.get(hero, "place", "rotation").unwrap() { Value::Quat(q) => q, _ => unreachable!() };
    assert!((q * Vec3::Y).y > 0.99, "hero did not stand upright: {q:?}");
    let py = match w.get(hero, "place", "position").unwrap() { Value::Vec3(v) => v.y, _ => -1.0 };
    assert!((py - 0.9).abs() < 0.15, "hero not grounded upright: y={py}");
}

#[test]
fn what_stands_still_is_told_once_and_the_same_after_loading() {
    let pool = Pool::new(2);
    let mut w = new_world();
    let mut m = Mechanics::new();
    spawn_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(20.0, 0.5, 20.0), 0, 1.0, None);
    let wall = spawn_box(&mut w, Vec3::new(0.0, 1.0, 5.0), Vec3::new(2.0, 1.0, 0.2), 0, 1.0, None);
    let door = spawn_box(&mut w, Vec3::new(5.0, 1.0, 5.0), Vec3::new(0.5, 1.0, 0.1), 1, 1.0, None);
    let stone = spawn_box(&mut w, Vec3::new(-5.0, 0.6, 0.0), Vec3::splat(0.5), 2, 1.0, None);
    let mut still = StillSolids::default();
    let step = |w: &mut World, m: &mut Mechanics, still: &mut StillSolids| {
        m.step(w, &pool, DT);
        w.end_tick();
        still.look(m, w)
    };
    let touches = |all: &[aero_math::Aabb], x: f32, z: f32| all.iter().any(|b| b.max.y > 0.1 && b.min.x <= x && b.max.x >= x && b.min.z <= z && b.max.z >= z);
    let first = step(&mut w, &mut m, &mut still);
    assert!(touches(&first, 0.0, 5.0) && touches(&first, 5.0, 5.0) && !touches(&first, -5.0, 0.0));
    let later: Vec<_> = (0..200).flat_map(|_| step(&mut w, &mut m, &mut still)).collect();
    assert_eq!(later.len(), 1, "only the stone that fell asleep: {later:?}");
    assert!(touches(&later, -5.0, 0.0));
    // The wall is put elsewhere: its old and its new place.
    w.set(wall, "place", "position", &Value::Vec3(Vec3::new(10.0, 1.0, 5.0))).unwrap();
    let moved = step(&mut w, &mut m, &mut still);
    assert!(touches(&moved, 0.0, 5.0) && touches(&moved, 10.0, 5.0));
    // A door in motion is no obstacle, and at rest it is one again.
    for i in 1..=10 {
        w.set(door, "place", "position", &Value::Vec3(Vec3::new(5.0, 1.0 + i as f32 * 0.2, 5.0))).unwrap();
        let told = step(&mut w, &mut m, &mut still);
        assert_eq!(told.len(), (i == 1) as usize, "{i}: {told:?}");
    }
    let near = aero_math::Aabb::around(Vec3::new(5.0, 3.0, 5.0), Vec3::splat(0.4));
    assert!(still.now(&m).within(&near).is_empty());
    let rests: Vec<_> = (0..5).flat_map(|_| step(&mut w, &mut m, &mut still)).collect();
    assert_eq!(rests.len(), 1);
    assert_eq!(still.now(&m).within(&near).len(), 1);
    // Loaded, it knows what was told already.
    let mut other = Mechanics::new();
    other.load(&w, &m.save()).unwrap();
    let mut known = StillSolids::default();
    known.look(&other, &w);
    let mut there = w.clone();
    for i in 0..30 {
        if i == 3 {
            for w in [&mut w, &mut there] {
                w.set(stone, "place", "position", &Value::Vec3(Vec3::new(-5.0, 4.0, 0.0))).unwrap();
            }
        }
        assert_eq!(step(&mut w, &mut m, &mut still), step(&mut there, &mut other, &mut known));
    }
}
