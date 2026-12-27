//! Ready-made entity palette matching `aero-shape` presets and `aero-script` components.

use crate::model::commands::{quote_if_needed, safe_entity_name};
use crate::model::math::Vec3;
use crate::model::parse::fmt_vec;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteCategory {
    All,
    Shapes,
    People,
    Furniture,
    World,
    Lights,
    Fx,
    Sounds,
    Creatures,
}

impl PaletteCategory {
    pub const TABS: [Self; 9] = [
        Self::All,
        Self::Shapes,
        Self::People,
        Self::Furniture,
        Self::World,
        Self::Lights,
        Self::Fx,
        Self::Sounds,
        Self::Creatures,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Shapes => "Shapes",
            Self::People => "People",
            Self::Furniture => "Props",
            Self::World => "World",
            Self::Lights => "Lights",
            Self::Fx => "FX",
            Self::Sounds => "Sound",
            Self::Creatures => "AI",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PaletteItem {
    pub id: &'static str,
    pub name: &'static str,
    pub category: PaletteCategory,
    pub hint: &'static str,
    /// Offset added to surface Y so the item rests on what is below.
    pub bottom_y: f32,
    /// Compact icon family key.
    pub icon: &'static str,
}

impl PaletteItem {
    /// Generates an `aero-live` command spawning this item resting on `ground_pos`.
    pub fn spawn_command(&self, ground_pos: Vec3, speech: &str) -> String {
        let base = safe_entity_name(self.id);
        let pos = Vec3::new(ground_pos.x, ground_pos.y + self.bottom_y, ground_pos.z);
        let p = fmt_vec(&pos.to_array());
        match self.id {
            // Primitives / procedural shapes
            "box" => format!("add {base}+ place position={p} model shape=box body"),
            "bevel-box" => format!("add {base}+ place position={p} model shape=\"box 1 1 1 bevel 0.08 mat oak\" body"),
            "sphere" => format!("add {base}+ place position={p} model shape=sphere body shape=2"),
            "capsule" => format!("add {base}+ place position={p} model shape=capsule body shape=3"),
            "cylinder" => format!("add {base}+ place position={p} model shape=cylinder body shape=4"),
            "cone" => format!("add {base}+ place position={p} model shape=cone body"),
            "wedge" => format!("add {base}+ place position={p} model shape=wedge body kind=0"),
            "torus" => format!("add {base}+ place position={p} model shape=\"torus 0.5 0.14 mat brass\""),
            "arch" | "stairs" | "column" | "ramp" | "dome" | "obelisk" => {
                format!("add {base}+ place position={p} model shape={} body kind=0", self.id)
            }

            // People & words
            "person" => {
                let words = if speech.trim().is_empty() { "Hello!" } else { speech.trim() };
                let q = quote_if_needed(words);
                format!("add {base}+ place position={p} model shape=humanoid locomotion walker; add {base}-words+ place parent={base} position=0,2.1,0 label text={q} size=0.18")
            }
            "person-plain" => format!("add {base}+ place position={p} model shape=humanoid locomotion walker"),
            "player-hero" => format!(
                "add {base}+ place position={p} model shape=humanoid locomotion walker controls mover view=1; add {base}-cam+ place parent={base} position=0,1.5,0 camera rank=5"
            ),
            "speech-sign" => {
                let words = if speech.trim().is_empty() { "Watch out!" } else { speech.trim() };
                let q = quote_if_needed(words);
                format!("add {base}+ place position={p} label text={q} size=0.28 color=1,0.96,0.85,1")
            }

            // Lights
            "point-light" => format!("add {base}+ place position={p} light kind=0 color=1,0.88,0.68 power=120 reach=14"),
            "spot-light" => format!("add {base}+ place position={p} light kind=1 color=1,0.95,0.85 power=280 reach=22 angle=0.55"),
            "sun-light" => format!("add {base}+ place rotation=35,-45 light kind=2 color=1,0.96,0.88 power=80"),
            "lamp-post" => format!("add {base}+ place position={p} model shape=lamp body kind=0; add {base}-bulb+ place parent={base} position=0,1.65,0 light kind=0 color=1,0.82,0.52 power=90 reach=12"),
            "lantern-lit" => format!("add {base}+ place position={p} model shape=lantern; add {base}-glow+ place parent={base} position=0,0.35,0 light kind=0 color=1,0.72,0.35 power=55 reach=9"),
            "neon-bar" => format!("add {base}+ place position={p} scale=1.8,0.12,0.12 model shape=box material color=0.25,0.8,1 glow=6"),

            // FX & Water
            "water-pool" => format!("add {base}+ place position={p} water half=6,1.2,6"),
            "smoke-vol" => format!("add {base}+ place position={p} smoke half=3,2,3"),
            "fx-fire" => format!("add {base}+ place position={p} effect kind=fire amount=1.4 size=1.0 color=1,0.55,0.15; add {base}-light+ place parent={base} position=0,0.6,0 light color=1,0.55,0.2 power=80 reach=10; add {base}-sfx+ place parent={base} sound source=fire looping=1 volume=0.7"),
            "fx-smoke" => format!("add {base}+ place position={p} effect kind=smoke amount=1.2 size=1.2"),
            "fx-sparks" => format!("add {base}+ place position={p} effect kind=sparks amount=1.6 size=0.8 color=1,0.78,0.35"),
            "fx-explosion" => format!("add {base}+ place position={p} blast power=8; add {base}-fx+ place parent={base} effect kind=explosion burst=1 size=1.5"),
            "fx-dust" => format!("add {base}+ place position={p} effect kind=dust amount=1.0 size=1.4"),
            "fx-magic" => format!("add {base}+ place position={p} effect kind=magic amount=1.2 size=1.0 color=0.45,0.75,1"),
            "fx-portal" => format!("add {base}+ place position={p} effect kind=portal amount=1.4 size=1.5 color=0.5,0.65,1"),
            "fx-leaves" => format!("add {base}+ place position={p} effect kind=leaves amount=1.0 size=1.0"),
            "fx-rain" => format!("add {base}+ place position={p} effect kind=rain amount=1.5 size=1.0"),
            "fx-snow" => format!("add {base}+ place position={p} effect kind=snow amount=1.5 size=1.0"),
            "mark-crack" => format!("add {base}+ place position={p} mark kind=crack size=1.8"),
            "mark-soot" => format!("add {base}+ place position={p} mark kind=soot size=2.0"),
            "mark-puddle" => format!("add {base}+ place position={p} mark kind=puddle size=2.4"),
            "mark-splat" => format!("add {base}+ place position={p} mark kind=splat size=1.5 color=0.75,0.12,0.12"),

            // Sounds
            "snd-fire" => format!("add {base}+ place position={p} sound source=fire looping=1 volume=0.8 reach=25"),
            "snd-wind" => format!("add {base}+ place position={p} sound source=wind looping=1 volume=0.7 reach=0"),
            "snd-rain" => format!("add {base}+ place position={p} sound source=rain looping=1 volume=0.75 reach=0"),
            "snd-engine" => format!("add {base}+ place position={p} sound source=engine looping=1 volume=0.8 reach=35"),
            "snd-magic" => format!("add {base}+ place position={p} sound source=magic looping=1 volume=0.7 reach=20"),
            "snd-step" => format!("add {base}+ place position={p} sound source=step looping=0 volume=0.9 reach=18"),
            "snd-impact" => format!("add {base}+ place position={p} sound source=impact looping=0 volume=1.0 reach=30"),

            // Creatures / AI
            "ai-chaser" => format!("add {base}+ place position={p} model shape=humanoid locomotion walker goal speed=3.5 eyes ears"),
            "ai-guard" => format!("add {base}+ place position={p} model shape=humanoid locomotion walker eyes range=18 ears goal speed=2.8 mind"),
            "ai-bot" => format!("add {base}+ place position={p} model shape=capsule walker goal speed=4.0 eyes ears"),
            "nav-door" => format!("add {base}+ place position={p} nav_door open=1"),
            "nav-jump" => format!("add {base}+ place position={p} nav_jump enabled=1"),

            // Things that break into what they are made of
            "wall-brick" => format!("add {base}+ place position={p} scale=4,2.6,0.25 model shape=box material look=brick body kind=0 breakable kind=brick strength=3"),
            "wall-concrete" => format!("add {base}+ place position={p} scale=4,2.6,0.25 model shape=box material look=concrete body kind=0 breakable kind=stone strength=3"),
            "wall-planks" => format!("add {base}+ place position={p} scale=4,2.6,0.12 model shape=box material look=planks body kind=0 breakable kind=wood strength=2"),
            "wall-glass" => format!("add {base}+ place position={p} scale=2.4,2.2,0.03 model shape=box material color=0.9,0.97,1 roughness=0.03 clear=1 body kind=0 breakable kind=glass"),

            // Things that move
            "car" => format!("add {base}+ place position={p} model shape=\"ready car\" body density=200 shape=5 car controls mover view=1; add {base}-eye+ place parent={base} position=0,1,6 camera; wheels {base}"),
            "flag" => format!("add {base}-pole+ place position={p} model shape=\"cylinder 0.04 4 mat steel at 0 2 0\" body kind=0; add {base}+ place parent={base}-pole position=0,3.9,0 cloth cols=16 rows=10 spacing=0.12 pin_top=2 material look=\"stripes tint=#c33\""),
            "curtain" => format!("add {base}+ place position={p} cloth cols=14 rows=16 spacing=0.12 material color=0.6,0.12,0.16 fuzz=0.6"),
            "hanging-rope" => format!("add {base}+ place position={p} rope end_offset=0,-2.6,0 segments=16"),
            "fan" => format!("add {base}+ place position={p} model shape=\"cylinder 0.12 0.12 mat steel | box 2.4 0.03 0.2 mat oak | box 0.2 0.03 2.4 mat oak\" moving spin=0,200,0"),
            "acrobat" => format!("add {base}+ place position={p} model shape=\"humanoid seed=7\" locomotion agile walker"),
            "stranger" => format!("add {base}+ place position={p} model shape=\"humanoid seed={}\" locomotion walker", 1 + (ground_pos.x * 7.3 + ground_pos.z * 3.1).abs() as u32 % 97),

            // Whole trees from words
            "live-oak" => format!("add {base}+ place position={p} model shape=\"plant live_oak height 9 moss 0.6 seed 3\""),
            "oak" => format!("add {base}+ place position={p} model shape=\"plant oak height 8\""),
            "cypress" => format!("add {base}+ place position={p} model shape=\"plant cypress height 9\""),
            "coconut" => format!("add {base}+ place position={p} model shape=\"plant coconut height 7\""),
            "bush" | "flowers" | "fern" | "reeds" | "log" => format!("add {base}+ place position={p} model shape=\"plant {}\"", self.id),

            // Ready-made `aero-shape` furniture & world props
            shape => format!("add {base}+ place position={p} model shape={shape} body kind=0"),
        }
    }
}

pub fn palette_items() -> &'static [PaletteItem] {
    const P: PaletteCategory = PaletteCategory::People;
    const S: PaletteCategory = PaletteCategory::Shapes;
    const F: PaletteCategory = PaletteCategory::Furniture;
    const W: PaletteCategory = PaletteCategory::World;
    const L: PaletteCategory = PaletteCategory::Lights;
    const X: PaletteCategory = PaletteCategory::Fx;
    const A: PaletteCategory = PaletteCategory::Sounds;
    const C: PaletteCategory = PaletteCategory::Creatures;

    &[
        // Shapes
        PaletteItem { id: "box", name: "Box", category: S, hint: "Solid cube", bottom_y: 0.5, icon: "cube" },
        PaletteItem { id: "bevel-box", name: "Bevel Box", category: S, hint: "Oak beveled block", bottom_y: 0.5, icon: "cube" },
        PaletteItem { id: "sphere", name: "Sphere", category: S, hint: "Round ball", bottom_y: 0.5, icon: "ball" },
        PaletteItem { id: "capsule", name: "Capsule", category: S, hint: "Standing pill", bottom_y: 0.9, icon: "person" },
        PaletteItem { id: "cylinder", name: "Cylinder", category: S, hint: "Round column", bottom_y: 0.5, icon: "cube" },
        PaletteItem { id: "cone", name: "Cone", category: S, hint: "Tapered cone", bottom_y: 0.5, icon: "cube" },
        PaletteItem { id: "wedge", name: "Wedge", category: S, hint: "Static ramp", bottom_y: 0.5, icon: "cube" },
        PaletteItem { id: "torus", name: "Torus", category: S, hint: "Brass ring", bottom_y: 0.65, icon: "ball" },
        PaletteItem { id: "arch", name: "Arch", category: S, hint: "Stone archway", bottom_y: 0.0, icon: "world" },
        PaletteItem { id: "stairs", name: "Stairs", category: S, hint: "6-step stairs", bottom_y: 0.0, icon: "world" },
        PaletteItem { id: "column", name: "Column", category: S, hint: "Tall pillar", bottom_y: 0.0, icon: "world" },
        PaletteItem { id: "ramp", name: "Ramp", category: S, hint: "Stone slope", bottom_y: 0.0, icon: "world" },
        PaletteItem { id: "dome", name: "Dome", category: S, hint: "Round roof", bottom_y: 0.0, icon: "ball" },
        PaletteItem { id: "obelisk", name: "Obelisk", category: S, hint: "Stone spire", bottom_y: 0.0, icon: "world" },

        // People & words
        PaletteItem { id: "person", name: "Person + Words", category: P, hint: "Humanoid with speech label", bottom_y: 0.0, icon: "person" },
        PaletteItem { id: "person-plain", name: "Person", category: P, hint: "Walking humanoid", bottom_y: 0.0, icon: "person" },
        PaletteItem { id: "player-hero", name: "Playable Hero", category: P, hint: "Walker + controls + cam", bottom_y: 0.0, icon: "person" },
        PaletteItem { id: "speech-sign", name: "Floating Words", category: P, hint: "Billboard text label", bottom_y: 1.6, icon: "words" },

        PaletteItem { id: "stranger", name: "Stranger", category: P, hint: "Another one at each place", bottom_y: 0.0, icon: "person" },
        PaletteItem { id: "acrobat", name: "Acrobat", category: P, hint: "Vaults, climbs and rolls", bottom_y: 0.0, icon: "person" },

        // Furniture
        PaletteItem { id: "chair", name: "Chair", category: F, hint: "Wooden chair", bottom_y: 0.0, icon: "cube" },
        PaletteItem { id: "table", name: "Table", category: F, hint: "Dining table", bottom_y: 0.0, icon: "cube" },
        PaletteItem { id: "bench", name: "Bench", category: F, hint: "Long bench", bottom_y: 0.0, icon: "cube" },
        PaletteItem { id: "stool", name: "Stool", category: F, hint: "Simple stool", bottom_y: 0.0, icon: "cube" },
        PaletteItem { id: "bed", name: "Bed", category: F, hint: "Framed bed", bottom_y: 0.0, icon: "cube" },
        PaletteItem { id: "bookshelf", name: "Bookshelf", category: F, hint: "Tall shelf", bottom_y: 0.0, icon: "cube" },
        PaletteItem { id: "chest", name: "Chest", category: F, hint: "Wood chest", bottom_y: 0.0, icon: "cube" },
        PaletteItem { id: "throne", name: "Throne", category: F, hint: "High chair", bottom_y: 0.0, icon: "cube" },
        PaletteItem { id: "barrel", name: "Barrel", category: F, hint: "Oak barrel", bottom_y: 0.0, icon: "cube" },
        PaletteItem { id: "crate", name: "Crate", category: F, hint: "Wood crate", bottom_y: 0.0, icon: "cube" },
        PaletteItem { id: "open_crate", name: "Open Crate", category: F, hint: "Empty crate", bottom_y: 0.0, icon: "cube" },
        PaletteItem { id: "planter", name: "Planter", category: F, hint: "Plant box", bottom_y: 0.0, icon: "world" },
        PaletteItem { id: "vase", name: "Vase", category: F, hint: "Clay vase", bottom_y: 0.0, icon: "cube" },
        PaletteItem { id: "pot", name: "Pot", category: F, hint: "Round pot", bottom_y: 0.0, icon: "cube" },
        PaletteItem { id: "goblet", name: "Goblet", category: F, hint: "Metal cup", bottom_y: 0.0, icon: "cube" },
        PaletteItem { id: "bowl", name: "Bowl", category: F, hint: "Small bowl", bottom_y: 0.0, icon: "cube" },
        PaletteItem { id: "bottle", name: "Bottle", category: F, hint: "Glass bottle", bottom_y: 0.0, icon: "cube" },

        // World / props
        PaletteItem { id: "house", name: "House", category: W, hint: "Small house", bottom_y: 0.0, icon: "world" },
        PaletteItem { id: "bridge", name: "Bridge", category: W, hint: "Timber bridge", bottom_y: 0.0, icon: "world" },
        PaletteItem { id: "fence", name: "Fence", category: W, hint: "Wood fence", bottom_y: 0.0, icon: "world" },
        PaletteItem { id: "door", name: "Door", category: W, hint: "Framed door", bottom_y: 0.0, icon: "world" },
        PaletteItem { id: "window", name: "Window", category: W, hint: "Window frame", bottom_y: 1.0, icon: "world" },
        PaletteItem { id: "fountain", name: "Fountain", category: W, hint: "Stone fountain", bottom_y: 0.0, icon: "world" },
        PaletteItem { id: "well", name: "Well", category: W, hint: "Village well", bottom_y: 0.0, icon: "world" },
        PaletteItem { id: "tent", name: "Tent", category: W, hint: "Camp tent", bottom_y: 0.0, icon: "world" },
        PaletteItem { id: "cart", name: "Cart", category: W, hint: "Two-wheel cart", bottom_y: 0.0, icon: "world" },
        PaletteItem { id: "boat", name: "Boat", category: W, hint: "Rowboat", bottom_y: 0.0, icon: "world" },
        PaletteItem { id: "cannon", name: "Cannon", category: W, hint: "Iron cannon", bottom_y: 0.0, icon: "world" },
        PaletteItem { id: "signpost", name: "Signpost", category: W, hint: "Road sign", bottom_y: 0.0, icon: "world" },
        PaletteItem { id: "ladder", name: "Ladder", category: W, hint: "Wood ladder", bottom_y: 0.0, icon: "world" },
        PaletteItem { id: "tree", name: "Tree", category: W, hint: "Simple tree", bottom_y: 0.0, icon: "world" },
        PaletteItem { id: "oak", name: "Oak", category: W, hint: "Broad oak tree", bottom_y: 0.0, icon: "world" },
        PaletteItem { id: "cypress", name: "Cypress", category: W, hint: "Slim and tall", bottom_y: 0.0, icon: "world" },
        PaletteItem { id: "coconut", name: "Coconut Palm", category: W, hint: "7 m palm", bottom_y: 0.0, icon: "world" },
        PaletteItem { id: "bush", name: "Bush", category: W, hint: "Green shrub", bottom_y: 0.0, icon: "world" },
        PaletteItem { id: "flowers", name: "Flowers", category: W, hint: "Bush in bloom", bottom_y: 0.0, icon: "world" },
        PaletteItem { id: "fern", name: "Fern", category: W, hint: "For shady places", bottom_y: 0.0, icon: "world" },
        PaletteItem { id: "reeds", name: "Reeds", category: W, hint: "Beside water", bottom_y: 0.0, icon: "world" },
        PaletteItem { id: "log", name: "Fallen Log", category: W, hint: "With bark", bottom_y: 0.0, icon: "world" },
        PaletteItem { id: "rock", name: "Rock", category: W, hint: "Field boulder", bottom_y: 0.0, icon: "ball" },
        PaletteItem { id: "anvil", name: "Anvil", category: W, hint: "Smith anvil", bottom_y: 0.0, icon: "cube" },
        PaletteItem { id: "sword", name: "Sword", category: W, hint: "Steel blade", bottom_y: 0.0, icon: "cube" },
        PaletteItem { id: "shield", name: "Shield", category: W, hint: "Round shield", bottom_y: 0.5, icon: "ball" },

        PaletteItem { id: "live-oak", name: "Live Oak", category: W, hint: "Wide old oak with moss", bottom_y: 0.0, icon: "world" },
        PaletteItem { id: "wall-brick", name: "Brick Wall", category: W, hint: "Breaks into bricks", bottom_y: 1.3, icon: "cube" },
        PaletteItem { id: "wall-concrete", name: "Concrete Wall", category: W, hint: "Breaks, with steel inside", bottom_y: 1.3, icon: "cube" },
        PaletteItem { id: "wall-planks", name: "Plank Wall", category: W, hint: "Splinters", bottom_y: 1.3, icon: "cube" },
        PaletteItem { id: "wall-glass", name: "Glass Pane", category: W, hint: "Shatters", bottom_y: 1.1, icon: "cube" },
        PaletteItem { id: "car", name: "Car", category: W, hint: "Drive it with F5", bottom_y: 0.65, icon: "world" },
        PaletteItem { id: "flag", name: "Flag", category: W, hint: "Cloth in the wind", bottom_y: 0.0, icon: "world" },
        PaletteItem { id: "curtain", name: "Curtain", category: W, hint: "Hanging cloth", bottom_y: 2.2, icon: "world" },
        PaletteItem { id: "hanging-rope", name: "Rope", category: W, hint: "Hangs from its top", bottom_y: 3.0, icon: "world" },
        PaletteItem { id: "fan", name: "Ceiling Fan", category: W, hint: "Turns by itself", bottom_y: 2.8, icon: "world" },

        // Lights
        PaletteItem { id: "point-light", name: "Point Lamp", category: L, hint: "All-round warm light", bottom_y: 2.0, icon: "light" },
        PaletteItem { id: "spot-light", name: "Spot Light", category: L, hint: "Focused beam", bottom_y: 3.0, icon: "light" },
        PaletteItem { id: "sun-light", name: "Sun Light", category: L, hint: "Directional sun", bottom_y: 8.0, icon: "light" },
        PaletteItem { id: "lamp-post", name: "Lamp Post", category: L, hint: "Post + warm bulb", bottom_y: 0.0, icon: "light" },
        PaletteItem { id: "lantern-lit", name: "Lantern", category: L, hint: "Handheld glow", bottom_y: 0.0, icon: "light" },
        PaletteItem { id: "neon-bar", name: "Neon Bar", category: L, hint: "Glowing cyan bar", bottom_y: 1.5, icon: "light" },

        // FX & Water
        PaletteItem { id: "water-pool", name: "Water", category: X, hint: "Simulated water box", bottom_y: 0.0, icon: "fx" },
        PaletteItem { id: "smoke-vol", name: "Smoke Volume", category: X, hint: "Volumetric smoke", bottom_y: 2.0, icon: "fx" },
        PaletteItem { id: "fx-fire", name: "Fire", category: X, hint: "Flames + light + sound", bottom_y: 0.1, icon: "fx" },
        PaletteItem { id: "fx-smoke", name: "Smoke FX", category: X, hint: "Particle plume", bottom_y: 0.2, icon: "fx" },
        PaletteItem { id: "fx-sparks", name: "Sparks", category: X, hint: "Bright sparks", bottom_y: 0.5, icon: "fx" },
        PaletteItem { id: "fx-explosion", name: "Explosion", category: X, hint: "Blast + burst FX", bottom_y: 0.5, icon: "fx" },
        PaletteItem { id: "fx-dust", name: "Dust", category: X, hint: "Floating dust", bottom_y: 0.4, icon: "fx" },
        PaletteItem { id: "fx-magic", name: "Magic", category: X, hint: "Blue wisps", bottom_y: 0.6, icon: "fx" },
        PaletteItem { id: "fx-portal", name: "Portal", category: X, hint: "Swirling vortex", bottom_y: 1.2, icon: "fx" },
        PaletteItem { id: "fx-leaves", name: "Leaves", category: X, hint: "Falling leaves", bottom_y: 3.0, icon: "fx" },
        PaletteItem { id: "fx-rain", name: "Rain FX", category: X, hint: "Local rain emitter", bottom_y: 5.0, icon: "fx" },
        PaletteItem { id: "fx-snow", name: "Snow FX", category: X, hint: "Local snow emitter", bottom_y: 5.0, icon: "fx" },
        PaletteItem { id: "mark-crack", name: "Crack Mark", category: X, hint: "Surface crack decal", bottom_y: 0.02, icon: "fx" },
        PaletteItem { id: "mark-soot", name: "Soot Mark", category: X, hint: "Scorch decal", bottom_y: 0.02, icon: "fx" },
        PaletteItem { id: "mark-puddle", name: "Puddle Mark", category: X, hint: "Wet puddle decal", bottom_y: 0.02, icon: "fx" },
        PaletteItem { id: "mark-splat", name: "Splat Mark", category: X, hint: "Paint splat decal", bottom_y: 0.02, icon: "fx" },

        // Sounds
        PaletteItem { id: "snd-fire", name: "Fire Sound", category: A, hint: "Looping crackle", bottom_y: 0.5, icon: "audio" },
        PaletteItem { id: "snd-wind", name: "Wind Sound", category: A, hint: "Ambient breeze", bottom_y: 1.5, icon: "audio" },
        PaletteItem { id: "snd-rain", name: "Rain Sound", category: A, hint: "Ambient rain", bottom_y: 1.5, icon: "audio" },
        PaletteItem { id: "snd-engine", name: "Engine Sound", category: A, hint: "Looping hum", bottom_y: 0.8, icon: "audio" },
        PaletteItem { id: "snd-magic", name: "Magic Sound", category: A, hint: "Shimmer loop", bottom_y: 1.0, icon: "audio" },
        PaletteItem { id: "snd-step", name: "Step Sound", category: A, hint: "Footstep one-shot", bottom_y: 0.1, icon: "audio" },
        PaletteItem { id: "snd-impact", name: "Impact Sound", category: A, hint: "Hit one-shot", bottom_y: 0.5, icon: "audio" },

        // Creatures / AI
        PaletteItem { id: "ai-chaser", name: "Chaser", category: C, hint: "Walker + goal + senses", bottom_y: 0.0, icon: "ai" },
        PaletteItem { id: "ai-guard", name: "Guard AI", category: C, hint: "Humanoid + mind + eyes", bottom_y: 0.0, icon: "ai" },
        PaletteItem { id: "ai-bot", name: "Bot Capsule", category: C, hint: "Simple AI actor", bottom_y: 0.0, icon: "ai" },
        PaletteItem { id: "nav-door", name: "Nav Door", category: C, hint: "AI door link", bottom_y: 0.0, icon: "ai" },
        PaletteItem { id: "nav-jump", name: "Nav Jump", category: C, hint: "AI jump link", bottom_y: 0.0, icon: "ai" },
    ]
}
