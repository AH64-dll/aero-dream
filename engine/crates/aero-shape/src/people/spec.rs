//! Parses word specs for procedural humans (`humanoid ...`) and quadrupeds (`quadruped ...`).
use crate::look::look;
use aero_math::{powf, Vec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HairStyle {
    Short,
    Long,
    Bald,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum QuadKind {
    Dog,
    Horse,
}

/// Linear-space RGB appearance and proportions for one procedural human.
#[derive(Clone, Debug, PartialEq)]
pub struct HumanoidSpec {
    pub height: f32,
    pub build: f32,
    pub female: bool,
    pub age: f32,
    pub skin_tone: f32,
    pub skin_color: Vec3,
    pub hair: HairStyle,
    pub hair_color: Vec3,
    pub shirt: Option<Vec3>,
    pub trousers: Option<Vec3>,
    pub skirt: Option<Vec3>,
    pub coat: Option<Vec3>,
    pub hat: Option<Vec3>,
    pub helmet: Option<Vec3>,
    pub armour: Option<Vec3>,
    pub shoes: Vec3,
    pub eye_color: Vec3,
    pub seed: u32,
}

impl Default for HumanoidSpec {
    fn default() -> Self {
        let skin_tone = 0.35;
        Self {
            height: 1.75,
            build: 0.45,
            female: false,
            age: 0.25,
            skin_tone,
            skin_color: skin_from_tone(skin_tone),
            hair: HairStyle::Short,
            hair_color: srgb_hex(0x2a, 0x1d, 0x14),
            shirt: Some(srgb_hex(0x3b, 0x56, 0x73)),
            trousers: Some(srgb_hex(0x28, 0x2c, 0x35)),
            skirt: None,
            coat: None,
            hat: None,
            helmet: None,
            armour: None,
            shoes: srgb_hex(0x24, 0x1c, 0x18),
            eye_color: srgb_hex(0x2e, 0x52, 0x6e),
            seed: 1,
        }
    }
}

impl HumanoidSpec {
    /// Geometry-sharing key: two humans with the same key share SDF mesh, normals, UVs, and skin weights.
    pub fn geom_key(&self, lod: u8) -> (u8, u8, u8, u8, HairStyle, u8, u8) {
        let h_q = ((self.height - 1.2) / 0.10).round().clamp(0.0, 12.0) as u8;
        let b_q = (self.build * 4.0).round().clamp(0.0, 4.0) as u8;
        let a_q = (self.age * 3.0).round().clamp(0.0, 3.0) as u8;
        let mut flags = 0u8;
        if self.shirt.is_some() { flags |= 1; }
        if self.trousers.is_some() { flags |= 2; }
        if self.skirt.is_some() { flags |= 4; }
        if self.coat.is_some() { flags |= 8; }
        if self.hat.is_some() { flags |= 16; }
        if self.helmet.is_some() { flags |= 32; }
        if self.armour.is_some() { flags |= 64; }
        (h_q, b_q, self.female as u8, a_q, self.hair, flags, lod)
    }
}

/// Appearance and proportions for one procedural quadruped.
#[derive(Clone, Debug, PartialEq)]
pub struct QuadrupedSpec {
    pub kind: QuadKind,
    pub height: f32,
    pub build: f32,
    pub coat: Vec3,
    pub mane: Vec3,
    pub eye_color: Vec3,
    pub seed: u32,
}

impl QuadrupedSpec {
    pub fn dog() -> Self {
        Self {
            kind: QuadKind::Dog,
            height: 0.60,
            build: 0.50,
            coat: srgb_hex(0x8a, 0x5c, 0x35),
            mane: srgb_hex(0x52, 0x34, 0x1e),
            eye_color: srgb_hex(0x28, 0x1a, 0x10),
            seed: 1,
        }
    }

    pub fn horse() -> Self {
        Self {
            kind: QuadKind::Horse,
            height: 1.62,
            build: 0.55,
            coat: srgb_hex(0x5a, 0x37, 0x22),
            mane: srgb_hex(0x1a, 0x12, 0x0e),
            eye_color: srgb_hex(0x1a, 0x12, 0x0c),
            seed: 1,
        }
    }

    pub fn geom_key(&self, lod: u8) -> (QuadKind, u8, u8, u8) {
        let h_q = (self.height * 10.0).round().clamp(3.0, 25.0) as u8;
        let b_q = (self.build * 4.0).round().clamp(0.0, 4.0) as u8;
        (self.kind, h_q, b_q, lod)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum BodySpec {
    Human(HumanoidSpec),
    Quad(QuadrupedSpec),
}

pub fn is_body_shape(name: &str) -> bool {
    let first = name.split_whitespace().next().unwrap_or("");
    matches!(first, "humanoid" | "quadruped" | "dog" | "horse")
}

/// Converts 0..=255 sRGB bytes to linear RGB.
#[inline]
pub fn srgb_hex(r: u8, g: u8, b: u8) -> Vec3 {
    Vec3::new(
        powf(r as f32 / 255.0, 2.2),
        powf(g as f32 / 255.0, 2.2),
        powf(b as f32 / 255.0, 2.2),
    )
}

/// Interpolates realistic linear skin tones from `0.0` (fair) to `1.0` (deep brown).
pub fn skin_from_tone(tone: f32) -> Vec3 {
    let t = tone.clamp(0.0, 1.0);
    let stops = [
        (0.00, srgb_hex(0xf0, 0xce, 0xb8)),
        (0.30, srgb_hex(0xdc, 0xa8, 0x86)),
        (0.55, srgb_hex(0xb8, 0x7e, 0x58)),
        (0.80, srgb_hex(0x7c, 0x4d, 0x32)),
        (1.00, srgb_hex(0x46, 0x2a, 0x1b)),
    ];
    for w in stops.windows(2) {
        let (a, ca) = w[0];
        let (b, cb) = w[1];
        if t <= b {
            let u = ((t - a) / (b - a)).clamp(0.0, 1.0);
            return ca + (cb - ca) * u;
        }
    }
    stops[4].1
}

fn parse_color_word(word: &str) -> Result<Vec3, String> {
    let l = look(word)?;
    Ok(Vec3::new(l.color[0], l.color[1], l.color[2]))
}

fn parse_f32(val: Option<&str>, name: &str) -> Result<f32, String> {
    let s = val.ok_or_else(|| format!("missing number after '{name}'"))?;
    let v: f32 = s.parse().map_err(|_| format!("invalid number '{s}' for '{name}'"))?;
    if !v.is_finite() {
        return Err(format!("non-finite number for '{name}'"));
    }
    Ok(v)
}

/// Parses a `humanoid ...` or `quadruped ...` word specification.
pub fn parse_body_spec(text: &str) -> Result<BodySpec, String> {
    let toks: Vec<&str> = text.split_whitespace().collect();
    if toks.is_empty() {
        return Err("empty body spec".into());
    }
    match toks[0] {
        "humanoid" => parse_humanoid(&toks[1..]).map(BodySpec::Human),
        "quadruped" => parse_quadruped(&toks[1..]).map(BodySpec::Quad),
        "dog" => parse_quadruped_with(QuadrupedSpec::dog(), &toks[1..]).map(BodySpec::Quad),
        "horse" => parse_quadruped_with(QuadrupedSpec::horse(), &toks[1..]).map(BodySpec::Quad),
        other => Err(format!("unknown body kind '{other}'")),
    }
}

fn parse_humanoid(toks: &[&str]) -> Result<HumanoidSpec, String> {
    let mut s = HumanoidSpec::default();
    let mut i = 0usize;
    while i < toks.len() {
        let key = toks[i].to_ascii_lowercase();
        i += 1;
        match key.as_str() {
            "height" | "h" => {
                s.height = parse_f32(toks.get(i).map(|x| *x), "height")?.clamp(1.2, 2.25);
                i += 1;
            }
            "build" | "b" => {
                s.build = parse_f32(toks.get(i).map(|x| *x), "build")?.clamp(0.0, 1.0);
                i += 1;
            }
            "female" | "woman" => s.female = true,
            "male" | "man" => s.female = false,
            "sex" => {
                let v = toks.get(i).ok_or("missing value after 'sex'")?.to_ascii_lowercase();
                i += 1;
                s.female = matches!(v.as_str(), "female" | "f" | "woman");
            }
            "age" => {
                let v = parse_f32(toks.get(i).map(|x| *x), "age")?;
                i += 1;
                s.age = if v > 1.5 { ((v - 18.0) / 72.0).clamp(0.0, 1.0) } else { v.clamp(0.0, 1.0) };
            }
            "skin" => {
                let tok = toks.get(i).ok_or("missing value after 'skin'")?;
                i += 1;
                if let Ok(v) = tok.parse::<f32>() {
                    s.skin_tone = v.clamp(0.0, 1.0);
                    s.skin_color = skin_from_tone(s.skin_tone);
                } else {
                    s.skin_color = parse_color_word(tok)?;
                }
            }
            "hair" => {
                let style = toks.get(i).ok_or("missing style after 'hair'")?.to_ascii_lowercase();
                i += 1;
                s.hair = match style.as_str() {
                    "short" => HairStyle::Short,
                    "long" => HairStyle::Long,
                    "bald" | "none" => HairStyle::Bald,
                    other => return Err(format!("unknown hair style '{other}' (use short, long, bald)")),
                };
                if let Some(&next) = toks.get(i) {
                    if next.starts_with('#') || next.contains(',') {
                        s.hair_color = parse_color_word(next)?;
                        i += 1;
                    }
                }
            }
            "shirt" => {
                let tok = toks.get(i).ok_or("missing colour after 'shirt'")?;
                i += 1;
                s.shirt = if *tok == "none" { None } else { Some(parse_color_word(tok)?) };
            }
            "trousers" | "pants" => {
                let tok = toks.get(i).ok_or("missing colour after 'trousers'")?;
                i += 1;
                s.trousers = if *tok == "none" { None } else { Some(parse_color_word(tok)?) };
            }
            "skirt" => {
                let tok = toks.get(i).ok_or("missing colour after 'skirt'")?;
                i += 1;
                s.skirt = if *tok == "none" { None } else { Some(parse_color_word(tok)?) };
            }
            "coat" | "jacket" => {
                let tok = toks.get(i).ok_or("missing colour after 'coat'")?;
                i += 1;
                s.coat = if *tok == "none" { None } else { Some(parse_color_word(tok)?) };
            }
            "hat" => {
                let tok = toks.get(i).ok_or("missing colour after 'hat'")?;
                i += 1;
                s.hat = if *tok == "none" { None } else { Some(parse_color_word(tok)?) };
            }
            "helmet" => {
                let tok = toks.get(i).ok_or("missing colour after 'helmet'")?;
                i += 1;
                s.helmet = if *tok == "none" { None } else { Some(parse_color_word(tok)?) };
            }
            "armour" | "armor" => {
                let tok = toks.get(i).ok_or("missing colour after 'armour'")?;
                i += 1;
                s.armour = if *tok == "none" { None } else { Some(parse_color_word(tok)?) };
            }
            "shoes" | "boots" => {
                let tok = toks.get(i).ok_or("missing colour after 'shoes'")?;
                i += 1;
                s.shoes = parse_color_word(tok)?;
            }
            "eyes" => {
                let tok = toks.get(i).ok_or("missing colour after 'eyes'")?;
                i += 1;
                s.eye_color = parse_color_word(tok)?;
            }
            "seed" => {
                let v = toks.get(i).ok_or("missing number after 'seed'")?;
                i += 1;
                s.seed = v.parse::<u32>().map_err(|_| format!("invalid seed '{v}'"))?;
            }
            other => return Err(format!("unknown humanoid option '{other}'")),
        }
    }
    if s.age > 0.55 {
        let grey = ((s.age - 0.55) / 0.45).clamp(0.0, 0.85);
        s.hair_color = s.hair_color + (srgb_hex(0xb8, 0xb8, 0xb8) - s.hair_color) * grey;
    }
    Ok(s)
}

fn parse_quadruped(toks: &[&str]) -> Result<QuadrupedSpec, String> {
    let (base, rest) = match toks.first().map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("horse") => (QuadrupedSpec::horse(), &toks[1..]),
        Some("dog") => (QuadrupedSpec::dog(), &toks[1..]),
        _ => (QuadrupedSpec::dog(), toks),
    };
    parse_quadruped_with(base, rest)
}

fn parse_quadruped_with(mut s: QuadrupedSpec, toks: &[&str]) -> Result<QuadrupedSpec, String> {
    let mut i = 0usize;
    while i < toks.len() {
        let key = toks[i].to_ascii_lowercase();
        i += 1;
        match key.as_str() {
            "dog" => s = QuadrupedSpec::dog(),
            "horse" => s = QuadrupedSpec::horse(),
            "height" | "h" => {
                s.height = parse_f32(toks.get(i).map(|x| *x), "height")?.clamp(0.3, 2.4);
                i += 1;
            }
            "build" | "b" => {
                s.build = parse_f32(toks.get(i).map(|x| *x), "build")?.clamp(0.0, 1.0);
                i += 1;
            }
            "coat" | "fur" | "color" => {
                let tok = toks.get(i).ok_or("missing colour after 'coat'")?;
                i += 1;
                s.coat = parse_color_word(tok)?;
            }
            "mane" | "tail" => {
                let tok = toks.get(i).ok_or("missing colour after 'mane'")?;
                i += 1;
                s.mane = parse_color_word(tok)?;
            }
            "eyes" => {
                let tok = toks.get(i).ok_or("missing colour after 'eyes'")?;
                i += 1;
                s.eye_color = parse_color_word(tok)?;
            }
            "seed" => {
                let v = toks.get(i).ok_or("missing number after 'seed'")?;
                i += 1;
                s.seed = v.parse::<u32>().map_err(|_| format!("invalid seed '{v}'"))?;
            }
            other => return Err(format!("unknown quadruped option '{other}'")),
        }
    }
    Ok(s)
}
