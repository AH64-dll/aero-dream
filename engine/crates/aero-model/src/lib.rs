//! Model importers (glTF 2.0, GLB, OBJ/MTL), normals and tangents, and cooked pictures.
//!
//! Example:
//! ```
//! let obj = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
//! let model = aero_model::load_obj(obj, &mut |_| Err(aero_model::ModelError::new("none"))).unwrap();
//! assert_eq!(model.meshes[0].primitives[0].mesh.indices.len(), 3);
//! ```
pub mod bones;
pub mod cook;
pub mod fit;
pub mod gltf;
mod gltf_accessor;
mod gltf_meta;
pub mod import;
mod left_out;
mod meshopt;
pub mod obj;
pub mod path;
pub mod process;
mod sample;
pub mod types;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_fuzz;
#[cfg(test)]
mod tests_import;

pub use bones::{give_bones, KINDS as BONE_KINDS};
pub use cook::{cook_texture, CookedTexture};
pub use fit::{bounds, fit_glb, inside, Fit, Inside};
pub use gltf::load_gltf;
pub use left_out::left_out;
pub use import::{
    fs_asset_loader, load_gltf_path, load_image_bytes, load_obj_path, read_safe_relative, DrawPart,
    MaterialImages,
};
pub use obj::load_obj;
pub use path::safe_asset_path;
pub use process::{compute_normals, compute_tangents};
pub use types::*;
