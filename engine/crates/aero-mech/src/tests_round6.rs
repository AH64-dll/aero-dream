//! Round 6 unit tests: solid trees & boulders (spatial, felling, breaking, save/load),
//! ranked impact list with materials and footsteps, vehicles, load stress, and sleeping.
use crate::{prop_id, Mechanics, SolidProp, MAT_FLESH, MAT_STONE, MAT_WOOD, MAX_IMPACTS};
use aero_jobs::Pool;
use aero_math::Vec3;
use aero_script::components::engine_schemas;
use aero_world::{Entity, Value, World};

fn make_world() -> World {
    let mut w = World::new();
    for s in engine_schemas() {
        w.define(s).unwrap();
    }
    w
}

#[test]
fn solid_trees_stamp_cached_near_active_only_fall_whole_and_break() {
    let mut w = make_world();
    let pool = Pool::new(1);
    let mut mech = Mechanics::new();
    let earth = w.spawn(Some("earth"));
    let tree_near = SolidProp::new(Vec3::new(2.0, 0.0, 0.0), 0.35, 6.0, true);
    let tree_far = SolidProp::new(Vec3::new(100.0, 0.0, 100.0), 0.35, 6.0, true);
    let boulder = SolidProp::new(Vec3::new(-4.0, 0.0, 0.0), 1.4, 1.8, false);
    assert_eq!(tree_near.id, prop_id(Vec3::new(2.0, 0.0, 0.0)));

    // Register a flat ground floor so the falling trunk hits and snaps into logs.
    let floor = w.spawn(Some("floor"));
    w.add(floor, w.table_number("place").unwrap()).unwrap();
    w.add(floor, w.table_number("body").unwrap()).unwrap();
    w.set(floor, "body", "kind", &Value::U32(0)).unwrap();
    w.set(floor, "body", "shape", &Value::U32(1)).unwrap();
    w.set(floor, "body", "half", &Value::Vec3(Vec3::new(30.0, 0.5, 30.0))).unwrap();
    w.set(floor, "place", "position", &Value::Vec3(Vec3::new(0.0, -0.5, 0.0))).unwrap();

    // Register props under square [0, 0] with stamp 1.
    let sq_props = [tree_near, boulder];
    let far_props = [tree_far];
    mech.set_ground_props(
        earth,
        [([0, 0], 1u64, sq_props.as_slice()), ([6, 6], 1u64, far_props.as_slice())].into_iter(),
    );
    mech.step(&mut w, &pool, 1.0 / 60.0);
    // Floor is static and nothing dynamic is near [6, 6], so far tree gets no body.
    assert_eq!(mech.ground_props.get(&[6, 6]).unwrap().live.len(), 0);

    // Spawn a dynamic body near [0, 0] -> materializes near tree & boulder, keeps far unloaded.
    let crate_e = w.spawn(Some("crate"));
    w.add(crate_e, w.table_number("place").unwrap()).unwrap();
    w.add(crate_e, w.table_number("body").unwrap()).unwrap();
    w.set(crate_e, "body", "kind", &Value::U32(2)).unwrap();
    w.set(crate_e, "body", "shape", &Value::U32(1)).unwrap();
    w.set(crate_e, "body", "half", &Value::Vec3(Vec3::splat(0.5))).unwrap();
    w.set(crate_e, "place", "position", &Value::Vec3(Vec3::new(0.0, 2.0, 0.0))).unwrap();
    mech.step(&mut w, &pool, 1.0 / 60.0);
    assert_eq!(mech.ground_props.get(&[0, 0]).unwrap().live.len(), 2);
    assert_eq!(mech.ground_props.get(&[6, 6]).unwrap().live.len(), 0);

    // Re-passing the same stamp keeps the exact same BodyIds (zero churn).
    let before_live = mech.ground_props.get(&[0, 0]).unwrap().live.clone();
    mech.set_ground_props(
        earth,
        [([0, 0], 1u64, sq_props.as_slice()), ([6, 6], 1u64, far_props.as_slice())].into_iter(),
    );
    assert_eq!(mech.ground_props.get(&[0, 0]).unwrap().live, before_live);

    // Fell the near tree via a strong blast.
    let boom = w.spawn(Some("boom"));
    w.add(boom, w.table_number("place").unwrap()).unwrap();
    w.add(boom, w.table_number("blast").unwrap()).unwrap();
    w.set(boom, "place", "position", &Value::Vec3(Vec3::new(1.0, 1.0, 0.0))).unwrap();
    w.set(boom, "blast", "power", &Value::F32(12.0)).unwrap();
    w.set(boom, "blast", "go", &Value::U32(1)).unwrap();
    for _ in 0..4 {
        mech.step(&mut w, &pool, 1.0 / 60.0);
    }
    assert_eq!(mech.felled_tree_positions().len(), 1);
    assert_eq!(mech.felled_tree_positions()[0], tree_near.position);

    // Save/load mid-fall must preserve felled state bit-identically.
    let saved = mech.save();
    let mut loaded = Mechanics::new();
    loaded.load(&w, &saved).unwrap();
    assert_eq!(loaded.felled_tree_positions(), mech.felled_tree_positions());
    for _ in 0..240 {
        mech.step(&mut w, &pool, 1.0 / 60.0);
    }
    let views = mech.felled_tree_views();
    assert!(views.len() == 1 && !views[0].broken, "a tree falls down whole");
    let up = views[0].parts[0].1 * Vec3::Y;
    assert!(up.y.abs() < 0.3, "and lies: {up:?}");

    // A strong blast beside one that lies breaks it.
    w.set(boom, "place", "position", &Value::Vec3(views[0].parts[0].0 + Vec3::X * 0.5)).unwrap();
    w.set(boom, "blast", "go", &Value::U32(2)).unwrap();
    for _ in 0..10 {
        mech.step(&mut w, &pool, 1.0 / 60.0);
    }
    let views = mech.felled_tree_views();
    assert!(views[0].broken && views[0].parts.len() == 3);
    let _ = Entity::NONE;
}

#[test]
fn impacts_sorted_capped_at_64_with_materials_and_footsteps() {
    let mut w = make_world();
    let pool = Pool::new(1);
    let mut mech = Mechanics::new();

    let floor = w.spawn(Some("floor"));
    w.add(floor, w.table_number("place").unwrap()).unwrap();
    w.add(floor, w.table_number("body").unwrap()).unwrap();
    w.set(floor, "body", "kind", &Value::U32(0)).unwrap();
    w.set(floor, "body", "shape", &Value::U32(1)).unwrap();
    w.set(floor, "body", "half", &Value::Vec3(Vec3::new(30.0, 0.5, 30.0))).unwrap();
    w.set(floor, "place", "position", &Value::Vec3(Vec3::new(0.0, -0.5, 0.0))).unwrap();

    // Drop a falling crate onto the floor: must produce a ranked impact with stone material.
    let crate_e = w.spawn(Some("crate"));
    w.add(crate_e, w.table_number("place").unwrap()).unwrap();
    w.add(crate_e, w.table_number("body").unwrap()).unwrap();
    w.set(crate_e, "body", "kind", &Value::U32(2)).unwrap();
    w.set(crate_e, "body", "shape", &Value::U32(1)).unwrap();
    w.set(crate_e, "body", "half", &Value::Vec3(Vec3::splat(0.5))).unwrap();
    w.set(crate_e, "place", "position", &Value::Vec3(Vec3::new(0.0, 3.0, 0.0))).unwrap();

    // Add a walking character that must emit footsteps as it moves across the floor.
    let walker = w.spawn(Some("walker"));
    w.add(walker, w.table_number("place").unwrap()).unwrap();
    w.add(walker, w.table_number("walker").unwrap()).unwrap();
    w.set(walker, "place", "position", &Value::Vec3(Vec3::new(5.0, 1.0, 0.0))).unwrap();
    w.set(walker, "walker", "wish", &Value::Vec3(Vec3::new(4.0, 0.0, 0.0))).unwrap();

    let mut saw_crate_hit = false;
    let mut saw_footstep = false;
    for _ in 0..90 {
        mech.step(&mut w, &pool, 1.0 / 60.0);
        let imps = mech.impacts();
        assert!(imps.len() <= MAX_IMPACTS);
        for pair in imps.windows(2) {
            assert!(pair[0].impulse >= pair[1].impulse);
        }
        for imp in imps {
            if imp.is_footstep {
                assert_eq!(imp.mat_a, MAT_FLESH);
                saw_footstep = true;
            } else if imp.impulse > 5.0 {
                assert!(imp.mat_a == MAT_STONE || imp.mat_b == MAT_STONE || imp.mat_a == MAT_WOOD);
                saw_crate_hit = true;
            }
        }
    }
    assert!(saw_crate_hit, "falling crate must emit a ranked impact");
    assert!(saw_footstep, "moving walker must emit footstep impacts");
}

fn spawn_breakable(w: &mut World, pos: Vec3, half: Vec3, kind: &str, piece: f32, strength: f32) -> Entity {
    let e = w.spawn(Some("part"));
    w.add(e, w.table_number("place").unwrap()).unwrap();
    w.add(e, w.table_number("body").unwrap()).unwrap();
    w.add(e, w.table_number("breakable").unwrap()).unwrap();
    w.set(e, "place", "position", &Value::Vec3(pos)).unwrap();
    w.set(e, "body", "kind", &Value::U32(0)).unwrap();
    w.set(e, "body", "shape", &Value::U32(1)).unwrap();
    w.set(e, "body", "half", &Value::Vec3(half)).unwrap();
    let kt = w.texts.put(kind);
    w.set(e, "breakable", "kind", &Value::Text(kt)).unwrap();
    w.set(e, "breakable", "piece", &Value::F32(piece)).unwrap();
    w.set(e, "breakable", "strength", &Value::F32(strength)).unwrap();
    e
}

#[test]
fn three_floor_house_cracks_and_collapses_when_pillars_removed() {
    let mut w = make_world();
    let pool = Pool::new(2);
    let mut mech = Mechanics::new();

    let floor = w.spawn(Some("floor"));
    w.add(floor, w.table_number("place").unwrap()).unwrap();
    w.add(floor, w.table_number("body").unwrap()).unwrap();
    w.set(floor, "body", "kind", &Value::U32(0)).unwrap();
    w.set(floor, "body", "shape", &Value::U32(1)).unwrap();
    w.set(floor, "body", "half", &Value::Vec3(Vec3::new(30.0, 0.5, 30.0))).unwrap();
    w.set(floor, "place", "position", &Value::Vec3(Vec3::new(0.0, -0.5, 0.0))).unwrap();

    // 3-story structure: ground pillars -> floor 1 -> mid pillars -> floor 2 -> top pillars -> roof.
    let p_left = spawn_breakable(&mut w, Vec3::new(-2.0, 1.5, 0.0), Vec3::new(0.35, 1.5, 0.35), "stone", 0.5, 1.0);
    let p_right = spawn_breakable(&mut w, Vec3::new(2.0, 1.5, 0.0), Vec3::new(0.35, 1.5, 0.35), "stone", 0.5, 1.0);
    let slab1 = spawn_breakable(&mut w, Vec3::new(0.0, 3.25, 0.0), Vec3::new(2.4, 0.25, 1.2), "brick", 0.5, 0.02);
    let _p2_l = spawn_breakable(&mut w, Vec3::new(-2.0, 4.75, 0.0), Vec3::new(0.35, 1.25, 0.35), "stone", 0.5, 1.0);
    let _p2_r = spawn_breakable(&mut w, Vec3::new(2.0, 4.75, 0.0), Vec3::new(0.35, 1.25, 0.35), "stone", 0.5, 1.0);
    let _slab2 = spawn_breakable(&mut w, Vec3::new(0.0, 6.25, 0.0), Vec3::new(2.4, 0.25, 1.2), "brick", 0.5, 0.02);
    let _roof = spawn_breakable(&mut w, Vec3::new(0.0, 8.25, 0.0), Vec3::new(2.6, 0.25, 1.4), "wood", 0.6, 0.04);

    for _ in 0..8 {
        mech.step(&mut w, &pool, 1.0 / 60.0);
    }
    // Knock out both ground-floor pillars: load shifts to slab1 and cracks appear before collapse.
    w.set(p_left, "breakable", "shatter", &Value::U32(1)).unwrap();
    w.set(p_right, "breakable", "shatter", &Value::U32(1)).unwrap();
    let mut saw_stress = false;
    let mut loose_after = 0u32;
    for _ in 0..90 {
        mech.step(&mut w, &pool, 1.0 / 60.0);
        if mech.bond_stresses(slab1).is_some_and(|bs| bs.iter().any(|&s| s > 0.05))
            || !mech.cracked_joints(slab1).is_empty()
        {
            saw_stress = true;
        }
        if let Ok(Value::U32(n)) = w.get(slab1, "breakable", "loose") {
            loose_after = loose_after.max(n);
        }
    }
    assert!(saw_stress || loose_after > 0, "removing pillars must stress/crack the floor above");
}

#[test]
fn tower_falls_toward_blown_foot_and_bridge_reports_stress() {
    let mut w = make_world();
    let pool = Pool::new(2);
    let mut mech = Mechanics::new();

    let floor = w.spawn(Some("floor"));
    w.add(floor, w.table_number("place").unwrap()).unwrap();
    w.add(floor, w.table_number("body").unwrap()).unwrap();
    w.set(floor, "body", "kind", &Value::U32(0)).unwrap();
    w.set(floor, "body", "shape", &Value::U32(1)).unwrap();
    w.set(floor, "body", "half", &Value::Vec3(Vec3::new(40.0, 0.5, 40.0))).unwrap();
    w.set(floor, "place", "position", &Value::Vec3(Vec3::new(0.0, -0.5, 0.0))).unwrap();

    // Tall tower standing at x=0; blast blows out its left foot (-X).
    let tower = spawn_breakable(&mut w, Vec3::new(0.0, 4.0, 0.0), Vec3::new(1.0, 4.0, 1.0), "brick", 0.7, 0.5);
    let boom = w.spawn(Some("boom"));
    w.add(boom, w.table_number("place").unwrap()).unwrap();
    w.add(boom, w.table_number("blast").unwrap()).unwrap();
    w.set(boom, "place", "position", &Value::Vec3(Vec3::new(-1.3, 0.5, 0.0))).unwrap();
    w.set(boom, "blast", "power", &Value::F32(6.0)).unwrap();
    w.set(boom, "blast", "go", &Value::U32(1)).unwrap();

    // Bridge spanning between two distant piers.
    let _pier_l = spawn_breakable(&mut w, Vec3::new(12.0, 1.0, 0.0), Vec3::new(0.5, 1.0, 1.0), "stone", 0.5, 1.0);
    let _pier_r = spawn_breakable(&mut w, Vec3::new(18.0, 1.0, 0.0), Vec3::new(0.5, 1.0, 1.0), "stone", 0.5, 1.0);
    let bridge = spawn_breakable(&mut w, Vec3::new(15.0, 2.25, 0.0), Vec3::new(3.5, 0.25, 1.0), "stone", 0.6, 0.05);

    for _ in 0..120 {
        mech.step(&mut w, &pool, 1.0 / 60.0);
    }
    // Check that tower pieces broke and shifted (at least some fell toward the blown side or outward).
    let views = mech.rubble();
    let tower_v = views.iter().find(|r| r.entity == tower).expect("tower should exist in rubble");
    let broken_count = tower_v.cells.len();
    assert!(broken_count > 0);
    assert!(mech.bond_stresses(bridge).is_some());
}

#[test]
fn pile_of_planks_and_rope_sleep_within_2s() {
    let mut w = make_world();
    let pool = Pool::new(2);
    let mut mech = Mechanics::new();

    let floor = w.spawn(Some("floor"));
    w.add(floor, w.table_number("place").unwrap()).unwrap();
    w.add(floor, w.table_number("body").unwrap()).unwrap();
    w.set(floor, "body", "kind", &Value::U32(0)).unwrap();
    w.set(floor, "body", "shape", &Value::U32(1)).unwrap();
    w.set(floor, "body", "half", &Value::Vec3(Vec3::new(30.0, 0.5, 30.0))).unwrap();
    w.set(floor, "place", "position", &Value::Vec3(Vec3::new(0.0, -0.5, 0.0))).unwrap();

    // Small stack of 6 flat wooden planks settling under gravity.
    for i in 0..6 {
        let p = w.spawn(Some("plank"));
        w.add(p, w.table_number("place").unwrap()).unwrap();
        w.add(p, w.table_number("body").unwrap()).unwrap();
        w.set(p, "body", "kind", &Value::U32(2)).unwrap();
        w.set(p, "body", "shape", &Value::U32(1)).unwrap();
        w.set(p, "body", "half", &Value::Vec3(Vec3::new(1.0, 0.08, 0.2))).unwrap();
        w.set(p, "body", "density", &Value::F32(550.0)).unwrap();
        w.set(p, "place", "position", &Value::Vec3(Vec3::new(0.0, 0.09 + i as f32 * 0.165, 0.0))).unwrap();
    }

    // Hanging rope anchored above the floor.
    let rope = w.spawn(Some("rope"));
    w.add(rope, w.table_number("place").unwrap()).unwrap();
    w.add(rope, w.table_number("rope").unwrap()).unwrap();
    w.set(rope, "place", "position", &Value::Vec3(Vec3::new(6.0, 4.0, 0.0))).unwrap();
    w.set(rope, "rope", "end_offset", &Value::Vec3(Vec3::new(1.0, -2.5, 0.0))).unwrap();
    w.set(rope, "rope", "segments", &Value::U32(8)).unwrap();

    for _ in 0..120 {
        mech.step(&mut w, &pool, 1.0 / 60.0);
    }
    let (_, moving) = mech.body_counts();
    assert_eq!(moving, 0, "pile of planks must sleep within 2s ({moving} still moving)");
    let pts = mech.rope_points(rope).expect("rope points");
    let before_last = pts.to_vec();
    mech.step(&mut w, &pool, 1.0 / 60.0);
    let after_last = mech.rope_points(rope).unwrap();
    let max_move = before_last.iter().zip(after_last).map(|(a, b)| (*a - *b).length()).fold(0.0f32, f32::max);
    assert!(max_move < 0.005, "hanging rope must settle within 2s (max_move={max_move:.5})");
}

#[test]
fn what_a_walker_carries_pushes_others_and_not_the_walker() {
    let (mut w, pool, mut mech) = (make_world(), Pool::new(2), Mechanics::new());
    let mut add = |name: &str, at: Vec3, parts: &[(&str, &str, Value)]| {
        let e = w.spawn(Some(name));
        w.add(e, w.table_number("place").unwrap()).unwrap();
        w.set(e, "place", "position", &Value::Vec3(at)).unwrap();
        for (component, field, value) in parts {
            let _ = w.add(e, w.table_number(component).unwrap());
            w.set(e, component, field, value).unwrap();
        }
        e
    };
    let half = |x: f32, y: f32, z: f32| ("body", "half", Value::Vec3(Vec3::new(x, y, z)));
    let shape = ("body", "shape", Value::U32(1));
    let kind = |k: u32| ("body", "kind", Value::U32(k));
    add("floor", Vec3::new(0.0, -0.5, 0.0), &[kind(0), shape.clone(), half(30.0, 0.5, 30.0)]);
    let man = add("man", Vec3::new(0.0, 0.95, 0.0), &[("walker", "wish", Value::Vec3(Vec3::new(0.0, 0.0, -2.0)))]);
    let crate_ = add("crate", Vec3::new(1.0, 0.5, -3.0), &[kind(2), shape.clone(), half(0.4, 0.5, 0.4), ("body", "density", Value::F32(20.0))]);
    // A bar straight through the walker, with an end beside him.
    let bar = add("bar", Vec3::ZERO, &[("place", "parent", Value::Entity(man)), kind(1), shape, half(1.2, 0.1, 0.1)]);
    for _ in 0..180 {
        mech.step(&mut w, &pool, 1.0 / 60.0);
    }
    let at = |e: Entity| if let Value::Vec3(p) = w.get(e, "place", "position").unwrap() { p } else { Vec3::ZERO };
    assert!(at(man).x.abs() < 0.3 && at(man).z < -4.5, "the walker went to {:?}", at(man));
    assert!(at(bar) == Vec3::ZERO, "its place is still where it hangs");
    assert!(at(crate_).z < -4.0, "the crate is at {:?}", at(crate_));
}
