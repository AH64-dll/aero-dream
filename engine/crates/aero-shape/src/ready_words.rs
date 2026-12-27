//! Ready-made things that are described by words, as any game could.
use crate::{eval_named, NamedShape};

pub(crate) const THIRD: [(&str, fn() -> NamedShape); 2] = [("car", || made(CAR)), ("car_wheel", || made(CAR_WHEEL))];

fn made(words: &str) -> NamedShape {
    eval_named(words).unwrap_or_default()
}

/// Without wheels. It looks along -Z, and its wheels are 0.4 high in the middle, 1.3 before and behind it and 0.8 beside it.
pub(crate) const CAR: &str = "\
    plate 1.8 -0.34 -2.08 -0.1 -2.14 0.1 -2.11 0.22 -1.98 0.31 -1.6 0.36 -0.95 0.37 1.6 0.36 1.98 0.16 2.12 -0.3 2.09 -0.38 1.95 -0.38 1.71 -0.223 1.75 -0.063 1.73 0.0794 1.65 0.186 1.53 0.243 1.38 0.243 1.22 0.186 1.07 0.0794 0.947 -0.063 0.871 -0.223 0.851 -0.38 0.888 -0.38 -0.888 -0.223 -0.851 -0.063 -0.871 0.0794 -0.947 0.186 -1.07 0.243 -1.22 0.243 -1.38 0.186 -1.53 0.0794 -1.65 -0.063 -1.73 -0.223 -1.75 -0.38 -1.71 -0.38 -1.95 rot 0 0 90 mat car_paint | \
    intersect plate 3 -0.62 -2.16 0.62 -2.16 0.8 -2.02 0.87 -1.75 0.9 -1.1 0.9 1.5 0.86 1.95 0.74 2.13 -0.74 2.13 -0.86 1.95 -0.9 1.5 -0.9 -1.1 -0.87 -1.75 -0.8 -2.02 | \
    join plate 1.74 0.3 -1 0.78 -0.2 0.83 0.15 0.82 0.8 0.74 1.2 0.36 1.85 0.3 1.85 rot 0 0 90 mat #06080a rough 0.04 coat 1 | \
    join plate 1.7 0.79 -0.24 0.8 -0.24 0.855 0.15 0.845 0.8 0.775 1.18 0.75 1.18 0.8 0.8 0.8 0.15 rot 0 0 90 mat car_paint | \
    intersect plate 5 -0.95 -0.6 0.95 -0.6 0.95 0.3 0.84 0.38 0.6 0.9 -0.6 0.9 -0.84 0.38 -0.95 0.3 rot -90 0 0 | \
    join box 1.12 0.5 3.7 mat #0a0a0a rough 0.9 at 0 -0.1 0 | \
    join box 0.34 0.1 0.1 bevel 0.03 rot 0 24 0 at 0.62 0.12 -2.05 mirror x mat #fff6e0 glow 2 | \
    join box 0.34 0.1 0.1 bevel 0.03 rot 0 -24 0 at 0.62 0.12 -2.05 mat #fff6e0 glow 2 | \
    join box 0.9 0.14 0.08 bevel 0.02 mat #0a0a0a rough 0.6 at 0 -0.12 -2.11 | \
    join box 0.5 0.08 0.06 bevel 0.02 mat #c01010 glow 1.5 at -0.5 0.2 2.09 | \
    join box 0.5 0.08 0.06 bevel 0.02 mat #c01010 glow 1.5 at 0.5 0.2 2.09 | \
    join box 0.02 0.03 0.16 bevel 0.008 mat #101010 at 0.905 0.2 0.5 | \
    join box 0.02 0.03 0.16 bevel 0.008 mat #101010 at -0.905 0.2 0.5 | \
    join box 0.18 0.12 0.1 bevel 0.03 mat car_paint at 0.92 0.42 -0.42 | \
    join box 0.18 0.12 0.1 bevel 0.03 mat car_paint at -0.92 0.42 -0.42";

/// 0.4 around the X axis.
pub(crate) const CAR_WHEEL: &str = "\
    lathe 0.26 -0.1 0.36 -0.11 0.395 -0.085 0.4 0 0.395 0.085 0.36 0.11 0.26 0.1 0.26 -0.1 open rot 0 0 90 mat rubber | \
    cylinder 0.262 0.17 rot 0 0 90 mat #141414 rough 0.7 | \
    box 0.19 0.24 0.055 bevel 0.012 rot 0 0 0 at 0 0.140 0.000 mat #b9bcc0 metal 1 rough 0.25 | \
    box 0.19 0.24 0.055 bevel 0.012 rot 72 0 0 at 0 0.043 0.133 mat #b9bcc0 metal 1 rough 0.25 | \
    box 0.19 0.24 0.055 bevel 0.012 rot 144 0 0 at 0 -0.113 0.082 mat #b9bcc0 metal 1 rough 0.25 | \
    box 0.19 0.24 0.055 bevel 0.012 rot 216 0 0 at 0 -0.113 -0.082 mat #b9bcc0 metal 1 rough 0.25 | \
    box 0.19 0.24 0.055 bevel 0.012 rot 288 0 0 at 0 0.043 -0.133 mat #b9bcc0 metal 1 rough 0.25 | \
    cylinder 0.06 0.2 rot 0 0 90 mat #b9bcc0 metal 1 rough 0.25 | \
    torus 0.255 0.014 rot 0 0 90 at 0.09 0 0 mat #b9bcc0 metal 1 rough 0.25 | \
    torus 0.255 0.014 rot 0 0 90 at -0.09 0 0 mat #b9bcc0 metal 1 rough 0.25";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_can_be_read() {
        for (name, make) in THIRD {
            assert!(make().mesh.tri_count() > 100, "{name}");
        }
    }
}
