use crate::{Desk, Ears, Engine, Pilot, Reply, Role, Seen};
use aero_script::Controls;
use aero_world::World;

struct Fake {
    world: World,
    later: bool,
}

impl Engine for Fake {
    fn world(&mut self) -> &mut World {
        &mut self.world
    }
    /// Everything falls by a metre in each tick.
    fn simulate(&mut self, mut world: World, ticks: u32) -> crate::Result<World> {
        for _ in 0..ticks {
            let table = world.table_number("place")?;
            for row in world.tables_mut()[table].words_mut().chunks_exact_mut(12) {
                row[1] = (f32::from_bits(row[1]) - 1.0).to_bits();
            }
        }
        Ok(world)
    }
    fn command(&mut self, _: &str, verb: &str, _: &[String]) -> Option<Reply> {
        match verb {
            "step" if self.later => Some(Reply::Later(5)),
            "play" => Some(Reply::Now(Ok("played".into()))),
            _ => None,
        }
    }
    fn commands(&self) -> Vec<(&'static str, bool, &'static str)> {
        vec![("step", false, "step 10 - play some ticks"), ("play", true, "play forward 2s")]
    }
}

fn fake() -> Fake {
    let mut world = World::new();
    for schema in aero_script::engine_schemas() {
        world.define(schema).unwrap();
    }
    Fake { world, later: false }
}

fn say(desk: &mut Desk, engine: &mut Fake, text: &str) -> String {
    desk.take(1, "ann", Role::Builder, text);
    desk.work(engine).pop().map(|d| d.1).unwrap_or("waiting".into())
}

#[test]
fn builds_and_looks() {
    let (mut d, mut e) = (Desk::new(), fake());
    let mut say = |t: &str| say(&mut d, &mut e, t);
    assert_eq!(say("add crate place position=1,0,-2.5 model shape=box body"), "+crate");
    assert_eq!(say("ls crate"), "crate: place position=1,0,-2.5 | model shape=box | body");
    assert_eq!(say("copy crate 3 by 2,0,0"), "+crate-2 .. crate-4");
    assert_eq!(say("get crate-4.place.position"), "7,0,-2.5");
    assert_eq!(say("set crate*.body.friction=0.2; get crate-3.body.friction"), "set 4\n0.2");
    assert_eq!(say("set crate.place.position+=0,1,0 crate.place.rotation=90 crate.body.density*=2"), "ok");
    assert_eq!(say("ls crate.place"), "crate: place position=1,1,-2.5 rotation=90,0,0");
    assert_eq!(say("get crate.body.density"), "800");
    assert_eq!(say("set crate.place.position.y+=2 crate.place.position.x=1; get crate.place.position crate.place.position.y"), "crate.place.position=1,3,-2.5\ncrate.place.position.y=3");
    assert_eq!(say("set crate.place.position.y-=2; get crate.place.position.q"), "ERROR 'crate.place.position.q' isn't an address. Write ENTITY.COMPONENT.FIELD");
    assert_eq!(say("set crate.place position=4,5,6 scale.x=2; get crate.position crate.place.scale"), "crate.place.position=4,5,6\ncrate.place.scale=2,1,1");
    assert_eq!(say("set crate place position=1,1,-2.5 scale=1,1,1 body friction=0.3; get crate.friction"), "0.3");
    assert_eq!(say("set crate body.friction=0.4 place.scale=2,1,1; get crate.friction"), "0.4");
    assert_eq!(say("set crate body.friction=0.3 place.scale=1,1,1; get crate.friction"), "0.3");
    assert!(say("set crate.place.rotation.x=2").contains("rotations are set as a whole"));
    assert_eq!(say("near crate 3.5m"), "crate-2 2.2m (2.0,-1.0,0.0)");
    assert_eq!(say("ls"), "tick 0, 4 entities\ncrate* x4: place model body");
    assert_eq!(say("add crate light power=5; set crate-2.place.parent=crate; ls light"), "crate: light power=5");
    assert_eq!(say("get crate-2.place.parent"), "crate");
    assert_eq!(say("add bench place.position=1,2,3 model.path=box body; ls bench"), "+bench\nbench: place position=1,2,3 | model shape=box | body");
    assert_eq!(say("add bench body.kind=static light.kind=sun shadows=off; ls bench.body; get bench.light.kind bench.light.shadows"),
        "bench: body kind=0\nbench.light.kind=2\nbench.light.shadows=0");
    assert_eq!(say("add nail place=1,2,3 light=spot color=#ff0000; ls nail"), "+nail\nnail: place position=1,2,3 | light kind=1 color=1,0,0");
    assert_eq!(say("add cube mesh=box position=0,1,0 light; ls cube; del cube"), "+cube\ncube: place position=0,1,0 | model shape=box | light\n-1");
    assert_eq!(say("move nail 4 5 6; get nail.place.position; del nail"), "4,5,6\n-1");
    assert_eq!(say("set bench.light.kind=moon"), "ERROR light.kind: 'moon' isn't one of lamp spot sun");
    say("del bench");
    assert_eq!(say("add hut-floor place; add hut-left place; add hut-roof place; del hut; undo; del hut").lines().last(), Some("-3"));
    assert!(say("add egg-1 place; add egg-2 place; add egg-3 place; del egg").contains("ERROR no entity 'egg'"));
    say("del egg-*");
    assert_eq!(say("del crate.light crate-2; ls light"), "-2\nERROR nothing is called '*' with light");
}

#[test]
fn undo_takes_back_everything() {
    let (mut d, mut e) = (Desk::new(), fake());
    say(&mut d, &mut e, "add door place position=1,2,3 light power=7");
    let before = say(&mut d, &mut e, "ls door");
    say(&mut d, &mut e, "del door; add lamp light; set lamp.light.power=3; rename lamp torch; copy torch 5");
    assert_eq!(say(&mut d, &mut e, "ls"), "tick 0, 6 entities\ntorch* x6: light");
    for _ in 0..5 {
        say(&mut d, &mut e, "undo");
    }
    assert_eq!(say(&mut d, &mut e, "ls door"), before);
    assert_eq!(e.world.count(), 1);
    say(&mut d, &mut e, "undo");
    assert_eq!(say(&mut d, &mut e, "undo"), "ERROR nothing to undo");
}

#[test]
fn words_of_other_engines_work() {
    let (mut d, mut e) = (Desk::new(), fake());
    say(&mut d, &mut e, "spawn door place light");
    assert_eq!(say(&mut d, &mut e, "list door"), "door: place | light");
    say(&mut d, &mut e, "  remove door");
    assert_eq!(e.world.count(), 0);
    say(&mut d, &mut e, "undo");
    assert_eq!(e.world.count(), 1);
}

#[test]
fn mistakes_explain_themselves_and_change_nothing() {
    let (mut d, mut e) = (Desk::new(), fake());
    say(&mut d, &mut e, "add door place light");
    let before = e.world.save();
    for (wrong, reply) in [
        ("sett door.light.power=1", "ERROR no command 'sett', did you mean 'set'?"),
        ("set dor.light.power=1", "ERROR no entity 'dor', did you mean 'door'?"),
        ("set door.ligth.power=1", "ERROR no component 'ligth', did you mean 'light'?"),
        ("set door.light.power=-1", "ERROR door.light: power goes from 0 to 200000, not -1"),
        ("set door.light.reach=5 door.light.power=x", "ERROR light.power: 'x' isn't a number"),
        ("set door.light.power", "ERROR 'door.light.power' needs a value: ADDRESS=VALUE"),
        ("set door.body.friction=1", "ERROR door has no body"),
        ("add new place position=1,2", "ERROR place.position: '1,2' isn't three numbers"),
        ("copy door 99999999", "ERROR at most 10000 copies"),
        ("del nothing*", "ERROR nothing is called 'nothing*'"),
    ] {
        let said = say(&mut d, &mut e, wrong);
        assert!(said.starts_with(reply), "{wrong}: {said}");
        // Trying to add spawned an entity and took it back, which leaves only its used number.
        assert_eq!(e.world.count(), 1);
        assert_eq!(say(&mut d, &mut e, "ls door"), "door: place | light");
    }
    assert_eq!(World::load(&before).unwrap().names().len(), e.world.names().len());
    assert_eq!(say(&mut d, &mut e, "ls nobody; del door"), "ERROR no entity or component 'nobody', did you mean 'body'?\nnot run: 1");
}

#[test]
fn try_and_changes() {
    let (mut d, mut e) = (Desk::new(), fake());
    say(&mut d, &mut e, "add a place; add b place; changes");
    // Both fall, but only the difference that the edit makes is told.
    assert_eq!(say(&mut d, &mut e, "try 3t { set a.place.position=5,0,0; add c light }"), "a: place.position 0,-3,0 -> 5,-3,0\n+c: light");
    assert_eq!(say(&mut d, &mut e, "changes"), "nothing in 0 ticks");
    say(&mut d, &mut e, "set b.place.scale=2,2,2; del a; add d light");
    assert_eq!(say(&mut d, &mut e, "changes"), "0 ticks:\n-a\n+d: light\nb: place.scale 1,1,1 -> 2,2,2");
    assert_eq!(say(&mut d, &mut e, "try 3t add c light"), "+c: light");
    assert_eq!(say(&mut d, &mut e, "copy b b9 place.position=1,2,3 place.scale=2,2,2; get b9.place.position; del b9"), "+b9\n1,2,3\n-1");
    assert_eq!(say(&mut d, &mut e, "try { load x }"), "ERROR only edits can be tried, not 'load'");
}

#[test]
fn long_replies_go_on() {
    let (mut d, mut e) = (Desk::new(), fake());
    say(&mut d, &mut e, "add x place; copy x 299 by 1,0,0");
    let mut said = say(&mut d, &mut e, "ls x*");
    let mut lines = 0;
    while let Some((page, _)) = said.clone().rsplit_once("\n+") {
        assert!(said.len() < 1500);
        lines += page.lines().count();
        said = say(&mut d, &mut e, "more");
    }
    assert_eq!(lines + said.lines().count(), 300);
}

#[test]
fn claims_and_players() {
    let (mut d, mut e) = (Desk::new(), fake());
    say(&mut d, &mut e, "add door-1 place; claim door*");
    let mut bob = |role, text: &str| {
        d.take(2, "bob", role, text);
        d.work(&mut e).pop().unwrap().1
    };
    assert_eq!(bob(Role::Builder, "set door-1.place.scale=2,2,2"), "ERROR ann has claimed 'door*'");
    assert_eq!(bob(Role::Builder, "del *"), "ERROR ann has claimed 'door*'");
    assert_eq!(bob(Role::Builder, "ls door-1"), "door-1: place");
    assert_eq!(bob(Role::Player, "ls"), "ERROR a player can't 'ls'. You have: play");
    assert_eq!(bob(Role::Player, "help place"), "ERROR no command 'place'");
    assert_eq!(bob(Role::Player, "play forward 1s, jump"), "played");
}

#[test]
fn waits_for_the_engine() {
    let (mut d, mut e) = (Desk::new(), fake());
    e.later = true;
    assert_eq!(say(&mut d, &mut e, "add a place; step 10; ls a"), "waiting");
    assert!(d.work(&mut e).is_empty());
    d.answer(5, Ok("10 ticks".into()));
    assert_eq!(d.work(&mut e), [(1, "+a\n10 ticks\na: place".to_string())]);
}

#[test]
fn plays() {
    let guard = Seen { name: "guard-2".into(), is_flat: false, right: 20.0, up: 0.0, metres: 6.0, part: 0.1 };
    let run = |words: &str, seen: &[Seen], heard: &[String], speed: f32| {
        let mut pilot = Pilot::read(words).unwrap();
        let mut all: Vec<Controls> = Vec::new();
        loop {
            match pilot.next(&Ears { seen, heard, speed }) {
                Ok(c) => all.push(c),
                Err(end) => return (all, end),
            }
        }
    };
    let (all, end) = run("forward+sprint 1s, jump, look left 90", &[], &[], 5.0);
    assert_eq!((end.why.as_str(), all.len()), ("done", 60 + 1 + 15));
    assert!(all[..60].iter().all(|c| c.walk.y == 1.0 && c.held == Controls::SPRINT));
    assert_eq!(all[60].held, Controls::JUMP);
    for (theirs, ours) in [("run left 2", "left+sprint 2s"), ("walk back 1s", "back 1s"), ("run 1s", "forward+sprint 1s"), ("3s", "wait 3s")] {
        assert_eq!(run(theirs, &[], &[], 5.0), run(ours, &[], &[], 5.0), "{theirs}");
    }
    let turned: f32 = all.iter().map(|c| c.look.x).sum();
    assert!((turned.to_degrees() + 90.0).abs() < 0.01);

    // A person can't turn round in one tick, so an agent can't either.
    assert_eq!(run("look right 180 1t", &[], &[], 0.0).0.len(), 30);
    assert_eq!(run("forward 9s, until see guard", &[guard.clone()], &[], 5.0).1.why, "see guard-2");
    assert_eq!(run("until see door 2s", &[guard.clone()], &[], 5.0).0.len(), 120);
    assert_eq!(run("forward 9s, until near guard 5 or hurt", &[guard.clone()], &["hurt".into()], 5.0).1.why, "hurt");
    let stuck = run("forward 9s, until stuck", &[], &[], 0.0).1;
    assert_eq!((stuck.why.as_str(), stuck.ticks < 40), ("stuck", true));
    assert!(run("face guard 1t", &[guard], &[], 0.0).0[0].look.x > 0.0);
    for wrong in ["", "fly 2s", "look sideways 3", "look left 999", "forward 9999s", "until", "forward NaNs", "+"] {
        assert!(Pilot::read(wrong).is_err(), "{wrong}");
    }
}

#[test]
fn survives_nonsense() {
    let (mut d, mut e) = (Desk::new(), fake());
    let parts = [
        "set ", "add ", "del ", "ls ", "copy ", "try ", "near ", "undo", "changes", "help ", "find ", "door", "*", ".",
        "place", "position", "=", "1,2,3", "{", "}", "\"", "\\", ";", "\n", " ", "+=", "-", "#0", "é", "claim ", "-5",
        "99999999999", "rename ", "light", "power", "more",
    ];
    let mut rng = aero_math::Rng::new(5);
    for _ in 0..20_000 {
        let count = 1 + (rng.range(0.0, 9.0) as usize);
        let text: String = (0..count).map(|_| parts[rng.range(0.0, parts.len() as f32 - 0.01) as usize]).collect();
        d.take(1, "ann", Role::Builder, &text);
        d.work(&mut e);
        if e.world.count() > 500 {
            e = fake();
        }
    }
}

#[test]
fn understands_how_people_say_it() {
    let end = |words: &str| {
        let mut pilot = Pilot::read(words).unwrap();
        let mut held = Vec::new();
        while let Ok(c) = pilot.next(&Ears { seen: &[], heard: &["coin".into()], speed: 1.0 }) {
            held.push((c.walk.x > 0.0, c.held & Controls::JUMP != 0));
        }
        held
    };
    assert_eq!(end("right jump 0.5s"), vec![(true, true); 30]);
    assert_eq!(end("right+jump 0.5s"), vec![(true, true); 30]);
    assert_eq!(end("right 2s until heard coin").len(), 1);
    assert!(Pilot::read("right fly 1s").is_err());
}

#[test]
fn a_file_may_name_things_before_it_adds_them() {
    let mut e = fake();
    Desk::new().startup(&mut e, "add hat place parent=man\nadd man place parent=ship\nadd ship place").unwrap();
    assert_eq!(say(&mut Desk::new(), &mut e, "get hat.place.parent man.place.parent"), "hat.place.parent=man\nman.place.parent=ship");
    Desk::new().startup(&mut e, "add mast place model scale=2,2,2").unwrap();
    assert_eq!(say(&mut Desk::new(), &mut e, "get mast.place.scale"), "2,2,2");
    let why = Desk::new().startup(&mut fake(), "add hat place parent=man\nadd man place parent=shop\nadd ship place").unwrap_err();
    assert_eq!(why, "add man place parent=shop: place.parent: no entity 'shop'");
}

#[test]
fn differences_of_all_kinds() {
    let mut w = fake().world;
    let [place, model, body] = ["place", "model", "body"].map(|n| w.table_number(n).unwrap());
    let all = ["a", "b", "c", "d"].map(|n| w.spawn(Some(n)));
    all.iter().for_each(|e| w.add(*e, place).unwrap());
    w.add(all[1], model).unwrap();
    let old = w.clone();
    assert!(crate::diff::diff(&old, &w).is_empty());
    w.despawn(all[0]);
    w.remove(all[1], model);
    w.add(all[1], body).unwrap();
    w.set(all[1], "place", "position", &aero_world::Value::Vec3(aero_math::Vec3::ONE)).unwrap();
    w.rename(all[2], "sea");
    let e = w.spawn(Some("a"));
    w.add(e, body).unwrap();
    let lines = crate::diff::diff(&old, &w);
    assert_eq!(lines[..2], ["-a", "+a: body"], "{lines:?}");
    assert_eq!(lines[2].split(", ").collect::<std::collections::BTreeSet<_>>().len(), 3, "{lines:?}");
    assert!(lines[2].contains("place.position 0,0,0 -> 1,1,1") && lines[2].contains("-model") && lines[2].contains("+body"), "{lines:?}");
    assert_eq!(lines[3..], ["sea: was c"]);
}

/// `cargo test --release -p aero-live cost_of -- --ignored --nocapture`
#[test]
#[ignore]
fn cost_of_looking_at_a_large_world() {
    for count in [5_000, 50_000] {
        let mut w = fake().world;
        let tables = ["place", "model", "body"].map(|n| w.table_number(n).unwrap());
        for _ in 0..count {
            let e = w.spawn(Some("crate"));
            tables.iter().for_each(|t| w.add(e, *t).unwrap());
        }
        let ms = |what: &str, f: &mut dyn FnMut()| {
            f();
            let start = std::time::Instant::now();
            (0..20).for_each(|_| f());
            println!("{count} {what}: {:.3} ms", start.elapsed().as_secs_f64() * 50.0);
        };
        let old = w.clone();
        ms("copy", &mut || drop(std::hint::black_box(w.clone())));
        ms("nothing changed", &mut || assert!(crate::diff::diff(&old, &w).is_empty()));
        w.tables_mut()[tables[0]].words_mut()[0] = 1f32.to_bits();
        ms("one moved", &mut || assert_eq!(crate::diff::diff(&old, &w).len(), 1));
        ms("save", &mut || drop(std::hint::black_box(w.save())));
    }
}

#[test]
fn says_whether_something_is_true() {
    let (mut d, mut e) = (Desk::new(), fake());
    let mut say = |t: &str| say(&mut d, &mut e, t);
    say("add crate place position=1,5,-2.5 body friction=0.3; copy crate 3 by 0,1,0; add door place position=0,2,0 label text=\"way out\"");
    assert_eq!(say("expect crate.place.position.y > 4.9; expect crate.friction==0.3 and crate.position = 1,5,-2.5"), "yes\nyes");
    assert_eq!(say("expect crate*.place.position.y<=7"), "ERROR no: crate-4.place.position.y is 8, not <= 7");
    assert_eq!(say("expect crate.place.position.y > door.place.position.y and count crate* >= 4 and count *.label == 1"), "yes");
    assert_eq!(say("expect no crate-9 and door and door.label and no door.body and door.label.text == \"way out\""), "yes");
    assert_eq!(say("expect no crate; ls"), "ERROR no: crate is there\nnot run: 1");
    assert_eq!(say("expect no crat*"), "ERROR no: 4 things are 'crat*'");
    assert!(say("expect lamp").starts_with("ERROR no: "));
    // What can't become true by waiting is a mistake in the words.
    assert!(say("expect crate.bdy.friction > 1").starts_with("ERROR") && say("expect no crate.bdy").contains("bdy"));
    assert!(say("expect crate.place.position > 1").contains("isn't one number"));
    assert!(say("expect crate.place.position.y => 1").contains("compares nothing"));
    assert!(say("expect crate.place.position.y > high").contains("neither a number"));
    assert!(say("expect the crate is high").contains("For example"));
    assert!(say("expect crate.place.position == 1,2").contains("write it as"));
    assert!(say("expect").contains("ERROR") && say("expect door within soon").contains("isn't a time"));
    assert_eq!(say("expect door within 3s"), "yes");
}

/// Any program of this machine can reach the port, so the secret in the file must come first.
#[cfg(windows)]
#[test]
fn strangers_and_leftovers() {
    use crate::{ask, Server};
    use std::io::{Read, Write};
    let path = std::env::temp_dir().join(format!("aero-live-{}", std::process::id()));
    let name = path.to_string_lossy().to_string();
    // The file of a crashed game is replaced, but nothing else is.
    std::fs::write(&path, "somebody's notes").unwrap();
    assert!(Server::open(&name).is_err());
    std::fs::write(&path, format!("127.0.0.1:9 {}", "0".repeat(32))).unwrap();
    assert!(ask(&name, "me", "builder", "ls").unwrap_err().contains("no game"));
    let mut server = Server::open(&name).unwrap();
    assert!(Server::open(&name).is_err(), "it still answers");

    let address = std::fs::read_to_string(&path).unwrap().split_once(' ').unwrap().0.to_string();
    let mut stranger = std::net::TcpStream::connect(address).unwrap();
    stranger.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    let friend = std::thread::spawn(move || ask(&name, "me", "builder", "ls"));
    let mut game = fake();
    while !friend.is_finished() {
        server.work(&mut game);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(friend.join().unwrap().is_ok());
    assert!(matches!(stranger.read(&mut [0; 8]), Ok(0) | Err(_)), "hung up without a word");
    drop(server);
    assert!(!path.exists());
}

#[test]
fn nobody_ends_a_game_that_others_work_in() {
    let (mut d, mut e) = (Desk::new(), fake());
    let mut say = |who: &str, text: &str| {
        d.take(1, who, Role::Builder, text);
        d.work(&mut e).pop().unwrap().1
    };
    // Alone, or after nobody but the list of games, all is allowed. This engine only doesn't know how.
    say("list", "ls");
    assert!(!say("ann", "quit").contains("open own"));
    say("bob", "ls");
    for verb in ["quit", "restart", "load there", "replay that"] {
        let said = say("ann", verb);
        assert!(said.contains("bob works in this game too") && said.contains("open own"), "{verb}: {said}");
    }
    assert!(!say("ann", "ls").contains("ERROR"));
    assert!(!say("user", "quit").contains("open own"), "the person may");
    assert!(!say("ann", "quit anyway").contains("open own"), "and whoever has two names");
}
