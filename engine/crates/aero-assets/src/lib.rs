//! Drop-in asset pipeline: non-blocking loads, `AMOD` cooked models, `ATEX` texture streaming,
//! content sniffing, zero-parse warm start, hot reload, atlases, paged SDF fonts, and packs.
//!
//! # Complete renderer integration example
//!
//! ```no_run
//! use aero_assets::{AssetState, Assets, DynamicSdfFont, LoadedAsset, TextureStreamer};
//! use aero_math::Vec4;
//! use std::path::Path;
//! use std::time::Duration;
//!
//! // 1. Open game folder and cache (warm starts stat-check sources without re-parsing).
//! let mut assets = Assets::new("game", "game/.cache");
//! let hero = assets.get("hero.glb");
//! assets.wait_idle(Duration::from_secs(10));
//!
//! // 2. Upload cooked model slices directly to the GPU (exact shader layout, zero rebuild).
//! if assets.state(hero) == Some(&AssetState::Ready) {
//!     if let Some(LoadedAsset::Model(m)) = assets.asset(hero) {
//!         let cooked = &m.cooked;
//!         let _verts: &[u8] = cooked.vertices_bytes();
//!         let _clusters: &[u8] = cooked.clusters_bytes();
//!         let _corners: &[u8] = cooked.corners_bytes();
//!         let _tris: &[u8] = cooked.triangles_bytes();
//!         // Select watertight clusters for the current eye distance:
//!         let eye_dist = 12.0f32;
//!         for c in cooked.clusters() {
//!             let fine_ok = c.own_error * 300.0 <= eye_dist;
//!             let parent_ok = c.above_error * 300.0 <= eye_dist;
//!             if fine_ok && !parent_ok {
//!                 let _draw_tris = c.triangles;
//!             }
//!         }
//!         let _mats = cooked.materials();
//!         let _bones = cooked.skin_joints();
//!         let _clips = cooked.clips();
//!         let _sample = cooked.sample_channel(0, 0, 0.25);
//!         let _ = Vec4::ZERO;
//!     }
//! }
//!
//! // 3. Stream textures from ATEX files (<= 64x64 base mips ready frame 0).
//! let mut streamer = TextureStreamer::new(256 * 1024 * 1024);
//! let (_tex_handle, _base_mips) = streamer.register_file(Path::new("wall.atex").into()).unwrap();
//! streamer.submit_gpu_feedback(&[(0, 0)]); // (texture_number, wanted_mip) from GPU pass
//! let step = streamer.update(16, 24 * 1024 * 1024);
//! for _up in step.uploads { /* upload mip bytes to GPU */ }
//! for _ev in step.evictions { /* update shader min-mip clamp */ }
//!
//! // 4. Paged, non-stalling SDF text with built-in font fallback chain.
//! let mut font = DynamicSdfFont::with_builtin(512, 512, 32);
//! font.begin_frame();
//! let _glyphs = font.shape_text("AERO ENGINE — Café", 32.0, None);
//! let _uploaded = font.poll_uploads(400);
//! for page in font.take_dirty_pages() {
//!     let _r8 = font.page_r8(page); // upload dirty R8 page to GPU
//! }
//! ```
pub mod shader_tree;
pub mod amod;
pub mod amod_build;
mod amod_clip;
pub mod atlas;
pub mod cache;
pub mod convert;
pub mod font_lookup;
pub mod index;
pub mod manager;
mod manager_worker;
pub mod manifest;
pub mod model_tex;
pub mod pack;
pub mod paint_tex;
pub mod proc_tex;
pub mod report;
mod shape;
mod shape_uv;
mod signs;
pub mod sdf_font;
mod sdf_page;
pub mod sniff;
pub mod stream;
pub mod stream_tex;
pub mod types;
#[cfg(test)]
mod tests_amod_stream;
#[cfg(test)]
mod tests_core;
#[cfg(test)]
mod tests_font;
#[cfg(test)]
mod tests_fuzz;
#[cfg(test)]
mod tests_hot;
#[cfg(test)]
mod tests_runtime;
#[cfg(test)]
mod tests_pictures;
#[cfg(test)]
mod tests_visuals;

pub use aero_model::left_out;
pub use amod::{
    CookedChannel, CookedClip, CookedMaterial, CookedModelData, CookedMorph, CookedMorphDelta,
    CookedNode, CookedPart, CookedSkin, StrRef, AMOD_FLAG_MORPH_LEVEL0_ONLY, AMOD_VERSION,
    NONE_U32,
};
pub use amod_build::{cook_full_model, cook_shape};
pub use atlas::{bake_font_atlas, DynamicSdfFont, PositionedGlyph, SpriteAtlas};
pub use cache::{DiskCache, CONVERTER_VERSION};
pub use convert::{cook_normal_and_orm, cook_picture_set};
pub use index::{FolderIndex, IndexedFile};
pub use font_lookup::{discover_fonts, fontconfig_dirs, load_font_chain, read_font_file, FoundFonts};
pub use manager::{Assets, PictureFile};
pub use aero_codec::BcFormat;
pub use model_tex::{decode_picture, MaterialTextures, ModelTexture};
pub use manifest::{DiskStamp, StatManifest};
pub use pack::{build_pack, write_pack, Pack};
pub use paint_tex::{
    cook_painted_material, default_ground_recipe, paint_atex_names, paint_cache_key,
    DEFAULT_GROUND_RECIPES, DEFAULT_PAINT_SIZE, PAINT_CACHE_VERSION,
};
pub use proc_tex::{generate_proc_maps, parse_proc_spec, ProcLayer, ProcMaps, ProcPattern, ProcSpec};
pub use report::format_report;
pub use aero_shape::names as ready_made;
pub use shape::cook_words;
pub use sniff::{detect_kind, explain_error};
pub use stream::{MipEviction, MipUpload, StreamStats, StreamStep, TextureHandle, TextureStreamer};
pub use stream_tex::{
    encode_atex, AtexHeader, AtexMipEntry, ATEX_BASE_MAX_DIM, ATEX_FLAG_CUTOUT_ALPHA,
    ATEX_FLAG_NORMAL, ATEX_FLAG_ORM, ATEX_FLAG_SRGB, ATEX_VERSION,
};
pub use types::*;
