use super::*;
use crate::Scene;
    use aero_world::Value;

/// The same numbers in each run.
pub struct Dice(pub u32);
impl Dice {
    pub fn below(&mut self, n: u32) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) % n
    }
}

pub fn world() -> World {
    let mut world = World::new();
    for schema in [Place::schema(), Model::schema(), Material::schema(), Animator::schema(), Body::schema(), Walker::schema()] {
        world.define(schema).unwrap();
    }
    world
}

/// One change of any kind to about `most` things. `shapes` are those that they may have.
pub fn change(world: &mut World, dice: &mut Dice, most: u32, shapes: &[&str]) {
    let all: Vec<Entity> = world.entities().collect();
    let one = |dice: &mut Dice| all.get(dice.below(all.len().max(1) as u32) as usize).copied().unwrap_or(Entity::NONE);
    let e = one(dice);
    let number = |dice: &mut Dice| dice.below(9) as f32 - 4.0;
    // Some don't have what would be changed.
    let _: Result<(), String> = match dice.below(21) {
        0..=5 if (all.len() as u32) < most => {
            let names = ["thing", "steel", "ground-grass", "glass"];
            let e = world.spawn(Some(names[dice.below(4) as usize]));
            let add = |world: &mut World, name: &str| world.table_number(name).and_then(|t| world.add(e, t));
            let _ = add(world, "place");
            let _ = add(world, "model");
            let shape = world.texts.put(shapes[dice.below(shapes.len() as u32) as usize]);
            world.set(e, "model", "shape", &Value::Text(shape))
        }
        0..=2 => {
            world.despawn(e);
            Ok(())
        }
        3..=9 => {
            let to = Vec3::new(number(dice), number(dice), number(dice));
            world.set(e, "place", "position", &Value::Vec3(to))
        }
        10 => {
            let parent = if dice.below(2) == 0 { one(dice) } else { Entity::NONE };
            world.set(e, "place", "parent", &Value::Entity(parent))
        }
        11 => world.set(e, "model", "visible", &Value::U32((dice.below(3) != 0) as u32)),
        12 => world.set(e, "model", "glow", &Value::F32(dice.below(3) as f32)),
        13 => world.set(e, "model", "tint", &Value::Vec4(Vec4::new(dice.below(3) as f32 * 0.5, 1.0, 1.0, if dice.below(3) == 0 { 0.5 } else { 1.0 }))),
        14 => {
            let name = world.texts.put(["", "steel", "glass", "nobody"][dice.below(4) as usize]);
            world.set(e, "model", "material", &Value::Text(name))
        }
        15 => {
            let shape = world.texts.put(shapes[dice.below(shapes.len() as u32) as usize]);
            world.set(e, "model", "shape", &Value::Text(shape))
        }
        16 => ["material", "body", "walker", "animator"].map(|n| (n, dice.below(4))).iter().filter(|(_, d)| *d == 0).try_for_each(|(n, _)| {
            let t = world.table_number(n)?;
            world.add(e, t)
        }),
        19 => {
            world.rename(e, ["thing", "steel"][dice.below(2) as usize]);
            Ok(())
        }
        17 => world.set(e, "material", "clear", &Value::F32(dice.below(2) as f32)),
        18 => {
            let clip = world.texts.put(["", "walk"][dice.below(2) as usize]);
            world.set(e, "animator", "clip", &Value::Text(clip))
        }
        _ => ["material", "model", "place", "animator"].get(dice.below(8) as usize).map_or(Ok(()), |n| {
            let t = world.table_number(n)?;
            world.remove(e, t);
            Ok(())
        }),
    };
}

type Looks = (String, MaterialData, String, Option<Vec4>, bool, Option<(String, f32)>, Affine);

fn seen(scene: &Scene) -> BTreeMap<Entity, Looks> {
    let t = &scene.things;
    t.items.iter().map(|i| {
        let m = i.material as usize;
        assert_eq!(t.get(i.entity.index).unwrap().entity, i.entity);
        (i.entity, (t.shapes[i.shape as usize].clone(), t.materials[m], t.images[m].clone(), t.tints[m], i.is_still, i.animation.clone(), scene.place(i.entity, 1.0).unwrap()))
    }).collect()
}

/// A scene that follows shows the same as one that has just seen the world, and its notes say all that changed.
#[test]
fn following_is_as_good_as_looking() {
    let (mut world, mut dice) = (world(), Dice(7));
    let mut scene = Scene::new();
    let mut noted: BTreeMap<u32, Looks> = BTreeMap::new();
    for round in 0..3000 {
        for _ in 0..dice.below(6) {
            change(&mut world, &mut dice, 40, &["box", "plane", "robot", &format!("box {round}")]);
        }
        world.tick += (dice.below(4) != 0) as u64;
        if round % 500 == 499 {
            // Another game.
            world.tick = 5;
        }
        scene.update(&world, 0.02);
        let mut fresh = Scene::new();
        fresh.update(&world, 0.02);
        let now = seen(&scene);
        assert_eq!(now, seen(&fresh), "round {round}");
        // Whoever only reads the notes knows as much.
        let notes = scene.changes_since(scene.version - 1).unwrap().next().unwrap();
        notes.gone.iter().for_each(|i| drop(noted.remove(i)));
        let news = notes.born.iter().chain(&notes.moved).chain(&notes.restyled).copied();
        let tinted = scene.things.items.iter().filter(|i| notes.retinted.contains(&i.material)).map(|i| i.entity.index);
        let news: Vec<u32> = news.chain(tinted).collect();
        for (e, looks) in &now {
            if news.contains(&e.index) {
                noted.insert(e.index, looks.clone());
            }
            let mut known = noted[&e.index].clone();
            // Time goes on in clips without notes.
            known.5.clone_from(&looks.5);
            assert_eq!(known, *looks, "round {round}, {e:?}");
        }
        assert_eq!(noted.len(), now.len());
        let used: u32 = scene.things.keys.iter().skip(LAYERS).map(|k| k.1).sum();
        assert_eq!(used as usize, now.len(), "users of materials in round {round}");
    }
    assert!(scene.things.shapes.len() < 100, "it remembers old shapes: {}", scene.things.shapes.len());
}
