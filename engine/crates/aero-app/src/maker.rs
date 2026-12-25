//! Shapes and pictures that are only described: `box 2 1 3 bevel 0.1 | minus cylinder 0.4 2`, `land 200 height=12`,
//! `oak planks=6 wear=0.3`. An agent writes them where the name of a file would be, and needs no file.
use aero_assets::{encode_atex, BcFormat, PictureFile, ATEX_FLAG_NORMAL, ATEX_FLAG_ORM, ATEX_FLAG_SRGB};
use aero_jobs::Pool;
use aero_math::{noise::perlin, Vec2, Vec3, Vec4};
use aero_paint::{pack_bc, paint_with_mips, parse_recipe, MatKind, MaterialParams};
use aero_render::{Maker, Shape};
use aero_terrain::{build_lod_shape, hydraulic_erosion, thermal_erosion, NoiseLayer, TerrainTile, Terrace};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};

type Result<T> = std::result::Result<T, String>;
/// Colour, normal, surface and glow.
type Pictures = [PictureFile; 4];

/// Words that begin a description. Alone, some of them are built-in shapes.
const KINDS: [&str; 16] = [
    "box", "sphere", "cylinder", "cyl", "cone", "capsule", "torus", "stairs", "arch", "panel", "wedge", "prism", "pipe",
    "tube", "lathe", "sweep",
];
const FILES: [&str; 10] = [".glb", ".gltf", ".obj", ".png", ".jpg", ".jpeg", ".tga", ".hdr", ".bmp", ".webp"];
/// Pixels on each side of a picture that is made.
const SIDE: u32 = 512;

fn is_file(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    FILES.iter().any(|end| name.ends_with(end))
}

pub(crate) struct Making {
    pictures: RefCell<BTreeMap<String, Pictures>>,
    ask: Sender<String>,
    answers: Receiver<(String, Pictures)>,
}

impl Making {
    /// Keeps what it makes in the folder `cache`.
    pub fn new(cache: PathBuf) -> Making {
        let (ask, asked) = channel::<String>();
        let (answer, answers) = channel();
        // It ends when `ask` does.
        std::thread::spawn(move || {
            let mut pool = None;
            for recipe in asked {
                let pictures = painted(&cache, &recipe, &mut pool).unwrap_or_else(|why| broken(&recipe, &why));
                if answer.send((recipe, pictures)).is_err() {
                    break;
                }
            }
        });
        Making { pictures: RefCell::new(BTreeMap::new()), ask, answers }
    }
}

impl Maker for Making {
    fn shape(&self, name: &str) -> Option<Result<Shape>> {
        let (first, rest) = name.trim().split_once(char::is_whitespace)?;
        if is_file(name) {
            return None;
        }
        match first {
            "land" => Some(land(rest)),
            kind if KINDS.contains(&kind) => Some(described(name)),
            _ => None,
        }
    }

    fn image(&self, name: &str) -> Option<Pictures> {
        let mut pictures = self.pictures.borrow_mut();
        while let Ok((recipe, made)) = self.answers.try_recv() {
            pictures.insert(recipe, made);
        }
        if let Some(known) = pictures.get(name) {
            return Some(known.clone());
        }
        if is_file(name) {
            return None;
        }
        let first = match parse_recipe(name) {
            Ok(_) if self.ask.send(name.into()).is_ok() => {
                [PictureFile::Waiting, PictureFile::Waiting, PictureFile::Waiting, PictureFile::None]
            }
            Ok(_) => broken(name, "the thread that paints is gone"),
            // Somebody who wrote a recipe with a mistake wants to know the mistake, not that there is no such file.
            Err(why) if name.contains(['|', '=', '(']) || name.starts_with("mix ") => broken(name, &why.to_string()),
            Err(_) => return None,
        };
        pictures.insert(name.into(), first.clone());
        Some(first)
    }
}

fn broken(recipe: &str, why: &str) -> Pictures {
    [PictureFile::Broken(format!("{recipe}: {why}")), PictureFile::None, PictureFile::None, PictureFile::None]
}

/// Paints it, unless an earlier run has.
fn painted(cache: &Path, recipe: &str, pool: &mut Option<Pool>) -> Result<Pictures> {
    // Another number here makes all of them again, after a change of how they are painted.
    let key = format!("1 {SIDE} {recipe}").bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    let folder = cache.join("made");
    let files = ["c", "n", "s"].map(|kind| folder.join(format!("{key:016x}-{kind}.atex")));
    if !files.iter().all(|f| f.is_file()) {
        let pool = pool.get_or_insert_with(|| Pool::new(2));
        let (_, mips) = paint_with_mips(recipe, SIDE, pool).map_err(|e| e.to_string())?;
        let packed = pack_bc(&mips, pool).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        let all = [
            (BcFormat::Bc7, ATEX_FLAG_SRGB, &packed.base_color_bc7),
            (BcFormat::Bc5, ATEX_FLAG_NORMAL, &packed.normal_bc5),
            (BcFormat::Bc7, ATEX_FLAG_ORM, &packed.orm_bc7),
        ];
        for (file, (format, flags, levels)) in files.iter().zip(all) {
            // Written under another name first, so that nobody reads half of it.
            let part = file.with_extension(format!("part{}", std::process::id()));
            let bytes = encode_atex(SIDE, SIDE, Some(format), flags, levels);
            let done = std::fs::write(&part, bytes).and_then(|_| std::fs::rename(&part, file));
            done.map_err(|e| format!("{}: {e}", file.display()))?;
        }
    }
    let [color, normal, surface] = files.map(PictureFile::Ready);
    Ok([color, normal, surface, PictureFile::None])
}

/// From the shape language. `mat oak` colours a part.
fn described(text: &str) -> Result<Shape> {
    let made = aero_shape::shape(text).map_err(|e| e.to_string())?;
    let mut mesh = made.mesh.clone();
    if mesh.normals.len() != mesh.positions.len() {
        mesh.recompute_normals();
    }
    if mesh.uvs.len() != mesh.positions.len() {
        mesh.apply_box_uvs(1.0);
    }
    let triangles: Vec<[u32; 3]> = mesh.indices.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect();
    if triangles.is_empty() {
        return Err("nothing is left of it".into());
    }
    let mut colors = Vec::new();
    if made.parts.iter().any(|p| p.material != "default") {
        colors.resize(mesh.positions.len(), Vec4::ONE);
        for part in made.parts.iter().filter(|p| p.material != "default") {
            let color = color_of(&part.material)?;
            for t in triangles.iter().skip(part.tri_start).take(part.tri_count) {
                t.iter().for_each(|v| colors[*v as usize] = color);
            }
        }
    }
    Ok(Shape { positions: mesh.positions, normals: mesh.normals, uvs: mesh.uvs, triangles, colors, ..Shape::default() })
}

/// What a material looks like from far away.
fn color_of(name: &str) -> Result<Vec4> {
    let kind = MatKind::from_name(name).ok_or_else(|| {
        format!("no material '{name}', only: {}", aero_paint::MAT_NAMES.iter().map(|n| n.replace(' ', "-")).collect::<Vec<_>>().join(" "))
    })?;
    let params = MaterialParams::default();
    let mut sum = Vec3::ZERO;
    for i in 0..64 {
        let [r, g, b] = kind.sample((i % 8) as f32 / 8.0 + 0.06, (i / 8) as f32 / 8.0 + 0.06, &params).albedo;
        sum += Vec3::new(r, g, b);
    }
    // The entity's own colour, which is 0.8 if nobody has chosen one, is multiplied with this.
    Ok((sum / 64.0 / 0.6).min(Vec3::ONE).extend(1.0))
}

/// What `land` understands, with what it takes if nothing is said.
struct Land {
    /// Metres on each side.
    size: f32,
    /// Between the lowest and the highest point, about.
    height: f32,
    seed: u32,
    /// Metres from one hill to the next.
    hills: f32,
    /// 0 is round hills, 1 is sharp mountains.
    ridge: f32,
    /// Metres of each terrace, or 0.
    step: f32,
    /// How long rain has worn it down, from 0 to 1.
    worn: f32,
    /// A level place in the middle, with this radius.
    flat: f32,
    /// 1 lets it sink at its edges, for an island.
    island: f32,
    /// Metres between two points.
    cell: f32,
    /// 0 leaves out the colours of grass, rock, sand and snow.
    colors: f32,
}

impl Land {
    fn read(words: &str) -> Result<Land> {
        let mut l = Land {
            size: 100.0, height: 8.0, seed: 1, hills: 0.0, ridge: 0.0, step: 0.0, worn: 0.3, flat: 0.0, island: 0.0,
            cell: 0.0, colors: 1.0,
        };
        for (i, word) in words.split_whitespace().enumerate() {
            let (key, text) = word.split_once('=').unwrap_or(("size", word));
            let value: f32 = text.parse().ok().filter(|v: &f32| v.is_finite()).ok_or(format!("'{text}' isn't a number"))?;
            let put = |to: &mut f32, least: f32, most: f32| -> Result<()> {
                *to = value;
                if (least..=most).contains(&value) { Ok(()) } else { Err(format!("{key} goes from {least} to {most}, not {value}")) }
            };
            match key {
                "size" if i == 0 || word.contains('=') => put(&mut l.size, 1.0, 4000.0)?,
                "height" => put(&mut l.height, 0.0, 1000.0)?,
                "hills" => put(&mut l.hills, 1.0, 4000.0)?,
                "ridge" => put(&mut l.ridge, 0.0, 1.0)?,
                "step" => put(&mut l.step, 0.0, 100.0)?,
                "worn" => put(&mut l.worn, 0.0, 1.0)?,
                "flat" => put(&mut l.flat, 0.0, 2000.0)?,
                "island" => put(&mut l.island, 0.0, 1.0)?,
                "cell" => put(&mut l.cell, 0.1, 100.0)?,
                "colors" => put(&mut l.colors, 0.0, 1.0)?,
                "seed" => l.seed = text.parse().map_err(|_| format!("seed is a whole number, not {text}"))?,
                _ => {
                    return Err(format!(
                        "land doesn't know '{word}'. It is `land SIZE` and then any of height= seed= hills= ridge= step= worn= \
                         flat= island= cell= colors="
                    ))
                }
            }
        }
        if l.hills == 0.0 {
            l.hills = (l.size * 0.3).clamp(4.0, 120.0);
        }
        Ok(l)
    }
}

/// Hills with their middle at 0,0,0.
fn land(words: &str) -> Result<Shape> {
    let l = Land::read(words)?;
    // More than 256 squares on a side take too long to make while somebody plays.
    let wanted = if l.cell > 0.0 { l.size / l.cell } else { l.size / 1.25 };
    let cells = (wanted as usize).clamp(24, 256);
    let cell = l.size / cells as f32;
    let pool = Pool::new(4);
    let layer = |ridge: bool, amp: f32| NoiseLayer { freq: 1.0 / l.hills, amp, octaves: 5, seed: l.seed, ridge };
    let layers = [layer(false, l.height * (1.0 - l.ridge) * 1.2), layer(true, l.height * l.ridge)];
    let terrace = (l.step > 0.0).then_some(Terrace { step: l.step, sharpness: 0.85 });
    let mut tile = TerrainTile::generate(0, 0, cells + 1, cell, &layers, terrace, &[], &pool);
    if l.worn > 0.0 && l.height > 0.0 {
        hydraulic_erosion(&mut tile, (12_000.0 * l.worn) as usize, l.seed as u64, &pool);
        thermal_erosion(&mut tile, (12.0 * l.worn) as usize, cell * 0.9, 0.2, &pool);
    }
    // Ridges only go up. Their middle belongs at 0, too.
    let lift = l.height * l.ridge * 0.5;
    let half = l.size * 0.5;
    let smooth = |t: f32| {
        let t = t.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    for (i, h) in tile.heights.iter_mut().enumerate() {
        let at = Vec2::new((i % (cells + 1)) as f32 * cell - half, (i / (cells + 1)) as f32 * cell - half);
        *h -= lift;
        if l.flat > 0.0 {
            *h *= smooth((at.length() - l.flat) / (l.flat * 0.6).max(cell * 2.0));
        }
        if l.island > 0.0 {
            let out = smooth((at.length() / half - 0.55) / 0.45) * l.island;
            *h = *h * (1.0 - out) - l.height * 0.6 * out;
        }
    }
    let mut s = build_lod_shape(&tile, 0, [0; 4], l.height * 0.25 + cell);
    for (p, uv) in s.positions.iter_mut().zip(&mut s.uvs) {
        *p -= Vec3::new(half, 0.0, half);
        // A picture that repeats once per metre does so here, too.
        *uv = Vec2::new(p.x, p.z);
    }
    if l.colors > 0.0 {
        s.colors = s.positions.iter().zip(&s.normals).map(|(p, n)| ground(*p, *n, &l)).collect();
    }
    Ok(s)
}

/// Rock where it is steep, sand below, snow on high mountains, and grass elsewhere.
fn ground(p: Vec3, n: Vec3, l: &Land) -> Vec4 {
    let patch = perlin(p * 0.35, l.seed) * 0.5 + perlin(p * 0.06, l.seed + 1) * 0.5;
    let ramp = |from: f32, to: f32, v: f32| ((v - from) / (to - from)).clamp(0.0, 1.0);
    let grass = Vec3::new(0.16, 0.27, 0.07) * (1.0 + patch * 0.5);
    let dry = Vec3::new(0.36, 0.31, 0.14);
    let mut c = grass.lerp(dry, ramp(0.05, 0.6, patch));
    let low = -l.height * if l.island > 0.0 { 0.2 } else { 0.42 };
    c = c.lerp(Vec3::new(0.66, 0.56, 0.36), ramp(low + l.height * 0.05, low, p.y + patch));
    if l.height > 40.0 {
        c = c.lerp(Vec3::splat(0.95), ramp(l.height * 0.25, l.height * 0.33, p.y + patch * l.height * 0.08));
    }
    let steep = ramp(0.86, 0.74, n.y - patch * 0.05);
    c = c.lerp(Vec3::new(0.3, 0.28, 0.26) * (1.0 + patch * 0.4), steep);
    // The usual colour of a thing is 0.8, and this is multiplied with it as light.
    (c * 1.5).min(Vec3::ONE).max(Vec3::ZERO).extend(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn making() -> Making {
        Making::new(std::env::temp_dir().join(format!("aero-made-{}", std::process::id())))
    }

    #[test]
    fn descriptions_become_shapes() {
        let making = making();
        let shape = making.shape("box 2 1 3 bevel 0.1 mat oak | join cylinder 0.1 1 at 0 1 0 mat steel").unwrap().unwrap();
        shape.validate().unwrap();
        assert_ne!(shape.colors[0], *shape.colors.last().unwrap());
        assert!(making.shape("box").is_none() && making.shape("robot.glb").is_none() && making.shape("box 2.glb").is_none());
        assert!(making.shape("box 2 one 3").unwrap().unwrap_err().contains("one"));
        assert!(making.shape("box 1 1 1 mat cheese").unwrap().unwrap_err().contains("oak"));
    }

    #[test]
    fn land_is_as_large_and_as_flat_as_said() {
        let making = making();
        let shape = making.shape("land 60 height=6 seed=3 flat=8").unwrap().unwrap();
        shape.validate().unwrap();
        let top = |s: &Shape| s.positions[..s.positions.len() - 4 * 49].to_vec();
        for p in top(&shape) {
            assert!(p.x.abs() < 30.01 && p.z.abs() < 30.01 && p.y.abs() < 7.0, "{p:?}");
            assert!(p.xz().length() > 7.9 || p.y.abs() < 1e-3, "{p:?}");
        }
        for t in &shape.triangles[..100] {
            let [a, b, c] = t.map(|i| shape.positions[i as usize]);
            assert!((b - a).cross(c - a).y > 0.0);
        }
        let again = making.shape("land 60 height=6 seed=3 flat=8").unwrap().unwrap();
        assert_eq!(shape.positions, again.positions);
        for wrong in ["land big", "land 60 heigth=3", "land 60 70", "land 60 worn=7"] {
            assert!(making.shape(wrong).unwrap().is_err(), "{wrong}");
        }
    }

    #[test]
    fn only_recipes_are_painted() {
        let making = making();
        assert!(making.image("wall.png").is_none() && making.image("some-picture").is_none());
        assert_eq!(making.image("old brick | moss 0.4").unwrap()[0], PictureFile::Waiting);
        assert!(matches!(&making.image("oak planks=many").unwrap()[0], PictureFile::Broken(why) if why.contains("many")));
    }
}
