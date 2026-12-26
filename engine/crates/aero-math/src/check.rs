//! A number that tells whether bytes are still what they were.

const TIMES: u64 = 0x9e37_79b9_7f4a_7c15;

/// For saves, which are written several times a second while the game runs: about ten bytes for each clock of the
/// processor. Not against somebody who means harm.
pub fn checksum(bytes: &[u8]) -> u64 {
    // Side by side, since one after another each step waits for the one before.
    let mut lanes = [1, 2, 3, bytes.len() as u64];
    let mut blocks = bytes.chunks_exact(32);
    for block in &mut blocks {
        for (lane, part) in lanes.iter_mut().zip(block.chunks_exact(8)) {
            *lane = step(*lane, word(part));
        }
    }
    for (i, part) in blocks.remainder().chunks(8).enumerate() {
        lanes[i] = step(lanes[i], word(part));
    }
    let sum = lanes.iter().fold(0u64, |sum, lane| (sum ^ lane).wrapping_mul(0xff51_afd7_ed55_8ccd).rotate_left(31));
    sum ^ sum >> 32
}

/// Also knows the sum of older saves, which took one byte after another.
pub fn is_sound(bytes: &[u8], sum: u64) -> bool {
    checksum(bytes) == sum
        || bytes.iter().fold(0xcbf2_9ce4_8422_2325, |sum: u64, b| (sum ^ *b as u64).wrapping_mul(0x100_0000_01b3)) == sum
}

fn step(lane: u64, word: u64) -> u64 {
    (lane ^ word).wrapping_mul(TIMES).rotate_left(29)
}

fn word(part: &[u8]) -> u64 {
    let mut all = [0; 8];
    all[..part.len()].copy_from_slice(part);
    u64::from_le_bytes(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_each_change() {
        let mut bytes: Vec<u8> = (0..101u32).map(|i| (i * 7) as u8).collect();
        let sum = checksum(&bytes);
        assert!(is_sound(&bytes, sum));
        for i in 0..bytes.len() * 8 {
            bytes[i / 8] ^= 1 << (i % 8);
            assert!(!is_sound(&bytes, sum), "bit {i}");
            bytes[i / 8] ^= 1 << (i % 8);
        }
        assert!(!is_sound(&bytes[..100], sum));
        bytes.push(0);
        assert!(!is_sound(&bytes, sum));
        assert!(is_sound(b"a", 0xaf63_dc4c_8601_ec8c), "the older sum");
    }
}
