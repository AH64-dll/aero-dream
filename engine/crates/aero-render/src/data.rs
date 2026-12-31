//! What the shaders read. Matches `shaders/render/frame.glsl` field by field.
use aero_math::{Mat4, Vec2, Vec3, Vec4};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct MeshData {
    pub vertices: u64,
    pub clusters: u64,
    pub corners: u64,
    pub triangles: u64,
    /// Three numbers of vertices for each triangle that rays hit.
    pub rays: u64,
    /// The vertices of the last frame.
    pub before: u64,
    /// Four bytes for each vertex, or 0.
    pub colors: u64,
    /// Around each cluster if the mesh bends, or 0.
    pub spheres: u64,
    pub whole: Vec4,
    /// How far the triangles for rays may be from the finest ones, in metres.
    pub ray_error: f32,
    pub unit: f32,
    /// The one cluster that stands for all others when they are far, or `NONE_U32`.
    pub top: u32,
    /// 1 if each side shows a picture exactly once, as on a box: then a scale stretches it, unless the material has a real size.
    pub is_sided: u32,
    /// For leaves that were cut out: which triangle each piece is of, and where. Otherwise 0.
    pub cut: u64,
    /// One `Block` for every 64 clusters, or 0.
    pub blocks: u64,
    /// The vertices of a mesh that bends as they are at rest, or 0.
    pub rest: u64,
    /// The vertices that rays find when they hit a mesh that bends, or 0 if they are the same for all.
    pub hits: u64,
}

/// What 64 clusters in a row have in common, so that most of them need no look.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Block {
    pub sphere: Vec4,
    /// Around all spheres that decide how fine the clusters are.
    pub wide: Vec4,
    pub least_own: f32,
    pub most_above: f32,
}

pub type Rows = [Vec4; 3];

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Instance {
    pub rows: Rows,
    pub before: Rows,
    pub mesh: u32,
    pub material: u32,
    pub entity: u32,
    pub size: f32,
    pub flags: u32,
    /// How far the wind moves its leaves. Below 0 for those with the picture of eight kinds.
    pub sway: f32,
}

/// Of an instance: it never moves by itself, so marks in the world are on it.
pub const STILL: u32 = 1;
/// Carry the explicit model profile in bits 8..15 of both the material and the instance.
pub const PROFILE: u32 = 0xff00;
/// The profile of falling water. That and the one after it, a net of light, let one see through. Matches frame.glsl.
pub const FALLING: u32 = 9;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MaterialData {
    pub color: Vec4,
    pub shine: Vec3,
    pub glow: f32,
    pub roughness: f32,
    pub metal: f32,
    pub clear: f32,
    pub cutoff: f32,
    pub repeat: Vec2,
    /// Colour, normal, surface and shine.
    pub images: [u32; 4],
    pub flags: u32,
    pub pad: u32,
    pub coat: f32,
    pub coat_rough: f32,
    pub fuzz: f32,
    pub waxy: f32,
    /// See `Instance::sway`.
    pub sway: f32,
}

impl MaterialData {
    /// Whether the passes that light it must look at more than its colour, normal and roughness.
    pub fn is_rich(&self) -> bool {
        self.coat > 0.0 || self.fuzz > 0.0 || self.waxy > 0.0
    }
}

/// How rough the clear layer of varnish is, unless a file says otherwise.
pub const COAT_ROUGH: f32 = 0.07;

/// A floor without a material of its own shows metres.
pub const GRID: u32 = 1;
/// Its images have a real size: a metre of them is a metre of the thing, however it is stretched.
pub const METRIC: u32 = 16;
/// Where the alpha of a corner's colour is 0, that colour is all there is: no material, no image.
pub const RAW: u32 = 32;
/// Parts of it are missing.
pub const HOLES: u32 = 2;
/// Some light goes through.
pub const THIN: u32 = 4;
/// Eight looks side by side, from the one with the number `pad`.
pub const GROUND: u32 = 8;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct LightData {
    pub position: Vec3,
    pub reach: f32,
    pub color: Vec3,
    pub size: f32,
    pub forward: Vec3,
    pub cone: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Chunk {
    pub instance: u32,
    pub first: u32,
    pub count: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ViewData {
    pub matrix: Mat4,
    pub before: Mat4,
    pub planes: [Vec4; 5],
    pub eye: Vec3,
    pub hides: u32,
    pub detail: f32,
    pub is_flat: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameData {
    pub matrix: Mat4,
    pub inverse_matrix: Mat4,
    pub steady: Mat4,
    pub steady_before: Mat4,
    pub eye: Vec3,
    pub near: f32,
    pub sun: Vec3,
    pub sun_size: f32,
    pub sun_color: Vec3,
    pub sky_light: f32,
    pub fog_color: Vec3,
    pub fog: f32,
    pub size: Vec2,
    pub output_size: Vec2,
    pub jitter: Vec2,
    pub jitter_before: Vec2,
    pub time: f32,
    pub exposure: f32,
    pub clouds: f32,
    pub number: u32,
    pub light_count: u32,
    pub chunk_count: u32,
    pub flags: u32,
    pub most_clusters: u32,
    pub cascades: [Vec4; 4],
    pub meshes: u64,
    pub instances: u64,
    pub materials: u64,
    pub lights: u64,
    pub chunks: u64,
    pub views: u64,
    pub images: Images,
    pub look: LookData,
    pub meter: u64,
    /// The structure that rays run through, or 0.
    pub rays: u64,
    pub cells: u64,
    pub probes: u64,
    pub spans: u64,
    pub wanted: u64,
    pub known: u64,
    /// What gathering rays want to know, see known.glsl.
    pub asks: u64,
    pub most_asks: u32,
    /// Random numbers for land.
    pub dice: u32,
    pub traced: TracedImages,
    pub size_before: Vec2,
    /// Boxes of smoke, near ones first.
    pub airs: u64,
    pub air_count: u32,
    pub fog_thins: f32,
    /// GPU-steered texture streaming feedback (one u32 per 8x8 tile), per-tex min_lod and current_mip.
    pub feedback: u64,
    pub min_lods: u64,
    pub current_mips: u64,
    pub feedback_cols: u32,
    pub feedback_rows: u32,
    pub tex_table_len: u32,
    /// The entity whose eyes these are, plus one: its head isn't drawn.
    pub own: u32,
    pub sun_above: Vec3,
    pub water_count: u32,
    /// Towards the sun, also when the moon is what shines, and how much it is night: 0 by day, 1 when the sun is far down.
    pub day_sun: Vec3,
    pub night: f32,
    pub waters: u64,
    /// See weather.rs. 0 when it is dry.
    pub weather: u64,
    pub wind: Vec3,
    /// When this picture is, and when the last one was, for leaves in the wind.
    pub leaf_time: f32,
    pub leaf_time_before: f32,
    /// Where the neck of `own` is drawn, and how high it is at rest.
    pub neck: Vec4,
    /// What is shown instead of the whole picture, or 0. See `Renderer::part`.
    pub part: u32,
    /// How far the ground goes, in metres, or 0 if there is none that ends.
    pub land_ends: f32,
    /// The pixel that somebody wants to know all about, and where that is written to, or 0.
    pub asked: [i32; 2],
    pub told: u64,
    /// Clouds of ice: how much, how torn, and the way that their threads run.
    pub high: Vec4,
    /// How far the wind has moved them, and which ones they are.
    pub high_drift: Vec2,
    /// The game's surfaces, or 0. See surfaces_card.rs.
    pub sheets: u64,
}

/// Images that rays filled, by their numbers.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct TracedImages {
    /// Light of lamps that arrives, and what would arrive without shadows.
    pub lamps: u32,
    pub lamps_whole: u32,
    pub mirror: u32,
    pub fog: u32,
    pub gathered: u32,
    pub gathered_lean: u32,
    pub sun_seen: u32,
    pub cloud_shade: u32,
}

/// Numbers of images in the shaders' tables.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Images {
    pub visible: u32,
    pub depth: u32,
    pub pyramid: u32,
    pub pyramid_mips: u32,
    pub color: u32,
    pub normal: u32,
    pub motion: u32,
    pub light: u32,
    pub history: u32,
    pub sky: u32,
    pub shadows: u32,
    pub bloom: u32,
    pub dark: u32,
    pub glow: u32,
    pub resolved: u32,
    pub cover: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct LookData {
    pub bloom: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub warmth: f32,
    pub vignette: f32,
    pub grain: f32,
    pub fade: f32,
    pub flat_height: f32,
}

pub const FIRST_FRAME: u32 = 1;
/// Some material has a coat, fuzz or wax.
pub const RICH: u32 = 2;
/// Something lets light through.
pub const GLASS: u32 = 4;
/// Only half of the rays.
pub const SPARE: u32 = 8;
/// What earlier frames showed was something else.
pub const FRESH: u32 = 16;

pub fn rows(m: &Mat4) -> Rows {
    let t = m.transpose();
    [t.x, t.y, t.z]
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct FinishPush {
    pub frame: u64,
    pub meter: u64,
    pub to: u32,
    pub seconds: f32,
    /// Of large pixels, or 0.
    pub rows: f32,
    pub colors: f32,
    pub sparkle: f32,
    pub flare: f32,
    pub even: f32,
    /// How much the exposure follows the light in the picture, and how many times as fast as eyes do.
    pub metered: f32,
    pub adapt: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct FogPush {
    pub frame: u64,
    pub to: u32,
    pub from: u32,
    pub size: [u32; 3],
    pub has_before: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct BloomPush {
    image: u32,
    level: u32,
    pub to: u32,
    size: [u32; 2],
    part: f32,
}

impl From<(u32, u32, u32, [u32; 2], f32)> for BloomPush {
    fn from((image, level, to, size, part): (u32, u32, u32, [u32; 2], f32)) -> Self {
        Self { image, level, to, size, part }
    }
}
