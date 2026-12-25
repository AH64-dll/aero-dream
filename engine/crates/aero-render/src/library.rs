//! Every shape that the game uses: built-in ones, ones that code made, and files. Physics, animation and the picture
//! all take them from here, so that they agree. Files are converted once, loaded in the background, and loaded again
//! when they are saved.
use crate::pose::{Playing, Pose, Rig};
use crate::scene::{in_world, Clips};
use crate::Result;
use aero_assets::{
    cook_shape, AssetState, Assets, CookedModelData, CookedNode, Handle, LoadedAsset, PictureFile, NONE_U32,
};
use aero_cluster::Shape;
use aero_jobs::Pool;
use crate::air_plan::AirPlan;
use crate::water_plan::WaterPlan;
use aero_math::{Affine, Mat4, Quat, Vec2, Vec3};
use aero_script::{row_of, Model, Place};
use aero_world::{Entity, World};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// Longer than any sane file takes to convert.
const PATIENCE: Duration = Duration::from_secs(120);

/// One version of a model.
pub struct Loaded {
    pub cooked: Arc<CookedModelData>,
    pub(crate) rig: Rig,
    /// Goes up when the file has changed.
    pub version: u32,
}

struct Known {
    file: Option<Handle>,
    model: Option<Rc<Loaded>>,
    trouble: Option<String>,
}

/// Makes what is only described, when no file or built-in shape has the name.
pub trait Maker {
    /// `None` if the name isn't a description of a shape.
    fn shape(&self, name: &str) -> Option<Result<Shape>>;
    /// Colour, normal, surface and glow. `None` if the name isn't a description of a picture. It is asked in every
    /// frame, and says `Waiting` until they are there.
    fn image(&self, name: &str) -> Option<[PictureFile; 4]>;
}

#[derive(Default)]
struct Inner {
    assets: Option<Assets>,
    known: BTreeMap<String, Known>,
    pictures: BTreeMap<String, [Option<Handle>; 3]>,
    pool: Option<Pool>,
    maker: Option<Rc<dyn Maker>>,
    broken: BTreeMap<u32, Broken>,
    air: AirPlan,
    water: WaterPlan,
    /// Goes up when anything has changed.
    changes: u32,
}

/// Something that broke: a shape whose joint `i` is its piece `i`, and what takes each from where it was in the whole
/// to the world, at the last two ticks.
pub struct Broken {
    pub entity: Entity,
    pub shape: String,
    before: Vec<(Quat, Vec3)>,
    now: Vec<(Quat, Vec3)>,
    pub(crate) hold: Option<Rc<Hold>>,
}

/// Which bones of a model follow its pieces, if the pieces are bodies inside of it: `nodes[i]` is where piece `i` is
/// times `offsets[i]`. All other bones hang on those.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hold {
    pub nodes: Vec<u32>,
    pub offsets: Vec<Mat4>,
}

/// Where the pieces of something are after a tick.
pub struct Moved {
    pub entity: Entity,
    pub shape: String,
    pub pieces: Vec<(Quat, Vec3)>,
    pub hold: Option<Rc<Hold>>,
}

impl Broken {
    /// The matrices of all pieces somewhere between the two ticks.
    pub(crate) fn pieces(&self, part: f32) -> impl Iterator<Item = Mat4> + '_ {
        self.before.iter().zip(&self.now).map(move |(a, b)| {
            // What lies still has to stay the same to the last bit, or it would be sent to the GPU again.
            let (turn, at) = if a == b || part >= 1.0 { *b } else { (a.0.nlerp(b.0, part), a.1.lerp(b.1, part)) };
            Affine { position: at, rotation: turn, scale: Vec3::ONE }.matrix()
        })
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

    /// From now on, names that describe something work everywhere.
    pub fn set_maker(&self, maker: Rc<dyn Maker>) {
        self.0.borrow_mut().maker = Some(maker);
    }

    /// Takes in what was loaded since the last call. Gives a number that changes when any model did.
    pub(crate) fn poll(&self) -> u32 {
        let mut inner = self.0.borrow_mut();
        let Inner { assets, known, changes, .. } = &mut *inner;
        if let Some(assets) = assets {
            assets.poll();
            for known in known.values_mut() {
                *changes += take(assets, known) as u32;
            }
        }
        *changes
    }

    /// A model under any name that finds it. `None` while it is still being loaded, which `waits` rules out.
    pub fn get(&self, name: &str, waits: bool) -> Result<Option<Rc<Loaded>>> {
        let mut inner = self.0.borrow_mut();
        let Inner { assets, known, pool, changes, maker, .. } = &mut *inner;
        if !known.contains_key(name) {
            let described = || maker.as_ref().and_then(|m| m.shape(name));
            let new = match (aero_cluster::shapes::make(name).map(Ok).or_else(described), &mut *assets) {
                (Some(Ok(shape)), _) => {
                    let pool = pool.get_or_insert_with(|| Pool::new(1));
                    Known { file: None, model: Some(Rc::new(loaded(&shape, 1, pool)?)), trouble: None }
                }
                // Remembered, so that it isn't made in vain in every frame.
                (Some(Err(why)), _) => Known { file: None, model: None, trouble: Some(why) },
                (None, Some(assets)) if !name.is_empty() => Known { file: Some(assets.get(name)), model: None, trouble: None },
                _ => return Err(format!("no shape called '{name}'")),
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
            (None, Some(why)) => Err(format!("{name}: {why}")),
            (None, None) => Ok(None),
        }
    }

    /// What is wrong with files that are in use, also if an older version of them still works.
    pub fn troubles(&self) -> Vec<String> {
        let inner = self.0.borrow();
        inner.known.iter().filter_map(|(name, k)| Some(format!("{name}: {}", k.trouble.as_ref()?))).collect()
    }

    /// Gives a name to a shape that was made by code. It replaces an older one.
    pub fn put(&self, name: &str, shape: &Shape) -> Result<()> {
        let mut inner = self.0.borrow_mut();
        let version = inner.known.get(name).and_then(|k| k.model.as_ref()).map_or(1, |m| m.version + 1);
        let pool = inner.pool.get_or_insert_with(|| Pool::new(1));
        let model = Some(Rc::new(loaded(shape, version, pool)?));
        inner.known.insert(name.into(), Known { file: None, model, trouble: None });
        inner.changes += 1;
        Ok(())
    }

    pub fn has(&self, name: &str) -> bool {
        self.0.borrow().known.contains_key(name)
    }

    /// Everything that is broken now. `follows` says that a tick has passed since the last call.
    pub fn set_broken(&self, list: impl Iterator<Item = Moved>, follows: bool) {
        let mut inner = self.0.borrow_mut();
        let mut old = std::mem::take(&mut inner.broken);
        inner.broken = list.map(|Moved { entity, shape, pieces: now, hold }| {
            let last = old.remove(&entity.index).filter(|o| follows && o.entity == entity && o.now.len() == now.len());
            (entity.index, Broken { entity, shape, before: last.map_or_else(|| now.clone(), |o| o.now), now, hold })
        }).collect();
    }

    /// Where smoke is, and what happened to it since the last picture. Whoever knows what is solid tells it in each tick.
    pub fn air<T>(&self, f: impl FnOnce(&mut AirPlan) -> T) -> T {
        f(&mut self.0.borrow_mut().air)
    }

    /// Where water is, its surface heightfields and recent splashes.
    pub fn water<T>(&self, f: impl FnOnce(&mut WaterPlan) -> T) -> T {
        f(&mut self.0.borrow_mut().water)
    }

    pub(crate) fn broken_shapes(&self) -> Vec<String> {
        let mut all: Vec<String> = self.0.borrow().broken.values().map(|b| b.shape.clone()).collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    pub(crate) fn with_broken<T>(&self, entity: Entity, f: impl FnOnce(&Broken) -> T) -> Option<T> {
        self.0.borrow().broken.get(&entity.index).filter(|b| b.entity == entity).map(f)
    }

    /// All its triangles in the rest pose, for physics. Waits until it is loaded.
    pub fn shape(&self, name: &str) -> Result<Shape> {
        let model = self.get(name, true)?.ok_or("not loaded")?;
        Ok(rest(&model))
    }

    /// Seconds that a clip takes. Waits until the model is loaded, so that every run is the same.
    pub fn duration(&self, name: &str, clip: &str) -> Result<f32> {
        let model = self.get(name, true)?.ok_or("not loaded")?;
        let clip = model.clip(clip).ok_or_else(|| model.no_clip(name, clip))?;
        Ok(model.cooked.clips()[clip].duration)
    }

    /// The parts and bones of a thing's model in the world, as its animations have them now: name, parent and place.
    /// Waits until the model is loaded.
    pub fn bones(&self, world: &World, entity: Entity) -> Result<Vec<Bone>> {
        let thing = row_of::<Model>(world, entity.index).ok_or("it has no model")?;
        let place = row_of::<Place>(world, entity.index).ok_or("it has no place")?;
        let name = world.texts.get(thing.shape);
        let model = self.get(name, true)?.ok_or("not loaded")?;
        let (mut pose, mut other) = (Pose::default(), Pose::default());
        let clips = Clips::of(world, entity.index, thing.shape);
        match model.playing(&clips, name, &mut Vec::new()) {
            Some(playing) => model.rig.evaluate(&model.cooked, playing, &mut pose, &mut other),
            None => model.rig.rest(&model.cooked, &mut pose),
        }
        let whole = in_world(world, place).matrix();
        let one = |(i, node): (usize, &CookedNode)| Bone {
            name: model.cooked.string(node.name).to_string(),
            parent: (node.parent != NONE_U32).then_some(node.parent),
            place: whole * pose.world[i],
        };
        Ok(model.cooked.nodes().iter().enumerate().map(one).collect())
    }

    /// The files of colour, normal, surface and glow of a model's material.
    pub(crate) fn material(&self, name: &str, material: u32) -> [PictureFile; 4] {
        const NONE: [PictureFile; 4] = [PictureFile::None, PictureFile::None, PictureFile::None, PictureFile::None];
        let mut inner = self.0.borrow_mut();
        let Inner { assets, known, .. } = &mut *inner;
        match (assets, known.get(name).and_then(|k| k.file)) {
            (Some(assets), Some(file)) => assets.material_pictures(file, material),
            _ => NONE,
        }
    }

    /// The same for one image. Its normal and surface are files next to it with `_normal` and `_orm` in their names.
    pub(crate) fn image(&self, name: &str) -> [PictureFile; 4] {
        let maker = self.0.borrow().maker.clone();
        if let Some(made) = maker.and_then(|m| m.image(name)) {
            return made;
        }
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
                (None, Some(AssetState::Ready)) => PictureFile::Broken(format!("{name}: it isn't a picture")),
                (None, _) => PictureFile::Broken(assets.error(h).map_or("it is gone".into(), |e| e.to_string())),
            };
        }
        out
    }

    /// The file behind a name, for pictures that aren't compressed.
    pub fn find(&self, name: &str) -> Option<PathBuf> {
        self.0.borrow().assets.as_ref()?.path(name)
    }

    /// The fonts in the game's folder.
    pub(crate) fn fonts(&self) -> Vec<PathBuf> {
        self.0.borrow().assets.as_ref().map_or(Vec::new(), |a| a.files(&[".ttf", ".otf"]))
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
    match Rig::new(&model.cooked) {
        Ok(rig) => {
            known.model = Some(Rc::new(Loaded { cooked: model.cooked.clone(), rig, version }));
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
    Ok(Loaded { cooked, rig, version })
}

/// See `Library::bones`.
#[derive(Clone, Debug)]
pub struct Bone {
    pub name: String,
    pub parent: Option<u32>,
    pub place: Mat4,
}

impl Loaded {
    /// The numbers of the clips that should play. What the model doesn't have is added to `troubles`.
    pub(crate) fn playing(&self, clips: &Clips, name: &str, troubles: &mut Vec<String>) -> Option<Playing> {
        let mut clip_of = |clip: &str| {
            let found = self.clip(clip);
            if found.is_none() {
                troubles.push(self.no_clip(name, clip));
            }
            found
        };
        let (clip, time) = clips.animation.as_ref()?;
        if let Some(request) = &clips.pending {
            clip_of(request);
        }
        let before = clips.outgoing.as_ref().and_then(|(clip, time, done)| Some((clip_of(clip)?, *time, *done)));
        Some(Playing { clip: clip_of(clip)?, time: *time, before })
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
