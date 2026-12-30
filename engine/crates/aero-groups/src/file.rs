//! A file of commands, run once in a world of its own. Its things are then copied as often as needed.
use crate::{all_of, number, one, Groups, Result, Soon};
use aero_live::{Desk, Engine, Reply};
use aero_math::{Affine, Vec3};
use aero_script::{Body, Component, Filled, Group, Member, Model, Place};
use aero_world::{Entity, Kind, Schema, World};
use aero_jobs::Early;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// Marks a field that points to a thing of the same file.
const HERE: u32 = u32::MAX;
/// Marks a text that is the name of a thing of the same file.
const NAME: u32 = 1 << 31;

type Stamp = Option<(SystemTime, u64)>;

/// Where in a row the fields are that another world needs in another way.
#[derive(Default)]
struct Spots {
    entities: Vec<usize>,
    texts: Vec<usize>,
    /// Texts that name an entity.
    names: Vec<usize>,
}

pub struct Part {
    pub name: String,
    /// The part that is a group and brought this in. The file changed something in it, so it had to be there.
    pub owner: Option<usize>,
    /// The number of the table, and where its row begins in `words`.
    rows: Vec<(usize, usize)>,
}

pub struct Template {
    pub parts: Vec<Part>,
    /// Those that are groups themselves.
    pub groups: Vec<usize>,
    own: BTreeMap<String, usize>,
    /// Those whose names are in a text.
    named: Vec<usize>,
    words: Vec<u32>,
    texts: Vec<String>,
    spots: Vec<Spots>,
    files: Vec<(String, Stamp)>,
}

/// What turns the numbers of a template into those of a world.
pub struct Here<'a> {
    pub all: &'a [Entity],
    texts: Vec<u32>,
    names: BTreeMap<u32, u32>,
    at: Affine,
}

impl Template {
    fn of(world: &World, files: Vec<(String, Stamp)>) -> Template {
        let owner_of = |e: Entity| one::<Member>(world, e).map(|m| m.group);
        // Whoever brought others in comes before them.
        let mut order: Vec<Entity> = world.entities().filter(|e| owner_of(*e).is_none()).collect();
        let mut next = 0;
        let inner = crate::members(world);
        while next < order.len() {
            order.extend(inner.get(&order[next]).map_or(&[][..], |m| &m[..]).iter().map(|m| m.1));
            next += 1;
        }
        let numbers: BTreeMap<Entity, usize> = order.iter().enumerate().map(|(i, e)| (*e, i)).collect();
        let mut out = Template {
            parts: Vec::new(),
            groups: Vec::new(),
            own: BTreeMap::new(),
            named: Vec::new(),
            words: Vec::new(),
            texts: world.texts.all().to_vec(),
            spots: world.tables().iter().map(|t| spots(t.schema())).collect(),
            files,
        };
        for (i, e) in order.iter().enumerate() {
            let member = one::<Member>(world, *e);
            let name = member.map_or_else(|| world.name(*e), |m| world.texts.get(m.name).to_string());
            if member.is_none() {
                out.own.insert(name.clone(), i);
            }
            if one::<Group>(world, *e).is_some() {
                out.groups.push(i);
            }
            let mut rows = Vec::new();
            for (number, table) in world.tables().iter().enumerate() {
                let (Some(row), stride) = (table.row_of(e.index), table.stride()) else { continue };
                let start = out.words.len();
                rows.push((number, start));
                out.words.extend_from_slice(&table.words()[row * stride..][..stride]);
                let (spots, words) = (&out.spots[number], &mut out.words[start..]);
                for at in &spots.entities {
                    let to = Entity { index: words[*at], generation: words[at + 1] };
                    (words[*at], words[at + 1]) = numbers.get(&to).map_or((0, 0), |n| (*n as u32, HERE));
                }
                for at in &spots.names {
                    let text = world.texts.get(aero_world::Text(words[*at]));
                    if let Some(part) = world.lookup(text).and_then(|e| numbers.get(&e)) {
                        words[*at] = *part as u32 | NAME;
                        out.named.push(*part);
                    }
                }
            }
            out.parts.push(Part { name, owner: member.and_then(|m| numbers.get(&m.group).copied()), rows });
        }
        out.named.sort_unstable();
        out.named.dedup();
        out
    }

    fn part_row<T: Component>(&self, world: &World, part: usize) -> Option<T> {
        let (number, start) = self.parts[part].rows.iter().copied().find(|r| world.tables()[r.0].schema().name == T::NAME)?;
        has::<T>(&self.words[start..start + world.tables()[number].stride()])
    }

    fn text(&self, number: u32) -> &str {
        if number == 0 { "" } else { &self.texts[number as usize - 1] }
    }

    /// The models in it, and which bodies they have, for a group of this size.
    pub fn soon(&self, world: &World, scale: Vec3) -> Vec<Soon> {
        let one = |part: usize| {
            let model = self.part_row::<Model>(world, part)?;
            let place = self.part_row::<Place>(world, part);
            let body = self.part_row::<Body>(world, part).zip(place).filter(|(_, p)| p.parent.is_none()).map(|(b, p)| (b, scale * p.scale));
            Some(Soon { model: self.text(model.shape.0).to_string(), body })
        };
        (0..self.parts.len()).filter_map(one).filter(|s| !s.model.is_empty()).collect()
    }

    /// Files of the groups in here that come with it, with their sizes.
    pub fn always(&self, world: &World) -> Vec<(String, Vec3)> {
        let one = |part: &usize| {
            let group = self.part_row::<Group>(world, *part).filter(|g| g.on == 1 && g.near <= 0.0 && g.file.0 != 0)?;
            let scale = self.part_row::<Place>(world, *part).map_or(Vec3::ONE, |p| p.scale);
            Some((self.text(group.file.0).to_string(), scale))
        };
        self.groups.iter().filter_map(one).collect()
    }

    /// The part with this name that the file itself made.
    pub fn find(&self, name: &str) -> Option<usize> {
        self.own.get(name).copied()
    }

    pub fn here<'a>(&self, world: &mut World, all: &'a [Entity], at: &Affine) -> Here<'a> {
        let texts = self.texts.iter().map(|t| number(&mut world.texts, t)).collect();
        let mut names = BTreeMap::new();
        for part in &self.named {
            if !world.is_alive(all[*part]) {
                continue;
            }
            let name = world.name(all[*part]);
            names.insert(*part as u32, number(&mut world.texts, &name));
        }
        Here { all, texts, names, at: *at }
    }

    pub fn rows(&self, part: usize) -> &[(usize, usize)] {
        &self.parts[part].rows
    }

    /// The row as it is in the world right after it was brought in.
    pub fn row(&self, schema: &Schema, (table, start): (usize, usize), here: &Here, out: &mut Vec<u32>) {
        let stride = schema.size() / 4;
        out.clear();
        out.extend_from_slice(&self.words[start..start + stride]);
        // Before the others, since a parent decides whether it is baked.
        let is_top = schema.name == Place::NAME && has::<Place>(out).is_some_and(|p| p.parent.is_none());
        let spots = &self.spots[table];
        for at in &spots.entities {
            if out[at + 1] == HERE {
                let to = here.all[out[*at] as usize];
                (out[*at], out[at + 1]) = (to.index, to.generation);
            }
        }
        for at in &spots.names {
            if out[*at] & NAME != 0 {
                out[*at] = here.names.get(&(out[*at] & !NAME)).copied().unwrap_or(0);
            } else if out[*at] > 0 {
                out[*at] = here.texts[out[*at] as usize - 1];
            }
        }
        for at in &spots.texts {
            if out[*at] > 0 {
                out[*at] = here.texts[out[*at] as usize - 1];
            }
        }
        if is_top {
            if let Some(mut place) = has::<Place>(out) {
                let now = here.at.child(&place.affine());
                (place.position, place.rotation, place.scale) = (now.position, now.rotation, now.scale);
                put(out, &place);
            }
        } else if schema.name == Filled::NAME {
            if let Some(mut filled) = has::<Filled>(out) {
                let now = here.at.child(&crate::affine(&filled));
                (filled.position, filled.rotation, filled.scale) = (now.position, now.rotation, now.scale);
                put(out, &filled);
            }
        }
    }

    /// Copies everything into the world. `knows_more` tells of groups in here whose own memory says what is in them.
    pub fn put(&self, world: &mut World, group: Entity, at: &Affine, knows_more: &dyn Fn(&str) -> bool) -> Vec<Entity> {
        let mut all: Vec<Entity> = Vec::with_capacity(self.parts.len());
        let waits: Vec<bool> = self.parts.iter().map(|p| p.owner.is_none() && knows_more(&p.name)).collect();
        for part in &self.parts {
            if part.owner.is_some_and(|o| waits[o] || all[o].is_none()) {
                all.push(Entity::NONE);
                continue;
            }
            let above = world.name(part.owner.map_or(group, |o| all[o]));
            let above = if above.starts_with('#') { "group" } else { above.as_str() };
            let name = (!part.name.starts_with('#')).then(|| format!("{above}-{}", part.name));
            all.push(world.spawn(name.as_deref()));
        }
        let here = self.here(world, &all, at);
        let mut row = Vec::new();
        for (i, part) in self.parts.iter().enumerate().filter(|p| !all[p.0].is_none()) {
            for (number, start) in &part.rows {
                let schema = world.tables()[*number].schema();
                if waits[i] && schema.name == Filled::NAME {
                    continue;
                }
                self.row(schema, (*number, *start), &here, &mut row);
                if world.add(all[i], *number).is_ok() {
                    let table = &mut world.tables_mut()[*number];
                    let at = table.row_of(all[i].index).unwrap_or(0) * row.len();
                    table.words_mut()[at..at + row.len()].copy_from_slice(&row);
                }
            }
            if part.owner.is_none() {
                let name = world.texts.put(&part.name);
                crate::write(world, all[i], &Member { group, me: all[i], name });
            }
        }
        all
    }
}

fn spots(schema: &Schema) -> Spots {
    let mut out = Spots::default();
    for field in &schema.fields {
        let at = field.offset as usize / 4;
        match field.kind {
            Kind::Entity => out.entities.push(at),
            Kind::Text if schema.name == Model::NAME && field.name == "material" => out.names.push(at),
            Kind::Text => out.texts.push(at),
            _ => {}
        }
    }
    out
}

fn has<T: Component>(words: &[u32]) -> Option<T> {
    // Sound because components are only whole words of any value.
    (words.len() * 4 == std::mem::size_of::<T>()).then(|| unsafe { std::ptr::read_unaligned(words.as_ptr() as *const T) })
}

fn put<T: Component>(words: &mut [u32], value: &T) {
    if words.len() * 4 == std::mem::size_of::<T>() {
        // As above.
        unsafe { std::ptr::write_unaligned(words.as_mut_ptr() as *mut T, *value) };
    }
}

/// Files that another thread read, those that were asked for together with them, and with which components.
type Done = Arc<Mutex<Vec<(u32, String, Vec<(String, Template)>)>>>;

#[derive(Default)]
struct Ahead {
    thread: Option<Early>,
    /// Goes up when the components change.
    round: u32,
    asked: BTreeSet<String>,
    told: BTreeSet<String>,
    done: Done,
}

#[derive(Default)]
pub struct Files {
    early: Ahead,
    folder: PathBuf,
    known: BTreeMap<String, Rc<Template>>,
    /// Files that couldn't be read, as they were then.
    broken: BTreeMap<String, Stamp>,
    /// Those that are being read, to notice circles.
    busy: Vec<String>,
    schemas: Vec<Schema>,
    /// The components are those of the last look.
    is_checked: bool,
    looked: Option<Instant>,
}

impl Files {
    pub fn new(folder: PathBuf) -> Files {
        Files { folder, ..Files::default() }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Before each round of work, since scripts may bring other components at any time.
    pub fn check_again(&mut self) {
        self.is_checked = false;
    }

    fn check(&mut self, world: &World) {
        if std::mem::replace(&mut self.is_checked, true) {
            return;
        }
        let tables = world.tables();
        if self.schemas.len() != tables.len() || self.schemas.iter().zip(tables).any(|(s, t)| s != t.schema()) {
            self.schemas = tables.iter().map(|t| t.schema().clone()).collect();
            self.known.clear();
            self.broken.clear();
            self.early.round += 1;
            self.early.told.clear();
        }
    }

    /// The reason why it can't be used is given once.
    pub fn get(&mut self, world: &World, file: &str) -> std::result::Result<Rc<Template>, Option<String>> {
        self.check(world);
        if let Some(known) = self.known.get(file) {
            return Ok(known.clone());
        }
        if self.broken.contains_key(file) {
            return Err(None);
        }
        let made = self.make(world, file).map_err(Some)?;
        self.known.insert(file.into(), made.clone());
        Ok(made)
    }

    pub fn known(&self, file: &str) -> Option<Rc<Template>> {
        self.known.get(file).cloned()
    }

    /// Has another thread read a file, and those in it. True once nothing is left to do. Mistakes are for `get` to tell.
    pub fn reads_early(&mut self, world: &World, file: &str) -> bool {
        self.check(world);
        let done = std::mem::take(&mut *self.early.done.lock().unwrap_or_else(|e| e.into_inner()));
        for (round, asked, templates) in done {
            self.early.asked.remove(&asked);
            // Components may be others by now.
            if round == self.early.round {
                for (name, template) in templates {
                    self.known.entry(name).or_insert_with(|| Rc::new(template));
                }
            }
        }
        if self.known.contains_key(file) || self.broken.contains_key(file) {
            return true;
        }
        if !self.early.told.insert(file.into()) {
            // It was asked for once. If it isn't known then, something is wrong with it.
            return !self.early.asked.contains(file);
        }
        self.early.asked.insert(file.into());
        let (folder, schemas, own) = (self.folder.clone(), self.schemas.clone(), file.to_string());
        let (done, round) = (self.early.done.clone(), self.early.round);
        self.early.thread.get_or_insert_with(Early::new).ask(move || {
            let mut world = World::new();
            let is_whole = schemas.into_iter().all(|s| world.define(s).is_ok());
            let mut files = Files::new(folder);
            if is_whole {
                // With those that come along.
                let mut left = vec![own.clone()];
                while let Some(name) = left.pop().filter(|_| files.known.len() < 100) {
                    if let Ok(made) = files.get(&world, &name) {
                        left.extend(made.always(&world).into_iter().map(|a| a.0).filter(|a| !files.known.contains_key(a)));
                    }
                }
            }
            let all = files.known.into_iter().filter_map(|(name, t)| Some((name, Rc::try_unwrap(t).ok()?))).collect();
            done.lock().unwrap_or_else(|e| e.into_inner()).push((round, own, all));
        });
        false
    }

    pub fn put(&mut self, file: &str, template: Rc<Template>) {
        self.known.insert(file.into(), template);
    }

    /// Reads the file anew. If that fails, what was known stays in use.
    pub fn make(&mut self, world: &World, file: &str) -> Result<Rc<Template>> {
        self.check(world);
        let stamp = self.stamp(file);
        let made = self.run(world, file, stamp);
        if made.is_err() && self.busy.is_empty() {
            self.broken.insert(file.into(), stamp);
        } else {
            self.broken.remove(file);
        }
        made.map(Rc::new).map_err(|why| if why.starts_with(file) { why } else { format!("{file}: {why}") })
    }

    fn run(&mut self, world: &World, file: &str, stamp: Stamp) -> Result<Template> {
        if self.busy.iter().any(|b| b == file) {
            return Err("it brings in itself".into());
        }
        let text = std::fs::read_to_string(self.path(file)?).map_err(|e| {
            // The system's own words are different on each one, and in the language of the computer.
            if e.kind() == std::io::ErrorKind::NotFound { "there is no such file".into() } else { e.to_string() }
        })?;
        let mut own = World::new();
        for table in world.tables() {
            own.define(table.schema().clone())?;
        }
        self.busy.push(file.into());
        let mut groups = Groups::new("");
        std::mem::swap(&mut groups.files, self);
        let mut draft = Draft { world: own, groups };
        let done = Desk::new().startup(&mut draft, &text);
        let Draft { world: own, mut groups } = draft;
        std::mem::swap(&mut groups.files, self);
        self.busy.pop();
        done?;
        if let Some(why) = groups.troubles.pop() {
            return Err(why);
        }
        let mut files = vec![(file.to_string(), stamp)];
        for (_, filled) in all_of::<Filled>(&own) {
            if let Some(inner) = self.known.get(own.texts.get(filled.file)) {
                files.extend(inner.files.iter().cloned());
            }
        }
        files.sort();
        files.dedup();
        Ok(Template::of(&own, files))
    }

    fn path(&self, file: &str) -> Result<PathBuf> {
        let path = Path::new(file);
        if path.components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
            return Err("it has to be a file in the game's folder".into());
        }
        Ok(self.folder.join(path))
    }

    fn stamp(&self, file: &str) -> Stamp {
        let data = std::fs::metadata(self.path(file).ok()?).ok()?;
        Some((data.modified().ok()?, data.len()))
    }

    /// The files that are different since they were read, or that a changed one is part of.
    pub fn changed(&mut self) -> Vec<String> {
        if self.looked.is_some_and(|l| l.elapsed() < Duration::from_millis(200)) {
            return Vec::new();
        }
        self.looked = Some(Instant::now());
        let known = self.known.iter().filter(|k| !self.broken.contains_key(k.0) && k.1.files.iter().any(|f| self.stamp(&f.0) != f.1));
        let fixed = self.broken.iter().filter(|b| self.stamp(b.0) != *b.1);
        let out = known.map(|k| k.0.clone()).chain(fixed.map(|b| b.0.clone())).collect();
        self.broken = std::mem::take(&mut self.broken).into_iter().filter(|b| self.stamp(&b.0) == b.1).collect();
        out
    }
}

/// The world that a file builds.
struct Draft {
    world: World,
    groups: Groups,
}

impl Engine for Draft {
    fn world(&mut self) -> &mut World {
        &mut self.world
    }
    fn bring(&mut self, command: &str) {
        self.groups.reach(&mut self.world, command, true);
    }
    fn simulate(&mut self, _: World, _: u32) -> Result<World> {
        Err("a group's file has no time".into())
    }
    fn command(&mut self, _: &str, _: &str, _: &[String]) -> Option<Reply> {
        Some(Reply::Now(Err("a group's file can only have add, set, del, copy and rename".into())))
    }
    fn commands(&self) -> Vec<(&'static str, bool, &'static str)> {
        Vec::new()
    }
}
