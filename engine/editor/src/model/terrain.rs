//! Terrain brush state and exact `ground` command builders matching `crates/aero-terrain`.

use crate::model::math::Vec3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerrainTool {
    Raise,
    Lower,
    Flatten,
    Smooth,
    Paint,
    Road,
    River,
    Plant,
    Clear,
}

impl TerrainTool {
    pub const ALL: [Self; 9] = [
        Self::Raise,
        Self::Lower,
        Self::Flatten,
        Self::Smooth,
        Self::Paint,
        Self::Road,
        Self::River,
        Self::Plant,
        Self::Clear,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Raise => "Raise",
            Self::Lower => "Lower",
            Self::Flatten => "Flat",
            Self::Smooth => "Smooth",
            Self::Paint => "Paint",
            Self::Road => "Road",
            Self::River => "River",
            Self::Plant => "Plant",
            Self::Clear => "Clear",
        }
    }

    pub fn is_path(self) -> bool {
        matches!(self, Self::Road | Self::River)
    }
}

/// Exact material names accepted by `ground paint MATERIAL X,Z RADIUS`.
pub const TERRAIN_MATERIALS: [(&str, u32); 8] = [
    ("grass", 0x4C7B3B),
    ("dirt", 0x7A573B),
    ("rock", 0x7A7C82),
    ("sand", 0xC8B07B),
    ("snow", 0xDCE3EB),
    ("mud", 0x564334),
    ("road", 0x62605A),
    ("river", 0x3D6A8A),
];

/// Exact plant names accepted by `ground plant KIND X,Z RADIUS`.
pub const TERRAIN_PLANTS: [&str; 8] = [
    "pine", "oak", "birch", "bush", "stone", "boulder", "flower", "grass",
];

#[derive(Clone, Debug)]
pub struct TerrainBrush {
    pub active: bool,
    pub tool: TerrainTool,
    pub radius: f32,
    pub strength: f32,
    pub path_width: f32,
    pub material_idx: usize,
    pub plant_idx: usize,
    pub flatten_height: Option<f32>,
    /// World points queued for `Road` or `River` spline commit.
    pub path_points: Vec<Vec3>,
    /// Last sampled ground hit under cursor `(x, y, z)`.
    pub hover_hit: Option<Vec3>,
    pub hover_info: String,
    /// Number of `earth` entities emitted during the current mouse stroke.
    pub stroke_dabs: usize,
    pub stroke_active: bool,
    pub last_dab_xz: Option<[f32; 2]>,
    pub last_query_xz: Option<[f32; 2]>,
}

impl Default for TerrainBrush {
    fn default() -> Self {
        Self {
            active: false,
            tool: TerrainTool::Raise,
            radius: 8.0,
            strength: 1.2,
            path_width: 4.5,
            material_idx: 0,
            plant_idx: 0,
            flatten_height: None,
            path_points: Vec::new(),
            hover_hit: None,
            hover_info: String::new(),
            stroke_dabs: 0,
            stroke_active: false,
            last_dab_xz: None,
            last_query_xz: None,
        }
    }
}

impl TerrainBrush {
    pub fn material_name(&self) -> &'static str {
        TERRAIN_MATERIALS.get(self.material_idx).map(|m| m.0).unwrap_or("grass")
    }

    pub fn plant_name(&self) -> &'static str {
        TERRAIN_PLANTS.get(self.plant_idx).copied().unwrap_or("pine")
    }

    /// Formats one dab command at `(x, z)` for continuous brush tools.
    pub fn cmd_dab(&self, x: f32, z: f32, fallback_y: f32) -> Option<String> {
        let r = self.radius.clamp(0.5, 120.0);
        let amt = self.strength.clamp(0.05, 40.0);
        Some(match self.tool {
            TerrainTool::Raise => format!("ground raise {x:.2},{z:.2} {r:.2} {amt:.2}"),
            TerrainTool::Lower => format!("ground raise {x:.2},{z:.2} {r:.2} -{amt:.2}"),
            TerrainTool::Flatten => {
                let h = self.flatten_height.unwrap_or(fallback_y);
                format!("ground flatten {x:.2},{z:.2} {r:.2} {h:.2}")
            }
            TerrainTool::Smooth => format!("ground smooth {x:.2},{z:.2} {r:.2}"),
            TerrainTool::Paint => format!("ground paint {} {x:.2},{z:.2} {r:.2}", self.material_name()),
            TerrainTool::Plant => format!("ground plant {} {x:.2},{z:.2} {r:.2}", self.plant_name()),
            TerrainTool::Clear => format!("ground clear {x:.2},{z:.2} {r:.2}"),
            TerrainTool::Road | TerrainTool::River => return None,
        })
    }

    /// Formats a `ground road` or `ground river` command from queued spline points.
    pub fn cmd_path(&self) -> Option<String> {
        if !self.tool.is_path() || self.path_points.len() < 2 {
            return None;
        }
        let sub = if self.tool == TerrainTool::Road { "road" } else { "river" };
        let pts = self
            .path_points
            .iter()
            .map(|p| format!("{:.2},{:.2}", p.x, p.z))
            .collect::<Vec<_>>()
            .join(" ");
        Some(format!("ground {sub} {pts} {:.2}", self.path_width.clamp(0.5, 64.0)))
    }
}

/// Parses `ground at X,Z` reply: `"height 107.35, slope 0.02, snow"`.
pub fn parse_ground_at(reply: &str) -> Option<(f32, f32, String)> {
    let line = reply.lines().find(|l| l.trim_start().starts_with("height "))?.trim();
    let mut parts = line.split(',').map(str::trim);
    let h = parts.next()?.strip_prefix("height ")?.parse::<f32>().ok()?;
    let slope = parts
        .next()
        .and_then(|s| s.strip_prefix("slope "))
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or(0.0);
    let look = parts.next().unwrap_or("").to_string();
    if h.is_finite() { Some((h, slope, look)) } else { None }
}

/// Formats `ground at X,Z` query command.
pub fn cmd_ground_at(x: f32, z: f32) -> String {
    format!("ground at {x:.2},{z:.2}")
}
