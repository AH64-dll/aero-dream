//! Deterministic street-crowd variety derived purely from `seed=N` (no extra words required).
use crate::people::spec::{srgb_hex, skin_from_tone, BeardStyle, HairStyle, HumanoidSpec};
use aero_math::Vec3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Fabric {
    Cotton,
    Denim,
    Wool,
    Linen,
}

/// Bitmask of attributes explicitly set by the caller so `seed=N` only fills what was omitted.
#[derive(Clone, Copy, Default)]
pub struct ExplicitFlags {
    pub has_seed: bool,
    pub sex: bool,
    pub child: bool,
    pub height: bool,
    pub build: bool,
    pub age: bool,
    pub skin: bool,
    pub face: bool,
    pub hair: bool,
    pub hair_color: bool,
    pub beard: bool,
    pub shirt: bool,
    pub trousers: bool,
    pub skirt: bool,
    pub coat: bool,
    pub belt: bool,
    pub shoes: bool,
    pub eyes: bool,
}

#[inline]
fn next_u32(state: &mut u32) -> u32 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    x.wrapping_mul(0x9e37_79b9)
}

#[inline]
fn pick<'a, T: Copy>(rng: &mut u32, items: &'a [T]) -> T {
    items[(next_u32(rng) as usize) % items.len()]
}

#[inline]
fn rand01(rng: &mut u32) -> f32 {
    (next_u32(rng) & 0x00ff_ffff) as f32 * (1.0 / 16_777_216.0)
}

/// Fills every omitted field on `s` from `s.seed` so `humanoid seed=1..8` looks like 8 strangers.
pub fn apply_seed_variety(s: &mut HumanoidSpec, ex: &ExplicitFlags) {
    if !ex.has_seed {
        return;
    }
    let mut rng = s.seed.wrapping_mul(0x85eb_ca6b).wrapping_add(0xc2b2_ae35);
    if rng == 0 {
        rng = 0x6d2b_79f5;
    }
    let _ = next_u32(&mut rng);
    let _ = next_u32(&mut rng);

    // 1. Sex & child (~1 in 8 is a child unless explicit).
    if !ex.sex && !ex.child {
        let r = next_u32(&mut rng) % 16;
        s.is_child = r == 3 || r == 11;
        s.female = (next_u32(&mut rng) & 1) != 0;
    }
    // 2. Age & height & build.
    if !ex.age {
        if s.is_child {
            s.age = 0.0;
        } else {
            // Mix young adults, middle-aged, and older people naturally.
            let yrs = match next_u32(&mut rng) % 10 {
                0..=2 => 20.0 + rand01(&mut rng) * 14.0,
                3..=6 => 34.0 + rand01(&mut rng) * 20.0,
                7..=8 => 54.0 + rand01(&mut rng) * 14.0,
                _ => 68.0 + rand01(&mut rng) * 12.0,
            };
            s.age = ((yrs - 18.0) / 72.0).clamp(0.0, 1.0);
        }
    }
    if !ex.height {
        let base = if s.is_child {
            1.22 + rand01(&mut rng) * 0.16
        } else if s.female {
            1.56 + rand01(&mut rng) * 0.18
        } else {
            1.68 + rand01(&mut rng) * 0.22
        };
        s.height = base;
    }
    if !ex.build {
        let b_idx = next_u32(&mut rng) % 5;
        match b_idx {
            0 => { s.build = 0.14 + rand01(&mut rng) * 0.12; s.muscle = 0.0; }
            1 | 2 => { s.build = 0.38 + rand01(&mut rng) * 0.16; s.muscle = 0.0; }
            3 => { s.build = 0.54 + rand01(&mut rng) * 0.16; s.muscle = if s.is_child { 0.0 } else { 0.75 }; }
            _ => { s.build = 0.76 + rand01(&mut rng) * 0.18; s.muscle = 0.0; }
        }
    }
    // 3. Skin & face archetype.
    if !ex.skin {
        let tones = [0.10, 0.20, 0.28, 0.38, 0.50, 0.64, 0.78, 0.88];
        s.skin_tone = pick(&mut rng, &tones) + (rand01(&mut rng) - 0.5) * 0.06;
        s.skin_tone = s.skin_tone.clamp(0.06, 0.94);
        s.skin_color = skin_from_tone(s.skin_tone);
    }
    if !ex.face {
        s.face = (next_u32(&mut rng) % 8) as u8;
    }
    // 4. Hair style & natural colour matched to skin/age.
    if !ex.hair {
        let old = !s.is_child && s.age > 0.58;
        s.hair = if s.is_child {
            if s.female {
                pick(&mut rng, &[HairStyle::Bob, HairStyle::Tail, HairStyle::Long, HairStyle::Curly])
            } else {
                pick(&mut rng, &[HairStyle::Short, HairStyle::Short2, HairStyle::Curly, HairStyle::Part])
            }
        } else if s.female {
            pick(&mut rng, &[
                HairStyle::Long, HairStyle::Bob, HairStyle::Tail, HairStyle::Bun,
                HairStyle::Short, HairStyle::Curly,
            ])
        } else if old {
            pick(&mut rng, &[HairStyle::Thinning, HairStyle::Short, HairStyle::Part, HairStyle::Buzz, HairStyle::Bald])
        } else {
            pick(&mut rng, &[
                HairStyle::Short, HairStyle::Short2, HairStyle::Part,
                HairStyle::Buzz, HairStyle::Curly, HairStyle::Thinning,
            ])
        };
    }
    if !ex.hair_color {
        let dark = s.skin_tone > 0.55;
        let palette: &[Vec3] = if dark {
            &[srgb_hex(0x16, 0x12, 0x10), srgb_hex(0x20, 0x18, 0x14), srgb_hex(0x2c, 0x1e, 0x16)]
        } else {
            &[
                srgb_hex(0x1a, 0x16, 0x13),
                srgb_hex(0x36, 0x24, 0x18),
                srgb_hex(0x5a, 0x3a, 0x22),
                srgb_hex(0x88, 0x58, 0x30),
                srgb_hex(0xb8, 0x90, 0x52),
                srgb_hex(0x7c, 0x34, 0x1e),
            ]
        };
        s.hair_color = pick(&mut rng, palette);
    }
    // 5. Beard on adult men only.
    if !ex.beard && !s.female && !s.is_child {
        s.beard = pick(&mut rng, &[
            BeardStyle::None, BeardStyle::None, BeardStyle::Stubble,
            BeardStyle::Stubble, BeardStyle::Short, BeardStyle::Mustache, BeardStyle::Full,
        ]);
    }
    // 6. Coordinated everyday street outfits with distinct fabrics (wool/denim/cotton/linen).
    let tops: &[(Vec3, Fabric)] = &[
        (srgb_hex(0xc8, 0xc2, 0xb8), Fabric::Cotton), // off-white
        (srgb_hex(0x2d, 0x42, 0x5c), Fabric::Cotton), // slate navy
        (srgb_hex(0x74, 0x26, 0x28), Fabric::Wool),   // burgundy wool
        (srgb_hex(0x46, 0x58, 0x3e), Fabric::Cotton), // sage olive
        (srgb_hex(0x8e, 0x6c, 0x44), Fabric::Linen),  // warm ochre linen
        (srgb_hex(0x32, 0x36, 0x3c), Fabric::Wool),   // charcoal knit
        (srgb_hex(0x64, 0x7a, 0x8c), Fabric::Linen),  // chambray blue
        (srgb_hex(0x82, 0x50, 0x5a), Fabric::Wool),   // dusty plum wool
    ];
    let bottoms: &[(Vec3, Fabric)] = &[
        (srgb_hex(0x2c, 0x44, 0x66), Fabric::Denim),  // indigo denim
        (srgb_hex(0x48, 0x62, 0x82), Fabric::Denim),  // washed blue denim
        (srgb_hex(0x26, 0x28, 0x2e), Fabric::Cotton), // dark slate
        (srgb_hex(0x44, 0x42, 0x40), Fabric::Wool),   // charcoal wool
        (srgb_hex(0x88, 0x74, 0x58), Fabric::Cotton), // khaki chino
        (srgb_hex(0x3d, 0x2c, 0x22), Fabric::Wool),   // espresso brown
    ];
    let coats: &[(Vec3, Fabric)] = &[
        (srgb_hex(0x4e, 0x36, 0x24), Fabric::Wool),
        (srgb_hex(0x22, 0x2e, 0x44), Fabric::Wool),
        (srgb_hex(0x3a, 0x44, 0x32), Fabric::Cotton),
        (srgb_hex(0x2a, 0x2a, 0x2c), Fabric::Wool),
        (srgb_hex(0x7c, 0x68, 0x50), Fabric::Linen),
    ];
    if !ex.shirt {
        let (c, f) = pick(&mut rng, tops);
        s.shirt = Some(c);
        s.shirt_fab = f;
    }
    let wear_skirt = s.female && !ex.trousers && !ex.skirt && (next_u32(&mut rng) % 3 == 0);
    if wear_skirt {
        let (c, f) = pick(&mut rng, bottoms);
        s.skirt = Some(c);
        s.skirt_fab = f;
        s.trousers = None;
        s.skirt_long = if next_u32(&mut rng) & 1 == 0 { 0.0 } else { 0.65 };
    } else if !ex.trousers && !ex.skirt {
        let (c, f) = pick(&mut rng, bottoms);
        s.trousers = Some(c);
        s.trousers_fab = f;
    }
    if !ex.coat && !s.is_child && (next_u32(&mut rng) % 3 == 0) {
        let (c, f) = pick(&mut rng, coats);
        s.coat = Some(c);
        s.coat_fab = f;
        s.coat_long = if (next_u32(&mut rng) % 3) == 0 { 0.45 } else { 0.0 };
    }
    if !ex.belt {
        s.belt = if next_u32(&mut rng) % 4 == 0 {
            None
        } else {
            Some(pick(&mut rng, &[srgb_hex(0x2a, 0x1c, 0x12), srgb_hex(0x4a, 0x2e, 0x1c), srgb_hex(0x1c, 0x1a, 0x18)]))
        };
    }
    if !ex.shoes {
        s.shoes = pick(&mut rng, &[
            srgb_hex(0x1c, 0x18, 0x16),
            srgb_hex(0x3a, 0x26, 0x1a),
            srgb_hex(0x52, 0x36, 0x24),
            srgb_hex(0x2a, 0x2c, 0x30),
        ]);
    }
}
