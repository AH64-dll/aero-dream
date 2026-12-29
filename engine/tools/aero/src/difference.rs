//! Compare full-resolution RGB. Keep isolated errors visible even if they average away.
use aero_codec::{JsonValue as J, RgbaImage, decode_png, encode_png_rgba8};
use std::{fs, path::Path};

fn read(path: &Path) -> Result<RgbaImage, String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    decode_png(&bytes, 1 << 28).map_err(|e| format!("{}: {e}", path.display()))
}
pub struct Difference {
    pub mae: f64,
    pub peak: u8,
    pub over: usize,
    pub xy: [usize; 2],
    pub pixels: usize,
    pub image: RgbaImage,
}

fn difference(a: &RgbaImage, mut b: RgbaImage) -> Result<Difference, String> {
    if (a.width, a.height) != (b.width, b.height) || a.width == 0 || a.height == 0 {
        return Err(format!(
            "image dimensions differ: {}x{} vs {}x{}",
            a.width, a.height, b.width, b.height
        ));
    }
    let mut sum = 0u64;
    let (mut peak, mut at, mut over) = (0u8, 0usize, 0usize);
    let pixels = a.pixels.len() / 4;
    for (i, (p, q)) in a
        .pixels
        .chunks_exact(4)
        .zip(b.pixels.chunks_exact_mut(4))
        .enumerate()
    {
        let mut local = 0;
        for k in 0..3 {
            let d = p[k].abs_diff(q[k]);
            sum += u64::from(d);
            local = local.max(d);
            q[k] = d.saturating_mul(5);
        }
        q[3] = 255;
        if local > peak {
            peak = local;
            at = i;
        }
        if local > 8 {
            over += 1;
        }
    }
    let w = a.width as usize;
    Ok(Difference {
        mae: sum as f64 / (pixels * 3) as f64,
        peak,
        over,
        xy: [at % w, at / w],
        pixels,
        image: b,
    })
}

pub fn compare(
    base: &Path,
    next: &Path,
    output: &Path,
    max_mae: Option<f64>,
    max_peak: Option<u8>,
) -> Result<(bool, J, String), String> {
    let d = difference(&read(base)?, read(next)?)?;
    let png = encode_png_rgba8(&d.image).map_err(|e| e.to_string())?;
    fs::write(output, png).map_err(|e| format!("{}: {e}", output.display()))?;
    let pass = max_mae.is_none_or(|m| d.mae <= m) && max_peak.is_none_or(|m| d.peak <= m);
    let result = J::Object(vec![
        ("reference".into(), J::String(crate::code::slashes(base))),
        ("sample".into(), J::String(crate::code::slashes(next))),
        ("error_x5".into(), J::String(crate::code::slashes(output))),
        ("mean_abs_rgb".into(), J::Number(d.mae)),
        ("peak".into(), J::Number(d.peak.into())),
        (
            "peak_xy".into(),
            J::Array(d.xy.map(|v| J::Number(v as f64)).to_vec()),
        ),
        ("pixels_over_8".into(), J::Number(d.over as f64)),
        ("pixel_count".into(), J::Number(d.pixels as f64)),
        ("max_mae".into(), max_mae.map(J::Number).unwrap_or(J::Null)),
        (
            "max_peak".into(),
            max_peak.map(|n| J::Number(n.into())).unwrap_or(J::Null),
        ),
        (
            "within_limits".into(),
            if max_mae.is_none() && max_peak.is_none() {
                J::Null
            } else {
                J::Bool(pass)
            },
        ),
    ]);
    let line = format!(
        "{}mean {:.5}, peak {} at {},{}, {}/{} pixels over 8. Error x5 {}",
        if pass { "" } else { "ERROR " },
        d.mae,
        d.peak,
        d.xy[0],
        d.xy[1],
        d.over,
        d.pixels,
        output.display()
    );
    Ok((pass, result, line))
}
#[cfg(test)]
mod tests {
    use super::*;
    fn black() -> RgbaImage {
        RgbaImage {
            width: 10,
            height: 10,
            pixels: vec![0; 400],
        }
    }
    #[test]
    fn tiny_highlight_is_visible_despite_small_mean() {
        let mut b = black();
        b.pixels[4 * 72 + 1] = 150;
        b.pixels[3] = 255;
        let d = difference(&black(), b).unwrap();
        assert_eq!(d.mae, 0.5);
        assert_eq!((d.xy, d.peak, d.over), ([2, 7], 150, 1));
        assert_eq!(d.image.pixels[4 * 72 + 1], 255);
        let mut invalid = black();
        invalid.width = 5;
        invalid.height = 20;
        assert!(difference(&black(), invalid).is_err());
    }
}
