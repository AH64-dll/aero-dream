//! Common error type and plain data structures for models, materials, skins, animations, and meshes.
use aero_math::{Affine, Mat4, Quat, Vec2, Vec3, Vec4};
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelError {
    pub message: String,
}

impl ModelError {
    pub fn new(message: impl Into<String>) -> Self {
        Self { message: message.into() }
    }
}

impl fmt::Display for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ModelError {}

pub type Result<T> = std::result::Result<T, ModelError>;

/// Triangle mesh data in engine conventions (Y up, -Z forward, right-handed).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeshData {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub tangents: Vec<Vec4>,
    pub uv0: Vec<Vec2>,
    pub uv1: Vec<Vec2>,
    pub colors: Vec<Vec4>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<Vec4>,
    pub indices: Vec<u32>,
}

/// Morph target attribute deltas matching a primitive's vertex count.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MorphTarget {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub tangents: Vec<Vec3>,
}

/// Draw topology for a mesh primitive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrimitiveMode {
    Points,
    Lines,
    Triangles,
}

/// One drawable geometry slice inside a mesh.
#[derive(Clone, Debug, PartialEq)]
pub struct Primitive {
    pub mode: PrimitiveMode,
    pub material: Option<usize>,
    pub mesh: MeshData,
    pub morph_targets: Vec<MorphTarget>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mesh {
    pub name: String,
    pub primitives: Vec<Primitive>,
    pub morph_weights: Vec<f32>,
}

/// `KHR_texture_transform` affine UV mapping applied before sampling.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextureTransform {
    pub offset: Vec2,
    pub rotation: f32,
    pub scale: Vec2,
    pub tex_coord: Option<u32>,
}

impl Default for TextureTransform {
    fn default() -> Self {
        Self { offset: Vec2::ZERO, rotation: 0.0, scale: Vec2::ONE, tex_coord: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextureInfo {
    pub texture: usize,
    pub tex_coord: u32,
    pub scale: f32,
    pub transform: TextureTransform,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlphaMode {
    Opaque,
    Mask,
    Blend,
}

/// Physically based material with common glTF 2.0 extensions.
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub name: String,
    pub base_color: Vec4,
    pub base_color_tex: Option<TextureInfo>,
    pub metallic: f32,
    pub roughness: f32,
    pub metallic_roughness_tex: Option<TextureInfo>,
    pub normal_tex: Option<TextureInfo>,
    pub occlusion_tex: Option<TextureInfo>,
    pub emissive: Vec3,
    pub emissive_strength: f32,
    pub emissive_tex: Option<TextureInfo>,
    pub alpha_mode: AlphaMode,
    pub alpha_cutoff: f32,
    pub double_sided: bool,
    pub unlit: bool,
    pub transmission: f32,
    pub transmission_tex: Option<TextureInfo>,
    pub clearcoat: f32,
    pub clearcoat_tex: Option<TextureInfo>,
    pub clearcoat_roughness: f32,
    pub clearcoat_roughness_tex: Option<TextureInfo>,
    pub clearcoat_normal_tex: Option<TextureInfo>,
    pub ior: f32,
    pub specular_factor: f32,
    pub specular_color: Vec3,
    pub sheen_color: Vec3,
    pub sheen_roughness: f32,
    pub volume_thickness: f32,
    pub volume_attenuation: Vec3,
    /// How much light goes in and comes out elsewhere, 0 to 1.
    pub waxy: f32,
    /// How far the wind moves it, if it is leaves. 1 is as usual.
    pub sway: f32,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            name: String::new(),
            base_color: Vec4::ONE,
            base_color_tex: None,
            metallic: 1.0,
            roughness: 1.0,
            metallic_roughness_tex: None,
            normal_tex: None,
            occlusion_tex: None,
            emissive: Vec3::ZERO,
            emissive_strength: 1.0,
            emissive_tex: None,
            alpha_mode: AlphaMode::Opaque,
            alpha_cutoff: 0.5,
            double_sided: false,
            unlit: false,
            transmission: 0.0,
            transmission_tex: None,
            clearcoat: 0.0,
            clearcoat_tex: None,
            clearcoat_roughness: 0.0,
            clearcoat_roughness_tex: None,
            clearcoat_normal_tex: None,
            ior: 1.5,
            specular_factor: 1.0,
            specular_color: Vec3::ONE,
            sheen_color: Vec3::ZERO,
            sheen_roughness: 0.0,
            volume_thickness: 0.0,
            volume_attenuation: Vec3::ONE,
            waxy: 0.0,
            sway: 0.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImageSource {
    External(String),
    Embedded { mime_type: String, bytes: Vec<u8> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageData {
    pub name: String,
    pub source: ImageSource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sampler {
    pub mag_filter: Option<u32>,
    pub min_filter: Option<u32>,
    pub wrap_s: u32,
    pub wrap_t: u32,
}

impl Default for Sampler {
    fn default() -> Self {
        Self { mag_filter: None, min_filter: None, wrap_s: 10497, wrap_t: 10497 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureRef {
    pub source: Option<usize>,
    pub sampler: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Skin {
    pub name: String,
    pub skeleton: Option<usize>,
    pub joints: Vec<usize>,
    pub inverse_bind_matrices: Vec<Mat4>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimPath {
    Translation,
    Rotation,
    Scale,
    Weights,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimInterp {
    Linear,
    Step,
    CubicSpline,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AnimValues {
    Vec3(Vec<Vec3>),
    Quat(Vec<Quat>),
    Scalars(Vec<f32>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct AnimChannel {
    pub target_node: usize,
    pub path: AnimPath,
    pub interp: AnimInterp,
    pub times: Vec<f32>,
    pub values: AnimValues,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Animation {
    pub name: String,
    pub channels: Vec<AnimChannel>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CameraKind {
    Perspective { yfov: f32, aspect: Option<f32>, znear: f32, zfar: Option<f32> },
    Orthographic { xmag: f32, ymag: f32, znear: f32, zfar: f32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Camera {
    pub name: String,
    pub kind: CameraKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LightKind {
    Directional,
    Point { range: Option<f32> },
    Spot { range: Option<f32>, inner_angle: f32, outer_angle: f32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Light {
    pub name: String,
    pub color: Vec3,
    pub intensity: f32,
    pub kind: LightKind,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub name: String,
    pub transform: Affine,
    pub raw_matrix: Option<Mat4>,
    pub children: Vec<usize>,
    pub mesh: Option<usize>,
    pub skin: Option<usize>,
    pub camera: Option<usize>,
    pub light: Option<usize>,
    /// Per-instance transforms from `EXT_mesh_gpu_instancing` (empty if not instanced).
    pub instances: Vec<Affine>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneDef {
    pub name: String,
    pub roots: Vec<usize>,
}

/// Complete imported asset scene.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model {
    pub default_scene: Option<usize>,
    pub scenes: Vec<SceneDef>,
    pub nodes: Vec<Node>,
    pub meshes: Vec<Mesh>,
    pub materials: Vec<Material>,
    pub textures: Vec<TextureRef>,
    pub samplers: Vec<Sampler>,
    pub images: Vec<ImageData>,
    pub skins: Vec<Skin>,
    pub animations: Vec<Animation>,
    pub cameras: Vec<Camera>,
    pub lights: Vec<Light>,
}
