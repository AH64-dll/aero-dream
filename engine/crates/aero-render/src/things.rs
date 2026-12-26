//! Where things are and what they look like, kept from tick to tick. Each update looks at the world's rows and does
//! work only for those that are different, and it writes down what those were. So a view can follow without looking
//! at everything either.
use crate::data::{MaterialData, GRID, THIN};
use crate::ground::{LAYERS, LOOKS};
use crate::scene::light;
use aero_math::{Affine, Vec3, Vec4};
use aero_script::{row_of, rows, Animator, Body, Component, Material, Model, Place, Walker};
use aero_world::{Entity, Text, World};
use std::collections::BTreeMap;

/// What one update found, by the indices of entities. A view takes in `gone` first, then `born`.
#[derive(Default)]
pub(crate) struct Changes {
    /// Those that move between the last two ticks, or have moved there.
    pub moved: Vec<u32>,
    pub gone: Vec<u32>,
    pub born: Vec<u32>,
    /// They have another material now, or marks stick to them in another way.
    pub restyled: Vec<u32>,
    /// Numbers of materials that look different.
    pub retinted: Vec<u32>,
}

impl Changes {
    pub fn clear(&mut self) {
        [&mut self.moved, &mut self.gone, &mut self.born, &mut self.restyled, &mut self.retinted].into_iter().for_each(Vec::clear);
    }
}

#[derive(Clone, Copy, Default)]
struct Track {
    /// 0 if there is none.
    generation: u32,
    before: Affine,
    now: Affine,
    /// The last update that wrote it down as moved.
    listed: u32,
}

/// Rows to compare at once.
const BLOCK: usize = 32;
/// Further than this in one tick is a jump to another place, not a movement.
const JUMP: f32 = 4.0;

#[derive(Default)]
pub(crate) struct Tracks {
    all: Vec<Track>,
    /// The world's rows, as they were.
    entities: Vec<u32>,
    places: Vec<Place>,
    /// The numbers of the table when it had them.
    version: u64,
    who: u64,
    /// Those that aren't where they were a tick ago.
    moving: Vec<u32>,
    /// Rows that belong to something else, which may have moved.
    family: Vec<usize>,
    turn: u32,
}

impl Tracks {
    /// `is_new_tick` is false for edits while time stands still. `follows` is false if this is another game.
    /// True if other things are there than before.
    pub fn update(&mut self, world: &World, is_new_tick: bool, follows: bool, moved: &mut Vec<u32>) -> bool {
        let (entities, places) = rows::<Place>(world);
        self.turn = self.turn.wrapping_add(1).max(1);
        if !follows {
            *self = Tracks { turn: self.turn, ..Default::default() };
        }
        let table = world.table(Place::NAME).ok();
        let (version, who) = table.map_or((0, 0), |t| (t.version, t.who));
        // Rows of the same entities, side by side with the old ones.
        let has_same_rows = follows && self.who == who;
        let mut others = !follows;
        if !has_same_rows {
            for i in &self.entities {
                if table.is_none_or(|t| t.row_of(*i).is_none()) {
                    self.all[*i as usize].generation = 0;
                    others = true;
                }
            }
        }
        moved.append(&mut self.moving);
        for i in moved.iter() {
            let t = &mut self.all[*i as usize];
            t.listed = self.turn;
            if is_new_tick {
                t.before = t.now;
            }
        }
        if self.version != version || !follows {
            others |= self.go_through(world, entities, places, has_same_rows, others, is_new_tick, moved);
            (self.version, self.who) = (version, who);
        }
        let all = &self.all;
        self.moving.extend(moved.iter().filter(|i| all[**i as usize].generation != 0 && all[**i as usize].before != all[**i as usize].now));
        others
    }

    /// Looks for rows that are different.
    fn go_through(&mut self, world: &World, entities: &[u32], places: &[Place], has_same_rows: bool, mut is_any: bool, is_new_tick: bool, moved: &mut Vec<u32>) -> bool {
        let mut others = false;
        for first in (0..places.len()).step_by(BLOCK) {
            let block = first..(first + BLOCK).min(places.len());
            if has_same_rows && self.places[block.clone()] == places[block.clone()] {
                continue;
            }
            for row in block {
                let (index, place) = (entities[row], &places[row]);
                let is_same = has_same_rows && self.places[row] == *place;
                is_any |= !is_same;
                if place.parent.is_none() && !is_same {
                    let generation = world.entity(index).map_or(0, |e| e.generation);
                    others |= self.put(index, generation, place.affine(), is_new_tick, moved);
                }
            }
        }
        if !is_any {
            return others;
        }
        // Whatever belongs to something may have moved with it.
        if !has_same_rows || self.family.iter().any(|row| places[*row].parent.is_none()) || self.places.iter().zip(places).any(|(a, b)| a.parent != b.parent) {
            self.family.clear();
            self.family.extend((0..places.len()).filter(|row| !places[*row].parent.is_none()));
        }
        for row in std::mem::take(&mut self.family) {
            let generation = world.entity(entities[row]).map_or(0, |e| e.generation);
            others |= self.put(entities[row], generation, in_world(world, &places[row]), is_new_tick, moved);
            self.family.push(row);
        }
        self.entities.clear();
        self.entities.extend_from_slice(entities);
        self.places.clear();
        self.places.extend_from_slice(places);
        others
    }

    /// True if it wasn't there before.
    fn put(&mut self, index: u32, generation: u32, now: Affine, is_new_tick: bool, moved: &mut Vec<u32>) -> bool {
        let i = index as usize;
        if self.all.len() <= i {
            self.all.resize(i + 1, Track::default());
        }
        let old = &mut self.all[i];
        if old.generation != generation {
            if old.listed != self.turn {
                moved.push(index);
            }
            *old = Track { generation, before: now, now, listed: self.turn };
            return true;
        }
        if old.now != now {
            // Edited while time stood still, or put somewhere else: it is there at once.
            let is_there = !is_new_tick || now.position.distance(old.now.position) > JUMP;
            if old.listed != self.turn {
                moved.push(index);
            }
            *old = Track { generation, before: if is_there { now } else { old.now }, now, listed: self.turn };
        }
        false
    }

    pub fn has(&self, index: u32) -> bool {
        self.all.get(index as usize).is_some_and(|t| t.generation != 0)
    }

    pub fn place(&self, entity: Entity, part: f32) -> Option<Affine> {
        let t = self.all.get(entity.index as usize).filter(|t| t.generation == entity.generation && t.generation != 0)?;
        Some(if part >= 1.0 || t.before == t.now { t.now } else { t.before.lerp(&t.now, part) })
    }
}

/// With all its parents.
fn in_world(world: &World, place: &Place) -> Affine {
    let mut at = place.affine();
    let mut parent = place.parent;
    // The limit is for parents that go in a circle.
    for _ in 0..64 {
        if parent.is_none() || !world.is_alive(parent) {
            break;
        }
        let Some(above) = row_of::<Place>(world, parent.index) else { break };
        at = above.affine().child(&at);
        parent = above.parent;
    }
    at
}

/// One thing to draw.
#[derive(Clone)]
pub struct Item {
    pub entity: Entity,
    /// The number of its shape in `Things::shapes`.
    pub shape: u32,
    pub material: u32,
    pub animation: Option<(String, f32)>,
    pub outgoing: Option<(String, f32, f32)>,
    pub pending: Option<String>,
    /// It never moves by itself.
    pub is_still: bool,
    shape_text: u32,
    key: Key,
    /// The last updates that found its model and its animator.
    seen: u64,
    played: u64,
}

/// What a material is made from: the name that the model has or whose own it is, the tint, the glow, and whether it is
/// a floor.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Debug)]
struct Key {
    named: u32,
    own: u32,
    tint: [u32; 4],
    glow: u32,
    is_floor: bool,
}

const NOBODY: u32 = u32::MAX;

#[derive(Default)]
pub(crate) struct Things {
    pub items: Vec<Item>,
    /// For each entity's index the number of its item, plus one.
    item_of: Vec<u32>,
    /// Names of the shapes that items use or have used.
    pub shapes: Vec<String>,
    shape_numbers: BTreeMap<String, u32>,
    /// The first ones are for the looks of ground.
    pub materials: Vec<MaterialData>,
    pub images: Vec<String>,
    /// For materials that nobody has chosen: how they colour those of the model's file.
    pub tints: Vec<Option<Vec4>>,
    /// Materials of entities called `ground-grass` and so on.
    pub looks_of_ground: [Option<u32>; LAYERS],
    keys: Vec<(Key, u32)>,
    known: BTreeMap<Key, u32>,
    free: Vec<u32>,
    /// Materials to make again.
    stale: Vec<u32>,
    /// Texts by their numbers as they were when they were used, and whom a material's name meant.
    shape_texts: BTreeMap<u32, (String, u32)>,
    names: BTreeMap<u32, (String, Option<Entity>)>,
    /// The numbers of the tables that were seen: models, materials, whose materials, bodies, and who walks.
    seen: [u64; 5],
    played: Vec<u32>,
    /// What entities are called that change the looks of ground.
    ground_names: Vec<String>,
    obeys: Vec<bool>,
    turn: u64,
}

impl Things {
    pub fn get(&self, index: u32) -> Option<&Item> {
        self.items.get((*self.item_of.get(index as usize)? as usize).wrapping_sub(1))
    }

    pub fn update(&mut self, world: &World, tracks: &Tracks, others: bool, out: &mut Changes) {
        self.turn += 1;
        if self.materials.is_empty() {
            self.materials.resize(LAYERS, MaterialData::default());
            self.images.resize(LAYERS, String::new());
            self.tints.resize(LAYERS, None);
            self.keys.resize(LAYERS, (Key::default(), 1));
            self.ground_names = LOOKS.iter().map(|l| format!("ground-{}", l.0)).collect();
        }
        // Numbers of texts mean something else in another world.
        let text = |n: &u32| world.texts.get(Text(*n));
        let is_strange = self.shape_texts.iter().any(|(n, s)| text(n) != s.0) || self.names.iter().any(|(n, s)| text(n) != s.0);
        if is_strange {
            out.gone.extend(self.items.drain(..).map(|i| i.entity.index));
            (self.item_of.clear(), self.shape_texts.clear(), self.names.clear(), self.known.clear());
            (self.stale.clear(), self.free.clear());
            self.free.extend(LAYERS as u32..self.materials.len() as u32);
        }
        let table = |name| world.table(name).map_or((0, 0), |t| (t.version, t.who));
        let (materials, bodies) = (table(Material::NAME), table(Body::NAME));
        let now = [table(Model::NAME).0, materials.0, materials.1, bodies.0, table(Walker::NAME).1];
        let seen = std::mem::replace(&mut self.seen, now);
        let is_new = [0, 1, 2, 3, 4].map(|i| seen[i] != now[i]);
        let looks = is_new[0] || is_new[2] || others || is_strange;
        if looks {
            self.look(world, tracks, out);
        }
        let mut is_all = is_new[1];
        for (name, whom) in self.names.values_mut() {
            let now = world.names().get(name.as_str()).copied();
            is_all |= std::mem::replace(whom, now) != now;
        }
        self.paint(world, is_all, out);
        self.animate(world, out);
        if looks || is_new[3] || is_new[4] || !out.born.is_empty() {
            self.settle(world, out);
        }
    }

    /// Goes through all models.
    fn look(&mut self, world: &World, tracks: &Tracks, out: &mut Changes) {
        let owners = world.table(Material::NAME).ok();
        let (entities, models) = rows::<Model>(world);
        for (index, model) in entities.iter().zip(models) {
            if model.visible == 0 || !tracks.has(*index) {
                continue;
            }
            let Some(entity) = world.entity(*index) else { continue };
            let shape = match self.shape_texts.get(&model.shape.0) {
                Some((_, number)) => *number,
                None => self.shape(world, model.shape),
            };
            let named = model.material.0;
            let has_own = named == 0 && owners.is_some_and(|t| t.row_of(*index).is_some());
            let key = Key {
                named,
                own: if has_own { *index } else { NOBODY },
                tint: model.tint.to_array().map(f32::to_bits),
                glow: model.glow.to_bits(),
                is_floor: self.shapes[shape as usize] == "plane",
            };
            if named != 0 && !self.names.contains_key(&named) {
                let name = world.texts.get(model.material).to_string();
                let whom = world.names().get(&name).copied();
                self.names.insert(named, (name, whom));
            }
            let i = *index as usize;
            if self.item_of.len() <= i {
                self.item_of.resize(i + 1, 0);
            }
            let old = (self.item_of[i] as usize).checked_sub(1);
            let is_same = old.is_some_and(|n| self.items[n].entity == entity && self.items[n].shape_text == model.shape.0);
            if let Some(n) = old {
                self.items[n].seen = self.turn;
                let (number, was) = (self.items[n].material, self.items[n].key);
                if was != key {
                    self.items[n].material = self.material(Some(number), key);
                    self.items[n].key = key;
                }
                if is_same {
                    if self.items[n].material != number {
                        out.restyled.push(*index);
                    }
                    continue;
                }
                out.gone.push(*index);
            }
            out.born.push(*index);
            let material = match old {
                Some(n) => self.items[n].material,
                None => self.material(None, key),
            };
            let new = Item { entity, shape, material, animation: None, outgoing: None, pending: None, is_still: true, shape_text: model.shape.0, key, seen: self.turn, played: 0 };
            match old {
                Some(n) => self.items[n] = new,
                None => {
                    self.items.push(new);
                    self.item_of[i] = self.items.len() as u32;
                }
            }
        }
        for n in (0..self.items.len()).rev() {
            if self.items[n].seen == self.turn {
                continue;
            }
            let old = self.items.swap_remove(n);
            out.gone.push(old.entity.index);
            self.release(old.material);
            self.item_of[old.entity.index as usize] = 0;
            if let Some(moved) = self.items.get(n) {
                self.item_of[moved.entity.index as usize] = n as u32 + 1;
            }
        }
    }

    fn shape(&mut self, world: &World, text: Text) -> u32 {
        let name = world.texts.get(text);
        let next = self.shapes.len() as u32;
        let number = *self.shape_numbers.entry(name.to_string()).or_insert(next);
        if number == next {
            self.shapes.push(name.to_string());
        }
        self.shape_texts.insert(text.0, (name.to_string(), number));
        number
    }

    /// The number of a material like this, for one that had `old`. If nobody else had it, only its look changes.
    fn material(&mut self, old: Option<u32>, key: Key) -> u32 {
        if let Some(number) = self.known.get(&key).copied() {
            self.keys[number as usize].1 += 1;
            old.into_iter().for_each(|o| self.release(o));
            return number;
        }
        let number = match old {
            Some(own) if self.keys[own as usize].1 == 1 => {
                self.known.remove(&self.keys[own as usize].0);
                own
            }
            _ => {
                old.into_iter().for_each(|o| self.release(o));
                self.free.pop().unwrap_or_else(|| {
                    self.materials.push(MaterialData::default());
                    self.images.push(String::new());
                    self.tints.push(None);
                    self.keys.push((key, 0));
                    self.keys.len() as u32 - 1
                })
            }
        };
        self.keys[number as usize] = (key, 1);
        self.known.insert(key, number);
        self.stale.push(number);
        number
    }

    fn release(&mut self, number: u32) {
        let (key, users) = &mut self.keys[number as usize];
        *users -= 1;
        if *users == 0 {
            self.known.remove(key);
            self.free.push(number);
        }
    }

    /// Makes new materials, or all.
    fn paint(&mut self, world: &World, is_all: bool, out: &mut Changes) {
        for (i, name) in self.ground_names.iter().enumerate() {
            let own = world.names().get(name).and_then(|e| row_of::<Material>(world, e.index));
            self.looks_of_ground[i] = own.map(|m| {
                let color = Vec3::new(light(m.color.x), light(m.color.y), light(m.color.z)).extend(1.0);
                self.materials[i] = MaterialData { color, roughness: m.roughness, metal: m.metal, repeat: m.repeat, ..Default::default() };
                let image = world.texts.get(m.image);
                if self.images[i] != image {
                    self.images[i] = image.to_string();
                }
                i as u32
            });
        }
        let mut list = std::mem::take(&mut self.stale);
        if is_all {
            list.clear();
            list.extend(self.known.values());
        }
        for number in list.drain(..) {
            let n = number as usize;
            let (key, users) = self.keys[n];
            if users == 0 {
                continue;
            }
            // The one that the model names, or else the entity's own.
            let whose = if key.named == 0 { Some(key.own).filter(|o| *o != NOBODY) } else { self.names.get(&key.named).and_then(|n| n.1).map(|e| e.index) };
            let own = whose.and_then(|i| row_of::<Material>(world, i));
            let m = own.copied().unwrap_or_default();
            let t = key.tint.map(f32::from_bits);
            // Colours are written as people see them, and light adds up in another scale.
            let color = Vec3::new(light(m.color.x * t[0]), light(m.color.y * t[1]), light(m.color.z * t[2]));
            let new = MaterialData {
                color: color.extend(t[3]),
                glow: f32::from_bits(key.glow),
                roughness: m.roughness,
                metal: m.metal,
                clear: m.clear,
                repeat: m.repeat,
                cutoff: 0.5,
                flags: if key.is_floor && own.is_none() { GRID } else { 0 } | if t[3] < 0.999 { THIN } else { 0 },
                ..Default::default()
            };
            let tint = own.is_none().then(|| Vec3::new(light(t[0]), light(t[1]), light(t[2])).extend(t[3]));
            let image = world.texts.get(m.image);
            if self.materials[n] == new && self.tints[n] == tint && self.images[n] == image {
                continue;
            }
            if self.tints[n].is_some() != tint.is_some() {
                // The parts of its models have other materials now.
                out.restyled.extend(self.items.iter().filter(|i| i.material == number).map(|i| i.entity.index));
            }
            (self.materials[n], self.tints[n], self.images[n]) = (new, tint, image.to_string());
            out.retinted.push(number);
        }
        self.stale = list;
    }

    fn animate(&mut self, world: &World, out: &mut Changes) {
        let (entities, players) = rows::<Animator>(world);
        let mut before = std::mem::take(&mut self.played);
        before.retain(|i| self.get(*i).is_some_and(|item| item.animation.is_some()));
        for (index, a) in entities.iter().zip(players).filter(|(_, a)| a.clip.0 != 0) {
            let Some(n) = self.item_of.get(*index as usize).and_then(|n| (*n as usize).checked_sub(1)) else { continue };
            let word = |t| world.texts.get(t).to_string();
            let item = &mut self.items[n];
            let is_blending = a.active_shape.0 == item.shape_text && a.blend > 0.0;
            // Between a live edit and its simulation tick, draw the last complete pair.
            // A third clip can also wait here while the two active cursors finish blending.
            let waits = is_blending && a.active.0 != 0 && a.active != a.clip;
            if item.animation.is_none() {
                out.gone.push(*index);
                out.born.push(*index);
            }
            item.played = self.turn;
            item.pending = waits.then(|| word(a.clip));
            item.animation = Some((word(if waits { a.active } else { a.clip }), a.time));
            item.outgoing = (is_blending && a.previous.0 != 0).then(|| (word(a.previous), a.previous_time, a.blend_elapsed / a.blend));
            self.played.push(*index);
        }
        for index in &before {
            let item = &mut self.items[self.item_of[*index as usize] as usize - 1];
            if item.played == self.turn {
                continue;
            }
            (item.animation, item.outgoing, item.pending) = (None, None, None);
            out.gone.push(*index);
            out.born.push(*index);
        }
    }

    /// Finds out which ones never move by themselves.
    fn settle(&mut self, world: &World, out: &mut Changes) {
        self.obeys.clear();
        self.obeys.resize(self.item_of.len(), false);
        let (entities, bodies) = rows::<Body>(world);
        let moving = entities.iter().zip(bodies).filter(|(_, b)| b.kind != 0).map(|(i, _)| i);
        for i in moving.chain(rows::<Walker>(world).0) {
            if let Some(obeys) = self.obeys.get_mut(*i as usize) {
                *obeys = true;
            }
        }
        for item in &mut self.items {
            let is_still = !self.obeys[item.entity.index as usize] && item.animation.is_none();
            if is_still != item.is_still {
                item.is_still = is_still;
                out.restyled.push(item.entity.index);
            }
        }
    }
}


#[cfg(test)]
pub(crate) mod tests {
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
                change(&mut world, &mut dice, 40, &["box", "plane", "robot"]);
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
    }
}
