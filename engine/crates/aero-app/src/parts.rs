//! Plays `part`: pieces of a level that are loaded when somebody comes near, and go away again behind them.
use aero_game::{Around, System};
use aero_math::{Affine, Vec3};
use aero_script::{row_of, rows, rows_mut, Camera, Component, Controls, Part, Place};
use aero_world::bytes::{put, Reader};
use aero_world::{Entity, Event, Text, World};
use std::collections::BTreeMap;
use std::path::{Component as Step, Path, PathBuf};

type Result<T> = std::result::Result<T, String>;

/// A piece that is there.
struct Loaded {
    owner: Entity,
    file: Text,
    made: Vec<Entity>,
}

pub(crate) struct Parts {
    folder: PathBuf,
    /// By the index of the entity with the `part`.
    loaded: BTreeMap<u32, Loaded>,
    /// Files with mistakes. They are tried again when they are saved, not in every tick.
    broken: BTreeMap<u32, (Text, Option<std::time::SystemTime>)>,
    troubles: Vec<String>,
}

/// Where a place is in the world. The limit is for parents that go in a circle.
fn in_world(world: &World, entity: u32) -> Affine {
    let Some(place) = row_of::<Place>(world, entity) else { return Affine::default() };
    let (mut at, mut parent) = (place.affine(), place.parent);
    for _ in 0..64 {
        let above = if world.is_alive(parent) { row_of::<Place>(world, parent.index) } else { None };
        let Some(above) = above else { break };
        at = above.affine().child(&at);
        parent = above.parent;
    }
    at
}

impl Parts {
    pub fn new(folder: &Path) -> Parts {
        Parts { folder: folder.into(), loaded: BTreeMap::new(), broken: BTreeMap::new(), troubles: Vec::new() }
    }

    fn path(&self, name: &str) -> Option<PathBuf> {
        // Only from the game's folder.
        let is_inside = Path::new(name).components().all(|c| matches!(c, Step::Normal(_)));
        is_inside.then(|| self.folder.join(name))
    }

    fn load_part(&mut self, world: &mut World, owner: Entity, file: Text) {
        let name = world.texts.get(file).to_string();
        let path = self.path(&name);
        let saved = path.as_ref().and_then(|p| std::fs::metadata(p).ok()).and_then(|m| m.modified().ok());
        if self.broken.get(&owner.index) == Some(&(file, saved)) {
            return;
        }
        let text = match &path {
            Some(path) => std::fs::read_to_string(path).map_err(|e| e.to_string()),
            None => Err("it has to be in the game's folder".into()),
        };
        match text.and_then(|text| aero_live::build(world, &text)) {
            Ok(made) => {
                self.broken.remove(&owner.index);
                settle(world, owner, &made);
                self.loaded.insert(owner.index, Loaded { owner, file, made });
                tell(world, "part_in", owner);
            }
            Err(why) => {
                self.troubles.push(format!("{}.part: {name}: {why}", world.name(owner)));
                self.broken.insert(owner.index, (file, saved));
            }
        }
    }

    fn unload(&mut self, world: &mut World, index: u32) {
        let Some(old) = self.loaded.remove(&index) else { return };
        // What was removed while the game went on is gone already.
        old.made.iter().for_each(|e| {
            world.despawn(*e);
        });
        if world.is_alive(old.owner) {
            tell(world, "part_out", old.owner);
        }
    }
}

/// Moves what was made to where the part is. What hangs on something else moves with that.
fn settle(world: &mut World, owner: Entity, made: &[Entity]) {
    let at = in_world(world, owner.index);
    if at == Affine::default() {
        return;
    }
    for e in made {
        let Some(row) = world.table(Place::NAME).ok().and_then(|t| t.row_of(e.index)) else { continue };
        let Some(place) = rows_mut::<Place>(world).get_mut(row) else { continue };
        if place.parent.is_none() {
            let new = at.child(&place.affine());
            (place.position, place.rotation, place.scale) = (new.position, new.rotation, new.scale);
        }
    }
}

fn tell(world: &mut World, what: &str, owner: Entity) {
    let kind = world.texts.put(what);
    let at = in_world(world, owner.index).position;
    world.events.send(Event { kind, source: owner, target: Entity::NONE, value: 1.0, at });
}

impl System for Parts {
    fn name(&self) -> &'static str {
        "parts"
    }

    fn step(&mut self, world: &mut World, _: &Around) {
        let (entities, list) = rows::<Part>(world);
        if list.is_empty() && self.loaded.is_empty() {
            return;
        }
        // A player counts, and so does a camera that flies ahead in a cutscene.
        let players = rows::<Controls>(world).0.iter().chain(rows::<Camera>(world).0);
        let eyes: Vec<Vec3> = players.map(|e| in_world(world, *e).position).collect();
        let mut wanted: Vec<(Entity, Text)> = Vec::new();
        for (index, part) in entities.iter().zip(list) {
            let Some(owner) = world.entity(*index).filter(|_| part.file.0 != 0) else { continue };
            let is_in = self.loaded.get(index).is_some_and(|l| l.owner == owner && l.file == part.file);
            let reach = part.near + if is_in { part.slack } else { 0.0 };
            let at = in_world(world, *index).position;
            if part.near <= 0.0 || eyes.iter().any(|eye| eye.distance(at) <= reach) {
                wanted.push((owner, part.file));
            }
        }
        let stays = |l: &Loaded| wanted.contains(&(l.owner, l.file));
        let gone: Vec<u32> = self.loaded.iter().filter(|l| !stays(l.1)).map(|l| *l.0).collect();
        gone.into_iter().for_each(|index| self.unload(world, index));
        // One in a tick, so that a long way through a level is never felt.
        if let Some((owner, file)) = wanted.into_iter().find(|w| {
            !self.loaded.contains_key(&w.0.index) && !(world.tick % 30 != 0 && self.broken.get(&w.0.index).is_some_and(|b| b.0 == w.1))
        }) {
            self.load_part(world, owner, file);
        }
    }

    fn save(&self) -> Vec<u8> {
        let mut out = Vec::new();
        put(&mut out, self.loaded.len() as u32);
        for part in self.loaded.values() {
            for word in [part.owner.index, part.owner.generation, part.file.0, part.made.len() as u32] {
                put(&mut out, word);
            }
            part.made.iter().for_each(|e| {
                put(&mut out, e.index);
                put(&mut out, e.generation);
            });
        }
        out
    }

    fn load(&mut self, _: &World, bytes: &[u8]) -> Result<()> {
        let mut loaded = BTreeMap::new();
        if !bytes.is_empty() {
            let mut r = Reader::new(bytes);
            for _ in 0..r.count(16)? {
                let w = r.words(3)?;
                let owner = Entity { index: w[0], generation: w[1] };
                let count = r.count(8)?;
                let made = r.words(count * 2)?.chunks_exact(2).map(|e| Entity { index: e[0], generation: e[1] }).collect();
                loaded.insert(owner.index, Loaded { owner, file: Text(w[2]), made });
            }
        }
        self.loaded = loaded;
        self.broken.clear();
        Ok(())
    }

    fn troubles(&mut self) -> Vec<String> {
        std::mem::take(&mut self.troubles)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aero_jobs::Pool;
    use aero_world::Value;

    #[test]
    fn a_cave_is_there_while_somebody_is_near() {
        let folder = std::env::temp_dir().join(format!("aero-parts-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("cave.aero"), "add rock place position=0,1,0 model shape=box; copy rock 2 by 1,0,0").unwrap();
        let mut world = World::new();
        for schema in aero_script::engine_schemas() {
            world.define(schema).unwrap();
        }
        let start = "add player place controls; add cave place position=100,0,0 part file=cave.aero near=50 slack=10; \
                     add bad place part file=../secret.aero near=0";
        aero_live::build(&mut world, start).unwrap();
        let (mut parts, pool) = (Parts::new(&folder), Pool::new(1));
        let player = world.find("player").unwrap();
        let mut go = |parts: &mut Parts, x: f32| {
            world.set(player, "place", "position", &Value::Vec3(Vec3::new(x, 0.0, 0.0))).unwrap();
            for _ in 0..3 {
                parts.step(&mut world, &Around::alone(&pool, 0.016));
                world.end_tick();
            }
            let rock = world.find("rock").ok().map(|e| in_world(&world, e.index).position);
            (world.count(), rock)
        };
        assert_eq!(go(&mut parts, 0.0), (3, None));
        assert_eq!(go(&mut parts, 60.0), (6, Some(Vec3::new(100.0, 1.0, 0.0))));
        // A little further than where it came, it stays. A saved game knows what belongs to it.
        assert_eq!(go(&mut parts, 45.0).0, 6);
        let saved = parts.save();
        let mut parts2 = Parts::new(&folder);
        parts2.load(&World::new(), &saved).unwrap();
        assert_eq!(go(&mut parts2, 0.0), (3, None));
        assert_eq!(parts.troubles().len(), 1);
        std::fs::remove_dir_all(&folder).ok();
    }
}
