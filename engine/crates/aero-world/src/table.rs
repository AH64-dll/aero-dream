use crate::schema::Schema;
use crate::{Kind, Value};
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) const NOWHERE: u32 = u32::MAX;

/// All components of one kind: one row for each entity that has it, side by side, in no special order.
#[derive(Clone)]
pub struct Table {
    schema: Schema,
    /// Rows as words, since every field is aligned to 4.
    words: Vec<u32>,
    entities: Vec<u32>,
    /// The row of each entity, by its index.
    rows: Vec<u32>,
    default_row: Vec<u32>,
    /// Another number whenever something here may have changed. No two tables with other rows have the same one, not
    /// even in different worlds, so whoever has seen a number knows the rows.
    pub version: u64,
    /// The same, for only which entities are in it.
    pub who: u64,
}

fn stamp() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn to_words(bytes: &[u8]) -> Vec<u32> {
    bytes.chunks_exact(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
}

impl Table {
    pub fn new(schema: Schema) -> Self {
        let default_row = to_words(&schema.default_row());
        Self { schema, words: Vec::new(), entities: Vec::new(), rows: Vec::new(), default_row, version: stamp(), who: stamp() }
    }

    pub fn schema(&self) -> &Schema {
        &self.schema
    }
    pub fn len(&self) -> usize {
        self.entities.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entities.is_empty()
    }
    /// The index of the entity in each row.
    pub fn entities(&self) -> &[u32] {
        &self.entities
    }
    /// Words in a row.
    pub fn stride(&self) -> usize {
        self.schema.size() / 4
    }
    pub fn words(&self) -> &[u32] {
        &self.words
    }
    pub fn words_mut(&mut self) -> &mut [u32] {
        self.version = stamp();
        &mut self.words
    }
    /// The row of each entity index, or `u32::MAX`. It may be shorter than the highest index.
    pub fn row_numbers(&self) -> &[u32] {
        &self.rows
    }

    pub fn row_of(&self, entity: u32) -> Option<usize> {
        self.rows.get(entity as usize).filter(|r| **r != NOWHERE).map(|r| *r as usize)
    }

    /// Adds a row of defaults, or gives the row that is there.
    pub(crate) fn add(&mut self, entity: u32) -> usize {
        if let Some(row) = self.row_of(entity) {
            return row;
        }
        (self.version, self.who) = (stamp(), stamp());
        if self.rows.len() <= entity as usize {
            self.rows.resize(entity as usize + 1, NOWHERE);
        }
        let row = self.entities.len();
        self.rows[entity as usize] = row as u32;
        self.entities.push(entity);
        self.words.extend_from_slice(&self.default_row);
        row
    }

    /// The last row moves into the hole.
    pub(crate) fn remove(&mut self, entity: u32) -> bool {
        let Some(row) = self.row_of(entity) else { return false };
        (self.version, self.who) = (stamp(), stamp());
        let (last, stride) = (self.entities.len() - 1, self.stride());
        if row != last {
            let moved = self.entities[last];
            self.words.copy_within(last * stride..(last + 1) * stride, row * stride);
            self.entities[row] = moved;
            self.rows[moved as usize] = row as u32;
        }
        self.words.truncate(last * stride);
        self.entities.pop();
        self.rows[entity as usize] = NOWHERE;
        true
    }

    pub(crate) fn get(&self, row: usize, field: usize) -> Value {
        let f = &self.schema.fields[field];
        let at = row * self.stride() + f.offset as usize / 4;
        let mut bytes = [0u8; 16];
        for (i, word) in self.words[at..at + f.kind.size() as usize / 4].iter().enumerate() {
            bytes[i * 4..i * 4 + 4].copy_from_slice(&word.to_le_bytes());
        }
        Value::from_bytes(f.kind, &bytes)
    }

    pub(crate) fn set(&mut self, row: usize, field: usize, value: Value) {
        let f = &self.schema.fields[field];
        let (count, at) = (f.kind.size() as usize / 4, row * self.stride() + f.offset as usize / 4);
        let bytes = value.to_bytes();
        for (dst, src) in self.words[at..at + count].iter_mut().zip(bytes.chunks_exact(4)) {
            *dst = u32::from_le_bytes([src[0], src[1], src[2], src[3]]);
        }
        self.version = stamp();
    }

    /// Takes a new list of fields. A field keeps its values if its name stays and its kind is the same or a
    /// number that converts. New fields get their defaults, and others go.
    pub(crate) fn migrate(&mut self, schema: Schema) {
        if self.schema.same_layout(&schema) {
            self.default_row = to_words(&schema.default_row());
            self.schema = schema;
            return;
        }
        let mut next = Table::new(schema);
        // Entity order is unchanged. Build the new layout from defaults and only
        // convert fields whose kind changed. Equal kinds retain their exact word bits.
        let (old_stride, new_stride) = (self.stride(), next.stride());
        next.words = next.default_row.repeat(self.len());
        for field in 0..next.schema.fields.len() {
            let dest = &next.schema.fields[field];
            let Some(source) = self.schema.fields.iter().position(|f| f.name == dest.name) else {
                continue;
            };
            let old = &self.schema.fields[source];
            let kind = dest.kind;
            if old.kind == kind {
                let src = old.offset as usize / 4;
                let dst = dest.offset as usize / 4;
                let size = kind.size() as usize / 4;
                for (from, to) in self.words.chunks_exact(old_stride)
                    .zip(next.words.chunks_exact_mut(new_stride))
                {
                    to[dst..dst + size].copy_from_slice(&from[src..src + size]);
                }
            } else {
                for row in 0..self.len() {
                    if let Some(value) = convert(self.get(row, source), kind) {
                        next.set(row, field, value);
                    }
                }
            }
        }
        next.entities = std::mem::take(&mut self.entities);
        next.rows = std::mem::take(&mut self.rows);
        *self = next;
    }

    pub(crate) fn put_rows(&mut self, entities: Vec<u32>, words: Vec<u32>) {
        self.rows.clear();
        for (row, entity) in entities.iter().enumerate() {
            if self.rows.len() <= *entity as usize {
                self.rows.resize(*entity as usize + 1, NOWHERE);
            }
            self.rows[*entity as usize] = row as u32;
        }
        self.entities = entities;
        self.words = words;
        (self.version, self.who) = (stamp(), stamp());
    }
}

fn convert(value: Value, kind: Kind) -> Option<Value> {
    if value.kind() == kind {
        return Some(value);
    }
    let number = match value {
        Value::F32(v) => v as f64,
        Value::I32(v) => v as f64,
        Value::U32(v) => v as f64,
        _ => return None,
    };
    match kind {
        Kind::F32 => Some(Value::F32(number as f32)),
        Kind::I32 => Some(Value::I32(number as i32)),
        Kind::U32 => Some(Value::U32(number as u32)),
        _ => None,
    }
}
