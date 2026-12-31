use crate::schema::{good_name, Schema};
use crate::table::Table;
use crate::{unknown, Events, Result, Texts, Value};
use std::collections::BTreeMap;

/// A thing in the world. The number of a removed one is used again, but with another generation.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct Entity {
    pub index: u32,
    /// 0 only for `NONE`.
    pub generation: u32,
}

impl Entity {
    pub const NONE: Entity = Entity { index: 0, generation: 0 };

    pub fn is_none(self) -> bool {
        self.generation == 0
    }
}

pub(crate) const MOST_ENTITIES: usize = 4_000_000;

#[derive(Clone, Default)]
pub struct World {
    /// Odd while the entity is alive.
    pub(crate) generations: Vec<u32>,
    pub(crate) free: Vec<u32>,
    pub(crate) tables: Vec<Table>,
    pub(crate) names: BTreeMap<String, Entity>,
    /// The name of each entity by index, or an empty text.
    pub(crate) name_of: Vec<String>,
    pub texts: Texts,
    pub events: Events,
    pub tick: u64,
    /// The number of the player at this computer. It isn't saved, and nothing that decides the game may ask for it.
    pub me: u32,
    /// Of all figures that have a pose, as the last tick left them.
    pub joints: crate::Joints,
}

impl World {
    pub fn new() -> Self {
        Self::default()
    }

    // Entities

    /// A name that is taken gets a number: `door` becomes `door-2`. Without one, it can only be found as `#index`.
    pub fn spawn(&mut self, name: Option<&str>) -> Entity {
        let index = match self.free.pop() {
            Some(index) => index,
            None => {
                assert!(self.generations.len() < MOST_ENTITIES, "too many entities");
                self.generations.push(0);
                self.name_of.push(String::new());
                self.generations.len() as u32 - 1
            }
        };
        let generation = self.generations[index as usize].wrapping_add(1);
        self.generations[index as usize] = generation;
        let entity = Entity { index, generation };
        if let Some(name) = name {
            self.rename(entity, name);
        }
        entity
    }

    pub fn is_alive(&self, e: Entity) -> bool {
        e.generation & 1 == 1 && self.generations.get(e.index as usize) == Some(&e.generation)
    }

    /// False if it was gone already.
    pub fn despawn(&mut self, e: Entity) -> bool {
        if !self.is_alive(e) {
            return false;
        }
        for table in &mut self.tables {
            table.remove(e.index);
        }
        let i = e.index as usize;
        self.names.remove(&self.name_of[i]);
        self.name_of[i].clear();
        self.generations[i] = self.generations[i].wrapping_add(1);
        // A number whose generations have run out is never used again.
        if self.generations[i] != 0 {
            self.free.push(e.index);
        }
        true
    }

    /// The living entity with this index.
    pub fn entity(&self, index: u32) -> Option<Entity> {
        self.generations.get(index as usize).filter(|g| **g & 1 == 1).map(|g| Entity { index, generation: *g })
    }

    pub fn entities(&self) -> impl Iterator<Item = Entity> + '_ {
        (0..self.generations.len() as u32).filter_map(|i| self.entity(i))
    }

    pub fn count(&self) -> usize {
        self.generations.len() - self.free.len()
    }

    /// Gives the name it really got. Letters that a path can't have become `-`.
    pub fn rename(&mut self, e: Entity, name: &str) -> String {
        if !self.is_alive(e) {
            return String::new();
        }
        let mut clean: String = name
            .to_lowercase()
            .chars()
            .take(56)
            .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '-' })
            .collect();
        if !good_name(&clean) {
            clean = format!("e-{clean}");
        }
        self.names.remove(&self.name_of[e.index as usize]);
        let mut unique = clean.clone();
        if self.names.contains_key(&unique) {
            // `crate-7` is followed by `crate-8`, not by `crate-7-2`.
            let (stem, from) = match clean.rsplit_once('-').map(|(s, n)| (s, n.parse::<u32>())) {
                Some((stem, Ok(n))) if n < 1 << 30 => (stem.to_string(), n + 1),
                _ => (clean, 2),
            };
            let mut n = from;
            // Doubling finds a free number quickly even after thousands.
            let mut step = 1;
            while self.names.contains_key(&format!("{stem}-{n}")) {
                n += step;
                step *= 2;
            }
            while step > 1 {
                step /= 2;
                if n >= from + step && !self.names.contains_key(&format!("{stem}-{}", n - step)) {
                    n -= step;
                }
            }
            unique = format!("{stem}-{n}");
        }
        self.names.insert(unique.clone(), e);
        self.name_of[e.index as usize] = unique.clone();
        unique
    }

    /// By name, or by index as `#12`.
    pub fn lookup(&self, name: &str) -> Option<Entity> {
        match name.strip_prefix('#') {
            Some(index) => index.parse().ok().and_then(|i| self.entity(i)),
            None => self.names.get(name).copied(),
        }
    }

    /// Like `lookup`. If there is none, it looks through all names for one that was meant, which takes long in a
    /// large world. Only for answers that somebody reads.
    pub fn find(&self, name: &str) -> Result<Entity> {
        self.lookup(name).ok_or_else(|| {
            if name.starts_with('#') {
                format!("no entity '{name}'")
            } else if let Ok(table) = self.table(name) {
                // `set sky.hour=20`: they mean whoever has such a component.
                let who: Vec<String> = table.entities().iter().take(4).filter_map(|&i| Some(self.name(self.entity(i)?))).collect();
                match who.is_empty() {
                    true => format!("no entity '{name}', and none has a {name}. Write: add NAME {name}"),
                    false => format!("no entity '{name}'. A {name} is part of {}", who.join(", ")),
                }
            } else { unknown("entity", name, self.names.keys().map(|n| n.as_str())) }
        })
    }

    /// Its name, or `#index`, or `none`.
    pub fn name(&self, e: Entity) -> String {
        if !self.is_alive(e) {
            return "none".into();
        }
        let name = &self.name_of[e.index as usize];
        if name.is_empty() { format!("#{}", e.index) } else { name.clone() }
    }

    /// The name it was given, or an empty text.
    pub fn own_name(&self, e: Entity) -> &str {
        if self.is_alive(e) { &self.name_of[e.index as usize] } else { "" }
    }

    pub fn names(&self) -> &BTreeMap<String, Entity> {
        &self.names
    }

    // Components

    /// Adds a kind of component, or gives an existing one new fields. Values stay where names match.
    pub fn define(&mut self, schema: Schema) -> Result<usize> {
        match self.tables.iter().position(|t| t.schema().name == schema.name) {
            Some(i) => {
                self.tables[i].migrate(schema);
                Ok(i)
            }
            None if self.tables.len() >= 1024 => Err("too many kinds of components".into()),
            None => {
                self.tables.push(Table::new(schema));
                Ok(self.tables.len() - 1)
            }
        }
    }

    pub fn tables(&self) -> &[Table] {
        &self.tables
    }
    pub fn tables_mut(&mut self) -> &mut [Table] {
        &mut self.tables
    }
    pub fn table_number(&self, name: &str) -> Result<usize> {
        let names = self.tables.iter().map(|t| t.schema().name.as_str());
        self.tables.iter().position(|t| t.schema().name == name).ok_or_else(|| unknown("component", name, names))
    }
    pub fn table(&self, name: &str) -> Result<&Table> {
        Ok(&self.tables[self.table_number(name)?])
    }

    /// With default values, unless it is there already.
    pub fn add(&mut self, e: Entity, table: usize) -> Result<()> {
        if !self.is_alive(e) {
            return Err("that entity is gone".into());
        }
        self.tables.get_mut(table).ok_or("no such table")?.add(e.index);
        Ok(())
    }

    pub fn remove(&mut self, e: Entity, table: usize) -> bool {
        self.is_alive(e) && self.tables.get_mut(table).is_some_and(|t| t.remove(e.index))
    }

    fn place(&self, e: Entity, component: &str, field: &str) -> Result<(usize, usize, usize)> {
        let t = self.table_number(component)?;
        let table = &self.tables[t];
        let row = table.row_of(e.index).filter(|_| self.is_alive(e));
        let row = row.ok_or_else(|| format!("{} has no {component}", self.name(e)))?;
        let name = &table.schema().field(field)?.name;
        let field = table.schema().fields.iter().position(|f| f.name == *name).unwrap_or(0);
        Ok((t, row, field))
    }

    pub fn get(&self, e: Entity, component: &str, field: &str) -> Result<Value> {
        let (t, row, field) = self.place(e, component, field)?;
        Ok(self.tables[t].get(row, field))
    }

    /// Refuses a wrong kind, a number that isn't finite, and one outside the field's range.
    pub fn set(&mut self, e: Entity, component: &str, field: &str, value: &Value) -> Result<()> {
        let (t, row, f) = self.place(e, component, field)?;
        self.tables[t].schema().fields[f].allows(value)?;
        self.tables[t].set(row, f, *value);
        Ok(())
    }

    /// Ends the tick: what was sent in it can now be read.
    pub fn end_tick(&mut self) {
        self.events.turn();
        self.tick += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Field, Kind};
    use aero_math::{Rng, Vec3};

    fn schema(fields: &[(&str, Kind)]) -> Schema {
        Schema::new("thing", fields.iter().map(|(n, k)| Field::new(n, *k)).collect()).unwrap()
    }

    #[test]
    fn names() {
        let mut w = World::new();
        let a = w.spawn(Some("Door"));
        let b = w.spawn(Some("door"));
        let c = w.spawn(Some("door-2"));
        assert_eq!((w.name(a), w.name(b), w.name(c)), ("door".into(), "door-2".into(), "door-3".into()));
        let d = w.spawn(Some("3 pigs/x"));
        assert_eq!(w.name(d), "e-3-pigs-x");
        let e = w.spawn(None);
        assert_eq!(w.find(&w.name(e)), Ok(e));
        assert_eq!(w.find("dor"), Err("no entity 'dor', did you mean 'door'?".into()));
        w.despawn(b);
        assert_eq!((w.name(b), w.is_alive(b)), ("none".into(), false));
        let f = w.spawn(Some("door"));
        assert_eq!((w.name(f), f.index == b.index, f == b), ("door-2".into(), true, false));
        for _ in 0..5000 {
            w.spawn(Some("crate"));
        }
        assert_eq!(w.names().len(), 5004);
    }

    /// Against a slow, simple version.
    #[test]
    fn rows_stay_with_their_entities() {
        let mut w = World::new();
        let t = w.define(schema(&[("id", Kind::U32), ("at", Kind::Vec3)])).unwrap();
        let (mut rng, mut all) = (Rng::new(5), Vec::<(Entity, Option<u32>)>::new());
        for step in 0..30_000u32 {
            match rng.below(4) {
                0 => all.push((w.spawn(None), None)),
                1 if !all.is_empty() => {
                    let i = rng.below(all.len() as u32) as usize;
                    w.add(all[i].0, t).unwrap();
                    w.set(all[i].0, "thing", "id", &Value::U32(step)).unwrap();
                    all[i].1 = Some(step);
                }
                2 if !all.is_empty() => {
                    let i = rng.below(all.len() as u32) as usize;
                    assert_eq!(w.remove(all[i].0, t), all[i].1.take().is_some());
                }
                3 if all.len() > 200 => {
                    let (e, _) = all.swap_remove(rng.below(all.len() as u32) as usize);
                    assert!(w.despawn(e) && !w.despawn(e) && !w.remove(e, t) && w.add(e, t).is_err());
                }
                _ => {}
            }
        }
        for (e, id) in &all {
            assert_eq!(w.get(*e, "thing", "id").ok(), id.map(Value::U32));
        }
        assert_eq!((w.tables()[t].len(), w.count()), (all.iter().filter(|a| a.1.is_some()).count(), all.len()));
    }

    #[test]
    fn migration_preserves_sparse_rows_and_exact_bits() {
        let mut w = World::new();
        let table = w.define(schema(&[("id", Kind::U32), ("sign", Kind::F32)])).unwrap();
        let entities: Vec<_> = (0..6).map(|_| w.spawn(None)).collect();
        for &i in &[4, 1, 3, 0] {
            let e = entities[i];
            w.add(e, table).unwrap();
            w.set(e, "thing", "id", &Value::U32(u32::MAX - i as u32)).unwrap();
            w.set(e, "thing", "sign", &Value::F32(-0.0)).unwrap();
        }
        assert!(w.remove(entities[1], table));
        let order = w.tables()[table].entities().to_vec();
        let rows = w.tables()[table].row_numbers().to_vec();
        w.define(schema(&[("sign", Kind::F32), ("fresh", Kind::Vec3), ("id", Kind::U32)])).unwrap();
        let migrated = &w.tables()[table];
        assert_eq!(migrated.entities(), order);
        assert_eq!(migrated.row_numbers(), rows);
        for (&index, words) in order.iter().zip(migrated.words().chunks_exact(5)) {
            assert_eq!(words, &[(-0.0f32).to_bits(), 0, 0, 0, u32::MAX - index]);
        }
        w.add(entities[1], table).unwrap();
        assert_eq!(w.get(entities[1], "thing", "id"), Ok(Value::U32(0)));
    }

    #[test]
    fn new_fields_while_running() {
        let mut w = World::new();
        let t = w.define(schema(&[("speed", Kind::I32), ("at", Kind::Vec3), ("old", Kind::Bool)])).unwrap();
        let mut all = Vec::new();
        for i in 0..100 {
            let e = w.spawn(None);
            w.add(e, t).unwrap();
            w.set(e, "thing", "speed", &Value::I32(i)).unwrap();
            w.set(e, "thing", "at", &Value::Vec3(Vec3::splat(i as f32))).unwrap();
            all.push(e);
        }
        let stamina = Field::new("stamina", Kind::F32).default(Value::F32(80.0)).range(0.0, 100.0);
        let fields = vec![Field::new("at", Kind::Vec3), stamina, Field::new("speed", Kind::F32)];
        assert_eq!(w.define(Schema::new("thing", fields).unwrap()), Ok(t));
        for (i, e) in all.iter().enumerate() {
            assert_eq!(w.get(*e, "thing", "speed"), Ok(Value::F32(i as f32)));
            assert_eq!(w.get(*e, "thing", "at"), Ok(Value::Vec3(Vec3::splat(i as f32))));
            assert_eq!(w.get(*e, "thing", "stamina"), Ok(Value::F32(80.0)));
        }
        let why = w.set(all[0], "thing", "stamina", &Value::F32(101.0));
        assert_eq!(why, Err("stamina goes from 0 to 100, not 101".into()));
        assert!(w.set(all[0], "thing", "stamina", &Value::F32(f32::NAN)).is_err());
        assert!(w.get(all[0], "thing", "stamin").unwrap_err().contains("did you mean 'stamina'?"));
    }
}
