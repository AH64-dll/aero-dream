//! Saved games on the disk: a short description, a check for damage, and the game itself, packed. One older game
//! of the same name stays beside it. Also what the components `save` and `lasting` ask for.
use crate::{Folder, Game, Result};
use aero_codec::{hash64, lz_compress, lz_decompress};
use aero_script::{rows, Lasting, Save};
use aero_world::bytes::{put_text, put_words, Reader};
use aero_world::{Entity, Value, World};
use std::thread::JoinHandle;

const MAGIC: u32 = u32::from_le_bytes(*b"AGSV");
/// Of an unpacked game. A damaged length must not fill the memory.
const MOST: usize = 1 << 30;
const LASTING: &str = "lasting.save";

/// What a menu shows about a saved game.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct About {
    pub title: String,
    pub tick: u64,
    /// Seconds since 1970.
    pub when: u64,
}

impl About {
    fn new(title: &str, tick: u64) -> About {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        About { title: title.into(), tick, when: now.map_or(0, |d| d.as_secs()) }
    }

    fn played(&self) -> f32 {
        self.tick as f32 / crate::game::TICKS_PER_SECOND as f32
    }
}

pub(crate) fn pack(about: &About, game: &[u8]) -> Vec<u8> {
    let mut head = Vec::new();
    put_words(&mut head, &[about.tick as u32, (about.tick >> 32) as u32, about.when as u32, (about.when >> 32) as u32]);
    put_text(&mut head, &about.title);
    let hash = hash64(&head);
    let mut out = Vec::new();
    put_words(&mut out, &[MAGIC, 1, head.len() as u32, hash as u32, (hash >> 32) as u32]);
    out.extend_from_slice(&head);
    out.extend_from_slice(&lz_compress(game));
    out
}

fn about<'a>(r: &mut Reader<'a>) -> Result<About> {
    if r.u32()? != MAGIC {
        return Err("this isn't a saved game".into());
    }
    match r.u32()? {
        1 => {}
        n => return Err(format!("it was saved by a newer engine (form {n})")),
    }
    let length = r.u32()? as usize;
    let hash = r.u64()?;
    let head = r.take(length)?;
    if hash64(head) != hash {
        return Err("the file is damaged".into());
    }
    let mut r = Reader::new(head);
    Ok(About { tick: r.u64()?, when: r.u64()?, title: r.text()? })
}

pub(crate) fn unpack(file: &[u8]) -> Result<(About, Vec<u8>)> {
    // Files from before there was a description.
    if file.starts_with(b"AGAM") {
        return Ok((About::default(), file.to_vec()));
    }
    let mut r = Reader::new(file);
    let about = about(&mut r)?;
    let game = lz_decompress(r.rest(), MOST).map_err(|_| "the file is damaged")?;
    Ok((about, game))
}

impl Folder {
    /// The one before stays as NAME.save.old until the next.
    fn put_game(&self, slot: &str, about: &About, game: &[u8]) -> Result<usize> {
        let name = format!("{slot}.save");
        let bytes = pack(about, game);
        let path = self.file(&name)?;
        if path.exists() {
            // A second name for it, so that at no moment there is no game at all.
            let old = self.file(&format!("{name}.old"))?;
            let _ = std::fs::remove_file(&old);
            let _ = std::fs::hard_link(&path, &old).or_else(|_| std::fs::copy(&path, &old).map(|_| ()));
        }
        self.write(&name, &bytes)?;
        Ok(bytes.len())
    }

    /// If the file is damaged, the one before it, with a word about that.
    fn get_game(&self, slot: &str) -> Result<(Vec<u8>, String)> {
        let name = format!("{slot}.save");
        let old = format!("{name}.old");
        let has_old = self.file(&old)?.exists();
        let first = self.read(&name).and_then(|b| unpack(&b));
        match first {
            Ok((_, game)) => Ok((game, String::new())),
            Err(why) if has_old => {
                let (_, game) = self.read(&old).and_then(|b| unpack(&b)).map_err(|_| format!("{slot}: {why}"))?;
                Ok((game, format!("{slot} can't be read ({why}). This is the one saved before it")))
            }
            Err(why) if why.starts_with("no '") => Err(why),
            Err(why) => Err(format!("{slot}: {why}")),
        }
    }

    /// Reads only the beginning of the file.
    fn about(&self, slot: &str) -> Option<About> {
        use std::io::Read;
        let mut start = Vec::new();
        let file = std::fs::File::open(self.file(&format!("{slot}.save")).ok()?).ok()?;
        file.take(4096).read_to_end(&mut start).ok()?;
        if start.starts_with(b"AGAM") {
            return Some(About::default());
        }
        about(&mut Reader::new(&start)).ok()
    }

    /// All of them, the newest first.
    fn games(&self) -> Vec<(String, About)> {
        let files = std::fs::read_dir(self.path()).into_iter().flatten().flatten();
        let names = files.filter_map(|f| f.file_name().to_string_lossy().strip_suffix(".save").map(str::to_string));
        let mut all: Vec<_> = names.filter(|n| n != "last" && n != "lasting").filter_map(|n| Some((self.about(&n)?, n))).map(|(a, n)| (n, a)).collect();
        all.sort_by(|a, b| b.1.when.cmp(&a.1.when).then(a.0.cmp(&b.0)));
        all
    }
}

#[cfg(unix)]
unsafe extern "C" {
    fn localtime_r(seconds: *const i64, out: *mut [i64; 8]) -> *mut [i64; 8];
}
#[cfg(windows)]
unsafe extern "C" {
    fn _localtime64_s(out: *mut [i64; 8], seconds: *const i64) -> i32;
}

/// Fills `out` with a `struct tm`, which begins with the same six numbers of 32 bits everywhere.
fn local(seconds: i64, out: &mut [i64; 8]) -> bool {
    // SAFETY: `struct tm` has 56 bytes on 64-bit Linux and 36 on Windows, and both pointers are good for the whole call.
    #[cfg(unix)]
    return !unsafe { localtime_r(&seconds, out) }.is_null();
    #[cfg(windows)]
    return unsafe { _localtime64_s(out, &seconds) } == 0;
}

/// Such as 2026-12-26 04:20, where the computer stands.
fn day(seconds: u64) -> String {
    let mut out = [0i64; 8];
    if seconds == 0 || !local(seconds as i64, &mut out) {
        return String::new();
    }
    let part = |i: usize| (out[i / 2] >> (32 * (i % 2))) as i32;
    format!("{:04}-{:02}-{:02} {:02}:{:02}", part(5) + 1900, part(4) + 1, part(3), part(2), part(1))
}

struct Slot {
    entity: Entity,
    write: u32,
    read: u32,
    /// The tick in which it was saved last, or first seen.
    saved: u64,
}

/// What the game knows about its `save` and `lasting` entities.
#[derive(Default)]
pub(crate) struct Slots {
    known: Vec<Slot>,
    lasting: Vec<Entity>,
    /// What the file holds, as a world of only those entities.
    kept: Option<World>,
    hash: u64,
    looked: u64,
    writer: Option<JoinHandle<Result<()>>>,
}

impl Slots {
    fn wait(&mut self) -> Result<()> {
        self.writer.take().map_or(Ok(()), |w| w.join().unwrap_or_else(|_| Err("saving failed".into())))
    }

    fn write(&mut self, work: impl FnOnce() -> Result<()> + Send + 'static) -> Result<()> {
        let before = self.wait();
        self.writer = Some(std::thread::spawn(work));
        before
    }
}

impl Drop for Slots {
    fn drop(&mut self) {
        let _ = self.wait();
    }
}

fn put_row(world: &mut World, entity: Entity, change: impl FnOnce(&mut Save)) {
    let Some(row) = aero_script::row_of::<Save>(world, entity.index) else { return };
    let mut row = *row;
    change(&mut row);
    let values = [("is_there", Value::U32(row.is_there)), ("played", Value::F32(row.played)), ("when", Value::Text(row.when)), ("title", Value::Text(row.title))];
    for (field, value) in values {
        let _ = world.set(entity, "save", field, &value);
    }
}

/// Copies what has the same name and kind. What an entity points at may not be there any more.
fn copy_values(from: &World, source: Entity, to: &mut World, target: Entity) {
    for table in from.tables() {
        let name = &table.schema().name;
        if table.row_of(source.index).is_none() {
            continue;
        }
        let Ok(number) = to.table_number(name) else { continue };
        if to.tables()[number].row_of(target.index).is_none() && to.add(target, number).is_err() {
            continue;
        }
        for field in &table.schema().fields {
            let Ok(value) = from.get(source, name, &field.name) else { continue };
            let value = match value {
                Value::Text(t) => Value::Text(to.texts.put(from.texts.get(t))),
                Value::Entity(_) => continue,
                value => value,
            };
            let _ = to.set(target, name, &field.name, &value);
        }
    }
}

fn lasting_hash(world: &World, all: &[Entity]) -> u64 {
    let mut hash = all.len() as u64;
    for table in world.tables() {
        for (i, e) in all.iter().enumerate() {
            let Some(row) = table.row_of(e.index) else { continue };
            let stride = table.stride();
            for word in &table.words()[row * stride..][..stride] {
                hash = (hash ^ *word as u64 ^ ((i as u64) << 32)).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(23);
            }
            hash = hash.wrapping_add(1);
        }
    }
    hash
}

impl Game {
    /// After each real tick. Trials and replays don't come here, so they write no files.
    pub(crate) fn work_slots(&mut self) {
        self.work_lasting();
        if rows::<Save>(&self.world).1.is_empty() {
            return;
        }
        let (ids, all) = rows::<Save>(&self.world);
        let all: Vec<(Entity, Save)> = ids.iter().zip(all).filter_map(|(i, s)| Some((self.world.entity(*i)?, *s))).collect();
        self.slots.known.retain(|k| all.iter().any(|a| a.0 == k.entity));
        let mut reads = None;
        for (entity, save) in all {
            let slot = match self.world.texts.get(save.slot) {
                "" => self.world.name(entity),
                name => name.to_string(),
            };
            let tick = self.world.tick;
            let Some(known) = self.slots.known.iter_mut().find(|k| k.entity == entity) else {
                self.slots.known.push(Slot { entity, write: save.write, read: save.read, saved: tick });
                let about = self.folder.about(&slot);
                self.show_slot(entity, about.as_ref());
                continue;
            };
            let is_time = save.every > 0.0 && (tick - known.saved.min(tick)) as f32 >= save.every * 60.0;
            let writes = known.write != save.write || is_time;
            let reads_it = known.read != save.read;
            (known.write, known.read) = (save.write, save.read);
            if writes {
                known.saved = tick;
                let about = About::new(self.world.texts.get(save.title), tick);
                self.show_slot(entity, Some(&about));
                if let Err(why) = self.write_slot(&slot, about) {
                    self.log.push(format!("ERROR {why}"));
                }
            } else if reads_it {
                reads = Some(slot);
            }
        }
        // Only one can win, and nothing else may touch the world that it brings.
        if let Some(slot) = reads {
            if let Err(why) = self.read_slot(&slot, true) {
                self.log.push(format!("ERROR {why}"));
            }
        }
    }

    fn show_slot(&mut self, entity: Entity, about: Option<&About>) {
        let when = self.world.texts.put(&about.map_or(String::new(), |a| day(a.when)));
        let title = about.filter(|a| !a.title.is_empty()).map(|a| self.world.texts.put(&a.title));
        let before = aero_script::row_of::<Save>(&self.world, entity.index).copied();
        put_row(&mut self.world, entity, |row| {
            row.is_there = about.is_some() as u32;
            row.played = about.map_or(0.0, About::played);
            row.when = when;
            row.title = title.unwrap_or(row.title);
        });
        if before != aero_script::row_of::<Save>(&self.world, entity.index).copied() {
            self.stop_recording("a saved game was looked at or written");
        }
    }

    /// The game doesn't wait for the disk.
    fn write_slot(&mut self, slot: &str, about: About) -> Result<()> {
        self.folder.file(slot)?;
        let (game, folder, slot) = (self.save(), self.folder.clone(), slot.to_string());
        self.slots.write(move || folder.put_game(&slot, &about, &game).map(|_| ()))
    }

    fn read_slot(&mut self, slot: &str, goes_on: bool) -> Result<String> {
        self.slots.wait()?;
        let (game, note) = self.folder.get_game(slot)?;
        self.stop_recording("another game was loaded");
        self.load(&game)?;
        self.settle();
        self.systems.iter_mut().for_each(|s| s.resume());
        if !note.is_empty() {
            self.log.push(format!("WARNING {note}"));
        }
        // The rows of the loaded world are older than the files.
        if goes_on {
            self.work_slots();
        }
        Ok(if note.is_empty() { format!("tick {}", self.world.tick) } else { format!("tick {}. {note}", self.world.tick) })
    }

    pub(crate) fn save_as(&mut self, name: Option<&str>) -> Result<String> {
        self.slots.wait()?;
        let name = name.ok_or("write: save NAME")?;
        let about = About::new("", self.world.tick);
        let size = self.folder.put_game(name, &about, &self.save())?;
        Ok(format!("{} KB", size.div_ceil(1024)))
    }

    pub(crate) fn load_from(&mut self, name: Option<&str>) -> Result<String> {
        let Some(name) = name else {
            self.slots.wait()?;
            let all: Vec<String> = self.folder.games().iter().take(20).map(|(name, a)| {
                format!("{name} {} played {:.0}s {}", day(a.when), a.played(), a.title).trim_end().to_string()
            }).collect();
            return Err(if all.is_empty() { "nothing is saved yet".into() } else { format!("write: load NAME. There are:\n{}", all.join("\n")) });
        };
        self.read_slot(name, false)
    }

    /// The world is another one: everything is looked at as if for the first time.
    pub(crate) fn forget_slots(&mut self) {
        self.slots.known.clear();
        self.slots.lasting.clear();
        self.slots.kept = None;
    }

    fn work_lasting(&mut self) {
        if rows::<Lasting>(&self.world).1.is_empty() {
            return;
        }
        let (ids, all) = rows::<Lasting>(&self.world);
        let on = ids.iter().zip(all).filter(|r| r.1.on == 1).filter_map(|r| self.world.entity(*r.0));
        let now: Vec<Entity> = on.filter(|e| self.world.lookup(&self.world.name(*e)) == Some(*e)).collect();
        let fresh: Vec<Entity> = now.iter().copied().filter(|e| !self.slots.lasting.contains(e)).collect();
        let is_same = now == self.slots.lasting;
        self.slots.lasting = now;
        if !fresh.is_empty() {
            self.remember(&fresh);
        }
        // Once a second is enough, and the settings of a game that ends are written when it goes.
        if is_same && self.world.tick.wrapping_sub(self.slots.looked) < 60 {
            return;
        }
        self.keep_lasting(false);
    }

    /// Puts what was kept into entities that are new here.
    fn remember(&mut self, fresh: &[Entity]) {
        if self.slots.kept.is_none() {
            let _ = self.slots.wait();
            let read = self.folder.file(LASTING).ok().filter(|p| p.exists()).map(|_| self.folder.read(LASTING));
            let kept = match read {
                None => Ok(World::new()),
                Some(read) => read.and_then(|b| unpack(&b)).and_then(|(_, w)| World::load(&w)),
            };
            self.slots.kept = Some(kept.unwrap_or_else(|why| {
                self.log.push(format!("WARNING what should last starts new: {why}"));
                World::new()
            }));
        }
        let Some(kept) = self.slots.kept.take() else { return };
        for e in fresh {
            if let Some(source) = kept.lookup(&self.world.name(*e)) {
                copy_values(&kept, source, &mut self.world, *e);
                self.stop_recording("something lasting came back");
            }
        }
        self.slots.kept = Some(kept);
        self.slots.hash = 0;
        self.keep_lasting(false);
    }

    /// Writes it if it changed. A game that ends `waits` until it is on the disk.
    pub fn keep_lasting(&mut self, waits: bool) {
        self.slots.looked = self.world.tick;
        let hash = lasting_hash(&self.world, &self.slots.lasting);
        if !self.slots.lasting.is_empty() && self.slots.kept.is_some() && hash != self.slots.hash {
            self.slots.hash = hash;
            let kept = self.slots.kept.get_or_insert_with(World::new);
            for table in self.world.tables() {
                let _ = kept.define(table.schema().clone());
            }
            for e in &self.slots.lasting {
                let name = self.world.name(*e);
                // What it had stays when it isn't in this level, so only this entity is new.
                if let Some(old) = kept.lookup(&name) {
                    kept.despawn(old);
                }
                let to = kept.spawn(Some(&name));
                copy_values(&self.world, *e, kept, to);
            }
            let (bytes, folder) = (kept.save(), self.folder.clone());
            let about = About::new("", self.world.tick);
            if let Err(why) = self.slots.write(move || folder.write(LASTING, &pack(&about, &bytes))) {
                self.log.push(format!("ERROR {why}"));
            }
        }
        if waits {
            if let Err(why) = self.slots.wait() {
                eprintln!("{why}");
            }
        }
    }
}
