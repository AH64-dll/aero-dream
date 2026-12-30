//! Shapes of bodies that will be needed soon, made on another thread. A tick that needs one that isn't done waits for
//! it, or makes it itself, so the world is the same with and without this.
use aero_groups::Coming;
use aero_math::Aabb;
use aero_mech::{Fit, MeshData, SolidShape as Solid};
use aero_render::{Library, Shape};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};

type Key = (String, Fit);

/// Those that are made or being made, until somebody takes them.
#[derive(Clone, Default)]
pub(crate) struct Made(Arc<Mutex<List>>);

#[derive(Default)]
struct List {
    all: BTreeMap<Key, (u32, Arc<OnceLock<Solid>>)>,
    /// Whoever asked for these came first and made them.
    late: BTreeSet<Key>,
}

impl Made {
    fn list(&self) -> std::sync::MutexGuard<'_, List> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// If somebody makes it right now, this waits.
    pub fn take(&self, name: &str, fit: &Fit, version: u32) -> Option<Solid> {
        let key = (name.to_string(), *fit);
        let mut list = self.list();
        let Some((_, one)) = list.all.remove(&key).filter(|m| m.0 == version) else {
            list.late.insert(key);
            return None;
        };
        drop(list);
        match Arc::try_unwrap(one) {
            Ok(one) => one.into_inner(),
            Err(one) => Some(one.wait().clone()),
        }
    }
}

pub(crate) fn data((bounds, shape): &(Aabb, Shape)) -> MeshData<'_> {
    MeshData { bounds: *bounds, vertices: &shape.positions, indices: &shape.triangles }
}

pub(crate) struct Early {
    pub coming: Coming,
    pub made: Made,
    /// Whoever was made once is known to physics from then on.
    asked: BTreeSet<Key>,
}

impl Early {
    pub fn new(coming: Coming) -> Early {
        Early { coming, made: Made::default(), asked: BTreeSet::new() }
    }

    pub fn clear(&mut self) {
        self.asked.clear();
        *self.made.list() = List::default();
    }

    /// Begins with whatever was announced.
    pub fn look(&mut self, library: &Library) {
        for soon in std::mem::take(&mut *self.coming.borrow_mut()) {
            let name = soon.model;
            if aero_shape::people::is_body_shape(&name) {
                continue;
            }
            let key = soon.body.map(|(b, scale)| (name.clone(), Fit::new(b.shape, b.kind == 2, b.half, scale)));
            let key = key.filter(|k| self.asked.insert(k.clone()));
            let made = self.made.clone();
            library.early(&name, move |model| {
                let Some(key) = key else { return };
                let cell = Arc::new(OnceLock::new());
                {
                    let mut list = made.list();
                    if list.late.contains(&key) {
                        return;
                    }
                    list.all.insert(key.clone(), (model.version, cell.clone()));
                }
                cell.get_or_init(|| key.1.make(Some(data(model.rest()))));
            });
        }
    }
}

/// From which version of each file bodies were made, so that they follow it when it is saved again.
#[derive(Default)]
pub(crate) struct Newer {
    pub used: Rc<RefCell<BTreeMap<String, u32>>>,
    changed: BTreeSet<String>,
}

impl Newer {
    /// Whose files are others now. `is_old`: bodies from a while ago came back, so all that ever changed counts.
    pub fn look(&mut self, library: &Library, is_old: bool) -> BTreeSet<String> {
        let mut now = BTreeSet::new();
        for (name, version) in self.used.borrow_mut().iter_mut() {
            let newest = library.version(name);
            if std::mem::replace(version, newest) != newest {
                now.insert(name.clone());
            }
        }
        self.changed.extend(now.iter().cloned());
        if is_old { self.changed.clone() } else { now }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aero_math::Vec3;

    #[test]
    fn a_shape_made_early_is_the_same_one() {
        let folder = std::env::temp_dir().join(format!("aero-early-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("slope.obj"), "v 0 0 0\nv 1 0 0\nv 1 1 1\nv 0 1 1\nf 1 2 3\nf 1 3 4\n").unwrap();
        let library = Library::open(&folder);
        let body = aero_script::Body { kind: 0, shape: 6, ..Default::default() };
        let coming = Coming::default();
        coming.borrow_mut().push(aero_groups::Soon { model: "slope.obj".into(), body: Some((body, Vec3::splat(2.0))) });
        let mut early = Early::new(coming);
        early.look(&library);
        let fit = Fit::new(6, false, Vec3::ZERO, Vec3::splat(2.0));
        let began = std::time::Instant::now();
        while early.made.list().all.is_empty() {
            library.poll();
            assert!(began.elapsed().as_secs() < 20, "nobody makes it");
        }
        let model = library.rest("slope.obj").unwrap();
        assert!(early.made.take("slope.obj", &fit, model.version + 1).is_none(), "of an older file");
        early.clear();
        early.coming.borrow_mut().push(aero_groups::Soon { model: "slope.obj".into(), body: Some((body, Vec3::splat(2.0))) });
        early.look(&library);
        while early.made.list().all.is_empty() {
            assert!(began.elapsed().as_secs() < 20, "nobody makes it again");
        }
        let (Some(Solid::TriMesh(made)), Solid::TriMesh(own)) = (early.made.take("slope.obj", &fit, model.version), fit.make(Some(data(model.rest())))) else { panic!("no meshes") };
        assert_eq!((made.vertices, made.indices), (own.vertices, own.indices));
        let _ = std::fs::remove_dir_all(folder);
    }
}
