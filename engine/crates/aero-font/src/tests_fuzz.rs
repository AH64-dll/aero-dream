//! Mutation fuzz tests for SFNT/TTF/OTF/CFF parsing, BiDi, line breaking, and shaping.
use crate::{builtin_font_bytes, line_breaks, resolve_bidi, shape_text, Font};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn mutate(&mut self, seed: &[u8], out: &mut Vec<u8>) {
        out.clear();
        out.extend_from_slice(seed);
        if out.is_empty() {
            return;
        }
        for _ in 0..(1 + self.next() as usize % 6) {
            let i = self.next() as usize % out.len();
            match self.next() % 4 {
                0 => out[i] ^= 1u8 << (self.next() as u32 & 7),
                1 if out.len() > 4 => out.truncate(i.max(1)),
                2 => out[i] = if self.next() & 1 == 0 { 0x00 } else { 0xFF },
                _ => out[i] = (self.next() & 0xFF) as u8,
            }
        }
    }
}

#[test]
fn fuzz_font_parser_and_shaper() {
    let seed = builtin_font_bytes();
    let mut rng = Rng(0xF027_1234_ABCD_EF01);
    let mut buf = Vec::with_capacity(seed.len());
    for _ in 0..2_000 {
        rng.mutate(&seed, &mut buf);
        if let Ok(f) = Font::parse(buf.clone(), 0) {
            let _ = shape_text(&f, "AV Ta\u{0645}\u{0631}\u{062d}\u{0628}\u{0627}", None);
            let _ = f.outline(f.glyph_id('A'), &[]);
        }
    }
    let builtin = Font::builtin();
    let tricky = [
        "\u{202E}abc\u{202C}",
        "Hello \u{0627}\u{0644}\u{0639}\u{0631}\u{0628}\u{064A}\u{0629} 123!",
        "\u{0644}\u{0627}\u{064B}\u{0651}\u{064E}",
        "AVAWToTeV.W, \n\r\n\t",
    ];
    for s in tricky {
        let chars: Vec<char> = s.chars().collect();
        let _ = resolve_bidi(&chars, None);
        let _ = line_breaks(s);
        let _ = shape_text(&builtin, s, None);
    }
}
