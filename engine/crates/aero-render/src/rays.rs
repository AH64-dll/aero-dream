//! What rays can hit in this frame: every instance, with its mesh's triangles or with those it was bent into.
use crate::data::Rows;
use crate::mesh::Mesh;
use crate::Result;
use aero_gpu::{Commands, Geometry, Gpu, Instance, Structure};
use aero_world::Entity;
use std::collections::BTreeMap;

struct Moving {
    generation: u32,
    /// The count of triangles that its structure was made for.
    count: u32,
    structure: Option<Structure>,
    is_seen: bool,
}

#[derive(Default)]
pub struct Rays {
    list: Vec<Instance>,
    /// Structures of things that bend, by the index of their entity.
    moving: BTreeMap<u32, Moving>,
    /// What to build now: the entity, its triangles, and where it is in `list`.
    bent: Vec<(u32, Geometry, usize)>,
    scene: Option<Structure>,
}

impl Rays {
    /// `number` is the one that shaders get back when they hit it.
    pub fn add(&mut self, mesh: &Mesh, vertices: u64, entity: Entity, rows: Rows, number: u32) {
        let Some(structure) = mesh.structure else { return };
        let rows = rows.map(|r| r.to_array());
        // A thing without any size would make a matrix that can't be turned round.
        let [a, b, c] = rows.map(|r| aero_math::Vec3::new(r[0], r[1], r[2]));
        if a.dot(b.cross(c)).abs() < 1e-12 {
            return;
        }
        if vertices != mesh.data.vertices {
            self.bent.push((entity.index, mesh.geometry(vertices), self.list.len()));
            let old = self.moving.entry(entity.index).or_insert(Moving { generation: entity.generation, count: mesh.ray_count, structure: None, is_seen: true });
            (old.generation, old.count, old.is_seen) = (entity.generation, mesh.ray_count, true);
        }
        self.list.push(Instance { rows, number_mask: number & 0xff_ffff | 0xff00_0000, flags: Instance::FLAGS, structure: structure.address });
    }

    /// Gives the address of the whole scene's structure, or 0 if there is nothing to hit.
    pub fn build(&mut self, c: &mut Commands) -> Result<u64> {
        let mut gone = Vec::new();
        self.moving.retain(|_, m| {
            let stays = std::mem::take(&mut m.is_seen);
            if !stays {
                gone.extend(m.structure.take());
            }
            stays
        });
        gone.into_iter().for_each(|s| c.gpu.destroy_structure(s));
        if !c.gpu.has_ray_query {
            return Ok(0);
        }
        let mut jobs: Vec<_> = self.bent.iter().map(|(e, geometry, _)| (*geometry, self.moving.get_mut(e).and_then(|m| m.structure.take()))).collect();
        c.build(&mut jobs, true)?;
        for ((entity, _, at), (_, structure)) in self.bent.drain(..).zip(&jobs) {
            if let (Some(m), Some(s)) = (self.moving.get_mut(&entity), structure) {
                m.structure = Some(*s);
                self.list[at].structure = s.address;
            }
        }
        let data = c.data(&self.list)?;
        let count = self.list.len() as u32;
        self.list.clear();
        let mut scene = [(Geometry::Instances { data, count }, self.scene.take())];
        c.barrier(Commands::RAYS, Commands::RAYS);
        c.build(&mut scene, true)?;
        self.scene = scene[0].1;
        c.barrier(Commands::RAYS, Commands::COMPUTE | Commands::RASTER);
        Ok(if count == 0 { 0 } else { self.scene.map_or(0, |s| s.address) })
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        let all = self.moving.into_values().filter_map(|m| m.structure).chain(self.scene);
        all.for_each(|s| gpu.destroy_structure(s));
    }
}
