use crate::components::{mech_schemas, Water};
use crate::Mechanics;
use aero_jobs::Pool;
use aero_math::Vec3;
use aero_script::components::engine_schemas;
use aero_script::{Component, Walker};
use aero_world::{Entity, Value, World};

const DT: f32 = 1.0 / 60.0;

fn new_world() -> World {
    let mut w = World::new();
    engine_schemas().into_iter().chain(mech_schemas()).for_each(|s| { w.define(s).unwrap(); });
    w
}

fn with(w: &mut World, name: &str, at: Vec3, component: &str, fields: &[(&str, Value)]) -> Entity {
    let e = w.spawn(Some(name));
    for c in ["place", component] {
        let table = w.table_number(c).unwrap();
        w.add(e, table).unwrap();
    }
    w.set(e, "place", "position", &Value::Vec3(at)).unwrap();
    fields.iter().for_each(|(field, v)| { w.set(e, component, field, v).unwrap(); });
    e
}

fn solid(w: &mut World, name: &str, at: Vec3, half: Vec3, kind: u32, density: f32) -> Entity {
    with(w, name, at, "body", &[("half", Value::Vec3(half)), ("kind", Value::U32(kind)), ("shape", Value::U32(1)), ("density", Value::F32(density))])
}

fn at(w: &World, e: Entity) -> Vec3 {
    let Ok(Value::Vec3(v)) = w.get(e, "place", "position") else { panic!() };
    v
}

fn pond(w: &mut World, half: Vec3, fields: &[(&str, Value)]) -> Entity {
    let mut all = vec![("half", Value::Vec3(half))];
    all.extend_from_slice(fields);
    with(w, "pond", Vec3::new(0.0, half.y, 0.0), Water::NAME, &all)
}

#[test]
fn a_raft_lies_flat_and_as_deep_as_its_weight() {
    let (pool, mut w) = (Pool::new(1), new_world());
    pond(&mut w, Vec3::new(4.0, 1.0, 4.0), &[]);
    let raft = solid(&mut w, "raft", Vec3::new(0.0, 2.6, 0.0), Vec3::new(1.0, 0.1, 0.7), 2, 400.0);
    let mut m = Mechanics::new();
    (0..600).for_each(|_| m.step(&mut w, &pool, DT));
    // 40 % of it is under the surface, which it lifted a little.
    let (y, up) = (at(&w, raft).y, 2.0 + 0.4 * 1.0 * 0.2 * 1.4 * 2.0 / 64.0);
    assert!((y - (up + 0.1 - 0.08)).abs() < 0.03, "{y}");
    let Ok(Value::Quat(turn)) = w.get(raft, "place", "rotation") else { panic!() };
    assert!((turn * Vec3::Y).y > 0.999, "{turn:?}");
}

#[test]
fn whatever_floats_comes_to_rest() {
    // Cover all 5 distinct shapes and all 3 densities (30, 200, 700) without redundant 5x3 matrix.
    let cases = [
        (Vec3::new(1.0, 0.1, 0.7), 200.0),
        (Vec3::splat(0.1), 30.0),
        (Vec3::splat(0.5), 700.0),
        (Vec3::new(0.05, 0.05, 1.5), 200.0),
        (Vec3::new(3.0, 1.2, 1.2), 30.0),
    ];
    for (half, density) in cases {
        let (pool, mut w) = (Pool::new(1), new_world());
        pond(&mut w, Vec3::new(6.0, 2.0, 5.0), &[]);
        let e = solid(&mut w, "thing", Vec3::new(0.3, 4.0 + half.y * 2.0, 0.2), half, 2, density);
        let mut m = Mechanics::new();
        (0..if half.x > 2.0 { 900 } else { 500 }).for_each(|_| m.step(&mut w, &pool, DT));
        let (mut low, mut high) = (f32::MAX, f32::MIN);
        for _ in 0..120 {
            m.step(&mut w, &pool, DT);
            (low, high) = (low.min(at(&w, e).y), high.max(at(&w, e).y));
        }
        assert!(high - low < 0.09 && (3.0..5.4).contains(&low), "{half:?} of {density} goes from {low} to {high}");
    }
}

#[test]
fn what_falls_in_makes_waves_that_reach_others() {
    let (pool, mut w) = (Pool::new(1), new_world());
    pond(&mut w, Vec3::new(6.0, 1.0, 3.0), &[]);
    let cork = solid(&mut w, "cork", Vec3::new(4.0, 2.05, 0.0), Vec3::splat(0.1), 2, 300.0);
    let mut m = Mechanics::new();
    (0..300).for_each(|_| m.step(&mut w, &pool, DT));
    let calm = at(&w, cork).y;
    solid(&mut w, "rock", Vec3::new(-3.0, 4.0, 0.0), Vec3::splat(0.5), 2, 2500.0);
    let (mut most, mut splashes) = (0.0f32, 0);
    for _ in 0..240 {
        m.step(&mut w, &pool, DT);
        splashes += m.splashes.len();
        most = most.max((at(&w, cork).y - calm).abs());
    }
    assert_eq!(splashes, 1);
    // Part of it is thrown into the air instead.
    assert!(most > 0.01, "{most}");
}

#[test]
fn walls_keep_water_out_until_they_go() {
    let (pool, mut w) = (Pool::new(1), new_world());
    let water = pond(&mut w, Vec3::new(5.0, 1.0, 2.0), &[("from", Value::Vec3(Vec3::new(-3.0, 0.0, 0.0)))]);
    let wall = solid(&mut w, "wall", Vec3::new(0.0, 1.5, 0.0), Vec3::new(0.15, 1.5, 2.0), 0, 2000.0);
    // A lintel over nothing doesn't hold any water.
    solid(&mut w, "lintel", Vec3::new(3.0, 1.0, 0.0), Vec3::new(0.2, 0.2, 2.0), 0, 2000.0);
    let mut m = Mechanics::new();
    let depth = |m: &Mechanics, x: f32| m.waters().next().unwrap().grid.surface(x, 0.0).map(|s| s.0);
    (0..60).for_each(|_| m.step(&mut w, &pool, DT));
    assert!((depth(&m, -3.0).unwrap() - 2.0).abs() < 1e-3 && depth(&m, 1.0).is_none());
    w.despawn(wall);
    let (mut a, mut b) = (0.0, 0.0);
    for _ in 0..1800 {
        m.step(&mut w, &pool, DT);
        if let (Some(ha), Some(hb)) = (depth(&m, -4.0), depth(&m, 4.0)) {
            (a, b) = (ha, hb);
            if (a - 1.0).abs() < 0.12 && (b - 1.0).abs() < 0.12 { break; }
        }
    }
    assert!((a - 1.0).abs() < 0.12 && (b - 1.0).abs() < 0.12, "{a} {b}");
    w.despawn(water);
    m.step(&mut w, &pool, DT);
    assert_eq!(m.waters().count(), 0);
}

#[test]
fn walkers_swim_where_they_cannot_stand() {
    let (pool, mut w) = (Pool::new(1), new_world());
    pond(&mut w, Vec3::new(6.0, 2.0, 6.0), &[("flow", Value::Vec3(Vec3::new(0.0, 0.0, 0.5)))]);
    let man = with(&mut w, "man", Vec3::new(-2.0, 5.0, 0.0), Walker::NAME, &[("wish", Value::Vec3(Vec3::new(1.0, 0.0, 0.0)))]);
    let mut m = Mechanics::new();
    (0..240).for_each(|_| m.step(&mut w, &pool, DT));
    let p = at(&w, man);
    assert!((3.1..3.95).contains(&p.y), "{p:?}");
    assert!(p.x > -0.5 && p.z > 0.8, "{p:?}");
}

#[test]
fn swimmers_dive_and_come_up_again() {
    let (pool, mut w) = (Pool::new(1), new_world());
    pond(&mut w, Vec3::new(6.0, 2.0, 6.0), &[]);
    solid(&mut w, "bed", Vec3::new(0.0, -0.5, 0.0), Vec3::new(8.0, 0.5, 8.0), 0, 2000.0);
    let man = with(&mut w, "man", Vec3::new(0.0, 5.0, 0.0), Walker::NAME, &[]);
    let mut m = Mechanics::new();
    let mut goes = |w: &mut World, y: f32, ticks: usize| {
        w.set(man, Walker::NAME, "wish", &Value::Vec3(Vec3::new(0.0, y, 0.0))).unwrap();
        (0..ticks).for_each(|_| m.step(w, &pool, DT));
        (at(w, man).y, *aero_script::row_of::<Walker>(w, man.index).unwrap())
    };
    let (top, up) = goes(&mut w, 0.0, 240);
    assert!(up.swims() && (1.2..1.6).contains(&up.depth), "{}", up.depth);
    let (low, down) = goes(&mut w, -1.0, 60);
    assert!((top - low - 1.0).abs() < 0.25 && down.swims() && down.depth > 2.0, "{top} {low}");
    // On the ground it is still a swimmer, and comes up by itself, but not out of the water.
    let (_, bottom) = goes(&mut w, -1.0, 240);
    assert!(bottom.swims());
    let (back, _) = goes(&mut w, 1.0, 300);
    assert!((back - top).abs() < 0.25, "{top} {back}");
}

#[test]
fn a_save_in_the_middle_of_a_storm_goes_on_exactly() {
    let (pool, mut w) = (Pool::new(1), new_world());
    pond(&mut w, Vec3::new(4.0, 1.0, 4.0), &[("wave_amp", Value::F32(0.2)), ("open", Value::U32(1))]);
    let all: Vec<Entity> = (0..12).map(|i| solid(&mut w, &format!("box{i}"), Vec3::new((i % 4) as f32 - 1.5, 2.5 + i as f32 * 0.3, (i / 4) as f32 - 1.0), Vec3::splat(0.2), 2, 500.0)).collect();
    let mut m = Mechanics::new();
    (0..50).for_each(|_| m.step(&mut w, &pool, DT));
    let bytes = m.save();
    let mut other = Mechanics::new();
    other.load(&w, &bytes).unwrap();
    let mut w2 = w.clone();
    for tick in 0..120 {
        m.step(&mut w, &pool, DT);
        other.step(&mut w2, &pool, DT);
        all.iter().for_each(|e| assert_eq!(at(&w, *e), at(&w2, *e), "tick {tick}"));
    }
}

#[test]
fn a_blast_breaches_a_breakable_dam_and_floods_the_dry_side() {
    let (pool, mut w) = (Pool::new(2), new_world());
    pond(&mut w, Vec3::new(6.0, 1.2, 2.5), &[("from", Value::Vec3(Vec3::new(-3.5, 0.0, 0.0)))]);
    // A breakable brick dam holding back 2.4 m of water on the left; dry basin on the right.
    let dam = solid(&mut w, "dam", Vec3::new(0.0, 1.5, 0.0), Vec3::new(0.25, 1.5, 2.5), 0, 2000.0);
    let brk = w.table_number("breakable").unwrap();
    w.add(dam, brk).unwrap();
    let brick = w.texts.put("brick");
    w.set(dam, "breakable", "kind", &Value::Text(brick)).unwrap();
    w.set(dam, "breakable", "piece", &Value::F32(0.5)).unwrap();
    let mut m = Mechanics::new();
    let depth = |m: &Mechanics, x: f32| m.waters().next().unwrap().grid.surface(x, 0.0).map(|s| s.0);
    (0..30).for_each(|_| m.step(&mut w, &pool, DT));
    assert!(depth(&m, -3.5).is_some() && depth(&m, 2.5).is_none());
    // Blow a hole through the dam right at the waterline.
    with(&mut w, "charge", Vec3::new(0.25, 1.0, 0.0), "blast", &[("power", Value::F32(8.0)), ("go", Value::U32(1))]);
    let mut splashes = 0;
    for _ in 0..360 {
        m.step(&mut w, &pool, DT);
        splashes += m.splashes.len();
    }
    assert!(!m.rubble().is_empty(), "dam should have broken into pieces");
    assert!(depth(&m, 2.5).is_some_and(|h| h > 0.15), "water should flood through breach: {:?}", depth(&m, 2.5));
    assert!(splashes > 0, "blast and falling rubble should splash");
}
