//! Colours by name, for everything that people and agents write.

const NAMES: [(&str, u32); 22] = [
    ("white", 0xffffff), ("black", 0x101010), ("grey", 0x808080), ("gray", 0x808080), ("silver", 0xc0c0c0), ("red", 0xd42020),
    ("green", 0x2a9a35), ("blue", 0x2050d8), ("yellow", 0xf5d020), ("orange", 0xf58518), ("purple", 0x8030b8), ("violet", 0x8a50e0),
    ("pink", 0xf088b0), ("magenta", 0xe020c0), ("cyan", 0x20d0e0), ("turquoise", 0x30c8b8), ("brown", 0x7a4a28), ("beige", 0xe0d0b0),
    ("gold", 0xe8b030), ("navy", 0x182860), ("olive", 0x707828), ("lime", 0x90e030),
];

/// `red`, `#f80` or `#ff8800` as screens show it, from 0 to 1.
pub fn colour(word: &str) -> Option<[f32; 3]> {
    let hex = match word.strip_prefix('#') {
        Some(hex) if hex.len() == 6 => u32::from_str_radix(hex, 16).ok()?,
        Some(hex) if hex.len() == 3 => {
            let short = u32::from_str_radix(hex, 16).ok()?;
            ((short >> 8 & 15) << 16 | (short >> 4 & 15) << 8 | short & 15) * 17
        }
        Some(_) => return None,
        None => NAMES.iter().find(|c| c.0 == word)?.1,
    };
    Some([16, 8, 0].map(|shift| (hex >> shift & 255) as f32 / 255.0))
}
