//! Model importers (glTF 2.0, GLB, OBJ/MTL), mesh processing, simplify, clusters, and `ACOK` cooking.
//!
//! Example:
//! ```
//! let obj = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
//! let model = aero_model::load_obj(obj, &mut |_| Err(aero_model::ModelError::new("none"))).unwrap();
//! assert_eq!(model.meshes[0].primitives[0].mesh.indices.len(), 3);
//! ```
pub mod bones;
pub mod cluster;
pub mod cook;
pub mod fit;
pub mod gltf;
mod gltf_accessor;
mod gltf_meta;
pub mod import;
mod meshopt;
pub mod obj;
pub mod path;
pub mod process;
mod quantize;
mod sample;
pub mod simplify;
pub mod types;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_fuzz;
#[cfg(test)]
mod tests_import;

pub use bones::{give_bones, KINDS as BONE_KINDS};
pub use cluster::{
    build_cluster_hierarchy, build_clusters, Cluster, ClusterHierarchy, MAX_CLUSTER_TRIS, MAX_CLUSTER_VERTS,
};
pub use cook::{cook_model, cook_texture, CookedModel, CookedTexture};
pub use fit::{bounds, fit_glb, inside, Fit, Inside};
pub use gltf::load_gltf;
pub use import::{
    fs_asset_loader, load_gltf_path, load_image_bytes, load_obj_path, read_safe_relative, DrawPart,
    MaterialImages,
};
pub use obj::load_obj;
pub use path::safe_asset_path;
pub use process::{
    compute_acmr, compute_normals, compute_tangents, optimize_vertex_cache, optimize_vertex_fetch,
    quantize_mesh, weld_vertices, QuantizedMesh,
};
pub use simplify::{simplify_mesh, SimplifyResult};
pub use types::*;
