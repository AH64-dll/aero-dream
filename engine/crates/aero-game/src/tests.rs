use crate::{Around, Folder, Game, Pace, Recording, System};
use aero_host::Module;
use aero_jobs::Pool;
use aero_live::{Desk, Role};
use aero_math::{Vec2, Vec3};
use aero_script::{row_of, Controls, Place};
use aero_world::{Entity, Value, World};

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
struct Counter(u32, bool);

impl System for Counter {
    fn name(&self) -> &'static str {
        "counter"
    }
    fn step(&mut self, world: &mut World, _: &Around) {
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
    /// What `walk` will do. Only for the test about that.
    fn foresee(&self, world: &World, figure: Entity, inputs: &[Controls], dt: f32) -> Option<Vec<Vec3>> {
        let mut at = row_of::<Place>(world, figure.index).filter(|_| self.1)?.position;
        Some(inputs.iter().map(|c| { at += Vec3::new(c.walk.x, 0.0, -c.walk.y) * (4.0 * dt); at }).collect())
    }
}

fn game(name: &str) -> Game {
    let path = std::env::temp_dir().join(format!("aero-game-{name}-{}", std::process::id()));
    let mut g = Game::new(Folder::new(&path, false).unwrap(), Pool::new(1)).unwrap();
    g.add_module(Module::linked("code", &code::describe(), code::SYSTEMS, code::run).unwrap()).unwrap();
    g.add_system(Box::new(Counter(0, name == "far")));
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
fn waits_for_what_is_expected() {
    let mut g = game("expects");
    // The counter makes it bigger by one in each tick.
    assert_eq!(say(&mut g, "expect hero.place.scale.x >= 30 within 2s; get hero.place.scale.x"), "yes, after 0.50s\n30");
    assert_eq!(say(&mut g, "expect no hero within 0.5s; ls"), "ERROR not within 0.50s: hero is there\nnot run: 1");
    assert_eq!(g.world.tick, 60);
    assert_eq!(say(&mut g, "expect hero.place.scale.x == 60; step 1t"), "yes\ntick 61");
    assert!(say(&mut g, "expect hero.place.scael.x > 90 within 2s").starts_with("ERROR"));
    assert_eq!(g.world.tick, 61);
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

/// A menu that holds time, and whose buttons change the world.
#[derive(Default)]
struct Menu {
    is_open: bool,
    pressed: Vec<u8>,
}

impl System for Menu {
    fn name(&self) -> &'static str {
        "menu"
    }
    fn step(&mut self, world: &mut World, _: &Around) {
        for key in std::mem::take(&mut self.pressed) {
            match key {
                b'm' => self.is_open = !self.is_open,
                n => {
                    let e = world.find("hero").unwrap();
                    world.set(e, "hero", "stamina", &Value::F32(n as f32)).unwrap();
                }
            }
        }
    }
    fn pauses(&self) -> bool {
        self.is_open
    }
    fn press(&mut self, name: &str) -> Option<crate::Result<()>> {
        self.pressed.push(name.as_bytes()[0]);
        Some(Ok(()))
    }
    fn did(&self) -> Vec<u8> {
        self.pressed.clone()
    }
    fn redo(&mut self, did: &[u8]) {
        self.pressed.extend_from_slice(did);
    }
    fn save(&self) -> Vec<u8> {
        vec![self.is_open as u8]
    }
    fn load(&mut self, _: &World, bytes: &[u8]) -> crate::Result<()> {
        *self = Menu { is_open: bytes == [1], pressed: Vec::new() };
        Ok(())
    }
}

#[test]
fn recordings_know_what_was_pressed_in_menus() {
    let mut g = game("menus");
    g.add_system(Box::<Menu>::default());
    say(&mut g, "record run; play forward 1s; play press m; step 5t");
    let held = g.world.tick;
    // Time stands still, but the menu works.
    assert!(say(&mut g, "step 20t").ends_with("paused by a menu"));
    say(&mut g, "play press A; step 1t");
    assert_eq!((g.world.tick, say(&mut g, "get hero.hero.stamina").as_str()), (held, "65"));
    say(&mut g, "play press m; play forward 1s, jump; record stop");
    let end = g.world.hash();
    assert_eq!(say(&mut g, "get hero.hero.stamina"), "55");
    assert!(g.world.tick > held);
    say(&mut g, "play forward 1s");
    let said = say(&mut g, "replay run");
    assert!(said.ends_with("the same end"), "{said}");
    assert_eq!(g.world.hash(), end);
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

#[test]
fn edits_are_kept_and_the_first_world_comes_back() {
    let folder = std::env::temp_dir().join(format!("aero-keep-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let mut g = Game::new(Folder::new(&folder.join(".aero"), false).unwrap(), Pool::new(1)).unwrap();
    g.start = folder.join("start.aero");
    std::fs::write(&g.start, "# a room\nadd box place position=1,0,0").unwrap();
    let mut desk = aero_live::Desk::new();
    let mut ask = |g: &mut Game, words: &str| {
        desk.take(1, "a", aero_live::Role::Builder, words);
        desk.work(g).pop().map(|d| d.1).unwrap_or_default()
    };
    assert!(ask(&mut g, "restart").contains("1 entities"));
    ask(&mut g, "set box.place.position=2,0,0; set box.place.position=3,0,0; add lid place; add wrong place; undo");
    // Something that only exists while the game runs can't be part of its beginning.
    let spawned = g.world.spawn(Some("spark"));
    let table = g.world.table_number("place").unwrap();
    g.world.add(spawned, table).unwrap();
    let name = g.world.name(spawned);
    ask(&mut g, &format!("set {name}.place.position=9,9,9"));
    let said = ask(&mut g, "keep");
    assert!(said.contains("kept 2 edits") && said.contains(&name), "{said}");
    let text = std::fs::read_to_string(&g.start).unwrap();
    assert_eq!(text, "# a room\nadd box place position=1,0,0\nset box.place.position=3,0,0\nadd lid place\n");
    assert!(ask(&mut g, "keep").contains("no new edits"));
    assert!(ask(&mut g, "del *; restart").contains("0 entities"));
    assert!(ask(&mut g, "undo; restart").contains("2 entities"), "taking back the deletion takes it out of the first world, too");
    std::fs::remove_dir_all(&folder).unwrap();
}

/// A game with a file that scripts and menus can save to, in a folder that stays between games.
fn with_slot(folder: &std::path::Path) -> Game {
    let mut g = Game::new(Folder::new(folder, false).unwrap(), Pool::new(1)).unwrap();
    g.pace = Pace::Step;
    say(&mut g, "add box place; add one save title=start; add prefs place light power=1 lasting; step 1t");
    g
}

/// Values of several fields, without their names.
fn values(g: &mut Game, names: &str) -> String {
    let said = say(g, &format!("get {names} box.place.position"));
    let all: Vec<&str> = said.lines().filter_map(|l| l.split_once('=')).map(|l| l.1).collect();
    all.join(" ")
}

#[test]
fn scripts_save_and_load_and_settings_last() {
    let path = std::env::temp_dir().join(format!("aero-slots-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    let mut g = with_slot(&path);
    assert_eq!(say(&mut g, "get one.save.is_there"), "0");
    say(&mut g, "set box.place.position=1,0,0 one.save.title=cave one.save.write=1; step 100t");
    assert_eq!(values(&mut g, "one.save.is_there one.save.played"), "1 0.033 1,0,0");
    say(&mut g, "set box.place.position=2,0,0 one.save.title=castle prefs.light.power=7; step 70t; set one.save.read=1; step 1t");
    // The world is the saved one, and what lasts isn't.
    assert_eq!(values(&mut g, "one.save.title prefs.light.power"), "cave 7 1,0,0");
    assert_eq!(g.world.tick, 2);
    // Loading doesn't load again and again.
    say(&mut g, "set box.place.position=3,0,0; step 5t");
    assert_eq!(say(&mut g, "get box.place.position"), "3,0,0");
    say(&mut g, "set one.save.write=9 one.save.title=tower; step 1t");
    g.keep_lasting(true);
    drop(g);
    // Another run of the program finds both.
    let mut g = with_slot(&path);
    assert_eq!(values(&mut g, "one.save.is_there one.save.title prefs.light.power"), "1 tower 7 0,0,0");
    assert!(say(&mut g, "load").contains("one 20"), "{}", say(&mut g, "load"));
    // A damaged file is noticed wherever it is damaged, and the one before it is there.
    let file = path.join("one.save");
    let good = std::fs::read(&file).unwrap();
    for at in (0..good.len()).step_by(7) {
        let mut bad = good.clone();
        bad[at] ^= 0x10;
        assert!(crate::slots::unpack(&bad).is_err(), "byte {at}");
    }
    std::fs::write(&file, &good[..good.len() - 5]).unwrap();
    assert!(say(&mut g, "load one").contains("saved before it"));
    assert_eq!(say(&mut g, "get box.place.position"), "1,0,0");
    // It saves by itself.
    say(&mut g, "set one.save.every=1; step 70t");
    let when: f32 = say(&mut g, "get one.save.played").parse().unwrap();
    assert!((0.9..1.2).contains(&when), "{when}");
    drop(g);
    std::fs::remove_dir_all(&path).unwrap();
}

/// Its saves have another form than those of last week.
struct Changed(u32);

impl System for Changed {
    fn name(&self) -> &'static str {
        "changed"
    }
    fn step(&mut self, _: &mut World, _: &Around) {}
    fn save(&self) -> Vec<u8> {
        vec![self.0 as u8; 4]
    }
    fn load(&mut self, _: &World, bytes: &[u8]) -> crate::Result<()> {
        if bytes.iter().any(|b| *b != self.0 as u8) { Err("another form".into()) } else { Ok(()) }
    }
}

#[test]
fn a_changed_system_does_not_lose_the_world() {
    let mut old = game("changed-old");
    old.add_system(Box::new(Changed(1)));
    say(&mut old, "set hero.hero.stamina=33; step 1t");
    let bytes = old.save();
    let mut new = game("changed-new");
    new.add_system(Box::new(Changed(2)));
    new.load(&bytes).unwrap();
    assert_eq!(new.world.tick, old.world.tick);
    assert!(new.log.iter().any(|l| l.contains("changed starts new")), "{:?}", new.log);
}

/// Two games in one program, through real sockets.
#[test]
fn two_play_together() {
    let (mut host, mut guest) = (game("host"), game("guest"));
    say(&mut host, "add hero guests; add eye place parent=hero camera; add sun place light");
    for (g, who) in [(&mut host, "Ann"), (&mut guest, "Bob")] {
        say(g, &format!("add prefs guests label text=\"{who}\" keys jump=k; set prefs.keys.mouse={}", who.len()));
    }
    say(&mut guest, "set prefs.keys.mouse=2.5 prefs.keys.jump=j");
    host.pace = Pace::Flow(1.0);
    let said = host.host(0).unwrap();
    let port = host.who_plays().unwrap().rsplit_once(' ').unwrap().1.to_string();
    assert!(said.contains(&port), "{said}");
    guest.join(Some(&format!("127.0.0.1:{port}"))).unwrap();
    let dt = host.clock.dt;
    // The worlds after each tick, by their ticks.
    let both = |host: &mut Game, guest: &mut Game, count: u32| {
        let mut played = [std::collections::BTreeMap::new(), std::collections::BTreeMap::new()];
        for _ in 0..count {
            for (g, played) in [&mut *host, &mut *guest].into_iter().zip(&mut played) {
                let is_in = g.world.lookup("eye").is_some();
                g.frame(dt * 1.0001, &mut |w| if is_in { played.insert(w.tick, w.hash()); });
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let same = played[1].iter().filter(|(tick, hash)| played[0].get(tick) == Some(hash)).count();
        let known = played[1].keys().filter(|t| played[0].contains_key(t)).count();
        assert_eq!(same, known, "{:?}", host.log);
        same
    };
    let mut rounds = 0;
    while guest.world.lookup("hero-p1").is_none() {
        both(&mut host, &mut guest, 10);
        rounds += 1;
        assert!(rounds < 200, "{:?} {:?}", host.who_plays(), guest.who_plays());
    }
    assert_eq!((host.world.me, guest.world.me), (0, 1));
    let e = guest.world.find("hero-p1").unwrap();
    assert_eq!((guest.player(), aero_script::view_of(&guest.world, 1)), (Some(e), guest.world.lookup("eye-p1")));
    assert_eq!(aero_script::view_of(&host.world, 0), host.world.lookup("eye"));
    assert!(guest.world.lookup("sun-p1").is_none());
    // The guest walks and jumps, and the host's world knows it.
    let at = |g: &Game, name: &str| match g.world.get(g.world.find(name).unwrap(), "place", "position") {
        Ok(Value::Vec3(v)) => v,
        other => panic!("{other:?}"),
    };
    let from = (at(&host, "hero"), at(&host, "hero-p1"));
    assert!((from.1.x - from.0.x - 1.5).abs() < 0.01, "{from:?}");
    guest.person.walk = aero_math::Vec2::new(0.0, 1.0);
    guest.person.held = aero_script::Controls::JUMP;
    assert!(both(&mut host, &mut guest, 60) > 10);
    assert!(from.1.z - at(&host, "hero-p1").z > 3.0 && at(&host, "hero").z == from.0.z);
    assert_eq!(host.world.get(host.world.find("hero-p1").unwrap(), "hero", "stamina"), Ok(Value::F32(40.0)));
    // Each has their own settings.
    let of = |g: &Game| aero_script::own::<aero_script::Keys>(&g.world).map(|k| (g.world.texts.get(k.jump).to_string(), k.mouse)).unwrap();
    assert_eq!((of(&host), of(&guest)), (("k".into(), 3.0), ("j".into(), 2.5)));
    // What an agent changes at the host arrives, and a guest can't change anything.
    assert!(say_in_time(&mut guest, "set hero.hero.stamina=1").contains("belongs to the host"));
    say_in_time(&mut host, "set hero.hero.stamina=77");
    // It takes a moment, in which they aren't the same.
    let has = |g: &Game| g.world.get(g.world.find("hero").unwrap(), "hero", "stamina") == Ok(Value::F32(77.0));
    for _ in 0..500 {
        for g in [&mut host, &mut guest] {
            g.frame(dt, &mut |_| {});
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
        if has(&guest) {
            break;
        }
    }
    assert!(has(&guest));
    both(&mut host, &mut guest, 60);
    // The person at the guest's computer sees at once how they turn, and what comes back from the host is taken off
    // again, also if the host's whole game comes in between.
    let mut most = 0.0f32;
    for i in 0..220 {
        guest.person.look = aero_math::Vec2::new(if (60..120).contains(&i) { 0.01 } else { 0.0 }, 0.0);
        if i == 90 {
            say_in_time(&mut host, "set hero.hero.stamina=78");
        }
        for g in [&mut guest, &mut host] {
            g.frame(dt, &mut |_| {});
        }
        most = most.max(guest.ahead[1].x);
        std::thread::sleep(std::time::Duration::from_millis(8));
    }
    assert!(most >= 0.01 && guest.ahead[1].length() < 1e-4, "{most} {:?}", guest.ahead);
    guest.leave().unwrap();
    both(&mut host, &mut Game::new(Folder::new(&std::env::temp_dir(), false).unwrap(), Pool::new(1)).unwrap(), 5);
    assert!(host.world.lookup("prefs-p1").is_none() && host.world.lookup("hero-p1").is_none() && host.world.lookup("eye-p1").is_none() && host.world.lookup("eye").is_some());
    assert_eq!(guest.world.me, 0);
    host.leave().unwrap();
    assert!(!host.log.iter().any(|l| l.contains("another game")), "{:?}", host.log);
}

/// Commands that need no ticks.
fn say_in_time(g: &mut Game, text: &str) -> String {
    let mut desk = Desk::new();
    desk.take(1, "a", Role::Builder, text);
    desk.work(g).pop().unwrap().1
}

#[test]
fn who_is_far_away_sees_own_steps_at_once() {
    let (mut host, mut guest) = (game("near"), game("far"));
    say(&mut host, "add hero guests; add eye place parent=hero camera");
    host.pace = Pace::Flow(1.0);
    host.host(0).unwrap();
    let port = host.who_plays().unwrap().rsplit_once(' ').unwrap().1.to_string();
    guest.lag = 0.1;
    guest.join(Some(&format!("127.0.0.1:{port}"))).unwrap();
    let dt = host.clock.dt;
    let place = |w: &World| w.lookup("hero-p1").and_then(|e| row_of::<Place>(w, e.index).copied()).map(|p| Vec3::new(p.position.x, 0.0, p.position.z));
    // Where it is shown and where it is, after each tick at the guest.
    let mut seen: Vec<(Vec3, Vec3)> = Vec::new();
    let mut began = 0;
    for i in 0..400 {
        if began == 0 && place(&guest.world).is_some() {
            began = i;
        }
        // It stands, walks and stands again.
        guest.person.walk = Vec2::new(0.0, if began > 0 && (60..120).contains(&(i - began)) { 1.0 } else { 0.0 });
        if began > 0 && i - began > 180 {
            break;
        }
        host.frame(dt, &mut |_| {});
        let mut shown = None;
        guest.frame(dt, &mut |w| shown = place(w));
        // The first ticks after joining are caught up with.
        if let (Some(shown), Some(real), true) = (shown, place(&guest.world), i > began + 40) {
            seen.push((shown, real));
        }
        std::thread::sleep(std::time::Duration::from_secs_f32(dt));
    }
    let from = seen[0].1;
    let starts = |of: &dyn Fn(&(Vec3, Vec3)) -> Vec3| seen.iter().position(|s| of(s).distance(from) > 1e-3).unwrap();
    let (shown, real) = (starts(&|s| s.0), starts(&|s| s.1));
    assert!(real >= shown + 5, "shown at {shown}, real at {real}");
    let step = 4.0 * dt;
    let most = seen.windows(2).map(|w| w[0].0.distance(w[1].0)).fold(0.0, f32::max);
    assert!(most < step * 2.6, "it jumped by {most}, and a step is {step}");
    let last = seen.last().unwrap();
    assert!(last.0.distance(last.1) < 1e-3 && last.1.distance(from) > step * 40.0, "{last:?}");
}

#[test]
fn film_rate_format_and_json_are_explicit() {
    use aero_live::{Engine,Reply};
    let mut g = game("film-config");
    for bad in ["fps=0","fps=61","format=mpeg","format=mp4 format=png","fps=30 fps=24"] {
        assert!(say(&mut g,&format!("film 1s {bad}")).contains("ERROR"));
    }
    let ok = |r| matches!(r,Some(Reply::Later(_)));
    assert!(ok(g.command("ann","film",&["4.5s".into(),"fps=24".into(),"format=mp4".into(),"720x720".into()])));
    let strip = g.shots.pop().unwrap().strip.unwrap();
    assert!(strip.is_film && strip.mp4);
    assert_eq!((strip.ticks,strip.count),(270,108));
    assert!(ok(g.command("ann","film",&["4.5s".into()])));
    let strip = g.shots.pop().unwrap().strip.unwrap();
    assert_eq!(strip.count,135);
    assert!(!strip.mp4);
    assert!(ok(g.command("ann","shot",&["json=true".into()])));
    assert!(g.shots.pop().unwrap().json);
}

#[test]
fn schema_capture_check_and_fresh_restart() {
    let path = std::env::temp_dir().join(format!("aero-game-inspect-{}",std::process::id()));
    let mut g = Game::new(Folder::new(&path,false).unwrap(), Pool::new(1)).unwrap();
    g.start=path.join("start.aero");
    std::fs::write(&g.start,"add base place").unwrap();
    let info = say(&mut g, "schema");
    assert!(aero_codec::parse_json(&info,16).is_ok(), "schema truncated");
    assert!(say(&mut g,"schema place").contains("position"));
    assert!(say(&mut g,"check-shot film 4.5s 840x840 fps=24").contains("108 frame"));
    assert!(say(&mut g,"check-shot film 1s 3841x720").contains("ERROR"));
    assert!(g.shots.is_empty());
    let mut desk=aero_live::Desk::new();
    desk.take(1,"author",aero_live::Role::Builder,"add marsh place; restart; get marsh.place.position");
    let a=desk.work(&mut g);
    assert!(!a[0].1.contains("ERROR") && g.world.lookup("marsh").is_some(),"{a:?}");
    desk.take(2,"author",aero_live::Role::Builder,"restart fresh");
    let b=desk.work(&mut g);
    assert!(!b[0].1.contains("ERROR") && g.world.lookup("marsh").is_none(),"{b:?}");
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn an_agent_sends_what_the_game_would() {
    let mut g = game("send");
    say(&mut g, "add door place position=3,1,0");
    assert!(say(&mut g, "send opened from=door to=hero value=2").contains("next tick"));
    let heard = *g.world.events.last().last().unwrap();
    assert_eq!((g.world.texts.get(heard.kind), heard.value, heard.at), ("opened", 2.0, Vec3::new(3.0, 1.0, 0.0)));
    assert!(heard.target == g.world.find("hero").unwrap() && heard.source == g.world.find("door").unwrap());
    for bad in ["send", "send opened from=nobody", "send opened value=much", "send opened by=door", "send from=door"] {
        assert!(say(&mut g, bad).contains("ERROR"), "{bad}");
    }
    g.play(&[]);
    assert!(g.world.events.last().iter().all(|e| *e != heard), "only once");
}
