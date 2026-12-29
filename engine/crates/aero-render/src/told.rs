//! Why one pixel of a picture looks as it does: what the light pass, the water and the end of the frame found there.
use crate::{Renderer, Result};
use aero_gpu::{Buffer, Gpu, Memory};
use aero_math::Vec3;
use aero_world::Entity;

/// The whole picture in colours that tell how bright it comes out. The numbers match `PART_` in frame.glsl.
pub(crate) const BRIGHT: u32 = 1;
pub(crate) const THROUGH: u32 = 9;
pub(crate) const MIRROR: u32 = 14;

/// How many numbers the shaders write. Matches `Told` there.
const ROOM: usize = 16;

/// All about one pixel. Light is as it arrives at the eye, before exposure and fog.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Told {
    /// Whose surface it is, or nothing where the sky is.
    pub surface: Option<Surface>,
    /// What lies in front of the surface.
    pub water: Option<ThroughWater>,
    /// The colour on the screen, from 0 to 1.
    pub shown: Vec3,
    /// What light is multiplied by, and the mean brightness that the exposure comes from, in stops.
    pub exposure: f32,
    pub metered: f32,
    /// All light that arrives, with water, glass, smoke and fog.
    pub whole: Vec3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    pub entity: Option<Entity>,
    pub at: Vec3,
    pub metres: f32,
    pub normal: Vec3,
    pub color: Vec3,
    pub roughness: f32,
    pub metal: f32,
    pub clear: f32,
    /// The coat, the fibres and the wax of its material.
    pub coat: f32,
    pub fuzz: f32,
    pub waxy: f32,
    /// How much of the sun gets here through clouds, smoke and what is in its way, from 0 to 1.
    pub sunlit: f32,
    /// How open its own images say that it is: 0 is deep in a crack.
    pub open: f32,
    /// The cosine of the angle at which it is seen. Near 0 things mirror more.
    pub faces: f32,
    /// How many lamps reach this far.
    pub lamps_near: u32,
    pub by_sun: Vec3,
    pub by_lamps: Vec3,
    /// Matt light from the sky and from all other things, and what is mirrored.
    pub by_all: Vec3,
    pub by_mirror: Vec3,
    pub glow: Vec3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThroughWater {
    /// Metres from the eye to the water, and through it to what is seen below.
    pub metres: f32,
    pub path: f32,
    /// Metres below the surface, or nothing if no ground is seen.
    pub deep: Option<f32>,
    /// How much of each colour is left after that way.
    pub stays: Vec3,
    /// How much of what is above gets mirrored, and what that is.
    pub mirrors: f32,
    pub by_mirror: Vec3,
    pub by_lamps: Vec3,
    pub from_below: Vec3,
}

/// Where the GPU writes them.
pub(crate) struct Asked {
    to: Buffer,
}

impl Asked {
    pub fn new(gpu: &mut Gpu) -> Result<Asked> {
        let to = gpu.buffer(16 * ROOM as u64, Memory::Readback)?;
        // What isn't written to there wasn't found.
        to.write(0, &[[0f32; 4]; ROOM]);
        Ok(Asked { to })
    }

    pub fn address(&self) -> u64 {
        self.to.address
    }

    /// Once the GPU is done with the picture.
    pub fn read(&self, renderer: &Renderer) -> Told {
        let t: Vec<[f32; 4]> = self.to.read(0, ROOM);
        let color = |i: usize| Vec3::new(t[i][0], t[i][1], t[i][2]);
        let owner = t[7][3].to_bits();
        // The light pass writes 1 there for every surface.
        let surface = (t[8][3] == 1.0).then(|| Surface {
            entity: owner.checked_sub(1).and_then(|i| renderer.drawn.get(i as usize)).copied(),
            at: color(0),
            metres: t[0][3],
            normal: color(1),
            roughness: t[1][3],
            color: color(2),
            metal: t[2][3],
            by_sun: color(3),
            sunlit: t[3][3],
            by_lamps: color(4),
            lamps_near: t[4][3] as u32,
            by_all: color(5),
            open: t[5][3],
            by_mirror: color(6),
            faces: t[6][3],
            glow: color(7),
            clear: t[9][0],
            coat: t[9][1],
            fuzz: t[9][2],
            waxy: t[9][3],
        });
        let water = (t[11][3] > 0.0).then(|| ThroughWater {
            stays: color(10),
            path: t[10][3],
            by_lamps: color(11),
            metres: t[11][3],
            from_below: color(12),
            deep: (t[12][3] >= 0.0).then_some(t[12][3]),
            by_mirror: color(13),
            mirrors: t[13][3],
        });
        Told { surface, water, shown: color(14), exposure: t[14][3], metered: t[15][0], whole: Vec3::new(t[15][1], t[15][2], t[15][3]) }
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        gpu.destroy_buffer(&self.to);
    }
}
