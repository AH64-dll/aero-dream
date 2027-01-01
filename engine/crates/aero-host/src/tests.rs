use crate::{Clock, Module, Scripts, Side, Swap};
use aero_script::Vec3;
use aero_world::{Value, World};

mod first {
    use aero_script::*;
    component! {
        /// Hits left.
        pub struct Health("health") {
            now: f32 = 100.0, 0.0..=1000.0;
        }
        pub struct Drifter("drifter") {
            speed: Vec3 = Vec3::X;
            friend: Entity = Entity::NONE;
        }
    }
    fn go(g: &Game) {
        for (_, mover, mut place) in g.each2::<Drifter, Place>() {
            place.position += mover.speed * g.dt();
        }
    }
    fn hurt(g: &Game) {
        for e in g.heard("hurt") {
            let Some(mut health) = g.get::<Health>(e.target) else { continue };
            health.now -= e.value;
            if health.now <= 0.0 {
                g.despawn(e.target);
                g.spawn("grave").with(Place { position: e.at, ..Place::default() });
            }
        }
    }
    fn dice(g: &Game) {
        for (e, mut place) in g.each::<Place>() {
            place.scale = Vec3::splat(g.random(0.5, 1.5));
            if g.tick() == 2 && g.has::<Drifter>(e) {
                g.remove::<Drifter>(e);
            }
        }
        if g.tick() == 0 {
            g.log(&format!("{} places", g.count::<Place>()));
        }
    }
    script! { components: [Health, Drifter, Place], systems: [go, hurt, dice] }
}

/// The same game after somebody edited it: a new field, another kind for `now`, another speed.
mod second {
    use aero_script::*;
    component! {
        pub struct Health("health") {
            armor: f32 = 5.0;
            now: i32 = 100;
        }
        pub struct Drifter("drifter") {
            speed: Vec3 = Vec3::X;
            friend: Entity = Entity::NONE;
        }
    }
    fn go(g: &Game) {
        for (mover, mut place) in g.pairs::<Drifter, Place>() {
            place.position += mover.speed * (2.0 * g.dt());
        }
    }
    script! { components: [Health, Drifter, Place], systems: [go] }
}

mod wrong {
    use aero_script::*;
    component! {
        pub struct Place("place") {
            x: f32 = 0.0;
        }
    }
    script! { components: [Place], systems: [] }
}

const CLOCK: Clock = Clock { dt: 0.25, seed: 7 };

fn load(describe: Vec<u8>, systems: &str, run: unsafe extern "C" fn(*const aero_script::abi::Call)) -> Module {
    Module::linked("game", &describe, systems, run).unwrap()
}
fn one() -> Module {
    load(first::describe(), first::SYSTEMS, first::run)
}
fn two() -> Module {
    load(second::describe(), second::SYSTEMS, second::run)
}

fn world() -> World {
    let mut w = World::new();
    for schema in aero_script::engine_schemas() {
        w.define(schema).unwrap();
    }
    w
}

fn give(w: &mut World, name: &str, components: &[&str]) -> aero_world::Entity {
    let e = w.spawn(Some(name));
    for c in components {
        let table = w.table_number(c).unwrap();
        w.add(e, table).unwrap();
    }
    e
}

fn tick(scripts: &mut Scripts, w: &mut World) -> Vec<String> {
    let mut log = Vec::new();
    scripts.run(w, CLOCK, &mut Side { ray: &|_| None, joint: &|_, _, _| None, log: &mut log });
    w.end_tick();
    log
}

#[test]
fn plays_and_swaps() {
    let (mut w, mut s) = (world(), Scripts::new());
    assert_eq!(s.put(&mut w, one()), Ok(Swap { is_new: true, changed: vec![] }));
    let e = give(&mut w, "runner", &["health", "drifter", "place"]);
    assert_eq!(tick(&mut s, &mut w), ["1 places"]);
    tick(&mut s, &mut w);
    assert_eq!(w.get(e, "place", "position"), Ok(Value::Vec3(Vec3::new(0.5, 0.0, 0.0))));
    w.set(e, "health", "now", &Value::F32(41.7)).unwrap();

    // Swapped in the middle of the game: nothing is lost, and the new code runs in the next tick.
    assert_eq!(s.put(&mut w, two()), Ok(Swap { is_new: false, changed: vec!["health".into()] }));
    assert_eq!(w.get(e, "health", "now"), Ok(Value::I32(41)));
    assert_eq!(w.get(e, "health", "armor"), Ok(Value::F32(5.0)));
    tick(&mut s, &mut w);
    assert_eq!(w.get(e, "place", "position"), Ok(Value::Vec3(Vec3::new(1.0, 0.0, 0.0))));
}

#[test]
fn events_despawn_and_spawn() {
    let (mut w, mut s) = (world(), Scripts::new());
    s.put(&mut w, one()).unwrap();
    let e = give(&mut w, "victim", &["health", "place"]);
    let kind = w.texts.put("hurt");
    let at = Vec3::new(1.0, 2.0, 3.0);
    for _ in 0..2 {
        w.events.send(aero_world::Event { kind, target: e, value: 60.0, at, ..Default::default() });
        w.end_tick();
        tick(&mut s, &mut w);
    }
    assert!(!w.is_alive(e));
    let grave = w.find("grave").unwrap();
    assert_eq!(w.get(grave, "place", "position"), Ok(Value::Vec3(at)));
}

#[test]
fn removing_and_replays() {
    let run = || {
        let (mut w, mut s) = (world(), Scripts::new());
        s.put(&mut w, one()).unwrap();
        for i in 0..50 {
            give(&mut w, "thing", if i % 3 == 0 { &["place", "drifter"] } else { &["place"] });
        }
        (0..10).for_each(|_| drop(tick(&mut s, &mut w)));
        assert_eq!(w.table("drifter").unwrap().len(), 0);
        w.hash()
    };
    assert_eq!(run(), run());
}

#[test]
fn refuses_other_engine_fields() {
    let (mut w, mut s) = (world(), Scripts::new());
    let before = w.hash();
    let bad = load(wrong::describe(), wrong::SYSTEMS, wrong::run);
    assert!(s.put(&mut w, bad).unwrap_err().contains("'place'"));
    assert_eq!((w.hash(), s.names().count()), (before, 0));
}

#[test]
fn handle_free_join_matches_sparse_entities_after_row_reordering() {
    let (mut w, mut s) = (world(), Scripts::new());
    s.put(&mut w, two()).unwrap();
    let a = give(&mut w, "a", &["drifter"]);
    let b = give(&mut w, "b", &["place", "drifter"]);
    let c = give(&mut w, "c", &["place"]);
    give(&mut w, "d", &["drifter"]);
    w.add(a, w.table_number("place").unwrap()).unwrap();
    w.set(a, "drifter", "speed", &Value::Vec3(Vec3::Z)).unwrap();
    tick(&mut s, &mut w);
    assert_eq!(w.get(a, "place", "position"), Ok(Value::Vec3(Vec3::Z * 0.5)));
    assert_eq!(w.get(b, "place", "position"), Ok(Value::Vec3(Vec3::X * 0.5)));
    assert_eq!(w.get(c, "place", "position"), Ok(Value::Vec3(Vec3::ZERO)));
}

#[test]
fn batch_swap_moves_shared_component_schema_atomically() {
    let (mut w, mut s) = (world(), Scripts::new());
    let combat_v1 = Module::linked("combat", &first::describe(), first::SYSTEMS, first::run).unwrap();
    let stage_v1 = Module::linked("stage", &first::describe(), first::SYSTEMS, first::run).unwrap();
    s.put_batch(&mut w, vec![combat_v1, stage_v1]).unwrap();
    let hero = give(&mut w, "hero", &["health", "drifter"]);
    w.set(hero, "drifter", "speed", &Value::Vec3(Vec3::Y)).unwrap();

    // Swapping only one module with a changed shared component must fail safely.
    let combat_v2_only = Module::linked("combat", &second::describe(), second::SYSTEMS, second::run).unwrap();
    let err = s.put(&mut w, combat_v2_only).unwrap_err();
    assert!(err.contains("Rebuild both"), "unexpected error: {err}");

    // Swapping two modules that disagree with each other must also fail without mutating anything.
    let combat_v2_bad = Module::linked("combat", &second::describe(), second::SYSTEMS, second::run).unwrap();
    let stage_v1_bad = Module::linked("stage", &first::describe(), first::SYSTEMS, first::run).unwrap();
    let err = s.put_batch(&mut w, vec![combat_v2_bad, stage_v1_bad]).unwrap_err();
    assert!(err.contains("Rebuild both"), "unexpected error: {err}");

    // Swapping both modules together with the new shared schema succeeds and keeps untouched fields.
    let combat_v2 = Module::linked("combat", &second::describe(), second::SYSTEMS, second::run).unwrap();
    let stage_v2 = Module::linked("stage", &second::describe(), second::SYSTEMS, second::run).unwrap();
    let swaps = s.put_batch(&mut w, vec![combat_v2, stage_v2]).unwrap();
    assert_eq!(swaps.len(), 2);
    assert_eq!(swaps[0], ("combat".into(), Swap { is_new: false, changed: vec!["health".into()] }));
    assert_eq!(swaps[1], ("stage".into(), Swap { is_new: false, changed: Vec::new() }));
    assert_eq!(w.get(hero, "health", "armor"), Ok(Value::F32(5.0)));
    assert_eq!(w.get(hero, "drifter", "speed"), Ok(Value::Vec3(Vec3::Y)));
}
