//! Copies of whole groups of entities, and a quick look at whether two worlds are the same.
use crate::{Entity, Value, World};

impl World {
    /// More of the same: each with everything it has. What pointed at another one of them now points at its copy.
    pub fn copy_all(&mut self, all: &[Entity], name: &dyn Fn(&str) -> String) -> Vec<Entity> {
        let all: Vec<Entity> = all.iter().copied().filter(|e| self.is_alive(*e)).collect();
        let copies: Vec<Entity> = all.iter().map(|e| {
            let old = self.name_of[e.index as usize].clone();
            self.spawn(if old.is_empty() { None } else { Some(name(&old)) }.as_deref())
        }).collect();
        for number in 0..self.tables.len() {
            let table = &mut self.tables[number];
            let links: Vec<usize> = (0..table.schema().fields.len()).filter(|f| table.schema().fields[*f].kind == crate::Kind::Entity).collect();
            for (from, to) in all.iter().zip(&copies) {
                let Some(old) = table.row_of(from.index) else { continue };
                let new = table.add(to.index);
                let stride = table.stride();
                table.words_mut().copy_within(old * stride..(old + 1) * stride, new * stride);
                for field in &links {
                    let Value::Entity(points) = table.get(new, *field) else { continue };
                    if let Some(i) = all.iter().position(|e| *e == points) {
                        table.set(new, *field, Value::Entity(copies[i]));
                    }
                }
            }
        }
        copies
    }

    /// `to` gets everything that `from` has, with the same values.
    pub fn copy_onto(&mut self, from: Entity, to: Entity) {
        if !self.is_alive(from) || !self.is_alive(to) || from == to {
            return;
        }
        for table in &mut self.tables {
            let Some(old) = table.row_of(from.index) else { continue };
            let new = table.add(to.index);
            let stride = table.stride();
            table.words_mut().copy_within(old * stride..(old + 1) * stride, new * stride);
        }
    }

    /// One number for the entities and then one for each table. Much cheaper than `hash`, and enough to notice where two
    /// computers don't have the same game any more.
    pub fn check(&self) -> Vec<u16> {
        let first = [self.tick as u32, self.texts.all().len() as u32, mix(&self.generations)];
        let tables = self.tables.iter().map(|t| mix(t.entities()) ^ mix(t.words()));
        std::iter::once(mix(&first)).chain(tables).map(|n| (n ^ n >> 16) as u16).collect()
    }
}

fn mix(words: &[u32]) -> u32 {
    // Four at a time, side by side: one after another, each step waits for the one before.
    let mut lanes = [1, 2, 3, words.len() as u64];
    let mut parts = words.chunks_exact(8);
    for part in &mut parts {
        for (i, lane) in lanes.iter_mut().enumerate() {
            let word = part[i * 2] as u64 | (part[i * 2 + 1] as u64) << 32;
            *lane = (*lane ^ word).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29);
        }
    }
    for (i, word) in parts.remainder().iter().enumerate() {
        lanes[i & 3] = (lanes[i & 3] ^ *word as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29);
    }
    let hash = lanes.iter().fold(0u64, |sum, l| (sum ^ l).wrapping_mul(0xff51_afd7_ed55_8ccd).rotate_left(31));
    (hash ^ hash >> 32) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Field, Kind, Schema};

    #[test]
    fn copies_point_at_each_other() {
        let mut w = World::new();
        let t = w.define(Schema::new("thing", vec![Field::new("up", Kind::Entity), Field::new("id", Kind::U32)]).unwrap()).unwrap();
        let (a, b, far) = (w.spawn(Some("man")), w.spawn(Some("hat")), w.spawn(Some("sun")));
        for (e, up, id) in [(a, far, 5), (b, a, 6), (far, Entity::NONE, 7)] {
            w.add(e, t).unwrap();
            w.set(e, "thing", "up", &Value::Entity(up)).unwrap();
            w.set(e, "thing", "id", &Value::U32(id)).unwrap();
        }
        let before = w.check();
        let new = w.copy_all(&[a, b], &|n| format!("{n}-p1"));
        assert_ne!(before, w.check());
        assert_eq!((w.name(new[0]), w.name(new[1])), ("man-p1".into(), "hat-p1".into()));
        assert_eq!(w.get(new[1], "thing", "up"), Ok(Value::Entity(new[0])));
        assert_eq!(w.get(new[0], "thing", "up"), Ok(Value::Entity(far)));
        assert_eq!(w.get(new[1], "thing", "id"), Ok(Value::U32(6)));
        let same = w.load_into(&w.save()).unwrap();
        assert_eq!(same.check(), w.check());
        w.set(far, "thing", "id", &Value::U32(8)).unwrap();
        assert_ne!(same.check(), w.check());
    }
}
