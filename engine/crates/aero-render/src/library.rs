//! Every shape that the game uses: built-in ones, ones that code made, and files. Physics, animation and the picture
//! all take them from here, so that they agree. Files are converted once, loaded in the background, and loaded again
//! when they are saved.
use crate::pose::{Pose, Rig};
use crate::Result;
use aero_assets::{cook_shape, AssetState, Assets, CookedModelData, Handle, LoadedAsset, PictureFile};
use aero_cluster::Shape;
use aero_jobs::Pool;
use crate::air_plan::AirPlan;
use crate::ground::GroundPlan;
use crate::plants::PlantPlan;
use crate::soft::SoftPlan;
use crate::trails::TrailPlan;
use crate::water_plan::WaterPlan;
use aero_math::{Aabb, Affine, Mat4, Quat, Vec2, Vec3};
use aero_world::Entity;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// Longer than any sane file takes to convert.
const PATIENCE: Duration = Duration::from_secs(120);

/// One version of a model.
pub struct Loaded {
    pub cooked: Arc<CookedModelData>,
    pub(crate) rig: Rig,
    /// Goes up when the file has changed.
    pub version: u32,
    /// What the plain way of drawing needs, made once, by whoever is first.
    leans: OnceLock<Vec<Arc<crate::plain_mesh::Lean>>>,
    is_asked: AtomicBool,
    rest: OnceLock<(Aabb, Shape)>,
}

struct Known {
    /// It was made from words, which can make it again.
    is_words: bool,
    file: Option<Handle>,
    model: Option<Arc<Loaded>>,
    textures: Vec<[PictureFile; 4]>,
    trouble: Option<String>,
    /// The trouble, and what was said about it.
    told: Option<(String, String)>,
    /// What its file has and the model lacks, until somebody tells it.
    left_out: Vec<String>,
}

#[derive(Default)]
struct Inner {
    assets: Option<Assets>,
    known: BTreeMap<String, Known>,
    pictures: BTreeMap<String, [Option<Handle>; 3]>,
    pool: Option<Pool>,
    broken: BTreeMap<u32, Broken>,
    ragdolls: BTreeMap<u32, Broken>,
    posed: BTreeMap<u32, Posed>,
    necks: BTreeMap<u32, (Entity, Vec3)>,
    attached: BTreeMap<u32, Attached>,
    /// Makes people and animals of their words, and who was made that way: whoever paints them makes them better.
    maker: Option<fn(&str) -> Option<Shape>>,
    rough: BTreeSet<String>,
    /// Shapes made by code that may be needed soon.
    ahead: Vec<String>,
    early: Option<aero_jobs::Early>,
    /// Shapes of words that are being made on that thread, and the finished ones.
    cooking: BTreeSet<String>,
    cooked: Arc<Mutex<Vec<(String, Option<Result<Loaded>>)>>>,
    /// Names with spaces that aren't words of shapes.
    odd: BTreeSet<String>,
    /// What to do with models as soon as they are loaded.
    soon: Vec<(String, Box<dyn FnOnce(&Loaded) + Send>)>,
    /// The processor draws.
    paints: bool,
    /// The last one that something broken got.
    stamp: u64,
    air: AirPlan,
    trails: TrailPlan,
    water: WaterPlan,
    ground: GroundPlan,
    plants: PlantPlan,
    soft: SoftPlan,
    dust: Vec<DustFilm>,
    /// Goes up when anything has changed.
    changes: u32,
}

/// A thin film of dust on whatever lies there. It isn't part of the world.
#[derive(Clone, Copy, Debug)]
pub struct DustFilm {
    pub at: Vec3,
    /// Away from the ground.
    pub up: Vec3,
    /// From side to side.
    pub size: f32,
    pub color: Vec3,
    pub strength: f32,
    pub seed: u32,
}

/// Something that broke: a shape whose joint `i` is its piece `i`, and what takes each from where it was in the whole
/// to the world, at the last two ticks.
pub struct Broken {
    pub entity: Entity,
    pub shape: String,
    before: Vec<(Quat, Vec3)>,
    now: Vec<(Quat, Vec3)>,
    /// Another number whenever `now` is something else.
    pub(crate) stamp: u64,
    /// Some pieces are somewhere else than at the last tick.
    pub(crate) moves: bool,
}

impl Broken {
    /// The matrices of all pieces somewhere between the two ticks.
    pub(crate) fn pieces(&self, part: f32) -> impl Iterator<Item = Mat4> + '_ {
        (0..self.now.len()).map(move |i| self.piece(i, part))
    }

    pub(crate) fn piece(&self, i: usize, part: f32) -> Mat4 {
        let (Some(a), Some(b)) = (self.before.get(i), self.now.get(i)) else { return Mat4::IDENTITY };
        if b.1.y <= -1e6 {
            // Gone. A speck far below is never seen, and rays need nothing special for it.
            return Affine { position: Vec3::new(0.0, -100.0, 0.0), rotation: Quat::IDENTITY, scale: Vec3::splat(1e-4) }.matrix();
        }
        // What lies still has to stay the same to the last bit, or it would be sent to the GPU again.
        let (turn, at) = if a == b || part >= 1.0 { *b } else { (a.0.nlerp(b.0, part), a.1.lerp(b.1, part)) };
        Affine { position: at, rotation: turn, scale: Vec3::ONE }.matrix()
    }
}

/// Evaluated character pose from `aero-anim`, keeping both ticks for interpolation and motion vectors.
pub struct Posed {
    pub entity: Entity,
    before: Vec<Affine>,
    now: Vec<Affine>,
    weights_before: Vec<f32>,
    weights_now: Vec<f32>,
    /// True for rigid-piece rigs whose transforms are model-space bone deltas; false for local TRS nodes.
    pub(crate) is_world: bool,
}

impl Posed {
    pub(crate) fn sample(&self, part: f32, out_transforms: &mut Vec<Affine>, out_weights: &mut Vec<f32>) {
        out_transforms.clear();
        let count = self.now.len();
        out_transforms.reserve(count);
        for i in 0..count {
            let b = self.now[i];
            let a = self.before.get(i).copied().unwrap_or(b);
            let v = if a == b || part >= 1.0 { b } else { a.lerp(&b, part) };
            out_transforms.push(v);
        }
        out_weights.clear();
        for (i, &b) in self.weights_now.iter().enumerate() {
            let a = self.weights_before.get(i).copied().unwrap_or(b);
            out_weights.push(if a == b || part >= 1.0 { b } else { a + (b - a) * part });
        }
    }
}

/// World-space transform for an entity attached to a parent's named joint.
pub struct Attached {
    pub entity: Entity,
    before: Affine,
    now: Affine,
}

impl Attached {
    pub(crate) fn sample(&self, part: f32) -> Affine {
        if self.before == self.now || part >= 1.0 { self.now } else { self.before.lerp(&self.now, part) }
    }
}

/// Clones share the same models.
#[derive(Clone, Default)]
pub struct Library(Rc<RefCell<Inner>>);

impl Library {
    /// For a game's folder. What it makes from the files is kept in `.aero/cache` there.
    pub fn open(folder: &Path) -> Library {
        let library = Library::default();
        library.0.borrow_mut().assets = Some(Assets::new(folder, folder.join(".aero/cache")));
        library
    }

    /// Takes in what was loaded since the last call. Gives a number that changes when any model did.
    pub fn poll(&self) -> u32 {
        let mut inner = self.0.borrow_mut();
        let Inner { assets, known, changes, .. } = &mut *inner;
        if let Some(assets) = assets {
            assets.poll();
            for known in known.values_mut() {
                *changes += take(assets, known) as u32;
            }
        }
        inner.take_cooked();
        inner.start_early();
        inner.changes
    }

    /// Whether the file of this model was loaded more than once. Whoever made something of it has to make it again.
    pub fn version(&self, name: &str) -> u32 {
        self.0.borrow().known.get(name).and_then(|k| k.model.as_ref()).map_or(0, |m| m.version)
    }

    /// Another number whenever a model changed.
    pub fn changes(&self) -> u32 {
        self.0.borrow().changes
    }

    /// Loads a model that will be needed soon. As soon as it is there, `work` gets it on a thread of its own.
    pub fn early(&self, name: &str, work: impl FnOnce(&Loaded) + Send + 'static) {
        // What isn't a file is made at once when it is needed.
        let is_file = |i: &Inner| i.known.get(name).map_or(i.assets.as_ref().is_some_and(|a| a.has(name)), |k| k.model.is_some() || k.file.is_some());
        if is_file(&self.0.borrow()) && self.get(name, false).is_ok() {
            let mut inner = self.0.borrow_mut();
            inner.soon.push((name.into(), Box::new(work)));
            inner.start_early();
        }
    }

    /// Whether the processor draws. Then models need other things.
    pub(crate) fn set_paints(&self, paints: bool) {
        self.0.borrow_mut().paints = paints;
    }

    /// Whether what the plain way needs of this model is made. If not, it will be.
    pub(crate) fn has_leans(&self, model: &Arc<Loaded>) -> bool {
        if model.leans.get().is_none() && !model.is_asked.swap(true, Ordering::Relaxed) {
            let model = model.clone();
            self.0.borrow_mut().early.get_or_insert_with(aero_jobs::Early::new).ask(move || {
                model.leans();
            });
        }
        model.leans.get().is_some()
    }

    /// A model under any name that finds it. `None` while it is still being loaded, which `waits` rules out.
    pub fn get(&self, name: &str, waits: bool) -> Result<Option<Arc<Loaded>>> {
        let mut inner = self.0.borrow_mut();
        if !waits && !inner.known.contains_key(name) && inner.cook_words(name) {
            return Ok(None);
        }
        let Inner { assets, known, pool, changes, maker, rough, .. } = &mut *inner;
        if !known.contains_key(name) {
            let pool = pool.get_or_insert_with(|| Pool::new(1));
            let ready = |model: Result<Loaded>| model.map(|m| Known { is_words: true, file: None, model: Some(Arc::new(m)), textures: Vec::new(), trouble: None, told: None, left_out: Vec::new() });
            let file = assets.as_mut().filter(|a| a.has(name)).map(|a| a.get(name));
            let somebody = maker.filter(|_| file.is_none()).and_then(|make| make(name));
            rough.extend(somebody.is_some().then(|| name.to_string()));
            // What a file is called comes before the ready-made things, so that a game can have its own chair.
            let built_in = aero_cluster::shapes::make(name).filter(|_| file.is_none() || crate::BUILT_IN.contains(&name));
            let new = match (built_in.or(somebody), file) {
                (Some(shape), _) => ready(loaded(&shape, 1, pool))?,
                (None, Some(file)) => Known { is_words: false, file: Some(file), model: None, textures: Vec::new(), trouble: None, told: None, left_out: Vec::new() },
                (None, None) => match (cook(name, pool), &mut *assets) {
                    // A mistake is remembered too, instead of trying it again for each picture.
                    (Some(made), _) => of_words(made),
                    (None, Some(assets)) if !name.is_empty() => Known { is_words: false, file: Some(assets.get(name)), model: None, textures: Vec::new(), trouble: None, told: None, left_out: Vec::new() },
                    _ => return Err(format!("no shape called '{name}'")),
                },
            };
            known.insert(name.into(), new);
        }
        let Some(found) = known.get_mut(name) else { return Ok(None) };
        if let (Some(assets), Some(file)) = (assets, found.file) {
            if waits && found.model.is_none() && !assets.wait(file, PATIENCE) {
                return Err(format!("{name}: it takes too long to load"));
            }
            *changes += take(assets, found) as u32;
        }
        match (&found.model, &found.trouble) {
            (Some(model), _) => Ok(Some(model.clone())),
            (None, Some(why)) => {
                // It is asked for in each picture, but looking for a name like it takes a while.
                if found.told.as_ref().is_none_or(|t| t.0 != *why) {
                    let all = crate::BUILT_IN.into_iter().chain(aero_assets::ready_made());
                    let near = aero_world::closest(name, all).filter(|_| !name.contains(['.', ' ', '/']));
                    let text = format!("{name}: {why}{}", near.map(|n| format!(" Or the shape '{n}'?")).unwrap_or_default());
                    found.told = Some((why.clone(), text));
                }
                Err(found.told.as_ref().map(|t| t.1.clone()).unwrap_or_default())
            }
            (None, None) => Ok(None),
        }
    }

    /// Whoever makes people and animals says how. They are there at once, wherever they are first asked for.
    pub fn make_with(&self, maker: fn(&str) -> Option<Shape>) {
        self.0.borrow_mut().maker = Some(maker);
    }

    /// Those that were made in a hurry, and that `put_cooked` has not replaced.
    pub fn rough(&self) -> Vec<String> {
        self.0.borrow().rough.iter().cloned().collect()
    }

    /// What is wrong with files that are in use, also if an older version of them still works.
    pub fn troubles(&self) -> Vec<String> {
        let inner = self.0.borrow();
        inner.known.iter().filter_map(|(name, k)| Some(format!("{name}: {}", k.trouble.as_ref()?))).collect()
    }

    /// What models that were just converted lack of their files. Each is told once.
    pub fn left_out(&self) -> Vec<String> {
        let mut inner = self.0.borrow_mut();
        inner.known.iter_mut().flat_map(|(name, k)| std::mem::take(&mut k.left_out).into_iter().map(move |l| format!("{name} without {l}"))).collect()
    }

    /// What is wrong with the newest version of a file, while an older one is still shown.
    pub fn trouble(&self, name: &str) -> Option<String> {
        self.0.borrow().known.get(name)?.trouble.clone()
    }

    /// Gives a name to a shape that was made by code. It replaces an older one.
    pub fn put(&self, name: &str, shape: &Shape) -> Result<()> {
        let mut inner = self.0.borrow_mut();
        let version = inner.known.get(name).and_then(|k| k.model.as_ref()).map_or(1, |m| m.version + 1);
        let pool = inner.pool.get_or_insert_with(|| Pool::new(1));
        let model = Some(Arc::new(loaded(shape, version, pool)?));
        inner.rough.remove(name);
        inner.known.insert(name.into(), Known { is_words: false, file: None, model, textures: Vec::new(), trouble: None, told: None, left_out: Vec::new() });
        inner.ahead.push(name.into());
        inner.changes += 1;
        Ok(())
    }

    /// Registers a cooked multi-material model with pre-baked `[albedo, normal, surface, glow]` ATEX sets.
    pub fn put_cooked(
        &self,
        name: &str,
        cooked: CookedModelData,
        textures: Vec<[PictureFile; 4]>,
    ) -> Result<()> {
        let mut inner = self.0.borrow_mut();
        let version = inner.known.get(name).and_then(|k| k.model.as_ref()).map_or(1, |m| m.version + 1);
        let rig = Rig::new(&cooked)?;
        let model = Some(Arc::new(Loaded::with(Arc::new(cooked), rig, version)));
        inner.rough.remove(name);
        // People are made again from their words. Pieces of walls go with `forget_pieces`.
        let is_words = !name.starts_with("broken ");
        inner.known.insert(name.into(), Known { is_words, file: None, model, textures, trouble: None, told: None, left_out: Vec::new() });
        inner.ahead.push(name.into());
        inner.changes += 1;
        Ok(())
    }

    pub fn has(&self, name: &str) -> bool {
        let inner = self.0.borrow();
        !inner.rough.contains(name) && inner.known.get(name).is_some_and(|k| k.model.is_some())
    }

    /// Everything that is broken now. `follows` says that a tick has passed since the last call.
    pub fn set_broken(&self, list: impl Iterator<Item = (Entity, String, Vec<(Quat, Vec3)>)>, follows: bool) {
        let mut inner = self.0.borrow_mut();
        let mut old = std::mem::take(&mut inner.broken);
        let mut stamp = inner.stamp;
        inner.broken = list.map(|(entity, shape, now)| {
            let last = old.remove(&entity.index).filter(|o| o.entity == entity && o.now.len() == now.len());
            let is_same = last.as_ref().is_some_and(|o| o.now == now);
            stamp += !is_same as u64;
            let own = last.as_ref().filter(|_| is_same).map_or(stamp, |o| o.stamp);
            let before = last.filter(|_| follows).map_or_else(|| now.clone(), |o| o.now);
            (entity.index, Broken { entity, shape, moves: before != now, before, now, stamp: own })
        }).collect();
        inner.stamp = stamp;
    }

    /// Dust that broken things left on the ground, all of it.
    pub fn set_dust(&self, films: &[DustFilm]) {
        let mut inner = self.0.borrow_mut();
        inner.dust.clear();
        inner.dust.extend_from_slice(films);
    }

    pub(crate) fn with_dust<T>(&self, f: impl FnOnce(&[DustFilm]) -> T) -> T {
        f(&self.0.borrow().dust)
    }

    /// World-space bone poses `(rot, pos)` for active or standing-up ragdolls.
    /// `follows` interpolates smoothly from the previous tick's poses.
    pub fn set_ragdolls(&self, list: impl Iterator<Item = (Entity, Vec<(Quat, Vec3)>)>, follows: bool) {
        let mut inner = self.0.borrow_mut();
        let mut old = std::mem::take(&mut inner.ragdolls);
        inner.ragdolls = list.map(|(entity, now)| {
            let last = old.remove(&entity.index).filter(|o| follows && o.entity == entity && o.now.len() >= now.len());
            (entity.index, Broken { entity, shape: String::new(), before: last.map_or_else(|| now.clone(), |o| o.now), now, stamp: 0, moves: true })
        }).collect();
    }

    /// What hangs on a ragdoll goes after its bones, also in the world.
    pub fn hang_on_ragdoll(&self, entity: Entity, knots: impl Iterator<Item = (Quat, Vec3)>) {
        let mut inner = self.0.borrow_mut();
        let Some(r) = inner.ragdolls.get_mut(&entity.index).filter(|r| r.entity == entity) else { return };
        r.now.extend(knots);
        let had = r.before.len();
        if had < r.now.len() {
            r.before.extend_from_slice(&r.now[had..]);
        }
    }

    /// The bones of a ragdoll in this tick, in the world.
    pub fn ragdoll_bones(&self, entity: Entity) -> Option<Vec<(Quat, Vec3)>> {
        self.0.borrow().ragdolls.get(&entity.index).filter(|r| r.entity == entity).map(|r| r.now.clone())
    }

    /// Evaluated animation poses from `aero-anim`. Ragdolls take priority in the renderer.
    /// Each item is `(entity, transforms, morph_weights, is_world_delta)`. Without transforms it stays as it was.
    pub fn set_poses(
        &self,
        list: impl Iterator<Item = (Entity, Vec<Affine>, Vec<f32>, bool)>,
        follows: bool,
    ) {
        let mut inner = self.0.borrow_mut();
        let mut old = std::mem::take(&mut inner.posed);
        inner.posed = list
            .map(|(entity, now, weights_now, is_world)| {
                let mut last = old.remove(&entity.index);
                if let Some(o) = last.as_mut().filter(|o| now.is_empty() && o.entity == entity) {
                    o.before.clone_from(&o.now);
                    o.weights_before.clone_from(&o.weights_now);
                    return (entity.index, last.unwrap());
                }
                let last = last.filter(|o| {
                    follows && o.entity == entity && o.now.len() == now.len() && o.is_world == is_world
                });
                let (before, weights_before) = match last {
                    Some(o) if o.weights_now.len() == weights_now.len() => (o.now, o.weights_now),
                    Some(o) => (o.now, weights_now.clone()),
                    None => (now.clone(), weights_now.clone()),
                };
                (entity.index, Posed { entity, before, now, weights_before, weights_now, is_world })
            })
            .collect();
    }

    /// How the bones of somebody are moved in this tick, from where they are at rest.
    pub fn pose_of(&self, entity: Entity) -> Option<Vec<Affine>> {
        self.0.borrow().posed.get(&entity.index).filter(|p| p.entity == entity).map(|p| p.now.clone())
    }

    /// How one bone of a person was and is moved from where it is at rest, seen from the body.
    pub fn moved_bone(&self, entity: Entity, bone: usize) -> Option<[Affine; 2]> {
        self.with_pose(entity, |p| Some([*p.before.get(bone)?, *p.now.get(bone)?]).filter(|_| p.is_world))?
    }

    /// Where the neck of a player is at rest, seen from the body.
    pub fn set_neck(&self, entity: Entity, at: Vec3) {
        self.0.borrow_mut().necks.insert(entity.index, (entity, at));
    }

    pub fn neck(&self, entity: Entity) -> Option<Vec3> {
        self.0.borrow().necks.get(&entity.index).filter(|n| n.0 == entity).map(|n| n.1)
    }

    /// World-space transforms for entities attached to a parent's named joint (`place parent=... joint=...`).
    pub fn set_attached(&self, list: impl Iterator<Item = (Entity, Affine)>, follows: bool) {
        let mut inner = self.0.borrow_mut();
        let mut old = std::mem::take(&mut inner.attached);
        inner.attached = list
            .map(|(entity, now)| {
                let before = old
                    .remove(&entity.index)
                    .filter(|o| follows && o.entity == entity)
                    .map_or(now, |o| o.now);
                (entity.index, Attached { entity, before, now })
            })
            .collect();
    }

    /// Interpolated world transform for a joint-attached entity, if any.
    pub fn child_place(&self, entity: Entity, part: f32) -> Option<Affine> {
        self.0.borrow().attached.get(&entity.index).filter(|a| a.entity == entity).map(|a| a.sample(part))
    }

    /// Where smoke is, and what happened to it since the last picture. Whoever knows what is solid tells it in each tick.
    pub fn air<T>(&self, f: impl FnOnce(&mut AirPlan) -> T) -> T {
        f(&mut self.0.borrow_mut().air)
    }

    /// Where things with a `trail` were. Whoever steps the world tells it in each tick.
    pub fn trails<T>(&self, f: impl FnOnce(&mut TrailPlan) -> T) -> T {
        f(&mut self.0.borrow_mut().trails)
    }

    /// Where water is, its surface heightfields and recent splashes.
    pub fn water<T>(&self, f: impl FnOnce(&mut WaterPlan) -> T) -> T {
        f(&mut self.0.borrow_mut().water)
    }

    /// The squares of ground that there are.
    pub fn ground<T>(&self, f: impl FnOnce(&mut GroundPlan) -> T) -> T {
        f(&mut self.0.borrow_mut().ground)
    }

    /// The scattered plants, grass patches, walkers, and booms for foliage rendering.
    pub fn plants<T>(&self, f: impl FnOnce(&mut PlantPlan) -> T) -> T {
        f(&mut self.0.borrow_mut().plants)
    }

    /// Simulated cloth sheets, ropes, chains, cables, and deformable soft bodies.
    pub fn soft<T>(&self, f: impl FnOnce(&mut SoftPlan) -> T) -> T {
        f(&mut self.0.borrow_mut().soft)
    }

    pub(crate) fn next_ahead(&self) -> Option<String> {
        self.0.borrow_mut().ahead.pop()
    }

    /// Those of these shapes that words can make again, and that nobody holds.
    pub(crate) fn forget(&self, names: &[String]) {
        let mut inner = self.0.borrow_mut();
        for name in names {
            if inner.known.get(name).is_some_and(|k| k.is_words && k.model.as_ref().is_none_or(|m| Arc::strong_count(m) == 1)) {
                inner.known.remove(name);
            }
        }
    }

    /// Forgets the pieces of what isn't there any more. `keeps` says whose are still needed.
    pub fn forget_pieces(&self, keeps: impl Fn(&str) -> bool) {
        let inner = &mut *self.0.borrow_mut();
        let broken = &inner.broken;
        inner.known.retain(|name, k| {
            let is_held = || k.model.as_ref().is_some_and(|m| Arc::strong_count(m) > 1) || broken.values().any(|b| b.shape == *name);
            !name.starts_with("broken ") || keeps(name) || is_held()
        });
    }

    pub(crate) fn broken_shapes(&self) -> Vec<String> {
        let mut all: Vec<String> = self.0.borrow().broken.values().map(|b| b.shape.clone()).collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// By the index of the entity.
    pub(crate) fn each_broken(&self, f: impl FnMut(&Broken)) {
        // Lent out, because `f` asks for pictures of materials here.
        let all = std::mem::take(&mut self.0.borrow_mut().broken);
        all.values().for_each(f);
        self.0.borrow_mut().broken = all;
    }

    pub(crate) fn with_broken<T>(&self, entity: Entity, f: impl FnOnce(&Broken) -> T) -> Option<T> {
        self.0.borrow().broken.get(&entity.index).filter(|b| b.entity == entity).map(f)
    }

    /// The indices of all entities that hang limp, sorted.
    pub(crate) fn limp(&self, list: &mut Vec<u32>) {
        list.clear();
        list.extend(self.0.borrow().ragdolls.keys());
    }

    pub(crate) fn with_ragdoll<T>(&self, entity: Entity, f: impl FnOnce(&Broken) -> T) -> Option<T> {
        self.0.borrow().ragdolls.get(&entity.index).filter(|r| r.entity == entity).map(f)
    }

    /// Current world-space `(rotation, position)` delta for one ragdoll bone, if active.
    pub fn ragdoll_bone(&self, entity: Entity, bone: usize) -> Option<(Quat, Vec3)> {
        self.0
            .borrow()
            .ragdolls
            .get(&entity.index)
            .filter(|r| r.entity == entity)
            .and_then(|r| r.now.get(bone).map(|x| *x))
    }

    /// The indices of all entities that carry an evaluated pose or joint attachment, sorted.
    pub(crate) fn posed_or_attached(&self, list: &mut Vec<u32>) {
        let inner = self.0.borrow();
        list.clear();
        list.extend(inner.posed.keys());
        list.extend(inner.attached.keys());
        list.sort_unstable();
        list.dedup();
    }

    pub(crate) fn with_pose<T>(&self, entity: Entity, f: impl FnOnce(&Posed) -> T) -> Option<T> {
        self.0.borrow().posed.get(&entity.index).filter(|p| p.entity == entity).map(f)
    }

    /// All its triangles in the rest pose, for physics. Waits until it is loaded.
    pub fn shape(&self, name: &str) -> Result<Shape> {
        Ok(self.rest(name)?.rest().1.clone())
    }

    /// The model, whose `rest` tells its triangles without copying them. Waits until it is loaded.
    pub fn rest(&self, name: &str) -> Result<Arc<Loaded>> {
        Ok(self.get(name, true)?.ok_or("not loaded")?)
    }

    /// Seconds that a clip takes. Waits until the model is loaded, so that every run is the same.
    pub fn duration(&self, name: &str, clip: &str) -> Result<f32> {
        let model = self.get(name, true)?.ok_or("not loaded")?;
        let clip = model.clip(clip).ok_or_else(|| model.no_clip(name, clip))?;
        Ok(model.cooked.clips()[clip].duration)
    }

    /// The files of colour, normal, surface and glow of a model's material.
    pub(crate) fn material(&self, name: &str, material: u32) -> [PictureFile; 4] {
        const NONE: [PictureFile; 4] = [PictureFile::None, PictureFile::None, PictureFile::None, PictureFile::None];
        let mut inner = self.0.borrow_mut();
        let Inner { assets, known, .. } = &mut *inner;
        if let Some(k) = known.get(name) {
            if let Some(pic) = k.textures.get(material as usize) {
                return pic.clone();
            }
            // Shapes from words say what is painted on them.
            let words = k.model.as_ref().and_then(|m| m.cooked.materials().get(material as usize).map(|own| m.cooked.string(own.name)));
            if let (Some(assets), Some(picture)) = (&mut *assets, words.and_then(aero_shape::picture)) {
                let recipe = if picture.is_leaves { format!("{}{}", aero_assets::paint_tex::LEAVES_RECIPE, picture.recipe) } else { picture.recipe };
                return assets.paint_pictures(&recipe, aero_assets::paint_tex::DEFAULT_PAINT_SIZE);
            }
            if let (Some(assets), Some(file)) = (assets, k.file) {
                return assets.material_pictures(file, material);
            }
        }
        NONE
    }

    /// The same for one image. Its normal and surface are files next to it with `_normal` and `_orm` in their names.
    pub(crate) fn image(&self, name: &str) -> [PictureFile; 4] {
        let mut out = [PictureFile::None, PictureFile::None, PictureFile::None, PictureFile::None];
        let mut inner = self.0.borrow_mut();
        let Inner { assets, pictures, .. } = &mut *inner;
        let Some(assets) = assets else { return out };
        let handles = *pictures.entry(name.into()).or_insert_with(|| {
            let (stem, end) = name.rsplit_once('.').map_or((name, String::new()), |(s, e)| (s, format!(".{e}")));
            let mut beside = |kinds: &[&str]| kinds.iter().map(|k| format!("{stem}_{k}{end}")).find(|n| assets.has(n)).map(|n| assets.get(&n));
            let others = [beside(&["normal", "n"]), beside(&["orm", "arm"])];
            [Some(assets.get(name)), others[0], others[1]]
        });
        for (out, handle) in out.iter_mut().zip(handles) {
            let Some(h) = handle else { continue };
            *out = match (assets.file(h), assets.state(h)) {
                (Some(file), _) => PictureFile::Ready(file.into()),
                (None, Some(AssetState::Loading)) => PictureFile::Waiting,
                (None, Some(AssetState::Ready)) => PictureFile::Broken(format!("{name} isn't a picture")),
                (None, _) => PictureFile::Broken(assets.error(h).map_or("it is gone".into(), |e| e.to_string())),
            };
        }
        out
    }

    /// The file behind a name, for pictures that aren't compressed.
    pub fn find(&self, name: &str) -> Option<PathBuf> {
        self.0.borrow().assets.as_ref()?.path(name)
    }

    /// The game folder backing this library, if opened from disk.
    pub fn folder(&self) -> Option<PathBuf> {
        self.0.borrow().assets.as_ref().map(|a| a.folder().to_path_buf())
    }

    /// Bakes/caches `[albedo, normal, surface, none]` BC7/BC5 `ATEX` maps for an `aero-paint` recipe.
    pub(crate) fn paint(&self, recipe: &str, size: u32) -> [PictureFile; 4] {
        const NONE: [PictureFile; 4] = [PictureFile::None, PictureFile::None, PictureFile::None, PictureFile::None];
        match &mut self.0.borrow_mut().assets {
            Some(assets) => assets.paint_pictures(recipe, size),
            None => NONE,
        }
    }
}

/// Whether there is a new version. A broken one leaves the old one in use.
fn take(assets: &Assets, known: &mut Known) -> bool {
    let Some(file) = known.file else { return false };
    known.trouble = match (assets.error(file), assets.state(file)) {
        (Some(e), _) => Some(e.to_string()),
        (None, Some(AssetState::Removed)) if known.model.is_none() => Some("the file is gone".into()),
        _ => None,
    };
    let version = assets.version(file);
    if version == 0 || known.model.as_ref().is_some_and(|m| m.version == version) {
        return false;
    }
    let Some(asset) = assets.asset(file) else { return false };
    let LoadedAsset::Model(model) = asset else {
        if !matches!(asset, LoadedAsset::StandIn { .. }) {
            known.trouble = Some("this file isn't a model".into());
        }
        return false;
    };
    known.left_out.clone_from(&model.left_out);
    match Rig::new(&model.cooked) {
        Ok(rig) => {
            known.model = Some(Arc::new(Loaded::with(model.cooked.clone(), rig, version)));
            true
        }
        Err(why) => {
            known.trouble = Some(why);
            false
        }
    }
}

fn loaded(shape: &Shape, version: u32, pool: &Pool) -> Result<Loaded> {
    let cooked = Arc::new(cook_shape(shape, pool).map_err(|e| e.to_string())?);
    let rig = Rig::new(&cooked)?;
    Ok(Loaded::with(cooked, rig, version))
}

/// What words say, whole or the mistake in them. `None` if this isn't words.
fn cook(name: &str, pool: &Pool) -> Option<Result<Loaded>> {
    let made = aero_assets::cook_words(name, pool)?;
    Some(made.and_then(|cooked| {
        let rig = Rig::new(&cooked)?;
        Ok(Loaded::with(Arc::new(cooked), rig, 1))
    }))
}

fn of_words(made: Result<Loaded>) -> Known {
    let (model, trouble) = match made {
        Ok(model) => (Some(Arc::new(model)), None),
        Err(why) => (None, Some(why)),
    };
    Known { is_words: true, file: None, model, textures: Vec::new(), trouble, told: None, left_out: Vec::new() }
}

impl Inner {
    /// Shapes of many words take long. While pictures go on, another thread makes them. True if it does.
    fn cook_words(&mut self, name: &str) -> bool {
        if self.cooking.contains(name) {
            return true;
        }
        // Only what surely is words, and nothing that a file or somebody else makes.
        if !name.contains(' ') || self.odd.contains(name) || self.assets.as_ref().is_none_or(|a| a.has(name)) || aero_shape::people::is_body_shape(name) || self.maker.is_some_and(|make| make(name).is_some()) {
            return false;
        }
        let (own, to, paints) = (name.to_string(), self.cooked.clone(), self.paints);
        self.early.get_or_insert_with(aero_jobs::Early::new).ask(move || {
            let made = cook(&own, &Pool::new(1));
            if let Some(Ok(model)) = made.as_ref().filter(|_| paints) {
                model.leans();
            }
            to.lock().unwrap_or_else(|e| e.into_inner()).push((own, made));
        });
        self.cooking.insert(name.into());
        true
    }

    fn take_cooked(&mut self) {
        if self.cooking.is_empty() {
            return;
        }
        let all = std::mem::take(&mut *self.cooked.lock().unwrap_or_else(|e| e.into_inner()));
        for (name, made) in all {
            self.cooking.remove(&name);
            let Some(made) = made else {
                self.odd.insert(name);
                continue;
            };
            // Somebody who couldn't wait may have made it.
            if !self.known.contains_key(&name) {
                self.known.insert(name, of_words(made));
                self.changes += 1;
            }
        }
    }

    fn start_early(&mut self) {
        let Inner { soon, known, early, paints, .. } = self;
        soon.retain_mut(|(name, work)| {
            let Some(known) = known.get(name) else { return false };
            let Some(model) = &known.model else { return known.trouble.is_none() };
            let (model, paints) = (model.clone(), *paints);
            let work = std::mem::replace(work, Box::new(|_| ()));
            early.get_or_insert_with(aero_jobs::Early::new).ask(move || {
                work(&model);
                if paints {
                    model.leans();
                }
            });
            false
        });
    }
}

impl Loaded {
    fn with(cooked: Arc<CookedModelData>, rig: Rig, version: u32) -> Loaded {
        Loaded { cooked, rig, version, leans: OnceLock::new(), is_asked: AtomicBool::new(false), rest: OnceLock::new() }
    }

    /// One for each part.
    pub(crate) fn leans(&self) -> &[Arc<crate::plain_mesh::Lean>] {
        self.leans.get_or_init(|| self.cooked.parts().iter().map(|part| Arc::new(crate::plain_mesh::Lean::new(self, part))).collect())
    }

    /// All its triangles in the rest pose, and the box around them.
    pub fn rest(&self) -> &(Aabb, Shape) {
        self.rest.get_or_init(|| {
            let shape = rest(self);
            (Aabb::of(&shape.positions), shape)
        })
    }

    /// Its size, triangles, materials and clips in a few words.
    pub fn describe(&self) -> String {
        let (least, most) = self.bounds();
        let show = |v: Vec3| [v.x, v.y, v.z].map(|n| ((n * 1000.0).round() / 1000.0 + 0.0).to_string()).join(",");
        let cooked = &self.cooked;
        let mut out = format!("size {} from {} to {}, {} triangles", show(most - least), show(least), show(most), cooked.triangle_count);
        let mut list = |kind: &str, all: Vec<&str>| {
            if !all.is_empty() { out += &format!("\n{kind}: {}", all.join(", ")); }
        };
        list("materials", cooked.materials().iter().map(|m| cooked.string(m.name)).filter(|n| !n.is_empty()).collect());
        list("clips", cooked.clips().iter().map(|c| cooked.string(c.name)).collect());
        out
    }

    /// By its name, or by one that differs only in spaces, lines and capitals, or by its number.
    pub(crate) fn clip(&self, name: &str) -> Option<usize> {
        let clips = self.cooked.clips();
        let same = |a: &str, b: &str| {
            let letters = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).map(|c| c.to_ascii_lowercase()).collect::<String>();
            letters(a) == letters(b)
        };
        let exact = clips.iter().position(|c| self.cooked.string(c.name) == name);
        let near = || clips.iter().position(|c| same(self.cooked.string(c.name), name));
        exact.or_else(near).or_else(|| name.parse().ok().filter(|i| *i < clips.len()))
    }

    pub(crate) fn no_clip(&self, model: &str, name: &str) -> String {
        let all: Vec<&str> = self.cooked.clips().iter().map(|c| self.cooked.string(c.name)).collect();
        format!("{model} has no clip '{name}', only: {}", if all.is_empty() { "none".into() } else { all.join(", ") })
    }

    pub(crate) fn bounds(&self) -> (Vec3, Vec3) {
        (self.cooked.bounds_min, self.cooked.bounds_max)
    }
}

/// The finest triangles where they are when nothing plays.
fn rest(model: &Loaded) -> Shape {
    let cooked = &model.cooked;
    let mut pose = Pose::default();
    model.rig.rest(cooked, &mut pose);
    let mut out = Shape::default();
    let mut palette = Vec::new();
    for part in cooked.parts() {
        let start = out.positions.len() as u32;
        let all = part.vertex_first as usize..(part.vertex_first + part.vertex_count) as usize;
        let bends = model.rig.palette(cooked, part, &pose, &mut palette);
        let node = pose.world[part.node_index as usize];
        for i in all {
            let p = cooked.vertices()[i].position;
            out.positions.push(if bends {
                let (joints, weights) = (cooked.joints()[i], cooked.weights()[i]);
                joints.iter().zip(weights).fold(Vec3::ZERO, |sum, (j, w)| {
                    let m = palette.get(*j as usize).copied().unwrap_or(aero_math::Mat4::IDENTITY);
                    sum + m.point(p).xyz() * (w as f32 / 65535.0)
                })
            } else {
                node.point(p).xyz()
            });
            out.uvs.push(Vec2::ZERO);
        }
        let clusters = &cooked.clusters()[part.cluster_first as usize..(part.cluster_first + part.cluster_count) as usize];
        for c in clusters.iter().filter(|c| c.own_error == 0.0) {
            for t in 0..c.triangles {
                let packed = cooked.triangles()[(c.first_triangle + t) as usize];
                let corner = |shift: u32| cooked.corners()[(c.first_vertex + (packed >> shift & 255)) as usize] - part.vertex_first + start;
                out.triangles.push([corner(0), corner(8), corner(16)]);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_and_ready_made_things_are_models() {
        let library = Library::default();
        let dice = library.get("box 1 1 1 mat #f00 | join sphere 0.7 mat gold", true).unwrap().unwrap();
        assert_eq!(dice.cooked.materials().len(), 2);
        assert!(dice.describe().starts_with("size 1.4,1.4,1.4"), "{}", dice.describe());
        assert!(library.get("chair", true).unwrap().is_some());
        for _ in 0..2 {
            let why = library.get("box 1 1 1 | minus", true).err().unwrap();
            assert!(why.contains("letter 13"), "{why}");
        }
    }

    /// While pictures go on nobody waits for a shape of many words, and it is the same one that waiting gives.
    #[test]
    fn words_are_made_on_the_side() {
        let folder = std::env::temp_dir().join(format!("aero-words-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (library, words) = (Library::open(&folder), "box 1 1 1 at 0 2 0 | join sphere 0.7");
        let began = std::time::Instant::now();
        let made = loop {
            library.poll();
            match library.get(words, false).unwrap() {
                Some(made) => break made,
                None => assert!(began.elapsed().as_secs() < 20, "it never comes"),
            }
        };
        let own = Library::open(&folder).get(words, true).unwrap().unwrap();
        assert_eq!(own.cooked.raw_bytes(), made.cooked.raw_bytes());
        // A mistake is told as before.
        let wrong = "box 1 1 1 | minus";
        while matches!(library.get(wrong, false), Ok(None)) {
            library.poll();
        }
        assert!(library.get(wrong, false).err().unwrap().contains("letter 13"));
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn whoever_is_left_out_of_a_tick_stays_as_they_were() {
        let (library, who) = (Library::default(), Entity { index: 3, generation: 1 });
        library.set_poses([(who, vec![Affine::at(Vec3::X)], Vec::new(), true)].into_iter(), true);
        for _ in 0..2 {
            library.set_poses([(who, Vec::new(), Vec::new(), true)].into_iter(), true);
            let (mut all, mut weights) = (Vec::new(), Vec::new());
            library.with_pose(who, |p| p.sample(0.5, &mut all, &mut weights)).unwrap();
            assert_eq!(all, [Affine::at(Vec3::X)]);
        }
    }

    #[test]
    fn shapes_come_back_whole() {
        let library = Library::default();
        for name in crate::BUILT_IN {
            let (made, known) = (aero_cluster::shapes::make(name).unwrap(), library.shape(name).unwrap());
            assert_eq!(made.triangles.len(), known.triangles.len(), "{name}");
            let volume = |s: &Shape| s.triangles.iter().map(|t| t.map(|i| s.positions[i as usize])).map(|[a, b, c]| a.dot(b.cross(c))).sum::<f32>();
            assert!((volume(&made) - volume(&known)).abs() < 1e-3, "{name}");
        }
        assert!(library.get("nothing", true).is_err());
    }
}
