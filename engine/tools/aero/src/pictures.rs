//! Compares pictures with those that were kept, so that nobody has to look at all of them after each change.
//! Both are made small first: noise and the last bit of an edge don't matter, and a missing shadow does.
use aero_codec::{decode_png, encode_png_rgba8, RgbaImage};
use std::collections::BTreeMap;
use std::path::Path;

const SIZE: [usize; 2] = [96, 54];
/// In steps of 255. What differs more in one place, or on the whole, is another picture.
const MOST: f32 = 37.0; // two chips draw wisps of clouds that far apart
const MEAN: f32 = 3.0;

/// The colours of the picture's fields, 0 to 255.
fn small(path: &Path) -> Result<Vec<[f32; 3]>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let picture = decode_png(&bytes, 1 << 28).map_err(|e| format!("{}: {e}", path.display()))?;
    let (width, height) = (picture.width as usize, picture.height as usize);
    if width < SIZE[0] || height < SIZE[1] {
        return Err(format!("{} is too small", path.display()));
    }
    let mut out = Vec::with_capacity(SIZE[0] * SIZE[1]);
    for y in 0..SIZE[1] {
        for x in 0..SIZE[0] {
            let (x0, x1) = (x * width / SIZE[0], (x + 1) * width / SIZE[0]);
            let (y0, y1) = (y * height / SIZE[1], (y + 1) * height / SIZE[1]);
            let mut sum = [0.0f32; 3];
            for v in y0..y1 {
                for u in x0..x1 {
                    let at = (v * width + u) * 4;
                    (0..3).for_each(|i| sum[i] += picture.pixels[at + i] as f32);
                }
            }
            out.push(sum.map(|s| s / ((x1 - x0) * (y1 - y0)) as f32));
        }
    }
    Ok(out)
}

/// How far they are apart on the whole and in the worst place, and where that is.
fn apart(a: &[[f32; 3]], b: &[[f32; 3]]) -> (f32, f32, usize) {
    let mut out = (0.0, 0.0, 0);
    for (i, (a, b)) in a.iter().zip(b).enumerate() {
        let far = (0..3).map(|k| (a[k] - b[k]).abs()).fold(0.0, f32::max);
        out.0 += far / (SIZE[0] * SIZE[1]) as f32;
        if far > out.1 {
            (out.1, out.2) = (far, i);
        }
    }
    out
}

/// `NAME-anything.png` is compared with `NAME.png` in `kept`. `keep` puts new ones there instead.
pub fn compare(folder: &Path, kept: &Path, keep: bool) -> Result<String, String> {
    let all = std::fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let mut pictures = BTreeMap::new();
    for path in all.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "png")) {
        let name = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
        pictures.insert(name, small(&path)?);
    }
    let of = |name: &str| match name.split_once('-') {
        Some((_, "norays")) => name.to_string(),
        // Explosions have finer smoke on fast cards.
        Some(("street", "integrated" | "rattle")) => "street-small".to_string(),
        Some((scene, _)) => scene.to_string(),
        None => name.to_string(),
    };
    if keep {
        std::fs::create_dir_all(kept).map_err(|e| e.to_string())?;
        let mut count = 0;
        for (name, colors) in pictures.iter().filter(|p| p.0.ends_with("-fast") || p.0.ends_with("-norays") || *p.0 == "street-integrated") {
            let bytes: Vec<u8> = colors.iter().flat_map(|c| [c[0], c[1], c[2], 255.0].map(|v| v.round() as u8)).collect();
            let png = encode_png_rgba8(&RgbaImage { width: SIZE[0] as u32, height: SIZE[1] as u32, pixels: bytes }).map_err(|e| e.to_string())?;
            std::fs::write(kept.join(format!("{}.png", of(name))), png).map_err(|e| e.to_string())?;
            count += 1;
        }
        crate::costs::keep(folder, kept)?;
        return Ok(format!("{count} pictures kept in {}", kept.display()));
    }
    let (mut wrong, mut count) = (Vec::new(), 0);
    for (name, colors) in &pictures {
        let before = kept.join(format!("{}.png", of(name)));
        if !before.is_file() {
            wrong.push(format!("{name}: nothing is kept to compare it with"));
            continue;
        }
        count += 1;
        let (mean, most, at) = apart(colors, &small(&before)?);
        // A few of a thousand flying sparks are elsewhere on another GPU.
        let most_there = if name.starts_with("street") { MOST * 1.15 } else { MOST };
        if mean > MEAN || most > most_there {
            let part = |v: usize, of: usize| v * 100 / of;
            let (x, y) = (part(at % SIZE[0], SIZE[0]), part(at / SIZE[0], SIZE[1]));
            wrong.push(format!("{name}: differs by {mean:.1} on the whole and {most:.0} at {x}% from the left, {y}% from the top"));
        }
    }
    let costs: String = crate::costs::compare(folder, kept).iter().map(|c| format!("\n{c}")).collect();
    if wrong.is_empty() { Ok(format!("{count} pictures look as before{costs}")) } else { Err(wrong.join("\n") + &costs) }
}
