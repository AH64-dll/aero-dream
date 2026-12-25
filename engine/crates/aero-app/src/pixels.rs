//! Keeps the frame rate by drawing fewer pixels when the GPU can't keep up. The renderer makes a full picture of them.

pub struct Pixels {
    /// Part of the width and height that is drawn.
    pub scale: f32,
    /// Never more than this.
    most: f32,
    /// Smoothed milliseconds of the GPU.
    cost: f32,
    wait: u32,
}

const LEAST: f32 = 0.45;
/// Frames until a change shows in the timings, and until they are smooth again.
const SETTLE: u32 = 24;

impl Pixels {
    pub fn new(most: f32) -> Pixels {
        Pixels { scale: most, most, cost: 0.0, wait: SETTLE }
    }

    /// After each frame, with what a recent one cost. Gives the scale for the next one.
    pub fn next(&mut self, cost: f32, rate: f32) -> f32 {
        if rate <= 0.0 {
            self.scale = self.most;
            return self.scale;
        }
        // The desktop and other programs need some of the GPU as well.
        let budget = 1000.0 / rate * 0.85;
        self.cost = if self.cost == 0.0 { cost } else { self.cost + (cost - self.cost) * 0.12 };
        self.wait = self.wait.saturating_sub(1);
        // Far too slow is worth a hurry.
        let is_urgent = self.wait < SETTLE / 2 && self.cost > budget * 1.6;
        if self.wait > 0 && !is_urgent {
            return self.scale;
        }
        if self.cost > budget || (self.cost < budget * 0.72 && self.scale < self.most) {
            // Some passes cost the same with any number of pixels, so this comes near in a few steps.
            let wanted = self.scale * (budget * 0.88 / self.cost.max(0.1)).sqrt();
            let step = (wanted.clamp(self.scale * 0.75, self.scale * 1.08) * 32.0).round() / 32.0;
            let new = step.clamp(LEAST.min(self.most), self.most);
            if new != self.scale {
                self.scale = new;
                self.wait = SETTLE;
                self.cost = 0.0;
            }
        }
        self.scale
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A GPU that needs `whole` milliseconds for all pixels, 3 of them for work that doesn't depend on their number.
    fn settle(pixels: &mut Pixels, whole: f32) -> (f32, u32) {
        let mut changes = 0;
        for i in 0..900 {
            let old = pixels.scale;
            let cost = 3.0 + (whole - 3.0) * old * old + (i % 5) as f32 * 0.1;
            pixels.next(cost, 60.0);
            changes += (i >= 500 && pixels.scale != old) as u32;
        }
        (3.0 + (whole - 3.0) * pixels.scale * pixels.scale, changes)
    }

    #[test]
    fn finds_the_rate_and_stays_there() {
        for whole in [5.0, 13.0, 16.0, 24.0, 40.0] {
            let mut pixels = Pixels::new(1.0);
            let (cost, changes) = settle(&mut pixels, whole);
            assert!(cost < 14.5 && changes == 0, "{whole}: {cost} ms at {}, {changes} changes", pixels.scale);
            assert!(whole > 12.0 || pixels.scale == 1.0);
            settle(&mut pixels, 5.0);
            assert_eq!(pixels.scale, 1.0, "comes back when there is time again");
        }
    }
}
