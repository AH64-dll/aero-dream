//! What a part of a shape is made of. A material is a word such as `wood`, or a colour such as `#c33` or
//! `0.8,0.2,0.1` (like the colours of entities), and then words that change it: `rough 0.3 metal 1 glow 4 clear 0.9`.

/// Colours are linear light from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub color: [f32; 3],
    pub rough: f32,
    pub metal: f32,
    /// How many times brighter than its colour it shines by itself.
    pub glow: f32,
    /// How much light goes through, like glass.
    pub clear: f32,
    /// A clear layer on top, soft fibres, and light that goes in and comes out elsewhere.
    pub coat: f32,
    pub fuzz: f32,
    pub waxy: f32,
    /// How far the wind moves it. Leaves do that by themselves.
    pub sway: f32,
}

const fn matt(r: f32, g: f32, b: f32, rough: f32) -> Look {
    Look { color: [r, g, b], rough, metal: 0.0, glow: 0.0, clear: 0.0, coat: 0.0, fuzz: 0.0, waxy: 0.0, sway: 0.0 }
}

const fn metal(r: f32, g: f32, b: f32, rough: f32) -> Look {
    Look { metal: 1.0, ..matt(r, g, b, rough) }
}

const fn glass(r: f32, g: f32, b: f32) -> Look {
    Look { clear: 0.9, ..matt(r, g, b, 0.05) }
}

const fn waxy(waxy: f32, look: Look) -> Look {
    Look { waxy, ..look }
}

const fn fuzzy(fuzz: f32, look: Look) -> Look {
    Look { fuzz, ..look }
}

const fn coated(look: Look) -> Look {
    Look { coat: 1.0, ..look }
}

/// Every word that `mat` knows.
pub const LOOKS: [(&str, Look); 40] = [
    ("default", matt(0.8, 0.8, 0.8, 0.6)),
    ("wood", matt(0.36, 0.19, 0.08, 0.7)),
    ("wood_dark", matt(0.13, 0.06, 0.03, 0.6)),
    ("oak", matt(0.45, 0.27, 0.12, 0.65)),
    ("bark", matt(0.12, 0.08, 0.05, 0.95)),
    ("leaf", waxy(0.6, matt(0.09, 0.24, 0.04, 0.6))),
    ("grass", waxy(0.4, matt(0.12, 0.27, 0.05, 0.9))),
    ("dirt", matt(0.17, 0.1, 0.05, 0.95)),
    ("sand", matt(0.6, 0.45, 0.26, 0.95)),
    ("snow", waxy(0.3, matt(0.88, 0.91, 0.95, 0.8))),
    ("stone", matt(0.32, 0.31, 0.29, 0.85)),
    ("concrete", matt(0.45, 0.44, 0.42, 0.9)),
    ("asphalt", matt(0.05, 0.05, 0.055, 0.9)),
    ("brick", matt(0.37, 0.11, 0.06, 0.85)),
    ("plaster", matt(0.75, 0.7, 0.6, 0.9)),
    ("roof", matt(0.3, 0.08, 0.04, 0.75)),
    ("clay", matt(0.48, 0.18, 0.08, 0.8)),
    ("cloth", fuzzy(0.35, matt(0.42, 0.05, 0.06, 0.95))),
    ("leather", matt(0.17, 0.07, 0.03, 0.55)),
    ("rubber", matt(0.02, 0.02, 0.02, 0.85)),
    ("plastic", matt(0.8, 0.8, 0.8, 0.35)),
    ("red_paint", matt(0.55, 0.03, 0.02, 0.35)),
    ("car_paint", coated(Look { metal: 0.6, ..matt(0.5, 0.02, 0.02, 0.45) })),
    ("varnish", coated(matt(0.3, 0.13, 0.05, 0.5))),
    ("velvet", fuzzy(1.0, matt(0.2, 0.01, 0.04, 1.0))),
    ("moss", fuzzy(0.6, matt(0.08, 0.14, 0.02, 1.0))),
    ("skin", waxy(0.35, matt(0.62, 0.34, 0.24, 0.5))),
    ("wax", waxy(1.0, matt(0.85, 0.75, 0.55, 0.45))),
    ("marble", waxy(0.3, matt(0.82, 0.8, 0.77, 0.2))),
    ("jade", waxy(0.7, matt(0.12, 0.42, 0.22, 0.25))),
    ("iron", metal(0.3, 0.29, 0.28, 0.5)),
    ("steel", metal(0.56, 0.57, 0.58, 0.28)),
    ("chrome", metal(0.7, 0.7, 0.7, 0.05)),
    ("copper", metal(0.95, 0.5, 0.33, 0.3)),
    ("brass", metal(0.85, 0.6, 0.25, 0.3)),
    ("gold", metal(1.0, 0.7, 0.27, 0.2)),
    ("glass", glass(0.95, 0.97, 0.97)),
    ("glass_green", glass(0.25, 0.7, 0.35)),
    ("glass_warm", Look { glow: 6.0, ..matt(1.0, 0.55, 0.2, 0.4) }),
    ("neon", Look { glow: 8.0, ..matt(0.1, 0.8, 1.0, 0.4) }),
];

fn color(word: &str) -> Option<[f32; 3]> {
    if let Some(hex) = word.strip_prefix('#') {
        let digits: Vec<u32> = hex.chars().map(|c| c.to_digit(16)).collect::<Option<_>>()?;
        let light = |v: u32| aero_math::powf(v as f32 / 255.0, 2.2);
        return match digits[..] {
            [r, g, b] => Some([light(r * 17), light(g * 17), light(b * 17)]),
            [a, b, c, d, e, f] => Some([light(a * 16 + b), light(c * 16 + d), light(e * 16 + f)]),
            _ => None,
        };
    }
    let mut parts = word.split(',').map(|p| p.parse::<f32>().ok().filter(|v| (0.0..=1.0).contains(v)).map(|v| aero_math::powf(v, 2.2)));
    let rgb = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(rgb)
}

/// The words after `mat` that change a material, with the most that each can be.
const ALSO: [(&str, &str); 12] = [
    ("metal", "steel"), ("aluminium", "steel"), ("aluminum", "steel"), ("silver", "chrome"), ("fabric", "cloth"), ("rock", "stone"),
    ("paint", "car_paint"), ("tile", "marble"), ("cement", "concrete"), ("earth", "dirt"), ("soil", "dirt"), ("rust", "copper"),
];

pub(crate) const CHANGES: [(&str, f32); 8] =
    [("sway", 4.0), ("rough", 1.0), ("metal", 1.0), ("glow", 1000.0), ("clear", 1.0), ("coat", 1.0), ("fuzz", 1.0), ("waxy", 1.0)];

/// What `look=` and `leaves=` in a material ask for: `look=old_brick/wear=0.4/size=1x0.6`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picture {
    /// As `aero-paint` reads it, or one of its leaves.
    pub recipe: String,
    pub is_leaves: bool,
    /// Metres that it covers, along and across.
    pub size: Option<[f32; 2]>,
    /// The other way round.
    pub turn: bool,
    /// The shape says by itself where on the picture each corner is.
    pub fits: bool,
}

/// The picture on a material, if it has one.
pub fn picture(material: &str) -> Option<Picture> {
    let word = material.split_whitespace().find(|w| w.starts_with("look=") || w.starts_with("leaves="))?;
    let (kind, words) = word.split_once('=')?;
    let mut words = words.split('/');
    let mut out = Picture { recipe: words.next()?.replace('_', " "), is_leaves: kind == "leaves", ..Default::default() };
    if out.is_leaves {
        out.recipe = out.recipe.replace(' ', "_");
        out.fits = true;
    }
    let mut on_top = String::new();
    for word in words {
        match word.split_once('=').unwrap_or((word, "")) {
            ("size", v) => {
                let (a, b) = v.split_once('x').unwrap_or((v, v));
                out.size = Some([a.parse().ok()?, b.parse().ok()?]);
            }
            ("turn", _) => out.turn = true,
            ("fits", _) => out.fits = true,
            (name @ ("wet" | "dirt" | "moss" | "snow"), v) => on_top += &format!(" | {name} {v}"),
            _ => out.recipe += &format!(" {word}"),
        }
    }
    out.recipe += &on_top;
    Some(out)
}

pub(crate) fn is_picture(word: &str) -> bool {
    word.starts_with("look=") || word.starts_with("leaves=")
}

/// Reads a material as a [`crate::ShapePart`] has it.
pub fn look(material: &str) -> Result<Look, String> {
    let mut words = material.split_whitespace();
    let first = words.next().unwrap_or("default");
    // What people write for it, too.
    let first = ALSO.iter().find(|(word, _)| *word == first).map_or(first, |(_, name)| name);
    let mut out = match LOOKS.iter().find(|(name, _)| *name == first) {
        Some((_, look)) => *look,
        None if is_picture(first) => LOOKS[0].1,
        None => Look { color: color(first).ok_or_else(|| unknown(first))?, ..LOOKS[0].1 },
    };
    if let Some(picture) = picture(material) {
        // The picture says how rough and how much of a metal it is, and has its own colours. A colour changes them.
        if !first.starts_with('#') && !first.contains(',') {
            out.color = [1.0; 3];
        }
        (out.rough, out.metal) = (1.0, 1.0);
        if picture.is_leaves {
            (out.waxy, out.sway) = (0.62, 1.0);
        }
        if picture.size.is_some_and(|s| s.iter().any(|v| !(0.01..=1000.0).contains(v))) {
            return Err("a picture's size is in metres, such as size=2x1".into());
        }
    } else if material.contains("look=") || material.contains("leaves=") {
        return Err("a picture is a name and what changes it, such as look=old_brick/wear=0.4/size=2x1".into());
    }
    while let Some(word) = words.next() {
        if is_picture(word) {
            continue;
        }
        let most = CHANGES.iter().find(|(name, _)| *name == word).ok_or_else(|| format!("a material has no '{word}'"))?.1;
        let value = words.next().and_then(|v| v.parse::<f32>().ok()).filter(|v| (0.0..=most).contains(v));
        let value = value.ok_or_else(|| format!("'{word}' needs a number from 0 to {most}"))?;
        match word {
            "rough" => out.rough = value,
            "metal" => out.metal = value,
            "glow" => out.glow = value,
            "clear" => out.clear = value,
            "coat" => out.coat = value,
            "fuzz" => out.fuzz = value,
            "sway" => out.sway = value,
            _ => out.waxy = value,
        }
    }
    Ok(out)
}

fn unknown(word: &str) -> String {
    let names: Vec<&str> = LOOKS.iter().map(|(name, _)| *name).collect();
    format!("no material '{word}'. It is a colour (#c33 or 0.8,0.2,0.1), a picture (look=old_planks/wear=0.3) or one of: {}", names.join(" "))
}
