//! Builder turning an imported `aero_model::Model` into validated `AMOD` bytes.
use crate::amod::{
    sec, CookedChannel, CookedClip, CookedMaterial, CookedModelData, CookedMorph, CookedMorphDelta,
    CookedNode, CookedPart, CookedSkin, StrRef, AMOD_FLAG_FOLIAGE, AMOD_FLAG_MORPH_LEVEL0_ONLY,
    AMOD_MAGIC, AMOD_VERSION, DIR_LEN, NONE_U32, SECTION_COUNT,
};
use crate::types::Result;
use aero_cluster::{Cluster, Shape, Vertex};
use aero_codec::hash64;
use aero_jobs::Pool;
use aero_math::{Aabb, Vec2, Vec3, Vec4};
use crate::amod_clip::encode_anim_values;
use aero_model::{
    AlphaMode, AnimInterp, AnimPath, DrawPart, ImageSource, Model, PrimitiveMode, TextureInfo,
};

struct StrIntern {
    buf: Vec<u8>,
}
impl StrIntern {
    fn new() -> Self { Self { buf: Vec::new() } }
    fn add(&mut self, s: &str) -> StrRef {
        let off = self.buf.len() as u32;
        self.buf.extend_from_slice(s.as_bytes());
        StrRef { offset: off, len: s.len() as u32 }
    }
}

/// Cooks `model` and `parts` into a single `AMOD` blob holding clusters, levels, and all metadata.
pub fn cook_full_model(
    model: &Model,
    parts: &[DrawPart],
    missing_textures: &[String],
    pool: &Pool,
) -> Result<CookedModelData> {
    cook(model, parts, missing_textures, false, pool)
}

/// Makes one vertex of all that are the same in everything that is drawn: many files and shapes have three for each
/// triangle, and then only 21 triangles fit into a cluster.
fn join_alike(m: &mut aero_model::MeshData) {
    let count = m.positions.len();
    let has = |n: usize| n == count;
    let (uv, color, skin) = (has(m.uv0.len()), has(m.colors.len()), has(m.joints.len()) && has(m.weights.len()));
    let key = |i: usize| {
        let p = m.positions[i].to_array().map(|v| (v + 0.0).to_bits());
        let u = if uv { m.uv0[i].to_array().map(|v| (v + 0.0).to_bits()) } else { [0; 2] };
        let c = if color { m.colors[i].to_array().map(f32::to_bits) } else { [0; 4] };
        let s = if skin { (m.joints[i], m.weights[i].to_array().map(f32::to_bits)) } else { ([0; 4], [0; 4]) };
        (p, aero_cluster::fold(m.normals[i]), u, c, s)
    };
    let mut order: Vec<_> = (0..count).map(|i| (key(i), i as u32)).collect();
    order.sort_unstable();
    let mut first = vec![0u32; count];
    for same in order.chunk_by(|a, b| a.0 == b.0) {
        same.iter().for_each(|(_, i)| first[*i as usize] = same[0].1);
    }
    // The first ones move together, in their old order.
    let mut to = vec![0u32; count];
    let mut left = 0usize;
    for i in 0..count {
        if first[i] != i as u32 {
            continue;
        }
        to[i] = left as u32;
        m.positions[left] = m.positions[i];
        m.normals[left] = m.normals[i];
        if uv { m.uv0[left] = m.uv0[i]; }
        if color { m.colors[left] = m.colors[i]; }
        if skin { (m.joints[left], m.weights[left]) = (m.joints[i], m.weights[i]); }
        left += 1;
    }
    m.positions.truncate(left);
    m.normals.truncate(left);
    if uv { m.uv0.truncate(left); }
    if color { m.colors.truncate(left); }
    if skin {
        m.joints.truncate(left);
        m.weights.truncate(left);
    }
    // Numbers past the end stay past the end, where they are found and refused.
    m.indices.iter_mut().for_each(|i| *i = first.get(*i as usize).map_or(u32::MAX, |f| to[*f as usize]));
}

/// Sorts the vertices so that those of the coarsest version come first: of what bones move, only as many are bent as
/// its distance needs.
fn coarse_first(cut: &mut aero_cluster::Cut) {
    let mut most = vec![0.0f32; cut.vertices.len()];
    for c in &cut.clusters {
        for v in &cut.corners[c.first_vertex as usize..(c.first_vertex + c.vertices) as usize] {
            most[*v as usize] = most[*v as usize].max(c.above_error);
        }
    }
    let mut order: Vec<u32> = (0..most.len() as u32).collect();
    order.sort_by(|a, b| most[*b as usize].total_cmp(&most[*a as usize]));
    let mut to = vec![0u32; order.len()];
    order.iter().enumerate().for_each(|(new, old)| to[*old as usize] = new as u32);
    cut.corners.iter_mut().for_each(|v| *v = to[*v as usize]);
    fn sorted<T: Copy>(list: &mut Vec<T>, order: &[u32]) {
        if list.len() == order.len() {
            *list = order.iter().map(|old| list[*old as usize]).collect();
        }
    }
    sorted(&mut cut.vertices, &order);
    sorted(&mut cut.colors, &order);
    sorted(&mut cut.joints, &order);
    sorted(&mut cut.weights, &order);
}

/// `is_exact` leaves out the coarser versions.
fn cook(model: &Model, parts: &[DrawPart], missing_textures: &[String], is_exact: bool, pool: &Pool) -> Result<CookedModelData> {
    let mut strings = StrIntern::new();
    let mut vertices: Vec<Vertex> = Vec::new();
    let mut clusters: Vec<Cluster> = Vec::new();
    let mut corners: Vec<u32> = Vec::new();
    let mut triangles: Vec<u32> = Vec::new();
    let mut cluster_mats: Vec<u32> = Vec::new();
    let mut colors: Vec<[u8; 4]> = Vec::new();
    let mut joints: Vec<[u16; 4]> = Vec::new();
    let mut weights: Vec<[u16; 4]> = Vec::new();
    let mut cooked_parts: Vec<CookedPart> = Vec::new();
    let mut cooked_morphs: Vec<CookedMorph> = Vec::new();
    let mut morph_deltas: Vec<CookedMorphDelta> = Vec::new();

    let any_colors = parts.iter().any(|p| !p.mesh.colors.is_empty());
    let any_skin = parts.iter().any(|p| p.skin_index.is_some() && !p.mesh.joints.is_empty());
    let mut any_morphs = false;
    let mut total_tris = 0u32;
    let mut max_levels = 1u32;
    let mut bounds = Aabb::EMPTY;

    for (pi, part) in parts.iter().enumerate() {
        let v_first = vertices.len() as u32;
        let cl_first = clusters.len() as u32;
        let cr_first = corners.len() as u32;
        let tr_first = triangles.len() as u32;
        let mo_first = cooked_morphs.len() as u32;
        let mat_idx = part.material_index.map_or(NONE_U32, |m| m as u32);
        let skin_idx = part.skin_index.map_or(NONE_U32, |s| s as u32);
        let has_m = !part.morph_targets.is_empty();
        any_morphs |= has_m;

        let mut flags = 0u32;
        if part.flip_winding { flags |= 1; }
        if has_m { flags |= 2; }

        if part.mode == PrimitiveMode::Triangles && !part.mesh.positions.is_empty() && !part.mesh.indices.is_empty() {
            let mut m = part.mesh.clone();
            // Morphs and pieces of broken things count on the numbers of the vertices.
            let keeps_numbers = has_m || is_exact;
            if m.normals.len() != m.positions.len() {
                aero_model::compute_normals(&mut m);
            }
            if !keeps_numbers {
                join_alike(&mut m);
            }
            let uvs = if m.uv0.len() == m.positions.len() {
                m.uv0.clone()
            } else {
                vec![Vec2::ZERO; m.positions.len()]
            };
            let mut tris = Vec::with_capacity(m.indices.len() / 3);
            for t in m.indices.chunks_exact(3) {
                let tri = if part.flip_winding { [t[0], t[2], t[1]] } else { [t[0], t[1], t[2]] };
                tris.push(tri);
            }
            let mut shape = Shape::new(m.positions.clone(), m.normals, uvs, tris);
            shape.colors = if any_colors {
                if m.colors.len() == m.positions.len() { m.colors } else { vec![Vec4::ONE; m.positions.len()] }
            } else {
                Vec::new()
            };
            if any_skin && m.joints.len() == m.positions.len() && m.weights.len() == m.positions.len() {
                shape.joints = m.joints;
                shape.weights = m.weights;
            }
            shape.has_morphs = keeps_numbers;
            if let Ok(mut cut) = shape.cut_parallel(pool) {
                if part.skin_index.is_some() && !keeps_numbers {
                    coarse_first(&mut cut);
                }
                bounds.min = bounds.min.min(cut.bounds.min);
                bounds.max = bounds.max.max(cut.bounds.max);
                max_levels = max_levels.max(cut.levels);
                total_tris += (m.indices.len() / 3) as u32;
                let nv = cut.vertices.len();
                vertices.extend_from_slice(&cut.vertices);
                for &v in &cut.corners {
                    corners.push(v + v_first);
                }
                triangles.extend_from_slice(&cut.triangles);
                for mut c in cut.clusters {
                    c.first_vertex += cr_first;
                    c.first_triangle += tr_first;
                    clusters.push(c);
                    cluster_mats.push(mat_idx);
                }
                if any_colors {
                    for i in 0..nv {
                        let col = cut.colors.get(i).copied().unwrap_or(Vec4::ONE);
                        // As the root of the light, so that dark colours get their share of the 255 steps. Readers square it.
                        let root = |v: f32| q8(v.max(0.0).sqrt());
                        colors.push([root(col.x), root(col.y), root(col.z), q8(col.w)]);
                    }
                }
                if any_skin {
                    for i in 0..nv {
                        joints.push(cut.joints.get(i).copied().unwrap_or([0; 4]));
                        let w = cut.weights.get(i).copied().unwrap_or(Vec4::new(1.0, 0.0, 0.0, 0.0));
                        weights.push([q16(w.x), q16(w.y), q16(w.z), q16(w.w)]);
                    }
                }
            }
        }

        for (mi, mt) in part.morph_targets.iter().enumerate() {
            let df = morph_deltas.len() as u32;
            let count = mt.positions.len().max(mt.normals.len());
            for vi in 0..count {
                let dp = mt.positions.get(vi).copied().unwrap_or(Vec3::ZERO);
                let dn = mt.normals.get(vi).copied().unwrap_or(Vec3::ZERO);
                if dp.length_squared() > 1e-12 || dn.length_squared() > 1e-12 {
                    morph_deltas.push(CookedMorphDelta {
                        vertex_id: v_first + vi as u32,
                        dpos: [dp.x, dp.y, dp.z],
                        dnorm: [dn.x, dn.y, dn.z],
                    });
                }
            }
            let def_w = part.morph_weights.get(mi).copied().unwrap_or(0.0);
            cooked_morphs.push(CookedMorph {
                part_index: pi as u32,
                delta_first: df,
                delta_count: morph_deltas.len() as u32 - df,
                default_weight: def_w,
            });
        }

        let name = if !part.node_name.is_empty() { &part.node_name } else { &part.mesh_name };
        cooked_parts.push(CookedPart {
            node_index: part.node_index as u32,
            material_index: mat_idx,
            skin_index: skin_idx,
            cluster_first: cl_first,
            cluster_count: clusters.len() as u32 - cl_first,
            vertex_first: v_first,
            vertex_count: vertices.len() as u32 - v_first,
            morph_first: mo_first,
            morph_count: cooked_morphs.len() as u32 - mo_first,
            flags,
            name: strings.add(name),
            world_transform: part.world_transform.to_array(),
        });
    }

    if !bounds.min.is_finite() || !bounds.max.is_finite() {
        bounds = Aabb { min: Vec3::ZERO, max: Vec3::ZERO };
    }

    // Nodes & hierarchy.
    let mut parents = vec![NONE_U32; model.nodes.len()];
    for (ni, n) in model.nodes.iter().enumerate() {
        for &c in &n.children {
            if let Some(p) = parents.get_mut(c) {
                *p = ni as u32;
            }
        }
    }
    let mut node_children = Vec::new();
    let mut raw_matrices = Vec::new();
    let mut cooked_nodes = Vec::with_capacity(model.nodes.len());
    for (ni, n) in model.nodes.iter().enumerate() {
        let cf = node_children.len() as u32;
        for &c in &n.children {
            if c < model.nodes.len() {
                node_children.push(c as u32);
            }
        }
        let rmi = if let Some(m) = n.raw_matrix {
            let idx = raw_matrices.len() as u32;
            raw_matrices.push(m.to_array());
            idx
        } else {
            NONE_U32
        };
        let t = n.transform;
        cooked_nodes.push(CookedNode {
            parent: parents[ni],
            child_first: cf,
            child_count: node_children.len() as u32 - cf,
            mesh_index: n.mesh.map_or(NONE_U32, |m| m as u32),
            skin_index: n.skin.map_or(NONE_U32, |s| s as u32),
            name: strings.add(&n.name),
            raw_matrix_idx: rmi,
            translation: [t.position.x, t.position.y, t.position.z],
            rotation: [t.rotation.x, t.rotation.y, t.rotation.z, t.rotation.w],
            scale: [t.scale.x, t.scale.y, t.scale.z],
        });
    }
    let scene_roots: Vec<u32> = model
        .scenes
        .get(model.default_scene.unwrap_or(0))
        .map(|s| s.roots.iter().filter(|&&r| r < model.nodes.len()).map(|&r| r as u32).collect())
        .unwrap_or_default();

    // Skins & bones.
    let mut skin_joints = Vec::new();
    let mut inverse_bind = Vec::new();
    let mut cooked_skins = Vec::with_capacity(model.skins.len());
    for s in &model.skins {
        let jf = skin_joints.len() as u32;
        for &j in &s.joints {
            skin_joints.push(j as u32);
        }
        let ibf = inverse_bind.len() as u32;
        for m in &s.inverse_bind_matrices {
            inverse_bind.push(m.to_array());
        }
        cooked_skins.push(CookedSkin {
            skeleton_node: s.skeleton.map_or(NONE_U32, |k| k as u32),
            joint_first: jf,
            joint_count: skin_joints.len() as u32 - jf,
            ibm_first: ibf,
            ibm_count: inverse_bind.len() as u32 - ibf,
            name: strings.add(&s.name),
            pad: 0,
        });
    }

    // Materials & texture names.
    let mut tex_names = Vec::with_capacity(model.images.len());
    for (i, img) in model.images.iter().enumerate() {
        let label = match &img.source {
            ImageSource::External(uri) => uri.clone(),
            ImageSource::Embedded { .. } => {
                if !img.name.is_empty() { img.name.clone() } else { format!("embedded_{i}") }
            }
        };
        tex_names.push(strings.add(&label));
    }
    let resolve_img = |ti: Option<TextureInfo>| -> u32 {
        ti.and_then(|t| model.textures.get(t.texture))
            .and_then(|tr| tr.source)
            .filter(|&s| s < tex_names.len())
            .map_or(NONE_U32, |s| s as u32)
    };
    let mut cooked_mats = Vec::with_capacity(model.materials.len());
    for m in &model.materials {
        let alpha_mode = match m.alpha_mode {
            AlphaMode::Opaque => 0,
            AlphaMode::Mask => 1,
            AlphaMode::Blend => 2,
        };
        let mut flags = 0u32;
        if m.double_sided { flags |= 1; }
        if m.unlit { flags |= 2; }
        cooked_mats.push(CookedMaterial {
            base_color: m.base_color.to_array(),
            emissive: [m.emissive.x, m.emissive.y, m.emissive.z],
            emissive_strength: m.emissive_strength,
            metallic: m.metallic,
            roughness: m.roughness,
            alpha_cutoff: m.alpha_cutoff,
            clearcoat: m.clearcoat,
            clearcoat_roughness: m.clearcoat_roughness,
            transmission: m.transmission,
            alpha_mode,
            flags,
            tex_slots: [
                resolve_img(m.base_color_tex),
                resolve_img(m.metallic_roughness_tex),
                resolve_img(m.normal_tex),
                resolve_img(m.occlusion_tex),
                resolve_img(m.emissive_tex),
                resolve_img(m.transmission_tex),
                resolve_img(m.clearcoat_tex),
                resolve_img(m.clearcoat_roughness_tex),
                resolve_img(m.clearcoat_normal_tex),
            ],
            name: strings.add(&m.name),
            fuzz: m.sheen_color.max_element().clamp(0.0, 1.0),
            waxy: m.waxy,
            sway: m.sway,
        });
    }

    // Compact animation clips (note: aero_anim::CompressedClip has private fields and no serde).
    let mut cooked_clips = Vec::with_capacity(model.animations.len());
    let mut clip_channels = Vec::new();
    let mut clip_times: Vec<u16> = Vec::new();
    let mut clip_vals: Vec<u8> = Vec::new();
    for anim in &model.animations {
        let ch_first = clip_channels.len() as u32;
        let duration = anim.channels.iter().flat_map(|c| c.times.iter().copied()).fold(0.0f32, f32::max);
        let inv_dur = if duration > 1e-6 { 65535.0 / duration } else { 0.0 };
        for ch in &anim.channels {
            if ch.target_node >= model.nodes.len() {
                continue;
            }
            let path = match ch.path {
                AnimPath::Translation => 0u8,
                AnimPath::Rotation => 1,
                AnimPath::Scale => 2,
                AnimPath::Weights => 3,
            };
            let interp = match ch.interp {
                AnimInterp::Linear => 0u8,
                AnimInterp::Step => 1,
                AnimInterp::CubicSpline => 2,
            };
            let t_off = clip_times.len() as u32;
            for &t in &ch.times {
                clip_times.push((t * inv_dur).round().clamp(0.0, 65535.0) as u16);
            }
            let v_off = clip_vals.len() as u32;
            let mode = encode_anim_values(&ch.values, ch.interp == AnimInterp::CubicSpline, &mut clip_vals);
            clip_channels.push(CookedChannel {
                target_node: ch.target_node as u32,
                path,
                interp,
                mode,
                pad: 0,
                key_count: ch.times.len() as u32,
                times_off: t_off,
                vals_off: v_off,
                val_bytes: clip_vals.len() as u32 - v_off,
            });
        }
        cooked_clips.push(CookedClip {
            name: strings.add(&anim.name),
            duration,
            channel_first: ch_first,
            channel_count: clip_channels.len() as u32 - ch_first,
            morph_count: 0,
        });
    }

    let missing_refs: Vec<StrRef> = missing_textures.iter().map(|s| strings.add(s)).collect();
    let header_flags = if any_morphs { AMOD_FLAG_MORPH_LEVEL0_ONLY } else { 0 };
    let _ = AMOD_FLAG_FOLIAGE;

    // Emit aligned contiguous blob.
    let mut out = vec![0u8; DIR_LEN];
    let mut sections = [(0u32, 0u32); SECTION_COUNT];
    fn write_typed<T: Copy>(out: &mut Vec<u8>, slice: &[T]) -> (u32, u32) {
        align16(out);
        let off = out.len() as u32;
        if !slice.is_empty() {
            let nbytes = slice.len() * std::mem::size_of::<T>();
            let bytes = unsafe { std::slice::from_raw_parts(slice.as_ptr() as *const u8, nbytes) };
            out.extend_from_slice(bytes);
        }
        (off, slice.len() as u32)
    }
    sections[sec::VERTICES] = write_typed(&mut out, &vertices);
    sections[sec::CLUSTERS] = write_typed(&mut out, &clusters);
    sections[sec::CORNERS] = write_typed(&mut out, &corners);
    sections[sec::TRIANGLES] = write_typed(&mut out, &triangles);
    sections[sec::CLUSTER_MATS] = write_typed(&mut out, &cluster_mats);
    sections[sec::COLORS] = write_typed(&mut out, &colors);
    sections[sec::JOINTS] = write_typed(&mut out, &joints);
    sections[sec::WEIGHTS] = write_typed(&mut out, &weights);
    sections[sec::PARTS] = write_typed(&mut out, &cooked_parts);
    sections[sec::NODES] = write_typed(&mut out, &cooked_nodes);
    sections[sec::NODE_CHILDREN] = write_typed(&mut out, &node_children);
    sections[sec::SCENE_ROOTS] = write_typed(&mut out, &scene_roots);
    sections[sec::RAW_MATRICES] = write_typed(&mut out, &raw_matrices);
    sections[sec::SKINS] = write_typed(&mut out, &cooked_skins);
    sections[sec::SKIN_JOINTS] = write_typed(&mut out, &skin_joints);
    sections[sec::INVERSE_BIND] = write_typed(&mut out, &inverse_bind);
    sections[sec::MATERIALS] = write_typed(&mut out, &cooked_mats);
    sections[sec::TEX_NAMES] = write_typed(&mut out, &tex_names);
    sections[sec::MORPHS] = write_typed(&mut out, &cooked_morphs);
    sections[sec::MORPH_DELTAS] = write_typed(&mut out, &morph_deltas);
    sections[sec::CLIPS] = write_typed(&mut out, &cooked_clips);
    sections[sec::CLIP_CHANNELS] = write_typed(&mut out, &clip_channels);
    sections[sec::CLIP_TIMES] = write_typed(&mut out, &clip_times);
    sections[sec::CLIP_VALS] = write_typed(&mut out, &clip_vals);
    sections[sec::MISSING_TEX] = write_typed(&mut out, &missing_refs);
    sections[sec::STRINGS] = write_typed(&mut out, &strings.buf);

    // Fill summary + directory.
    put_f32(&mut out, 64, bounds.min.x);
    put_f32(&mut out, 68, bounds.min.y);
    put_f32(&mut out, 72, bounds.min.z);
    put_f32(&mut out, 76, bounds.max.x);
    put_f32(&mut out, 80, bounds.max.y);
    put_f32(&mut out, 84, bounds.max.z);
    put_u32(&mut out, 88, max_levels);
    put_u32(&mut out, 92, total_tris);
    for (i, &(off, cnt)) in sections.iter().enumerate() {
        put_u32(&mut out, 96 + i * 8, off);
        put_u32(&mut out, 96 + i * 8 + 4, cnt);
    }

    // Fill header + checksums.
    let total = out.len();
    out[0..4].copy_from_slice(AMOD_MAGIC);
    put_u32(&mut out, 4, AMOD_VERSION);
    put_u32(&mut out, 8, header_flags);
    put_u32(&mut out, 12, 0);
    out[16..24].copy_from_slice(&(total as u64).to_le_bytes());
    let h64 = hash64(&out[64..]);
    out[24..32].copy_from_slice(&h64.to_le_bytes());

    CookedModelData::from_bytes(out)
}

/// Triangles by the joint that they move with, if each moves with one alone.
fn pieces(shape: &Shape) -> Option<Vec<Vec<[u32; 3]>>> {
    let is_whole = |w: &Vec4| w.x > 0.999;
    if shape.joints.is_empty() || !shape.weights.iter().all(is_whole) {
        return None;
    }
    let joint = |v: u32| shape.joints[v as usize][0] as usize;
    let mut out = vec![Vec::new(); shape.joints.iter().map(|j| j[0] as usize + 1).max()?];
    for t in &shape.triangles {
        if joint(t[0]) != joint(t[1]) || joint(t[0]) != joint(t[2]) {
            return None;
        }
        out[joint(t[0])].push(*t);
    }
    Some(out)
}

/// The mesh of some of the shape's triangles, with only the vertices that they use.
fn mesh_of(shape: &Shape, triangles: &[[u32; 3]]) -> aero_model::MeshData {
    let mut used: Vec<u32> = triangles.iter().flatten().copied().collect();
    used.sort_unstable();
    used.dedup();
    fn pick<T: Copy>(all: &[T], used: &[u32]) -> Vec<T> {
        if all.is_empty() { Vec::new() } else { used.iter().map(|i| all[*i as usize]).collect() }
    }
    aero_model::MeshData {
        positions: pick(&shape.positions, &used),
        normals: pick(&shape.normals, &used),
        uv0: pick(&shape.uvs, &used),
        colors: pick(&shape.colors, &used),
        indices: triangles.iter().flatten().map(|v| used.partition_point(|u| u < v) as u32).collect(),
        ..Default::default()
    }
}

/// A shape that was made by code, as a model. If its vertices have joints, joint `i` is node `i + 1`. Joints that
/// don't share any triangles get a part each, which moves without bending.
pub fn cook_shape(shape: &Shape, pool: &Pool) -> Result<CookedModelData> {
    shape.validate().map_err(|e| crate::AssetError::new(e.message, "make the shape again"))?;
    let pieces = pieces(shape);
    let mesh = aero_model::MeshData {
        positions: shape.positions.clone(),
        normals: shape.normals.clone(),
        uv0: shape.uvs.clone(),
        colors: shape.colors.clone(),
        indices: shape.triangles.iter().flatten().copied().collect(),
        joints: shape.joints.clone(),
        weights: shape.weights.clone(),
        ..Default::default()
    };
    let joints = shape.joints.iter().flatten().max().map_or(0, |most| *most as usize + 1);
    let bones = if pieces.is_some() { 0 } else { joints };
    let part = DrawPart {
        node_index: 0,
        node_name: String::new(),
        mesh_index: 0,
        mesh_name: String::new(),
        primitive_index: 0,
        mode: PrimitiveMode::Triangles,
        mesh,
        material_index: None,
        skin_index: (bones > 0).then_some(0),
        morph_targets: Vec::new(),
        morph_weights: Vec::new(),
        world_transform: aero_math::Mat4::IDENTITY,
        flip_winding: false,
    };
    let node = aero_model::Node {
        name: String::new(),
        transform: aero_math::Affine::IDENTITY,
        raw_matrix: None,
        children: Vec::new(),
        mesh: Some(0),
        skin: (bones > 0).then_some(0),
        camera: None,
        light: None,
        instances: Vec::new(),
    };
    let bone = aero_model::Node { mesh: None, skin: None, ..node.clone() };
    let mut nodes = vec![node];
    nodes.resize(joints + 1, bone);
    let scenes = vec![aero_model::SceneDef { name: String::new(), roots: (0..nodes.len()).collect() }];
    let skins = if bones > 0 {
        vec![aero_model::Skin { name: String::new(), skeleton: None, joints: (1..=bones).collect(), inverse_bind_matrices: Vec::new() }]
    } else {
        Vec::new()
    };
    let model = Model { default_scene: Some(0), scenes, nodes, skins, ..Default::default() };
    let parts = match pieces {
        Some(all) => all.iter().enumerate().filter(|(_, t)| !t.is_empty()).map(|(i, t)| DrawPart { node_index: i + 1, mesh: mesh_of(shape, t), ..part.clone() }).collect(),
        None => vec![part],
    };
    cook(&model, &parts, &[], shape.has_morphs, pool)
}

fn align16(buf: &mut Vec<u8>) {
    let pad = (16 - (buf.len() & 15)) & 15;
    buf.resize(buf.len() + pad, 0);
}
fn put_u32(buf: &mut [u8], o: usize, v: u32) {
    buf[o..o + 4].copy_from_slice(&v.to_le_bytes());
}
fn put_f32(buf: &mut [u8], o: usize, v: f32) {
    put_u32(buf, o, if v == 0.0 { 0.0f32 } else { v }.to_bits());
}
fn q8(v: f32) -> u8 { (v.clamp(0.0, 1.0) * 255.0 + 0.5).floor().min(255.0) as u8 }
fn q16(v: f32) -> u16 { (v.clamp(0.0, 1.0) * 65535.0 + 0.5).floor().min(65535.0) as u16 }
