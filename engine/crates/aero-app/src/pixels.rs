//! Keeps the frame rate by drawing fewer pixels when the GPU can't keep up. The renderer makes a full picture of them.
//! Before they get too few, it asks for only half of the rays that look for light.

pub struct Pixels {
    /// Part of the width and height that is drawn.
    pub scale: f32,
    /// Only half of the rays.
    pub spares: bool,
    /// Never more than this.
    pub most: f32,
    pub always_spares: bool,
    /// Steps down in what is drawn at all, once fewer pixels didn't help.
    pub less: u32,
    /// Milliseconds that it was too slow with the fewest pixels.
    slow: f32,
    /// Smoothed milliseconds of the GPU.
    cost: f32,
    wait: u32,
}

const LEAST: f32 = 0.45;
/// With fewer pixels than this, fewer rays look better than still fewer pixels.
const FEW: f32 = 0.65;
/// Milliseconds of being too slow before something is left out, and how many steps there are.
const PATIENCE: f32 = 3000.0;
const STEPS: u32 = 2;
/// Frames until a change shows in the timings, and until they are smooth again.
const SETTLE: u32 = 24;

impl Pixels {
    pub fn new(most: f32, always_spares: bool) -> Pixels {
        Pixels { scale: most, spares: always_spares, most, always_spares, less: 0, slow: 0.0, cost: 0.0, wait: SETTLE }
    }

    /// Another stage, or other settings: worth another try.
    pub fn forget(&mut self) {
        (self.less, self.slow) = (0, 0.0);
    }

    /// After each frame, with what a recent one cost. Sets what the next one draws.
    pub fn next(&mut self, cost: f32, rate: f32) {
        if rate <= 0.0 {
            (self.scale, self.spares) = (self.most, self.always_spares);
            return;
        }
        // The desktop and other programs need some of the GPU as well.
        let budget = 1000.0 / rate * 0.85;
        self.cost = if self.cost == 0.0 { cost } else { self.cost + (cost - self.cost) * 0.12 };
        self.wait = self.wait.saturating_sub(1);
        self.scale = self.scale.min(self.most);
        // At the end of what fewer pixels can do. It never steps up again by itself, or it would go to and fro: a level that was
        // too slow for three seconds will be again.
        let is_at_end = self.scale <= LEAST.min(self.most) + 1e-3 && self.spares;
        self.slow = if is_at_end && self.cost > budget { self.slow + cost } else { 0.0 };
        if self.slow > PATIENCE && self.less < STEPS {
            self.less += 1;
            (self.slow, self.cost, self.wait) = (0.0, 0.0, SETTLE);
            return;
        }
        // Far too slow is worth a hurry.
        let is_urgent = self.wait < SETTLE / 2 && self.cost > budget * 1.6;
        if self.wait > 0 && !is_urgent {
            return;
        }
        let few = FEW.min(self.most);
        if self.cost > budget || (self.cost < budget * 0.72 && (self.scale < self.most || self.spares != self.always_spares)) {
            // Some passes cost the same with any number of pixels, so this comes near in a few steps.
            let wanted = self.scale * (budget * 0.88 / self.cost.max(0.1)).sqrt();
            let step = (wanted.clamp(self.scale * 0.75, self.scale * 1.08) * 32.0).round() / 32.0;
            let new = step.clamp(LEAST.min(self.most), self.most);
            let old = (self.scale, self.spares);
            if !self.spares && new < few {
                // First that size, and if that isn't enough, half of the rays.
                (self.scale, self.spares) = (few, self.scale <= few);
            } else if self.spares && !self.always_spares && new > few {
                // All rays again cost up to half more, which needs more room than a step in size.
                if self.cost < budget * 0.6 {
                    (self.scale, self.spares) = (few, false);
                } else {
                    self.scale = few;
                }
            } else {
                self.scale = new;
            }
            if old != (self.scale, self.spares) {
                self.wait = SETTLE;
                self.cost = 0.0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A GPU that needs `whole` milliseconds for all pixels, 3 of them for work that doesn't depend on their number, and
    /// two thirds of the rest for rays.
    fn settle(pixels: &mut Pixels, whole: f32) -> (f32, u32) {
        let mut changes = 0;
        let cost = |p: &Pixels| 3.0 + (whole - 3.0) * p.scale * p.scale * if p.spares { 0.67 } else { 1.0 };
        for i in 0..1200 {
            let old = (pixels.scale, pixels.spares);
            pixels.next(cost(pixels) + (i % 5) as f32 * 0.1, 60.0);
            changes += (i >= 700 && (pixels.scale, pixels.spares) != old) as u32;
        }
        (cost(pixels), changes)
    }

    #[test]
    fn finds_the_rate_and_stays_there() {
        for whole in [5.0, 13.0, 16.0, 24.0, 28.0, 32.0, 36.0, 40.0, 50.0, 60.0] {
            let mut pixels = Pixels::new(1.0, false);
            let (cost, changes) = settle(&mut pixels, whole);
            assert!(cost < 14.5 && changes == 0, "{whole}: {cost} ms at {} {}, {changes} changes", pixels.scale, pixels.spares);
            assert!(whole > 12.0 || pixels.scale == 1.0);
            assert_eq!(pixels.spares, whole > 30.0, "{whole}: {}", pixels.scale);
            assert_eq!(pixels.less, 0, "fewer pixels were enough");
            settle(&mut pixels, 5.0);
            assert_eq!((pixels.scale, pixels.spares), (1.0, false), "comes back when there is time again");
        }
    }

    #[test]
    fn what_pixels_cannot_mend_goes_down_a_step_and_stays_there() {
        // Most of its time doesn't depend on pixels. Each step down takes a third off.
        let mut pixels = Pixels::new(1.0, false);
        let mut steps = Vec::new();
        for i in 0..6000 {
            let old = pixels.less;
            let cost = [21.0, 14.0, 9.0][pixels.less as usize] + 5.0 * pixels.scale * pixels.scale;
            pixels.next(cost + (i % 7) as f32 * 0.1, 60.0);
            if pixels.less != old {
                steps.push(i);
            }
        }
        assert_eq!((steps.len(), pixels.less), (2, 2), "{steps:?}");
        assert!(steps[0] > 130, "not at the first stumble: {steps:?}");
        // One slow moment changes nothing.
        let mut pixels = Pixels::new(1.0, false);
        for i in 0..2000 {
            pixels.next(if (400..460).contains(&i) { 60.0 } else { 6.0 }, 60.0);
        }
        assert_eq!((pixels.less, pixels.scale), (0, 1.0));
        pixels.less = 2;
        pixels.forget();
        assert_eq!(pixels.less, 0);
    }
}
