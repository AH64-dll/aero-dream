//! Models on the GPU: triangles in clusters that are culled one by one, and what rays hit.
use crate::cutout::{cut, LeafKind};
use crate::data::{Block, MeshData};
use crate::library::Loaded;
use crate::Result;
use aero_assets::{CookedMaterial, CookedModelData, CookedPart, PictureFile, NONE_U32};
use aero_cluster::{Cluster, Vertex};
use aero_gpu::{Buffer, Commands, Geometry, Memory, Structure};
use aero_math::{Vec3, Vec4};
use std::rc::Rc;

/// Rays need fewer triangles than eyes.
const MOST_RAY_TRIANGLES: usize = 20_000;
/// The same for what bends, whose structures change in each picture.
const MOST_BENT_RAY_TRIANGLES: usize = 6_000;

/// The triangles of the finest version that has no more than `most`, or of the coarsest there is, and its error.
fn for_rays(m: &CookedModelData, part: &CookedPart, most: usize) -> (Vec<[u32; 3]>, f32) {
    let clusters = clusters(m, part);
    let mut errors: Vec<f32> = clusters.iter().map(|c| c.own_error).collect();
    errors.sort_unstable_by(f32::total_cmp);
    errors.dedup();
    let has = |c: &Cluster, e: f32| c.own_error <= e && c.above_error > e;
    let count = |e: f32| clusters.iter().filter(|c| has(c, e)).map(|c| c.triangles as usize).sum::<usize>();
    let first = errors.partition_point(|e| count(*e) > most).min(errors.len().saturating_sub(1));
    let error = errors.get(first).copied().unwrap_or(0.0);
    let mut out = Vec::new();
    for c in clusters.iter().filter(|c| has(c, error)) {
        for t in 0..c.triangles {
            let packed = m.triangles()[(c.first_triangle + t) as usize];
            out.push([0, 8, 16].map(|shift| m.corners()[(c.first_vertex + (packed >> shift & 255)) as usize] - part.vertex_first));
        }
    }
    (out, error)
}

/// How much of a triangle with leaves on it is leaf. See `leaves_cover_this_much`.
pub(crate) const LEAF_COVER: f32 = 0.28;
/// How much of that light from everywhere meets. Crowns that grow into each other hold many more leaves than real ones, and
/// with all of them the ground of a wood had a few parts in 100,000 of the daylight, where real ones have about one in 100.
/// Under a tree that stands alone it changes nothing that one sees.
const LEAVES_IN_THE_WAY: f32 = 0.18;

/// Corners of triangles without holes that stand for those with leaves on them, one for each of `rays`: rays that
/// ask for light from everywhere needn't look at a picture for each leaf.
fn leaves(all: &[Vertex], rays: &[[u32; 3]]) -> Vec<Vec3> {
    let shrink = (LEAF_COVER * LEAVES_IN_THE_WAY).sqrt();
    rays.iter()
        .flat_map(|t| {
            let p = t.map(|i| all[i as usize].position);
            let middle = (p[0] + p[1] + p[2]) * (1.0 / 3.0);
            p.map(|at| middle + (at - middle) * shrink)
        })
        .collect()
}

fn clusters<'a>(m: &'a CookedModelData, part: &CookedPart) -> &'a [Cluster] {
    &m.clusters()[part.cluster_first as usize..(part.cluster_first + part.cluster_count) as usize]
}

/// Triangles with one material that move as one, or with bones.
pub(crate) struct Mesh {
    pub data: MeshData,
    pub part: CookedPart,
    pub ray_count: u32,
    pub structure: Option<Structure>,
    /// For rays that needn't be exact, if it has leaves.
    pub leaves: Option<Structure>,
    /// For rays that are, if it has leaves that could be cut out of their pictures.
    pub cut: Option<Structure>,
    /// Where its joints and weights are, or 0.
    pub joints: u64,
    pub weights: u64,
    pub sphere: Vec4,
    /// What the plain way of drawing needs instead of all that is on the GPU.
    pub lean: Option<Rc<crate::plain_mesh::Lean>>,
    /// Mistakes from large to small, and how many of the vertices are needed if none may be larger.
    needs: Vec<(f32, u32)>,
}

/// How many of the first vertices the clusters use that stand for larger and larger mistakes.
fn needs(m: &CookedModelData, part: &CookedPart) -> Vec<(f32, u32)> {
    let most = |c: &Cluster| m.corners()[c.first_vertex as usize..(c.first_vertex + c.vertices) as usize].iter().max().map_or(0, |v| v + 1 - part.vertex_first);
    let mut all: Vec<(f32, u32)> = clusters(m, part).iter().map(|c| (c.above_error, most(c))).collect();
    all.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)));
    let mut count = 0;
    all.retain(|n| {
        let is_more = n.1 > count;
        count = count.max(n.1);
        is_more
    });
    all
}

fn block_of(all: &[Cluster]) -> Block {
    // Around some spheres: from the middle of the box around them.
    let around = |spheres: &mut dyn Iterator<Item = Vec4>| {
        let spheres: Vec<Vec4> = spheres.collect();
        let bounds = spheres.iter().fold(aero_math::Aabb::EMPTY, |b, s| aero_math::Aabb { min: b.min.min(s.xyz() - Vec3::splat(s.w)), max: b.max.max(s.xyz() + Vec3::splat(s.w)) });
        let middle = bounds.center();
        // A little more, since numbers are rounded.
        middle.extend(spheres.iter().map(|s| (s.xyz() - middle).length() + s.w).fold(0.0, f32::max) * 1.0001)
    };
    Block {
        sphere: around(&mut all.iter().map(|c| c.sphere)),
        wide: around(&mut all.iter().flat_map(|c| [Some(c.own), Some(c.above).filter(|_| c.above_error < f32::MAX)]).flatten()),
        least_own: all.iter().map(|c| c.own_error).fold(f32::MAX, f32::min),
        most_above: all.iter().map(|c| c.above_error).fold(0.0, f32::max),
    }
}

impl Mesh {
    /// Its triangles for rays, with these vertices.
    pub fn geometry(&self, vertices: u64) -> Geometry {
        let stride = std::mem::size_of::<Vertex>() as u32;
        Geometry::Triangles { vertices, stride, vertex_count: self.part.vertex_count, corners: self.data.rays, count: self.ray_count }
    }

    /// How many of its first vertices are used by what is as fine as `error` or coarser.
    pub fn needed(&self, error: f32) -> u32 {
        match self.needs.partition_point(|n| n.0 > error) {
            0 => self.part.vertex_count,
            n => self.needs[n - 1].1,
        }
    }

    pub fn bends(&self) -> bool {
        self.joints != 0 && self.part.skin_index != NONE_U32 || self.part.morph_count != 0
    }
}

/// One version of a model.
pub(crate) struct Stock {
    pub model: Rc<Loaded>,
    pub meshes: Vec<Mesh>,
    /// The pictures of each material, as soon as somebody asked.
    pub pictures: Vec<Option<[PictureFile; 4]>>,
    buffer: Option<Buffer>,
}

impl Stock {
    /// For the plain way of drawing: nothing of it goes to the GPU.
    pub fn lean(model: Rc<Loaded>) -> Stock {
        let m = &model.cooked;
        let meshes = m.parts().iter().map(|part| {
            let lean = Rc::new(crate::plain_mesh::Lean::new(&model, part));
            let sphere = lean.sphere;
            Mesh { data: MeshData { whole: sphere, unit: 1.0, ..Default::default() }, part: *part, ray_count: 0, structure: None, leaves: None, cut: None, joints: lean.joints.len() as u64, weights: 0, sphere, lean: Some(lean), needs: Vec::new() }
        });
        Stock { meshes: meshes.collect(), pictures: vec![None; m.material_count()], buffer: None, model: model.clone() }
    }

    /// `has_leaves` says which materials are pictures of leaves, and `is_shared` that they are on the one of forests.
    pub fn upload(c: &mut Commands, model: Rc<Loaded>, is_shared: bool, has_leaves: impl Fn(&CookedMaterial) -> bool) -> Result<Stock> {
        fn bytes<T>(all: &[T]) -> u64 {
            (all.len() * std::mem::size_of::<T>()) as u64
        }
        let m = &model.cooked;
        // Every part counts its vertices from its own first one, so that bent copies need room for nothing else.
        let mut corners = m.corners().to_vec();
        let mut rays: Vec<[u32; 3]> = Vec::new();
        let mut made = Vec::with_capacity(m.part_count());
        let mut small: Vec<Vec3> = Vec::new();
        let mut leafy = Vec::new();
        let (mut pieces, mut codes, mut cuts): (Vec<Vec3>, Vec<u32>, Vec<(usize, u32, u32)>) = Default::default();
        for part in m.parts() {
            let is_bent = part.skin_index != NONE_U32 || part.morph_count != 0;
            let (mut list, error) = for_rays(m, part, if is_bent { MOST_BENT_RAY_TRIANGLES } else { MOST_RAY_TRIANGLES });
            let leaf = m.materials().get(part.material_index as usize).filter(|look| c.gpu.has_ray_query && !list.is_empty() && has_leaves(look));
            if leaf.is_some_and(|look| look.waxy >= 0.5) {
                // Rays see leaves from both sides anyway.
                let mut known = std::collections::BTreeSet::new();
                let own = &m.vertices()[part.vertex_first as usize..];
                list.retain(|t| {
                    let mut key = t.map(|i| own[i as usize].position.to_array().map(f32::to_bits));
                    key.sort_unstable();
                    known.insert(key)
                });
            }
            if let Some(look) = leaf {
                let own = &m.vertices()[part.vertex_first as usize..(part.vertex_first + part.vertex_count) as usize];
                leafy.push((made.len(), small.len() as u64, list.len() as u32));
                small.extend(leaves(own, &list));
                if let Some(kind) = LeafKind::of(m.string(look.name)).or(is_shared.then_some(LeafKind::Shared)) {
                    let (corners, own_codes) = cut(own, &list, kind, look.waxy >= 0.5);
                    if !own_codes.is_empty() {
                        cuts.push((made.len(), codes.len() as u32, own_codes.len() as u32));
                        pieces.extend(corners);
                        codes.extend(own_codes);
                    }
                }
            }
            made.push((rays.len() as u64, list.len() as u32, error));
            rays.extend(list);
            for c in clusters(m, part).iter().filter(|c| c.vertices > 0 && part.vertex_first > 0) {
                corners[c.first_vertex as usize..(c.first_vertex + c.vertices) as usize].iter_mut().for_each(|v| *v -= part.vertex_first);
            }
        }
        let most = leafy.iter().map(|l| l.2).chain(cuts.iter().map(|l| l.2)).map(|n| n * 3).max().unwrap_or(0);
        let counted: Vec<u32> = (0..most).collect();
        let blocks: Vec<Block> = m.parts().iter().flat_map(|part| clusters(m, part).chunks(64).map(block_of)).collect();
        let sizes = [
            bytes(m.vertices()), bytes(m.clusters()), bytes(&corners), bytes(m.triangles()),
            bytes(&rays), bytes(m.colors()), bytes(m.joints()), bytes(m.weights()), bytes(&small), bytes(&counted),
            bytes(&pieces), bytes(&codes), bytes(&blocks),
        ];
        let mut first_block = 0;
        let mut starts = [0u64; 13];
        let mut size = 0u64;
        for (start, bytes) in starts.iter_mut().zip(sizes) {
            *start = size.next_multiple_of(16);
            size = *start + bytes;
        }
        let buffer = c.gpu.buffer(size.max(16), Memory::Gpu)?;
        let room = c.room(size)?;
        room.write(starts[0], m.vertices());
        room.write(starts[1], m.clusters());
        room.write(starts[2], &corners);
        room.write(starts[3], m.triangles());
        room.write(starts[4], &rays);
        room.write(starts[5], m.colors());
        room.write(starts[6], m.joints());
        room.write(starts[7], m.weights());
        room.write(starts[8], &small);
        room.write(starts[9], &counted);
        room.write(starts[10], &pieces);
        room.write(starts[11], &codes);
        room.write(starts[12], &blocks);
        c.copy(&room, &buffer, 0);
        c.barrier(Commands::COPY, Commands::ALL);
        let at = |i: usize, first: u32, each: u64| if sizes[i] == 0 { 0 } else { buffer.address + starts[i] + first as u64 * each };
        let mut meshes = Vec::with_capacity(m.part_count());
        for (part, (first_ray, ray_count, ray_error)) in m.parts().iter().zip(made) {
            let all = &m.vertices()[part.vertex_first as usize..(part.vertex_first + part.vertex_count) as usize];
            let bounds = all.iter().fold(aero_math::Aabb::EMPTY, |b, v| aero_math::Aabb { min: b.min.min(v.position), max: b.max.max(v.position) });
            let sphere = bounds.center().extend(bounds.half().length());
            let vertices = at(0, part.vertex_first, 24);
            let data = MeshData {
                vertices,
                before: vertices,
                clusters: at(1, part.cluster_first, 88),
                corners: at(2, 0, 4),
                triangles: at(3, 0, 4),
                rays: at(4, first_ray as u32, 12),
                colors: at(5, part.vertex_first, 4),
                ray_error,
                whole: sphere,
                top: match clusters(m, part) {
                    [.., last] if last.above_error == f32::MAX && clusters(m, part).iter().filter(|c| c.above_error == f32::MAX).count() == 1 => part.cluster_count - 1,
                    _ => NONE_U32,
                },
                unit: 1.0,
                blocks: at(12, first_block, 40),
                is_sided: all.iter().all(|v| [v.uv.x, v.uv.y].iter().all(|u| *u == 0.0 || *u == 1.0)) as u32,
                ..Default::default()
            };
            first_block += part.cluster_count.div_ceil(64);
            let number = meshes.len();
            let data = MeshData { cut: cuts.iter().find(|l| l.0 == number).map_or(0, |l| at(11, l.1, 4)), ..data };
            meshes.push(Mesh { data, part: *part, ray_count, structure: None, leaves: None, cut: None, joints: at(6, part.vertex_first, 8), weights: at(7, part.vertex_first, 8), sphere, lean: None, needs: needs(m, part) });
        }
        if c.gpu.has_ray_query {
            let has_some = |mesh: &&mut Mesh| mesh.ray_count > 0;
            let list: Vec<_> = meshes.iter_mut().filter(has_some).map(|mesh| mesh.geometry(mesh.data.vertices)).collect();
            let made = c.build_set(&list)?;
            for (mesh, structure) in meshes.iter_mut().filter(has_some).zip(made) {
                mesh.structure = Some(structure);
            }
            let list: Vec<_> = leafy.iter().map(|&(_, first, count)| Geometry::Triangles { vertices: at(8, first as u32, 12), stride: 12, vertex_count: count * 3, corners: at(9, 0, 4), count }).collect();
            for (&(part, ..), structure) in leafy.iter().zip(c.build_set(&list)?) {
                meshes[part].leaves = Some(structure);
            }
            let list: Vec<_> = cuts.iter().map(|&(_, first, count)| Geometry::Triangles { vertices: at(10, first * 3, 12), stride: 12, vertex_count: count * 3, corners: at(9, 0, 4), count }).collect();
            for (&(part, ..), structure) in cuts.iter().zip(c.build_set(&list)?) {
                meshes[part].cut = Some(structure);
            }
        }
        let pictures = vec![None; m.material_count()];
        Ok(Stock { meshes, pictures, buffer: Some(buffer), model })
    }

    pub fn destroy(self, gpu: &mut aero_gpu::Gpu) {
        for structure in self.meshes.iter().flat_map(|m| [m.structure, m.leaves, m.cut]).flatten() {
            gpu.destroy_structure(structure);
        }
        self.buffer.iter().for_each(|b| gpu.destroy_buffer(b));
    }
}
