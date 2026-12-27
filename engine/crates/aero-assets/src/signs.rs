//! Words painted on things: `mat look=words:BAIT_SHOP/ink=#fff/paper=#b33`. `_` is a space and `+` begins another line.
use aero_codec::RgbaImage;
use aero_font::{rasterize_coverage, shape_text, Font};
use aero_math::{Vec2, Vec3};
use aero_shape::ShapeMesh;
use std::collections::BTreeMap;

pub(crate) const WORDS: &str = "words:";
const HIGH: u32 = 256;

/// Gives each big flat side of a thing the whole picture, upright, and says how much wider than high it is.
pub(crate) fn lay(mesh: &ShapeMesh) -> (ShapeMesh, f32) {
    struct Side {
        area: f32,
        face: Vec3,
        least: Vec2,
        most: Vec2,
        triangles: Vec<usize>,
    }
    let axes = |face: Vec3| {
        let right = if face.y.abs() > 0.9 { Vec3::X } else { Vec3::Y.cross(face).normalize_or(Vec3::X) };
        (right, right.cross(face))
    };
    let mut sides: BTreeMap<[i32; 3], Side> = BTreeMap::new();
    for t in 0..mesh.indices.len() / 3 {
        let corners = [0, 1, 2].map(|i| mesh.positions[mesh.indices[t * 3 + i] as usize]);
        let across = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
        let face = across.normalize_or(Vec3::Y);
        let key = [face.x, face.y, face.z].map(|v| (v * 20.0).round() as i32);
        let side = sides.entry(key).or_insert(Side { area: 0.0, face, least: Vec2::splat(f32::MAX), most: Vec2::splat(f32::MIN), triangles: Vec::new() });
        let (right, down) = axes(side.face);
        side.area += across.length();
        side.triangles.push(t);
        for c in corners {
            let at = Vec2::new(c.dot(right), c.dot(down));
            (side.least, side.most) = (side.least.min(at), side.most.max(at));
        }
    }
    let largest = sides.values().map(|s| s.area).fold(0.0, f32::max);
    let mut wide = 1.0;
    let mut out = ShapeMesh::new();
    for side in sides.values() {
        let (right, down) = axes(side.face);
        let size = (side.most - side.least).max(Vec2::splat(1e-5));
        let has_words = side.area > largest * 0.6;
        if side.area == largest {
            wide = size.x / size.y;
        }
        for i in side.triangles.iter().flat_map(|t| [0, 1, 2].map(|i| mesh.indices[t * 3 + i] as usize)) {
            let p = mesh.positions[i];
            let at = Vec2::new(p.dot(right), p.dot(down)) - side.least;
            out.indices.push(out.positions.len() as u32);
            out.positions.push(p);
            out.normals.push(mesh.normals[i]);
            // The other sides are plain paper, which is all there is at the picture's corner.
            out.uvs.push(if has_words { Vec2::new(at.x / size.x, at.y / size.y) } else { Vec2::splat(0.004) });
        }
    }
    out.recompute_tangents();
    (out, wide)
}

fn color(word: &str) -> Option<[f32; 3]> {
    let hex = word.strip_prefix('#')?;
    let hex: String = if hex.len() == 3 { hex.chars().flat_map(|c| [c, c]).collect() } else { hex.into() };
    let v = u32::from_str_radix(&hex, 16).ok().filter(|_| hex.len() == 6)?;
    Some([(v >> 16) as f32, (v >> 8 & 255) as f32, (v & 255) as f32])
}

/// Changes that a recipe asks for, after its words.
struct Sign<'a> {
    words: &'a str,
    ink: [f32; 3],
    paper: [f32; 3],
    wear: f32,
    wide: f32,
    border: bool,
}

fn read(recipe: &str) -> Result<Sign<'_>, String> {
    let recipe = recipe.strip_prefix(WORDS).ok_or("no words")?;
    // Words may have spaces, changes always have `=`.
    let first = recipe.split(' ').take_while(|w| !w.contains('=') && *w != "border").map(|w| w.len() + 1).sum::<usize>().min(recipe.len() + 1) - 1;
    let mut sign = Sign { words: &recipe[..first], ink: [38.0, 34.0, 30.0], paper: [240.0, 231.0, 208.0], wear: 0.2, wide: 3.0, border: false };
    for change in recipe[first..].split_whitespace() {
        let (key, value) = change.split_once('=').unwrap_or((change, ""));
        let a_color = || color(value).ok_or(format!("'{change}': write a colour such as #c33"));
        let number = || value.parse::<f32>().ok().filter(|v| v.is_finite()).ok_or(format!("'{change}' needs a number"));
        match key {
            "ink" => sign.ink = a_color()?,
            "paper" => sign.paper = a_color()?,
            "wear" => sign.wear = number()?.clamp(0.0, 1.0),
            "wide" => sign.wide = number()?.clamp(0.05, 40.0),
            "border" => sign.border = true,
            _ => return Err(format!("a sign has ink=, paper=, wear= and border, not '{change}'")),
        }
    }
    if sign.words.trim().is_empty() {
        return Err("write the words of a sign: look=words:OPEN_24_HOURS".into());
    }
    Ok(sign)
}

pub(crate) fn check(recipe: &str) -> Result<(), String> {
    read(recipe).map(|_| ())
}

fn noise(x: f32, y: f32) -> f32 {
    let dot = |ix: f32, iy: f32| {
        let n = (ix as i32).wrapping_mul(374_761_393).wrapping_add((iy as i32).wrapping_mul(668_265_263));
        let n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
        ((n ^ (n >> 16)) & 0xffff) as f32 / 65535.0
    };
    let (ix, iy) = (x.floor(), y.floor());
    let soft = |t: f32| t * t * (3.0 - 2.0 * t);
    let (fx, fy) = (soft(x - ix), soft(y - iy));
    let row = |iy: f32| dot(ix, iy) + (dot(ix + 1.0, iy) - dot(ix, iy)) * fx;
    row(iy) + (row(iy + 1.0) - row(iy)) * fy
}

/// Colour, normal and surface.
pub(crate) fn paint(recipe: &str) -> Result<[RgbaImage; 3], String> {
    let sign = read(recipe)?;
    let wide = ((HIGH as f32 * sign.wide) as u32).clamp(64, 1024).next_multiple_of(4);
    // Very long ones have fewer rows, so that dots stay square.
    let high = ((wide as f32 / sign.wide) as u32).clamp(16, 1024).next_multiple_of(4);
    let font = Font::builtin();
    let em = font.units_per_em as f32;
    let lines: Vec<_> = sign.words.split('+').map(|l| shape_text(&font, l.trim(), None)).collect();
    let long = lines.iter().map(|l| l.iter().map(|g| g.x_advance as f32).sum::<f32>()).fold(1.0, f32::max) / em;
    let (w, h) = (wide as f32, high as f32);
    let edge = if sign.border { 0.8 } else { 0.88 };
    // Capitals are about 0.72 of the size of the letters.
    let size = (w * edge / long).min(h * edge / (0.72 + (lines.len() as f32 - 1.0) * 1.02));
    let mut ink = vec![0.0f32; (wide * high) as usize];
    let first = (h - size * (0.72 + (lines.len() as f32 - 1.0) * 1.02)) * 0.5 + size * 0.72;
    for (row, line) in lines.iter().enumerate() {
        let own = line.iter().map(|g| g.x_advance as f32).sum::<f32>() / em * size;
        let (mut x, base) = ((w - own) * 0.5, first + row as f32 * size * 1.02);
        for g in line {
            if let Ok(outline) = font.outline(g.glyph_id, &[]) {
                let k = size / em;
                let covers = rasterize_coverage(&outline, wide, high, k, x + g.x_offset as f32 * k, h - base + g.y_offset as f32 * k);
                ink.iter_mut().zip(&covers.pixels).for_each(|(i, c)| *i = i.max(*c as f32 / 255.0));
            }
            x += g.x_advance as f32 * size / em;
        }
    }
    let mut out = [(); 3].map(|_| RgbaImage { width: wide, height: high, pixels: Vec::with_capacity((wide * high * 4) as usize) });
    for y in 0..high {
        for x in 0..wide {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let rim = fx.min(fy).min(w - fx).min(h - fy) / h;
            let mut much = ink[(y * wide + x) as usize];
            if sign.border && (0.045..0.075).contains(&rim) {
                much = 1.0;
            }
            // Paint comes off in flakes, first at the edges, and gets dull.
            let fine = noise(fx * 0.11, fy * 0.11) * 0.6 + noise(fx * 0.31, fy * 0.31) * 0.4;
            let broad = noise(fx * 0.017 + 9.0, fy * 0.021);
            let gone = ((fine * 0.7 + broad * 0.4 + (0.05 - rim).max(0.0) * 3.0 - (1.08 - sign.wear * 0.62)) * 9.0).clamp(0.0, 1.0) * (sign.wear > 0.0) as u32 as f32;
            let dull = 1.0 - sign.wear * 0.35 * broad;
            const WOOD: [f32; 3] = [134.0, 118.0, 98.0];
            let dot = [0, 1, 2].map(|i| {
                let paint = sign.paper[i] + (sign.ink[i] - sign.paper[i]) * much;
                ((paint + (WOOD[i] - paint) * gone) * dull).round().clamp(0.0, 255.0) as u8
            });
            out[0].pixels.extend_from_slice(&[dot[0], dot[1], dot[2], 255]);
            out[1].pixels.extend_from_slice(&[128, 128, 255, 255]);
            out[2].pixels.extend_from_slice(&[255, (120.0 + 90.0 * gone + 40.0 * broad) as u8, 0, 255]);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paints_what_it_says() {
        let [seen, ..] = paint("words:BAIT SHOP ink=#fff paper=#b03030 wear=0 wide=4").unwrap();
        assert_eq!((seen.width, seen.height), (1024, 256));
        let white = seen.pixels.chunks(4).filter(|p| p[1] > 200).count() as f32 / (1024.0 * 256.0);
        assert!((0.1..0.5).contains(&white), "{white}");
        assert!(paint("words:A ink=red").is_err() && paint("words: ink=#fff").is_err());
        let made = aero_shape::eval_named("box 2 0.5 0.05 bevel 0.01").unwrap();
        let (mesh, wide) = lay(&made.mesh);
        assert!((3.5..4.5).contains(&wide), "{wide}");
        // Seen from the front the words go to the right and down.
        for (p, uv) in mesh.positions.iter().zip(&mesh.uvs).filter(|(p, uv)| p.z > 0.0249 && uv.x > 0.01) {
            assert!((uv.x - 0.5) * p.x >= -1e-4 && (uv.y - 0.5) * p.y <= 1e-4);
        }
    }
}
