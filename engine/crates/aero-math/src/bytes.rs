//! Lists of numbers as bytes and back, the lowest byte first.

/// Writes numbers behind what is in the list already: `put_all(&mut out, &heights, f32::to_le_bytes)`.
pub fn put_all<T: Copy, const N: usize>(out: &mut Vec<u8>, all: &[T], bytes: impl Fn(T) -> [u8; N]) {
    out.reserve(all.len() * N);
    // In pieces that stay close to the processor, so that the list isn't filled with zeros first.
    let mut piece = [[0; N]; 256];
    for some in all.chunks(256) {
        piece.iter_mut().zip(some).for_each(|(to, from)| *to = bytes(*from));
        out.extend_from_slice(piece[..some.len()].as_flattened());
    }
}

/// Reads numbers until the bytes end: `take_all(&bytes, f32::from_le_bytes)`. What is less than one is left out.
pub fn take_all<T, const N: usize>(bytes: &[u8], number: impl Fn([u8; N]) -> T) -> Vec<T> {
    bytes.as_chunks::<N>().0.iter().map(|b| number(*b)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        for count in [0u32, 1, 255, 256, 257, 1000] {
            let all: Vec<f32> = (0..count).map(|i| i as f32 * 1.5 - 7.0).collect();
            let mut out = vec![9];
            put_all(&mut out, &all, f32::to_le_bytes);
            assert!(out.len() == all.len() * 4 + 1 && out[0] == 9);
            assert_eq!(take_all(&out[1..], f32::from_le_bytes), all);
        }
        assert_eq!(take_all(&[1, 0, 0, 0, 5, 6], u32::from_le_bytes), [1]);
    }
}
