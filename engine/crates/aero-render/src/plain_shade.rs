//! Shadows of the plain way: one map for what never moves, which is drawn again only when the player has gone some way,
//! and a smaller one for everything else, new in each picture.
use crate::book::Book;
use crate::camera::Eye;
use crate::data::{Instance, Rows, STILL};
use crate::plain_turn::View;
use crate::plain_work::{Darks, Things, Work};
use crate::scene::Sun;
use crate::Result;
use aero_gpu::{Commands, Format, Gpu, Image, ImageDesc, Pass, Target};
use aero_jobs::Pool;
use aero_math::{Frustum, Mat4, Quat, Vec3, Vec4};

/// Texels along a side of each map, and the metres that it covers.
pub(crate) const STILL_SIDE: u32 = 1280;
pub(crate) const STILL_WIDE: f32 = 64.0;
pub(crate) const MOVING_SIDE: u32 = 1024;
pub(crate) const MOVING_WIDE: f32 = 36.0;
/// Metres from the first depth of a map to its last.
pub(crate) const DEEP: f32 = 600.0;
/// How far the middle may be from where it should be, as a part of the width.
pub(crate) const SLACK: f32 = 0.09;

/// What the sun looks at.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Square {
    pub matrix: Mat4,
    pub texel: f32,
    pub middle: Vec3,
}

impl Square {
    /// `middle` is moved to a whole texel, or shadows of still things would crawl.
    pub fn new(middle: Vec3, sun: Vec3, wide: f32, side: u32) -> Square {
        let up = if sun.y.abs() > 0.99 { Vec3::X } else { Vec3::Y };
        let rotation = Quat::look(-sun, up);
        let texel = wide / side as f32;
        let mut local = rotation.conjugate() * middle;
        local.x = (local.x / texel).round() * texel;
        local.y = (local.y / texel).round() * texel;
        local.z = (local.z / 16.0).round() * 16.0;
        let matrix = Mat4::orthographic(wide * 0.5, wide * 0.5, -DEEP * 0.5, DEEP * 0.5) * Mat4::view(rotation * local, rotation);
        Square { matrix, texel, middle }
    }

    /// From the world to places on the map, from 0 to 1, and depth. A little nearer to the sun, against rounding.
    pub fn to_map(&self) -> Rows {
        let m = self.matrix.transpose();
        let half = Vec4::new(0.0, 0.0, 0.0, 0.5);
        [m.x * 0.5 + half, m.y * 0.5 + half, m.z + Vec4::new(0.0, 0.0, 0.0, self.texel * 0.6 / DEEP)]
    }
}

/// The middle of a square of this width: most of what a camera sees is in front of it.
pub(crate) fn ahead_of(eye: &Eye, wide: f32, part: f32) -> Vec3 {
    let ahead = eye.place.rotation * -Vec3::Z;
    let ahead = Vec3::new(ahead.x, 0.0, ahead.z).normalize_or(Vec3::ZERO);
    if eye.camera.flat > 0.0 { eye.place.position } else { eye.place.position + ahead * (wide * part) }
}

/// The maps that a picture uses.
pub(crate) struct Squares {
    pub still: Square,
    pub moving: Square,
    pub triangles: u32,
}

pub(crate) struct Shades {
    pub still: Image,
    pub moving: Image,
    /// What `still` shows, and from which way.
    known: Option<(Square, Vec3)>,
}

impl Shades {
    pub fn new(gpu: &mut Gpu) -> Result<Shades> {
        let mut image = |side| gpu.image(&ImageDesc { width: side, height: side, format: Format::Depth, target: true, ..Default::default() });
        Ok(Shades { still: image(STILL_SIDE)?, moving: image(MOVING_SIDE)?, known: None })
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        gpu.destroy_image(&self.still);
        gpu.destroy_image(&self.moving);
    }

    /// `restless` says for each of the first instances, which stay from picture to picture, whether it moved lately,
    /// `has_new` that what is still is another now.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, c: &mut Commands, book: &Book, pool: &Pool, work: &mut Work, things: &Things, restless: &[u64], eye: &Eye, sun: &Sun, has_new: bool) -> Result<Squares> {
        let middle = ahead_of(eye, STILL_WIDE, 0.36);
        let fits = self.known.filter(|(s, way)| !has_new && (s.middle - middle).length() < STILL_WIDE * SLACK && (*way - sun.way).length() < 0.003);
        let moving = Square::new(ahead_of(eye, MOVING_WIDE, 0.3), sun.way, MOVING_WIDE, MOVING_SIDE);
        let first = things.instances.as_ptr();
        // Those behind the steady ones are new in each picture, whatever they say.
        let number = |i: &Instance| (i as *const Instance as usize - first as usize) / std::mem::size_of::<Instance>();
        let stays = |i: &Instance| i.flags & STILL != 0 && restless.get(number(i)) == Some(&0);
        let pipeline = book.get("plain dark")?;
        let mut triangles = 0;
        let still = match fits {
            Some((square, _)) => square,
            None => {
                let square = Square::new(middle, sun.way, STILL_WIDE, STILL_SIDE);
                let darks = shade(c, pool, work, things, &square, STILL_SIDE, &stays)?;
                triangles += darks.count / 3;
                c.zone("shadows of still things", |c| fill(c, &pipeline, &self.still, &darks));
                self.known = Some((square, sun.way));
                square
            }
        };
        let darks = shade(c, pool, work, things, &moving, MOVING_SIDE, &|i| !stays(i))?;
        triangles += darks.count / 3;
        c.zone("shadows", |c| fill(c, &pipeline, &self.moving, &darks));
        Ok(Squares { still, moving, triangles })
    }
}

fn shade(c: &mut Commands, pool: &Pool, work: &mut Work, things: &Things, square: &Square, side: u32, wanted: &dyn Fn(&Instance) -> bool) -> Result<Darks> {
    let planes = Frustum::new(&square.matrix).planes.map(|p| p.normal.extend(-p.offset));
    // What stands between the sun and the square counts too, however far away.
    work.shade(c, pool, things, &View { matrix: square.matrix, size: [side as f32; 2] }, &planes[..4], square.texel, wanted)
}

fn fill(c: &mut Commands, pipeline: &aero_gpu::Pipeline, to: &Image, darks: &Darks) {
    c.begin(&Pass { depth: Some(Target::clear(to, [0.0; 4])), bias: [-2.0, -1.5], ..Default::default() });
    if darks.count > 0 {
        c.draw_indexed(pipeline, &[darks.vertices], &darks.corners, 0, darks.count);
    }
    c.end();
}
