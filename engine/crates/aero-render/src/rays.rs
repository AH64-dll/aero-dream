//! What rays can hit of the things that bend: triangles in other places in each picture.
use crate::data::{MaterialData, Rows};
use crate::kept::{ray_instance, CUT, EXACT_RAYS, ROUGH_RAYS};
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

/// What rays can hit that is new in each picture. The rest is in `Kept`.
#[derive(Default)]
pub struct Rays {
    list: Vec<Instance>,
    /// Structures of things that bend, by the index of their entity and the number of the part.
    moving: BTreeMap<(u32, u32), Moving>,
    /// What to build now: the entity, its triangles, and where it is in `list`.
    bent: Vec<((u32, u32), Geometry, usize)>,
}

impl Rays {
    /// `number` is the one that shaders get back when they hit it.
    /// `bent` has other vertices than the mesh, and says whether they are new.
    pub(crate) fn add(&mut self, mesh: &Mesh, bent: Option<(u64, bool)>, part: u32, entity: Entity, rows: Rows, number: u32, material: &MaterialData) {
        let Some(structure) = mesh.structure else { return };
        let mut new = ray_instance(structure.address, &rows, number, material);
        if new.structure == 0 {
            return;
        }
        if let Some((vertices, is_new)) = bent {
            let key = (entity.index, part);
            let old = self.moving.entry(key).or_insert(Moving { generation: entity.generation, count: mesh.ray_count, structure: None, is_seen: true });
            let is_same = old.generation == entity.generation && old.count == mesh.ray_count;
            (old.generation, old.count, old.is_seen) = (entity.generation, mesh.ray_count, true);
            match old.structure {
                Some(own) if is_same && !is_new => new.structure = own.address,
                _ => self.bent.push((key, mesh.geometry(vertices), self.list.len())),
            }
        }
        self.list.push(new);
    }

    /// Something that only its owner changes (with its material so holed foliage lets rays pass through gaps).
    pub(crate) fn add_still(&mut self, structure: Structure, rows: Rows, number: u32) {
        self.list.push(ray_instance(structure.address, &rows, number, &MaterialData::default()));
    }

    pub(crate) fn add_still_mat(&mut self, structure: Structure, rows: Rows, number: u32, material: &MaterialData) {
        self.list.push(ray_instance(structure.address, &rows, number, material));
    }

    /// Leaves: exact ones for eyes and the sun if they are near, and for all else some without holes.
    pub(crate) fn add_leaves(&mut self, exact: Structure, cut: Option<Structure>, rough: Structure, rows: Rows, number: u32, material: &MaterialData, is_near: bool) {
        let mut all = ray_instance(rough.address, &rows, number, &MaterialData::default());
        if is_near {
            let mut near = ray_instance(exact.address, &rows, number, material);
            near.number_mask = number & 0xff_ffff | EXACT_RAYS << 24;
            if let Some(cut) = cut {
                near = Instance { structure: cut.address, flags: Instance::FLAGS, number_mask: near.number_mask | CUT, ..near };
            }
            all.number_mask = number & 0xff_ffff | ROUGH_RAYS << 24;
            self.list.push(near);
        }
        self.list.push(all);
    }

    /// Builds the structures of what was bent, and gives all that was added since the last time.
    pub fn build(&mut self, c: &mut Commands) -> Result<Vec<Instance>> {
        let mut gone = Vec::new();
        self.moving.retain(|_, m| {
            let stays = std::mem::take(&mut m.is_seen);
            if !stays {
                gone.extend(m.structure.take());
            }
            stays
        });
        gone.into_iter().for_each(|s| c.gpu.destroy_structure(s));
        let mut list = std::mem::take(&mut self.list);
        if !c.gpu.has_ray_query {
            self.bent.clear();
            return Ok(Vec::new());
        }
        let mut jobs: Vec<_> = self.bent.iter().map(|(e, geometry, _)| (*geometry, self.moving.get_mut(e).and_then(|m| m.structure.take()))).collect();
        c.build(&mut jobs, true)?;
        for ((entity, _, at), (_, structure)) in self.bent.drain(..).zip(&jobs) {
            if let (Some(m), Some(s)) = (self.moving.get_mut(&entity), structure) {
                m.structure = Some(*s);
                list[at].structure = s.address;
            }
        }
        Ok(list)
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        self.moving.into_values().filter_map(|m| m.structure).for_each(|s| gpu.destroy_structure(s));
    }
}
