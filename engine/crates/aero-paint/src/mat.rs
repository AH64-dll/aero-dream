//! Material catalog (56 named materials), parameter structs, and PBR modifier operators.
use crate::noise::{clamp01, lerp, mix3, p_fbm, p_ridged, scale3, smoothstep};

/// All built-in procedural PBR materials.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MatKind {
    Oak, Pine, Planks, Parquet, Bark,
    Granite, Marble, Sandstone, Slate, Cobbles, Pebbles, Gravel, Sand,
    Mud, Dirt, Grass, Moss, Snow, Ice, Lava,
    ClayBrick, OldBrick, Concrete, Plaster, PaintedWall, RoofTiles, FloorTiles, HexagonTiles,
    BrushedSteel, RustyIron, Copper, Gold, PaintedMetal, SheetMetal,
    Plastic, Rubber, Leather, Linen, Wool, Carpet, Cardboard, Asphalt,
    Siding, PaintedPlanks, OldPlanks, Corrugated, WoodPanel, Stripes, Checks, Fur, Feathers, PalmBark, OakBark, Net, ChainLink, Screen,
}

/// Canonical display names.
pub const MAT_NAMES: &[&str] = &[
    "oak", "pine", "planks", "parquet", "bark",
    "granite", "marble", "sandstone", "slate", "cobbles", "pebbles", "gravel", "sand",
    "mud", "dirt", "grass", "moss", "snow", "ice", "lava",
    "clay brick", "old brick", "concrete", "plaster", "painted wall",
    "roof tiles", "floor tiles", "hexagon tiles",
    "brushed steel", "rusty iron", "copper", "gold", "painted metal", "sheet metal",
    "plastic", "rubber", "leather", "linen", "wool", "carpet", "cardboard", "asphalt",
    "siding", "painted planks", "old planks", "corrugated", "wood panel", "stripes", "checks", "fur", "feathers", "palm bark", "oak bark", "net", "chain link", "screen",
];

/// Which way a picture goes on things: with `u` along the longest side, across it, or level on every wall.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lies {
    Along,
    Across,
    Level,
}

impl MatKind {
    pub const ALL: [MatKind; 56] = [
        Self::Oak, Self::Pine, Self::Planks, Self::Parquet, Self::Bark,
        Self::Granite, Self::Marble, Self::Sandstone, Self::Slate, Self::Cobbles,
        Self::Pebbles, Self::Gravel, Self::Sand, Self::Mud, Self::Dirt, Self::Grass,
        Self::Moss, Self::Snow, Self::Ice, Self::Lava, Self::ClayBrick, Self::OldBrick,
        Self::Concrete, Self::Plaster, Self::PaintedWall, Self::RoofTiles,
        Self::FloorTiles, Self::HexagonTiles, Self::BrushedSteel, Self::RustyIron,
        Self::Copper, Self::Gold, Self::PaintedMetal, Self::SheetMetal, Self::Plastic,
        Self::Rubber, Self::Leather, Self::Linen, Self::Wool, Self::Carpet,
        Self::Cardboard, Self::Asphalt, Self::Siding, Self::PaintedPlanks, Self::OldPlanks,
        Self::Corrugated, Self::WoodPanel, Self::Stripes, Self::Checks, Self::Fur,
        Self::Feathers, Self::PalmBark, Self::OakBark, Self::Net, Self::ChainLink, Self::Screen,
    ];

    pub fn canonical_name(self) -> &'static str {
        MAT_NAMES[self as usize]
    }

    pub fn from_name(raw: &str) -> Option<Self> {
        let key = raw.trim().to_ascii_lowercase().replace(['-', '_'], " ");
        let key = key.split_whitespace().collect::<Vec<_>>().join(" ");
        match key.as_str() {
            "oak" | "wood" => Some(Self::Oak),
            "pine" => Some(Self::Pine),
            "planks" | "wood planks" => Some(Self::Planks),
            "parquet" => Some(Self::Parquet),
            "bark" | "tree bark" => Some(Self::Bark),
            "granite" | "stone" => Some(Self::Granite),
            "marble" => Some(Self::Marble),
            "sandstone" => Some(Self::Sandstone),
            "slate" => Some(Self::Slate),
            "cobbles" | "cobblestone" => Some(Self::Cobbles),
            "pebbles" => Some(Self::Pebbles),
            "gravel" => Some(Self::Gravel),
            "sand" => Some(Self::Sand),
            "mud" => Some(Self::Mud),
            "dirt" | "soil" => Some(Self::Dirt),
            "grass" => Some(Self::Grass),
            "moss" => Some(Self::Moss),
            "snow" => Some(Self::Snow),
            "ice" => Some(Self::Ice),
            "lava" | "magma" => Some(Self::Lava),
            "clay brick" | "brick" => Some(Self::ClayBrick),
            "old brick" | "worn brick" => Some(Self::OldBrick),
            "concrete" => Some(Self::Concrete),
            "plaster" | "stucco" => Some(Self::Plaster),
            "painted wall" | "wall" => Some(Self::PaintedWall),
            "roof tiles" | "roof" | "shingles" => Some(Self::RoofTiles),
            "floor tiles" | "tiles" | "tile" | "ceramic" => Some(Self::FloorTiles),
            "hexagon tiles" | "hex tiles" | "hex" => Some(Self::HexagonTiles),
            "brushed steel" | "steel" | "metal" => Some(Self::BrushedSteel),
            "rusty iron" | "rust" | "iron" => Some(Self::RustyIron),
            "copper" => Some(Self::Copper),
            "gold" => Some(Self::Gold),
            "painted metal" | "chipped metal" => Some(Self::PaintedMetal),
            "sheet metal" | "riveted metal" | "rivets" => Some(Self::SheetMetal),
            "plastic" => Some(Self::Plastic),
            "rubber" => Some(Self::Rubber),
            "leather" => Some(Self::Leather),
            "linen" | "fabric" | "cloth" => Some(Self::Linen),
            "wool" => Some(Self::Wool),
            "carpet" => Some(Self::Carpet),
            "cardboard" => Some(Self::Cardboard),
            "asphalt" | "road" => Some(Self::Asphalt),
            "siding" | "clapboard" => Some(Self::Siding),
            "painted planks" | "painted boards" => Some(Self::PaintedPlanks),
            "old planks" | "weathered planks" | "driftwood" => Some(Self::OldPlanks),
            "corrugated" | "tin roof" | "tin" => Some(Self::Corrugated),
            "wood panel" | "wood veneer" => Some(Self::WoodPanel),
            "stripes" | "striped cloth" => Some(Self::Stripes),
            "checks" | "gingham" | "checked cloth" => Some(Self::Checks),
            "fur" => Some(Self::Fur),
            "feathers" => Some(Self::Feathers),
            "palm bark" => Some(Self::PalmBark),
            "oak bark" => Some(Self::OakBark),
            "net" | "netting" | "fishing net" | "mesh" => Some(Self::Net),
            "chain link" | "wire fence" | "wire" => Some(Self::ChainLink),
            "screen" | "fly screen" | "grille" => Some(Self::Screen),
            _ => None,
        }
    }

    /// How many metres one picture of it covers, along `u` and `v`.
    pub fn metres(self) -> [f32; 2] {
        match self {
            Self::Planks | Self::OldPlanks | Self::PaintedPlanks => [2.4, 0.9],
            Self::Siding => [2.4, 1.2],
            Self::Corrugated => [2.4, 0.9],
            Self::WoodPanel | Self::Parquet => [1.6, 0.8],
            Self::ClayBrick | Self::OldBrick => [1.0, 1.0],
            Self::FloorTiles | Self::HexagonTiles | Self::RoofTiles | Self::Pebbles | Self::Cobbles => [1.2, 1.2],
            Self::Bark | Self::OakBark | Self::PalmBark => [1.2, 1.2],
            Self::Stripes | Self::Checks => [0.6, 0.6],
            Self::Fur | Self::Feathers | Self::Net => [0.4, 0.4],
            Self::ChainLink => [0.6, 0.6],
            Self::Screen => [0.12, 0.12],
            Self::Linen | Self::Wool | Self::Carpet | Self::Leather | Self::Rubber | Self::Plastic | Self::Cardboard => [0.5, 0.5],
            _ => [1.5, 1.5],
        }
    }

    /// Whether one can see through between its threads. What has no height is a hole then.
    pub fn has_holes(self) -> bool {
        matches!(self, Self::Net | Self::ChainLink | Self::Screen)
    }

    /// How its pictures lie on a surface.
    pub fn lies(self) -> Lies {
        match self {
            Self::Siding | Self::ClayBrick | Self::OldBrick | Self::RoofTiles | Self::FloorTiles | Self::HexagonTiles => Lies::Level,
            Self::Oak | Self::Pine | Self::Bark | Self::PalmBark | Self::OakBark => Lies::Across,
            _ => Lies::Along,
        }
    }

    /// Evaluate a single surface texel at seamless UV `(u, v)` in `[0, 1)`.
    pub fn sample(self, u: f32, v: f32, p: &MaterialParams) -> Sample {
        let mut s = match self {
            Self::Oak | Self::Pine | Self::Planks | Self::Parquet | Self::Bark
            | Self::Sandstone
            | Self::Cobbles | Self::Pebbles | Self::Gravel | Self::Sand => {
                crate::mat_wood_stone::eval(self, u, v, p)
            }
            Self::Lava
            | Self::ClayBrick | Self::OldBrick | Self::Plaster | Self::PaintedWall
            | Self::RoofTiles | Self::FloorTiles | Self::HexagonTiles | Self::Asphalt => {
                crate::mat_ground_arch::eval(self, u, v, p)
            }
            Self::Siding | Self::PaintedPlanks | Self::OldPlanks | Self::Corrugated | Self::WoodPanel | Self::Stripes
            | Self::Checks | Self::Fur | Self::Feathers | Self::PalmBark | Self::OakBark
            | Self::Net | Self::ChainLink | Self::Screen => crate::mat_cloth::eval(self, u, v, p),
            Self::Mud | Self::Dirt | Self::Snow | Self::Concrete | Self::Wool | Self::Carpet
            | Self::Grass | Self::Moss | Self::Granite | Self::Marble | Self::Slate | Self::Ice => crate::mat_natural::eval(self, u, v, p),
            _ => crate::mat_metal_soft::eval(self, u, v, p),
        };
        if p.wear > 0.0 && !self.has_holes() {
            apply_wear(&mut s, u, v, p.wear, p.seed);
        }
        // Those of cloth and boards know what of them has the colour.
        if let Some(tint) = p.tint.filter(|_| (self as usize) < Self::Siding as usize) {
            s.albedo = [s.albedo[0] * tint[0], s.albedo[1] * tint[1], s.albedo[2] * tint[2]];
        }
        if let Some(r) = p.rough_override {
            s.rough = clamp01(r);
        }
        if let Some(m) = p.metal_override {
            s.metal = clamp01(m);
        }
        s.height = clamp01(s.height);
        s.rough = s.rough.clamp(0.04, 1.0);
        s.metal = clamp01(s.metal);
        s
    }
}

/// Linear PBR surface evaluation at one UV texel.
#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub albedo: [f32; 3],
    pub height: f32,
    pub rough: f32,
    pub metal: f32,
    pub emit: f32,
}

impl Sample {
    pub fn mix(a: Sample, b: Sample, t: f32) -> Self {
        let t = clamp01(t);
        Self {
            albedo: mix3(a.albedo, b.albedo, t),
            height: lerp(a.height, b.height, t),
            rough: lerp(a.rough, b.rough, t),
            metal: lerp(a.metal, b.metal, t),
            emit: lerp(a.emit, b.emit, t),
        }
    }
}

/// User-tunable material parameters parsed from the recipe DSL.
#[derive(Clone, Copy, Debug)]
pub struct MaterialParams {
    pub seed: u32,
    pub scale: i32,
    pub planks: i32,
    pub rows: i32,
    pub cols: i32,
    pub wear: f32,
    pub chips: f32,
    pub rust: f32,
    pub rivets: f32,
    pub age: f32,
    pub tint: Option<[f32; 3]>,
    /// The other colour of a pattern.
    pub tint2: Option<[f32; 3]>,
    pub rough_override: Option<f32>,
    pub metal_override: Option<f32>,
    pub normal_strength: f32,
}

impl Default for MaterialParams {
    fn default() -> Self {
        Self {
            seed: 1,
            scale: 1,
            planks: 0,
            rows: 0,
            cols: 0,
            wear: 0.0,
            chips: 0.3,
            rust: 0.45,
            rivets: 1.0,
            age: 0.0,
            tint: None,
            tint2: None,
            rough_override: None,
            metal_override: None,
            normal_strength: 1.0,
        }
    }
}

/// Default normal slope amplification tailored per material family (1.0 = neutral).
pub fn default_normal_scale(kind: MatKind) -> f32 {
    match kind {
        MatKind::Bark | MatKind::Cobbles | MatKind::Pebbles | MatKind::RoofTiles => 3.8,
        MatKind::ClayBrick | MatKind::OldBrick | MatKind::Sandstone => 3.3,
        MatKind::Gravel | MatKind::Mud | MatKind::Dirt | MatKind::Grass | MatKind::Slate | MatKind::Lava => 2.8,
        MatKind::Moss | MatKind::Planks | MatKind::Parquet | MatKind::SheetMetal => 2.5,
        MatKind::PaintedMetal | MatKind::HexagonTiles | MatKind::FloorTiles | MatKind::Asphalt => 2.0,
        MatKind::RustyIron | MatKind::Leather | MatKind::Carpet => 1.8,
        MatKind::Oak | MatKind::Pine | MatKind::Plaster | MatKind::Snow | MatKind::Concrete => 1.5,
        MatKind::Linen | MatKind::Wool | MatKind::Cardboard => 1.3,
        MatKind::Sand | MatKind::Ice | MatKind::Rubber => 1.5,
        MatKind::Granite => 0.7,
        MatKind::BrushedSteel | MatKind::Copper | MatKind::Gold | MatKind::PaintedWall => 0.7,
        MatKind::Marble | MatKind::Plastic => 0.4,
        MatKind::OakBark => 4.2,
        MatKind::Siding | MatKind::Corrugated => 3.4,
        MatKind::PaintedPlanks | MatKind::OldPlanks | MatKind::PalmBark | MatKind::Feathers => 2.4,
        MatKind::Fur | MatKind::Net | MatKind::ChainLink | MatKind::Screen => 1.8,
        MatKind::Stripes | MatKind::Checks | MatKind::WoodPanel => 0.8,
    }
}

pub fn apply_wear(s: &mut Sample, u: f32, v: f32, amount: f32, seed: u32) {
    let a = clamp01(amount);
    if a <= 0.001 {
        return;
    }
    let scuff = p_fbm(u, v, 8, 8, 3, seed.wrapping_add(701));
    let scratch = p_ridged(u * 2.0, v * 0.5, 16, 4, 2, seed.wrapping_add(907));
    let mask = smoothstep(0.42, 0.85, scuff * 0.72 + scratch * 0.45) * a;
    if s.metal > 0.5 {
        // Scratched raw metal gets brighter edges and rougher matte streaks.
        s.albedo = mix3(s.albedo, scale3(s.albedo, 1.18), mask * 0.5);
        s.rough = clamp01(s.rough + mask * 0.25);
        s.height -= mask * 0.06;
    } else {
        // Scuffed dielectrics desaturate lightly and lose gloss.
        let lum = s.albedo[0] * 0.3 + s.albedo[1] * 0.59 + s.albedo[2] * 0.11;
        let dust = [lum * 1.05 + 0.06, lum * 1.0 + 0.05, lum * 0.92 + 0.04];
        s.albedo = mix3(s.albedo, dust, mask * 0.55);
        s.rough = clamp01(lerp(s.rough, 0.88, mask * 0.65));
        s.height -= mask * 0.08;
    }
}

pub fn apply_wet(s: &mut Sample, u: f32, v: f32, amount: f32, seed: u32) {
    let a = clamp01(amount);
    let puddle_n = p_fbm(u, v, 3, 3, 3, seed.wrapping_add(1301));
    let damp = clamp01(a * 0.85 + smoothstep(0.72 - a * 0.45, 0.85 - a * 0.35, puddle_n) * a);
    let pool = smoothstep(0.78 - a * 0.35, 0.84 - a * 0.35, puddle_n) * smoothstep(0.55, 0.3, s.height) * a;
    // Wet porous surfaces darken strongly (total internal reflection) and drop roughness.
    let darken = 1.0 - damp * (1.0 - s.metal * 0.85) * 0.48;
    s.albedo = scale3(s.albedo, darken);
    s.rough = lerp(s.rough, 0.14, damp * 0.72);
    s.rough = lerp(s.rough, 0.045, pool);
    s.height = lerp(s.height, 0.42, pool * 0.75);
}

pub fn apply_dirt(s: &mut Sample, u: f32, v: f32, amount: f32, seed: u32) {
    let a = clamp01(amount);
    let n = p_fbm(u, v, 6, 6, 3, seed.wrapping_add(1501));
    let crevice = smoothstep(0.62, 0.12, s.height);
    let m = clamp01((crevice * 0.75 + n * 0.55) * a * 1.25);
    let soil = mix3([0.075, 0.052, 0.032], [0.14, 0.10, 0.062], n);
    s.albedo = mix3(s.albedo, soil, m);
    s.rough = lerp(s.rough, 0.91, m);
    s.metal = lerp(s.metal, 0.0, m);
}

pub fn apply_moss(s: &mut Sample, u: f32, v: f32, amount: f32, seed: u32) {
    let a = clamp01(amount);
    let n = p_fbm(u, v, 5, 5, 4, seed.wrapping_add(1709));
    let fine = p_fbm(u, v, 24, 24, 2, seed.wrapping_add(1733));
    let crevice = smoothstep(0.68, 0.18, s.height);
    let m = smoothstep(0.66 - a * 0.52, 0.78 - a * 0.48, n * 0.7 + crevice * 0.45);
    let col = mix3([0.042, 0.078, 0.022], [0.115, 0.175, 0.038], fine);
    s.albedo = mix3(s.albedo, col, m * a.sqrt());
    s.rough = lerp(s.rough, 0.92, m * a.sqrt());
    s.metal = lerp(s.metal, 0.0, m * a.sqrt());
    s.height += m * fine * 0.12 * a;
}

pub fn apply_snow(s: &mut Sample, u: f32, v: f32, amount: f32, seed: u32) {
    let a = clamp01(amount);
    let n = p_fbm(u, v, 4, 4, 3, seed.wrapping_add(1901));
    let m = smoothstep(0.75 - a * 0.72, 0.92 - a * 0.68, s.height * 0.65 + n * 0.45);
    let snow_col = mix3([0.76, 0.80, 0.86], [0.88, 0.90, 0.93], n);
    s.albedo = mix3(s.albedo, snow_col, m);
    s.rough = lerp(s.rough, 0.72, m);
    s.metal = lerp(s.metal, 0.0, m);
    s.height = lerp(s.height, 0.88 + n * 0.1, m * 0.7);
}

pub fn apply_rust(s: &mut Sample, u: f32, v: f32, amount: f32, seed: u32) {
    let a = clamp01(amount);
    let n = p_fbm(u, v, 6, 6, 4, seed.wrapping_add(2111));
    let pit = p_fbm(u, v, 20, 20, 2, seed.wrapping_add(2137));
    let m = smoothstep(0.72 - a * 0.58, 0.84 - a * 0.52, n * 0.78 + (1.0 - s.height) * 0.35);
    let col = mix3([0.16, 0.055, 0.018], [0.34, 0.115, 0.032], pit);
    s.albedo = mix3(s.albedo, col, m);
    s.rough = lerp(s.rough, 0.84 + pit * 0.12, m);
    s.metal = lerp(s.metal, 0.04, m);
    s.height -= m * (0.08 + pit * 0.14);
}
