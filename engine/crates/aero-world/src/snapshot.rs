//! The whole world as bytes: for saves, for going back, and for starting again after a crash.
use crate::bytes::{put, put_text, put_words, Reader};
use crate::events::Event;
use crate::schema::{Field, Kind, Schema};
use crate::table::Table;
use crate::world::MOST_ENTITIES;
use crate::{Entity, Result, Text, Value, World};
use aero_math::Vec3;

const MAGIC: &[u8; 8] = b"aeroW\0\0\x01";

impl World {
    /// Everything, exactly. The same world always gives the same bytes.
    pub fn save(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.append_save(&mut out);
        out
    }

    /// Append directly into a supervisor or save-game buffer without copying the world twice.
    pub fn append_save(&self, out: &mut Vec<u8>) {
        self.append_save_with(out, put_words);
    }

    /// For streaming snapshots, the sink can flush preceding bytes and then emit each
    /// contiguous block of little-endian words. The final tail stays in out.
    pub fn append_save_with(&self, out: &mut Vec<u8>, mut block: impl FnMut(&mut Vec<u8>, &[u32])) {
        out.extend_from_slice(MAGIC);
        put_words(out, &[self.tick as u32, (self.tick >> 32) as u32, self.texts.all().len() as u32]);
        for text in self.texts.all() {
            put_text(out, text);
        }
        put(out, self.generations.len() as u32);
        block(out, &self.generations);
        put(out, self.free.len() as u32);
        block(out, &self.free);
        put(out, self.names.len() as u32);
        for (name, e) in &self.names {
            put(out, e.index);
            put_text(out, name);
        }
        put(out, self.tables.len() as u32);
        for table in &self.tables {
            save_schema(out, table.schema());
            put(out, table.len() as u32);
            block(out, table.entities());
            block(out, table.words());
        }
        for list in [self.events.last(), self.events.now()] {
            put(out, list.len() as u32);
            for e in list {
                let at = [e.at.x.to_bits(), e.at.y.to_bits(), e.at.z.to_bits()];
                let who = [e.source.index, e.source.generation, e.target.index, e.target.generation];
                put_words(out, &[e.kind.0, who[0], who[1], who[2], who[3], e.value.to_bits(), at[0], at[1], at[2]]);
            }
        }
        // Worlds without figures, and those from before there were joints here, end above.
        if !self.joints.is_empty() {
            self.joints.save(out);
        }
    }

    /// Refuses damaged data with a reason, and never panics on it.
    pub fn load(bytes: &[u8]) -> Result<World> {
        let mut r = Reader::new(bytes);
        if r.take(8)? != MAGIC {
            return Err("this isn't a world of this version".into());
        }
        let mut world = World { tick: r.u64()?, ..World::default() };
        for _ in 0..r.count(4)? {
            let text = r.text()?;
            let before = world.texts.all().len();
            world.texts.put(&text);
            if world.texts.all().len() == before {
                return Err("a text is there twice".into());
            }
        }
        let count = r.count(4)?;
        if count > MOST_ENTITIES {
            return Err("too many entities".into());
        }
        world.generations = r.words(count)?;
        world.name_of = vec![String::new(); count];
        let count = r.count(4)?;
        world.free = r.words(count)?;
        let mut seen = vec![false; world.generations.len()];
        for index in &world.free {
            let i = *index as usize;
            if i >= seen.len() || seen[i] || world.generations[i] & 1 == 1 {
                return Err(format!("entity {i} can't be free"));
            }
            seen[i] = true;
        }
        for _ in 0..r.count(8)? {
            let (index, name) = (r.u32()?, r.text()?);
            let e = world.entity(index).ok_or_else(|| format!("'{name}' names nothing"))?;
            if !world.name_of[index as usize].is_empty() || world.rename(e, &name) != name {
                return Err(format!("'{name}' can't be a name"));
            }
        }
        for _ in 0..r.count(12)? {
            let schema = load_schema(&mut r, world.texts.all().len())?;
            if world.table_number(&schema.name).is_ok() {
                return Err(format!("{} is there twice", schema.name));
            }
            let rows = r.count(4)?;
            let entities = r.words(rows)?;
            let mut table = Table::new(schema);
            let words = r.words(rows.checked_mul(table.stride()).ok_or("too many rows")?)?;
            let mut seen = vec![false; world.generations.len()];
            for index in &entities {
                if world.entity(*index).is_none() || std::mem::replace(&mut seen[*index as usize], true) {
                    return Err(format!("{}: entity {index} can't have a row", table.schema().name));
                }
            }
            table.put_rows(entities, words);
            world.tables.push(table);
        }
        for list in 0..2 {
            let count = r.count(36)?;
            for _ in 0..count {
                let w = r.words(9)?;
                let float = |i: usize| f32::from_bits(w[i]);
                let event = Event {
                    kind: Text(w[0]),
                    source: Entity { index: w[1], generation: w[2] },
                    target: Entity { index: w[3], generation: w[4] },
                    value: float(5),
                    at: Vec3::new(float(6), float(7), float(8)),
                };
                if list == 0 { world.events.last.push(event) } else { world.events.now.push(event) }
            }
        }
        if !r.is_done() {
            world.joints = crate::Joints::load(&mut r, &world)?;
        }
        if r.is_done() { Ok(world) } else { Err("there is more data than there should be".into()) }
    }

    /// One number for the whole state. Two runs that agree on it are the same.
    pub fn hash(&self) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for chunk in self.save().chunks(8) {
            let mut word = [0u8; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            hash = (hash ^ u64::from_le_bytes(word)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            hash ^= hash >> 29;
        }
        hash
    }

    /// Lists of fields as bytes, for a script module to tell the host what it needs.
    pub fn save_schemas(all: &[Schema]) -> Vec<u8> {
        let mut out = Vec::new();
        put(&mut out, all.len() as u32);
        all.iter().for_each(|s| save_schema(&mut out, s));
        out
    }

    pub fn load_schemas(bytes: &[u8]) -> Result<Vec<Schema>> {
        let mut r = Reader::new(bytes);
        let count = r.count(12)?;
        (0..count).map(|_| load_schema(&mut r, 0)).collect()
    }

    /// Takes a saved world but keeps today's fields: old saves work after a game has changed.
    pub fn load_into(&self, bytes: &[u8]) -> Result<World> {
        let mut world = World::load(bytes)?;
        world.me = self.me;
        for table in &self.tables {
            world.define(table.schema().clone())?;
        }
        Ok(world)
    }
}

fn save_schema(out: &mut Vec<u8>, schema: &Schema) {
    put_text(out, &schema.name);
    put_text(out, &schema.help);
    put(out, schema.fields.len() as u32);
    for f in &schema.fields {
        put_text(out, &f.name);
        put_text(out, &f.help);
        let (least, most) = f.range.unwrap_or((0.0, 0.0));
        put_words(out, &[f.kind as u32, f.range.is_some() as u32, least.to_bits(), most.to_bits()]);
        out.extend_from_slice(&f.default.to_bytes());
    }
}

fn load_schema(r: &mut Reader, texts: usize) -> Result<Schema> {
    let (name, help) = (r.text()?, r.text()?);
    let mut fields = Vec::new();
    for _ in 0..r.count(40)? {
        let (name, help) = (r.text()?, r.text()?);
        let w = r.words(4)?;
        let kind = Kind::from_number(w[0]).ok_or_else(|| format!("{name} has an unknown kind"))?;
        let default = Value::from_bytes(kind, r.take(16)?);
        if matches!(default, Value::Text(t) if t.0 as usize > texts) {
            return Err(format!("{name} has a default that is missing"));
        }
        let mut field = Field::new(&name, kind).default(default).help(&help);
        if w[1] != 0 {
            field = field.range(f32::from_bits(w[2]), f32::from_bits(w[3]));
        }
        fields.push(field);
    }
    Ok(Schema::new(&name, fields)?.help(&help))
}

#[cfg(test)]
mod tests {
    use super::*;
    use aero_math::Rng;

    fn busy() -> World {
        let mut w = World::new();
        let fields = vec![
            Field::new("now", Kind::F32).default(Value::F32(5.0)).range(0.0, 9.0).help("how much"),
            Field::new("friend", Kind::Entity),
            Field::new("on", Kind::Bool),
        ];
        let a = w.define(Schema::new("health", fields).unwrap().help("life")).unwrap();
        let b = w.define(Schema::new("marker", Vec::new()).unwrap()).unwrap();
        let mut all = Vec::new();
        for i in 0..60 {
            let e = w.spawn(if i % 3 == 0 { Some("robot") } else { None });
            if i % 2 == 0 {
                w.add(e, a).unwrap();
            }
            if i % 5 == 0 {
                w.add(e, b).unwrap();
            }
            all.push(e);
        }
        for i in [3, 9, 30, 4] {
            w.despawn(all[i]);
        }
        let kind = w.texts.put("hit");
        w.events.send(Event { kind, source: all[0], value: 2.5, ..Event::default() });
        w.end_tick();
        w.events.send(Event { kind, target: all[1], ..Event::default() });
        w
    }

    #[test]
    fn comes_back_the_same() {
        let w = busy();
        let bytes = w.save();
        let mut back = World::load(&bytes).unwrap();
        assert!(back.save() == bytes && back.hash() == w.hash());
        // It also goes on the same.
        let mut w = w;
        for one in [&mut w, &mut back] {
            for _ in 0..9 {
                let e = one.spawn(Some("robot"));
                one.add(e, 0).unwrap();
            }
        }
        assert!(w.save() == back.save());
    }

    #[test]
    fn damaged_bytes_never_panic() {
        let bytes = busy().save();
        for end in 0..bytes.len() {
            assert!(World::load(&bytes[..end]).is_err());
        }
        let mut rng = Rng::new(9);
        for _ in 0..20_000 {
            let mut bad = bytes.clone();
            for _ in 0..1 + rng.below(3) {
                let at = rng.below(bad.len() as u32) as usize;
                bad[at] = rng.u32() as u8;
            }
            if let Ok(mut w) = World::load(&bad) {
                let e = w.spawn(Some("x"));
                let _ = w.add(e, 0);
                w.despawn(e);
                w.save();
            }
        }
    }

    #[test]
    fn an_old_save_gets_new_fields() {
        let old = busy().save();
        let mut today = World::new();
        let fields = vec![Field::new("now", Kind::F32), Field::new("armor", Kind::F32).default(Value::F32(7.0))];
        today.define(Schema::new("health", fields).unwrap()).unwrap();
        let w = today.load_into(&old).unwrap();
        let robot = w.find("robot").unwrap();
        assert_eq!(w.get(robot, "health", "now"), Ok(Value::F32(5.0)));
        assert_eq!(w.get(robot, "health", "armor"), Ok(Value::F32(7.0)));
    }
}
