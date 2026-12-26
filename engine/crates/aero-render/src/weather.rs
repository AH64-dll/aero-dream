//! Rain and snow: what falls, how wet and white the ground has become, and what is under a roof. Only pictures know
//! about it. Matches `shaders/render/weather.glsl`.
use crate::book::Book;
use crate::Result;
use aero_gpu::{Commands, Format, Gpu, Image, ImageDesc};
use aero_math::Vec3;
use aero_script::components::Sky;

/// Matches ABOVE in weather.glsl.
const ABOVE: u32 = 512;
/// Metres that the eye may go in one frame before the map of roofs is looked at anew.
const JUMP: f32 = 12.0;

#[repr(C)]
#[derive(Clone, Copy)]
struct Data {
    rain: f32,
    snow: f32,
    wet: f32,
    white: f32,
    fall: Vec3,
    above: u32,
}

#[derive(Default)]
pub(crate) struct Weather {
    above: Option<Image>,
    eye: Vec3,
    turn: u32,
    is_known: bool,
    wet: f32,
    white: f32,
    seconds: Option<f64>,
}

/// Goes to `goal` within `up` seconds from nothing to all, or `down` seconds back.
fn follow(value: &mut f32, goal: f32, dt: f32, up: f32, down: f32) {
    let step = if goal > *value { dt / up } else { dt / down };
    *value += (goal - *value).clamp(-step, step);
}

impl Weather {
    pub fn destroy(self, gpu: &mut Gpu) {
        self.above.iter().for_each(|i| gpu.destroy_image(i));
    }

    /// Rain and snow don't fall from a clear sky.
    pub fn sky(sky: &Sky) -> Sky {
        let falls = sky.rain.max(sky.snow);
        let covered = if falls > 0.0 { 0.75 + 0.25 * falls } else { 0.0 };
        Sky { clouds: sky.clouds.max(covered), shade: sky.shade.max(covered * 0.8), ..*sky }
    }

    fn pass(&mut self, sky: &Sky, seconds: f64) {
        let wet = sky.wet.max((sky.rain * 3.0).min(1.0)).max((sky.snow * 0.5).min(0.3));
        let white = sky.white.max((sky.snow * 3.0).min(1.0));
        match self.seconds.replace(seconds) {
            // What was asked for lies there at once, and what falls takes its time.
            Some(before) if (0.0..5.0).contains(&(seconds - before)) => {
                let dt = (seconds - before) as f32;
                follow(&mut self.wet, wet, dt, 12.0 / sky.rain.max(0.1), 90.0);
                // Rain washes it away.
                follow(&mut self.white, white, dt, 40.0 / sky.snow.max(0.1), if sky.rain > 0.0 { 25.0 } else { 60.0 });
                (self.wet, self.white) = (self.wet.max(sky.wet), self.white.max(sky.white));
            }
            _ => (self.wet, self.white) = (wet, white),
        }
    }

    /// The address for the frame, or 0 in dry weather.
    pub fn data(&mut self, c: &mut Commands, sky: &Sky, eye: Vec3, seconds: f64, has_rays: bool) -> Result<u64> {
        self.pass(sky, seconds);
        if self.wet.max(self.white).max(sky.rain).max(sky.snow) <= 0.0 {
            self.is_known = false;
            return Ok(0);
        }
        if has_rays && self.above.is_none() {
            let image = c.gpu.image(&ImageDesc { width: ABOVE, height: ABOVE, format: Format::R32f, ..Default::default() })?;
            c.clear_image(&image, [-1e6, 0.0, 0.0, 0.0]);
            c.barrier(Commands::COPY, Commands::COMPUTE);
            self.above = Some(image);
        }
        if (eye - self.eye).length() > JUMP {
            self.is_known = false;
        }
        self.eye = eye;
        let above = if has_rays { self.above.map_or(0, |i| i.texture) } else { 0 };
        let fall = Vec3::Y * if sky.snow > sky.rain { -1.3 } else { -9.0 } + sky.wind * 0.6;
        c.data(&[Data { rain: sky.rain, snow: sky.snow, wet: self.wet, white: self.white, fall, above }])
    }

    /// Looks down at some places, and at all of them the first time.
    pub fn look_down(&mut self, c: &mut Commands, book: &Book, frame: u64) -> Result<()> {
        let Some(above) = &self.above else { return Ok(()) };
        let whole = !std::mem::replace(&mut self.is_known, true);
        self.turn = self.turn.wrapping_add(1);
        let groups = if whole { ABOVE / 8 } else { ABOVE / 64 };
        c.dispatch(&book.get("render/above.comp")?, &(frame, [above.storage, self.turn, whole as u32, 0]), [groups, groups, 1]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ground_gets_wet_and_dries() {
        let (mut w, mut sky) = (Weather::default(), Sky { wind: Vec3::ZERO, ..Sky::default() });
        w.pass(&sky, 0.0);
        assert_eq!((w.wet, w.white), (0.0, 0.0));
        sky.rain = 1.0;
        w.pass(&sky, 3.0);
        assert!(w.wet > 0.1 && w.wet < 0.5, "{}", w.wet);
        (1..10).for_each(|i| w.pass(&sky, 3.0 + i as f64 * 3.0));
        assert_eq!(w.wet, 1.0);
        sky.rain = 0.0;
        w.pass(&sky, 34.0);
        assert!(w.wet > 0.9 && w.wet < 1.0);
        // Another moment, as after a load: what is asked for is there.
        sky.white = 0.7;
        w.pass(&sky, 500.0);
        assert_eq!((w.wet, w.white), (0.0, 0.7));
        assert!(Weather::sky(&Sky { snow: 0.5, clouds: 0.1, ..sky }).clouds > 0.8);
    }
}
