//! Bodies in 3D and 2D, and creatures that find their way and notice others.
use aero_game::{Around, System};
use aero_math::Aabb;
use aero_mech::{Mechanics, MeshData, MeshSource};
use aero_mech2d::{is_flat_world, Mechanics2D};
use aero_minds::Minds;
use aero_render::{Models, Shape};
use aero_script::abi::{RayAsk, RayHit};
use aero_world::World;
use std::collections::BTreeMap;
use std::path::PathBuf;

type Result<T> = crate::Result<T>;

/// The triangles that things look like, for bodies that take their shape from them.
struct Shapes {
    models: Models,
    folder: PathBuf,
    known: BTreeMap<String, Option<(Aabb, Shape)>>,
}

impl MeshSource for Shapes {
    fn mesh(&mut self, name: &str) -> Option<MeshData<'_>> {
        let kept = self.known.entry(name.into()).or_insert_with(|| {
            // The renderer tells about files that don't work.
            let shape = self.models.shape(&self.folder, name).ok()?;
            Some((Aabb::of(&shape.positions), shape))
        });
        let (bounds, shape) = kept.as_ref()?;
        Some(MeshData { bounds: *bounds, vertices: &shape.positions, indices: &shape.triangles })
    }
}

/// Works in worlds with depth.
pub(crate) struct Physics {
    mechanics: Mechanics,
    is_on: bool,
    models: Models,
    folder: PathBuf,
}

impl Physics {
    pub fn new(models: Models, folder: PathBuf) -> Physics {
        let mut out = Physics { mechanics: Mechanics::new(), is_on: false, models, folder };
        out.clear();
        out
    }

    fn clear(&mut self) {
        let shapes = Shapes { models: self.models.clone(), folder: self.folder.clone(), known: BTreeMap::new() };
        self.mechanics = Mechanics::with_meshes(Box::new(shapes));
    }
}

impl System for Physics {
    fn name(&self) -> &'static str {
        "physics"
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        self.is_on = !is_flat_world(world);
        if self.is_on {
            self.mechanics.step(world, around.pool, around.dt);
        }
    }

    fn save(&self) -> Vec<u8> {
        self.mechanics.save()
    }

    fn load(&mut self, world: &World, bytes: &[u8]) -> Result<()> {
        if bytes.is_empty() {
            self.clear();
            return Ok(());
        }
        self.is_on = !is_flat_world(world);
        self.mechanics.load(world, bytes)
    }

    fn ray(&self, ask: &RayAsk) -> Option<RayHit> {
        if self.is_on { self.mechanics.ray(ask) } else { None }
    }
}

/// Works in flat worlds, where only x and y count.
#[derive(Default)]
pub(crate) struct Physics2D(Mechanics2D, bool);

impl System for Physics2D {
    fn name(&self) -> &'static str {
        "physics 2D"
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        self.1 = is_flat_world(world);
        if self.1 {
            self.0.step(world, around.pool, around.dt);
        }
    }

    fn save(&self) -> Vec<u8> {
        self.0.save()
    }

    fn load(&mut self, world: &World, bytes: &[u8]) -> Result<()> {
        if bytes.is_empty() {
            self.0 = Mechanics2D::new();
            return Ok(());
        }
        self.1 = is_flat_world(world);
        self.0.load(world, bytes)
    }

    fn ray(&self, ask: &RayAsk) -> Option<RayHit> {
        if self.1 { self.0.ray(ask) } else { None }
    }
}

#[derive(Default)]
pub(crate) struct Creatures(Minds);

impl System for Creatures {
    fn name(&self) -> &'static str {
        "minds"
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        self.0.step_with(world, around.pool, around.dt, Some(&|who, whom, from, to| {
            let way = to - from;
            let reach = way.length();
            if reach < 1e-4 {
                return true;
            }
            let ask = RayAsk { from, direction: way / reach, reach, ignore: who };
            around.ray(&ask).is_none_or(|hit| hit.entity == whom)
        }));
    }

    fn save(&self) -> Vec<u8> {
        self.0.save()
    }

    fn load(&mut self, world: &World, bytes: &[u8]) -> Result<()> {
        if bytes.is_empty() {
            self.0 = Minds::new();
            return Ok(());
        }
        self.0.load(world, bytes)
    }
}
