//! Things that come out of a file together: the component `group`. One file serves houses, whole levels, and a
//! world that comes and goes in pieces around the player.
mod file;
mod memory;
mod pack;
#[cfg(test)]
mod tests;

use aero_game::{Around, Said, System};
use aero_jobs::Pool;
use aero_math::{Affine, Vec3};
use aero_script::{rows, Body, Camera, Component, Controls, Filled, Group, Member, Place};
use aero_world::{Entity, Event, Texts, World};
use memory::Memory;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;

pub type Result<T> = std::result::Result<T, String>;

/// Files inside files.
const DEEPEST: usize = 16;
/// Entities that far groups may bring in during one tick, so that walking never makes the game stumble.
const MOST_IN_A_TICK: usize = 500;
/// Metres beyond twice its `near` from which on a group's file is read.
const AHEAD: f32 = 60.0;
/// Far groups are looked at one part each tick.
const PARTS: u64 = 8;

/// Bodies and models that a group will need soon.
pub struct Soon {
    pub model: String,
    /// With its size in the world.
    pub body: Option<(Body, Vec3)>,
}

/// Whoever makes models and bodies takes these and begins with them, so that nothing has to wait when they are there.
pub type Coming = Rc<RefCell<Vec<Soon>>>;

/// What each group brought in: the name in the file, and the entity.
type Members = BTreeMap<Entity, Vec<(aero_world::Text, Entity)>>;

pub struct Groups {
    files: file::Files,
    /// What was different in groups that are away.
    away: BTreeMap<Entity, Memory>,
    /// `away` as bytes, since every checkpoint asks for it.
    bytes: Vec<u8>,
    has_new_memory: bool,
    /// The versions of the tables at the last `tidy`.
    tidied: [u64; 3],
    troubles: Vec<String>,
    /// Each is said once, until a file changes.
    told: BTreeSet<String>,
    coming: Coming,
    /// Groups of which `coming` knows.
    announced: BTreeSet<Entity>,
}

impl Groups {
    pub fn new(folder: impl Into<PathBuf>) -> Groups {
        Groups {
            files: file::Files::new(folder.into()),
            away: BTreeMap::new(),
            bytes: Vec::new(),
            has_new_memory: false,
            tidied: [0; 3],
            troubles: Vec::new(),
            told: BTreeSet::new(),
            coming: Coming::default(),
            announced: BTreeSet::new(),
        }
    }

    /// Tells there what will be needed soon.
    pub fn telling(mut self, coming: Coming) -> Groups {
        self.coming = coming;
        self
    }

    /// Files of groups that come near are read long before, and `coming` hears what is in them.
    /// The world is the same with and without this.
    fn look_ahead(&mut self, world: &World) {
        let (ids, groups) = rows::<Group>(world);
        let places = Places::new(world);
        let eyes = places.eyes(world);
        let filled = world.table(Filled::NAME).ok();
        let mut next: Option<(f32, Entity)> = None;
        for (row, (index, group)) in ids.iter().zip(groups).enumerate() {
            if row as u64 % PARTS != world.tick % PARTS || group.on == 0 || group.near <= 0.0 || group.file.0 == 0 {
                continue;
            }
            let Some(e) = world.entity(*index).filter(|e| !self.announced.contains(e)) else { continue };
            let far = distance(&eyes, places.of(world, *index).position);
            let is_there = filled.is_some_and(|t| t.row_of(*index).is_some());
            if !is_there && far < group.near * 2.0 + AHEAD && next.is_none_or(|n| far < n.0) {
                next = Some((far, e));
            }
        }
        let Some((_, e)) = next else { return };
        let Some(group) = one::<Group>(world, e) else { return };
        // It takes a few ticks until another thread has read it.
        let file = world.texts.get(group.file);
        if self.files.reads_early(world, file) {
            self.announced.insert(e);
            self.announce(world, file, places.of(world, e.index).scale, 0);
        }
    }

    fn announce(&mut self, world: &World, file: &str, scale: Vec3, depth: usize) {
        // Whoever fills it tells of mistakes.
        let Some(template) = self.files.known(file).filter(|_| depth < DEEPEST) else { return };
        self.coming.borrow_mut().extend(template.soon(world, scale));
        for (file, own) in template.always(world) {
            self.announce(world, &file, own * scale, depth + 1);
        }
    }

    fn remember(&mut self, group: Entity, memory: Memory) {
        if !memory.is_blank() {
            self.away.insert(group, memory);
            self.has_new_memory = true;
        }
    }

    fn forget(&mut self, group: Entity) -> Option<Memory> {
        let memory = self.away.remove(&group);
        self.has_new_memory |= memory.is_some();
        memory
    }

    /// Brings in what the group's file makes. Gives the number of new entities. `as_new` knows nothing of before.
    fn fill(&mut self, world: &mut World, group: Entity, as_new: bool) -> usize {
        let Some(wanted) = one::<Group>(world, group) else { return 0 };
        let file = world.texts.get(wanted.file).to_string();
        let mut above = group;
        for depth in 0.. {
            above = one::<Member>(world, above).map_or(Entity::NONE, |m| m.group);
            let Some(other) = one::<Group>(world, above) else { break };
            if other.file == wanted.file || depth >= DEEPEST {
                self.trouble(format!("{}: {file} brings in itself", world.name(group)));
                return 0;
            }
        }
        let template = match self.files.get(world, &file) {
            Ok(template) => template,
            Err(why) => {
                if let Some(why) = why {
                    self.trouble(format!("{}: {why}", world.name(group)));
                }
                return 0;
            }
        };
        let mut memory = if as_new { None } else { self.forget(group).filter(|m| m.file == file) };
        let now = placed(world, group);
        let at = memory.as_ref().map_or(now, |m| m.at);
        let inner = memory.as_mut().map(|m| std::mem::take(&mut m.inner)).unwrap_or_default();
        let all = template.put(world, group, &at, &|name| inner.iter().any(|i| i.0 == name));
        if let Some(memory) = &memory {
            memory.apply(world, &template, &all);
        }
        for (name, memory) in inner {
            if let Some(part) = template.find(&name).filter(|p| world.is_alive(all[*p])) {
                self.remember(all[part], memory);
            }
        }
        let me = Filled { me: group, file: wanted.file, position: at.position, rotation: at.rotation, scale: at.scale };
        write(world, group, &me);
        if at != now {
            let members = members(world);
            shift(world, group, &at, &now, &members, 0);
        }
        tell(world, "filled", group, now.position);
        let mut count = all.len();
        // What is always there comes with it, so that no house ever stands without its door.
        for part in template.groups.iter().map(|p| all[*p]) {
            if one::<Filled>(world, part).is_none() && one::<Group>(world, part).is_some_and(|g| g.on == 1 && g.near <= 0.0 && g.file.0 != 0) {
                count += self.fill(world, part, as_new);
            }
        }
        count
    }

    /// Takes away what a group brought in. Gives what was different from its file.
    fn empty(&mut self, world: &mut World, group: Entity, members: &Members, remembers: bool) -> Option<Memory> {
        let filled = one::<Filled>(world, group)?;
        let remembers = remembers && one::<Group>(world, group).is_some_and(|g| g.keep == 1);
        let none = Vec::new();
        let all = members.get(&group).unwrap_or(&none);
        let file = world.texts.get(filled.file).to_string();
        let template = if remembers { self.files.get(world, &file).ok() } else { None };
        let mut memory = template.map(|t| Memory::of(world, &file, &t, group, &affine(&filled), members));
        for (name, member) in all.iter().filter(|m| world.is_alive(m.1)).copied().collect::<Vec<_>>() {
            let inner = match self.empty(world, member, members, remembers) {
                Some(inner) => Some(inner),
                None => self.forget(member),
            };
            if let (Some(memory), Some(inner)) = (&mut memory, inner.filter(|i| !i.is_blank())) {
                memory.inner.push((world.texts.get(name).to_string(), inner));
            }
            world.despawn(member);
        }
        strip::<Filled>(world, group);
        tell(world, "emptied", group, placed(world, group).position);
        memory
    }

    /// Edits, copies and deaths leave marks that no longer fit.
    fn tidy(&mut self, world: &mut World) {
        let versions = |world: &World| {
            let of = |name: &str| world.table(name).map_or(0, |t| t.version);
            [of(Group::NAME), of(Filled::NAME), world.table(Member::NAME).map_or(0, |t| t.who)]
        };
        if versions(world) == self.tidied {
            return;
        }
        loop {
            let before = versions(world);
            for (e, filled) in all_of::<Filled>(world) {
                // A copy of a group has nothing of its own yet.
                if filled.me != e || one::<Group>(world, e).is_none() {
                    strip::<Filled>(world, e);
                }
            }
            for (e, mut member) in all_of::<Member>(world) {
                if !world.is_alive(member.group) {
                    world.despawn(e);
                } else if one::<Filled>(world, member.group).is_none() {
                    strip::<Member>(world, e);
                } else if member.me != e {
                    // `undo` gave it another number, or it is a copy, which belongs to nobody.
                    let is_copy = one::<Member>(world, member.me).is_some_and(|m| m.name == member.name && m.group == member.group);
                    if is_copy {
                        strip::<Member>(world, e);
                    } else {
                        member.me = e;
                        write(world, e, &member);
                    }
                }
            }
            if versions(world) == before {
                break;
            }
        }
        let gone: Vec<Entity> = self.away.keys().filter(|e| one::<Group>(world, **e).is_none()).copied().collect();
        gone.into_iter().for_each(|e| drop(self.forget(e)));
        self.tidied = versions(world);
    }

    /// Brings in what should be there and takes away what shouldn't. What it does depends only on the world, never on
    /// what it saw before, so that a loaded game goes on exactly as the saved one did.
    fn pass(&mut self, world: &mut World, looks_at_all: bool) {
        self.files.check_again();
        self.tidy(world);
        let mut room = if looks_at_all { usize::MAX } else { MOST_IN_A_TICK };
        // What came in may hold groups that should be there as well.
        for round in 0..DEEPEST {
            if !self.round(world, looks_at_all || round > 0, &mut room) {
                break;
            }
        }
        if std::mem::take(&mut self.has_new_memory) {
            self.bytes = memory::save(&self.away);
        }
    }

    /// True if something came in.
    fn round(&mut self, world: &mut World, looks_at_all: bool, room: &mut usize) -> bool {
        let (ids, groups) = rows::<Group>(world);
        if ids.is_empty() {
            return false;
        }
        let (mut fresh, mut near, mut over, mut far, mut moved) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        {
            let places = Places::new(world);
            let eyes = places.eyes(world);
            let (filled_table, all_filled) = (world.table(Filled::NAME).ok(), rows::<Filled>(world).1);
            for (row, (index, group)) in ids.iter().zip(groups).enumerate() {
                let Some(e) = world.entity(*index) else { continue };
                let is_turn = looks_at_all || row as u64 % PARTS == world.tick % PARTS;
                let filled = filled_table.and_then(|t| t.row_of(*index)).map(|row| all_filled[row]);
                let Some(filled) = filled else {
                    if group.on == 0 || group.file.0 == 0 {
                        continue;
                    }
                    if group.near <= 0.0 {
                        fresh.push(e);
                    } else if is_turn {
                        let part = distance(&eyes, places.of(world, *index).position) / group.near;
                        if part < 1.0 {
                            near.push((part, e));
                        }
                    }
                    continue;
                };
                if group.on == 0 || filled.file != group.file {
                    over.push((e, group.on == 0));
                    continue;
                }
                let now = places.of(world, *index);
                if now != affine(&filled) {
                    moved.push((e, affine(&filled), now));
                }
                if is_turn && group.near > 0.0 && distance(&eyes, now.position) > group.near * 1.15 + 5.0 {
                    far.push((e, group.near));
                }
            }
            if !far.is_empty() {
                // It stays as long as one of its things is near, such as who followed the player out of a house.
                let members = members(world);
                far.retain(|(e, near)| {
                    let all = members.get(e).map_or(&[][..], |m| &m[..]);
                    all.iter().filter(|m| places.get(m.1.index).is_some()).all(|m| distance(&eyes, places.of(world, m.1.index).position) > *near)
                });
            }
        }
        if !(over.is_empty() && far.is_empty() && moved.is_empty()) {
            let members = members(world);
            for (e, from, to) in moved {
                shift(world, e, &from, &to, &members, 0);
            }
            let all = over.into_iter().chain(far.into_iter().map(|f| (f.0, true)));
            for (e, remembers) in all {
                if let Some(memory) = self.empty(world, e, &members, remembers) {
                    self.remember(e, memory);
                }
                // Another file: what it was before doesn't matter.
                if !remembers {
                    self.forget(e);
                    if one::<Group>(world, e).is_some_and(|g| g.on == 1 && g.near <= 0.0 && g.file.0 != 0) {
                        fresh.push(e);
                    }
                }
            }
        }
        let mut any = false;
        for e in fresh {
            any |= self.fill(world, e, false) > 0;
        }
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        for (part, e) in near {
            if *room > 0 || part < 0.5 {
                let count = self.fill(world, e, false);
                *room = room.saturating_sub(count);
                any |= count > 0;
            }
        }
        any
    }

    fn trouble(&mut self, why: String) {
        if self.told.insert(why.clone()) {
            self.troubles.push(why);
        }
    }

    /// Groups that the words of an edit reach into, such as `gate-2` in `set gate-2-door.light.power=0`.
    fn reach(&mut self, world: &mut World, command: &str, as_new: bool) {
        self.files.check_again();
        for word in command.split_whitespace().skip(1) {
            let name = word.split(['.', '=', '+']).next().unwrap_or("");
            if let Some((start, _)) = name.split_once('*').filter(|_| as_new) {
                for _ in 0..DEEPEST {
                    let hit = |e: &Entity| {
                        let name = world.name(*e) + "-";
                        name.starts_with(start) || start.starts_with(&name)
                    };
                    let all: Vec<Entity> = all_of::<Group>(world).into_iter().filter(|g| is_waiting(world, g.0)).map(|g| g.0).filter(hit).collect();
                    if all.into_iter().map(|e| self.fill(world, e, as_new)).sum::<usize>() == 0 {
                        break;
                    }
                }
            }
            for (i, _) in name.match_indices('-') {
                if let Some(e) = world.lookup(&name[..i]).filter(|e| is_waiting(world, *e)) {
                    self.fill(world, e, as_new);
                }
            }
        }
    }
}

impl System for Groups {
    fn name(&self) -> &'static str {
        "groups"
    }

    fn step(&mut self, world: &mut World, _: &Around) {
        self.pass(world, false);
        self.look_ahead(world);
    }

    fn edited(&mut self, world: &mut World) {
        self.pass(world, true);
    }

    fn refresh(&mut self, world: &mut World) -> bool {
        let changed = self.files.changed();
        if changed.is_empty() {
            return false;
        }
        self.files.check_again();
        self.told.clear();
        for file in changed {
            // The old one still knows what is different in each group.
            let new = match self.files.make(world, &file) {
                Ok(new) => new,
                Err(why) => {
                    self.trouble(why);
                    continue;
                }
            };
            let all: Vec<Entity> = all_of::<Filled>(world).into_iter().filter(|f| world.texts.get(f.1.file) == file).map(|f| f.0).collect();
            let mut back = Vec::new();
            for e in all {
                let members = members(world);
                if let Some(memory) = self.empty(world, e, &members, true) {
                    self.remember(e, memory);
                    back.push(e);
                }
            }
            self.files.put(&file, new);
            for e in back {
                self.fill(world, e, false);
            }
        }
        self.pass(world, true);
        true
    }

    fn bring(&mut self, world: &mut World, command: &str, is_first: bool) {
        self.reach(world, command, is_first);
    }

    fn save(&self) -> Vec<u8> {
        self.bytes.clone()
    }

    fn load(&mut self, _: &World, bytes: &[u8]) -> Result<()> {
        self.away = memory::load(bytes)?;
        self.bytes = bytes.to_vec();
        self.tidied = [0; 3];
        self.announced.clear();
        Ok(())
    }

    fn troubles(&mut self, _: &World) -> Vec<String> {
        std::mem::take(&mut self.troubles)
    }

    fn commands(&self) -> &'static [(&'static str, &'static str)] {
        &[("pack", "pack FILE.aero NAME.. - writes things into a file that `group` brings in again anywhere. The first one's place is its middle")]
    }

    fn command(&mut self, world: &World, verb: &str, args: &[String], _: &Pool) -> Option<Result<Said>> {
        (verb == "pack").then(|| pack::pack(world, self.files.folder(), args).map(Said::Words))
    }
}

/// A group whose things aren't there, but could be.
fn is_waiting(world: &World, e: Entity) -> bool {
    one::<Group>(world, e).is_some_and(|g| g.on == 1 && g.file.0 != 0) && one::<Filled>(world, e).is_none()
}

fn one<T: Component>(world: &World, e: Entity) -> Option<T> {
    if !world.is_alive(e) {
        return None;
    }
    aero_script::row_of::<T>(world, e.index).copied()
}

fn all_of<T: Component>(world: &World) -> Vec<(Entity, T)> {
    let (ids, all) = rows::<T>(world);
    ids.iter().zip(all).filter_map(|(i, t)| Some((world.entity(*i)?, *t))).collect()
}

/// Adds the component if it isn't there.
fn write<T: Component>(world: &mut World, e: Entity, value: &T) {
    let Ok(number) = world.table_number(T::NAME) else { return };
    if world.add(e, number).is_err() {
        return;
    }
    let table = &mut world.tables_mut()[number];
    let (stride, row) = (table.stride(), table.row_of(e.index));
    let Some(row) = row.filter(|_| stride * 4 == std::mem::size_of::<T>()) else { return };
    // Sound because a component is only whole words, with no gaps.
    let words = unsafe { std::slice::from_raw_parts(value as *const T as *const u32, stride) };
    table.words_mut()[row * stride..][..stride].copy_from_slice(words);
}

fn strip<T: Component>(world: &mut World, e: Entity) {
    if let Ok(number) = world.table_number(T::NAME) {
        world.remove(e, number);
    }
}

fn affine(filled: &Filled) -> Affine {
    Affine { position: filled.position, rotation: filled.rotation, scale: filled.scale }
}

/// Finds places without looking for the table each time.
struct Places<'a> {
    table: Option<&'a aero_world::Table>,
    all: &'a [Place],
}

impl<'a> Places<'a> {
    fn new(world: &'a World) -> Places<'a> {
        Places { table: world.table(Place::NAME).ok(), all: rows::<Place>(world).1 }
    }

    fn get(&self, index: u32) -> Option<&Place> {
        self.all.get(self.table?.row_of(index)?)
    }

    /// With all its parents. The middle of the world for what has no place.
    fn of(&self, world: &World, index: u32) -> Affine {
        let Some(place) = self.get(index) else { return Affine::IDENTITY };
        let (mut at, mut parent) = (place.affine(), place.parent);
        for _ in 0..64 {
            if parent.is_none() || !world.is_alive(parent) {
                break;
            }
            let Some(above) = self.get(parent.index) else { break };
            at = above.affine().child(&at);
            parent = above.parent;
        }
        at
    }

    /// Whoever could see that something is missing.
    fn eyes(&self, world: &World) -> Vec<Vec3> {
        let all = rows::<Controls>(world).0.iter().chain(rows::<Camera>(world).0);
        all.filter(|i| self.get(**i).is_some()).map(|i| self.of(world, *i).position).collect()
    }
}

fn placed(world: &World, e: Entity) -> Affine {
    Places::new(world).of(world, e.index)
}

/// Without anybody who looks, the middle of the world counts.
fn distance(eyes: &[Vec3], to: Vec3) -> f32 {
    if eyes.is_empty() {
        return to.length();
    }
    eyes.iter().map(|e| e.distance(to)).fold(f32::MAX, f32::min)
}

fn members(world: &World) -> Members {
    let mut out = Members::new();
    for (e, member) in all_of::<Member>(world) {
        if member.me == e {
            out.entry(member.group).or_default().push((member.name, e));
        }
    }
    out
}

/// Moves what a group brought in along with it.
fn shift(world: &mut World, group: Entity, from: &Affine, to: &Affine, members: &Members, depth: usize) {
    if let Some(mut filled) = one::<Filled>(world, group) {
        (filled.position, filled.rotation, filled.scale) = (to.position, to.rotation, to.scale);
        write(world, group, &filled);
    }
    if depth > DEEPEST || from.scale.x * from.scale.y * from.scale.z == 0.0 {
        return;
    }
    for (_, member) in members.get(&group).map_or(&[][..], |m| &m[..]) {
        if let Some(mut place) = one::<Place>(world, *member).filter(|p| p.parent.is_none()) {
            let inside = Affine {
                position: from.inverse_point(place.position),
                rotation: from.rotation.conjugate() * place.rotation,
                scale: Vec3::new(place.scale.x / from.scale.x, place.scale.y / from.scale.y, place.scale.z / from.scale.z),
            };
            let now = to.child(&inside);
            (place.position, place.rotation, place.scale) = (now.position, now.rotation.normalize(), now.scale);
            write(world, *member, &place);
        }
        if let Some(inner) = one::<Filled>(world, *member) {
            shift(world, *member, &affine(&inner), &placed(world, *member), members, depth + 1);
        }
    }
}

fn tell(world: &mut World, what: &str, group: Entity, at: Vec3) {
    let kind = world.texts.put(what);
    world.events.send(Event { kind, source: group, target: Entity::NONE, value: 0.0, at });
}

/// The text as it is in this world, for rows that are written directly.
fn number(texts: &mut Texts, text: &str) -> u32 {
    texts.put(text).0
}

