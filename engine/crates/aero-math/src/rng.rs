use crate::{sin_cos, Vec3};

/// Repeatable random numbers. The same seed always gives the same ones. Not for secrets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rng {
    state: u64,
}

impl Rng {
    pub const fn new(seed: u64) -> Self {
        Self { state: seed }
    }
    pub fn u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    pub fn u32(&mut self) -> u32 {
        (self.u64() >> 32) as u32
    }
    /// From 0 up to but not including `end`, or 0 if `end` is 0.
    pub fn below(&mut self, end: u32) -> u32 {
        ((self.u32() as u64 * end as u64) >> 32) as u32
    }
    /// From 0 up to but not including 1.
    pub fn f32(&mut self) -> f32 {
        (self.u64() >> 40) as f32 / 16_777_216.0
    }
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f32()
    }
    pub fn chance(&mut self, p: f32) -> bool {
        self.f32() < p
    }
    /// An even spread of directions.
    pub fn direction(&mut self) -> Vec3 {
        let z = self.range(-1.0, 1.0);
        let r = (1.0 - z * z).max(0.0).sqrt();
        let (s, c) = sin_cos(self.f32() * crate::TAU);
        Vec3::new(r * c, r * s, z)
    }
}

/// Mixes the bits of a number, for hash tables and noise.
pub fn hash(x: u32) -> u32 {
    let mut x = x.wrapping_mul(0x9e37_79b1);
    x = (x ^ (x >> 15)).wrapping_mul(0x85eb_ca77);
    x = (x ^ (x >> 13)).wrapping_mul(0xc2b2_ae3d);
    x ^ (x >> 16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spreads_evenly() {
        let mut rng = Rng::new(7);
        let mut counts = [0; 10];
        let mut sum = Vec3::ZERO;
        for _ in 0..100_000 {
            counts[rng.below(10) as usize] += 1;
            sum += rng.direction();
        }
        assert!(counts.iter().all(|c| (9_500..10_500).contains(c)));
        assert!(sum.length() < 1_000.0);
        assert_eq!(Rng::new(1).u64(), Rng::new(1).u64());
    }
}
