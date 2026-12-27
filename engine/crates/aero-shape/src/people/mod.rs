//! Procedural skinned humans and quadrupeds built from smooth-union SDFs with painted PBR textures.
//!
//! ```
//! use aero_shape::people::{build_body_from_words, is_body_shape};
//! assert!(is_body_shape("humanoid height=1.8 female"));
//! let body = build_body_from_words("humanoid height=1.8 female", 1).unwrap();
//! assert!(body.mesh.tri_count() > 200);
//! ```
pub mod anatomy;
pub mod clothes;
pub mod hair_cards;
pub mod head_mesh;
pub mod human;
pub mod human_details;
pub mod quadruped;
pub mod sdf;
pub mod skin;
pub mod spec;
pub mod tex_common;
pub mod tex_head;
pub mod tex_parts;
pub mod variety;
pub mod worn;

pub use anatomy::{anchors_for, measures_for, slice_bounds, BodyAnchors, BodyMeasures, ARM_REST_FROM_VERT, ELBOW_REST_BEND, SOLE_Y};
pub use human::{build_humanoid_body, build_humanoid_core_mesh, eval_humanoid_sdf};
pub use human_details::{
    HUMANOID_BONE_COUNT, B_CHEST, B_COLLAR_L, B_COLLAR_R, B_EYE_L, B_EYE_R, B_EYELID_L, B_EYELID_R, B_FINGERS_L, B_FINGERS_R,
    B_FOOT_L, B_FOOT_R, B_FOREARM_L, B_FOREARM_R, B_NECK, B_TOE_L, B_TOE_R, B_HAIR, B_HAND_L, B_HAND_R, B_HEAD, B_JAW,
    B_PELVIS, B_SHIN_L, B_SHIN_R, B_THIGH_L, B_THIGH_R, B_THUMB_L, B_THUMB_R, B_TORSO,
    B_UPPER_ARM_L, B_UPPER_ARM_R, PMAT_CAPE, PMAT_COAT, PMAT_COUNT, PMAT_EYE, PMAT_HAIR, PMAT_HEAD,
    PMAT_LEATHER, PMAT_METAL, PMAT_SHIRT, PMAT_SKIN, PMAT_SKIRT, PMAT_TROUSERS,
};
pub use quadruped::{build_quadruped_body, eval_quadruped_sdf, QuadDims, QUADRUPED_BONE_COUNT};
pub use skin::SkinnedBody;
pub use spec::{
    face_preset, is_body_shape, is_person_shape, parse_body_spec, BeardStyle, BodySpec, FaceParams, HairStyle,
    HumanoidSpec, QuadKind, QuadrupedSpec,
};
pub use variety::Fabric;
pub use tex_common::PaintedTex;
pub use worn::{hanging_of, BodyLimb, Garment, Hanging, Net};
pub use tex_head::{head_uv, paint_head_texture, paint_head_with, HeadRow};
pub use tex_parts::{
    paint_cloth_texture, paint_eye_texture, paint_fabric_texture, paint_hair_texture,
    paint_leather_texture, paint_metal_texture, paint_skin_texture,
};

use aero_math::Vec4;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

const MAX_GEOM_CACHE: usize = 64;
type HumanKey = (u8, u8, u8, u8, u8, HairStyle, BeardStyle, u8, u8);
type QuadKey = (QuadKind, u8, u8, u8);

static HUMAN_CACHE: Mutex<Option<BTreeMap<HumanKey, Arc<SkinnedBody>>>> = Mutex::new(None);
static QUAD_CACHE: Mutex<Option<BTreeMap<QuadKey, Arc<SkinnedBody>>>> = Mutex::new(None);

/// Builds (or clones cached geometry and cheaply re-tints) a humanoid from `spec`.
/// Returns `(body, cache_hit)`.
pub fn build_humanoid_cached(spec: &HumanoidSpec, lod: u8) -> (SkinnedBody, bool) {
    let key = spec.geom_key(lod);
    if let Ok(guard) = HUMAN_CACHE.lock() {
        if let Some(base) = guard.as_ref().and_then(|m| m.get(&key)) {
            let mut out = (**base).clone();
            recolor_humanoid(&mut out, spec);
            return (out, true);
        }
    }
    let built = Arc::new(build_humanoid_body(spec, lod));
    if let Ok(mut guard) = HUMAN_CACHE.lock() {
        let map = guard.get_or_insert_with(BTreeMap::new);
        if map.len() >= MAX_GEOM_CACHE {
            map.clear();
        }
        map.insert(key, Arc::clone(&built));
    }
    ((*built).clone(), false)
}

/// Builds (or clones cached geometry and cheaply re-tints) a quadruped from `spec`.
/// Returns `(body, cache_hit)`.
pub fn build_quadruped_cached(spec: &QuadrupedSpec, lod: u8) -> (SkinnedBody, bool) {
    let key = spec.geom_key(lod);
    if let Ok(guard) = QUAD_CACHE.lock() {
        if let Some(base) = guard.as_ref().and_then(|m| m.get(&key)) {
            let mut out = (**base).clone();
            recolor_quadruped(&mut out, spec);
            return (out, true);
        }
    }
    let built = Arc::new(build_quadruped_body(spec, lod));
    if let Ok(mut guard) = QUAD_CACHE.lock() {
        let map = guard.get_or_insert_with(BTreeMap::new);
        if map.len() >= MAX_GEOM_CACHE {
            map.clear();
        }
        map.insert(key, Arc::clone(&built));
    }
    ((*built).clone(), false)
}

/// Re-tints cached humanoid vertex colors in O(V) without re-evaluating SDF or skin weights.
pub fn recolor_humanoid(body: &mut SkinnedBody, spec: &HumanoidSpec) {
    for i in 0..body.colors.len() {
        let tag = body.region_tags[i];
        let col = human_details::region_color(spec, tag);
        let occ = body.ao[i];
        body.colors[i] = Vec4::new(col.x * occ, col.y * occ, col.z * occ, 1.0);
    }
}

/// Re-tints cached quadruped vertex colors in O(V) without re-evaluating SDF or skin weights.
pub fn recolor_quadruped(body: &mut SkinnedBody, spec: &QuadrupedSpec) {
    let hoof = spec::srgb_hex(0x18, 0x16, 0x14);
    let nose = spec::srgb_hex(0x1a, 0x14, 0x14);
    for i in 0..body.colors.len() {
        let col = match body.region_tags[i] {
            quadruped::QREG_MANE => spec.mane,
            quadruped::QREG_HOOF => hoof,
            quadruped::QREG_NOSE => nose,
            quadruped::QREG_EYE => spec.eye_color,
            _ => spec.coat,
        };
        let occ = body.ao[i];
        body.colors[i] = Vec4::new(col.x * occ, col.y * occ, col.z * occ, 1.0);
    }
}

/// Parses `words` and builds the corresponding cached skinned body.
pub fn build_body_from_words(words: &str, lod: u8) -> Result<SkinnedBody, String> {
    match parse_body_spec(words)? {
        BodySpec::Human(spec) => Ok(build_humanoid_cached(&spec, lod).0),
        BodySpec::Quad(spec) => Ok(build_quadruped_cached(&spec, lod).0),
    }
}

/// Clears cached base SDF geometry templates (useful for benchmarks).
pub fn clear_body_cache() {
    if let Ok(mut g) = HUMAN_CACHE.lock() {
        if let Some(m) = g.as_mut() { m.clear(); }
    }
    if let Ok(mut g) = QUAD_CACHE.lock() {
        if let Some(m) = g.as_mut() { m.clear(); }
    }
}

#[cfg(test)]
mod tests;