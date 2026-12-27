//! Where the pictures of leaves have leaves, small enough to be there at once: rays hit triangles that were cut out
//! along them, since looking at a picture for each leaf takes several times as long.

/// Dots along each side of a mask.
pub const MASK: usize = 128;
/// One bit for each dot, row by row, for all of `LEAVES`. The test below makes it.
use crate::leaf_masks::MASKS;

/// Whether there is a leaf at this place of the picture with this number. Pictures repeat.
pub fn is_leaf(kind: usize, u: f32, v: f32) -> bool {
    let dot = |x: f32| (((x - x.floor()) * MASK as f32) as usize).min(MASK - 1);
    let bit = (kind * MASK + dot(v)) * MASK + dot(u);
    MASKS.get(bit / 64).is_some_and(|b| b >> (bit % 64) & 1 != 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::leaves::{paint_slot, LEAVES, SLOT_H, SLOT_W};

    /// `KEEP=1` writes the file anew after a change to the painters.
    #[test]
    fn masks_match_the_pictures() {
        let mut all = vec![0u64; LEAVES.len() * MASK * MASK / 64];
        for kind in 0..LEAVES.len() {
            let picture = paint_slot(kind);
            for i in 0..MASK * MASK {
                let (x, y) = ((i % MASK * 2 + 1) * SLOT_W / (MASK * 2), (i / MASK * 2 + 1) * SLOT_H / (MASK * 2));
                let bit = kind * MASK * MASK + i;
                all[bit / 64] |= ((picture.rgba[y * SLOT_W + x][3] > 0.4) as u64) << (bit % 64);
            }
        }
        if std::env::var_os("KEEP").is_some() {
            let mut text = format!("//! Made by the test in masks.rs with KEEP=1.\n#[rustfmt::skip]\npub(crate) static MASKS: [u64; {}] = [\n", all.len());
            all.chunks(8).for_each(|row| text += &format!("    {}\n", row.iter().map(|w| format!("{w:#x},")).collect::<Vec<_>>().join(" ")));
            std::fs::write("src/leaf_masks.rs", text + "];\n").unwrap();
        } else {
            assert!(all[..] == MASKS[..], "run this test with KEEP=1, and build again");
        }
    }
}
