use crate::{memory, Groups};
use aero_game::System;
use aero_jobs::Pool;
use aero_live::{Desk, Engine, Reply, Role};
use aero_math::{Quat, Vec3};
use aero_world::{Value, World};
use std::path::PathBuf;

/// A world with groups, driven by the same commands that agents use.
struct Small {
    world: World,
    groups: Groups,
    folder: PathBuf,
}

impl Engine for Small {
    fn world(&mut self) -> &mut World {
        &mut self.world
    }
    fn edited(&mut self) {
        self.groups.edited(&mut self.world);
    }
    fn bring(&mut self, command: &str) {
        self.groups.bring(&mut self.world, command, false);
    }
    fn troubles(&mut self) -> Vec<String> {
        self.groups.troubles(&self.world)
    }
    fn simulate(&mut self, _: World, _: u32) -> Result<World, String> {
        Err("no".into())
    }
    fn command(&mut self, _: &str, verb: &str, args: &[String]) -> Option<Reply> {
        match self.groups.command(&self.world, verb, args, &Pool::new(1))? {
            Ok(aero_game::Said::Words(words)) => Some(Reply::Now(Ok(words))),
            Ok(aero_game::Said::Edit(edit)) => Some(Reply::Edit(edit)),
            Err(why) => Some(Reply::Now(Err(why))),
        }
    }
    fn commands(&self) -> Vec<(&'static str, bool, &'static str)> {
        Vec::new()
    }
}

impl Small {
    fn new(name: &str) -> Small {
        let folder = std::env::temp_dir().join(format!("aero-groups-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut world = World::new();
        aero_script::engine_schemas().into_iter().for_each(|s| assert!(world.define(s).is_ok()));
        let out = Small { world, groups: Groups::new(&folder), folder };
        out.file("gate.aero", "add oak material color=0.4,0.2,0.1\nadd post place position=2,0,0 model shape=box material=oak\nadd door place position=1,0,0 door\nadd knob place position=0.5,1,0 parent=door model shape=sphere\nadd lamp light power=30 place position=0,3,0");
        out
    }

    fn file(&self, name: &str, text: &str) {
        std::fs::write(self.folder.join(name), text).unwrap();
    }

    fn step(&mut self, count: usize) {
        let pool = Pool::new(1);
        for _ in 0..count {
            self.groups.step(&mut self.world, &aero_game::Around::alone(&pool, 1.0 / 60.0));
            self.world.end_tick();
        }
    }

    fn say(&mut self, text: &str) -> String {
        let mut desk = Desk::new();
        desk.take(1, "ann", Role::Builder, text);
        desk.work(self).pop().unwrap().1
    }

    fn at(&self, name: &str) -> Vec3 {
        aero_live::where_is(&self.world, self.world.find(name).unwrap()).unwrap().position
    }
}

fn is_near(a: Vec3, b: Vec3) -> bool {
    a.distance(b) < 1e-3
}

#[test]
fn a_file_comes_in_as_often_as_wanted() {
    let mut s = Small::new("often");
    assert_eq!(s.say("add gate place position=10,0,0 rotation=90 group file=gate.aero; copy gate 2 by 0,0,5"), "+gate\n+gate-2 .. gate-3");
    assert_eq!(s.world.count(), 3 * 6);
    // Turned by 90 degrees, +X is -Z.
    assert!(is_near(s.at("gate-post"), Vec3::new(10.0, 0.0, -2.0)), "{:?}", s.at("gate-post"));
    assert!(is_near(s.at("gate-3-knob"), Vec3::new(10.0, 1.0, 8.5)), "{:?}", s.at("gate-3-knob"));
    // Names and links stay inside.
    assert_eq!(s.say("get gate-2-post.model.material"), "gate-2-oak");
    assert_eq!(s.say("get gate-2-knob.place.parent"), "gate-2-door");
    // Moving it moves everything, also what was moved before.
    s.say("set gate-post.place.position=10,0,-3; set gate.place.position=0,1,0 gate.place.rotation=0");
    assert!(is_near(s.at("gate-post"), Vec3::new(3.0, 1.0, 0.0)), "{:?}", s.at("gate-post"));
    assert!(is_near(s.at("gate-knob"), Vec3::new(1.5, 2.0, 0.0)));
    // What the engine keeps for itself isn't shown.
    assert_eq!(s.say("ls gate"), "gate: place position=0,1,0 | group file=gate.aero");
    // A copy of one thing belongs to nobody, and all others go with their group.
    s.say("copy gate-2-lamp 1; del gate-2; group");
    assert!(s.world.lookup("gate-2-lamp").is_none());
    assert!(s.world.lookup("gate-2-lamp-2").is_some());
    assert_eq!(s.world.count(), 2 * 6 + 1);
}

#[test]
fn far_groups_go_and_remember() {
    let mut s = Small::new("far");
    s.say("add player place controls; add gate place position=100,0,0 group file=gate.aero near=20");
    s.step(10);
    assert_eq!(s.world.count(), 2);
    s.say("set player.place.position=90,0,0");
    assert_eq!(s.world.count(), 7);
    s.say("del gate-lamp; set gate-post.place.position=101,0,0 gate-post.model.tint=1,0,0,1; del gate-knob.model; add gate-door light power=7");
    // Straight after a change, the saved world goes on like the other.
    let (saved, memory) = (s.world.save(), s.groups.save());
    let go = |s: &mut Small| {
        let player = s.world.find("player").unwrap();
        for x in [80.0, 60.0, 0.0, 85.0] {
            s.world.set(player, "place", "position", &Value::Vec3(Vec3::new(x, 0.0, 0.0))).unwrap();
            s.step(9);
        }
        s.world.hash()
    };
    let one = go(&mut s);
    s.world = World::load(&saved).unwrap();
    s.groups.load(&s.world, &memory).unwrap();
    assert_eq!(go(&mut s), one);
    assert!(s.world.lookup("gate-lamp").is_none(), "it was taken away before");
    assert!(is_near(s.at("gate-post"), Vec3::new(101.0, 0.0, 0.0)));
    assert_eq!(s.say("ls gate-door"), "gate-door: place position=101,0,0 | light power=7 | door");
    assert_eq!(s.say("ls gate-post"), "gate-post: place position=101,0,0 | model shape=box material=gate-oak tint=1,0,0,1");
    assert_eq!(s.say("ls gate-knob"), "gate-knob: place position=0.5,1,0 parent=gate-door");
    // The group moved while its things were away.
    s.say("set player.place.position=0,0,0; set gate.place.position=0,0,-10");
    assert!(is_near(s.at("gate-post"), Vec3::new(1.0, 0.0, -10.0)));
    // Who left it keeps it there.
    s.say("add gate-door walker; set gate-door.place.position=60,0,0; set player.place.position=65,0,0");
    s.step(9);
    assert!(s.world.lookup("gate-door").is_some());
    s.say("set gate.group.keep=0 player.place.position=0,0,200");
    assert_eq!(s.world.count(), 2);
    s.say("set player.place.position=0,0,0");
    assert_eq!(s.world.count(), 7);
}

#[test]
fn groups_in_groups() {
    let mut s = Small::new("inner");
    s.file("yard.aero", "add back place position=0,0,-20 group file=gate.aero\nadd front place position=0,0,20 rotation=180 group file=gate.aero near=30\nset back-lamp.light.power=99\nadd bell place position=0,5,0");
    s.say("add yard place position=1000,0,0 group file=yard.aero");
    // The front is far away.
    assert_eq!(s.world.count(), 1 + 3 + 5, "{}", s.say("ls"));
    assert_eq!(s.say("get yard-back-lamp.light.power"), "99");
    assert!(is_near(s.at("yard-back-knob"), Vec3::new(1001.5, 1.0, -20.0)));
    // An edit reaches into it all the same.
    s.say("set yard-front-lamp.light.power=5; set yard-back-lamp.light.power=6; del yard-back-knob");
    assert_eq!(s.world.count(), 1 + 3 + 4);
    s.say("add player place position=1000,0,20 controls; set yard.group.on=0");
    assert_eq!(s.world.count(), 2);
    s.say("set yard.group.on=1");
    assert_eq!(s.world.count(), 2 + 3 + 5 + 4);
    assert_eq!(s.say("get yard-front-lamp.light.power"), "5");
    assert_eq!(s.say("get yard-back-lamp.light.power"), "6");
    s.say("set yard.place.position=0,0,0");
    assert!(is_near(s.at("yard-front-post"), Vec3::new(-2.0, 0.0, 20.0)), "{:?}", s.at("yard-front-post"));
    assert_eq!(s.say("del yard; ls player"), "-1\nplayer: place position=1000,0,20 | controls");
    assert_eq!(s.world.count(), 1);
    // Mistakes are told once, and break nothing.
    s.file("loop.aero", "add again group file=loop.aero");
    assert_eq!(s.say("add x group file=loop.aero"), "+x\nBUT x-again: loop.aero brings in itself");
    s.file("bad.aero", "add a place\nadd b plaice");
    assert!(s.say("add y group file=bad.aero").contains("BUT y: bad.aero: add b plaice: no component 'plaice'"));
    assert!(s.say("add z group file=none.aero").contains("BUT z: none.aero: there is no such file"));
    assert!(s.say("add w group file=../a.aero").contains("in the game's folder"));
    assert_eq!(s.say("add v place"), "+v");
}

#[test]
fn a_saved_file_changes_all_that_came_from_it() {
    let mut s = Small::new("saved");
    s.say("add gate place group file=gate.aero; add gate-2 place position=9,0,0 group file=gate.aero; set gate-2-lamp.light.power=1");
    std::thread::sleep(std::time::Duration::from_millis(220));
    assert!(!s.groups.refresh(&mut s.world));
    s.file("gate.aero", "add lamp light power=50 reach=4 place position=0,4,0\nadd sign place");
    std::thread::sleep(std::time::Duration::from_millis(220));
    assert!(s.groups.refresh(&mut s.world));
    assert_eq!(s.say("ls gate-*"), "gate-2: place position=9,0,0 | group file=gate.aero\ngate-2-lamp: place position=9,4,0 | light power=1 reach=4\ngate-2-sign: place position=9,0,0\ngate-lamp: place position=0,4,0 | light power=50 reach=4\ngate-sign: place");
    // A mistake in it leaves everything as it was, and is told once.
    s.file("gate.aero", "add lamp lihgt");
    std::thread::sleep(std::time::Duration::from_millis(220));
    s.groups.refresh(&mut s.world);
    assert!(s.world.lookup("gate-sign").is_some());
    assert!(s.groups.troubles(&s.world)[0].contains("did you mean 'light'?"));
    std::thread::sleep(std::time::Duration::from_millis(220));
    assert!(!s.groups.refresh(&mut s.world));
}

#[test]
fn packing_and_bringing_back() {
    let mut s = Small::new("pack");
    let _ = std::fs::remove_file(s.folder.join("camp.aero"));
    s.say("add tent place position=5,0,5.0625 rotation=30,0,0 model shape=\"box 2 1 1; mat #c33\"; add fire place position=6,0,5.0625 light power=80; add pot place parent=fire position=0,1,0; add rope joint_link other=tent");
    let before = (s.at("tent"), s.at("pot"));
    assert_eq!(s.say("pack camp.aero tent fire pot"), "camp.aero: 3 things. In their place: del tent fire pot; add NAME place position=5,0,5.0625 group file=camp.aero");
    s.say("del tent fire pot; add camp place position=5,0,5.0625 group file=camp.aero");
    assert!(is_near(s.at("camp-tent"), before.0) && is_near(s.at("camp-pot"), before.1));
    assert_eq!(s.say("get camp-tent.model.shape"), "\"box 2 1 1; mat #c33\"");
    let Ok(Value::Quat(q)) = s.world.get(s.world.find("camp-tent").unwrap(), "place", "rotation") else { panic!() };
    assert!((q.dot(Quat::from_euler(30f32.to_radians(), 0.0, 0.0)).abs() - 1.0).abs() < 1e-5);
    assert!(s.say("pack camp.aero camp-*").starts_with("ERROR camp.aero is there already"));
}

#[test]
fn damaged_memory_is_refused() {
    let mut s = Small::new("damaged");
    s.file("yard.aero", "add back place group file=gate.aero");
    s.say("add yard place group file=yard.aero; set yard-back-lamp.light.power=6; del yard-back-knob; set yard-back-post.place.parent=yard; add yard-back-post light; set yard.group.on=0");
    let good = s.groups.save();
    assert_eq!(memory::save(&memory::load(&good).unwrap()), good);
    assert!(good.len() > 100);
    let mut rng = aero_math::Rng::new(3);
    for _ in 0..5000 {
        let mut bad = good.clone();
        for _ in 0..2 {
            let i = (rng.range(0.0, 1.0) * (bad.len() - 1) as f32) as usize;
            bad[i] = rng.range(0.0, 255.0) as u8;
        }
        bad.truncate((rng.range(0.5, 1.2) * good.len() as f32) as usize);
        if s.groups.load(&s.world, &bad).is_ok() {
            let mut world = s.world.clone();
            world.set(world.find("yard").unwrap(), "group", "on", &Value::U32(1)).unwrap();
            s.groups.edited(&mut world);
        }
    }
}

#[test]
fn files_that_will_be_needed_are_read_long_before() {
    let mut s = Small::new("soon");
    let coming = crate::Coming::default();
    s.groups = Groups::new(&s.folder).telling(coming.clone());
    s.file("yard.aero", "add wall place position=1,0,0 scale=2 model shape=wall.glb body kind=0 shape=6\nadd gate group file=gate.aero");
    s.say("add player place controls; add yard place position=90,0,0 group file=yard.aero near=20; add far place position=900,0,0 group file=gate.aero near=20");
    let before = s.world.count();
    let began = std::time::Instant::now();
    while coming.borrow().is_empty() {
        s.step(1);
        assert!(began.elapsed().as_secs() < 20, "nobody reads it");
    }
    // Only what is near enough, with what is in it, and the world knows nothing of it.
    let names: Vec<String> = coming.borrow().iter().map(|c| c.model.clone()).collect();
    assert_eq!(names, ["wall.glb", "box", "sphere"]);
    assert_eq!(coming.borrow()[0].body.map(|b| (b.0.shape, b.1)), Some((6, Vec3::splat(2.0))));
    assert_eq!(s.world.count(), before);
    s.step(20);
    assert_eq!(coming.borrow().len(), 3, "once is enough");
}
