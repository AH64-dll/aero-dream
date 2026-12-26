//! What one view draws, kept on the GPU from picture to picture. Things that nobody changed cost nothing: only those
//! that moved, came, went or look different are written again. What bends, plays a clip or lies in pieces comes
//! behind them, new in each picture.
use crate::data::{Chunk, Instance, MaterialData, MeshData, Rows, HOLES, STILL, THIN};
use crate::draw::Renderer;
use crate::pose::Pose;
use crate::scene::Scene;
use crate::Result;
use aero_assets::NONE_U32;
use aero_gpu::{Buffer, Commands, Geometry, Gpu, Instance as RayInstance, Memory, Structure};
use aero_math::{Mat4, Vec3};
use aero_world::Entity;
use std::collections::BTreeMap;

/// Whose material it is: the number in the scene, the shape or `NONE_U32`, and the number in the model or `NONE_U32`.
type Source = (u32, u32, u32);

/// Something that never bends.
struct Thing {
    entity: Entity,
    /// `NONE_U32` if it is gone. Then its place is free for another of its shape.
    shape: u32,
    first: u32,
    first_chunk: u32,
    touched: u64,
}

/// A mesh of a shape.
struct Part {
    /// Where it is in the shape.
    at: Mat4,
    clusters: u32,
    /// Its material in the model's file.
    own: u32,
}

/// What all things with one shape have in common.
struct Form {
    first_mesh: u32,
    parts: Vec<Part>,
    bends: bool,
}

/// In `Kept::slots`: nothing, one that is new in each picture, or else the number of the thing plus 2.
const EMPTY: u32 = 0;
const LIVELY: u32 = 1;
/// Marks numbers in `Kept::others`.
const OTHER: u32 = 1 << 31;

/// A list on the GPU, and which of its first entries are there already.
struct Shelf<T> {
    all: Vec<T>,
    /// The first ones stay from picture to picture.
    steady: usize,
    known: usize,
    dirty: Vec<u32>,
    buffer: Option<Buffer>,
}

impl<T> Default for Shelf<T> {
    fn default() -> Self {
        Self { all: Vec::new(), steady: 0, known: 0, dirty: Vec::new(), buffer: None }
    }
}

impl<T: Copy> Shelf<T> {
    fn clear(&mut self) {
        self.all.clear();
        self.dirty.clear();
        (self.steady, self.known) = (0, 0);
    }

    fn address(&self) -> u64 {
        self.buffer.map_or(0, |b| b.address)
    }

    fn has_news(&self) -> bool {
        !self.dirty.is_empty() || self.all.len() > self.known
    }

    /// Between two barriers: writes what is new to the GPU.
    fn write(&mut self, c: &mut Commands) -> Result<()> {
        let each = std::mem::size_of::<T>() as u64;
        let bytes = self.all.len() as u64 * each;
        if self.buffer.is_none_or(|b| b.size < bytes) {
            if let Some(old) = self.buffer.take() {
                c.gpu.destroy_buffer(&old);
            }
            self.buffer = Some(c.gpu.buffer((bytes + bytes / 4).max(4096), Memory::Gpu)?);
            self.known = 0;
        }
        let Some(buffer) = self.buffer else { return Ok(()) };
        // Many small pieces cost more than all of it.
        if self.dirty.len() * 3 > self.known {
            self.known = 0;
        }
        let known = self.known as u32;
        self.dirty.retain(|i| *i < known);
        let mut list = runs(&mut self.dirty);
        if self.all.len() > self.known {
            list.push((known, self.all.len() as u32 - known));
        }
        let room = c.room(list.iter().map(|r| r.1 as u64).sum::<u64>() * each)?;
        let (mut parts, mut at) = (Vec::with_capacity(list.len()), 0);
        for (from, count) in list {
            room.write(at, &self.all[from as usize..(from + count) as usize]);
            parts.push((at, from as u64 * each, count as u64 * each));
            at += count as u64 * each;
        }
        c.copy_parts(&room, &buffer, &parts);
        self.dirty.clear();
        self.known = self.steady;
        Ok(())
    }

    fn destroy(self, gpu: &mut Gpu) {
        self.buffer.iter().for_each(|b| gpu.destroy_buffer(b));
    }
}

/// Numbers as runs of neighbours: the first and how many. Small gaps are written along.
fn runs(all: &mut Vec<u32>) -> Vec<(u32, u32)> {
    all.sort_unstable();
    all.dedup();
    let mut out: Vec<(u32, u32)> = Vec::new();
    for &i in all.iter() {
        match out.last_mut() {
            Some((first, count)) if i <= *first + *count + 3 => *count = i - *first + 1,
            _ => out.push((i, 1)),
        }
    }
    out
}

/// Where each part of some things was in the last picture, by the index of the entity.
#[derive(Default)]
struct Past {
    of: BTreeMap<u32, (u32, u32, u32)>,
    rows: Vec<Rows>,
}

impl Past {
    fn clear(&mut self) {
        (self.of.clear(), self.rows.clear());
    }

    fn put(&mut self, entity: Entity, rows: impl Iterator<Item = Rows>) {
        let first = self.rows.len();
        self.rows.extend(rows);
        self.of.insert(entity.index, (entity.generation, first as u32, (self.rows.len() - first) as u32));
    }

    fn get(&self, entity: Entity, part: u32, count: u32) -> Option<Rows> {
        let (generation, first, had) = *self.of.get(&entity.index)?;
        (generation == entity.generation && had == count).then(|| self.rows[(first + part) as usize])
    }
}

#[derive(Default)]
pub(crate) struct Kept {
    /// The scene that it follows, how far, and the stocks that it was made from.
    scene: u64,
    version: u64,
    stocks: u64,
    /// Something went wrong or is too different. It is made again.
    is_stale: bool,
    turn: u64,
    things: Vec<Thing>,
    slots: Vec<u32>,
    /// Free numbers in `things` by their shape.
    free: BTreeMap<u32, Vec<u32>>,
    gone: usize,
    forms: Vec<Option<Form>>,
    /// Shapes of what is broken.
    others: Vec<String>,
    /// Things that were written in the last picture. As far as the shaders know, they still move.
    warm: Vec<u32>,
    /// Those that need work in each picture.
    lively: Vec<u32>,
    broken: Vec<u32>,
    past: Past,
    next_past: Past,
    instances: Shelf<Instance>,
    pub owners: Vec<Entity>,
    chunks: Shelf<Chunk>,
    steady_clusters: u32,
    pub clusters: u32,
    meshes: Shelf<MeshData>,
    /// What rays hit of each of the steady meshes, or 0.
    structures: Vec<u64>,
    materials: Shelf<MaterialData>,
    sources: Vec<Source>,
    known: BTreeMap<Source, u32>,
    /// Materials with images, which may still be loading.
    pictured: Vec<u32>,
    /// The first of the ground's materials.
    first_look: Option<u32>,
    pub has_glass: bool,
    rays: Shelf<RayInstance>,
    ray_count: usize,
    ray_scene: Option<Structure>,
}

/// Where the lists are.
pub(crate) struct Addresses {
    pub instances: u64,
    pub chunks: u64,
    pub meshes: u64,
    pub materials: u64,
    pub chunk_count: u32,
}

fn size_of(m: &Mat4) -> f32 {
    [m.x, m.y, m.z].iter().map(|a| a.xyz().length()).fold(0.0, f32::max)
}

/// One for the structure of the whole scene. It isn't there for rays if it has no size, since its matrix can't be
/// turned round then, or if `structure` is 0.
pub(crate) fn ray_instance(structure: u64, rows: &Rows, number: u32, material: &MaterialData) -> RayInstance {
    let [a, b, c] = rows.map(|r| Vec3::new(r.x, r.y, r.z));
    let is_flat = a.dot(b.cross(c)).abs() < 1e-12;
    let is_holed = material.flags & (HOLES | THIN) != 0 || material.clear > 0.5;
    RayInstance {
        rows: rows.map(|r| r.to_array()),
        number_mask: number & 0xff_ffff | 0xff00_0000,
        flags: if is_holed { RayInstance::HOLED } else { RayInstance::FLAGS },
        structure: if is_flat { 0 } else { structure },
    }
}

impl Kept {
    /// Takes in what is different in the scene. `starts` forgets where things were in the last picture.
    pub fn follow(&mut self, r: &mut Renderer, scene: &Scene, part: f32, starts: bool) {
        self.instances.all.truncate(self.instances.steady);
        self.chunks.all.truncate(self.chunks.steady);
        self.meshes.all.truncate(self.meshes.steady);
        self.rays.all.truncate(self.rays.steady);
        self.owners.truncate(self.instances.steady);
        self.clusters = self.steady_clusters;
        self.turn += 1;
        std::mem::swap(&mut self.past, &mut self.next_past);
        self.next_past.clear();
        self.broken.clear();
        r.library.each_broken(|b| if r.stocks.contains_key(&b.shape) { self.broken.push(b.entity.index) });

        let is_known = !starts && !self.is_stale && self.scene == scene.number && self.stocks == r.stock_changes;
        let has_room = self.gone * 4 <= self.things.len() + 1024;
        match scene.changes_since(self.version).filter(|_| is_known && has_room) {
            Some(all) => {
                let mut moved = std::mem::take(&mut self.warm);
                let mut restyled = Vec::new();
                for changes in all {
                    changes.gone.iter().for_each(|i| self.remove(*i));
                    for i in &changes.born {
                        self.enlist(*i);
                    }
                    moved.extend(changes.moved.iter().filter_map(|i| self.thing(*i)));
                    restyled.extend_from_slice(&changes.restyled);
                    changes.retinted.iter().for_each(|m| self.retint(r, scene, *m));
                }
                moved.extend(scene.moving().iter().filter_map(|i| self.thing(*i)));
                restyled.into_iter().for_each(|i| self.restyle(r, scene, i));
                moved.into_iter().for_each(|n| self.shift(scene, n, part));
            }
            None => self.start(scene, r.stock_changes, !starts),
        }
        self.version = scene.version;
        for i in std::mem::take(&mut self.broken) {
            if self.thing(i).is_some() {
                self.remove(i);
                self.enlist(i);
            }
            self.broken.push(i);
        }
        self.settle(r, scene, part);
    }

    /// Forgets everything but where things were.
    fn start(&mut self, scene: &Scene, stocks: u64, knows_before: bool) {
        if knows_before {
            for thing in self.things.iter().filter(|t| t.shape != NONE_U32) {
                let count = self.forms[thing.shape as usize].as_ref().map_or(0, |f| f.parts.len());
                self.past.put(thing.entity, self.instances.all[thing.first as usize..][..count].iter().map(|i| i.rows));
            }
        } else {
            self.past.clear();
        }
        (self.scene, self.stocks, self.is_stale, self.gone) = (scene.number, stocks, false, 0);
        (self.things.clear(), self.slots.clear(), self.free.clear(), self.forms.clear(), self.warm.clear(), self.lively.clear());
        (self.instances.clear(), self.chunks.clear(), self.meshes.clear(), self.materials.clear(), self.rays.clear());
        (self.owners.clear(), self.structures.clear(), self.sources.clear(), self.known.clear(), self.pictured.clear(), self.others.clear());
        (self.steady_clusters, self.clusters, self.first_look, self.has_glass, self.ray_count) = (0, 0, None, false, usize::MAX);
        for item in &scene.things.items {
            self.enlist(item.entity.index);
        }
    }

    fn slot(&self, index: u32) -> u32 {
        self.slots.get(index as usize).copied().unwrap_or(EMPTY)
    }

    fn thing(&self, index: u32) -> Option<u32> {
        self.slot(index).checked_sub(2)
    }

    /// It gets its place in `settle`.
    fn enlist(&mut self, index: u32) {
        if self.slots.len() <= index as usize {
            self.slots.resize(index as usize + 1, EMPTY);
        }
        if self.slots[index as usize] == EMPTY {
            self.slots[index as usize] = LIVELY;
            self.lively.push(index);
        }
    }

    fn remove(&mut self, index: u32) {
        match self.slot(index) {
            EMPTY => return,
            LIVELY => self.lively.retain(|i| *i != index),
            n => {
                let thing = &mut self.things[n as usize - 2];
                let shape = std::mem::replace(&mut thing.shape, NONE_U32);
                let (mut chunk, first, entity) = (thing.first_chunk, thing.first, thing.entity);
                let Some(Some(form)) = self.forms.get(shape as usize) else { return };
                self.past.put(entity, self.instances.all[first as usize..][..form.parts.len()].iter().map(|i| i.rows));
                for (k, part) in form.parts.iter().enumerate() {
                    for _ in 0..part.clusters.div_ceil(64) {
                        self.chunks.all[chunk as usize].count = 0;
                        self.chunks.dirty.push(chunk);
                        chunk += 1;
                    }
                    self.steady_clusters -= part.clusters;
                    self.clusters -= part.clusters;
                    self.rays.all[first as usize + k].structure = 0;
                    self.rays.dirty.push(first + k as u32);
                }
                self.gone += 1;
                self.free.entry(shape).or_default().push(n - 2);
            }
        }
        self.slots[index as usize] = EMPTY;
    }

    fn form(&mut self, r: &Renderer, scene: &Scene, shape: u32) -> bool {
        let n = shape as usize;
        if self.forms.len() <= n {
            self.forms.resize_with(n + 1, || None);
        }
        if self.forms[n].is_some() {
            return true;
        }
        let Some(stock) = r.stocks.get(&scene.things.shapes[n]) else { return false };
        let mut pose = Pose::default();
        stock.model.rig.rest(&stock.model.cooked, &mut pose);
        let parts = stock.meshes.iter().map(|m| Part { at: pose.world[m.part.node_index as usize], clusters: m.part.cluster_count, own: m.part.material_index });
        self.forms[n] = Some(Form { first_mesh: self.meshes.all.len() as u32, parts: parts.collect(), bends: stock.meshes.iter().any(|m| m.bends()) });
        self.structures.extend(stock.meshes.iter().map(|m| m.structure.map_or(0, |s| s.address)));
        self.meshes.all.extend(stock.meshes.iter().map(|m| m.data));
        self.meshes.steady = self.meshes.all.len();
        true
    }

    /// Finds a place for everything new that stays as it is. The rest is lively.
    fn settle(&mut self, r: &mut Renderer, scene: &Scene, part: f32) {
        let mut list = std::mem::take(&mut self.lively);
        list.retain(|index| {
            let Some(item) = scene.things.get(*index) else {
                self.slots[*index as usize] = EMPTY;
                return false;
            };
            if !self.form(r, scene, item.shape) || item.animation.is_some() || self.broken.binary_search(index).is_ok() {
                return true;
            }
            let form = self.forms[item.shape as usize].take();
            let Some(form) = form else { return true };
            let place = scene.place(item.entity, part).filter(|_| !form.bends);
            if let Some(place) = place {
                self.add(r, scene, item.entity, item.shape, &form, place.matrix());
            }
            self.forms[item.shape as usize] = Some(form);
            place.is_none()
        });
        self.lively = list;
    }

    fn add(&mut self, r: &mut Renderer, scene: &Scene, entity: Entity, shape: u32, form: &Form, matrix: Mat4) {
        let Some(item) = scene.things.get(entity.index) else { return };
        let old = self.free.get_mut(&shape).and_then(|f| f.pop());
        let (number, first, mut chunk) = match old {
            Some(n) => {
                self.gone -= 1;
                let thing = &mut self.things[n as usize];
                (thing.entity, thing.shape) = (entity, shape);
                (n, thing.first, thing.first_chunk)
            }
            None => {
                let (first, first_chunk) = (self.instances.all.len() as u32, self.chunks.all.len() as u32);
                self.things.push(Thing { entity, shape, first, first_chunk, touched: 0 });
                (self.things.len() as u32 - 1, first, first_chunk)
            }
        };
        self.slots[entity.index as usize] = number + 2;
        let count = form.parts.len() as u32;
        let mut is_warm = false;
        for (k, part) in form.parts.iter().enumerate() {
            let at = matrix * part.at;
            let rows = crate::data::rows(&at);
            let before = self.past.get(entity, k as u32, count).unwrap_or(rows);
            is_warm |= before != rows;
            let source = source_of(scene, item.material, shape, part.own);
            let material = self.material(r, scene, source);
            let (i, mesh) = (first + k as u32, form.first_mesh + k as u32);
            let new = Instance { rows, before, mesh, material, entity: entity.index, size: size_of(&at), flags: if item.is_still { STILL } else { 0 } };
            let ray = ray_instance(self.structures[mesh as usize], &rows, i, &self.materials.all[material as usize]);
            if old.is_some() {
                (self.instances.all[i as usize], self.owners[i as usize], self.rays.all[i as usize]) = (new, entity, ray);
                self.instances.dirty.push(i);
                self.rays.dirty.push(i);
            } else {
                self.instances.all.push(new);
                self.owners.push(entity);
                self.rays.all.push(ray);
            }
            for from in (0..part.clusters).step_by(64) {
                let new = Chunk { instance: i, first: from, count: (part.clusters - from).min(64) };
                if old.is_some() {
                    self.chunks.all[chunk as usize] = new;
                    self.chunks.dirty.push(chunk);
                } else {
                    self.chunks.all.push(new);
                }
                chunk += 1;
            }
            self.steady_clusters += part.clusters;
            self.clusters += part.clusters;
        }
        (self.instances.steady, self.chunks.steady, self.rays.steady) = (self.instances.all.len(), self.chunks.all.len(), self.rays.all.len());
        if is_warm {
            self.warm.push(number);
        }
    }

    /// Puts a thing where it is now.
    fn shift(&mut self, scene: &Scene, number: u32, part: f32) {
        let thing = &mut self.things[number as usize];
        if std::mem::replace(&mut thing.touched, self.turn) == self.turn || thing.shape == NONE_U32 {
            return;
        }
        let Some(Some(form)) = self.forms.get(thing.shape as usize) else { return };
        let Some(place) = scene.place(thing.entity, part) else { return };
        let matrix = place.matrix();
        let mut has_moved = false;
        for (k, part) in form.parts.iter().enumerate() {
            let at = matrix * part.at;
            let rows = crate::data::rows(&at);
            let i = thing.first as usize + k;
            let old = &mut self.instances.all[i];
            if old.before == old.rows && old.rows == rows {
                continue;
            }
            if old.rows != rows {
                self.rays.all[i] = ray_instance(self.structures[old.mesh as usize], &rows, i as u32, &self.materials.all[old.material as usize]);
                self.rays.dirty.push(i as u32);
                has_moved = true;
            }
            (old.before, old.rows, old.size) = (old.rows, rows, size_of(&at));
            self.instances.dirty.push(i as u32);
        }
        if has_moved {
            self.warm.push(number);
        }
    }

    fn restyle(&mut self, r: &mut Renderer, scene: &Scene, index: u32) {
        let (Some(number), Some(item)) = (self.thing(index), scene.things.get(index)) else { return };
        let (shape, first) = (self.things[number as usize].shape, self.things[number as usize].first as usize);
        let Some(form) = self.forms[shape as usize].take() else { return };
        for (k, part) in form.parts.iter().enumerate() {
            let material = self.material(r, scene, source_of(scene, item.material, shape, part.own));
            let i = first + k;
            let instance = &mut self.instances.all[i];
            (instance.material, instance.flags) = (material, if item.is_still { STILL } else { 0 });
            self.instances.dirty.push(i as u32);
            self.see_through(i);
        }
        self.forms[shape as usize] = Some(form);
    }

    /// Tells the rays whether they have to look for holes in this instance.
    fn see_through(&mut self, i: usize) {
        let (instance, old) = (&self.instances.all[i], &self.rays.all[i]);
        let structure = if old.structure == 0 { 0 } else { self.structures[instance.mesh as usize] };
        let new = ray_instance(structure, &instance.rows, i as u32, &self.materials.all[instance.material as usize]);
        if new.flags != old.flags {
            self.rays.all[i] = new;
            self.rays.dirty.push(i as u32);
        }
    }

    fn name<'a>(&'a self, scene: &'a Scene, shape: u32) -> &'a str {
        match shape {
            NONE_U32 => "",
            n if n & OTHER != 0 => &self.others[(n & !OTHER) as usize],
            n => &scene.things.shapes[n as usize],
        }
    }

    /// A number like those of the scene's shapes for one that isn't in the scene.
    pub fn other_shape(&mut self, name: &str) -> u32 {
        let known = self.others.iter().position(|o| o == name);
        OTHER | known.unwrap_or_else(|| {
            self.others.push(name.to_string());
            self.others.len() - 1
        }) as u32
    }

    /// The number of a material in the list. New ones are made.
    pub fn material(&mut self, r: &mut Renderer, scene: &Scene, source: Source) -> u32 {
        if let Some(number) = self.known.get(&source) {
            return *number;
        }
        let number = self.materials.all.len() as u32;
        let (data, has_images) = r.material(scene, source, self.name(scene, source.1));
        self.has_glass |= data.clear > 0.0;
        self.materials.all.push(data);
        self.materials.steady = self.materials.all.len();
        self.sources.push(source);
        self.known.insert(source, number);
        if has_images {
            self.pictured.push(number);
        }
        number
    }

    /// The number of a mesh of this shape that doesn't bend.
    pub fn mesh(&self, shape: u32, number: u32) -> u32 {
        self.forms.get(shape as usize).and_then(|f| f.as_ref()).map_or(0, |f| f.first_mesh + number)
    }

    /// Makes one of the scene's materials again.
    fn retint(&mut self, r: &mut Renderer, scene: &Scene, chosen: u32) {
        let all: Vec<(Source, u32)> = self.known.range((chosen, 0, 0)..=(chosen, u32::MAX, u32::MAX)).map(|(s, n)| (*s, *n)).collect();
        for (source, number) in all {
            let (new, has_images) = r.material(scene, source, self.name(scene, source.1));
            if has_images && !self.pictured.contains(&number) {
                self.pictured.push(number);
            }
            self.put_material(number, new);
        }
    }

    fn put_material(&mut self, number: u32, new: MaterialData) {
        let old = std::mem::replace(&mut self.materials.all[number as usize], new);
        if old == new {
            return;
        }
        self.materials.dirty.push(number);
        self.has_glass |= new.clear > 0.0;
        if old.flags != new.flags || old.clear != new.clear {
            for i in 0..self.instances.steady {
                if self.instances.all[i].material == number {
                    self.see_through(i);
                }
            }
        }
    }

    /// Asks again for materials with images. They change when an image has arrived, and asking keeps the image.
    pub fn refresh(&mut self, r: &mut Renderer, scene: &Scene) {
        let list = std::mem::take(&mut self.pictured);
        for number in &list {
            let source = self.sources[*number as usize];
            // Another one of the scene's materials may have the number of an old one.
            if (source.0 as usize) < scene.things.materials.len() {
                let (new, _) = r.material(scene, source, self.name(scene, source.1));
                self.put_material(*number, new);
            }
        }
        self.pictured = list;
    }

    /// The number that the first of the ground's materials has or will have.
    pub fn first_look(&self) -> u32 {
        self.first_look.unwrap_or(self.materials.all.len() as u32)
    }

    pub fn instance_count(&self) -> u32 {
        self.instances.all.len() as u32
    }

    /// Puts the ground's materials behind each other. Gives the number of the first.
    pub fn look(&mut self, all: &[MaterialData]) -> u32 {
        let first = *self.first_look.get_or_insert(self.materials.all.len() as u32);
        for (number, new) in (first..).zip(all) {
            if number as usize == self.materials.all.len() {
                self.materials.all.push(*new);
                self.sources.push((NONE_U32, 0, 0));
            }
            self.put_material(number, *new);
        }
        self.materials.steady = self.materials.all.len();
        first
    }

    /// Those that `add_lively` and `push` have to add in each picture.
    pub fn lively(&self) -> Vec<u32> {
        self.lively.clone()
    }

    pub fn before(&self, entity: Entity, part: u32, count: u32) -> Option<Rows> {
        self.past.get(entity, part, count)
    }

    /// Where the parts of a lively one are now, for the next picture.
    pub fn remember(&mut self, entity: Entity, rows: &[Rows]) {
        self.next_past.put(entity, rows.iter().copied());
    }

    /// A mesh for this picture only.
    pub fn push_mesh(&mut self, mesh: MeshData) -> u32 {
        self.meshes.all.push(mesh);
        self.meshes.all.len() as u32 - 1
    }

    /// Something for this picture only. Gives its number.
    pub fn push(&mut self, instance: Instance, owner: Entity, clusters: u32) -> u32 {
        let number = self.instances.all.len() as u32;
        self.chunks.all.extend((0..clusters).step_by(64).map(|first| Chunk { instance: number, first, count: (clusters - first).min(64) }));
        self.clusters += clusters;
        self.instances.all.push(instance);
        self.owners.push(owner);
        number
    }

    pub fn data_of(&self, material: u32) -> &MaterialData {
        &self.materials.all[material as usize]
    }

    /// Writes what is new to the GPU.
    pub fn upload(&mut self, c: &mut Commands) -> Result<Addresses> {
        c.barrier(Commands::ALL, Commands::COPY);
        self.instances.write(c)?;
        self.chunks.write(c)?;
        self.meshes.write(c)?;
        self.materials.write(c)?;
        c.barrier(Commands::COPY, Commands::ALL);
        Ok(Addresses {
            instances: self.instances.address(),
            chunks: self.chunks.address(),
            meshes: self.meshes.address(),
            materials: self.materials.address(),
            chunk_count: self.chunks.all.len() as u32,
        })
    }

    /// The structure that rays run through, with those of `lively` behind the ones that stay.
    pub fn build_rays(&mut self, c: &mut Commands, lively: &[RayInstance]) -> Result<u64> {
        if !c.gpu.has_ray_query {
            self.rays.dirty.clear();
            return Ok(0);
        }
        self.rays.all.extend_from_slice(lively);
        let count = self.rays.all.len();
        if self.rays.has_news() || self.ray_count != count || self.ray_scene.is_none() {
            c.barrier(Commands::ALL, Commands::COPY);
            self.rays.write(c)?;
            c.barrier(Commands::COPY, Commands::RAYS);
            c.barrier(Commands::RAYS | Commands::COMPUTE | Commands::RASTER, Commands::RAYS);
            let mut scene = [(Geometry::Instances { data: self.rays.address(), count: count as u32 }, self.ray_scene.take())];
            c.build(&mut scene, true)?;
            (self.ray_scene, self.ray_count) = (scene[0].1, count);
            c.barrier(Commands::RAYS, Commands::COMPUTE | Commands::RASTER);
        }
        Ok(self.ray_scene.map_or(0, |s| s.address))
    }

    /// After something went wrong.
    pub fn spoil(&mut self) {
        self.is_stale = true;
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        self.instances.destroy(gpu);
        self.chunks.destroy(gpu);
        self.meshes.destroy(gpu);
        self.materials.destroy(gpu);
        self.rays.destroy(gpu);
        self.ray_scene.into_iter().for_each(|s| gpu.destroy_structure(s));
    }
}

/// The part's own material counts only if nobody has chosen another for the whole thing.
pub(crate) fn source_of(scene: &Scene, material: u32, shape: u32, own: u32) -> Source {
    if own == NONE_U32 || scene.things.tints[material as usize].is_none() { (material, NONE_U32, NONE_U32) } else { (material, shape, own) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::things::tests::{change, world, Dice};
    use crate::{Eye, Targets};
    use std::collections::BTreeMap;

    /// Everything about one part that is drawn, without the numbers of places in lists.
    type Seen = (Rows, f32, u32, MaterialData, u64, Vec<(u32, u32)>, Option<([[f32; 4]; 3], u32, u64)>);

    fn seen(kept: &Kept) -> BTreeMap<(Entity, u32), Vec<Seen>> {
        let mut chunks: BTreeMap<u32, Vec<(u32, u32)>> = BTreeMap::new();
        for chunk in kept.chunks.all.iter().filter(|c| c.count > 0) {
            chunks.entry(chunk.instance).or_default().push((chunk.first, chunk.count));
        }
        // A thing without a size isn't in the list if it bends.
        let rays: BTreeMap<u32, _> = kept.rays.all.iter().filter(|r| r.structure != 0).map(|r| (r.number_mask & 0xff_ffff, (r.rows, r.flags, r.structure))).collect();
        let mut out: BTreeMap<_, Vec<Seen>> = BTreeMap::new();
        for (i, instance) in kept.instances.all.iter().enumerate() {
            let Some(chunks) = chunks.remove(&(i as u32)) else {
                assert!(!rays.contains_key(&(i as u32)), "rays hit what isn't drawn");
                continue;
            };
            let mesh = &kept.meshes.all[instance.mesh as usize];
            assert_eq!(kept.owners[i].index, instance.entity);
            out.entry((kept.owners[i], 0)).or_default().push((instance.rows, instance.size, instance.flags, kept.materials.all[instance.material as usize], mesh.clusters, chunks, rays.get(&(i as u32)).copied()));
        }
        assert!(chunks.is_empty(), "clusters of nothing");
        out
    }

    fn is_on_gpu<T: Copy>(gpu: &mut Gpu, shelf: &Shelf<T>, name: &str) {
        let Some(from) = &shelf.buffer else { return };
        let words = shelf.all.len() * std::mem::size_of::<T>() / 4;
        let to = gpu.buffer((words as u64 * 4).max(16), Memory::Readback).unwrap();
        gpu.now(|c| {
            c.barrier(Commands::ALL, Commands::COPY);
            c.copy_buffer(from, &to, words as u64 * 4);
            Ok(())
        }).unwrap();
        let there: Vec<u32> = to.read(0, words);
        let here = unsafe { std::slice::from_raw_parts(shelf.all.as_ptr() as *const u32, words) };
        assert!(there == here, "the GPU has other {name}");
        gpu.destroy_buffer(&to);
    }

    /// A view that follows draws the same as one that has just begun, and the GPU knows it.
    #[test]
    fn following_draws_the_same() {
        let mut gpu = match Gpu::new(&aero_gpu::Options { validate: std::env::var("AERO_VALIDATE").is_ok(), ..Default::default() }) { Ok(gpu) => gpu, Err(why) => {
            println!("no GPU to test with: {why}");
            return;
        }};
        let shaders = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders");
        let mut r = Renderer::new(&mut gpu, &shaders).unwrap();
        let mut targets = Targets::new(&mut gpu, [32, 32], 1.0).unwrap();
        let (mut world, mut dice, mut scene) = (world(), Dice(3), Scene::new());
        // Unknown ones are never drawn.
        let shapes = ["box", "plane", "nothing", "chair", "lamp"];
        let mut turns = 0;
        for round in 0..400 {
            for _ in 0..dice.below(3) {
                for _ in 0..dice.below(7) {
                    change(&mut world, &mut dice, 60, &shapes);
                }
                world.tick += (dice.below(4) != 0) as u64;
                scene.update(&world, 0.02);
            }
            if round % 100 == 99 {
                r.stock_changes += 1;
            }
            let part = dice.below(3) as f32 * 0.5;
            let mut draw = |gpu: &mut Gpu, targets: &mut Targets| {
                let mut c = gpu.begin().unwrap();
                r.draw(&mut c, targets, &scene, &Eye::default_view(), part, 0.02).unwrap();
                c.submit().unwrap();
            };
            draw(&mut gpu, &mut targets);
            let mut fresh = Targets::new(&mut gpu, [32, 32], 1.0).unwrap();
            draw(&mut gpu, &mut fresh);
            let kept = &targets.kept;
            assert_eq!(seen(kept), seen(&fresh.kept), "round {round}");
            assert_eq!(kept.clusters, fresh.kept.clusters);
            assert_eq!(kept.chunks.all.iter().map(|c| c.count).sum::<u32>(), kept.clusters);
            turns += (kept.gone > 0) as u32;
            if round % 4 == 0 {
                is_on_gpu(&mut gpu, &kept.instances, "instances");
                is_on_gpu(&mut gpu, &kept.chunks, "chunks");
                is_on_gpu(&mut gpu, &kept.meshes, "meshes");
                is_on_gpu(&mut gpu, &kept.materials, "materials");
                is_on_gpu(&mut gpu, &kept.rays, "rays");
            }
            fresh.destroy(&mut gpu);
        }
        assert!(turns > 100, "too little went away to say anything");
        targets.destroy(&mut gpu);
        r.destroy(&mut gpu);
    }

    #[test]
    fn runs_hold_every_number_once() {
        let mut all: Vec<u32> = (0..400).map(|i| i * i % 1009).collect();
        let runs = runs(&mut all);
        assert!(runs.windows(2).all(|w| w[0].0 + w[0].1 + 3 < w[1].0), "{runs:?}");
        assert!(all.iter().all(|i| runs.iter().filter(|(f, n)| (*f..f + n).contains(i)).count() == 1));
    }
}
