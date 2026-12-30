//! Eight numbers that are worked on at once. A compiler finds such chances in loops only now and then, and whether a
//! pixel takes 40 steps or 200 decides if a computer without a graphics card can play. Code is written once, for any
//! `Wide`, and made twice: for processors that know AVX2, and for all others.
use std::ops::{Add, Div, Mul, Neg, Sub};

pub(crate) const LANES: usize = 8;

pub(crate) trait Wide: Copy + Add<Output = Self> + Sub<Output = Self> + Mul<Output = Self> + Div<Output = Self> + Neg<Output = Self> {
    /// Eight whole numbers.
    type Whole: Copy;
    /// Yes or no for each lane.
    type Is: Copy;

    fn all(v: f32) -> Self;
    fn from(v: [f32; LANES]) -> Self;
    fn load(from: &[f32]) -> Self;
    fn store(self, to: &mut [f32]);
    /// 0, 1, 2 and so on.
    fn count() -> Self {
        Self::from([0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0])
    }
    fn array(self) -> [f32; LANES] {
        let mut out = [0.0; LANES];
        self.store(&mut out);
        out
    }
    /// `self * by + to`.
    fn times_plus(self, by: Self, to: Self) -> Self;
    fn root(self) -> Self;
    /// The larger ones. What is no number becomes `other`.
    fn more(self, other: Self) -> Self;
    fn less(self, other: Self) -> Self;
    fn size(self) -> Self;
    fn at_least(self, other: Self) -> Self::Is;
    fn above(self, other: Self) -> Self::Is;
    fn both(a: Self::Is, b: Self::Is) -> Self::Is;
    fn any(is: Self::Is) -> bool;
    fn pick(is: Self::Is, yes: Self, no: Self) -> Self;
    /// What is before the point, for numbers that fit.
    fn cut(self) -> Self::Whole;
    fn of_whole(v: Self::Whole) -> Self;
    fn whole_all(v: i32) -> Self::Whole;
    fn whole_from(v: [i32; LANES]) -> Self::Whole;
    fn whole_add(a: Self::Whole, b: Self::Whole) -> Self::Whole;
    fn whole_mul(a: Self::Whole, b: Self::Whole) -> Self::Whole;
    fn whole_or(a: Self::Whole, b: Self::Whole) -> Self::Whole;
    fn whole_and(a: Self::Whole, b: Self::Whole) -> Self::Whole;
    fn whole_shift<const BY: i32>(a: Self::Whole) -> Self::Whole;
    fn whole_array(a: Self::Whole) -> [i32; LANES];
    /// Where they aren't below 0.
    fn not_below(a: Self::Whole) -> Self::Is;
    /// Puts `v` where `is` says so.
    fn store_whole(is: Self::Is, v: Self::Whole, to: &mut [u32]);
    fn exp2_whole(n: Self::Whole) -> Self;
    /// The four numbers of each of these pixels: all reds, all greens and so on. A place beyond the list reads another.
    #[inline(always)]
    fn four(pixels: &[[f32; 4]], at: Self::Whole) -> [Self; 4] {
        let mut out = [[0.0; LANES]; 4];
        for (k, i) in Self::whole_array(at).into_iter().enumerate() {
            let p = &pixels[(i as usize).min(pixels.len() - 1)];
            (out[0][k], out[1][k], out[2][k], out[3][k]) = (p[0], p[1], p[2], p[3]);
        }
        out.map(Self::from)
    }
    /// The first three bytes of each of these pixels. A place beyond the list reads another.
    fn texels(pixels: &[u32], at: Self::Whole) -> [Self; 3];
    /// The power of 2 in a number above 0, and the rest from 1 to 2.
    fn parts(self) -> (Self, Self);

    /// 2 to the power of something, right to about one part in 9000.
    #[inline(always)]
    fn exp2(self) -> Self {
        let v = self.more(Self::all(-126.0)).less(Self::all(126.0)) + Self::all(127.0);
        let n = v.cut();
        let f = v - Self::of_whole(n);
        let part = f.times_plus(Self::all(0.078_228_2), Self::all(0.226_269_8)).times_plus(f, Self::all(0.695_502)).times_plus(f, Self::all(1.0));
        part * Self::exp2_whole(n)
    }

    /// The logarithm to 2 of something above 0, right to about 0.00003.
    #[inline(always)]
    fn log2(self) -> Self {
        let (n, m) = self.parts();
        let m = m - Self::all(1.0);
        let c = |v| Self::all(v);
        let sum = m.times_plus(c(0.044_004_7), c(-0.190_319)).times_plus(m, c(0.412_344_2)).times_plus(m, c(-0.707_770_2)).times_plus(m, c(1.441_740_3));
        sum.times_plus(m, n)
    }

    /// 0 below `from`, 1 above `to`, and smooth between.
    #[inline(always)]
    fn step(self, from: f32, to: f32) -> Self {
        let t = ((self - Self::all(from)) * Self::all(1.0 / (to - from))).more(Self::all(0.0)).less(Self::all(1.0));
        t * t * (Self::all(3.0) - t - t)
    }

    /// `self` at 0 and `other` at 1.
    #[inline(always)]
    fn mix(self, other: Self, part: Self) -> Self {
        (other - self).times_plus(part, self)
    }

    #[inline(always)]
    fn dot(a: [Self; 3], b: [Self; 3]) -> Self {
        a[0].times_plus(b[0], a[1].times_plus(b[1], a[2] * b[2]))
    }
}

/// For any processor.
#[derive(Clone, Copy)]
pub(crate) struct Plain8([f32; LANES]);

macro_rules! each {
    ($k:ident => $made:expr) => {{
        let mut out = [Default::default(); LANES];
        let mut $k = 0;
        while $k < LANES {
            out[$k] = $made;
            $k += 1;
        }
        out
    }};
}

macro_rules! sums {
    ($($name:ident $word:ident $sign:tt $fast:ident),*) => {$(
        impl $name for Plain8 {
            type Output = Self;
            #[inline(always)]
            fn $word(self, o: Self) -> Self {
                Self(each!(k => self.0[k] $sign o.0[k]))
            }
        }
        #[cfg(all(target_arch = "x86_64", not(feature = "rattle")))]
        impl $name for avx::Avx8 {
            type Output = Self;
            #[inline(always)]
            fn $word(self, o: Self) -> Self {
                // SAFETY: only code for processors with AVX2 uses this type, see `run`.
                Self(unsafe { std::arch::x86_64::$fast(self.0, o.0) })
            }
        }
    )*};
}
sums!(Add add + _mm256_add_ps, Sub sub - _mm256_sub_ps, Mul mul * _mm256_mul_ps, Div div / _mm256_div_ps);

impl Neg for Plain8 {
    type Output = Self;
    #[inline(always)]
    fn neg(self) -> Self {
        Self(each!(k => -self.0[k]))
    }
}

impl Wide for Plain8 {
    type Whole = [i32; LANES];
    type Is = [bool; LANES];

    #[inline(always)]
    fn all(v: f32) -> Self {
        Self([v; LANES])
    }
    #[inline(always)]
    fn from(v: [f32; LANES]) -> Self {
        Self(v)
    }
    #[inline(always)]
    fn load(from: &[f32]) -> Self {
        let from = &from[..LANES];
        Self(each!(k => from[k]))
    }
    #[inline(always)]
    fn store(self, to: &mut [f32]) {
        to[..LANES].copy_from_slice(&self.0);
    }
    #[inline(always)]
    fn times_plus(self, by: Self, to: Self) -> Self {
        Self(each!(k => self.0[k] * by.0[k] + to.0[k]))
    }
    #[inline(always)]
    fn root(self) -> Self {
        Self(each!(k => self.0[k].sqrt()))
    }
    #[inline(always)]
    fn more(self, o: Self) -> Self {
        Self(each!(k => if self.0[k] > o.0[k] { self.0[k] } else { o.0[k] }))
    }
    #[inline(always)]
    fn less(self, o: Self) -> Self {
        Self(each!(k => if self.0[k] < o.0[k] { self.0[k] } else { o.0[k] }))
    }
    #[inline(always)]
    fn size(self) -> Self {
        Self(each!(k => self.0[k].abs()))
    }
    #[inline(always)]
    fn at_least(self, o: Self) -> [bool; LANES] {
        each!(k => self.0[k] >= o.0[k])
    }
    #[inline(always)]
    fn above(self, o: Self) -> [bool; LANES] {
        each!(k => self.0[k] > o.0[k])
    }
    #[inline(always)]
    fn both(a: [bool; LANES], b: [bool; LANES]) -> [bool; LANES] {
        each!(k => a[k] & b[k])
    }
    #[inline(always)]
    fn any(is: [bool; LANES]) -> bool {
        is.iter().any(|i| *i)
    }
    #[inline(always)]
    fn pick(is: [bool; LANES], yes: Self, no: Self) -> Self {
        Self(each!(k => if is[k] { yes.0[k] } else { no.0[k] }))
    }
    #[inline(always)]
    fn cut(self) -> [i32; LANES] {
        each!(k => self.0[k] as i32)
    }
    #[inline(always)]
    fn of_whole(v: [i32; LANES]) -> Self {
        Self(each!(k => v[k] as f32))
    }
    #[inline(always)]
    fn whole_all(v: i32) -> [i32; LANES] {
        [v; LANES]
    }
    #[inline(always)]
    fn whole_from(v: [i32; LANES]) -> [i32; LANES] {
        v
    }
    #[inline(always)]
    fn whole_add(a: [i32; LANES], b: [i32; LANES]) -> [i32; LANES] {
        each!(k => a[k].wrapping_add(b[k]))
    }
    #[inline(always)]
    fn whole_mul(a: [i32; LANES], b: [i32; LANES]) -> [i32; LANES] {
        each!(k => a[k].wrapping_mul(b[k]))
    }
    #[inline(always)]
    fn whole_or(a: [i32; LANES], b: [i32; LANES]) -> [i32; LANES] {
        each!(k => a[k] | b[k])
    }
    #[inline(always)]
    fn whole_and(a: [i32; LANES], b: [i32; LANES]) -> [i32; LANES] {
        each!(k => a[k] & b[k])
    }
    #[inline(always)]
    fn texels(pixels: &[u32], at: [i32; LANES]) -> [Self; 3] {
        let all: [u32; LANES] = each!(k => pixels[(at[k] as usize).min(pixels.len() - 1)]);
        [Self(each!(k => (all[k] & 255) as f32)), Self(each!(k => (all[k] >> 8 & 255) as f32)), Self(each!(k => (all[k] >> 16 & 255) as f32))]
    }
    #[inline(always)]
    fn whole_shift<const BY: i32>(a: [i32; LANES]) -> [i32; LANES] {
        each!(k => a[k] << BY)
    }
    #[inline(always)]
    fn whole_array(a: [i32; LANES]) -> [i32; LANES] {
        a
    }
    #[inline(always)]
    fn not_below(a: [i32; LANES]) -> [bool; LANES] {
        each!(k => a[k] >= 0)
    }
    #[inline(always)]
    fn store_whole(is: [bool; LANES], v: [i32; LANES], to: &mut [u32]) {
        for (k, to) in to[..LANES].iter_mut().enumerate() {
            *to = if is[k] { v[k] as u32 } else { *to };
        }
    }
    #[inline(always)]
    fn exp2_whole(n: [i32; LANES]) -> Self {
        Self(each!(k => f32::from_bits((n[k] as u32) << 23)))
    }
    #[inline(always)]
    fn parts(self) -> (Self, Self) {
        (Self(each!(k => ((self.0[k].to_bits() >> 23) as i32 - 127) as f32)), Self(each!(k => f32::from_bits(self.0[k].to_bits() & 0x7f_ffff | 0x3f80_0000))))
    }
}

#[cfg(all(target_arch = "x86_64", not(feature = "rattle")))]
pub(crate) mod avx {
    use super::{Wide, LANES};
    use std::arch::x86_64::*;

    /// For processors that know AVX2 and FMA. Only `run` may make code with it: that is what every `unsafe` here relies on.
    #[derive(Clone, Copy)]
    pub(crate) struct Avx8(pub(super) __m256);

    impl std::ops::Neg for Avx8 {
        type Output = Self;
        #[inline(always)]
        fn neg(self) -> Self {
            Self(unsafe { _mm256_xor_ps(self.0, _mm256_set1_ps(-0.0)) })
        }
    }

    impl Wide for Avx8 {
        type Whole = __m256i;
        type Is = __m256;

        #[inline(always)]
        fn all(v: f32) -> Self {
            Self(unsafe { _mm256_set1_ps(v) })
        }
        #[inline(always)]
        fn from(v: [f32; LANES]) -> Self {
            Self(unsafe { _mm256_loadu_ps(v.as_ptr()) })
        }
        #[inline(always)]
        fn load(from: &[f32]) -> Self {
            Self(unsafe { _mm256_loadu_ps(from[..LANES].as_ptr()) })
        }
        #[inline(always)]
        fn store(self, to: &mut [f32]) {
            unsafe { _mm256_storeu_ps(to[..LANES].as_mut_ptr(), self.0) }
        }
        #[inline(always)]
        fn times_plus(self, by: Self, to: Self) -> Self {
            Self(unsafe { _mm256_fmadd_ps(self.0, by.0, to.0) })
        }
        #[inline(always)]
        fn root(self) -> Self {
            Self(unsafe { _mm256_sqrt_ps(self.0) })
        }
        #[inline(always)]
        fn more(self, o: Self) -> Self {
            Self(unsafe { _mm256_max_ps(self.0, o.0) })
        }
        #[inline(always)]
        fn less(self, o: Self) -> Self {
            Self(unsafe { _mm256_min_ps(self.0, o.0) })
        }
        #[inline(always)]
        fn size(self) -> Self {
            Self(unsafe { _mm256_andnot_ps(_mm256_set1_ps(-0.0), self.0) })
        }
        #[inline(always)]
        fn at_least(self, o: Self) -> __m256 {
            unsafe { _mm256_cmp_ps::<_CMP_GE_OQ>(self.0, o.0) }
        }
        #[inline(always)]
        fn above(self, o: Self) -> __m256 {
            unsafe { _mm256_cmp_ps::<_CMP_GT_OQ>(self.0, o.0) }
        }
        #[inline(always)]
        fn both(a: __m256, b: __m256) -> __m256 {
            unsafe { _mm256_and_ps(a, b) }
        }
        #[inline(always)]
        fn any(is: __m256) -> bool {
            unsafe { _mm256_movemask_ps(is) != 0 }
        }
        #[inline(always)]
        fn pick(is: __m256, yes: Self, no: Self) -> Self {
            Self(unsafe { _mm256_blendv_ps(no.0, yes.0, is) })
        }
        #[inline(always)]
        fn cut(self) -> __m256i {
            unsafe { _mm256_cvttps_epi32(self.0) }
        }
        #[inline(always)]
        fn of_whole(v: __m256i) -> Self {
            Self(unsafe { _mm256_cvtepi32_ps(v) })
        }
        #[inline(always)]
        fn whole_all(v: i32) -> __m256i {
            unsafe { _mm256_set1_epi32(v) }
        }
        #[inline(always)]
        fn whole_from(v: [i32; LANES]) -> __m256i {
            unsafe { _mm256_loadu_si256(v.as_ptr().cast()) }
        }
        #[inline(always)]
        fn whole_add(a: __m256i, b: __m256i) -> __m256i {
            unsafe { _mm256_add_epi32(a, b) }
        }
        #[inline(always)]
        fn whole_mul(a: __m256i, b: __m256i) -> __m256i {
            unsafe { _mm256_mullo_epi32(a, b) }
        }
        #[inline(always)]
        fn whole_or(a: __m256i, b: __m256i) -> __m256i {
            unsafe { _mm256_or_si256(a, b) }
        }
        #[inline(always)]
        fn whole_and(a: __m256i, b: __m256i) -> __m256i {
            unsafe { _mm256_and_si256(a, b) }
        }
        #[inline(always)]
        fn texels(pixels: &[u32], at: __m256i) -> [Self; 3] {
            assert!(!pixels.is_empty());
            // SAFETY: this kind is used only where the processor knows AVX2, and no place is beyond the last pixel.
            unsafe {
                let last = _mm256_set1_epi32(pixels.len().min(1 << 30) as i32 - 1);
                let all = _mm256_i32gather_epi32::<4>(pixels.as_ptr().cast(), _mm256_min_epu32(at, last));
                let byte = _mm256_set1_epi32(255);
                let get = |v: __m256i| Avx8(_mm256_cvtepi32_ps(_mm256_and_si256(v, byte)));
                [get(all), get(_mm256_srli_epi32::<8>(all)), get(_mm256_srli_epi32::<16>(all))]
            }
        }
        #[inline(always)]
        fn whole_shift<const BY: i32>(a: __m256i) -> __m256i {
            unsafe { _mm256_slli_epi32::<BY>(a) }
        }
        #[inline(always)]
        fn whole_array(a: __m256i) -> [i32; LANES] {
            let mut out = [0; LANES];
            unsafe { _mm256_storeu_si256(out.as_mut_ptr().cast(), a) };
            out
        }
        #[inline(always)]
        fn not_below(a: __m256i) -> __m256 {
            unsafe { _mm256_castsi256_ps(_mm256_cmpgt_epi32(a, _mm256_set1_epi32(-1))) }
        }
        #[inline(always)]
        fn store_whole(is: __m256, v: __m256i, to: &mut [u32]) {
            unsafe { _mm256_maskstore_epi32(to[..LANES].as_mut_ptr().cast(), _mm256_castps_si256(is), v) }
        }
        #[inline(always)]
        fn four(pixels: &[[f32; 4]], at: __m256i) -> [Self; 4] {
            // SAFETY: this kind is used only where the processor knows AVX2, and no place is beyond the last pixel.
            unsafe {
                let last = _mm256_set1_epi32(pixels.len().clamp(1, 1 << 30) as i32 - 1);
                assert!(!pixels.is_empty());
                let mut all = [0u32; LANES];
                _mm256_storeu_si256(all.as_mut_ptr().cast(), _mm256_min_epu32(at, last));
                let get = |k: usize| _mm_loadu_ps(pixels.as_ptr().add(all[k] as usize).cast());
                let pair = |k: usize| _mm256_insertf128_ps::<1>(_mm256_castps128_ps256(get(k)), get(k + 4));
                let (a, b, c, d) = (pair(0), pair(1), pair(2), pair(3));
                let (ab, cd) = (_mm256_unpacklo_ps(a, b), _mm256_unpacklo_ps(c, d));
                let (ef, gh) = (_mm256_unpackhi_ps(a, b), _mm256_unpackhi_ps(c, d));
                [
                    Avx8(_mm256_shuffle_ps::<0x44>(ab, cd)),
                    Avx8(_mm256_shuffle_ps::<0xee>(ab, cd)),
                    Avx8(_mm256_shuffle_ps::<0x44>(ef, gh)),
                    Avx8(_mm256_shuffle_ps::<0xee>(ef, gh)),
                ]
            }
        }
        #[inline(always)]
        fn exp2_whole(n: __m256i) -> Self {
            Self(unsafe { _mm256_castsi256_ps(_mm256_slli_epi32::<23>(n)) })
        }
        #[inline(always)]
        fn parts(self) -> (Self, Self) {
            unsafe {
                let bits = _mm256_castps_si256(self.0);
                let n = _mm256_sub_epi32(_mm256_srli_epi32::<23>(bits), _mm256_set1_epi32(127));
                let m = _mm256_or_si256(_mm256_and_si256(bits, _mm256_set1_epi32(0x7f_ffff)), _mm256_set1_epi32(0x3f80_0000));
                (Self(_mm256_cvtepi32_ps(n)), Self(_mm256_castsi256_ps(m)))
            }
        }
    }
}

/// Something that can be done with any kind of lanes.
pub(crate) trait Job {
    type Out;
    fn run<W: Wide>(self) -> Self::Out;
}

/// Does it with the widest lanes that this processor has.
pub(crate) fn run<J: Job>(job: J) -> J::Out {
    #[cfg(all(target_arch = "x86_64", not(feature = "rattle")))]
    {
        #[target_feature(enable = "avx2,fma")]
        unsafe fn fast<J: Job>(job: J) -> J::Out {
            job.run::<avx::Avx8>()
        }
        if std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma") {
            // SAFETY: the processor has just said that it knows these.
            return unsafe { fast(job) };
        }
    }
    job.run::<Plain8>()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Check;
    impl Job for Check {
        type Out = Vec<[f32; LANES]>;
        #[inline(always)]
        fn run<W: Wide>(self) -> Self::Out {
            let mut out = Vec::new();
            for i in 0..400 {
                let x = W::count().times_plus(W::all(0.013), W::all(i as f32 * 0.1 - 20.0));
                let up = x.exp2();
                let mut ids = [7u32; LANES];
                W::store_whole(W::not_below((x * W::all(100.0)).cut()), W::whole_all(3), &mut ids);
                let pixels: Vec<[f32; 4]> = (0..9).map(|i| [0.0, 1.0, 2.0, 3.0].map(|n| i as f32 * 10.0 + n)).collect();
                let four = W::four(&pixels, W::whole_from([3, 0, 8, 1, 2, 7, 5, 99]));
                assert_eq!(four.map(|v| v.array()[2]), [80.0, 81.0, 82.0, 83.0]);
                assert_eq!(four[1].array(), [31.0, 1.0, 81.0, 11.0, 21.0, 71.0, 51.0, 81.0]);
                let bytes: Vec<u32> = (0..9).map(|i| i * 0x0302_0a01).collect();
                let three = W::texels(&bytes, W::whole_from([3, 0, 8, 1, 2, 7, 5, 99]));
                assert_eq!(three.map(|v| v.array()[2]), [8.0, 80.0, 16.0]);
                assert_eq!(three[1].array(), [30.0, 0.0, 80.0, 10.0, 20.0, 70.0, 50.0, 80.0]);
                assert_eq!(W::whole_array(W::whole_and(W::whole_from([3, -1, 8, 17, -2, 7, 5, 99]), W::whole_all(15))), [3, 15, 8, 1, 14, 7, 5, 3]);
                out.extend([up.array(), up.log2().array(), x.step(-3.0, 5.0).array(), x.size().root().array(), W::pick(x.above(-x), x, W::all(9.0)).array(), ids.map(|i| i as f32)]);
            }
            out
        }
    }

    #[test]
    fn both_kinds_of_lanes_say_the_same_and_it_is_true() {
        let (fast, slow) = (run(Check), Check.run::<Plain8>());
        for (i, (a, b)) in fast.iter().zip(&slow).enumerate() {
            assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() <= a.abs() * 1e-5 + 1e-5), "{i}: {a:?} {b:?}");
        }
        for (i, some) in slow.chunks_exact(6).enumerate() {
            let x = i as f32 * 0.1 - 20.0;
            assert!((some[0][0] / x.exp2() - 1.0).abs() < 2e-4, "2^{x} {}", some[0][0]);
            assert!((some[1][0] - x).abs() < 4e-4, "{x} {}", some[1][0]);
            assert_eq!(some[4][0], if x > 0.0 { x } else { 9.0 });
            assert_eq!(some[5][0], if (x * 100.0) as i32 >= 0 { 3.0 } else { 7.0 }, "{x}");
        }
    }
}
