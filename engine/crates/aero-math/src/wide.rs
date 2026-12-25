//! Eight numbers at a time. Keep data in separate arrays of x, y and z, and use these in hot loops.
//!
//! Rattle has `std::simd`, and stable Rust has `core::arch`. Everything else in the engine uses only this file.
#[cfg(not(feature = "rattle"))]
mod back {
    use core::arch::x86_64::*;

    pub type F = __m256;
    pub type I = __m256i;
    pub type M = __m256;

    macro_rules! ops {
        ($($name:ident($($arg:ident: $type:ty),*) -> $out:ty = $body:expr;)*) => {
            $(#[inline(always)] pub fn $name($($arg: $type),*) -> $out {
                // Sound because the workspace always builds for x86-64-v3.
                unsafe { $body }
            })*
        };
    }

    ops! {
        splat(v: f32) -> F = _mm256_set1_ps(v);
        load(a: &[f32; 8]) -> F = _mm256_loadu_ps(a.as_ptr());
        store(v: F, a: &mut [f32; 8]) -> () = _mm256_storeu_ps(a.as_mut_ptr(), v);
        add(a: F, b: F) -> F = _mm256_add_ps(a, b);
        sub(a: F, b: F) -> F = _mm256_sub_ps(a, b);
        mul(a: F, b: F) -> F = _mm256_mul_ps(a, b);
        div(a: F, b: F) -> F = _mm256_div_ps(a, b);
        min(a: F, b: F) -> F = _mm256_min_ps(a, b);
        max(a: F, b: F) -> F = _mm256_max_ps(a, b);
        sqrt(a: F) -> F = _mm256_sqrt_ps(a);
        lt(a: F, b: F) -> M = _mm256_cmp_ps::<_CMP_LT_OQ>(a, b);
        le(a: F, b: F) -> M = _mm256_cmp_ps::<_CMP_LE_OQ>(a, b);
        select(m: M, a: F, b: F) -> F = _mm256_blendv_ps(b, a, m);
        bits(m: M) -> u8 = _mm256_movemask_ps(m) as u8;
        and(a: M, b: M) -> M = _mm256_and_ps(a, b);
        or(a: M, b: M) -> M = _mm256_or_ps(a, b);
        isplat(v: i32) -> I = _mm256_set1_epi32(v);
        iload(a: &[i32; 8]) -> I = _mm256_loadu_si256(a.as_ptr() as *const I);
        istore(v: I, a: &mut [i32; 8]) -> () = _mm256_storeu_si256(a.as_mut_ptr() as *mut I, v);
        iadd(a: I, b: I) -> I = _mm256_add_epi32(a, b);
        isub(a: I, b: I) -> I = _mm256_sub_epi32(a, b);
        imul(a: I, b: I) -> I = _mm256_mullo_epi32(a, b);
        ieq(a: I, b: I) -> M = _mm256_castsi256_ps(_mm256_cmpeq_epi32(a, b));
        ilt(a: I, b: I) -> M = _mm256_castsi256_ps(_mm256_cmpgt_epi32(b, a));
    }
}

#[cfg(feature = "rattle")]
mod back {
    use std::simd::prelude::*;
    use std::simd::StdFloat;

    pub type F = f32x8;
    pub type I = i32x8;
    pub type M = mask32x8;

    macro_rules! ops {
        ($($name:ident($($arg:ident: $type:ty),*) -> $out:ty = $body:expr;)*) => {
            $(#[inline(always)] pub fn $name($($arg: $type),*) -> $out { $body })*
        };
    }

    ops! {
        splat(v: f32) -> F = F::splat(v);
        load(a: &[f32; 8]) -> F = F::from_array(*a);
        store(v: F, a: &mut [f32; 8]) -> () = { *a = v.to_array(); };
        add(a: F, b: F) -> F = a + b;
        sub(a: F, b: F) -> F = a - b;
        mul(a: F, b: F) -> F = a * b;
        div(a: F, b: F) -> F = a / b;
        min(a: F, b: F) -> F = a.simd_lt(b).select(a, b);
        max(a: F, b: F) -> F = b.simd_lt(a).select(a, b);
        sqrt(a: F) -> F = a.sqrt();
        lt(a: F, b: F) -> M = a.simd_lt(b);
        le(a: F, b: F) -> M = a.simd_le(b);
        select(m: M, a: F, b: F) -> F = m.select(a, b);
        bits(m: M) -> u8 = m.to_bitmask() as u8;
        and(a: M, b: M) -> M = a & b;
        or(a: M, b: M) -> M = a | b;
        isplat(v: i32) -> I = I::splat(v);
        iload(a: &[i32; 8]) -> I = I::from_array(*a);
        istore(v: I, a: &mut [i32; 8]) -> () = { *a = v.to_array(); };
        iadd(a: I, b: I) -> I = a + b;
        isub(a: I, b: I) -> I = a - b;
        imul(a: I, b: I) -> I = a * b;
        ieq(a: I, b: I) -> M = a.simd_eq(b);
        ilt(a: I, b: I) -> M = a.simd_lt(b);
    }
}

use std::ops::{Add, AddAssign, BitAnd, BitOr, Div, Mul, MulAssign, Neg, Sub, SubAssign};

/// Eight `f32`.
#[derive(Clone, Copy)]
pub struct F32x8(back::F);
/// Eight `i32`. Arithmetic wraps.
#[derive(Clone, Copy)]
pub struct I32x8(back::I);
/// Eight yes-or-no answers from a comparison.
#[derive(Clone, Copy)]
pub struct M32x8(back::M);

impl F32x8 {
    #[inline(always)]
    pub fn splat(v: f32) -> Self {
        Self(back::splat(v))
    }
    #[inline(always)]
    pub fn new(a: [f32; 8]) -> Self {
        Self(back::load(&a))
    }
    /// The first eight of a slice, which must have that many.
    #[inline(always)]
    pub fn load(from: &[f32]) -> Self {
        let mut a = [0.0; 8];
        a.copy_from_slice(&from[..8]);
        Self(back::load(&a))
    }
    #[inline(always)]
    pub fn store(self, to: &mut [f32]) {
        to[..8].copy_from_slice(&self.to_array());
    }
    #[inline(always)]
    pub fn to_array(self) -> [f32; 8] {
        let mut a = [0.0; 8];
        back::store(self.0, &mut a);
        a
    }
    /// If either is NaN, gives `o`.
    #[inline(always)]
    pub fn min(self, o: Self) -> Self {
        Self(back::min(self.0, o.0))
    }
    /// If either is NaN, gives `o`.
    #[inline(always)]
    pub fn max(self, o: Self) -> Self {
        Self(back::max(self.0, o.0))
    }
    #[inline(always)]
    pub fn sqrt(self) -> Self {
        Self(back::sqrt(self.0))
    }
    #[inline(always)]
    pub fn lt(self, o: Self) -> M32x8 {
        M32x8(back::lt(self.0, o.0))
    }
    #[inline(always)]
    pub fn le(self, o: Self) -> M32x8 {
        M32x8(back::le(self.0, o.0))
    }
    /// All eight added, in order.
    pub fn sum(self) -> f32 {
        let a = self.to_array();
        a[0] + a[1] + a[2] + a[3] + a[4] + a[5] + a[6] + a[7]
    }
}

impl M32x8 {
    /// For each lane, `a` where this is true and `b` where it isn't.
    #[inline(always)]
    pub fn select(self, a: F32x8, b: F32x8) -> F32x8 {
        F32x8(back::select(self.0, a.0, b.0))
    }
    /// The lowest bit is the first lane.
    #[inline(always)]
    pub fn bits(self) -> u8 {
        back::bits(self.0)
    }
    #[inline(always)]
    pub fn any(self) -> bool {
        self.bits() != 0
    }
}

impl I32x8 {
    #[inline(always)]
    pub fn splat(v: i32) -> Self {
        Self(back::isplat(v))
    }
    #[inline(always)]
    pub fn new(a: [i32; 8]) -> Self {
        Self(back::iload(&a))
    }
    #[inline(always)]
    pub fn to_array(self) -> [i32; 8] {
        let mut a = [0; 8];
        back::istore(self.0, &mut a);
        a
    }
    #[inline(always)]
    pub fn eq(self, o: Self) -> M32x8 {
        M32x8(back::ieq(self.0, o.0))
    }
    #[inline(always)]
    pub fn lt(self, o: Self) -> M32x8 {
        M32x8(back::ilt(self.0, o.0))
    }
}

macro_rules! operators {
    ($($type:ident $trait:ident $method:ident $back:ident;)*) => {
        $(impl $trait for $type {
            type Output = Self;
            #[inline(always)]
            fn $method(self, o: Self) -> Self {
                Self(back::$back(self.0, o.0))
            }
        })*
    };
}

operators! {
    F32x8 Add add add;
    F32x8 Sub sub sub;
    F32x8 Mul mul mul;
    F32x8 Div div div;
    I32x8 Add add iadd;
    I32x8 Sub sub isub;
    I32x8 Mul mul imul;
    M32x8 BitAnd bitand and;
    M32x8 BitOr bitor or;
}

impl Neg for F32x8 {
    type Output = Self;
    #[inline(always)]
    fn neg(self) -> Self {
        self * Self::splat(-1.0)
    }
}
impl AddAssign for F32x8 {
    #[inline(always)]
    fn add_assign(&mut self, o: Self) {
        *self = *self + o;
    }
}
impl SubAssign for F32x8 {
    #[inline(always)]
    fn sub_assign(&mut self, o: Self) {
        *self = *self - o;
    }
}
impl MulAssign for F32x8 {
    #[inline(always)]
    fn mul_assign(&mut self, o: Self) {
        *self = *self * o;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lanes() {
        let a = F32x8::new([1.0, -2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 9.0]);
        let zero = F32x8::splat(0.0);
        assert_eq!((a * a + a).sum(), 221.0 + 33.0);
        assert_eq!(a.lt(zero).bits(), 2);
        assert_eq!(a.lt(zero).select(zero, a).sum(), 35.0);
        assert_eq!((a * a).sqrt().to_array()[1], 2.0);
        assert_eq!((a.max(zero).sum(), a.min(zero).sum(), (-a).sum()), (35.0, -2.0, -33.0));
        let i = I32x8::new([1, 2, 3, 4, 5, 6, 7, i32::MAX]);
        assert_eq!((i + I32x8::splat(1)).to_array()[7], i32::MIN);
        assert_eq!((i.lt(I32x8::splat(3)).bits(), i.eq(I32x8::splat(3)).bits()), (3, 4));
    }

    #[test]
    fn not_a_number() {
        let (n, one) = (F32x8::splat(f32::NAN), F32x8::splat(1.0));
        assert_eq!((n.min(one).sum(), n.max(one).sum(), n.lt(one).bits()), (8.0, 8.0, 0));
        assert!(one.min(n).sum().is_nan());
    }
}
