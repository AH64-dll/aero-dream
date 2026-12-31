//! What one view draws, kept on the GPU from picture to picture. Things that nobody changed cost nothing: only those
//! that moved, came, went or look different are written again. What bends, plays a clip or lies in pieces comes
//! behind them, new in each picture.
use crate::data::{Chunk, Instance, MaterialData, MeshData, Rows, HOLES, STILL, THIN};
use crate::draw::Renderer;
use crate::library::Broken;
use crate::plain_work::Shape;
use crate::pose::Pose;
use crate::scene::Scene;
use crate::shelf::Shelf;
use crate::things::Item;
use crate::Result;
use aero_assets::NONE_U32;
use aero_gpu::{Commands, Geometry, Gpu, Instance as RayInstance, Structure};
use aero_math::{Mat4, Vec3};
use aero_world::Entity;
use std::collections::BTreeMap;
use std::rc::Rc;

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
    /// For something in pieces: which state of it was drawn, or 0 if it still moved then.
    stamp: u64,
}

/// A mesh of a shape.
struct Part {
    /// Where it is in the shape.
    at: Mat4,
    clusters: u32,
    /// Its material in the model's file.
    own: u32,
    /// The part of the model that it moves with.
    node: u32,
}

/// What all things with one shape have in common.
struct Form {
    first_mesh: u32,
    parts: Vec<Part>,
    bends: bool,
}

/// Pictures after which something that moved counts as still again.
const REST: u64 = 40;
/// In `Kept::slots`: nothing, one that is new in each picture, or else the number of the thing plus 2.
const EMPTY: u32 = 0;
const LIVELY: u32 = 1;
/// Marks numbers in `Kept::others`.
const OTHER: u32 = 1 << 31;
/// Stands for the shapes of all broken things, whose materials say so (see RAW).
const BROKEN: u32 = NONE_U32 - 1;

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
    /// Whether what it knows is for rays.
    traced: bool,
    turn: u64,
    /// The picture in which everything was taken in.
    first_turn: u64,
    things: Vec<Thing>,
    slots: Vec<u32>,
    /// Free numbers in `things` by their shape.
    free: BTreeMap<u32, Vec<u32>>,
    gone: usize,
    forms: BTreeMap<u32, Rc<Form>>,
    /// Shapes of what is broken.
    others: Vec<String>,
    /// Things that were written in the last picture. As far as the shaders know, they still move.
    warm: Vec<u32>,
    /// Those that need work in each picture.
    lively: Vec<u32>,
    /// What lies in pieces, and which of those are drawn piece by piece.
    broken: Vec<u32>,
    scattered: Vec<u32>,
    /// Those whose joints physics moves.
    limp: Vec<u32>,
    past: Past,
    next_past: Past,
    instances: Shelf<Instance>,
    pub owners: Vec<Entity>,
    chunks: Shelf<Chunk>,
    steady_clusters: u32,
    pub clusters: u32,
    meshes: Shelf<MeshData>,
    /// The same for the processor, if it draws them.
    pub shapes: Vec<Shape>,
    /// Something that never moves by itself came, went or was moved.
    has_new_still: std::cell::Cell<bool>,
    /// For each steady instance the picture in which it moved last, or 0 if it has been still for a while.
    restless: Vec<u64>,
    /// What rays hit of each of the steady meshes, or 0.
    structures: Vec<u64>,
    /// The same for rays that needn't be exact, if it has leaves, or 0.
    rough: Vec<u64>,
    /// And for exact ones, if its leaves could be cut out.
    cuts: Vec<u64>,
    /// Instances with leaves. `is_replanted` asks for a new list.
    leafy: Vec<u32>,
    is_replanted: bool,
    /// What rays hit of leaves instead of the exact ones, as in the last picture.
    leaves: Vec<RayInstance>,
    materials: Shelf<MaterialData>,
    sources: Vec<Source>,
    known: BTreeMap<Source, u32>,
    /// The materials of plants, by shape and part.
    plants: BTreeMap<(&'static str, u32), u32>,
    /// Materials with images, which may still be loading.
    pictured: Vec<u32>,
    /// `changes` of the images when all of those were asked for, and who is next to ask anyway.
    asked: (u64, usize),
    /// The first of the ground's materials.
    first_look: Option<u32>,
    /// When its last picture was, for leaves in the wind.
    pub leaf_time: Option<f32>,
    pub has_glass: bool,
    /// Some material has a coat, fuzz or wax.
    pub has_rich: bool,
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
/// The kinds of rays: those that go exactly where eyes and the sun look, those that look for glass, and those that only
/// want to know how much light comes from everywhere. The last ones meet leaves without holes.
pub(crate) const EXACT_RAYS: u32 = 1;
pub(crate) const GLASS_RAYS: u32 = 2;
pub(crate) const ROUGH_RAYS: u32 = 4;
/// Marks numbers of instances whose leaves were cut out. Matches trace.glsl.
pub(crate) const CUT: u32 = 1 << 23;
/// Metres in which the shadows of trees that stand by themselves show every leaf.
const EXACT_LEAVES: f32 = 30.0;

/// Whether rays have to look for holes in it. Without a picture, nothing can have any.
fn lets_rays_in(material: &MaterialData) -> bool {
    material.flags & (HOLES | THIN) != 0 && (material.images[0] != 0 || material.color.w < 1.0) || material.clear > 0.5
}

pub(crate) fn ray_instance(structure: u64, rows: &Rows, number: u32, material: &MaterialData) -> RayInstance {
    let [a, b, c] = rows.map(|r| Vec3::new(r.x, r.y, r.z));
    let is_flat = a.dot(b.cross(c)).abs() < 1e-12;
    let (is_glass, is_holed) = (material.clear > 0.5, lets_rays_in(material));
    // Rays that go through glass anyway never even meet it. Matches trace.glsl.
    let mask = if is_glass { GLASS_RAYS } else { EXACT_RAYS | ROUGH_RAYS };
    RayInstance {
        rows: rows.map(|r| r.to_array()),
        number_mask: number & 0xff_ffff | mask << 24,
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
        self.shapes.truncate(self.meshes.steady);
        self.rays.all.truncate(self.rays.steady);
        self.owners.truncate(self.instances.steady);
        self.clusters = self.steady_clusters;
        self.turn += 1;
        std::mem::swap(&mut self.past, &mut self.next_past);
        self.next_past.clear();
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
        let library = r.library.clone();
        self.broken.clear();
        library.each_broken(|b| if r.stocks.contains_key(&b.shape) {
            self.broken.push(b.entity.index);
            self.scatter(r, scene, b, part);
        });
        // Something may be whole again.
        self.scattered.sort_unstable();
        self.scattered.dedup();
        for i in std::mem::take(&mut self.scattered) {
            if self.broken.binary_search(&i).is_ok() {
                self.scattered.push(i);
            } else if self.is_scattered(i) {
                self.remove(i);
                self.enlist(i);
            }
        }
        library.limp(&mut self.limp);
        for k in 0..self.limp.len() {
            let index = self.limp[k];
            if self.thing(index).is_some() {
                self.remove(index);
                self.enlist(index);
            }
        }
        let mut posed = Vec::new();
        library.posed_or_attached(&mut posed);
        for index in posed {
            if self.thing(index).is_some() {
                self.remove(index);
                self.enlist(index);
            }
        }
        self.settle(r, scene, part);
        // Things come to rest one after the other, and each time all shadows are drawn again.
        if self.turn % REST == 0 {
            let old = self.turn.saturating_sub(REST);
            for (i, t) in self.restless.iter_mut().enumerate().filter(|(_, t)| **t != 0 && **t <= old) {
                *t = 0;
                let is_seen = self.instances.all.get(i).is_some_and(|i| i.flags & STILL != 0 && i.size > 0.0);
                self.has_new_still.set(self.has_new_still.get() || is_seen);
            }
        }
    }

    fn is_scattered(&self, index: u32) -> bool {
        self.thing(index).is_some_and(|n| self.things[n as usize].shape & OTHER != 0)
    }

    /// Draws every piece of something broken where it is.
    fn scatter(&mut self, r: &mut Renderer, scene: &Scene, b: &Broken, part: f32) {
        let index = b.entity.index;
        let Some(item) = scene.things.get(index).filter(|i| i.entity == b.entity) else { return };
        let shape = self.other_shape(&b.shape);
        let Some(form) = self.form(r, scene, shape) else { return };
        if let Some(n) = self.thing(index) {
            if self.things[n as usize].shape == shape {
                self.shift_pieces(n, b, &form, part);
                return;
            }
        }
        self.remove(index);
        if form.bends {
            self.enlist(index);
            return;
        }
        self.add(r, scene, item, shape, &form, &|node| b.piece((node as usize).wrapping_sub(1), part));
        self.scattered.push(index);
    }

    fn shift_pieces(&mut self, number: u32, b: &Broken, form: &Form, part: f32) {
        let thing = &mut self.things[number as usize];
        if thing.stamp == b.stamp && !b.moves {
            return;
        }
        let first = thing.first;
        let mut has_moved = false;
        for (k, part_of) in form.parts.iter().enumerate() {
            let at = b.piece((part_of.node as usize).wrapping_sub(1), part);
            has_moved |= self.put(first as usize + k, &at);
        }
        // One more look after the last movement.
        self.things[number as usize].stamp = if has_moved || b.moves { 0 } else { b.stamp };
    }

    /// Moves one instance. True if it was somewhere else in the last picture.
    fn put(&mut self, i: usize, at: &Mat4) -> bool {
        let rows = crate::data::rows(at);
        let old = &mut self.instances.all[i];
        if old.before == old.rows && old.rows == rows {
            return false;
        }
        let has_moved = old.rows != rows;
        if has_moved {
            if self.restless.len() <= i {
                self.restless.resize(i + 1, 0);
            }
            // Only the first move takes it away from what is still.
            let was_still = old.flags & STILL != 0 && self.restless[i] == 0;
            self.has_new_still.set(self.has_new_still.get() || was_still);
            self.restless[i] = self.turn;
            self.rays.all[i] = ray_instance(self.structures[old.mesh as usize], &rows, i as u32, &self.materials.all[old.material as usize]);
            self.rays.dirty.push(i as u32);
        }
        (old.before, old.rows, old.size) = (old.rows, rows, size_of(at));
        self.instances.dirty.push(i as u32);
        has_moved
    }

    /// Forgets everything but where things were.
    fn start(&mut self, scene: &Scene, stocks: u64, knows_before: bool) {
        if knows_before {
            for thing in self.things.iter().filter(|t| t.shape != NONE_U32) {
                let count = self.forms.get(&thing.shape).map_or(0, |f| f.parts.len());
                self.past.put(thing.entity, self.instances.all[thing.first as usize..][..count].iter().map(|i| i.rows));
            }
        } else {
            self.past.clear();
        }
        (self.scene, self.stocks, self.is_stale, self.gone) = (scene.number, stocks, false, 0);
        (self.things.clear(), self.slots.clear(), self.free.clear(), self.forms.clear(), self.warm.clear(), self.lively.clear(), self.scattered.clear());
        self.shapes.clear();
        (self.instances.clear(), self.chunks.clear(), self.meshes.clear(), self.materials.clear(), self.rays.clear());
        (self.owners.clear(), self.structures.clear(), self.rough.clear(), self.cuts.clear(), self.leaves.clear(), self.sources.clear(), self.known.clear(), self.plants.clear(), self.pictured.clear(), self.others.clear());
        (self.steady_clusters, self.clusters, self.first_look, self.ray_count) = (0, 0, None, usize::MAX);
        (self.first_turn, self.restless) = (self.turn, Vec::new());
        (self.has_glass, self.has_rich, self.is_replanted) = (false, false, true);
        for item in &scene.things.items {
            self.enlist(item.entity.index);
        }
    }

    fn is_leafy(&self, form: &Form) -> bool {
        self.rough[form.first_mesh as usize..][..form.parts.len()].iter().any(|r| *r != 0)
    }

    /// Whether something that never moves by itself is other than when this was last asked.
    pub fn has_new_still(&self) -> bool {
        self.has_new_still.replace(false)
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
                let Some(form) = self.forms.get(&shape).cloned() else { return };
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
                    // Where no list of clusters says that it is gone, its size does.
                    self.instances.all[first as usize + k].size = 0.0;
                    self.instances.dirty.push(first + k as u32);
                    self.rays.dirty.push(first + k as u32);
                }
                self.is_replanted |= self.is_leafy(&form);
                let was_still = |i: usize| self.restless.get(i).is_none_or(|t| *t == 0) && self.instances.all[i].flags & STILL != 0;
                let is_missed = (first as usize..first as usize + form.parts.len()).any(was_still);
                self.has_new_still.set(self.has_new_still.get() || is_missed);
                self.gone += 1;
                self.free.entry(shape).or_default().push(n - 2);
            }
        }
        self.slots[index as usize] = EMPTY;
    }

    fn form(&mut self, r: &Renderer, scene: &Scene, shape: u32) -> Option<Rc<Form>> {
        if let Some(known) = self.forms.get(&shape) {
            return Some(known.clone());
        }
        let stock = r.stocks.get(self.name(scene, shape))?;
        let mut pose = Pose::default();
        stock.model.rig.rest(&stock.model.cooked, &mut pose);
        let parts = stock.meshes.iter().map(|m| Part { at: pose.world[m.part.node_index as usize], clusters: m.part.cluster_count, own: m.part.material_index, node: m.part.node_index });
        let form = Rc::new(Form { first_mesh: self.meshes.all.len() as u32, parts: parts.collect(), bends: stock.meshes.iter().any(|m| m.bends()) });
        self.structures.extend(stock.meshes.iter().map(|m| m.structure.map_or(0, |s| s.address)));
        self.rough.extend(stock.meshes.iter().map(|m| m.leaves.map_or(0, |s| s.address)));
        self.cuts.extend(stock.meshes.iter().map(|m| m.cut.map_or(0, |s| s.address)));
        self.meshes.all.extend(stock.meshes.iter().map(|m| m.data));
        self.shapes.extend(stock.meshes.iter().filter_map(|m| m.lean.as_ref()).map(Shape::still));
        self.meshes.steady = self.meshes.all.len();
        self.forms.insert(shape, form.clone());
        Some(form)
    }

    /// Finds a place for everything new that stays as it is. The rest is lively.
    fn settle(&mut self, r: &mut Renderer, scene: &Scene, part: f32) {
        let mut list = std::mem::take(&mut self.lively);
        list.retain(|index| {
            let Some(item) = scene.things.get(*index) else {
                self.slots[*index as usize] = EMPTY;
                return false;
            };
            let Some(form) = self.form(r, scene, item.shape) else { return true };
            if form.bends || item.animation.is_some() || item.is_posed || self.broken.binary_search(index).is_ok() || self.limp.binary_search(index).is_ok() {
                return true;
            }
            let Some(place) = scene.place(item.entity, part) else { return true };
            let matrix = place.matrix();
            self.add(r, scene, item, item.shape, &form, &|_| matrix);
            false
        });
        self.lively = list;
    }

    /// `place` says where the node with this number is taken to.
    fn add(&mut self, r: &mut Renderer, scene: &Scene, item: &Item, shape: u32, form: &Form, place: &dyn Fn(u32) -> Mat4) {
        let entity = item.entity;
        if self.slots.len() <= entity.index as usize {
            self.slots.resize(entity.index as usize + 1, EMPTY);
        }
        let old = self.free.get_mut(&shape).and_then(|f| f.pop());
        let (number, first, mut chunk) = match old {
            Some(n) => {
                self.gone -= 1;
                let thing = &mut self.things[n as usize];
                (thing.entity, thing.shape, thing.stamp) = (entity, shape, 0);
                (n, thing.first, thing.first_chunk)
            }
            None => {
                let (first, first_chunk) = (self.instances.all.len() as u32, self.chunks.all.len() as u32);
                self.things.push(Thing { entity, shape, first, first_chunk, touched: 0, stamp: 0 });
                (self.things.len() as u32 - 1, first, first_chunk)
            }
        };
        self.slots[entity.index as usize] = number + 2;
        let count = form.parts.len() as u32;
        self.is_replanted |= self.is_leafy(form);
        // What comes while a game runs often moves at once, or is gone soon. At the start all is new anyway.
        let (is_start, end) = (self.first_turn == self.turn, (first + count) as usize);
        self.has_new_still.set(self.has_new_still.get() || item.is_still && is_start);
        self.restless.resize(self.restless.len().max(end), 0);
        self.restless[first as usize..end].fill(if is_start { 0 } else { self.turn });
        let mut is_warm = false;
        for (k, part) in form.parts.iter().enumerate() {
            let at = place(part.node) * part.at;
            let rows = crate::data::rows(&at);
            let before = self.past.get(entity, k as u32, count).unwrap_or(rows);
            is_warm |= before != rows;
            let source = source_of(scene, item.material, shape, part.own);
            let material = self.material(r, scene, source);
            let (i, mesh) = (first + k as u32, form.first_mesh + k as u32);
            let new = Instance { rows, before, mesh, material, entity: entity.index, size: size_of(&at), flags: (self.materials.all[material as usize].flags & crate::data::PROFILE) | if item.is_still { STILL } else { 0 }, sway: self.materials.all[material as usize].sway };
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
        // Pieces go their own ways.
        if thing.shape & OTHER != 0 {
            return;
        }
        let (first, entity) = (thing.first as usize, thing.entity);
        let Some(form) = self.forms.get(&thing.shape).cloned() else { return };
        let Some(place) = scene.place(entity, part) else { return };
        let matrix = place.matrix();
        let mut has_moved = false;
        for (k, part) in form.parts.iter().enumerate() {
            has_moved |= self.put(first + k, &(matrix * part.at));
        }
        if has_moved {
            self.warm.push(number);
        }
    }

    fn restyle(&mut self, r: &mut Renderer, scene: &Scene, index: u32) {
        let (Some(number), Some(item)) = (self.thing(index), scene.things.get(index)) else { return };
        let (shape, first) = (self.things[number as usize].shape, self.things[number as usize].first as usize);
        let Some(form) = self.forms.get(&shape).cloned() else { return };
        for (k, part) in form.parts.iter().enumerate() {
            let material = self.material(r, scene, source_of(scene, item.material, shape, part.own));
            let i = first + k;
            let instance = &mut self.instances.all[i];
            (instance.material, instance.flags) = (material, (self.materials.all[material as usize].flags & crate::data::PROFILE) | if item.is_still { STILL } else { 0 });
            instance.sway = self.materials.all[material as usize].sway;
            self.instances.dirty.push(i as u32);
            self.see_through(i);
        }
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
            BROKEN => "broken ",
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
        self.has_rich |= data.is_rich();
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
        self.forms.get(&shape).map_or(0, |f| f.first_mesh + number)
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

    pub(crate) fn put_material(&mut self, number: u32, new: MaterialData) {
        let old = std::mem::replace(&mut self.materials.all[number as usize], new);
        if old == new {
            return;
        }
        self.materials.dirty.push(number);
        self.has_glass |= new.clear > 0.0;
        self.has_rich |= new.is_rich();
        // Instances have copies of these. Leaves only sway once their picture is there.
        let profile = new.flags & crate::data::PROFILE;
        if old.sway != new.sway || old.flags & crate::data::PROFILE != profile {
            for i in 0..self.instances.steady {
                let instance = &mut self.instances.all[i];
                if instance.material == number {
                    (instance.sway, instance.flags) = (new.sway, instance.flags & !crate::data::PROFILE | profile);
                    self.instances.dirty.push(i as u32);
                }
            }
        }
        // The flags may be there before the picture with the holes is.
        if lets_rays_in(&old) != lets_rays_in(&new) || old.clear != new.clear {
            for i in 0..self.instances.steady {
                if self.instances.all[i].material == number {
                    self.see_through(i);
                }
            }
        }
    }

    /// Asks again for materials with images. They change when an image has arrived, and asking keeps the image.
    /// If no image did, a few of them ask in turn: their files may be there now.
    pub fn refresh(&mut self, r: &mut Renderer, scene: &Scene) {
        let list = std::mem::take(&mut self.pictured);
        let changes = r.image_changes();
        let some = if r.waits || self.asked.0 != changes {
            0..list.len()
        } else {
            let first = if self.asked.1 < list.len() { self.asked.1 } else { 0 };
            first..(first + list.len().div_ceil(16)).min(list.len())
        };
        self.asked = (changes, some.end);
        for number in &list[some] {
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

    /// The number of a plant's material, which `make` gives when it is asked for the first time.
    pub fn plant_material(&mut self, key: (&'static str, u32), make: impl FnOnce() -> MaterialData) -> u32 {
        if let Some(known) = self.plants.get(&key) {
            return *known;
        }
        let number = self.push_material(make());
        self.plants.insert(key, number);
        number
    }

    fn push_material(&mut self, new: MaterialData) -> u32 {
        let number = self.materials.all.len() as u32;
        self.has_glass |= new.clear > 0.0;
        self.has_rich |= new.is_rich();
        self.materials.all.push(new);
        self.materials.steady = self.materials.all.len();
        self.materials.dirty.push(number);
        self.sources.push((NONE_U32, 0, 0));
        number
    }

    /// A mesh for this picture only.
    pub fn push_mesh(&mut self, mesh: MeshData) -> u32 {
        self.meshes.all.push(mesh);
        self.meshes.all.len() as u32 - 1
    }

    /// The same for the processor.
    pub fn push_shape(&mut self, shape: Shape) -> u32 {
        self.shapes.push(shape);
        self.push_mesh(MeshData::default())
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

    /// The lists for the plain way of drawing: instances, for each that stays from picture to picture whether it moved
    /// lately, and materials.
    pub fn plain(&mut self) -> (&[Instance], &[u64], &[MaterialData], &[crate::plain_work::Shape]) {
        self.restless.resize(self.instances.steady, 0);
        (&self.instances.all, &self.restless, &self.materials.all, &self.shapes)
    }

    pub fn data_of(&self, material: u32) -> &MaterialData {
        &self.materials.all[material as usize]
    }

    pub fn try_data_of(&self, material: u32) -> Option<&MaterialData> {
        self.materials.all.get(material as usize)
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

    /// Leaves: exact ones for eyes and the sun if they are near, and for all else some without holes. A whole crown of
    /// pictures with holes takes rays ten times as long. True if any are different now.
    fn sort_leaves(&mut self, eye: Vec3) -> bool {
        if std::mem::take(&mut self.is_replanted) {
            self.leafy.clear();
            for thing in self.things.iter().filter(|t| t.shape != NONE_U32) {
                let Some(form) = self.forms.get(&thing.shape) else { continue };
                let is_leafy = |k: &u32| self.rough[(form.first_mesh + k) as usize] != 0;
                self.leafy.extend((0..form.parts.len() as u32).filter(is_leafy).map(|k| thing.first + k));
            }
        }
        let mut leaves = Vec::with_capacity(self.leafy.len());
        for &i in &self.leafy {
            let instance = &self.instances.all[i as usize];
            let (mesh, material) = (instance.mesh as usize, &self.materials.all[instance.material as usize]);
            let mut exact = ray_instance(self.structures[mesh], &instance.rows, i, material);
            // Not before its picture is there.
            if exact.structure != 0 && exact.flags == RayInstance::HOLED && material.clear <= 0.5 {
                let at = Vec3::new(instance.rows[0].w, instance.rows[1].w, instance.rows[2].w);
                let is_near = (at - eye).length() < EXACT_LEAVES;
                let mut rough = ray_instance(self.rough[mesh], &instance.rows, i, &MaterialData::default());
                if is_near {
                    exact.number_mask = i & 0xff_ffff | EXACT_RAYS << 24;
                    if self.cuts[mesh] != 0 {
                        exact = RayInstance { structure: self.cuts[mesh], flags: RayInstance::FLAGS, number_mask: exact.number_mask | CUT, ..exact };
                    }
                    rough.number_mask = i & 0xff_ffff | ROUGH_RAYS << 24;
                } else {
                    exact.structure = 0;
                }
                leaves.push(rough);
            }
            if self.rays.all[i as usize] != exact {
                self.rays.all[i as usize] = exact;
                self.rays.dirty.push(i);
            }
        }
        let is_new = leaves != self.leaves;
        self.leaves = leaves;
        is_new
    }

    /// The structure that rays run through, with those of `lively` behind the ones that stay.
    pub fn build_rays(&mut self, c: &mut Commands, lively: &[RayInstance], eye: Vec3) -> Result<u64> {
        if !c.gpu.traces {
            self.rays.dirty.clear();
            return Ok(0);
        }
        let has_new_leaves = self.sort_leaves(eye);
        self.rays.all.extend_from_slice(lively);
        self.rays.all.extend_from_slice(&self.leaves);
        let count = self.rays.all.len();
        if self.rays.has_news() || has_new_leaves || !lively.is_empty() || self.ray_count != count || self.ray_scene.is_none() {
            c.barrier(Commands::ALL, Commands::COPY);
            self.rays.write(c)?;
            c.barrier(Commands::COPY, Commands::RAYS);
            c.barrier(Commands::RAYS | Commands::COMPUTE | Commands::RASTER, Commands::RAYS);
            let mut scene = [(Geometry::Instances { data: self.rays.address(), count: count as u32 }, self.ray_scene.take())];
            c.build(&mut scene, aero_gpu::Build::Quick)?;
            (self.ray_scene, self.ray_count) = (scene[0].1, count);
            c.barrier(Commands::RAYS, Commands::COMPUTE | Commands::RASTER);
        }
        Ok(self.ray_scene.map_or(0, |s| s.address))
    }

    /// Starts anew when rays come or go.
    pub fn suit(&mut self, traces: bool) -> bool {
        let is_other = self.traced != traces && self.ray_count + self.scene as usize > 0;
        self.is_stale |= is_other;
        self.traced = traces;
        is_other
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
    // Only broken things have shapes that aren't in the scene.
    if shape != NONE_U32 && shape & OTHER != 0 {
        return (material, BROKEN, NONE_U32);
    }
    if own == NONE_U32 || scene.things.tints[material as usize].is_none() { (material, NONE_U32, NONE_U32) } else { (material, shape, own) }
}

#[cfg(test)]
#[path = "kept_tests.rs"]
mod tests;
