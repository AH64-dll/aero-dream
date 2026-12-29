//! Ground system tests: solid squares, distant LODs, `earth` entity edits, undo, save/load, and speed.
use crate::*;
use aero_game::{Around, Said, System};
use aero_jobs::Pool;
use aero_math::{Vec2, Vec3};
use aero_script::components::{engine_schemas, Camera, Earth, Place};
use aero_script::Component;
use aero_world::{Text, Value, World};
use std::time::Instant;

fn world() -> World {
    let mut w = World::new();
    engine_schemas().into_iter().for_each(|s| { w.define(s).unwrap(); });
    let cam = w.spawn(Some("cam"));
    let ground = w.spawn(Some("ground"));
    for (e, name) in [(cam, Place::NAME), (cam, Camera::NAME), (ground, Terrain::NAME)] {
        w.add(e, w.table_number(name).unwrap()).unwrap();
    }
    w.set(cam, Place::NAME, "position", &Value::Vec3(Vec3::new(20.0, 20.0, 20.0))).unwrap();
    w.set(ground, Terrain::NAME, "size", &Value::U32(29)).unwrap();
    w.set(ground, Terrain::NAME, "view_dist", &Value::F32(200.0)).unwrap();
    w
}

fn step(system: &mut TerrainSystem, world: &mut World, pool: &Pool) {
    system.step(world, &Around::alone(pool, 1.0 / 60.0));
}

fn say(system: &mut TerrainSystem, world: &mut World, line: &str) -> Result<Said, String> {
    let words: Vec<String> = line.split(' ').map(String::from).collect();
    system.command(world, &words[0], &words[1..], &Pool::new(2)).unwrap()
}

/// Applies the `add earth-1+ place ... earth ...` string produced by `Said::Edit` directly to `world`.
fn apply_earth_cmd(world: &mut World, cmd: &str) -> aero_world::Entity {
    let parts: Vec<&str> = cmd.split_whitespace().collect();
    assert_eq!(parts[0], "add", "expected add command, got: {cmd}");
    let name = parts[1].strip_suffix('+').unwrap_or(parts[1]);
    let e = world.spawn(Some(name));
    let mut comp = "";
    for tok in &parts[2..] {
        if let Some((k, v)) = tok.split_once('=') {
            let val = if k == "position" {
                let c: Vec<f32> = v.split(',').map(|s| s.parse().unwrap()).collect();
                Value::Vec3(Vec3::new(c[0], c[1], c[2]))
            } else if k == "order" {
                Value::U32(v.parse().unwrap())
            } else if matches!(k, "how" | "look" | "points") {
                Value::Text(world.texts.put(v))
            } else {
                Value::F32(v.parse().unwrap())
            };
            world.set(e, comp, k, &val).unwrap();
        } else {
            comp = tok;
            world.add(e, world.table_number(comp).unwrap()).unwrap();
        }
    }
    e
}

fn run_edit(system: &mut TerrainSystem, world: &mut World, line: &str) -> aero_world::Entity {
    match say(system, world, line).unwrap() {
        Said::Edit(cmd) => apply_earth_cmd(world, &cmd),
        Said::Words(w) => panic!("expected Said::Edit for '{line}', got Words({w})"),
    }
}

fn stamps(system: &TerrainSystem) -> Vec<(aero_render::GroundKey, u64)> {
    system.solid().map(|s| (s.key, s.stamp)).collect()
}

#[test]
fn everything_in_sight_is_covered_once() {
    let (mut w, mut system, pool) = (world(), TerrainSystem::new(), Pool::new(4));
    step(&mut system, &mut w, &pool);
    // Distant horizon tiles stream asynchronously so tick 1 stays fast; wait for them here.
    system.finish_waiting();
    step(&mut system, &mut w, &pool);
    let seen: Vec<_> = system.seen().collect();
    assert!(seen.iter().any(|s| s.0.level > 1), "far squares aren't larger");
    for i in 0..400 {
        let at = Vec2::new((i % 20) as f32 * 13.7 - 110.0, (i / 20) as f32 * 13.7 - 110.0);
        let over = seen.iter().filter(|(key, _)| {
            let side = 28.0 * (1 << key.level) as f32;
            (at.x / side).floor() as i32 == key.x && (at.y / side).floor() as i32 == key.z
        });
        assert_eq!(over.count(), 1, "at {at:?}");
    }
}

#[test]
fn neighbours_agree_at_their_border_after_any_change() {
    let (mut w, mut system, pool) = (world(), TerrainSystem::new(), Pool::new(2));
    step(&mut system, &mut w, &pool);
    system.finish_waiting();
    for line in [
        "ground raise 28,10 9 6",
        "ground smooth 28,10 8",
        "ground flatten 30,20 6 3",
        "ground road 5,5 28,14 50,20 4",
        "ground river 28,0 28,28 4",
    ] {
        run_edit(&mut system, &mut w, line);
    }
    step(&mut system, &mut w, &pool);
    let solid: Vec<_> = system.solid().collect();
    let find = |x| solid.iter().find(|s| s.key.x == x && s.key.z == 0).unwrap().tile.clone();
    let (left, right) = (find(0), find(1));
    for z in 0..29 {
        let (a, b) = (left.heights[z * 29 + 28], right.heights[z * 29]);
        assert!((a - b).abs() < 1e-3, "at {z}: {a} and {b}");
    }
}

#[test]
fn two_agents_edit_and_each_undoes_its_own() {
    let (mut w, mut system, pool) = (world(), TerrainSystem::new(), Pool::new(2));
    step(&mut system, &mut w, &pool);
    system.finish_waiting();
    let base = stamps(&system);
    let h0_a = system.query_at(Vec2::new(10.0, 10.0), &pool).unwrap().0;
    let h0_b = system.query_at(Vec2::new(40.0, 10.0), &pool).unwrap().0;
    let e_a = run_edit(&mut system, &mut w, "ground raise 10,10 6 9");
    let e_b = run_edit(&mut system, &mut w, "ground raise 40,10 6 7");
    step(&mut system, &mut w, &pool);
    let h1_a = system.query_at(Vec2::new(10.0, 10.0), &pool).unwrap().0;
    let h1_b = system.query_at(Vec2::new(40.0, 10.0), &pool).unwrap().0;
    assert!(h1_a > h0_a + 7.0 && h1_b > h0_b + 5.0);
    // Agent A undoes only its own edit entity.
    w.despawn(e_a);
    step(&mut system, &mut w, &pool);
    let h2_a = system.query_at(Vec2::new(10.0, 10.0), &pool).unwrap().0;
    let h2_b = system.query_at(Vec2::new(40.0, 10.0), &pool).unwrap().0;
    assert!((h2_a - h0_a).abs() < 1e-3);
    assert!((h2_b - h1_b).abs() < 1e-3);
    // Agent B undoes its own edit entity.
    w.despawn(e_b);
    step(&mut system, &mut w, &pool);
    assert_eq!(base, stamps(&system));
}

#[test]
fn keep_and_restart_and_save_load_preserve_ground_with_empty_system_save() {
    let (mut w, mut system, pool) = (world(), TerrainSystem::new(), Pool::new(3));
    step(&mut system, &mut w, &pool);
    system.finish_waiting();
    let before = stamps(&system);
    let mut kept_cmds = Vec::new();
    for line in [
        "ground raise 16,16 6 8",
        "ground road 4,4 24,20 4",
        "ground paint snow 16,16 5",
    ] {
        if let Said::Edit(cmd) = say(&mut system, &mut w, line).unwrap() {
            apply_earth_cmd(&mut w, &cmd);
            kept_cmds.push(cmd);
        } else {
            panic!("expected Said::Edit");
        }
    }
    step(&mut system, &mut w, &pool);
    let changed = stamps(&system);
    assert_ne!(before, changed);
    assert!(matches!(say(&mut system, &mut w, "ground at 16,16").unwrap(), Said::Words(s) if s.contains("snow")));

    // System save holds only the v3 empty header (no edits).
    let sys_bytes = system.save();
    assert_eq!(sys_bytes.len(), 12);
    let world_bytes = w.save();

    // Save + load roundtrip gives bit-identical ground.
    let loaded_world = World::load(&world_bytes).unwrap();
    let mut other = TerrainSystem::new();
    other.load(&loaded_world, &sys_bytes).unwrap();
    let mut lw = loaded_world;
    step(&mut other, &mut lw, &Pool::new(1));
    other.finish_waiting();
    assert_eq!(changed, stamps(&other));

    // Legacy v2 bytes are rejected by v3 loader.
    let legacy = encode_edits(&[]);
    assert!(other.load(&lw, &legacy).is_err());

    // Keep + restart replays only the emitted `add earth-...` commands into a fresh world.
    let mut fresh = world();
    for cmd in &kept_cmds {
        apply_earth_cmd(&mut fresh, cmd);
    }
    let mut restarted = TerrainSystem::new();
    step(&mut restarted, &mut fresh, &Pool::new(2));
    restarted.finish_waiting();
    assert_eq!(changed, stamps(&restarted));
    assert!(system.edit_count() == 3 && restarted.edit_count() == 3);
}

#[test]
fn moving_an_edit_every_tick_stays_under_4ms() {
    let (mut w, mut system, pool) = (world(), TerrainSystem::new(), Pool::new(4));
    step(&mut system, &mut w, &pool);
    let e = w.spawn(Some("mover"));
    for comp in [Place::NAME, Earth::NAME] {
        w.add(e, w.table_number(comp).unwrap()).unwrap();
    }
    let how = w.texts.put("raise");
    w.set(e, Earth::NAME, "how", &Value::Text(how)).unwrap();
    w.set(e, Earth::NAME, "radius", &Value::F32(10.0)).unwrap();
    w.set(e, Earth::NAME, "amount", &Value::F32(5.0)).unwrap();
    w.set(e, Earth::NAME, "look", &Value::Text(Text(0))).unwrap();
    step(&mut system, &mut w, &pool);
    let mut all_ms = Vec::new();
    for i in 1..=30 {
        let p = Vec3::new(14.0 + i as f32 * 0.4, 0.0, 14.0);
        w.set(e, Place::NAME, "position", &Value::Vec3(p)).unwrap();
        let t0 = Instant::now();
        step(&mut system, &mut w, &pool);
        all_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    // Other tests take the cores away now and then.
    all_ms.sort_by(f64::total_cmp);
    assert!(all_ms[22] < 4.0, "moving earth edit takes {:.2} ms (limit 4 ms)", all_ms[22]);
}

#[test]
fn a_change_reaches_squares_that_are_on_their_way() {
    let (mut w, mut system, pool) = (world(), TerrainSystem::new(), Pool::new(2));
    let cam = w.find("cam").unwrap();
    step(&mut system, &mut w, &pool);
    w.set(cam, Place::NAME, "position", &Value::Vec3(Vec3::new(420.0, 20.0, 20.0))).unwrap();
    step(&mut system, &mut w, &pool);
    run_edit(&mut system, &mut w, "ground raise 520,20 40 50");
    step(&mut system, &mut w, &pool);
    system.finish_waiting();
    step(&mut system, &mut w, &pool);
    let most = system.seen().map(|(_, m)| m.bounds.max.y).fold(0.0, f32::max);
    assert!(most > 40.0, "the new hill is {most} high");
}

#[test]
fn a_walk_never_leaves_a_hole_and_keeps_no_heap() {
    let (mut w, mut system, pool) = (world(), TerrainSystem::new(), Pool::new(2));
    let cam = w.find("cam").unwrap();
    for i in 0..200 {
        let at = Vec3::new(20.0 + i as f32 * 9.0, 20.0, 20.0);
        w.set(cam, Place::NAME, "position", &Value::Vec3(at)).unwrap();
        step(&mut system, &mut w, &pool);
        system.finish_waiting();
        let under = system.solid().find(|s| s.key.x == (at.x / 28.0).floor() as i32 && s.key.z == 0);
        assert!(under.is_some(), "nothing to stand on at {at:?}");
    }
    system.finish_waiting();
    step(&mut system, &mut w, &pool);
    let kept = system.seen().count();
    assert!(kept > 20 && kept < 200, "{kept} squares");
}

#[test]
fn what_is_seen_has_no_holes_while_new_ground_is_made() {
    let (mut w, mut system, pool) = (world(), TerrainSystem::new(), Pool::new(2));
    let cam = w.find("cam").unwrap();
    step(&mut system, &mut w, &pool);
    system.finish_waiting();
    let mut covered = std::collections::BTreeSet::new();
    for i in 0..120 {
        let at = Vec3::new(20.0 + i as f32 * 11.0, 20.0, 20.0 + i as f32 * 3.0);
        w.set(cam, Place::NAME, "position", &Value::Vec3(at)).unwrap();
        // The workers get different amounts of time, as in a real game.
        std::thread::sleep(std::time::Duration::from_micros(i % 7 * 300));
        step(&mut system, &mut w, &pool);
        for place in (0..70).flat_map(|x| (-8..24).map(move |z| [x, z])) {
            let (x, z) = (place[0] as f32 * 20.0 + 3.0, place[1] as f32 * 20.0 + 3.0);
            let count = system.seen().filter(|(k, _)| {
                let s = 28.0 * (1u32 << k.level) as f32;
                (x / s).floor() as i32 == k.x && (z / s).floor() as i32 == k.z
            }).count();
            assert!(count < 2, "{count} squares at {x},{z} in step {i}");
            let is_near = Vec2::new(x - at.x, z - at.z).length() < 150.0;
            assert!(count == 1 || !is_near || !covered.contains(&place), "a hole at {x},{z} in step {i}");
            if count == 1 { covered.insert(place); } else { covered.remove(&place); }
        }
    }
}

#[test]
fn bad_commands_say_what_is_wrong() {
    let (mut w, mut system) = (World::new(), TerrainSystem::new());
    assert!(system.command(&w, "other", &[], &Pool::new(1)).is_none());
    for line in [
        "ground raise 1,2 3 4",
        "ground raise NaN,2 3 4",
        "ground paint lava 1,1 3",
        "ground plant cactus 1,1 3",
        "ground road 1,1",
        "ground",
        "ground undo",
        "ground at 1,1",
    ] {
        match say(&mut system, &mut w, line) {
            Err(msg) => assert!(!msg.is_empty(), "{line}"),
            Ok(_) => panic!("expected error for '{line}'"),
        }
    }
}

#[test]
fn extreme_distance_and_huge_view_dist_stay_bounded() {
    let (mut w, mut system, pool) = (world(), TerrainSystem::new(), Pool::new(2));
    let ground = w.find("ground").unwrap();
    let cam = w.find("cam").unwrap();
    w.add(ground, w.table_number(Place::NAME).unwrap()).unwrap();
    // Move terrain & camera 1e30 away (matches fuzz_live `set *.place.position-=1e30`).
    w.set(ground, Place::NAME, "position", &Value::Vec3(Vec3::splat(-1e30))).unwrap();
    w.set(cam, Place::NAME, "position", &Value::Vec3(Vec3::splat(-1e30))).unwrap();
    step(&mut system, &mut w, &pool);
    assert_eq!(system.solid().count(), 0);
    assert_eq!(system.seen().count(), 0);

    // Move back to origin with absurd view_dist: squares stay strictly capped.
    w.set(ground, Place::NAME, "position", &Value::Vec3(Vec3::ZERO)).unwrap();
    w.set(cam, Place::NAME, "position", &Value::Vec3(Vec3::new(0.0, 20.0, 0.0))).unwrap();
    w.set(ground, Terrain::NAME, "view_dist", &Value::F32(8192.0)).unwrap();
    step(&mut system, &mut w, &pool);
    system.finish_waiting();
    assert!(system.seen().count() <= 96, "seen={}", system.seen().count());
    assert!(system.solid().count() <= 64, "solid={}", system.solid().count());
}

#[test]
fn ground_is_solid_at_once_and_stays_the_same_when_workers_finish() {
    let (mut w, mut system, pool) = (world(), TerrainSystem::new(), Pool::new(4));
    let ground = w.find("ground").unwrap();
    w.set(ground, Terrain::NAME, "seed", &Value::U32(99_123)).unwrap();
    step(&mut system, &mut w, &pool);
    let early: Vec<_> = system.solid().map(|s| (s.key, s.stamp)).collect();
    assert!(!early.is_empty() && early.len() == system.solid.len());
    system.catch_up(&mut w, &Around::alone(&pool, 1.0 / 60.0));
    assert_eq!(system.whole_squares(), early.len());
    assert_eq!(early, system.solid().map(|s| (s.key, s.stamp)).collect::<Vec<_>>());
}

#[test]
fn survey_reads_edits_preserves_order_and_leaves_distant_tiles_unloaded() {
    let (mut w, mut system, pool) = (world(), TerrainSystem::new(), Pool::new(2));
    let ground = w.find("ground").unwrap();
    w.set(ground, Terrain::NAME, "kind", &Value::U32(5)).unwrap();
    step(&mut system, &mut w, &pool);
    system.finish_waiting();
    let initial = (system.version(), system.whole_squares());
    let request = "ground sample 10,10 -1200,300 10,10";
    let Said::Words(base) = say(&mut system, &mut w, request).unwrap() else { panic!() };
    assert_eq!(base.matches(r#""height_m":0"#).count(), 3, "{base}");
    assert_eq!(base.matches(r#""normal":[0,1,0]"#).count(), 3, "{base}");
    assert_eq!((system.version(), system.whole_squares()), initial);
    let edit = run_edit(&mut system, &mut w, "ground raise 10,10 6 9");
    let Said::Words(changed) = say(&mut system, &mut w, request).unwrap() else { panic!() };
    assert_eq!(changed.matches(r#""height_m":9"#).count(), 2, "{changed}");
    assert!(changed.find(r#""x_m":10"#).unwrap() < changed.find(r#""x_m":-1200"#).unwrap());
    w.despawn(edit);
    let Said::Words(restored) = say(&mut system, &mut w, request).unwrap() else { panic!() };
    assert_eq!(base, restored);
    for bad in ["ground sample", "ground sample 0,0 1,nan", "ground sample 1,2,3"] {
        assert!(say(&mut system, &mut w, bad).is_err());
    }
}
