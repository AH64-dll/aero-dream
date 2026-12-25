//! The ground in a world: solid near what stands on it, seen from afar, changed by commands.
use crate::*;
use aero_game::{Around, Said, System};
use aero_jobs::Pool;
use aero_math::{Vec2, Vec3};
use aero_script::components::{engine_schemas, Camera, Place};
use aero_script::Component;
use aero_world::{Value, World};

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

fn say(system: &mut TerrainSystem, world: &World, line: &str) -> Result<String, String> {
    let words: Vec<String> = line.split(' ').map(String::from).collect();
    match system.command(world, &words[0], &words[1..], &Pool::new(2)).unwrap()? {
        Said::Words(words) | Said::Edit(words) => Ok(words),
    }
}

fn stamps(system: &TerrainSystem) -> Vec<(aero_render::GroundKey, u64)> {
    system.solid().map(|s| (s.key, s.stamp)).collect()
}

#[test]
fn everything_in_sight_is_covered_once() {
    let (mut w, mut system, pool) = (world(), TerrainSystem::new(), Pool::new(4));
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
    // All of them right on the border at x = 28.
    for line in ["ground raise 28,10 9 6", "ground smooth 28,10 8", "ground flatten 30,20 6 3", "ground road 5,5 28,14 50,20 4", "ground river 28,0 28,28 4"] {
        say(&mut system, &w, line).unwrap();
    }
    let solid: Vec<_> = system.solid().collect();
    let find = |x| solid.iter().find(|s| s.key.x == x && s.key.z == 0).unwrap().tile.clone();
    let (left, right) = (find(0), find(1));
    for z in 0..29 {
        let (a, b) = (left.heights[z * 29 + 28], right.heights[z * 29]);
        assert!((a - b).abs() < 1e-3, "at {z}: {a} and {b}");
    }
}

#[test]
fn a_saved_ground_is_the_same_ground() {
    let (mut w, mut system, pool) = (world(), TerrainSystem::new(), Pool::new(3));
    step(&mut system, &mut w, &pool);
    let before = stamps(&system);
    for line in ["ground raise 16,16 6 8", "ground road 4,4 24,20 4", "ground paint snow 16,16 5"] {
        say(&mut system, &w, line).unwrap();
    }
    let changed = stamps(&system);
    assert_ne!(before, changed);
    assert!(say(&mut system, &w, "ground at 16,16").unwrap().contains("snow"));
    let mut other = TerrainSystem::new();
    other.load(&w, &system.save()).unwrap();
    step(&mut other, &mut w, &Pool::new(1));
    assert_eq!(changed, stamps(&other));
    for _ in 0..3 {
        say(&mut system, &w, "ground undo").unwrap();
    }
    assert!(say(&mut system, &w, "ground undo").is_err());
    step(&mut system, &mut w, &pool);
    assert_eq!(before, stamps(&system));
    // Nothing remembered is a fresh start.
    other.load(&w, &[]).unwrap();
    step(&mut other, &mut w, &pool);
    assert_eq!(before, stamps(&other));
}

#[test]
fn a_walk_never_leaves_a_hole_and_keeps_no_heap() {
    let (mut w, mut system, pool) = (world(), TerrainSystem::new(), Pool::new(2));
    let cam = w.find("cam").unwrap();
    for i in 0..200 {
        let at = Vec3::new(20.0 + i as f32 * 9.0, 20.0, 20.0);
        w.set(cam, Place::NAME, "position", &Value::Vec3(at)).unwrap();
        step(&mut system, &mut w, &pool);
        let under = system.solid().find(|s| s.key.x == (at.x / 28.0).floor() as i32 && s.key.z == 0);
        assert!(under.is_some(), "nothing to stand on at {at:?}");
    }
    system.finish_waiting();
    step(&mut system, &mut w, &pool);
    let kept = system.seen().count();
    assert!(kept > 20 && kept < 200, "{kept} squares");
}

#[test]
fn a_change_reaches_squares_that_are_on_their_way() {
    let (mut w, mut system, pool) = (world(), TerrainSystem::new(), Pool::new(2));
    let cam = w.find("cam").unwrap();
    step(&mut system, &mut w, &pool);
    w.set(cam, Place::NAME, "position", &Value::Vec3(Vec3::new(420.0, 20.0, 20.0))).unwrap();
    step(&mut system, &mut w, &pool);
    say(&mut system, &w, "ground raise 520,20 40 50").unwrap();
    system.finish_waiting();
    step(&mut system, &mut w, &pool);
    let most = system.seen().map(|(_, m)| m.bounds.max.y).fold(0.0, f32::max);
    assert!(most > 40.0, "the new hill is {most} high");
}

#[test]
fn bad_commands_say_what_is_wrong() {
    let (w, mut system) = (World::new(), TerrainSystem::new());
    assert!(system.command(&w, "other", &[], &Pool::new(1)).is_none());
    for line in ["ground raise 1,2 3 4", "ground raise NaN,2 3 4", "ground paint lava 1,1 3", "ground road 1,1", "ground", "ground undo", "ground at 1,1"] {
        assert!(!say(&mut system, &w, line).unwrap_err().is_empty(), "{line}");
    }
}
