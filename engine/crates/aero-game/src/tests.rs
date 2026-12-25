use crate::{Folder, Game, Pace, Recording, System};
use aero_host::Module;
use aero_jobs::Pool;
use aero_live::{Desk, Role};
use aero_world::{Value, World};

mod code {
    use aero_script::*;
    component! {
        pub struct Hero("hero") { stamina: f32 = 50.0; }
    }
    fn walk(g: &Game) {
        for (e, mut hero, controls, mut place) in g.each3::<Hero, Controls, Place>() {
            place.position += Vec3::new(controls.walk.x, 0.0, -controls.walk.y) * (4.0 * g.dt());
            place.position.y = g.random(0.0, 0.1);
            if controls.presses(Controls::JUMP) {
                hero.stamina -= 10.0;
                g.send("jumped", e, Entity::NONE, 1.0, place.position);
            }
            if place.position.z < -10.0 {
                g.send("hurt", Entity::NONE, e, 5.0, place.position);
            }
        }
    }
    script! { components: [Hero, Controls, Place], systems: [walk] }
}

/// Counts in its own memory, which a save must not forget.
struct Counter(u32);

impl System for Counter {
    fn name(&self) -> &'static str {
        "counter"
    }
    fn step(&mut self, world: &mut World, _: &Pool, _: f32) {
        self.0 += 1;
        let e = world.find("hero").unwrap();
        world.set(e, "place", "scale", &Value::Vec3(aero_math::Vec3::splat(self.0 as f32))).unwrap();
    }
    fn save(&self) -> Vec<u8> {
        self.0.to_le_bytes().to_vec()
    }
    fn load(&mut self, _: &World, bytes: &[u8]) -> crate::Result<()> {
        self.0 = u32::from_le_bytes(bytes.try_into().map_err(|_| "counter: bad save")?);
        Ok(())
    }
}

fn game(name: &str) -> Game {
    let path = std::env::temp_dir().join(format!("aero-game-{name}-{}", std::process::id()));
    let mut g = Game::new(Folder::new(&path, false).unwrap(), Pool::new(1)).unwrap();
    g.add_module(Module::linked("code", &code::describe(), code::SYSTEMS, code::run).unwrap()).unwrap();
    g.add_system(Box::new(Counter(0)));
    g.pace = Pace::Step;
    say(&mut g, "add hero hero controls place label text=\"80 HP\" screen=1");
    g
}

/// Runs frames until the reply is there.
fn say(g: &mut Game, text: &str) -> String {
    let mut desk = Desk::new();
    desk.take(1, "ann", Role::Builder, text);
    for _ in 0..1000 {
        if let Some((_, reply)) = desk.work(g).pop() {
            return reply;
        }
        g.frame(0.016, &mut |_| {});
        g.take_answers().into_iter().for_each(|(number, text)| desk.answer(number, text));
    }
    "no reply".into()
}

#[test]
fn plays_by_controller() {
    let mut g = game("plays");
    assert_eq!(say(&mut g, "play forward 1s, jump"), "1.0s | screen: 80 HP | see: nothing | heard: jumped | stopped: done");
    let z = match g.world.get(g.player().unwrap(), "place", "position") {
        Ok(Value::Vec3(p)) => p.z,
        _ => panic!(),
    };
    assert!((z + 4.0).abs() < 0.01, "{z}");
    assert_eq!(say(&mut g, "get hero.hero.stamina"), "40");
    let said = say(&mut g, "play forward 9s, until hurt");
    assert!(said.ends_with("heard: hurt | stopped: hurt"), "{said}");
    assert_eq!(say(&mut g, "step 10t"), format!("tick {}", g.world.tick));
}

#[test]
fn recordings_replay_exactly() {
    let mut g = game("replay");
    say(&mut g, "record run; play forward 2s, jump, look left 45, left+sprint 1s; record stop");
    let end = g.world.hash();
    say(&mut g, "play forward 3s");
    assert_eq!(say(&mut g, "replay run"), "190 ticks, the same end");
    assert_eq!(g.world.hash(), end);
    // Other code than when it was recorded is noticed.
    g.clock.seed = 99;
    assert!(say(&mut g, "replay run").starts_with("ERROR after 190 ticks the end differs"));
    say(&mut g, "record x; step 5t; set hero.hero.stamina=1; log");
    assert!(g.log.last().unwrap().contains("ended after 5 ticks, because the world was edited"));
}

#[test]
fn saves_everything() {
    let mut g = game("save");
    say(&mut g, "step 20t; save a; step 30t");
    let end = g.save();
    assert_eq!(say(&mut g, "load a; step 30t"), "tick 20\ntick 50");
    assert_eq!(g.save(), end);
    assert!(say(&mut g, "load b").starts_with("ERROR no 'b.save'"));
    assert!(say(&mut g, "save ../../x").starts_with("ERROR '../../x.save' isn't a good name"));
    // Damaged files are refused, and the game goes on as it was.
    let mut rng = aero_math::Rng::new(1);
    for _ in 0..2000 {
        let mut bad = end.clone();
        for _ in 0..3 {
            let i = (rng.range(0.0, 1.0) * (bad.len() - 1) as f32) as usize;
            bad[i] = rng.range(0.0, 255.0) as u8;
        }
        bad.truncate((rng.range(0.5, 1.2) * end.len() as f32) as usize);
        let _ = g.load(&bad);
        let _ = Recording::load(&bad);
    }
}

#[test]
fn trying_leaves_no_trace() {
    let mut g = game("try");
    say(&mut g, "step 10t");
    let before = g.save();
    assert_eq!(say(&mut g, "try 10t { set hero.hero.stamina=7 }"), "hero: hero.stamina 50 -> 7");
    assert_eq!(g.save(), before);
}

#[test]
fn real_time() {
    let mut g = game("time");
    g.pace = Pace::Flow(1.0);
    for _ in 0..100 {
        g.frame(0.01, &mut |_| {});
    }
    assert!((59..=60).contains(&g.world.tick), "{}", g.world.tick);
    g.frame(100.0, &mut |_| {});
    assert!(g.world.tick <= 64);
    assert_eq!(say(&mut g, "pace 0"), "ERROR pace is step, slow, real or 0.01 to 10, not '0'");
}
