//! Our own versions, because each compiler's library rounds these differently and that would break replays.
//! They compute in `f64` and round once, so most results are the closest `f32`.
use std::f64::consts::{FRAC_PI_2, LN_2, PI};

/// The angle within its quarter turn, and which quarter that is.
fn quarter(x: f64) -> (f64, i64) {
    let k = (x / FRAC_PI_2 + if x < 0.0 { -0.5 } else { 0.5 }) as i64;
    (x - k as f64 * FRAC_PI_2, k & 3)
}

fn sin_small(x: f64) -> f64 {
    let s = x * x;
    x * (1.0 + s * (-1.0 / 6.0 + s * (1.0 / 120.0 + s * (-1.0 / 5040.0 + s * (1.0 / 362880.0 - s / 39916800.0)))))
}

fn cos_small(x: f64) -> f64 {
    let s = x * x;
    1.0 + s * (-0.5 + s * (1.0 / 24.0 + s * (-1.0 / 720.0 + s * (1.0 / 40320.0 + s * (-1.0 / 3628800.0 + s / 479001600.0)))))
}

pub fn sin_cos(x: f32) -> (f32, f32) {
    let (r, k) = quarter(x as f64);
    let (s, c) = (sin_small(r), cos_small(r));
    let (s, c) = match k {
        0 => (s, c),
        1 => (c, -s),
        2 => (-s, -c),
        _ => (-c, s),
    };
    (s as f32, c as f32)
}

pub fn sin(x: f32) -> f32 {
    sin_cos(x).0
}

pub fn cos(x: f32) -> f32 {
    sin_cos(x).1
}

pub fn tan(x: f32) -> f32 {
    let (r, k) = quarter(x as f64);
    let (s, c) = (sin_small(r), cos_small(r));
    if k & 1 == 0 { (s / c) as f32 } else { (-c / s) as f32 }
}

/// For any `x >= 0`. Halves the angle twice, so that the series ends quickly.
fn atan(x: f64) -> f64 {
    let (x, flip) = if x > 1.0 { (1.0 / x, true) } else { (x, false) };
    let x = x / (1.0 + (1.0 + x * x).sqrt());
    let x = x / (1.0 + (1.0 + x * x).sqrt());
    let s = x * x;
    let mut sum = 0.0;
    let mut n = 19.0;
    while n > 0.0 {
        sum = 1.0 / n - s * sum;
        n -= 2.0;
    }
    let angle = 4.0 * x * sum;
    if flip { FRAC_PI_2 - angle } else { angle }
}

fn atan2_wide(y: f64, x: f64) -> f64 {
    if x == 0.0 && y == 0.0 {
        return 0.0;
    }
    let angle = if x == 0.0 { FRAC_PI_2 } else { atan((y / x).abs()) };
    let angle = if x < 0.0 { PI - angle } else { angle };
    if y < 0.0 { -angle } else { angle }
}

/// The angle of the point `(x, y)`. The origin gives 0.
pub fn atan2(y: f32, x: f32) -> f32 {
    atan2_wide(y as f64, x as f64) as f32
}

/// Outside -1 to 1, takes the nearest end.
pub fn asin(x: f32) -> f32 {
    let x = (x as f64).clamp(-1.0, 1.0);
    atan2_wide(x, (1.0 - x * x).sqrt()) as f32
}

/// Outside -1 to 1, takes the nearest end.
pub fn acos(x: f32) -> f32 {
    let x = (x as f64).clamp(-1.0, 1.0);
    atan2_wide((1.0 - x * x).sqrt(), x) as f32
}

fn exp_wide(x: f64) -> f64 {
    if x > 709.0 {
        return f64::INFINITY;
    }
    if x < -700.0 {
        return 0.0;
    }
    let k = (x / LN_2 + if x < 0.0 { -0.5 } else { 0.5 }) as i64;
    let r = x - k as f64 * LN_2;
    let mut sum = 1.0;
    let mut n = 12.0;
    while n > 0.0 {
        sum = 1.0 + r / n * sum;
        n -= 1.0;
    }
    sum * f64::from_bits(((1023 + k) as u64) << 52)
}

fn ln_wide(x: f64) -> f64 {
    let bits = x.to_bits();
    let mut k = (bits >> 52) as i64 - 1023;
    let mut m = f64::from_bits(bits & 0x000f_ffff_ffff_ffff | 0x3ff0_0000_0000_0000);
    if m > std::f64::consts::SQRT_2 {
        m *= 0.5;
        k += 1;
    }
    let s = (m - 1.0) / (m + 1.0);
    let z = s * s;
    let mut sum = 0.0;
    let mut n = 19.0;
    while n > 0.0 {
        sum = 1.0 / n + z * sum;
        n -= 2.0;
    }
    k as f64 * LN_2 + 2.0 * s * sum
}

pub fn exp(x: f32) -> f32 {
    exp_wide(x as f64) as f32
}

pub fn exp2(x: f32) -> f32 {
    exp_wide(x as f64 * LN_2) as f32
}

/// Minus infinity at 0, and NaN below it.
pub fn ln(x: f32) -> f32 {
    if x > 0.0 {
        if x == f32::INFINITY { x } else { ln_wide(x as f64) as f32 }
    } else if x == 0.0 {
        f32::NEG_INFINITY
    } else {
        f32::NAN
    }
}

pub fn log2(x: f32) -> f32 {
    if x > 0.0 && x < f32::INFINITY { (ln_wide(x as f64) / LN_2) as f32 } else { ln(x) }
}

/// For a base of 0 or more.
pub fn powf(x: f32, y: f32) -> f32 {
    if y == 0.0 {
        1.0
    } else if x == 0.0 {
        if y > 0.0 { 0.0 } else { f32::INFINITY }
    } else if x > 0.0 && x < f32::INFINITY {
        exp_wide(ln_wide(x as f64) * y as f64) as f32
    } else {
        f32::NAN
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f64) -> bool {
        (a as f64 - b).abs() <= 1.3e-7 * b.abs().max(1e-6)
    }

    #[test]
    fn agrees_with_the_standard_library() {
        let mut x = -30.0f32;
        while x < 30.0 {
            let w = x as f64;
            assert!((sin(x) as f64 - w.sin()).abs() < 7e-8 && (cos(x) as f64 - w.cos()).abs() < 7e-8, "{x}");
            assert!(near(exp(x), w.exp()), "exp {x}");
            assert!((atan2(x, 1.5) as f64 - w.atan2(1.5)).abs() < 1.3e-7, "atan {x}");
            if x > 0.0 {
                assert!((ln(x) as f64 - w.ln()).abs() < 2.5e-7, "ln {x}");
                assert!(near(powf(x, 2.2), w.powf(2.2f32 as f64)), "pow {x}");
            }
            if x.abs() < 1.0 {
                assert!((asin(x) as f64 - w.asin()).abs() < 1.3e-7, "asin {x}");
                assert!((acos(x) as f64 - w.acos()).abs() < 2.5e-7, "acos {x}");
            }
            x += 0.0137;
        }
    }

    #[test]
    fn edges() {
        assert_eq!((sin(0.0), cos(0.0), exp(0.0), ln(1.0)), (0.0, 1.0, 1.0, 0.0));
        assert_eq!((atan2(0.0, 0.0), acos(2.0), powf(0.0, 2.0)), (0.0, 0.0, 0.0));
        assert_eq!((exp(-1000.0), exp(1000.0), ln(0.0)), (0.0, f32::INFINITY, f32::NEG_INFINITY));
        assert!((atan2(0.0, -1.0) - crate::PI).abs() < 1e-7 && (atan2(-1.0, 0.0) + crate::PI / 2.0).abs() < 1e-7);
    }

    /// Fixed bits, so that a change in either compiler or in this file is noticed.
    #[test]
    fn same_bits_everywhere() {
        let (mut hash, mut x) = (0u32, -9.7f32);
        for _ in 0..2000 {
            for v in [sin(x), cos(x), tan(x), exp(x), atan2(x, 0.7), ln(x.abs() + 0.1), powf(x.abs(), 0.45)] {
                hash = hash.rotate_left(5) ^ v.to_bits();
            }
            x += 0.00971;
        }
        assert_eq!(hash, 464_831_174);
    }
}
