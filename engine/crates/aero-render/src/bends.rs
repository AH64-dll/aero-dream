//! `bones_2d`: a sprite as a grid whose corners follow other things, so that a flat picture bends like a body.
use aero_anim::anim2d::{Skeleton2D, SkinVertex2D, SkinnedMesh2D, Transform2D};
use aero_anim::NO_PARENT;
use aero_math::{atan2, Affine, Vec2, Vec3};
use aero_script::{Bones2D, Sprite};
use aero_world::{Entity, World};
use std::rc::Rc;

/// A grid at rest, and how much each corner of it belongs to each bone.
pub(crate) struct Grid {
    /// What it was made from.
    words: String,
    size: Vec2,
    pub cells: [usize; 2],
    names: Vec<String>,
    skeleton: Skeleton2D,
    mesh: SkinnedMesh2D,
}

#[derive(Clone)]
pub(crate) struct Bend {
    pub grid: Rc<Grid>,
    /// In the order of the words. One that isn't there keeps still.
    bones: Vec<Option<Entity>>,
}

/// `NAME=X,Y` or `NAME=X,Y,X2,Y2`: where a bone begins and ends on the picture, in metres from its middle.
fn read(words: &str) -> Vec<(String, Vec2, Vec2)> {
    let one = |word: &str| {
        let (name, at) = word.split_once('=')?;
        let n: Vec<f32> = at.split(',').map(|v| v.parse::<f32>().ok().filter(|v| v.is_finite())).collect::<Option<_>>()?;
        match n[..] {
            [x, y] => Some((name.to_string(), Vec2::new(x, y), Vec2::new(x, y))),
            [x, y, u, v] => Some((name.to_string(), Vec2::new(x, y), Vec2::new(u, v))),
            _ => None,
        }
    };
    words.split_whitespace().take(64).filter_map(one).collect()
}

fn away(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let along = b - a;
    let long = along.length_squared();
    let t = if long > 1e-10 { ((p - a).dot(along) / long).clamp(0.0, 1.0) } else { 0.0 };
    (a + along * t - p).length()
}

impl Grid {
    fn new(words: &str, size: Vec2, cells: [usize; 2]) -> Grid {
        let bones = read(words);
        let near = size.length().max(1e-3) * 0.02;
        let mut vertices = Vec::with_capacity((cells[0] + 1) * (cells[1] + 1));
        for row in 0..=cells[1] {
            for column in 0..=cells[0] {
                let part = Vec2::new(column as f32 / cells[0] as f32 - 0.5, 0.5 - row as f32 / cells[1] as f32);
                let at = part * size;
                // The nearest bone has nearly all of it, but where two meet the picture bends softly.
                let mut all: Vec<(u32, f32)> = bones.iter().enumerate().map(|(i, b)| (i as u32, away(at, b.1, b.2) + near)).collect();
                all.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
                let mut vertex = SkinVertex2D { bind_pos: at, joints: [0; 4], weights: [0.0; 4] };
                for (i, (bone, far)) in all.iter().take(4).enumerate() {
                    let share = all[0].1 / far;
                    (vertex.joints[i], vertex.weights[i]) = (*bone, share * share * share * share);
                }
                vertices.push(vertex);
            }
        }
        let rest = bones.iter().map(|b| Transform2D { pos: b.1, ..Default::default() }).collect();
        Grid {
            words: words.into(),
            size,
            cells,
            skeleton: Skeleton2D::new(vec![NO_PARENT; bones.len()], rest),
            names: bones.into_iter().map(|b| b.0).collect(),
            mesh: SkinnedMesh2D { vertices, indices: Vec::new() },
        }
    }
}

impl Bend {
    /// `old` are those of the last tick, whose grids are used again.
    pub fn new(world: &World, own: Entity, bones: &Bones2D, sprite: &Sprite, old: &[Bend]) -> Bend {
        let words = world.texts.get(bones.bones);
        let cells = [bones.cells.x, bones.cells.y].map(|n| (n.round() as usize).clamp(1, 32));
        let known = old.iter().find(|b| b.grid.words == words && b.grid.size == sprite.size && b.grid.cells == cells);
        let grid = known.map_or_else(|| Rc::new(Grid::new(words, sprite.size, cells)), |b| b.grid.clone());
        // The copy of a figure for another player has copies of its bones, too: arm-p2 for hero-p2.
        let name = world.name(own);
        let copy = name.rfind("-p").map(|at| &name[at..]).filter(|end| end[2..].parse::<u32>().is_ok());
        let find = |bone: &String| copy.and_then(|end| world.lookup(&format!("{bone}{end}"))).or_else(|| world.lookup(bone));
        let bones = grid.names.iter().map(find).collect();
        Bend { grid, bones }
    }

    /// Where the corners of the grid are now, row by row from the top left, in the space of the picture.
    pub fn corners(&self, own: &Affine, place: impl Fn(Entity) -> Option<Affine>) -> Vec<Vec2> {
        let mut now = self.grid.skeleton.bind_local.clone();
        let whole = |v: f32| if v.abs() > 1e-6 { v } else { 1e-6 };
        // In a mirror everything turns the other way.
        let mirrored = if own.scale.x * own.scale.y < 0.0 { -1.0 } else { 1.0 };
        for (bone, to) in self.bones.iter().zip(&mut now) {
            let Some(at) = bone.and_then(&place) else { continue };
            let local = own.inverse_point(at.position);
            let right = own.rotation.conjugate() * at.rotation * Vec3::X;
            *to = Transform2D {
                pos: Vec2::new(local.x, local.y),
                angle: atan2(right.y, right.x) * mirrored,
                scale: Vec2::new(at.scale.x / whole(own.scale.x), at.scale.y / whole(own.scale.y)),
            };
        }
        let mut out = vec![Vec2::ZERO; self.grid.mesh.vertices.len()];
        self.grid.mesh.skin_into(&self.grid.skeleton, &now, &mut out);
        out
    }
}
