//! Where things are and what they look like, kept from tick to tick. Each update looks at the world's rows and does
//! work only for those that are different, and it writes down what those were. So a view can follow without looking
//! at everything either.
use crate::data::{MaterialData, COAT_ROUGH, FALLING, GRID, METRIC, THIN};
use crate::ground::{LAYERS, LOOKS};
use crate::scene::light;
use aero_math::{Affine, Vec3, Vec4};
use aero_script::{row_of, rows, Animator, Body, Component, Locomotion, Material, Model, Place, SpringBone, Walker};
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

/// Where it is with all its parents.
pub fn whereabouts(world: &World, entity: Entity) -> Option<Affine> {
    Some(in_world(world, row_of::<Place>(world, entity.index)?))
}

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
    /// Seconds of its clip for each second, and whether it starts again after the end.
    pub rate: f32,
    pub repeats: bool,
    /// It never moves by itself.
    pub is_still: bool,
    /// Driven by `Locomotion`, `SpringBone`, or a joint attachment.
    pub is_posed: bool,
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
    profile: u32,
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
    /// How many shapes there were when `is_littered` last looked.
    checked: usize,
    turn: u64,
}

/// An image that is a recipe, such as `oak` or `old brick | moss 0.4`, and no file is painted.
fn picture_of(image: &str) -> String {
    if !image.contains(['/', ':']) && aero_paint::parse_recipe(image).is_ok() { format!("paint:{image}") } else { image.to_string() }
}

impl Things {
    pub fn get(&self, index: u32) -> Option<&Item> {
        self.items.get((*self.item_of.get(index as usize)? as usize).wrapping_sub(1))
    }

    /// Whether so many shapes were tried and given up that all numbers should be given out again.
    pub fn is_littered(&mut self) -> bool {
        const MOST: usize = if cfg!(test) { 2 } else { 64 };
        if self.shapes.len() <= MOST || self.shapes.len() == self.checked {
            return false;
        }
        self.checked = self.shapes.len();
        let mut used = vec![false; self.shapes.len()];
        self.items.iter().for_each(|i| used[i.shape as usize] = true);
        let count = used.iter().filter(|u| **u).count();
        self.shapes.len() > count * 2 + MOST
    }

    /// Forgets all things. The next update finds them again, and gives new numbers to their shapes.
    pub fn forget(&mut self, out: &mut Changes) {
        out.gone.extend(self.items.drain(..).map(|i| i.entity.index));
        (self.item_of.clear(), self.shape_texts.clear(), self.names.clear(), self.known.clear());
        (self.shapes.clear(), self.shape_numbers.clear(), self.stale.clear(), self.free.clear());
        self.free.extend(LAYERS as u32..self.materials.len() as u32);
        self.keys.iter_mut().skip(LAYERS).for_each(|k| k.1 = 0);
        self.seen = [0; 5];
    }

    /// Whether it had to forget everything, because it is another world.
    pub fn update(&mut self, world: &World, tracks: &Tracks, others: bool, out: &mut Changes) -> bool {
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
            self.forget(out);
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
        is_strange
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
                profile: model.profile,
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
            let new = Item { entity, shape, material, animation: None, outgoing: None, pending: None, rate: 0.0, repeats: false, is_still: true, is_posed: false, shape_text: model.shape.0, key, seen: self.turn, played: 0 };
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
                let look = world.texts.get(m.look);
                let image = if !look.is_empty() {
                    format!("paint:{look}")
                } else {
                    picture_of(world.texts.get(m.image))
                };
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
            // A name that nobody has can be a look, as in `material=brick`.
            let is_look = whose.is_none() && self.names.get(&key.named).is_some_and(|n| is_look(&n.0));
            let look = is_look.then(|| Material { look: Text(key.named), color: Vec3::ONE, ..Default::default() });
            let own = whose.and_then(|i| row_of::<Material>(world, i)).or(look.as_ref());
            let mut m = own.copied().unwrap_or_default();
            let look = world.texts.get(m.look);
            // Looks without a picture are numbers.
            let plain = if look.is_empty() || aero_paint::parse_recipe(look).is_ok() { None } else { aero_shape::look(look).ok() };
            if let Some(p) = &plain {
                (m.roughness, m.metal, m.clear, m.coat, m.fuzz, m.waxy) = (p.rough, p.metal, p.clear, p.coat, p.fuzz, p.waxy);
                if m.color == Material::default().color {
                    m.color = Vec3::ONE;
                }
            }
            let t = key.tint.map(f32::from_bits);
            // Colours are written as people see them, and light adds up in another scale.
            let color = Vec3::new(light(m.color.x * t[0]), light(m.color.y * t[1]), light(m.color.z * t[2]));
            let color = plain.as_ref().map_or(color, |p| color * Vec3::from_array(p.color));
            let new = MaterialData {
                color: color.extend(t[3]),
                glow: f32::from_bits(key.glow) + plain.as_ref().map_or(0.0, |p| p.glow),
                roughness: m.roughness,
                metal: m.metal,
                clear: m.clear,
                coat: m.coat,
                coat_rough: COAT_ROUGH,
                fuzz: m.fuzz,
                waxy: m.waxy,
                repeat: m.repeat,
                cutoff: 0.5,
                flags: (key.profile << 8) | if key.is_floor && own.is_none() { GRID } else { 0 } | if t[3] < 0.999 || key.profile >= FALLING { THIN } else { 0 } | if m.look.0 != 0 && plain.is_none() { METRIC } else { 0 },
                ..Default::default()
            };
            let tint = own.is_none().then(|| Vec3::new(light(t[0]), light(t[1]), light(t[2])).extend(t[3]));
            let image = if plain.is_some() {
                String::new()
            } else if !look.is_empty() {
                format!("paint:{look}")
            } else {
                picture_of(world.texts.get(m.image))
            };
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
            item.rate = if a.ended != 0 { 0.0 } else { a.speed };
            item.repeats = a.looping != 0;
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
        let loco = rows::<Locomotion>(world).0;
        let springs = rows::<SpringBone>(world).0;
        let (place_ids, places) = rows::<Place>(world);
        let jointed = place_ids.iter().zip(places).filter(|(_, p)| p.joint.0 != 0).map(|(i, _)| *i);
        let mut mark = Vec::with_capacity(loco.len() + springs.len());
        mark.extend_from_slice(loco);
        mark.extend_from_slice(springs);
        mark.extend(jointed);
        mark.sort_unstable();
        mark.dedup();
        for item in &mut self.items {
            let want = mark.binary_search(&item.entity.index).is_ok();
            if want != item.is_posed {
                item.is_posed = want;
                out.gone.push(item.entity.index);
                out.born.push(item.entity.index);
            }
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
            let is_still = !self.obeys[item.entity.index as usize] && item.animation.is_none() && !item.is_posed;
            if is_still != item.is_still {
                item.is_still = is_still;
                out.restyled.push(item.entity.index);
            }
        }
    }
}

/// Whether a name is a look, with a picture such as `brick` or without such as `glass`.
pub fn is_look(name: &str) -> bool {
    !name.is_empty() && (aero_paint::parse_recipe(name).is_ok() || aero_shape::look(name).is_ok())
}

#[cfg(test)]
#[path = "things_tests.rs"]
pub(crate) mod tests;
