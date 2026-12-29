//! Dynamic rendering for simulated cloth, twisted ropes, cables, chains, and XPBD soft bodies.
//! Topology (`clusters`, `corners`, `triangles`, `rays`) lives in a static GPU buffer and rebuilds
//! only on creation or tearing. Vertices are double-buffered for exact motion vectors, and ray
//! acceleration structures are refitted in place each frame a surface moves.
use crate::data::{rows, Instance, MaterialData, MeshData, Rows, COAT_ROUGH, METRIC, THIN};
use crate::kept::Kept;
use crate::library::Library;
use crate::rays::Rays;
use crate::scene::light as to_linear;
use crate::textures::Textures;
use crate::Result;
use aero_assets::{PictureFile, NONE_U32};
use aero_cluster::{fold, Cluster, Vertex};
use aero_gpu::{Buffer, Commands, Geometry, Gpu, Memory, Structure};
use aero_math::{Aabb, Affine, Mat4, Quat, Vec2, Vec3, Vec4, TAU};
use aero_world::Entity;
use std::collections::BTreeMap;

/// Material properties passed from world entities to cloth, ropes, chains, and soft bodies.
#[derive(Clone, Debug, PartialEq)]
pub struct SoftMat {
    pub color: Vec3,
    pub roughness: f32,
    pub metal: f32,
    pub clear: f32,
    pub coat: f32,
    pub fuzz: f32,
    pub waxy: f32,
    pub repeat: Vec2,
    pub image: String,
    pub look: String,
}

impl Default for SoftMat {
    fn default() -> Self {
        Self {
            color: Vec3::new(0.82, 0.80, 0.76),
            roughness: 0.85,
            metal: 0.0,
            clear: 0.0,
            coat: 0.0,
            fuzz: 0.35,
            waxy: 0.45,
            repeat: Vec2::ONE,
            image: String::new(),
            look: String::new(),
        }
    }
}

/// Incoming cloth update for one tick.
pub struct SoftClothIn<'a> {
    pub entity: Entity,
    pub cols: u16,
    pub rows: u16,
    pub hem: f32,
    pub burning: bool,
    pub burn_progress: f32,
    pub positions: &'a [Vec3],
    pub torn_quads: &'a [u8],
    pub mat: SoftMat,
}

/// Incoming rope/chain/cable update for one tick.
pub struct SoftRopeIn<'a> {
    pub entity: Entity,
    pub kind: u8,
    pub radius: f32,
    pub twist: f32,
    pub positions: &'a [Vec3],
    pub torn_segs: &'a [u8],
    pub mat: SoftMat,
}

/// Incoming soft body update for one tick.
pub struct SoftBodyIn<'a> {
    pub entity: Entity,
    pub kind: u8,
    pub half: Vec3,
    pub radius: f32,
    pub minor: f32,
    pub positions: &'a [Vec3],
    pub mat: SoftMat,
}

struct ClothState {
    entity: Entity,
    cols: u16,
    rows: u16,
    hem: f32,
    burning: bool,
    burn_progress: f32,
    before: Vec<Vec3>,
    now: Vec<Vec3>,
    torn_quads: Vec<u8>,
    torn_hash: u64,
    mat: SoftMat,
    version: u64,
}

struct RopeState {
    entity: Entity,
    kind: u8,
    radius: f32,
    twist: f32,
    before: Vec<Vec3>,
    now: Vec<Vec3>,
    torn_segs: Vec<u8>,
    torn_hash: u64,
    mat: SoftMat,
    version: u64,
}

struct BodyState {
    entity: Entity,
    kind: u8,
    half: Vec3,
    radius: f32,
    minor: f32,
    before: Vec<Vec3>,
    now: Vec<Vec3>,
    mat: SoftMat,
    version: u64,
}

/// Shared plan updated once per physics tick and read by the renderer on each picture.
#[derive(Default)]
pub struct SoftPlan {
    cloths: BTreeMap<u32, ClothState>,
    ropes: BTreeMap<u32, RopeState>,
    bodies: BTreeMap<u32, BodyState>,
    version: u64,
}

impl SoftPlan {
    pub fn is_empty(&self) -> bool {
        self.cloths.is_empty() && self.ropes.is_empty() && self.bodies.is_empty()
    }

    pub fn clear(&mut self) {
        self.cloths.clear();
        self.ropes.clear();
        self.bodies.clear();
        self.version = self.version.wrapping_add(1);
    }

    /// Updates all simulated cloth sheets, retaining previous positions for interpolation.
    pub fn set_cloths<'a>(&mut self, items: impl Iterator<Item = SoftClothIn<'a>>, follows: bool) {
        let mut old = std::mem::take(&mut self.cloths);
        let mut next = BTreeMap::new();
        for item in items {
            let prev = old.remove(&item.entity.index)
                .filter(|o| follows && o.entity == item.entity && o.now.len() == item.positions.len());
            let moved = prev.as_ref().is_none_or(|o| o.now != item.positions);
            let torn_hash = hash_bytes(item.torn_quads);
            let changed = moved || prev.as_ref().is_none_or(|o| {
                o.torn_hash != torn_hash || o.mat != item.mat
                    || o.burning != item.burning || o.burn_progress != item.burn_progress
            });
            let ver = if changed {
                self.version = self.version.wrapping_add(1);
                self.version
            } else {
                prev.as_ref().map_or(1, |o| o.version)
            };
            let before = prev.map_or_else(|| item.positions.to_vec(), |o| o.now);
            next.insert(item.entity.index, ClothState {
                entity: item.entity,
                cols: item.cols,
                rows: item.rows,
                hem: item.hem,
                burning: item.burning,
                burn_progress: item.burn_progress,
                before,
                now: item.positions.to_vec(),
                torn_quads: item.torn_quads.to_vec(),
                torn_hash,
                mat: item.mat,
                version: ver,
            });
        }
        self.cloths = next;
    }

    /// Updates all simulated ropes, cables, and chains.
    pub fn set_ropes<'a>(&mut self, items: impl Iterator<Item = SoftRopeIn<'a>>, follows: bool) {
        let mut old = std::mem::take(&mut self.ropes);
        let mut next = BTreeMap::new();
        for item in items {
            let prev = old.remove(&item.entity.index)
                .filter(|o| follows && o.entity == item.entity && o.now.len() == item.positions.len());
            let moved = prev.as_ref().is_none_or(|o| o.now != item.positions);
            let torn_hash = hash_bytes(item.torn_segs);
            let changed = moved || prev.as_ref().is_none_or(|o| {
                o.torn_hash != torn_hash || o.mat != item.mat || o.kind != item.kind
            });
            let ver = if changed {
                self.version = self.version.wrapping_add(1);
                self.version
            } else {
                prev.as_ref().map_or(1, |o| o.version)
            };
            let before = prev.map_or_else(|| item.positions.to_vec(), |o| o.now);
            next.insert(item.entity.index, RopeState {
                entity: item.entity,
                kind: item.kind,
                radius: item.radius,
                twist: item.twist,
                before,
                now: item.positions.to_vec(),
                torn_segs: item.torn_segs.to_vec(),
                torn_hash,
                mat: item.mat,
                version: ver,
            });
        }
        self.ropes = next;
    }

    /// Updates all deformable soft bodies.
    pub fn set_bodies<'a>(&mut self, items: impl Iterator<Item = SoftBodyIn<'a>>, follows: bool) {
        let mut old = std::mem::take(&mut self.bodies);
        let mut next = BTreeMap::new();
        for item in items {
            let prev = old.remove(&item.entity.index)
                .filter(|o| follows && o.entity == item.entity && o.now.len() == item.positions.len());
            let moved = prev.as_ref().is_none_or(|o| o.now != item.positions);
            let changed = moved || prev.as_ref().is_none_or(|o| o.mat != item.mat);
            let ver = if changed {
                self.version = self.version.wrapping_add(1);
                self.version
            } else {
                prev.as_ref().map_or(1, |o| o.version)
            };
            let before = prev.map_or_else(|| item.positions.to_vec(), |o| o.now);
            next.insert(item.entity.index, BodyState {
                entity: item.entity,
                kind: item.kind,
                half: item.half,
                radius: item.radius,
                minor: item.minor,
                before,
                now: item.positions.to_vec(),
                mat: item.mat,
                version: ver,
            });
        }
        self.bodies = next;
    }
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

struct GpuMesh {
    entity: Entity,
    topo_key: u64,
    topo_buf: Buffer,
    vert_buf: Buffer,
    clusters_off: u64,
    corners_off: u64,
    tris_off: u64,
    rays_off: u64,
    spheres_off: u64,
    half_vert_bytes: u64,
    half: u64,
    vertex_count: u32,
    cluster_count: u32,
    ray_count: u32,
    clusters_cpu: Vec<Cluster>,
    corners_cpu: Vec<u32>,
    structure: Option<Structure>,
    whole: Vec4,
    last_ver: u64,
    last_part: u32,
    seen: u64,
}

impl GpuMesh {
    fn destroy(self, gpu: &mut Gpu) {
        if let Some(s) = self.structure { gpu.destroy_structure(s); }
        gpu.destroy_buffer(&self.topo_buf);
        gpu.destroy_buffer(&self.vert_buf);
    }
}

struct ChainLinkGpu {
    topo_buf: Buffer,
    data: MeshData,
    cluster_count: u32,
    structure: Option<Structure>,
    past: BTreeMap<(u32, usize), Rows>,
}

/// GPU cache of dynamic cloth, rope, cable, chain, and soft-body meshes.
#[derive(Default)]
pub(crate) struct Softs {
    meshes: BTreeMap<u32, GpuMesh>,
    chain: Option<ChainLinkGpu>,
    mat_refs: Vec<(u32, SoftMat)>,
    frame_no: u64,
    scratch_pts: Vec<Vec3>,
    scratch_verts: Vec<Vertex>,
    scratch_norms: Vec<Vec3>,
    scratch_tris: Vec<[u32; 3]>,
    scratch_uvs: Vec<Vec2>,
    scratch_spheres: Vec<Vec4>,
}

impl Softs {
    pub fn destroy(self, gpu: &mut Gpu) {
        for m in self.meshes.into_values() { m.destroy(gpu); }
        if let Some(ch) = self.chain {
            if let Some(s) = ch.structure { gpu.destroy_structure(s); }
            gpu.destroy_buffer(&ch.topo_buf);
        }
    }

    /// Refreshes soft material entries after `Textures::load` so descriptor IDs and burn charring stay live.
    pub fn refresh_materials(
        &self,
        kept: &mut Kept,
        library: &Library,
        textures: &mut Textures,
        waits: bool,
    ) {
        for (mat_id, mat) in &self.mat_refs {
            let md = resolve_soft_mat(library, textures, mat, waits);
            kept.put_material(*mat_id, md);
        }
    }

    /// Uploads interpolated cloth, rope, chain, and soft-body geometry and pushes instances/rays.
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        c: &mut Commands,
        kept: &mut Kept,
        rays: &mut Rays,
        library: &Library,
        textures: &mut Textures,
        part: f32,
        waits: bool,
    ) -> Result<()> {
        let has_any = library.soft(|p| !p.is_empty());
        self.mat_refs.clear();
        if !has_any && self.meshes.is_empty() && self.chain.is_none() {
            return Ok(());
        }
        self.frame_no = self.frame_no.wrapping_add(1);
        let stamp = self.frame_no;
        let part_bits = part.to_bits();
        let mut blas_jobs: Vec<(u32, Geometry, Option<Structure>)> = Vec::new();
        let mut pending_push: Vec<(u32, Entity, u32, u32, bool)> = Vec::new();
        let mut chain_draws: Vec<(Entity, Rows, Rows, u32, f32)> = Vec::new();
        let mut next_chain_past: BTreeMap<(u32, usize), Rows> = BTreeMap::new();
        let mut chain_mat_cache: Option<u32> = None;

        // Snapshot work items from `SoftPlan` without holding its RefCell borrow during GPU calls.
        let (cloths, ropes, bodies) = library.soft(|p| {
            let cs: Vec<_> = p.cloths.values().map(|s| (
                s.entity, s.cols, s.rows, s.hem, s.torn_hash, s.version,
                s.before.clone(), s.now.clone(), s.torn_quads.clone(), s.mat.clone(),
            )).collect();
            let rs: Vec<_> = p.ropes.values().map(|s| (
                s.entity, s.kind, s.radius, s.twist, s.torn_hash, s.version,
                s.before.clone(), s.now.clone(), s.torn_segs.clone(), s.mat.clone(),
            )).collect();
            let bs: Vec<_> = p.bodies.values().map(|s| (
                s.entity, s.kind, s.half, s.radius, s.minor, s.version,
                s.before.clone(), s.now.clone(), s.mat.clone(),
            )).collect();
            (cs, rs, bs)
        });

        // 1. Cloth sheets with folded hem edge thickness.
        for (entity, cols, rows_c, hem, torn_hash, ver, before, now, torn_quads, mat) in cloths {
            if cols < 2 || rows_c < 2 || now.len() != cols as usize * rows_c as usize { continue; }
            interp_pts(&mut self.scratch_pts, &before, &now, part);
            let topo_key = (0xC107_0000_0000_0000u64) ^ torn_hash
                ^ ((cols as u64) << 16) ^ (rows_c as u64) ^ ((hem.to_bits() as u64) << 32) ^ ((!mat.look.is_empty() as u64) << 15);
            let key = entity.index;
            let needs_topo = self.meshes.get(&key)
                .is_none_or(|m| m.entity != entity || m.topo_key != topo_key);
            if needs_topo {
                self.build_cloth_mesh(cols as usize, rows_c as usize, hem, &torn_quads, !mat.look.is_empty());
                let mesh = upload_topo(
                    c, entity, topo_key, &self.scratch_verts, &self.scratch_tris, stamp,
                )?;
                if let Some(old) = self.meshes.insert(key, mesh) { old.destroy(c.gpu); }
            }
            let gm = self.meshes.get_mut(&key).unwrap();
            gm.seen = stamp;
            if needs_topo || gm.last_ver != ver || gm.last_part != part_bits {
                if !needs_topo {
                    update_cloth_verts(
                        &mut self.scratch_verts, &mut self.scratch_norms,
                        &self.scratch_pts, cols as usize, rows_c as usize, hem,
                    );
                }
                let updated = upload_verts(c, gm, &self.scratch_verts, &mut self.scratch_spheres, ver, part_bits)?;
                if updated {
                    if let Some(geo) = gm_geo(gm) {
                        blas_jobs.push((key, geo, gm.structure.take()));
                    }
                }
            }
            let mat_id = kept.plant_material(("soft_cloth", key), || {
                resolve_soft_mat(library, textures, &mat, waits)
            });
            self.mat_refs.push((mat_id, mat));
            pending_push.push((key, entity, mat_id, gm.cluster_count, true));
        }

        // 2. Ropes, cables, and interlocking chains.
        let need_chain = ropes.iter().any(|r| r.1 == 1);
        if need_chain && self.chain.is_none() {
            self.chain = Some(build_chain_link_gpu(c)?);
        }
        for (entity, kind, radius, twist, torn_hash, ver, before, now, torn_segs, mat) in ropes {
            if now.len() < 2 { continue; }
            interp_pts(&mut self.scratch_pts, &before, &now, part);
            if kind == 1 {
                // Chain: instanced interlocking torus/stadium links as copies!
                let mat_id = *chain_mat_cache.get_or_insert_with(|| {
                    let id = kept.plant_material(("soft_chain", entity.index), || {
                        resolve_soft_mat(library, textures, &mat, waits)
                    });
                    self.mat_refs.push((id, mat));
                    id
                });
                let old_past = self.chain.as_ref().map(|ch| &ch.past);
                for si in 0..self.scratch_pts.len() - 1 {
                    if torn_segs.get(si).copied().unwrap_or(0) != 0 { continue; }
                    let a = self.scratch_pts[si];
                    let b = self.scratch_pts[si + 1];
                    let d = b - a;
                    let len = d.length();
                    if len < 1e-4 { continue; }
                    let dir = d / len;
                    let mid = (a + b) * 0.5;
                    let align = Quat::from_to(Vec3::Y, dir);
                    let roll = if (si & 1) == 0 { 0.0 } else { std::f32::consts::FRAC_PI_2 };
                    let rot = (align * Quat::from_axis_angle(Vec3::Y, roll)).normalize();
                    let scale = Vec3::new(radius * 2.2, len * 0.78, radius * 2.2);
                    let now_r = rows(&Affine { position: mid, rotation: rot, scale }.matrix());
                    let prev_r = old_past
                        .and_then(|p| p.get(&(entity.index, si)).copied())
                        .unwrap_or(now_r);
                    next_chain_past.insert((entity.index, si), now_r);
                    chain_draws.push((entity, now_r, prev_r, mat_id, len));
                }
                continue;
            }
            let sides = if now.len() <= 24 { 8usize } else { 6usize };
            let key = entity.index;
            let topo_key = (0xA09E_0000_0000_0000u64) ^ torn_hash
                ^ ((kind as u64) << 40) ^ ((now.len() as u64) << 16) ^ (sides as u64);
            let needs_topo = self.meshes.get(&key)
                .is_none_or(|m| m.entity != entity || m.topo_key != topo_key);
            if needs_topo {
                self.build_rope_mesh(sides, radius, twist, kind == 0, &torn_segs, true);
                let mesh = upload_topo(
                    c, entity, topo_key, &self.scratch_verts, &self.scratch_tris, stamp,
                )?;
                if let Some(old) = self.meshes.insert(key, mesh) { old.destroy(c.gpu); }
            }
            let dirty = {
                let gm = self.meshes.get_mut(&key).unwrap();
                gm.seen = stamp;
                needs_topo || gm.last_ver != ver || gm.last_part != part_bits
            };
            if dirty {
                if !needs_topo {
                    self.build_rope_mesh(sides, radius, twist, kind == 0, &torn_segs, false);
                }
                let gm = self.meshes.get_mut(&key).unwrap();
                let updated = upload_verts(c, gm, &self.scratch_verts, &mut self.scratch_spheres, ver, part_bits)?;
                if updated {
                    if let Some(geo) = gm_geo(gm) {
                        blas_jobs.push((key, geo, gm.structure.take()));
                    }
                }
            }
            let clusters = self.meshes[&key].cluster_count;
            let mat_id = kept.plant_material(("soft_rope", key), || {
                resolve_soft_mat(library, textures, &mat, waits)
            });
            self.mat_refs.push((mat_id, mat));
            pending_push.push((key, entity, mat_id, clusters, false));
        }

        // 3. Soft bodies (cushion, jelly, tyre, balloon).
        for (entity, kind, half, radius, minor, ver, before, now, mat) in bodies {
            if now.len() < 8 { continue; }
            interp_pts(&mut self.scratch_pts, &before, &now, part);
            let key = entity.index;
            let topo_key = (0x50F7_0000_0000_0000u64) ^ ((kind as u64) << 32) ^ (now.len() as u64);
            let needs_topo = self.meshes.get(&key)
                .is_none_or(|m| m.entity != entity || m.topo_key != topo_key);
            if needs_topo {
                self.build_softbody_mesh(kind, half, radius, minor, true);
                let mesh = upload_topo(
                    c, entity, topo_key, &self.scratch_verts, &self.scratch_tris, stamp,
                )?;
                if let Some(old) = self.meshes.insert(key, mesh) { old.destroy(c.gpu); }
            }
            let dirty = {
                let gm = self.meshes.get_mut(&key).unwrap();
                gm.seen = stamp;
                needs_topo || gm.last_ver != ver || gm.last_part != part_bits
            };
            if dirty {
                if !needs_topo {
                    self.build_softbody_mesh(kind, half, radius, minor, false);
                }
                let gm = self.meshes.get_mut(&key).unwrap();
                let updated = upload_verts(c, gm, &self.scratch_verts, &mut self.scratch_spheres, ver, part_bits)?;
                if updated {
                    if let Some(geo) = gm_geo(gm) {
                        blas_jobs.push((key, geo, gm.structure.take()));
                    }
                }
            }
            let clusters = self.meshes[&key].cluster_count;
            let mat_id = kept.plant_material(("soft_body", key), || {
                resolve_soft_mat(library, textures, &mat, waits)
            });
            self.mat_refs.push((mat_id, mat));
            pending_push.push((key, entity, mat_id, clusters, false));
        }

        // Remove stale GPU meshes no longer in the world.
        let stale: Vec<u32> = self.meshes.iter()
            .filter(|(_, m)| m.seen != stamp).map(|(&k, _)| k).collect();
        for k in stale {
            if let Some(m) = self.meshes.remove(&k) { m.destroy(c.gpu); }
        }

        // Refit all updated BLAS structures in a single barriered batch.
        if c.gpu.has_ray_query && !blas_jobs.is_empty() {
            c.barrier(Commands::COPY, Commands::RAYS);
            let mut jobs: Vec<(Geometry, Option<Structure>)> = blas_jobs.iter()
                .map(|(_, g, s)| (*g, *s)).collect();
            c.build(&mut jobs, aero_gpu::Build::Quick)?;
            c.barrier(Commands::RAYS, Commands::COMPUTE | Commands::RASTER);
            for ((key, _, _), (_, st)) in blas_jobs.into_iter().zip(jobs) {
                if let Some(gm) = self.meshes.get_mut(&key) {
                    gm.structure = st;
                }
            }
        }

        // Emit render instances and ray instances into `kept` and `rays`.
        let identity = rows(&Mat4::IDENTITY);
        for (key, entity, mat_id, clusters, _is_cloth) in pending_push {
            let Some(gm) = self.meshes.get(&key) else { continue };
            let cur_off = gm.half * gm.half_vert_bytes;
            let prev_off = (1 - gm.half) * gm.half_vert_bytes;
            let mesh_data = MeshData {
                vertices: gm.vert_buf.address + cur_off,
                before: gm.vert_buf.address + prev_off,
                clusters: gm.topo_buf.address + gm.clusters_off,
                corners: gm.topo_buf.address + gm.corners_off,
                triangles: gm.topo_buf.address + gm.tris_off,
                rays: gm.topo_buf.address + gm.rays_off,
                colors: 0,
                spheres: gm.vert_buf.address + gm.spheres_off,
                whole: gm.whole,
                ray_error: 0.0,
                unit: 1.0,
                top: NONE_U32,
                is_sided: 0,
                cut: 0,
                blocks: 0,
                rest: 0,
                hits: 0,
            };
            let mesh_id = kept.push_mesh(mesh_data);
            let inst = Instance {
                rows: identity, before: identity, mesh: mesh_id, material: mat_id,
                entity: entity.index, size: 1.0, flags: 0, sway: 0.0,
            };
            let inst_id = kept.push(inst, entity, clusters);
            if let (Some(st), Some(md)) = (gm.structure, kept.try_data_of(mat_id)) {
                let md = *md;
                rays.add_still_mat(st, identity, inst_id, &md);
            }
        }

        // Emit instanced chain links using the single shared mesh + BLAS.
        if let Some(ch) = &mut self.chain {
            ch.past = next_chain_past;
            if !chain_draws.is_empty() {
                let mesh_id = kept.push_mesh(ch.data);
                for (entity, now_r, prev_r, mat_id, size) in chain_draws {
                    let inst = Instance {
                        rows: now_r, before: prev_r, mesh: mesh_id, material: mat_id,
                        entity: entity.index, size, flags: 0, sway: 0.0,
                    };
                    let inst_id = kept.push(inst, entity, ch.cluster_count);
                    if let (Some(st), Some(md)) = (ch.structure, kept.try_data_of(mat_id)) {
                        let md = *md;
                        rays.add_still_mat(st, now_r, inst_id, &md);
                    }
                }
            }
        }
        Ok(())
    }

    fn build_cloth_mesh(&mut self, cols: usize, rows_c: usize, hem: f32, torn: &[u8], in_metres: bool) {
        self.scratch_verts.clear();
        self.scratch_norms.clear();
        self.scratch_uvs.clear();
        let n = cols * rows_c;
        self.scratch_norms.resize(n, Vec3::ZERO);
        let pts = &self.scratch_pts[..n];
        // An image is on it once. A look has its own size, whatever that of the cloth.
        let long = |from: usize, step: usize, count: usize| (1..count).map(|i| (pts[from + i * step] - pts[from + (i - 1) * step]).length()).sum::<f32>();
        let size = if in_metres { Vec2::new(long(0, 1, cols), long(0, cols, rows_c)) } else { Vec2::ONE };
        for r in 0..rows_c {
            let v = r as f32 / (rows_c - 1).max(1) as f32 * size.y;
            for c in 0..cols {
                let u = c as f32 / (cols - 1).max(1) as f32 * size.x;
                self.scratch_uvs.push(Vec2::new(u, v));
            }
        }
        compute_grid_normals(&mut self.scratch_norms, pts, cols, rows_c);
        {
            self.scratch_tris.clear();
            for r in 0..rows_c - 1 {
                for c in 0..cols - 1 {
                    let qi = r * (cols - 1) + c;
                    if torn.get(qi).copied().unwrap_or(0) != 0 { continue; }
                    let i0 = (r * cols + c) as u32;
                    let i1 = i0 + 1;
                    let i2 = i0 + cols as u32;
                    let i3 = i2 + 1;
                    self.scratch_tris.push([i0, i2, i1]);
                    self.scratch_tris.push([i1, i2, i3]);
                }
            }
            // Folded hem rim along outer perimeter gives real thickness & edge catch-light.
            // Skip rim edges next to torn quads so ripped banners never draw stretched spikes.
            if hem > 0.001 {
                let rim_base = n as u32;
                let mut rim_idx = 0u32;
                let is_quad_torn = |a: usize, b: usize| -> bool {
                    let (ca, ra) = (a % cols, a / cols);
                    let (cb, rb) = (b % cols, b / cols);
                    let qx = ca.min(cb).min(cols - 2);
                    let qy = ra.min(rb).min(rows_c - 2);
                    torn.get(qy * (cols - 1) + qx).copied().unwrap_or(0) != 0
                };
                let mut push_edge = |indices: &[usize]| {
                    let start = rim_base + rim_idx;
                    rim_idx += indices.len() as u32;
                    for k in 0..indices.len() - 1 {
                        if is_quad_torn(indices[k], indices[k + 1]) { continue; }
                        let (a, b, ba, bb) = (
                            indices[k] as u32, indices[k + 1] as u32,
                            start + k as u32, start + k as u32 + 1,
                        );
                        self.scratch_tris.push([a, b, ba]);
                        self.scratch_tris.push([b, bb, ba]);
                    }
                };
                let top: Vec<usize> = (0..cols).collect();
                let bot: Vec<usize> = (0..cols).rev().map(|c| (rows_c - 1) * cols + c).collect();
                let left: Vec<usize> = (0..rows_c).rev().map(|r| r * cols).collect();
                let right: Vec<usize> = (0..rows_c).map(|r| r * cols + (cols - 1)).collect();
                push_edge(&top); push_edge(&right); push_edge(&bot); push_edge(&left);
            }
        }
        update_cloth_verts(&mut self.scratch_verts, &mut self.scratch_norms, pts, cols, rows_c, hem);
    }

    fn build_rope_mesh(
        &mut self,
        sides: usize,
        radius: f32,
        twist: f32,
        is_twisted: bool,
        torn: &[u8],
        make_tris: bool,
    ) {
        self.scratch_verts.clear();
        if make_tris { self.scratch_tris.clear(); }
        let pts = &self.scratch_pts;
        let n = pts.len();
        if n < 2 { return; }
        let mut prev_t = (pts[1] - pts[0]).normalize_or(Vec3::Y);
        let mut up = if prev_t.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
        let mut right = prev_t.cross(up).normalize_or(Vec3::X);
        up = right.cross(prev_t).normalize_or(Vec3::Y);
        let mut dist = 0.0f32;
        for i in 0..n {
            if i > 0 { dist += (pts[i] - pts[i - 1]).length(); }
            let t = if i == 0 {
                (pts[1] - pts[0]).normalize_or(prev_t)
            } else if i + 1 == n {
                (pts[n - 1] - pts[n - 2]).normalize_or(prev_t)
            } else {
                (pts[i + 1] - pts[i - 1]).normalize_or(prev_t)
            };
            let rot = Quat::from_to(prev_t, t);
            right = (rot * right).normalize_or(right);
            up = t.cross(right).normalize_or(up);
            prev_t = t;
            for s in 0..sides {
                let frac = s as f32 / sides as f32;
                let ang = frac * TAU;
                let (sn, cs) = aero_math::sin_cos(ang);
                let dir = right * cs + up * sn;
                let r = if is_twisted {
                    radius * (1.0 + 0.14 * aero_math::sin(ang * 3.0 + dist * twist))
                } else {
                    radius
                };
                self.scratch_verts.push(Vertex {
                    position: pts[i] + dir * r,
                    normal: fold(dir),
                    uv: Vec2::new(frac, dist * 2.0),
                });
            }
            if make_tris && i + 1 < n && torn.get(i).copied().unwrap_or(0) == 0 {
                let a0 = (i * sides) as u32;
                let b0 = ((i + 1) * sides) as u32;
                for s in 0..sides as u32 {
                    let s1 = (s + 1) % sides as u32;
                    self.scratch_tris.push([a0 + s, a0 + s1, b0 + s]);
                    self.scratch_tris.push([a0 + s1, b0 + s1, b0 + s]);
                }
            }
        }
    }

    fn build_softbody_mesh(&mut self, kind: u8, _half: Vec3, _radius: f32, minor: f32, make_tris: bool) {
        self.scratch_verts.clear();
        if make_tris { self.scratch_tris.clear(); }
        let pts = &self.scratch_pts;
        if kind == 2 && pts.len() >= 24 {
            // Tyre: smooth 32x16 circular torus driven by the 24-particle double ring.
            let maj = 32usize;
            let min_s = 16usize;
            let half_p = 12usize;
            let center = pts.iter().fold(Vec3::ZERO, |a, &p| a + p) / pts.len() as f32;
            let mut ring_mids = [Vec3::ZERO; 12];
            let mut ring_sides = [Vec3::Z; 12];
            for k in 0..half_p {
                ring_mids[k] = (pts[k] + pts[k + half_p]) * 0.5;
                ring_sides[k] = (pts[k + half_p] - pts[k]).normalize_or(Vec3::Z);
            }
            let mean_r = ring_mids.iter().map(|m| (*m - center).length()).sum::<f32>() / half_p as f32;
            for i in 0..maj {
                let f = i as f32 * (half_p as f32 / maj as f32);
                let i0 = (f.floor() as usize) % half_p;
                let i1 = (i0 + 1) % half_p;
                let t = f - f.floor();
                let raw_mid = ring_mids[i0].lerp(ring_mids[i1], t);
                let radial = (raw_mid - center).normalize_or(Vec3::X);
                // Blend radial distance slightly toward mean_r to smooth out 12-gon chord faceting.
                let rad_len = (raw_mid - center).length() * 0.35 + mean_r * 0.65;
                let mid = center + radial * rad_len;
                let side = ring_sides[i0].lerp(ring_sides[i1], t).normalize_or(Vec3::Z);
                for j in 0..min_s {
                    let a = j as f32 / min_s as f32 * TAU;
                    let (sn, cs) = aero_math::sin_cos(a);
                    let nrm = (radial * cs + side * sn).normalize_or(radial);
                    self.scratch_verts.push(Vertex {
                        position: mid + nrm * minor,
                        normal: fold(nrm),
                        uv: Vec2::new(i as f32 / maj as f32, j as f32 / min_s as f32),
                    });
                }
            }
            if make_tris {
                for i in 0..maj {
                    let ni = (i + 1) % maj;
                    for j in 0..min_s {
                        let nj = (j + 1) % min_s;
                        let v00 = (i * min_s + j) as u32;
                        let v01 = (i * min_s + nj) as u32;
                        let v10 = (ni * min_s + j) as u32;
                        let v11 = (ni * min_s + nj) as u32;
                        self.scratch_tris.push([v00, v10, v01]);
                        self.scratch_tris.push([v01, v10, v11]);
                    }
                }
            }
            return;
        }
        // Cushion (0), Jelly (1), Balloon (3): smooth 20x14 superellipsoid/sphere driven by 8-corner cage.
        let (sl, st) = (20usize, 14usize);
        let (bulge, power) = match kind {
            0 => (0.04, 0.56f32), // plump square pillow
            1 => (0.14, 1.00f32), // smooth glossy jelly sphere
            3 => (0.18, 0.96f32), // taut balloon
            _ => (0.08, 0.75f32),
        };
        let signed_pow = |x: f32, e: f32| -> f32 {
            let s = if x < 0.0 { -1.0 } else { 1.0 };
            s * aero_math::powf(x.abs().max(1e-6), e)
        };
        let trilinear = |u: f32, v: f32, w: f32| -> Vec3 {
            let p00 = pts[0].lerp(pts[1], u);
            let p01 = pts[2].lerp(pts[3], u);
            let p10 = pts[4].lerp(pts[5], u);
            let p11 = pts[6].lerp(pts[7], u);
            p00.lerp(p01, v).lerp(p10.lerp(p11, v), w)
        };
        let center = pts[..8].iter().fold(Vec3::ZERO, |a, &p| a + p) * 0.125;
        let row = sl + 1;
        let mut pos_tmp = Vec::with_capacity(row * (st + 1));
        for j in 0..=st {
            let phi = j as f32 / st as f32 * std::f32::consts::PI;
            let (sp, cp) = aero_math::sin_cos(phi);
            for i in 0..=sl {
                let th = i as f32 / sl as f32 * TAU;
                let (st_h, ct) = aero_math::sin_cos(th);
                let dir = Vec3::new(
                    signed_pow(sp * ct, power),
                    signed_pow(cp, power),
                    signed_pow(sp * st_h, power),
                );
                let (u, v, w) = (dir.x * 0.5 + 0.5, dir.y * 0.5 + 0.5, dir.z * 0.5 + 0.5);
                let p = trilinear(u, v, w);
                let pos = center + (p - center) * (1.0 + bulge);
                pos_tmp.push(pos);
                self.scratch_verts.push(Vertex {
                    position: pos,
                    normal: fold(dir),
                    uv: Vec2::new(i as f32 / sl as f32, j as f32 / st as f32),
                });
            }
        }
        // Compute true surface normals via triangle averaging so pillows have flat soft tops with no dark seam.
        self.scratch_norms.clear();
        self.scratch_norms.resize(pos_tmp.len(), Vec3::ZERO);
        for j in 0..st {
            for i in 0..sl {
                let a = j * row + i;
                let b = a + 1;
                let c = a + row;
                let d = c + 1;
                let n0 = (pos_tmp[c] - pos_tmp[a]).cross(pos_tmp[b] - pos_tmp[a]);
                let n1 = (pos_tmp[c] - pos_tmp[b]).cross(pos_tmp[d] - pos_tmp[b]);
                self.scratch_norms[a] += n0;
                self.scratch_norms[b] += n0 + n1;
                self.scratch_norms[c] += n0 + n1;
                self.scratch_norms[d] += n1;
            }
        }
        // Seam vertices (i==0 and i==sl) share averaged normal.
        for j in 0..=st {
            let s0 = j * row;
            let s1 = j * row + sl;
            let avg = self.scratch_norms[s0] + self.scratch_norms[s1];
            self.scratch_norms[s0] = avg;
            self.scratch_norms[s1] = avg;
        }
        for (v, &n) in self.scratch_verts.iter_mut().zip(&self.scratch_norms) {
            let nn = n.normalize_or(Vec3::Y);
            v.normal = fold(nn);
        }
        if make_tris {
            for j in 0..st {
                for i in 0..sl {
                    let a = (j * row + i) as u32;
                    let b = a + 1;
                    let c = a + row as u32;
                    let d = c + 1;
                    self.scratch_tris.push([a, c, b]);
                    self.scratch_tris.push([b, c, d]);
                }
            }
        }
    }
}

fn interp_pts(out: &mut Vec<Vec3>, before: &[Vec3], now: &[Vec3], part: f32) {
    out.clear();
    out.reserve(now.len());
    if part >= 1.0 || before.len() != now.len() {
        out.extend_from_slice(now);
    } else {
        for (a, b) in before.iter().zip(now) {
            out.push(if *a == *b { *b } else { a.lerp(*b, part) });
        }
    }
}

fn compute_grid_normals(norms: &mut [Vec3], pts: &[Vec3], cols: usize, rows: usize) {
    norms.fill(Vec3::ZERO);
    for r in 0..rows - 1 {
        for c in 0..cols - 1 {
            let i0 = r * cols + c;
            let (i1, i2, i3) = (i0 + 1, i0 + cols, i0 + cols + 1);
            let n0 = (pts[i2] - pts[i0]).cross(pts[i1] - pts[i0]);
            let n1 = (pts[i2] - pts[i1]).cross(pts[i3] - pts[i1]);
            norms[i0] += n0; norms[i2] += n0 + n1; norms[i1] += n0 + n1; norms[i3] += n1;
        }
    }
    for n in norms.iter_mut() {
        *n = n.normalize_or(Vec3::Z);
    }
}

fn update_cloth_verts(
    verts: &mut Vec<Vertex>,
    norms: &mut Vec<Vec3>,
    pts: &[Vec3],
    cols: usize,
    rows: usize,
    hem: f32,
) {
    let n = cols * rows;
    norms.resize(n, Vec3::ZERO);
    compute_grid_normals(norms, pts, cols, rows);
    verts.clear();
    for r in 0..rows {
        let v = r as f32 / (rows - 1).max(1) as f32;
        for c in 0..cols {
            let i = r * cols + c;
            verts.push(Vertex {
                position: pts[i],
                normal: fold(norms[i]),
                uv: Vec2::new(c as f32 / (cols - 1).max(1) as f32, v),
            });
        }
    }
    if hem > 0.001 {
        let mut add = |i: usize| {
            verts.push(Vertex {
                position: pts[i] - norms[i] * hem,
                normal: fold(-norms[i]),
                uv: Vec2::new((i % cols) as f32 / (cols - 1).max(1) as f32,
                    (i / cols) as f32 / (rows - 1).max(1) as f32),
            });
        };
        for c in 0..cols { add(c); }
        for r in 0..rows { add(r * cols + cols - 1); }
        for c in (0..cols).rev() { add((rows - 1) * cols + c); }
        for r in (0..rows).rev() { add(r * cols); }
    }
}

fn build_clusters(verts: &[Vertex], tris: &[[u32; 3]]) -> (Vec<Cluster>, Vec<u32>, Vec<u32>) {
    let mut clusters = Vec::new();
    let mut corners = Vec::new();
    let mut packed_tris = Vec::new();
    let mut local: Vec<u32> = Vec::with_capacity(64);
    let mut remap: BTreeMap<u32, u32> = BTreeMap::new();
    let mut first_vertex = 0u32;
    let mut first_triangle = 0u32;
    let flush = |clusters: &mut Vec<Cluster>, corners: &mut Vec<u32>,
                 local: &mut Vec<u32>, remap: &mut BTreeMap<u32, u32>,
                 first_vertex: &mut u32, first_triangle: &mut u32, packed_tris: &[u32]| {
        let tri_count = packed_tris.len() as u32 - *first_triangle;
        if tri_count == 0 { return; }
        let mut bb = Aabb::EMPTY;
        for &vi in local.iter() {
            let p = verts[vi as usize].position;
            bb = Aabb { min: bb.min.min(p), max: bb.max.max(p) };
        }
        let sphere = bb.center().extend(bb.half().length() * 1.001 + 0.01);
        corners.extend_from_slice(local);
        clusters.push(Cluster {
            sphere,
            cone: Vec4::new(0.0, 1.0, 0.0, 1.0),
            first_vertex: *first_vertex,
            first_triangle: *first_triangle,
            vertices: local.len() as u32,
            triangles: tri_count,
            own: sphere,
            above: sphere,
            own_error: 0.0,
            above_error: f32::MAX,
        });
        *first_vertex = corners.len() as u32;
        *first_triangle = packed_tris.len() as u32;
        local.clear();
        remap.clear();
    };
    for &[a, b, c] in tris {
        let mut extra = 0usize;
        if !remap.contains_key(&a) { extra += 1; }
        if b != a && !remap.contains_key(&b) { extra += 1; }
        if c != a && c != b && !remap.contains_key(&c) { extra += 1; }
        if local.len() + extra > 64 || (packed_tris.len() as u32 - first_triangle) >= 124 {
            flush(&mut clusters, &mut corners, &mut local, &mut remap,
                &mut first_vertex, &mut first_triangle, &packed_tris);
        }
        let mut idx = [0u32; 3];
        for (k, v) in [a, b, c].into_iter().enumerate() {
            idx[k] = *remap.entry(v).or_insert_with(|| {
                let li = local.len() as u32;
                local.push(v);
                li
            });
        }
        packed_tris.push(idx[0] | (idx[1] << 8) | (idx[2] << 16));
    }
    flush(&mut clusters, &mut corners, &mut local, &mut remap,
        &mut first_vertex, &mut first_triangle, &packed_tris);
    (clusters, corners, packed_tris)
}

fn upload_topo(
    c: &mut Commands,
    entity: Entity,
    topo_key: u64,
    verts: &[Vertex],
    tris: &[[u32; 3]],
    stamp: u64,
) -> Result<GpuMesh> {
    let (clusters, corners, packed_tris) = build_clusters(verts, tris);
    let b_clusters = (clusters.len() * std::mem::size_of::<Cluster>()) as u64;
    let b_corners = (corners.len() * 4) as u64;
    let b_tris = (packed_tris.len() * 4) as u64;
    let b_rays = (tris.len() * 12) as u64;
    let clusters_off = 0u64;
    let corners_off = (clusters_off + b_clusters).next_multiple_of(16);
    let tris_off = (corners_off + b_corners).next_multiple_of(16);
    let rays_off = (tris_off + b_tris).next_multiple_of(16);
    let topo_size = (rays_off + b_rays).max(16);
    let topo_buf = c.gpu.buffer(topo_size, Memory::Gpu)?;
    let room = c.room(topo_size)?;
    room.write(clusters_off, &clusters);
    room.write(corners_off, &corners);
    room.write(tris_off, &packed_tris);
    room.write(rays_off, tris);
    c.copy(&room, &topo_buf, 0);

    let half_vert_bytes = ((verts.len() * std::mem::size_of::<Vertex>()) as u64).next_multiple_of(16).max(16);
    let spheres_off = half_vert_bytes * 2;
    let vert_size = spheres_off + ((clusters.len() * 16) as u64).max(16);
    let vert_buf = c.gpu.buffer(vert_size, Memory::Gpu)?;
    c.barrier(Commands::COPY, Commands::ALL);

    Ok(GpuMesh {
        entity, topo_key, topo_buf, vert_buf,
        clusters_off, corners_off, tris_off, rays_off, spheres_off,
        half_vert_bytes, half: 2,
        vertex_count: verts.len() as u32,
        cluster_count: clusters.len() as u32,
        ray_count: tris.len() as u32,
        clusters_cpu: clusters,
        corners_cpu: corners,
        structure: None,
        whole: Vec4::new(0.0, 0.0, 0.0, 1.0),
        last_ver: 0,
        last_part: 0,
        seen: stamp,
    })
}

fn upload_verts(
    c: &mut Commands,
    gm: &mut GpuMesh,
    verts: &[Vertex],
    spheres: &mut Vec<Vec4>,
    ver: u64,
    part_bits: u32,
) -> Result<bool> {
    if verts.len() != gm.vertex_count as usize || gm.cluster_count == 0 {
        return Ok(false);
    }
    let is_first = gm.half == 2;
    let next_half = if is_first { 0 } else { 1 - gm.half };
    spheres.clear();
    let mut whole = Aabb::EMPTY;
    for cl in &gm.clusters_cpu {
        let mut bb = Aabb::EMPTY;
        let start = cl.first_vertex as usize;
        for &vi in &gm.corners_cpu[start..start + cl.vertices as usize] {
            let p = verts[vi as usize].position;
            bb = Aabb { min: bb.min.min(p), max: bb.max.max(p) };
        }
        whole = whole.join(bb);
        spheres.push(bb.center().extend(bb.half().length() * 1.001 + 0.01));
    }
    gm.whole = whole.center().extend(whole.half().length() + 0.05);
    let vb = (verts.len() * std::mem::size_of::<Vertex>()) as u64;
    let sb = (spheres.len() * 16) as u64;
    let room = c.room(vb)?;
    room.write(0, verts);
    c.copy(&room, &gm.vert_buf, next_half * gm.half_vert_bytes);
    if is_first {
        c.copy(&room, &gm.vert_buf, gm.half_vert_bytes);
    }
    let sroom = c.room(sb)?;
    sroom.write(0, spheres);
    c.copy(&sroom, &gm.vert_buf, gm.spheres_off);
    gm.half = next_half;
    gm.last_ver = ver;
    gm.last_part = part_bits;
    Ok(true)
}

fn gm_geo(gm: &GpuMesh) -> Option<Geometry> {
    if gm.ray_count == 0 { return None; }
    Some(Geometry::Triangles {
        vertices: gm.vert_buf.address + gm.half * gm.half_vert_bytes,
        stride: std::mem::size_of::<Vertex>() as u32,
        vertex_count: gm.vertex_count,
        corners: gm.topo_buf.address + gm.rays_off,
        count: gm.ray_count,
    })
}

fn resolve_soft_mat(library: &Library, textures: &mut Textures, m: &SoftMat, waits: bool) -> MaterialData {
    let mut out = MaterialData {
        color: Vec3::new(to_linear(m.color.x), to_linear(m.color.y), to_linear(m.color.z)).extend(1.0),
        roughness: m.roughness,
        metal: m.metal,
        clear: m.clear,
        coat: m.coat,
        coat_rough: COAT_ROUGH,
        fuzz: m.fuzz,
        waxy: m.waxy,
        repeat: m.repeat,
        cutoff: 0.5,
        flags: if !m.look.is_empty() { METRIC } else { 0 },
        ..Default::default()
    };
    let start = std::time::Instant::now();
    let files = if !m.look.is_empty() {
        loop {
            let f = library.paint(&m.look, aero_assets::paint_tex::DEFAULT_PAINT_SIZE);
            if !waits || !f.contains(&PictureFile::Waiting) || start.elapsed().as_secs() > 60 {
                break f;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
            library.poll();
        }
    } else if !m.image.is_empty() {
        loop {
            let f = library.image(&m.image);
            if !waits || !f.contains(&PictureFile::Waiting) || start.elapsed().as_secs() > 60 {
                break f;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
            library.poll();
        }
    } else {
        return out;
    };
    for (dst, f) in out.images.iter_mut().zip(&files) {
        *dst = textures.number(f);
    }
    if out.images[2] != 0 {
        out.roughness = 1.0;
        out.metal = 1.0;
    }
    if textures.has_holes(&files[0]) {
        out.flags |= THIN;
    }
    out
}

fn build_chain_link_gpu(c: &mut Commands) -> Result<ChainLinkGpu> {
    let mut verts = Vec::new();
    let mut tris = Vec::new();
    let (maj, min_s) = (12usize, 6usize);
    let (rx, ry, tube) = (0.42f32, 0.72f32, 0.16f32);
    for i in 0..maj {
        let a = i as f32 / maj as f32 * TAU;
        let (sa, ca) = aero_math::sin_cos(a);
        let p = Vec3::new(ca * rx, sa * ry, 0.0);
        let rad = Vec3::new(ca, sa, 0.0).normalize();
        for j in 0..min_s {
            let b = j as f32 / min_s as f32 * TAU;
            let (sb, cb) = aero_math::sin_cos(b);
            let n = (rad * cb + Vec3::Z * sb).normalize();
            verts.push(Vertex { position: p + n * tube, normal: fold(n), uv: Vec2::new(a / TAU, b / TAU) });
        }
    }
    for i in 0..maj {
        let ni = (i + 1) % maj;
        for j in 0..min_s {
            let nj = (j + 1) % min_s;
            let v00 = (i * min_s + j) as u32;
            let v01 = (i * min_s + nj) as u32;
            let v10 = (ni * min_s + j) as u32;
            let v11 = (ni * min_s + nj) as u32;
            tris.push([v00, v10, v01]);
            tris.push([v01, v10, v11]);
        }
    }
    let (clusters, corners, packed_tris) = build_clusters(&verts, &tris);
    let bv = (verts.len() * std::mem::size_of::<Vertex>()) as u64;
    let bc = (clusters.len() * std::mem::size_of::<Cluster>()) as u64;
    let bk = (corners.len() * 4) as u64;
    let bt = (packed_tris.len() * 4) as u64;
    let br = (tris.len() * 12) as u64;
    let o_v = 0u64;
    let o_c = (o_v + bv).next_multiple_of(16);
    let o_k = (o_c + bc).next_multiple_of(16);
    let o_t = (o_k + bk).next_multiple_of(16);
    let o_r = (o_t + bt).next_multiple_of(16);
    let total = (o_r + br).max(16);
    let topo_buf = c.gpu.buffer(total, Memory::Gpu)?;
    let room = c.room(total)?;
    room.write(o_v, &verts);
    room.write(o_c, &clusters);
    room.write(o_k, &corners);
    room.write(o_t, &packed_tris);
    room.write(o_r, &tris);
    c.copy(&room, &topo_buf, 0);
    c.barrier(Commands::COPY, Commands::ALL);
    let structure = if c.gpu.has_ray_query {
        let geo = Geometry::Triangles {
            vertices: topo_buf.address + o_v,
            stride: std::mem::size_of::<Vertex>() as u32,
            vertex_count: verts.len() as u32,
            corners: topo_buf.address + o_r,
            count: tris.len() as u32,
        };
        c.build_set(&[geo])?.into_iter().next()
    } else {
        None
    };
    let data = MeshData {
        vertices: topo_buf.address + o_v,
        before: topo_buf.address + o_v,
        clusters: topo_buf.address + o_c,
        corners: topo_buf.address + o_k,
        triangles: topo_buf.address + o_t,
        rays: topo_buf.address + o_r,
        colors: 0,
        spheres: 0,
        whole: Vec4::new(0.0, 0.0, 0.0, 1.0),
        ray_error: 0.0,
        unit: 1.0,
        top: NONE_U32,
        is_sided: 0,
        cut: 0,
        blocks: 0,
        rest: 0,
        hits: 0,
    };
    Ok(ChainLinkGpu { topo_buf, data, cluster_count: clusters.len() as u32, structure, past: BTreeMap::new() })
}
