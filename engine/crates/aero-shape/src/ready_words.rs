//! Ready-made things that are described by words, as any game could.
use crate::{eval_named, NamedShape};

pub(crate) const THIRD: [(&str, fn() -> NamedShape); 2] = [("car", car), ("car_wheel", || made(CAR_WHEEL))];

fn made(words: &str) -> NamedShape {
    eval_named(words).unwrap_or_default()
}

fn car() -> NamedShape {
    // Cutting goes through all that came before in the same words, so what isn't cut has its own.
    made(CAR_BODY).with(made(CAR_ROOF)).with(made(CAR_REST))
}

/// Without wheels. It looks along -Z, and its wheels are 0.4 high in the middle, 1.3 before and behind it and 0.8 beside it.
/// Who drives sits on the left, at -0.38,-0.12,0.2, with the steering wheel at -0.38,0.27,-0.27.
pub(crate) const CAR_BODY: &str = "\
    plate 1.8 -0.34 -2.08 -0.1 -2.14 0.1 -2.11 0.22 -1.98 0.31 -1.6 0.36 -0.95 0.37 1.6 0.36 1.98 0.16 2.12 -0.3 2.09 -0.38 1.95 -0.38 1.71 -0.223 1.75 -0.063 1.73 0.0794 1.65 0.186 1.53 0.243 1.38 0.243 1.22 0.186 1.07 0.0794 0.947 -0.063 0.871 -0.223 0.851 -0.38 0.888 -0.38 -0.888 -0.223 -0.851 -0.063 -0.871 0.0794 -0.947 0.186 -1.07 0.243 -1.22 0.243 -1.38 0.186 -1.53 0.0794 -1.65 -0.063 -1.73 -0.223 -1.75 -0.38 -1.71 -0.38 -1.95 rot 0 0 90 mat car_paint | \
    intersect plate 3 -0.62 -2.16 0.62 -2.16 0.8 -2.02 0.87 -1.75 0.9 -1.1 0.9 1.5 0.86 1.95 0.74 2.13 -0.74 2.13 -0.86 1.95 -0.9 1.5 -0.9 -1.1 -0.87 -1.75 -0.8 -2.02 | \
    minus box 1.5 1.4 1.7 at 0 0.38 0";

pub(crate) const CAR_ROOF: &str = "\
    plate 1.7 0.79 -0.24 0.8 -0.24 0.855 0.15 0.845 0.8 0.775 1.18 0.75 1.18 0.8 0.8 0.8 0.15 rot 0 0 90 mat car_paint | \
    intersect plate 5 -0.95 -0.6 0.95 -0.6 0.95 0.3 0.84 0.38 0.65 0.8 0.6 0.9 -0.6 0.9 -0.65 0.8 -0.84 0.38 -0.95 0.3 rot -90 0 0";

pub(crate) const CAR_REST: &str = "\
    plate 0.035 0 -1.02 0 -0.92 0.507 -0.17 0.507 -0.27 rot 0 0 114.8 at 0.835 0.37 0 mat car_paint | \
    plate 0.035 0 -1.02 0 -0.92 0.507 -0.17 0.507 -0.27 rot 0 0 114.8 at 0.835 0.37 0 mirror x mat car_paint | \
    plate 0.035 0.46 -0.24 0.525 -0.22 0.525 1.1 0.46 1.12 rot 0 0 114.8 at 0.835 0.37 0 mat car_paint | \
    plate 0.035 0.46 -0.24 0.525 -0.22 0.525 1.1 0.46 1.12 rot 0 0 114.8 at 0.835 0.37 0 mirror x mat car_paint | \
    plate 0.035 0 0.4 0 0.5 0.5 0.48 0.5 0.4 rot 0 0 114.8 at 0.835 0.37 0 mat car_paint | \
    plate 0.035 0 0.4 0 0.5 0.5 0.48 0.5 0.4 rot 0 0 114.8 at 0.835 0.37 0 mirror x mat car_paint | \
    plate 0.035 0 1.33 0 1.86 0.5 1.14 0.5 0.98 rot 0 0 114.8 at 0.835 0.37 0 mat car_paint | \
    plate 0.035 0 1.33 0 1.86 0.5 1.14 0.5 0.98 rot 0 0 114.8 at 0.835 0.37 0 mirror x mat car_paint | \
    plate 0.006 -0.63 0 0.63 0 0.8 -0.88 -0.8 -0.88 rot -31.5 0 0 at 0 0.8 -0.21 mat #c8d4d2 rough 0.02 clear 0.92 | \
    plate 0.006 -0.63 0 0.63 0 0.79 0.8 -0.79 0.8 rot 29.2 0 0 at 0 0.775 1.12 mat #c8d4d2 rough 0.02 clear 0.92 | \
    plate 0.006 0 -0.95 0.48 -0.22 0.48 1.04 0 1.5 rot 0 0 114.8 at 0.835 0.37 0 mat #c8d4d2 rough 0.02 clear 0.92 | \
    plate 0.006 0 -0.95 0.48 -0.22 0.48 1.04 0 1.5 rot 0 0 114.8 at 0.835 0.37 0 mirror x mat #c8d4d2 rough 0.02 clear 0.92 | \
    box 1.22 0.012 1.3 at 0 0.772 0.45 mat #55524c fuzz 0.4 rough 1 | \
    box 1.5 0.02 1.72 at 0 -0.3 0 mat #101011 fuzz 0.3 rough 1 | \
    box 0.02 0.68 1.72 at 0.745 0.03 0 mat #0b0b0c rough 0.85 | \
    box 0.02 0.68 1.72 at -0.745 0.03 0 mat #0b0b0c rough 0.85 | \
    box 1.5 0.66 0.02 at 0 0.03 0.845 mat #0b0b0c rough 0.85 | \
    box 1.5 0.66 0.02 at 0 0.03 -0.845 mat #0b0b0c rough 0.85 | \
    box 1.56 0.02 0.98 at 0 0.372 1.32 mat #0b0b0c rough 0.85 | \
    box 1.56 0.2 0.5 bevel 0.05 at 0 0.29 -0.72 mat #0b0b0c rough 0.85 | \
    box 0.24 0.22 1.1 bevel 0.04 at 0 -0.2 0 mat #0b0b0c rough 0.85 | \
    box 0.3 0.05 0.12 bevel 0.02 at -0.38 0.4 -0.6 mat #0b0b0c rough 0.85 | \
    box 0.5 0.16 0.52 bevel 0.05 at -0.38 -0.21 0.17 mat leather | \
    box 0.48 0.62 0.13 bevel 0.05 rot 14 0 0 at -0.38 0.12 0.45 mat leather | \
    box 0.26 0.17 0.09 bevel 0.035 rot 10 0 0 at -0.38 0.55 0.55 mat leather | \
    box 0.5 0.16 0.52 bevel 0.05 at 0.38 -0.21 0.17 mat leather | \
    box 0.48 0.62 0.13 bevel 0.05 rot 14 0 0 at 0.38 0.12 0.45 mat leather | \
    box 0.26 0.17 0.09 bevel 0.035 rot 10 0 0 at 0.38 0.55 0.55 mat leather | \
    torus 0.17 0.014 rot 68 0 0 at -0.38 0.27 -0.27 mat #080808 rough 0.5 | \
    cylinder 0.045 0.34 rot 68 0 0 at -0.38 0.21 -0.42 mat #080808 rough 0.5 | \
    box 0.3 0.012 0.03 rot 68 0 0 at -0.38 0.27 -0.27 mat #080808 rough 0.5 | \
    box 0.34 0.1 0.1 bevel 0.03 rot 0 24 0 at 0.62 0.12 -2.05 mirror x mat #fff6e0 glow 2 | \
    box 0.34 0.1 0.1 bevel 0.03 rot 0 -24 0 at 0.62 0.12 -2.05 mat #fff6e0 glow 2 | \
    box 0.9 0.14 0.08 bevel 0.02 mat #0a0a0a rough 0.6 at 0 -0.12 -2.11 | \
    box 0.5 0.08 0.06 bevel 0.02 mat #c01010 glow 1.5 at -0.5 0.2 2.09 | \
    box 0.5 0.08 0.06 bevel 0.02 mat #c01010 glow 1.5 at 0.5 0.2 2.09 | \
    box 0.02 0.03 0.16 bevel 0.008 mat #101010 at 0.905 0.2 0.5 | \
    box 0.02 0.03 0.16 bevel 0.008 mat #101010 at -0.905 0.2 0.5 | \
    box 0.18 0.12 0.1 bevel 0.03 mat car_paint at 0.92 0.42 -0.42 | \
    box 0.18 0.12 0.1 bevel 0.03 mat car_paint at -0.92 0.42 -0.42 | \
    box 1.12 0.5 0.98 mat #0a0a0a rough 0.9 at 0 -0.1 -1.35 | \
    box 1.12 0.44 1 mat #0a0a0a rough 0.9 at 0 -0.1 1.36";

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
