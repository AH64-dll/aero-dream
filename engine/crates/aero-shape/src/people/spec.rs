//! Parses word specs for procedural humans (`humanoid ...`) and quadrupeds (`quadruped ...`).
use crate::look::look;
use crate::people::variety::{apply_seed_variety, ExplicitFlags, Fabric};
use aero_math::{powf, Vec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HairStyle {
    Short,
    Short2,
    Buzz,
    Part,
    Curly,
    Bob,
    Long,
    Tail,
    Bun,
    Thinning,
    Bald,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BeardStyle {
    None,
    Stubble,
    Short,
    Full,
    Mustache,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum QuadKind {
    Dog,
    Horse,
    Wolf,
    Cat,
    Deer,
    Cow,
}

/// Sculpted and painted facial proportions for one of 8 distinct face archetypes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaceParams {
    pub id: u8,
    pub jaw_width: f32,
    pub chin_len: f32,
    pub cheek_width: f32,
    pub brow_arch: f32,
    pub brow_thick: f32,
    pub nose_width: f32,
    pub nose_len: f32,
    pub lip_full: f32,
    pub lip_width: f32,
    pub eye_space: f32,
    pub eye_size: f32,
    pub eye_tilt: f32,
    pub freckles: f32,
    pub blush: f32,
    pub wrinkle: f32,
    pub lip_tint: Vec3,
    pub hair_part: f32,
}

/// Linear-space RGB appearance and proportions for one procedural human.
#[derive(Clone, Debug, PartialEq)]
pub struct HumanoidSpec {
    pub height: f32,
    pub build: f32,
    pub muscle: f32,
    pub female: bool,
    pub is_child: bool,
    pub age: f32,
    pub skin_tone: f32,
    pub skin_color: Vec3,
    pub face: u8,
    pub hair: HairStyle,
    pub hair_color: Vec3,
    pub hair_color_explicit: bool,
    pub beard: BeardStyle,
    pub shirt: Option<Vec3>,
    pub shirt_fab: Fabric,
    pub trousers: Option<Vec3>,
    pub trousers_fab: Fabric,
    pub skirt: Option<Vec3>,
    pub skirt_fab: Fabric,
    /// How far down it goes: 0 for the usual, 1 for down to the feet.
    pub skirt_long: f32,
    pub coat: Option<Vec3>,
    pub coat_fab: Fabric,
    pub coat_long: f32,
    pub cape: Option<Vec3>,
    pub hat: Option<Vec3>,
    pub helmet: Option<Vec3>,
    pub armour: Option<Vec3>,
    pub belt: Option<Vec3>,
    pub shoes: Vec3,
    pub eye_color: Vec3,
    pub seed: u32,
}

impl Default for HumanoidSpec {
    fn default() -> Self {
        let skin_tone = 0.32;
        Self {
            height: 1.75,
            build: 0.45,
            muscle: 0.0,
            female: false,
            is_child: false,
            age: 0.18,
            skin_tone,
            skin_color: skin_from_tone(skin_tone),
            face: 0,
            hair: HairStyle::Short,
            hair_color: srgb_hex(0x2d, 0x1e, 0x14),
            hair_color_explicit: false,
            beard: BeardStyle::None,
            shirt: Some(srgb_hex(0x3b, 0x56, 0x73)),
            shirt_fab: Fabric::Cotton,
            trousers: Some(srgb_hex(0x28, 0x2c, 0x35)),
            trousers_fab: Fabric::Denim,
            skirt: None,
            skirt_fab: Fabric::Cotton,
            skirt_long: 0.0,
            coat: None,
            coat_fab: Fabric::Wool,
            coat_long: 0.0,
            cape: None,
            hat: None,
            helmet: None,
            armour: None,
            belt: Some(srgb_hex(0x2d, 0x1e, 0x13)),
            shoes: srgb_hex(0x24, 0x1c, 0x18),
            eye_color: srgb_hex(0x35, 0x5c, 0x78),
            seed: 1,
        }
    }
}

impl HumanoidSpec {
    /// Geometry-sharing key: two humans with the same key share SDF mesh, normals, UVs, and skin weights.
    pub fn geom_key(&self, lod: u8) -> (u8, u8, u8, u8, u8, HairStyle, BeardStyle, u8, u8) {
        let h_q = ((self.height - 0.90) / 0.08).round().clamp(0.0, 18.0) as u8;
        let b_q = (self.build * 4.0).round().clamp(0.0, 4.0) as u8;
        let m_q = (self.muscle * 2.0).round().clamp(0.0, 2.0) as u8;
        let a_q = (self.age * 3.0).round().clamp(0.0, 3.0) as u8;
        let body_bits = (self.female as u8) | ((self.is_child as u8) << 1) | (m_q << 2) | (a_q << 4);
        let mut flags = 0u8;
        if self.shirt.is_some() { flags |= 1; }
        if self.trousers.is_some() { flags |= 2; }
        if self.skirt.is_some() { flags |= 4; }
        if self.coat.is_some() { flags |= 8; }
        if self.hat.is_some() { flags |= 16; }
        if self.helmet.is_some() { flags |= 32; }
        if self.armour.is_some() { flags |= 64; }
        if self.belt.is_some() { flags |= 128; }
        let long = |v: f32| (v * 7.0).round().clamp(0.0, 7.0) as u8;
        let more = long(self.skirt_long) | long(self.coat_long) << 3 | (self.cape.is_some() as u8) << 6;
        (h_q, b_q, body_bits, self.face % 8, lod, self.hair, self.beard, flags, more)
    }

    /// Deterministic hash identifying this person's painted textures.
    pub fn texture_key(&self) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        fn mix(h: &mut u64, v: u64) {
            *h ^= v;
            *h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        fn mc(h: &mut u64, c: Vec3) {
            mix(h, (c.x.clamp(0.0, 2.0) * 255.0).round() as u64);
            mix(h, (c.y.clamp(0.0, 2.0) * 255.0).round() as u64);
            mix(h, (c.z.clamp(0.0, 2.0) * 255.0).round() as u64);
        }
        mix(&mut h, 28); // raise when anything is painted differently
        mix(&mut h, self.shirt_fab as u64);
        mix(&mut h, self.trousers_fab as u64);
        mix(&mut h, self.skirt_fab as u64);
        mix(&mut h, self.coat_fab as u64);
        mix(&mut h, self.female as u64);
        mix(&mut h, self.is_child as u64);
        mix(&mut h, (self.muscle * 100.0).round() as u64);
        mix(&mut h, (self.age * 100.0).round() as u64);
        mix(&mut h, self.face as u64);
        mix(&mut h, self.hair as u64);
        mix(&mut h, self.beard as u64);
        mix(&mut h, self.seed as u64);
        mc(&mut h, self.skin_color);
        mc(&mut h, self.hair_color);
        mc(&mut h, self.eye_color);
        for opt in [self.shirt, self.trousers, self.skirt, self.coat, self.cape, self.hat, self.helmet, self.armour, self.belt] {
            mix(&mut h, opt.is_some() as u64);
            if let Some(c) = opt { mc(&mut h, c); }
        }
        mc(&mut h, self.shoes);
        h
    }

    /// Returns the sculpted and painted facial parameters for this person.
    pub fn face_params(&self) -> FaceParams {
        face_preset(self.face, self.female, self.age, self.seed)
    }
}

/// Returns one of 8 clearly distinguishable face archetypes modulated by sex and age.
pub fn face_preset(id: u8, female: bool, age: f32, seed: u32) -> FaceParams {
    let f = if female { 1.0f32 } else { 0.0f32 };
    let a = age.clamp(0.0, 1.0);
    let idx = id % 8;
    // (jaw_w, chin, cheek, brow_arch, brow_thick, nose_w, nose_len, lip_full, lip_w, eye_sp, eye_sz, eye_tilt, freckles, blush, part)
    let table: [[f32; 15]; 8] = [
        [0.95, 0.98, 1.00, 0.45, 0.95, 0.94, 1.00, 1.00, 1.00, 1.00, 1.02, 0.04, 0.05, 0.55, 0.25], // 0 oval
        [1.08, 0.88, 1.12, 0.35, 0.88, 1.06, 0.90, 1.10, 0.96, 1.02, 1.08, 0.06, 0.35, 0.72, 0.00], // 1 round
        [1.16, 0.96, 1.06, 0.15, 1.25, 1.12, 0.96, 0.86, 1.04, 0.98, 0.94, -0.04, 0.00, 0.38, -0.35], // 2 square
        [0.84, 1.08, 1.10, 0.65, 0.82, 0.86, 0.95, 1.16, 0.98, 1.04, 1.12, 0.10, 0.18, 0.68, 0.38], // 3 heart
        [0.92, 1.14, 0.92, 0.40, 1.02, 0.90, 1.14, 0.92, 0.95, 0.96, 0.96, 0.00, 0.08, 0.42, -0.15], // 4 long
        [1.18, 1.04, 1.14, 0.10, 1.35, 1.20, 1.08, 0.90, 1.08, 1.04, 0.90, -0.06, 0.00, 0.35, 0.00], // 5 strong
        [0.90, 0.92, 1.04, 0.55, 0.80, 0.96, 0.92, 1.22, 1.02, 1.05, 1.10, 0.05, 0.45, 0.75, 0.18], // 6 soft
        [1.04, 1.02, 0.96, 0.25, 1.12, 1.08, 1.10, 0.78, 1.02, 0.97, 0.92, -0.08, 0.12, 0.32, -0.28], // 7 aged
    ];
    let p = table[idx as usize];
    let s_var = ((seed.wrapping_mul(1664525).wrapping_add(1013904223) >> 16) & 255) as f32 / 255.0 - 0.5;
    let lip_tints = [
        srgb_hex(0xb8, 0x60, 0x5c),
        srgb_hex(0xc4, 0x66, 0x68),
        srgb_hex(0xa2, 0x58, 0x52),
        srgb_hex(0xc8, 0x5a, 0x62),
        srgb_hex(0x9a, 0x54, 0x50),
        srgb_hex(0x8e, 0x4e, 0x48),
        srgb_hex(0xcc, 0x6c, 0x6a),
        srgb_hex(0x92, 0x58, 0x56),
    ];
    FaceParams {
        id: idx,
        jaw_width: p[0] * (1.0 - f * 0.09) + s_var * 0.03,
        chin_len: p[1] + s_var * 0.03,
        cheek_width: p[2] * (1.0 + f * 0.04),
        brow_arch: (p[3] + f * 0.22).clamp(0.0, 1.0),
        brow_thick: (p[4] * (1.0 - f * 0.26)).clamp(0.55, 1.5),
        nose_width: p[5] * (1.0 - f * 0.10),
        nose_len: p[6],
        lip_full: (p[7] * (1.0 + f * 0.18) * (1.0 - a * 0.18)).clamp(0.6, 1.5),
        lip_width: p[8],
        eye_space: p[9],
        eye_size: p[10] * (1.0 + f * 0.08) * (1.0 - a * 0.10),
        eye_tilt: p[11] + f * 0.04,
        freckles: p[12],
        blush: p[13] + f * 0.20,
        wrinkle: (a * 1.15 + if idx == 7 { 0.45 } else { 0.0 }).clamp(0.0, 1.4),
        lip_tint: lip_tints[idx as usize],
        hair_part: p[14],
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
    /// The usual one of its kind, as high at the withers as those are.
    pub fn of(kind: QuadKind) -> Self {
        let (height, coat, mane, eyes) = match kind {
            QuadKind::Dog => (0.60, [0x8a, 0x5c, 0x35], [0x52, 0x34, 0x1e], [0x28, 0x1a, 0x10]),
            QuadKind::Horse => (1.60, [0x5a, 0x37, 0x22], [0x1a, 0x12, 0x0e], [0x1a, 0x12, 0x0c]),
            QuadKind::Wolf => (0.80, [0x7d, 0x75, 0x69], [0x35, 0x31, 0x2e], [0x8a, 0x5e, 0x18]),
            QuadKind::Cat => (0.26, [0x86, 0x6c, 0x4e], [0x35, 0x28, 0x1e], [0x7a, 0x8a, 0x20]),
            QuadKind::Deer => (1.10, [0x7c, 0x52, 0x30], [0x4a, 0x30, 0x1e], [0x1a, 0x10, 0x0a]),
            QuadKind::Cow => (1.40, [0xc8, 0xc0, 0xb4], [0x20, 0x1a, 0x17], [0x16, 0x10, 0x0c]),
        };
        let color = |c: [u8; 3]| srgb_hex(c[0], c[1], c[2]);
        Self { kind, height, build: 0.5, coat: color(coat), mane: color(mane), eye_color: color(eyes), seed: 1 }
    }
}

/// The animals by their words.
pub fn animal(word: &str) -> Option<QuadKind> {
    Some(match word {
        "dog" | "puppy" => QuadKind::Dog,
        "horse" | "pony" => QuadKind::Horse,
        "wolf" => QuadKind::Wolf,
        "cat" | "kitten" => QuadKind::Cat,
        "deer" | "stag" => QuadKind::Deer,
        "cow" | "bull" => QuadKind::Cow,
        _ => return None,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub enum BodySpec {
    Human(HumanoidSpec),
    Quad(QuadrupedSpec),
}

pub fn is_body_shape(name: &str) -> bool {
    let first = name.split_whitespace().next().unwrap_or("");
    matches!(first, "humanoid" | "quadruped") || animal(first).is_some() || person(first).is_some()
}

/// Whether it is a humanoid, however it is called.
pub fn is_person_shape(name: &str) -> bool {
    let first = name.split_whitespace().next().unwrap_or("");
    first == "humanoid" || person(first).is_some()
}

/// What a humanoid is by its first word.
fn person(first: &str) -> Option<&'static [&'static str]> {
    Some(match first {
        "person" | "human" => &[],
        "man" => &["male"],
        "woman" => &["female"],
        "child" => &["child"],
        "boy" => &["boy"],
        "girl" => &["girl"],
        _ => return None,
    })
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
        (0.00, srgb_hex(0xf2, 0xd4, 0xbe)),
        (0.25, srgb_hex(0xe4, 0xb5, 0x94)),
        (0.50, srgb_hex(0xc6, 0x8e, 0x67)),
        (0.75, srgb_hex(0x88, 0x56, 0x39)),
        (1.00, srgb_hex(0x4c, 0x2f, 0x1e)),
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

/// Parses common hair/garment color words, hex `#rrggbb`, `r,g,b`, or `aero_shape::look`.
fn parse_color_word(word: &str) -> Result<Vec3, String> {
    match word.to_ascii_lowercase().as_str() {
        "black" => return Ok(srgb_hex(0x1b, 0x18, 0x16)),
        "brown" => return Ok(srgb_hex(0x52, 0x33, 0x20)),
        "darkbrown" | "espresso" => return Ok(srgb_hex(0x2e, 0x1d, 0x12)),
        "lightbrown" | "chestnut" => return Ok(srgb_hex(0x7a, 0x4b, 0x2a)),
        "blonde" | "blond" => return Ok(srgb_hex(0xcf, 0xa8, 0x64)),
        "red" | "auburn" | "ginger" => return Ok(srgb_hex(0x9a, 0x3c, 0x22)),
        "grey" | "gray" => return Ok(srgb_hex(0x8c, 0x8c, 0x90)),
        "silver" => return Ok(srgb_hex(0xb8, 0xba, 0xc0)),
        "white" => return Ok(srgb_hex(0xd8, 0xd4, 0xcc)),
        "blue" | "navy" => return Ok(srgb_hex(0x2c, 0x46, 0x6c)),
        "green" | "olive" => return Ok(srgb_hex(0x3a, 0x56, 0x3a)),
        "crimson" | "burgundy" => return Ok(srgb_hex(0x78, 0x22, 0x26)),
        "tan" | "beige" | "khaki" => return Ok(srgb_hex(0xb2, 0x96, 0x70)),
        "charcoal" => return Ok(srgb_hex(0x2c, 0x2e, 0x34)),
        "denim" => return Ok(srgb_hex(0x30, 0x4a, 0x70)),
        "wool" => return Ok(srgb_hex(0x4a, 0x44, 0x3e)),
        "linen" => return Ok(srgb_hex(0xc8, 0xbe, 0xaa)),
        "purple" | "plum" => return Ok(srgb_hex(0x54, 0x30, 0x58)),
        "steel" | "iron" => return Ok(srgb_hex(0x9a, 0x9e, 0xa6)),
        "hazel" => return Ok(srgb_hex(0x6e, 0x5a, 0x30)),
        "amber" => return Ok(srgb_hex(0x9c, 0x68, 0x28)),
        _ => {}
    }
    let l = look(word)?;
    Ok(Vec3::new(l.color[0], l.color[1], l.color[2]))
}

fn parse_hair_style(s: &str) -> Option<HairStyle> {
    match s {
        "short" => Some(HairStyle::Short),
        "short2" | "crop" | "quiff" | "swept" => Some(HairStyle::Short2),
        "buzz" | "fade" => Some(HairStyle::Buzz),
        "part" | "sidepart" | "parted" => Some(HairStyle::Part),
        "curly" | "curls" | "afro" => Some(HairStyle::Curly),
        "bob" => Some(HairStyle::Bob),
        "long" => Some(HairStyle::Long),
        "tail" | "ponytail" => Some(HairStyle::Tail),
        "bun" => Some(HairStyle::Bun),
        "thinning" | "thin" | "receding" => Some(HairStyle::Thinning),
        "bald" | "none" => Some(HairStyle::Bald),
        _ => None,
    }
}

fn fabric_from_word(word: &str) -> Option<Fabric> {
    match word.to_ascii_lowercase().as_str() {
        "denim" | "jeans" => Some(Fabric::Denim),
        "wool" | "tweed" | "knit" => Some(Fabric::Wool),
        "linen" => Some(Fabric::Linen),
        "cotton" => Some(Fabric::Cotton),
        _ => None,
    }
}

fn parse_f32(val: Option<&str>, name: &str) -> Result<f32, String> {
    let s = val.ok_or_else(|| format!("missing number after '{name}'"))?;
    let v: f32 = s.parse().map_err(|_| format!("invalid number '{s}' for '{name}'"))?;
    if !v.is_finite() {
        return Err(format!("non-finite number for '{name}'"));
    }
    Ok(v)
}

/// Splits `key=value` into `(key, Some(value))`, otherwise `(tok, None)`.
fn split_kv(tok: &str) -> (&str, Option<&str>) {
    match tok.split_once('=') {
        Some((k, v)) if !k.is_empty() => (k, Some(v)),
        _ => (tok, None),
    }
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
        other if animal(other).is_some() => parse_quadruped(&toks).map(BodySpec::Quad),
        other => match person(other) {
            Some(who) => parse_humanoid(&[who, &toks[1..]].concat()).map(BodySpec::Human),
            None => Err(format!("unknown body kind '{other}'")),
        },
    }
}

fn parse_humanoid(toks: &[&str]) -> Result<HumanoidSpec, String> {
    let mut s = HumanoidSpec::default();
    let mut height_explicit = false;
    let mut i = 0usize;
    let take_val = |inline: Option<&str>, toks: &[&str], idx: &mut usize, name: &str| -> Result<String, String> {
        if let Some(v) = inline {
            return Ok(v.to_string());
        }
        let v = toks.get(*idx).ok_or_else(|| format!("missing value after '{name}'"))?;
        *idx += 1;
        Ok((*v).to_string())
    };
    let (mut has_eyes, mut has_trousers) = (false, false);
    let mut ex = ExplicitFlags::default();
    while i < toks.len() {
        let (raw_key, inline) = split_kv(toks[i]);
        let key = raw_key.to_ascii_lowercase();
        i += 1;
        match key.as_str() {
            "height" | "h" => {
                let v = take_val(inline, toks, &mut i, "height")?;
                s.height = parse_f32(Some(&v), "height")?.clamp(0.95, 2.25);
                height_explicit = true;
                ex.height = true;
            }
            "build" | "b" => {
                let v = take_val(inline, toks, &mut i, "build")?;
                ex.build = true;
                match v.to_ascii_lowercase().as_str() {
                    "slim" | "thin" | "lean" => { s.build = 0.12; s.muscle = 0.0; }
                    "average" | "avg" | "normal" => { s.build = 0.45; s.muscle = 0.0; }
                    "strong" | "athletic" | "muscular" => { s.build = 0.62; s.muscle = 1.0; }
                    "heavy" | "fat" | "large" | "stocky" => { s.build = 0.90; s.muscle = 0.0; }
                    _ => { s.build = parse_f32(Some(&v), "build")?.clamp(0.0, 1.0); }
                }
            }
            "slim" | "thin" | "lean" => { s.build = 0.12; s.muscle = 0.0; ex.build = true; }
            "strong" | "athletic" | "muscular" => { s.build = 0.62; s.muscle = 1.0; ex.build = true; }
            "heavy" | "fat" | "large" | "stocky" => { s.build = 0.90; s.muscle = 0.0; ex.build = true; }
            "child" | "kid" => {
                s.is_child = true;
                s.age = 0.0;
                s.beard = BeardStyle::None;
                ex.child = true; ex.age = true; ex.beard = true;
                if !height_explicit { s.height = 1.28; }
            }
            "boy" => {
                s.is_child = true;
                s.female = false;
                s.age = 0.0;
                s.beard = BeardStyle::None;
                ex.child = true; ex.sex = true; ex.age = true; ex.beard = true;
                if !height_explicit { s.height = 1.28; }
            }
            "girl" => {
                s.is_child = true;
                s.female = true;
                s.age = 0.0;
                s.beard = BeardStyle::None;
                ex.child = true; ex.sex = true; ex.age = true; ex.beard = true;
                if !height_explicit { s.height = 1.26; }
                if s.hair == HairStyle::Short { s.hair = HairStyle::Long; }
            }
            "female" | "woman" => {
                s.female = true;
                ex.sex = true;
                if !height_explicit && !s.is_child { s.height = 1.64; }
                if s.hair == HairStyle::Short { s.hair = HairStyle::Long; }
            }
            "male" | "man" => {
                s.female = false;
                ex.sex = true;
                if !height_explicit && !s.is_child { s.height = 1.75; }
            }
            "sex" => {
                let v = take_val(inline, toks, &mut i, "sex")?.to_ascii_lowercase();
                s.female = matches!(v.as_str(), "female" | "f" | "woman");
                ex.sex = true;
            }
            "age" => {
                let v = take_val(inline, toks, &mut i, "age")?;
                let num = parse_f32(Some(&v), "age")?;
                s.age = if num > 1.5 { ((num - 18.0) / 72.0).clamp(0.0, 1.0) } else { num.clamp(0.0, 1.0) };
                ex.age = true;
            }
            "face" => {
                let v = take_val(inline, toks, &mut i, "face")?.to_ascii_lowercase();
                s.face = match v.as_str() {
                    "oval" => 0, "round" => 1, "square" => 2, "heart" => 3,
                    "long" => 4, "strong" => 5, "soft" => 6, "aged" => 7,
                    other => other.parse::<u8>().map_err(|_| format!("unknown face '{other}' (0-7 or name)"))? % 8,
                };
                ex.face = true;
            }
            "skin" => {
                let tok = take_val(inline, toks, &mut i, "skin")?;
                ex.skin = true;
                if let Ok(v) = tok.parse::<f32>() {
                    s.skin_tone = v.clamp(0.0, 1.0);
                    s.skin_color = skin_from_tone(s.skin_tone);
                } else {
                    s.skin_color = parse_color_word(&tok)?;
                }
            }
            "hair" => {
                let tok = take_val(inline, toks, &mut i, "hair")?;
                let low = tok.to_ascii_lowercase();
                if let Some(style) = parse_hair_style(&low) {
                    s.hair = style;
                    ex.hair = true;
                    if inline.is_none() {
                        if let Some(&next) = toks.get(i) {
                            if !next.contains('=') && (next.starts_with('#') || next.contains(',') || parse_color_word(next).is_ok()) {
                                if let Ok(c) = parse_color_word(next) {
                                    s.hair_color = c;
                                    s.hair_color_explicit = true;
                                    ex.hair_color = true;
                                    i += 1;
                                }
                            }
                        }
                    }
                } else if let Ok(c) = parse_color_word(&tok) {
                    // `hair=grey` or `hair brown` changes color directly!
                    s.hair_color = c;
                    s.hair_color_explicit = true;
                    ex.hair_color = true;
                } else {
                    return Err(format!("unknown hair '{tok}' (use short, short2, buzz, part, curls, bob, long, tail, bun, thinning, bald, or colour)"));
                }
            }
            "hair_color" | "haircolor" => {
                let tok = take_val(inline, toks, &mut i, "hair_color")?;
                s.hair_color = parse_color_word(&tok)?;
                s.hair_color_explicit = true;
                ex.hair_color = true;
            }
            "beard" => {
                let tok = take_val(inline, toks, &mut i, "beard")?.to_ascii_lowercase();
                ex.beard = true;
                s.beard = match tok.as_str() {
                    "none" | "clean" => BeardStyle::None,
                    "stubble" => BeardStyle::Stubble,
                    "short" => BeardStyle::Short,
                    "full" | "long" => BeardStyle::Full,
                    "mustache" | "moustache" => BeardStyle::Mustache,
                    other => return Err(format!("unknown beard '{other}' (none, stubble, short, full, mustache)")),
                };
            }
            "shirt" => {
                let tok = take_val(inline, toks, &mut i, "shirt")?;
                ex.shirt = true;
                if let Some(f) = fabric_from_word(&tok) { s.shirt_fab = f; }
                s.shirt = if tok == "none" { None } else { Some(parse_color_word(&tok)?) };
            }
            "trousers" | "pants" => {
                let tok = take_val(inline, toks, &mut i, "trousers")?;
                has_trousers = true;
                ex.trousers = true;
                if let Some(f) = fabric_from_word(&tok) { s.trousers_fab = f; }
                s.trousers = if tok == "none" { None } else { Some(parse_color_word(&tok)?) };
            }
            "skirt" => {
                let tok = take_val(inline, toks, &mut i, "skirt")?;
                ex.skirt = true;
                if let Some(f) = fabric_from_word(&tok) { s.skirt_fab = f; }
                s.skirt = if tok == "none" { None } else { Some(parse_color_word(&tok)?) };
            }
            "coat" | "jacket" => {
                let tok = take_val(inline, toks, &mut i, "coat")?;
                ex.coat = true;
                if let Some(f) = fabric_from_word(&tok) { s.coat_fab = f; }
                s.coat = if tok == "none" { None } else { Some(parse_color_word(&tok)?) };
            }
            "longcoat" => {
                let tok = take_val(inline, toks, &mut i, "longcoat")?;
                ex.coat = true;
                if let Some(f) = fabric_from_word(&tok) { s.coat_fab = f; }
                (s.coat, s.coat_long) = (Some(parse_color_word(&tok)?), 0.5);
            }
            "longskirt" => {
                let tok = take_val(inline, toks, &mut i, "longskirt")?;
                ex.skirt = true;
                if let Some(f) = fabric_from_word(&tok) { s.skirt_fab = f; }
                (s.skirt, s.skirt_long) = (Some(parse_color_word(&tok)?), 1.0);
            }
            "gown" | "robe" | "dress" => {
                let tok = take_val(inline, toks, &mut i, "gown")?;
                ex.shirt = true; ex.skirt = true; ex.trousers = true;
                let color = Some(parse_color_word(&tok)?);
                (s.shirt, s.skirt, s.trousers) = (color, color, None);
                s.skirt_long = if key == "dress" { 0.0 } else { 1.0 };
            }
            "cape" | "cloak" => {
                let tok = take_val(inline, toks, &mut i, "cape")?;
                s.cape = if tok == "none" { None } else { Some(parse_color_word(&tok)?) };
            }
            "hat" => {
                let tok = take_val(inline, toks, &mut i, "hat")?;
                s.hat = if tok == "none" { None } else { Some(parse_color_word(&tok)?) };
            }
            "helmet" => {
                let tok = take_val(inline, toks, &mut i, "helmet")?;
                s.helmet = if tok == "none" { None } else { Some(parse_color_word(&tok)?) };
            }
            "armour" | "armor" => {
                let tok = take_val(inline, toks, &mut i, "armour")?;
                s.armour = if tok == "none" { None } else { Some(parse_color_word(&tok)?) };
            }
            "belt" => {
                let tok = take_val(inline, toks, &mut i, "belt")?;
                ex.belt = true;
                s.belt = if tok == "none" { None } else { Some(parse_color_word(&tok)?) };
            }
            "shoes" | "boots" => {
                let tok = take_val(inline, toks, &mut i, "shoes")?;
                ex.shoes = true;
                s.shoes = parse_color_word(&tok)?;
            }
            "eyes" => {
                let tok = take_val(inline, toks, &mut i, "eyes")?;
                s.eye_color = parse_color_word(&tok)?;
                has_eyes = true;
                ex.eyes = true;
            }
            "seed" => {
                let v = take_val(inline, toks, &mut i, "seed")?;
                s.seed = v.parse::<u32>().map_err(|_| format!("invalid seed '{v}'"))?;
                ex.has_seed = true;
            }
            // Only bones, for whoever is built from other things. Whoever cooks bodies looks at the word itself.
            "bare" => {}
            other => return Err(format!("unknown humanoid option '{other}'")),
        }
    }
    apply_seed_variety(&mut s, &ex);
    if s.skirt.is_some() && !has_trousers {
        s.trousers = None;
    }
    if !has_eyes {
        // Most people have brown eyes; light ones come with light skin.
        let dice = (s.seed.wrapping_mul(31) ^ s.face as u32 ^ ((s.height * 100.0) as u32).wrapping_mul(7) ^ ((s.age * 100.0) as u32).wrapping_mul(13)).wrapping_mul(0x9e37_79b9) >> 16;
        s.eye_color = match dice % 8 {
            0 | 1 if s.skin_tone < 0.45 => srgb_hex(0x42, 0x62, 0x7a),
            2 if s.skin_tone < 0.45 => srgb_hex(0x5a, 0x6a, 0x4c),
            3 if s.skin_tone < 0.45 => srgb_hex(0x68, 0x72, 0x76),
            4 if s.skin_tone < 0.65 => srgb_hex(0x72, 0x54, 0x2c),
            5 => srgb_hex(0x3a, 0x22, 0x12),
            _ => srgb_hex(0x54, 0x34, 0x1c),
        };
    }
    if !s.hair_color_explicit && s.age > 0.50 {
        let grey = ((s.age - 0.50) / 0.50).clamp(0.0, 0.88);
        s.hair_color = s.hair_color + (srgb_hex(0xb8, 0xb8, 0xbc) - s.hair_color) * grey;
    }
    Ok(s)
}

fn parse_quadruped(toks: &[&str]) -> Result<QuadrupedSpec, String> {
    let first = toks.first().map(|s| s.to_ascii_lowercase()).unwrap_or_default();
    let mut s = QuadrupedSpec::of(animal(&first).unwrap_or(QuadKind::Dog));
    match first.as_str() {
        "puppy" => (s.height, s.build) = (0.28, 0.8),
        "kitten" => (s.height, s.build) = (0.14, 0.8),
        "pony" => (s.height, s.build) = (1.15, 0.9),
        _ => {}
    }
    parse_quadruped_with(s, &toks[animal(&first).is_some() as usize..])
}

fn parse_quadruped_with(mut s: QuadrupedSpec, toks: &[&str]) -> Result<QuadrupedSpec, String> {
    let mut i = 0usize;
    let take_val = |inline: Option<&str>, toks: &[&str], idx: &mut usize, name: &str| -> Result<String, String> {
        if let Some(v) = inline { return Ok(v.to_string()); }
        let v = toks.get(*idx).ok_or_else(|| format!("missing value after '{name}'"))?;
        *idx += 1;
        Ok((*v).to_string())
    };
    while i < toks.len() {
        let (raw_key, inline) = split_kv(toks[i]);
        let key = raw_key.to_ascii_lowercase();
        i += 1;
        match key.as_str() {
            "height" | "h" => {
                let v = take_val(inline, toks, &mut i, "height")?;
                s.height = parse_f32(Some(&v), "height")?.clamp(0.1, 2.6);
            }
            "build" | "b" => {
                let v = take_val(inline, toks, &mut i, "build")?;
                s.build = parse_f32(Some(&v), "build")?.clamp(0.0, 1.0);
            }
            "coat" | "fur" | "color" => {
                let tok = take_val(inline, toks, &mut i, "coat")?;
                s.coat = parse_color_word(&tok)?;
            }
            "mane" | "tail" => {
                let tok = take_val(inline, toks, &mut i, "mane")?;
                s.mane = parse_color_word(&tok)?;
            }
            "eyes" => {
                let tok = take_val(inline, toks, &mut i, "eyes")?;
                s.eye_color = parse_color_word(&tok)?;
            }
            "seed" => {
                let v = take_val(inline, toks, &mut i, "seed")?;
                s.seed = v.parse::<u32>().map_err(|_| format!("invalid seed '{v}'"))?;
            }
            other => return Err(format!("unknown quadruped option '{other}'")),
        }
    }
    Ok(s)
}
