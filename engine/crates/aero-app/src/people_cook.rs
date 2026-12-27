//! Cooks multi-material 25-bone procedural people with painted PBR streaming `ATEX` texture sets.
use aero_assets::{
    cook_full_model, cook_picture_set, CookedModelData, PictureFile,
};
use aero_jobs::Pool;
use aero_math::{Affine, Vec3, Vec4};
use aero_model::{AlphaMode, Material, Mesh, MeshData, Model, Node, Primitive, PrimitiveMode, SceneDef, Skin};
use aero_shape::people::{
    build_humanoid_cached, paint_eye_texture, paint_fabric_texture, paint_head_with,
    paint_hair_texture, paint_leather_texture, paint_metal_texture, paint_skin_texture,
    HumanoidSpec, PaintedTex, SkinnedBody, PMAT_CAPE, PMAT_COAT, PMAT_COUNT, PMAT_EYE,
    PMAT_HAIR, PMAT_HEAD, PMAT_LEATHER, PMAT_METAL, PMAT_SHIRT, PMAT_SKIN, PMAT_SKIRT,
    PMAT_TROUSERS,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Others may be reading or making the same picture: it appears under its name when it is complete.
pub(super) fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let part = path.with_extension(format!("{}-{n}.part", std::process::id()));
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, path)
}

/// The files of a material's pictures. They are painted if they aren't there yet.
pub(super) fn kept_pictures(dir: &Path, stem: &str, pool: &Pool, paint: impl FnOnce() -> PaintedTex) -> Result<[PictureFile; 4], String> {
    let files = ["c", "n", "s"].map(|kind| dir.join(format!("{stem}-{kind}.atex")));
    if !files.iter().all(|f| f.is_file()) {
        let _ = std::fs::create_dir_all(dir);
        let tex = paint();
        let made = cook_picture_set(tex.width, tex.height, [tex.albedo, tex.normal, tex.orm], tex.cutout.then_some(0.34), pool).map_err(|e| e.to_string())?;
        for (file, bytes) in files.iter().zip(&made) {
            write_whole(file, bytes).map_err(|e| format!("write {}: {e}", file.display()))?;
        }
    }
    let [color, normal, surface] = files.map(PictureFile::Ready);
    Ok([color, normal, surface, PictureFile::None])
}

/// Builds the PBR material descriptor matching one `PMAT_*` slot (textures drive exact color/rough/metal).
fn pbr_material(pmat: u8) -> Material {
    let mut m = Material {
        base_color: Vec4::ONE,
        metallic: 1.0,
        roughness: 1.0,
        ..Default::default()
    };
    match pmat {
        PMAT_SKIN => {
            m.name = "skin".into();
            m.waxy = 0.11;
        }
        PMAT_HEAD => {
            m.name = "head".into();
            m.waxy = 0.14;
        }
        PMAT_EYE => {
            m.name = "eye".into();
            m.clearcoat = 1.0;
            m.clearcoat_roughness = 0.045;
        }
        PMAT_HAIR => {
            m.name = "hair".into();
            m.alpha_mode = AlphaMode::Mask;
            m.alpha_cutoff = 0.34;
            m.double_sided = true;
            m.sheen_color = Vec3::splat(0.20);
        }
        PMAT_SHIRT => {
            m.name = "shirt".into();
            m.sheen_color = Vec3::splat(0.28);
        }
        PMAT_TROUSERS => {
            m.name = "trousers".into();
            m.sheen_color = Vec3::splat(0.22);
        }
        PMAT_SKIRT => {
            m.name = "skirt".into();
            m.sheen_color = Vec3::splat(0.28);
        }
        PMAT_COAT => {
            m.name = "coat".into();
            m.sheen_color = Vec3::splat(0.34);
        }
        PMAT_CAPE => {
            m.name = "cape".into();
            m.sheen_color = Vec3::splat(0.30);
        }
        PMAT_LEATHER => {
            m.name = "leather".into();
            m.clearcoat = 0.16;
            m.clearcoat_roughness = 0.32;
        }
        PMAT_METAL => {
            m.name = "metal".into();
        }
        _ => {
            m.name = "body".into();
        }
    }
    m
}

/// How many ways there are to weave one cloth or grow one head of hair. More would only fill the disk.
const WAYS: u32 = 4;

/// The pictures of all materials that this person uses. Only the face is their own: people share whatever is of the
/// same stuff and colour.
fn bake_used_textures(spec: &HumanoidSpec, used_pmats: &[u8], cache_dir: &Path, pool: &Pool) -> Result<Vec<[PictureFile; 4]>, String> {
    let grey = || aero_shape::people::spec::srgb_hex(0x9a, 0x9e, 0xa8);
    let own = HumanoidSpec { seed: spec.seed % WAYS, ..spec.clone() };
    let skin = spec.skin_color;
    used_pmats
        .iter()
        .map(|&pmat| {
            if pmat == PMAT_HEAD {
                let stem = format!("p_{:016x}_m{pmat}", spec.texture_key());
                return kept_pictures(cache_dir, &stem, pool, || {
                    paint_head_with(spec, 1024, |rows, paint| pool.slices(rows, 16, |first, some| some.iter_mut().enumerate().for_each(|(i, row)| paint(first + i, row))))
                });
            }
            let (color, fabric) = match pmat {
                PMAT_EYE => (spec.eye_color, None),
                PMAT_HAIR => (spec.hair_color, None),
                PMAT_SHIRT => (spec.shirt.unwrap_or(skin), Some(spec.shirt_fab)),
                PMAT_TROUSERS => (spec.trousers.unwrap_or(skin), Some(spec.trousers_fab)),
                PMAT_SKIRT => (spec.skirt.unwrap_or(skin), Some(spec.skirt_fab)),
                PMAT_COAT => (spec.coat.unwrap_or(skin), Some(spec.coat_fab)),
                PMAT_CAPE => (spec.cape.unwrap_or(skin), Some(aero_shape::people::Fabric::Wool)),
                PMAT_LEATHER => (spec.belt.unwrap_or(spec.shoes), None),
                PMAT_METAL => (spec.armour.or(spec.helmet).unwrap_or_else(grey), None),
                _ => (skin, None),
            };
            let kind = if fabric.is_some() { PMAT_SHIRT } else { pmat };
            let [r, g, b] = color.to_array().map(|c| (c.clamp(0.0, 1.0) * 1023.0).round() as u32);
            // Raise the first number when anything is painted differently.
            let stem = format!("p1_{kind}_{}_{r:x}_{g:x}_{b:x}_{}", fabric.map_or(9, |f| f as u32), own.seed);
            kept_pictures(cache_dir, &stem, pool, || match (pmat, fabric) {
                (_, Some(fabric)) => paint_fabric_texture(color, fabric, own.seed + 23, 256),
                (PMAT_EYE, _) => paint_eye_texture(&own, 256),
                (PMAT_HAIR, _) => paint_hair_texture(&own, 512),
                (PMAT_LEATHER, _) => paint_leather_texture(color, own.seed + 67, 256),
                (PMAT_METAL, _) => paint_metal_texture(color, own.seed + 89, 256),
                _ => paint_skin_texture(color, own.seed + 11, 256),
            })
        })
        .collect()
}

/// Splits a multi-material `SkinnedBody` into per-`PMAT_*` `aero_model::Model` primitives and cooks it.
pub(crate) fn cook_humanoid_with_textures(
    spec: &HumanoidSpec,
    lod: u8,
    cache_dir: &Path,
    pool: &Pool,
) -> Result<(CookedModelData, Vec<[PictureFile; 4]>), String> {
    let body: SkinnedBody = build_humanoid_cached(spec, lod).0;
    let nt = body.mesh.indices.len() / 3;

    // Group triangle indices by material part id (preserving sorted deterministic order).
    let mut buckets: [Vec<u32>; PMAT_COUNT] = Default::default();
    for t in 0..nt {
        let pid = body.part_ids.get(t).map(|x| *x as usize).unwrap_or(0).min(PMAT_COUNT - 1);
        buckets[pid].push(body.mesh.indices[t * 3]);
        buckets[pid].push(body.mesh.indices[t * 3 + 1]);
        buckets[pid].push(body.mesh.indices[t * 3 + 2]);
    }

    let mut model = Model { default_scene: Some(0), ..Default::default() };
    let mut primitives = Vec::new();
    let mut used_pmats = Vec::new();
    for pid in 0..PMAT_COUNT {
        if buckets[pid].is_empty() {
            continue;
        }
        // Remap only vertices referenced by this primitive so each GPU part stays compact!
        let mut remap: BTreeMap<u32, u32> = BTreeMap::new();
        let mut positions = Vec::new();
        let mut normals = Vec::new();
        let mut uvs = Vec::new();
        let mut tangents = Vec::new();
        let mut joints = Vec::new();
        let mut weights = Vec::new();
        let use_vcol = matches!(pid as u8, PMAT_SKIN | PMAT_HAIR | PMAT_SHIRT | PMAT_TROUSERS | PMAT_SKIRT | PMAT_COAT | PMAT_CAPE);
        let mut colors = Vec::new();
        let mut indices = Vec::with_capacity(buckets[pid].len());
        for &old_v in &buckets[pid] {
            let new_v = match remap.get(&old_v) {
                Some(&nv) => nv,
                None => {
                    let nv = positions.len() as u32;
                    let oi = old_v as usize;
                    positions.push(body.mesh.positions[oi]);
                    normals.push(body.mesh.normals[oi]);
                    uvs.push(body.mesh.uvs[oi]);
                    tangents.push(body.mesh.tangents[oi]);
                    if use_vcol {
                        if pid as u8 == PMAT_HAIR {
                            colors.push(body.colors[oi]);
                        } else if pid as u8 == PMAT_SKIN {
                            // The picture already has the colour of the skin: here is only what differs from it.
                            let (c, skin) = (body.colors[oi], spec.skin_color.max(Vec3::splat(0.01)));
                            colors.push(Vec4::new((c.x / skin.x).min(1.0), (c.y / skin.y).min(1.0), (c.z / skin.z).min(1.0), 1.0));
                        } else {
                            let occ = body.ao[oi].clamp(0.76, 1.0);
                            colors.push(Vec4::new(occ, occ, occ, 1.0));
                        }
                    }
                    joints.push(body.joints[oi]);
                    weights.push(body.weights[oi]);
                    remap.insert(old_v, nv);
                    nv
                }
            };
            indices.push(new_v);
        }
        let mat_idx = model.materials.len();
        model.materials.push(pbr_material(pid as u8));
        used_pmats.push(pid as u8);
        primitives.push(Primitive {
            mode: PrimitiveMode::Triangles,
            material: Some(mat_idx),
            mesh: MeshData {
                positions,
                normals,
                tangents,
                uv0: uvs,
                colors,
                joints,
                weights,
                indices,
                ..Default::default()
            },
            morph_targets: Vec::new(),
        });
    }

    skinned(&mut model, "humanoid", primitives, body.bone_count as usize);
    let parts = model.extract_parts().map_err(|e| e.message)?;
    let cooked = cook_full_model(&model, &parts, &[], pool).map_err(|e| e.to_string())?;
    let textures = bake_used_textures(spec, &used_pmats, cache_dir, pool)?;
    Ok((cooked, textures))
}

/// Puts parts that hang on `bone_count` bones into a model.
pub(super) fn skinned(model: &mut Model, name: &str, primitives: Vec<Primitive>, bone_count: usize) {
    // A root, then the bones of its skeleton, then the knots of loose cloth.
    let mut nodes = Vec::with_capacity(bone_count + 1);
    nodes.push(Node {
        name: name.into(),
        transform: Affine::IDENTITY,
        raw_matrix: None,
        children: (1..=bone_count).collect(),
        mesh: Some(0),
        skin: Some(0),
        camera: None,
        light: None,
        instances: Vec::new(),
    });
    let mut skin_joints = Vec::with_capacity(bone_count);
    for b in 0..bone_count {
        nodes.push(Node {
            name: format!("b{b}"),
            transform: Affine::IDENTITY,
            raw_matrix: None,
            children: Vec::new(),
            mesh: None,
            skin: None,
            camera: None,
            light: None,
            instances: Vec::new(),
        });
        skin_joints.push(b + 1);
    }
    model.meshes.push(Mesh { name: name.into(), primitives, morph_weights: Vec::new() });
    model.nodes = nodes;
    model.skins.push(Skin {
        name: name.into(),
        skeleton: Some(0),
        joints: skin_joints,
        inverse_bind_matrices: Vec::new(),
    });
    model.scenes.push(SceneDef { name: String::new(), roots: vec![0] });
}

/// Resolves a writable cache directory for baked people `.atex` textures.
pub(crate) fn people_cache_dir(folder: Option<PathBuf>) -> PathBuf {
    match folder {
        Some(f) => f.join(".aero").join("cache").join("people"),
        None => std::env::temp_dir().join("aero_people_cache"),
    }
}
