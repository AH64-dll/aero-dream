//! Marks on surfaces for the GPU: what the `mark` components of the world look like in one picture.
use crate::cells::{Cells, Table};
use crate::scene::Scene;
use crate::{DustFilm, Result};
use aero_gpu::Commands;
use aero_math::{Quat, Vec3, Vec4};
use aero_script::Mark;
use aero_world::Entity;

/// In the order of the numbers in marks.comp.glsl.
pub const MARKS: [&str; 7] = ["soot", "crack", "splat", "puddle", "hole", "scratch", "dirt"];
pub(crate) const SOOT: u32 = 0;
pub(crate) const DIRT: u32 = 6;
pub(crate) const IMAGE: u32 = MARKS.len() as u32;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct MarkData {
    rows: [Vec4; 3],
    color: Vec3,
    strength: f32,
    kind: u32,
    image: u32,
    entity: u32,
    seed: u32,
    glow: f32,
    deep: f32,
    half_size: f32,
    image_size: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct MarksPush {
    pub frame: u64,
    pub cells: u64,
    pub marks: u64,
    pub to: [u32; 3],
}

/// One from the world.
#[derive(Clone)]
pub(crate) struct MarkSeen {
    pub entity: Entity,
    /// What it is on, if it is on one thing only.
    pub on: Option<Entity>,
    pub mark: Mark,
    pub kind: String,
    pub image: String,
}

#[derive(Default)]
pub(crate) struct Marks {
    cells: Cells,
}

impl Marks {
    /// Uploads them. `None` if there are none. `image` gives the number and size of a picture.
    pub fn fill(
        &mut self,
        c: &mut Commands,
        scene: &Scene,
        films: &[DustFilm],
        eye: Vec3,
        part: f32,
        mut image: impl FnMut(&mut Commands, &str) -> Option<(u32, u32)>,
        troubles: &mut Vec<String>,
    ) -> Result<Option<(u64, u64)>> {
        let mut all = Vec::with_capacity(scene.marks.len());
        let mut reach = Vec::with_capacity(scene.marks.len());
        for seen in &scene.marks {
            let m = &seen.mark;
            let Some(place) = scene.place(seen.entity, part) else { continue };
            let strength = m.strength * left(m);
            if strength <= 0.0 {
                continue;
            }
            let kind = MARKS.iter().position(|k| *k == seen.kind).map(|k| k as u32);
            let (kind, picture) = match kind {
                _ if !seen.image.is_empty() => {
                    let Some(picture) = image(c, &seen.image) else { continue };
                    (IMAGE, picture)
                }
                Some(kind) => (kind, (0, 0)),
                None if seen.kind.is_empty() => (0, (0, 0)),
                None => {
                    troubles.push(format!("no mark '{}'. It is one of: {}, or an image", seen.kind, MARKS.join(" ")));
                    continue;
                }
            };
            let half = (m.size * 0.5).max(1e-3);
            let axes = [Vec3::X, Vec3::Y, Vec3::Z].map(|a| place.rotation * a / half);
            // Dirt is brown if nobody chose a colour.
            let color = if kind == DIRT && m.color == Vec3::ONE { Vec3::new(0.42, 0.33, 0.24) } else { m.color };
            let [r, g, b] = [color.x, color.y, color.z].map(crate::scene::light);
            all.push(MarkData {
                rows: axes.map(|a| a.extend(-a.dot(place.position))),
                color: Vec3::new(r, g, b),
                strength,
                kind,
                image: picture.0,
                image_size: picture.1 as f32,
                entity: seen.on.map_or(u32::MAX, |e| e.index),
                seed: seen.entity.index.wrapping_mul(0x9e37_79b9) ^ seen.entity.generation,
                glow: m.glow,
                deep: if m.deep > 0.0 { (m.deep / half).min(1.0) } else { 0.5 },
                half_size: half,
            });
            // Soot is a ball, and the corners of the others' boxes are further away.
            reach.push((place.position, if kind == 0 { half } else { half * 1.7321 }));
        }
        for film in films {
            let half = film.size * 0.5;
            let turn = Quat::from_to(Vec3::Y, film.up);
            let axes = [Vec3::X, Vec3::Y, Vec3::Z].map(|a| turn * a / half);
            let [r, g, b] = [film.color.x, film.color.y, film.color.z].map(crate::scene::light);
            all.push(MarkData {
                rows: axes.map(|a| a.extend(-a.dot(film.at))),
                color: Vec3::new(r, g, b),
                strength: film.strength,
                glow: -1.0,
                kind: DIRT,
                entity: u32::MAX,
                seed: film.seed,
                deep: (1.4 / half).min(1.0),
                half_size: half,
                ..MarkData::default()
            });
            reach.push((film.at, half * 1.7321));
        }
        if all.is_empty() {
            return Ok(None);
        }
        let head = self.cells.fill(&reach, eye);
        let (starts, list) = (c.data(&self.cells.starts)?, c.data(&self.cells.list)?);
        Ok(Some((c.data(&[Table { head, starts, list }])?, c.data(&all)?)))
    }
}

/// How much of it is still there. It fades in the last third of its time.
pub(crate) fn left(m: &Mark) -> f32 {
    if m.seconds <= 0.0 { 1.0 } else { ((1.0 - m.age / m.seconds) * 3.0).clamp(0.0, 1.0) }
}
