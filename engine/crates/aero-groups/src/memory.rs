//! What became different in a group, by names, so that it still fits after its file was changed.
use crate::file::Template;
use crate::{Members, Result};
use aero_math::Affine;
use aero_script::{Component, Filled, Member, Place};
use aero_world::bytes::{put, put_text, put_words, Reader};
use aero_world::{Entity, World};
use std::collections::BTreeMap;

/// Closer than this, nothing moved: turning and moving a group back and forth leaves such traces.
const SAME: f32 = 1e-4;
const DEEPEST: usize = 24;

#[derive(Clone, PartialEq, Debug)]
pub struct Memory {
    pub file: String,
    /// Where the group was, since the places here are those of the world.
    pub at: Affine,
    gone: Vec<String>,
    changed: Vec<Change>,
    /// Of groups in it.
    pub inner: Vec<(String, Memory)>,
}

#[derive(Clone, PartialEq, Debug)]
struct Change {
    who: String,
    component: String,
    /// It lost this component.
    is_gone: bool,
    fields: Vec<(String, Stored)>,
}

#[derive(Clone, PartialEq, Debug)]
enum Stored {
    /// The number of its kind, and its words.
    Words(u32, Vec<u32>),
    /// A thing of the same file.
    Part(String),
}

impl Memory {
    pub fn is_blank(&self) -> bool {
        self.gone.is_empty() && self.changed.is_empty() && self.inner.is_empty()
    }

    pub fn of(world: &mut World, file: &str, template: &Template, group: Entity, at: &Affine, members: &Members) -> Memory {
        let mut out = Memory { file: file.into(), at: *at, gone: Vec::new(), changed: Vec::new(), inner: Vec::new() };
        let mut found: BTreeMap<(Entity, &str), Entity> = BTreeMap::new();
        for (owner, list) in members {
            for (name, e) in list.iter().filter(|m| world.is_alive(m.1)) {
                found.insert((*owner, world.texts.get(*name)), *e);
            }
        }
        let mut all: Vec<Entity> = Vec::with_capacity(template.parts.len());
        for part in &template.parts {
            let owner = part.owner.map_or(group, |o| all[o]);
            all.push(found.get(&(owner, part.name.as_str())).copied().unwrap_or(Entity::NONE));
        }
        drop(found);
        let here = template.here(world, &all, at);
        let mut row = Vec::new();
        for (i, part) in template.parts.iter().enumerate().filter(|p| p.1.owner.is_none()) {
            let e = all[i];
            if e.is_none() {
                out.gone.push(part.name.clone());
                continue;
            }
            for (number, table) in world.tables().iter().enumerate() {
                let schema = table.schema();
                if schema.name == Filled::NAME || schema.name == Member::NAME {
                    continue;
                }
                let start = template.rows(i).iter().find(|r| r.0 == number);
                let is = table.row_of(e.index).map(|row| &table.words()[row * table.stride()..][..table.stride()]);
                let mut change = Change { who: part.name.clone(), component: schema.name.clone(), is_gone: false, fields: Vec::new() };
                match (is, start) {
                    (None, None) => continue,
                    (None, Some(_)) => change.is_gone = true,
                    (Some(is), start) => {
                        row.clear();
                        if let Some(start) = start {
                            template.row(schema, *start, &here, &mut row);
                            if row == is {
                                continue;
                            }
                        }
                        for field in &schema.fields {
                            let range = field.offset as usize / 4..(field.offset + field.kind.size()) as usize / 4;
                            let words = &is[range.clone()];
                            if start.is_some() && (row[range.clone()] == *words || schema.name == Place::NAME && is_near(&row[range], words)) {
                                continue;
                            }
                            let to = Entity { index: words[0], generation: words.get(1).copied().unwrap_or(0) };
                            let stored = match field.kind {
                                aero_world::Kind::Entity if !world.is_alive(to) => Stored::Words(field.kind as u32, vec![0, 0]),
                                aero_world::Kind::Entity => match all.iter().position(|e| *e == to).filter(|p| template.parts[*p].owner.is_none()) {
                                    Some(part) => Stored::Part(template.parts[part].name.clone()),
                                    None => Stored::Words(field.kind as u32, words.to_vec()),
                                },
                                kind => Stored::Words(kind as u32, words.to_vec()),
                            };
                            change.fields.push((field.name.clone(), stored));
                        }
                        if change.fields.is_empty() && start.is_some() {
                            continue;
                        }
                    }
                }
                out.changed.push(change);
            }
        }
        out
    }

    pub fn apply(&self, world: &mut World, template: &Template, all: &[Entity]) {
        let find = |name: &str| template.find(name).map(|p| all[p]);
        for name in &self.gone {
            if let Some(e) = find(name) {
                world.despawn(e);
            }
        }
        for change in &self.changed {
            let Some(e) = find(&change.who).filter(|e| world.is_alive(*e)) else { continue };
            // A script that had it may be gone.
            let Ok(number) = world.table_number(&change.component) else { continue };
            if change.is_gone {
                world.remove(e, number);
                continue;
            }
            if world.add(e, number).is_err() {
                continue;
            }
            let table = &mut world.tables_mut()[number];
            let Some(start) = table.row_of(e.index).map(|row| row * table.stride()) else { continue };
            for (name, stored) in &change.fields {
                let Some(field) = table.schema().fields.iter().find(|f| f.name == *name) else { continue };
                let (kind, at) = (field.kind, start + field.offset as usize / 4);
                match stored {
                    Stored::Words(of, words) if *of == kind as u32 && words.len() * 4 == kind.size() as usize => {
                        table.words_mut()[at..at + words.len()].copy_from_slice(words);
                    }
                    Stored::Part(name) if kind == aero_world::Kind::Entity => {
                        let to = find(name).unwrap_or(Entity::NONE);
                        table.words_mut()[at..at + 2].copy_from_slice(&[to.index, to.generation]);
                    }
                    _ => {}
                }
            }
        }
    }

    fn write(&self, out: &mut Vec<u8>) {
        put_text(out, &self.file);
        let (p, r, s) = (self.at.position, self.at.rotation, self.at.scale);
        put_words(out, &[p.x, p.y, p.z, r.x, r.y, r.z, r.w, s.x, s.y, s.z].map(f32::to_bits));
        put(out, self.gone.len() as u32);
        self.gone.iter().for_each(|g| put_text(out, g));
        put(out, self.changed.len() as u32);
        for change in &self.changed {
            put_text(out, &change.who);
            put_text(out, &change.component);
            put_words(out, &[change.is_gone as u32, change.fields.len() as u32]);
            for (name, stored) in &change.fields {
                put_text(out, name);
                match stored {
                    Stored::Words(kind, words) => {
                        put_words(out, &[*kind, words.len() as u32]);
                        put_words(out, words);
                    }
                    Stored::Part(part) => {
                        put(out, u32::MAX);
                        put_text(out, part);
                    }
                }
            }
        }
        put(out, self.inner.len() as u32);
        for (name, memory) in &self.inner {
            put_text(out, name);
            memory.write(out);
        }
    }

    fn read(r: &mut Reader, depth: usize) -> Result<Memory> {
        if depth > DEEPEST {
            return Err("groups: too deep".into());
        }
        let file = r.text()?;
        let mut n = [0.0; 10];
        for (to, word) in n.iter_mut().zip(r.words(10)?) {
            *to = f32::from_bits(word);
        }
        if n.iter().any(|v| !v.is_finite()) {
            return Err("groups: a bad place".into());
        }
        let at = Affine {
            position: aero_math::Vec3::new(n[0], n[1], n[2]),
            rotation: aero_math::Quat::new(n[3], n[4], n[5], n[6]),
            scale: aero_math::Vec3::new(n[7], n[8], n[9]),
        };
        let mut out = Memory { file, at, gone: Vec::new(), changed: Vec::new(), inner: Vec::new() };
        for _ in 0..r.count(4)? {
            out.gone.push(r.text()?);
        }
        for _ in 0..r.count(16)? {
            let (who, component) = (r.text()?, r.text()?);
            let is_gone = r.u32()? != 0;
            let mut fields = Vec::new();
            for _ in 0..r.count(8)? {
                let name = r.text()?;
                let stored = match r.u32()? {
                    u32::MAX => Stored::Part(r.text()?),
                    kind => {
                        let count = r.count(4)?;
                        Stored::Words(kind, r.words(count)?)
                    }
                };
                fields.push((name, stored));
            }
            out.changed.push(Change { who, component, is_gone, fields });
        }
        for _ in 0..r.count(4)? {
            let name = r.text()?;
            out.inner.push((name, Memory::read(r, depth + 1)?));
        }
        Ok(out)
    }
}

fn is_near(a: &[u32], b: &[u32]) -> bool {
    a.len() > 2 && a.iter().zip(b).all(|(a, b)| (f32::from_bits(*a) - f32::from_bits(*b)).abs() <= SAME)
}

pub fn save(all: &BTreeMap<Entity, Memory>) -> Vec<u8> {
    let mut out = Vec::new();
    if all.is_empty() {
        return out;
    }
    put(&mut out, all.len() as u32);
    for (e, memory) in all {
        put_words(&mut out, &[e.index, e.generation]);
        memory.write(&mut out);
    }
    out
}

pub fn load(bytes: &[u8]) -> Result<BTreeMap<Entity, Memory>> {
    let mut out = BTreeMap::new();
    if bytes.is_empty() {
        return Ok(out);
    }
    let mut r = Reader::new(bytes);
    for _ in 0..r.count(8)? {
        let e = Entity { index: r.u32()?, generation: r.u32()? };
        out.insert(e, Memory::read(&mut r, 0)?);
    }
    if r.is_done() { Ok(out) } else { Err("groups: there is more data than there should be".into()) }
}
