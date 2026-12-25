//! Public handle, asset kind, state, error, payload, and stand-in types for `aero-assets`.
use aero_codec::{AudioBuffer, BcFormat, JsonValue};
use aero_model::{ClusterHierarchy, DrawPart, MeshData, Model};
use aero_math::{Vec2, Vec3};
use std::fmt;
use std::sync::Arc;

/// Lightweight opaque handle returned immediately by `Assets::get(name)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Handle(pub u32);

/// Recognized asset format detected strictly from file contents.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AssetKind {
    Glb,
    Gltf,
    Obj,
    Png,
    Jpg,
    Hdr,
    Tga,
    Wav,
    Ogg,
    Ttf,
    Otf,
    ProcMaterial,
    Json,
    Level,
}

impl AssetKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Glb => "glb",
            Self::Gltf => "gltf",
            Self::Obj => "obj",
            Self::Png => "png",
            Self::Jpg => "jpg",
            Self::Hdr => "hdr",
            Self::Tga => "tga",
            Self::Wav => "wav",
            Self::Ogg => "ogg",
            Self::Ttf => "ttf",
            Self::Otf => "otf",
            Self::ProcMaterial => "proc",
            Self::Json => "json",
            Self::Level => "level",
        }
    }

    pub fn is_model(self) -> bool {
        matches!(self, Self::Glb | Self::Gltf | Self::Obj)
    }

    pub fn is_texture(self) -> bool {
        matches!(self, Self::Png | Self::Jpg | Self::Hdr | Self::Tga)
    }

    pub fn is_audio(self) -> bool {
        matches!(self, Self::Wav | Self::Ogg)
    }

    pub fn is_font(self) -> bool {
        matches!(self, Self::Ttf | Self::Otf)
    }
}

/// Lifecycle state for an asset handle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssetState {
    Loading,
    Ready,
    Failed(AssetError),
    Removed,
}

/// Actionable asset error describing what went wrong and how to fix it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetError {
    pub message: String,
    pub hint: String,
}

impl AssetError {
    pub fn new(message: impl Into<String>, hint: impl Into<String>) -> Self {
        Self { message: message.into(), hint: hint.into() }
    }
}

impl fmt::Display for AssetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.hint.is_empty() {
            f.write_str(&self.message)
        } else {
            write!(f, "{}. Fix: {}", self.message, self.hint)
        }
    }
}

impl std::error::Error for AssetError {}

pub type Result<T> = std::result::Result<T, AssetError>;

/// Compressed mip-chained texture ready for GPU upload and cache storage.
#[derive(Clone, Debug)]
pub struct TextureAsset {
    pub width: u32,
    pub height: u32,
    pub format: Option<BcFormat>,
    pub srgb: bool,
    pub mips: Vec<Vec<u8>>,
    /// Cooked `ACOK` bytes (for direct shipping / disk inspection).
    pub cooked: Vec<u8>,
}

impl TextureAsset {
    pub fn byte_size(&self) -> usize {
        self.mips.iter().map(Vec::len).sum::<usize>() + self.cooked.len()
    }
}

/// Decoded model along with extracted draw parts and cooked cluster bytes.
#[derive(Clone, Debug)]
pub struct ModelAsset {
    pub model: Arc<Model>,
    pub parts: Arc<Vec<DrawPart>>,
    pub cooked_primary: Vec<u8>,
    pub missing_textures: Vec<String>,
    pub triangles: usize,
    pub bone_count: usize,
}

impl ModelAsset {
    pub fn byte_size(&self) -> usize {
        let mesh_b: usize = self.parts.iter().map(|p| {
            let m = &p.mesh;
            m.positions.len() * 12 + m.normals.len() * 12 + m.tangents.len() * 16
                + m.uv0.len() * 8 + m.uv1.len() * 8 + m.colors.len() * 16
                + m.joints.len() * 8 + m.weights.len() * 16 + m.indices.len() * 4
        }).sum();
        mesh_b + self.cooked_primary.len()
    }
}

/// Decoded audio samples plus compressed cache representation.
#[derive(Clone, Debug)]
pub struct AudioAsset {
    pub buffer: Arc<AudioBuffer>,
    pub compressed_len: usize,
}

impl AudioAsset {
    pub fn byte_size(&self) -> usize {
        self.buffer.samples.len() * 4
    }
}

/// Validated font bytes plus pre-baked ASCII SDF atlas page.
#[derive(Clone, Debug)]
pub struct FontAsset {
    pub bytes: Arc<Vec<u8>>,
    pub atlas_w: u32,
    pub atlas_h: u32,
    pub atlas_r8: Arc<Vec<u8>>,
}

impl FontAsset {
    pub fn byte_size(&self) -> usize {
        self.bytes.len() + self.atlas_r8.len()
    }
}

/// Seamless PBR procedural material bundle (color, normal, roughness, height).
#[derive(Clone, Debug)]
pub struct ProcMaterialAsset {
    pub width: u32,
    pub height: u32,
    pub albedo: Vec<u8>,
    pub normal: Vec<u8>,
    pub roughness: Vec<u8>,
    pub height_map: Vec<u8>,
    pub cooked_albedo: TextureAsset,
    pub cooked_normal: TextureAsset,
    pub cooked_roughness: TextureAsset,
    pub cooked_height: TextureAsset,
}

impl ProcMaterialAsset {
    pub fn byte_size(&self) -> usize {
        self.albedo.len() + self.normal.len() + self.roughness.len() + self.height_map.len()
            + self.cooked_albedo.byte_size() + self.cooked_normal.byte_size()
            + self.cooked_roughness.byte_size() + self.cooked_height.byte_size()
    }
}

/// Simple parsed text level (`entity <name> <x> <y> <z> [asset]`).
#[derive(Clone, Debug, PartialEq)]
pub struct LevelEntity {
    pub name: String,
    pub position: Vec3,
    pub asset: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LevelAsset {
    pub name: String,
    pub entities: Vec<LevelEntity>,
    pub raw: String,
}

impl LevelAsset {
    pub fn byte_size(&self) -> usize {
        self.raw.len() + self.entities.len() * 64
    }
}

/// Loaded asset payload variants.
#[derive(Clone, Debug)]
pub enum LoadedAsset {
    Model(ModelAsset),
    Texture(TextureAsset),
    Audio(AudioAsset),
    Font(FontAsset),
    ProcMaterial(ProcMaterialAsset),
    Json { value: Arc<JsonValue>, bytes: usize },
    Level(LevelAsset),
    StandIn { kind: &'static str, mesh: Option<Arc<MeshData>>, pixels: Option<Arc<Vec<u8>>> },
}

impl LoadedAsset {
    pub fn byte_size(&self) -> usize {
        match self {
            Self::Model(m) => m.byte_size(),
            Self::Texture(t) => t.byte_size(),
            Self::Audio(a) => a.byte_size(),
            Self::Font(f) => f.byte_size(),
            Self::ProcMaterial(p) => p.byte_size(),
            Self::Json { bytes, .. } => *bytes,
            Self::Level(l) => l.byte_size(),
            Self::StandIn { .. } => 0,
        }
    }

    pub fn is_stand_in(&self) -> bool {
        matches!(self, Self::StandIn { .. })
    }
}

/// Runtime stats exposed for profiling, warm/cold start checks, and LRU verification.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AssetStats {
    pub cache_hits: usize,
    pub cache_misses: usize,
    pub resident_bytes: usize,
    pub resident_assets: usize,
    pub evictions: usize,
    pub reloads: usize,
    pub failed_reloads: usize,
}

/// Builds a tiny unit cube stand-in mesh used while a model converts on the job pool.
pub fn stand_in_cube() -> MeshData {
    let p = [
        Vec3::new(-0.5, -0.5, 0.5), Vec3::new(0.5, -0.5, 0.5),
        Vec3::new(0.5, 0.5, 0.5), Vec3::new(-0.5, 0.5, 0.5),
        Vec3::new(-0.5, -0.5, -0.5), Vec3::new(0.5, -0.5, -0.5),
        Vec3::new(0.5, 0.5, -0.5), Vec3::new(-0.5, 0.5, -0.5),
    ];
    let idx = vec![
        0, 1, 2, 0, 2, 3, 1, 5, 6, 1, 6, 2, 5, 4, 7, 5, 7, 6,
        4, 0, 3, 4, 3, 7, 3, 2, 6, 3, 6, 7, 4, 5, 1, 4, 1, 0,
    ];
    let mut m = MeshData {
        positions: p.to_vec(),
        uv0: vec![Vec2::ZERO; 8],
        indices: idx,
        ..MeshData::default()
    };
    aero_model::compute_normals(&mut m);
    m
}

/// Builds a 2x2 magenta/black checker texture stand-in while textures load.
pub fn stand_in_checker() -> Vec<u8> {
    vec![
        255, 0, 255, 255, 24, 24, 24, 255,
        24, 24, 24, 255, 255, 0, 255, 255,
    ]
}

/// Builds a placeholder `LoadedAsset::StandIn`.
pub fn stand_in_for(kind: Option<AssetKind>) -> LoadedAsset {
    match kind {
        Some(k) if k.is_model() => LoadedAsset::StandIn {
            kind: "model",
            mesh: Some(Arc::new(stand_in_cube())),
            pixels: None,
        },
        Some(k) if k.is_texture() || k == AssetKind::ProcMaterial => LoadedAsset::StandIn {
            kind: "texture",
            mesh: None,
            pixels: Some(Arc::new(stand_in_checker())),
        },
        Some(k) => LoadedAsset::StandIn { kind: k.as_str(), mesh: None, pixels: None },
        None => LoadedAsset::StandIn {
            kind: "unknown",
            mesh: None,
            pixels: Some(Arc::new(stand_in_checker())),
        },
    }
}

pub(crate) fn primary_hierarchy(parts: &[DrawPart]) -> ClusterHierarchy {
    let mesh = parts.first().map(|p| p.mesh.clone()).unwrap_or_default();
    if mesh.positions.is_empty() || mesh.indices.is_empty() {
        return ClusterHierarchy { mesh, clusters: Vec::new(), levels: 0 };
    }
    aero_model::build_cluster_hierarchy(&mesh)
}
