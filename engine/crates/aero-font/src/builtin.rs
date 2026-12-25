//! Embedded built-in display font ('Aero Sans', ASCII + Latin-1, < 100 KB, no `include_bytes!`).
use crate::builtin_data::{BUILTIN_FONT_B64, BUILTIN_FONT_LEN};
use crate::sfnt::Font;

/// Decodes the embedded 'Aero Sans' TrueType bytes (`BUILTIN_FONT_LEN` bytes, < 100 KB).
pub fn builtin_font_bytes() -> Vec<u8> {
    let mut out = Vec::with_capacity(BUILTIN_FONT_LEN);
    let mut acc = 0u32;
    let mut bits = 0u32;
    for &b in BUILTIN_FONT_B64.as_bytes() {
        let v = match b {
            b'A'..=b'Z' => (b - b'A') as u32,
            b'a'..=b'z' => (b - b'a' + 26) as u32,
            b'0'..=b'9' => (b - b'0' + 52) as u32,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => continue,
        };
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xff) as u8);
        }
    }
    out
}

impl Font {
    /// Returns the built-in geometric-humanist display font covering ASCII and Latin-1.
    pub fn builtin() -> Self {
        Self::parse(builtin_font_bytes(), 0).expect("embedded Aero Sans font is valid")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_font_valid_small_and_covers_latin1() {
        let bytes = builtin_font_bytes();
        assert_eq!(bytes.len(), BUILTIN_FONT_LEN);
        assert!(bytes.len() < 100 * 1024, "built-in font exceeds 100 KB: {}", bytes.len());
        let font = Font::builtin();
        for code in (0x20u32..=0x7E).chain(0xA0..=0xFF) {
            let ch = char::from_u32(code).unwrap();
            let gid = font.glyph_id(ch);
            assert_ne!(gid, 0, "missing glyph for U+{code:04X} '{ch}'");
            if ch != ' ' && ch != '\u{00A0}' && ch != '\u{00AD}' {
                let ol = font.outline(gid, &[]).unwrap();
                assert!(!ol.cmds.is_empty(), "empty outline for U+{code:04X} '{ch}'");
            }
        }
        assert!(font.kern_pair(font.glyph_id('A'), font.glyph_id('V')) < 0);
    }
}
