//! Biome-tuned ground look palettes, texture tint multipliers, and whole-ground material encoding.
use crate::data::{MaterialData, GROUND};
use crate::ground::LAYERS;
use aero_math::{Vec2, Vec3, Vec4};

/// The looks in the order that `GroundSquare::looks` has them. An entity called `ground-NAME` with a material
/// replaces one.
pub const LOOKS: [(&str, Vec3, f32); LAYERS] = [
    ("grass", Vec3::new(0.068, 0.118, 0.028), 0.92),
    ("dirt", Vec3::new(0.165, 0.112, 0.068), 0.95),
    ("rock", Vec3::new(0.195, 0.185, 0.172), 0.84),
    ("sand", Vec3::new(0.460, 0.365, 0.225), 0.93),
    ("snow", Vec3::new(0.760, 0.825, 0.925), 0.56),
    ("mud", Vec3::new(0.080, 0.056, 0.036), 0.56),
    ("road", Vec3::new(0.125, 0.115, 0.105), 0.85),
    ("river", Vec3::new(0.105, 0.098, 0.085), 0.50),
];

/// Biome-tuned albedo/roughness palette matching `TerrainKind` (0 hills, 1 mountains, 2 islands,
/// 3 canyon, 4 dunes, 5 flat).
pub fn looks_for(kind: u32) -> [(&'static str, Vec3, f32); LAYERS] {
    match kind {
        1 => [
            ("grass", Vec3::new(0.052, 0.096, 0.024), 0.93),
            ("dirt", Vec3::new(0.132, 0.106, 0.082), 0.94),
            ("rock", Vec3::new(0.138, 0.145, 0.158), 0.80),
            ("sand", Vec3::new(0.300, 0.275, 0.228), 0.92),
            ("snow", Vec3::new(0.765, 0.835, 0.935), 0.54),
            ("mud", Vec3::new(0.070, 0.058, 0.045), 0.58),
            ("road", Vec3::new(0.120, 0.112, 0.104), 0.86),
            ("river", Vec3::new(0.090, 0.092, 0.095), 0.46),
        ],
        2 => [
            ("grass", Vec3::new(0.054, 0.124, 0.026), 0.90),
            ("dirt", Vec3::new(0.140, 0.100, 0.062), 0.94),
            ("rock", Vec3::new(0.125, 0.122, 0.120), 0.80),
            ("sand", Vec3::new(0.495, 0.405, 0.260), 0.92),
            ("snow", Vec3::new(0.760, 0.825, 0.925), 0.56),
            ("mud", Vec3::new(0.115, 0.092, 0.065), 0.56),
            ("road", Vec3::new(0.125, 0.115, 0.105), 0.85),
            ("river", Vec3::new(0.095, 0.105, 0.098), 0.48),
        ],
        3 => [
            ("grass", Vec3::new(0.140, 0.122, 0.055), 0.94),
            ("dirt", Vec3::new(0.320, 0.145, 0.072), 0.95),
            ("rock", Vec3::new(0.245, 0.105, 0.058), 0.84),
            ("sand", Vec3::new(0.455, 0.255, 0.128), 0.93),
            ("snow", Vec3::new(0.680, 0.600, 0.520), 0.78),
            ("mud", Vec3::new(0.145, 0.088, 0.055), 0.58),
            ("road", Vec3::new(0.210, 0.135, 0.095), 0.86),
            ("river", Vec3::new(0.115, 0.105, 0.095), 0.45),
        ],
        4 => [
            ("grass", Vec3::new(0.455, 0.355, 0.195), 0.94),
            ("dirt", Vec3::new(0.365, 0.268, 0.145), 0.95),
            ("rock", Vec3::new(0.320, 0.240, 0.150), 0.88),
            ("sand", Vec3::new(0.565, 0.425, 0.235), 0.90),
            ("snow", Vec3::new(0.680, 0.580, 0.400), 0.85),
            ("mud", Vec3::new(0.280, 0.205, 0.125), 0.80),
            ("road", Vec3::new(0.320, 0.250, 0.165), 0.88),
            ("river", Vec3::new(0.240, 0.195, 0.140), 0.70),
        ],
        _ => LOOKS,
    }
}

/// Color multiplier tinting default painted PBR ground textures to match the biome `kind`.
pub fn biome_tint(kind: u32, layer: usize) -> Vec3 {
    let base = LOOKS[layer].1;
    let target = looks_for(kind)[layer].1;
    if kind == 0 || kind == 5 {
        return Vec3::ONE;
    }
    Vec3::new(
        (target.x / base.x.max(0.01)).clamp(0.35, 3.2),
        (target.y / base.y.max(0.01)).clamp(0.35, 3.2),
        (target.z / base.z.max(0.01)).clamp(0.35, 3.2),
    )
}

/// Encodes `(kind, max_height)` and canopy map info so `ground.glsl` blends crisp biomes and far tree shadows.
pub(crate) fn whole_material_with_params(
    first_look: u32,
    kind: u32,
    max_height: f32,
    canopy: crate::plant_canopy::CanopyInfo,
) -> MaterialData {
    MaterialData {
        color: Vec4::new(max_height.max(1.0), kind as f32, canopy.origin_x, canopy.origin_z),
        images: [canopy.tex, 0, 0, 0],
        roughness: 1.0,
        repeat: Vec2::new(canopy.inv_span, if canopy.tex != 0 { 1.0 } else { 0.0 }),
        flags: GROUND,
        pad: first_look,
        ..Default::default()
    }
}
