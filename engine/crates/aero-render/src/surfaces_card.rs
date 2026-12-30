//! The game's surfaces on a graphics card: two images for each sheet, and a list of them for the shaders.
use crate::surfaces::{Surface, Surfaces, SHEETS};
use crate::Result;
use aero_gpu::{Commands, Format, Gpu, Image, ImageDesc};

/// Matches `Sheet` in frame.glsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SheetData {
    /// What is multiplied onto the colour, or 0 if there is no such sheet.
    pub image: u32,
    /// Red and green lean the normal, blue is how high it is. 0 if it is flat, or if bumps cost too much.
    pub lean: u32,
    /// Rounds for one metre.
    pub over: f32,
    pub shine: f32,
}

/// Metres from the lowest to the highest place of a sheet whose BUMP is 1.
const DEEP: f32 = 0.04;

#[derive(Default)]
pub(crate) struct SurfacesOnCard {
    images: Vec<Image>,
    pub list: Vec<SheetData>,
    /// Which sheets these are, and whether they have bumps.
    made: Option<(u32, bool)>,
}

/// Which way the surface leans at each pixel, and how high it is there.
fn leans(s: &Surface, heights: &[u8]) -> Vec<u8> {
    let side = s.levels[0].side;
    let high = |x: usize, y: usize| heights[y % side * side + x % side] as f32 * (1.0 / 255.0);
    // Two pixels lie between those that are compared.
    let steep = s.bump * DEEP * side as f32 * s.over * 0.5;
    let byte = |v: f32| (v * 127.5 + 127.5).round().clamp(0.0, 255.0) as u8;
    let mut out = Vec::with_capacity(side * side * 4);
    for i in 0..side * side {
        let (x, y) = (i % side, i / side);
        // To the right, and up in the picture.
        let (right, up) = ((high(x + side - 1, y) - high(x + 1, y)) * steep, (high(x, y + 1) - high(x, y + side - 1)) * steep);
        let size = 1.0 / (right * right + up * up + 1.0).sqrt();
        out.extend([byte(right * size), byte(up * size), heights[i], 255]);
    }
    out
}

/// The same in half the size.
fn halved(pixels: &[u8], side: usize) -> Vec<u8> {
    let half = side / 2;
    let at = |i: usize, n: usize| pixels[i * 4 + n] as u32;
    let mean = |i: usize| {
        let i = i / half * 2 * side + i % half * 2;
        std::array::from_fn::<u8, 4, _>(|n| ((at(i, n) + at(i + 1, n) + at(i + side, n) + at(i + side + 1, n) + 2) / 4) as u8)
    };
    (0..half * half).flat_map(mean).collect()
}

fn image(c: &mut Commands, side: usize, levels: &[Vec<u8>]) -> Result<Image> {
    let desc = ImageDesc { width: side as u32, height: side as u32, mips: levels.len() as u32, format: Format::Rgba8, ..Default::default() };
    let image = c.gpu.image(&desc)?;
    for (n, level) in levels.iter().enumerate() {
        if let Err(e) = c.write_image(&image, n as u32, 0, level) {
            c.gpu.destroy_image(&image);
            return Err(e);
        }
    }
    Ok(image)
}

impl SurfacesOnCard {
    /// Brings them to the card if they are others than before.
    pub fn follow(&mut self, c: &mut Commands, from: &Surfaces, has_bumps: bool) -> Result<()> {
        if self.made == Some((from.changes, has_bumps)) {
            return Ok(());
        }
        self.made = Some((from.changes, has_bumps));
        self.images.drain(..).for_each(|i| c.gpu.destroy_image(&i));
        self.list.clear();
        let Some(all) = from.some() else { return Ok(()) };
        self.list.resize(SHEETS, SheetData::default());
        for (s, out) in all.iter().zip(&mut self.list) {
            let Some(s) = s else { continue };
            let side = s.levels[0].side;
            let levels: Vec<Vec<u8>> = s.levels.iter().map(|l| l.pixels.iter().flat_map(|p| p.to_le_bytes()).collect()).collect();
            let color = image(c, side, &levels)?;
            self.images.push(color);
            (out.image, out.over, out.shine) = (color.texture, s.over, s.shine);
            if let Some(heights) = s.heights.as_ref().filter(|_| has_bumps && (s.bump > 0.0 || s.shine != 0.0)) {
                let mut levels = vec![leans(s, heights)];
                for n in 1..s.levels.len() {
                    levels.push(halved(&levels[n - 1], side >> (n - 1)));
                }
                let lean = image(c, side, &levels)?;
                self.images.push(lean);
                out.lean = lean.texture;
            }
        }
        c.barrier(Commands::COPY, Commands::COMPUTE | Commands::RASTER);
        Ok(())
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        self.images.iter().for_each(|i| gpu.destroy_image(i));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_groove_leans_to_its_middle() {
        let side = 8;
        let mut s = Surface::new(1.0, side, &vec![128; side * side * 4]);
        s.bump = 1.0;
        // Low at column 4.
        let heights: Vec<u8> = (0..side * side).map(|i| if i % side == 4 { 0 } else { 255 }).collect();
        let all = leans(&s, &heights);
        let red = |x: usize| all[x * 4] as i32 - 128;
        assert!(red(3) > 5 && red(5) < -5 && red(1).abs() < 2, "left of it to the right: {} {}", red(3), red(5));
        assert!((all[1] as i32 - 128).abs() < 2);
        assert_eq!(halved(&all, side).len(), 4 * 4 * 4);
    }
}
