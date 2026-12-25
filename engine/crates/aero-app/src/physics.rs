//! Bodies in 3D and 2D, and creatures that find their way and notice others.
use aero_game::{Around, System};
use aero_math::{Aabb, Vec4};
use aero_mech::{SolidKind, SolidNear, Mechanics, MeshData, MeshSource, Pattern};
use aero_mech2d::{is_flat_world, Mechanics2D};
use aero_minds::Minds;
use aero_render::{Library, Moved, Shape, Solid, WaterGridRef};
use crate::limp::Limp;
use crate::soft::Soft;
use aero_script::abi::{RayAsk, RayHit};
use aero_script::{row_of, rows, Place, Smoke};
use aero_world::bytes::{put, Reader};
use aero_world::World;
use std::collections::BTreeMap;
use std::sync::Arc;

type Result<T> = crate::Result<T>;

/// Only descriptions have spaces and no end of a file name.
fn is_exact(name: &str) -> bool {
    name.contains(' ') && ![".glb", ".gltf", ".obj"].iter().any(|end| name.ends_with(end))
}

/// The triangles that things look like, for bodies that take their shape from them.
struct Shapes {
    library: Library,
    known: BTreeMap<String, Option<(Aabb, Shape)>>,
}

impl MeshSource for Shapes {
    fn mesh(&mut self, name: &str) -> Option<MeshData<'_>> {
        let kept = self.known.entry(name.into()).or_insert_with(|| {
            // The renderer tells about files that don't work.
            let shape = self.library.shape(name).ok()?;
            Some((Aabb::of(&shape.positions), shape))
        });
        let (bounds, shape) = kept.as_ref()?;
        let is_exact = is_exact(name);
        Some(MeshData { bounds: *bounds, vertices: &shape.positions, indices: &shape.triangles, is_exact })
    }
}

/// Works in worlds with depth.
pub(crate) struct Physics {
    mechanics: Mechanics,
    is_on: bool,
    library: Library,
    soft: Soft,
    limp: Limp,
}

impl Physics {
    pub fn new(library: Library) -> Physics {
        let mut out =
            Physics { mechanics: Mechanics::new(), is_on: false, library, soft: Soft::default(), limp: Limp::default() };
        out.clear();
        out
    }

    fn clear(&mut self) {
        let shapes = Shapes { library: self.library.clone(), known: BTreeMap::new() };
        self.mechanics = Mechanics::with_meshes(Box::new(shapes));
        self.soft.clear();
        self.limp = Limp::default();
        self.library.set_broken(std::iter::empty(), false);
        self.library.air(|air| air.clear());
        self.library.water(|water| water.clear());
    }

    /// Hands everything to the renderer whose parts move by themselves: what is broken, hangs, or fell.
    fn show_moved(&mut self, world: &World, follows: bool) {
        // Made when the thing appears, not in the moment when it breaks.
        for pattern in self.mechanics.patterns() {
            let name = broken_name(pattern);
            if !self.library.has(&name) {
                if let Err(why) = self.library.put(&name, &broken_shape(pattern)) {
                    eprintln!("pieces of {name}: {why}");
                }
            }
        }
        let broken = self.mechanics.rubble().into_iter();
        let broken = broken.map(|r| Moved { entity: r.entity, shape: broken_name(r.pattern), pieces: r.cells, hold: None });
        let soft = self.soft.show(world, &self.mechanics, &self.library);
        let limp = self.limp.show(world, &self.mechanics, &self.library);
        self.library.set_broken(broken.chain(soft).chain(limp), follows);
    }

    /// Tells the smoke what happened in this tick. Without physics it flows too, but through everything.
    fn show_air(&self, world: &World, dt: f32) {
        let (entities, all) = rows::<Smoke>(world);
        let smokes: Vec<_> = entities.iter().zip(all).filter_map(|(i, s)| Some((world.entity(*i)?, *s, row_of::<Place>(world, *i)?.position))).collect();
        let booms: &[_] = if self.is_on { &self.mechanics.booms } else { &[] };
        self.library.air(|air| air.tick(&smokes, world.tick as f64 * dt as f64, booms.iter().copied(), |bounds| {
            if !self.is_on {
                return Default::default();
            }
            let (still, moving) = self.mechanics.solids_near(bounds);
            (still.iter().map(solid).collect(), moving.iter().map(solid).collect())
        }));
    }

    /// Hands simulated water surfaces and splashes to the renderer.
    fn show_water(&self, world: &World, dt: f32, with_splashes: bool) {
        let now = world.tick as f64 * dt as f64;
        if !self.is_on {
            self.library.water(|water| water.clear());
            return;
        }
        let splashes = if with_splashes { &self.mechanics.splashes[..] } else { &[] };
        self.library.water(|water| {
            water.tick(
                self.mechanics.waters().map(|v| WaterGridRef {
                    entity: v.entity,
                    corner: v.grid.corner,
                    cell: v.grid.cell,
                    size: v.grid.size,
                    ground: &v.grid.ground,
                    depth: &v.grid.depth,
                    along_x: &v.grid.along_x,
                    along_z: &v.grid.along_z,
                    rise: &v.grid.rise,
                    foam: &v.grid.foam,
                    is_still: v.grid.is_still,
                    sim_time: v.time,
                }),
                splashes.iter().map(|s| (s.at, s.size, s.speed)),
                now,
            );
        });
    }
}

fn solid(s: &SolidNear) -> Solid {
    let kind = match s.kind {
        SolidKind::Box => 0,
        SolidKind::Sphere => 1,
        SolidKind::Capsule => 2,
        SolidKind::Cylinder => 3,
        SolidKind::Triangle => 4,
    };
    Solid { turn: s.turn, at: s.at, kind, half: s.half, pad: 0.0, velocity: s.velocity, pad2: 0.0, spin: s.spin, pad3: 0.0 }
}

fn broken_name(pattern: &Pattern) -> String {
    let c = &pattern.cut;
    format!("broken {:?} {} {} {} {} {}", c.kind, c.half.x, c.half.y, c.half.z, c.size, c.seed)
}

fn broken_shape(pattern: &Pattern) -> Shape {
    let m = &pattern.mesh;
    Shape {
        positions: m.positions.clone(),
        normals: m.normals.clone(),
        uvs: m.uvs.clone(),
        triangles: m.triangles.clone(),
        // Fresh breaks are a little darker than what the weather has bleached.
        colors: m.cells.iter().map(|(_, is_break)| if *is_break { Vec4::new(0.72, 0.7, 0.68, 1.0) } else { Vec4::ONE }).collect(),
        joints: m.cells.iter().map(|(cell, _)| [*cell as u16, 0, 0, 0]).collect(),
        weights: vec![Vec4::new(1.0, 0.0, 0.0, 0.0); m.positions.len()],
        has_morphs: true,
        ..Shape::default()
    }
}

impl System for Physics {
    fn name(&self) -> &'static str {
        "physics"
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        self.is_on = !is_flat_world(world);
        if self.is_on {
            self.limp.begin(world, &mut self.mechanics, &self.library);
            self.mechanics.step(world, around.pool, around.dt);
            self.show_moved(world, true);
        }
        self.show_air(world, around.dt);
        self.show_water(world, around.dt, true);
    }

    fn save(&self) -> Vec<u8> {
        let mechanics = self.mechanics.save();
        let mut out = Vec::with_capacity(mechanics.len() + 16);
        put(&mut out, mechanics.len() as u32);
        out.extend(mechanics);
        out.extend(self.limp.save());
        out
    }

    fn load(&mut self, world: &World, bytes: &[u8]) -> Result<()> {
        if bytes.is_empty() {
            self.clear();
            return Ok(());
        }
        self.is_on = !is_flat_world(world);
        let mut r = Reader::new(bytes);
        let count = r.u32()? as usize;
        let mechanics = r.take(count)?;
        let limp = Limp::load(&bytes[4 + count..])?;
        self.mechanics.load(world, mechanics)?;
        self.limp = limp;
        self.soft.clear();
        self.show_moved(world, false);
        self.library.air(|air| air.clear());
        self.show_water(world, 1.0 / 60.0, false);
        Ok(())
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

pub(crate) struct Creatures(Minds, Library);

impl Creatures {
    /// They walk on what things look like, as physics has it.
    pub fn new(library: Library) -> Creatures {
        let (shapes, mut known) = (library.clone(), BTreeMap::<String, Option<Arc<aero_minds::Solid>>>::new());
        let mut minds = Minds::new();
        minds.solids = Some(Box::new(move |name| {
            if let Some(solid) = known.get(name) {
                return solid.clone();
            }
            let solid = shapes.shape(name).ok().map(|s| {
                let bounds = Aabb::of(&s.positions);
                Arc::new(aero_minds::Solid { bounds, positions: s.positions, triangles: s.triangles, is_exact: is_exact(name) })
            });
            known.insert(name.into(), solid.clone());
            solid
        }));
        Creatures(minds, library)
    }
}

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
            *self = Creatures::new(self.1.clone());
            return Ok(());
        }
        self.0.load(world, bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_things_have_a_bone_for_each_piece() {
        use aero_mech::{Cut, PatternKind};
        for kind in [PatternKind::Stone, PatternKind::Brick] {
            let pattern = Pattern::new(Cut { kind, half: aero_math::Vec3::new(2.0, 1.0, 0.15), size: 0.4, seed: 1 });
            let library = Library::default();
            library.put("wall", &broken_shape(&pattern)).unwrap();
            let model = library.get("wall", true).unwrap().unwrap();
            let part = model.cooked.parts()[0];
            assert_eq!(model.cooked.nodes().len(), pattern.cells.len() + 1);
            assert_eq!(model.cooked.skins()[0].joint_count as usize, pattern.cells.len());
            assert!(part.cluster_count > 0 && part.skin_index == 0);
            assert_eq!(model.cooked.joints().len(), part.vertex_count as usize);
        }
    }
}
