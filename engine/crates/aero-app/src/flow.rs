//! Who keeps the pace of the pictures in a window: the graphics card's driver, or the game itself.
//!
//! With vertical sync the driver lets a picture wait until the desktop has shown the one before. That is the most even way,
//! except beside a program that records the screen: then some desktops take each picture only at every second chance or
//! fourth, and a game that could do hundreds crawls along at 30. Nothing in the game is slow then, it only waits. So where
//! pictures come much later than both the screen and the work would allow, the driver stops waiting, and the game draws the
//! next one when the desktop says that it is ready, or when the screen would be.

#[derive(Default)]
pub(crate) struct Flow {
    /// The game keeps the pace.
    pub is_own: bool,
    /// Milliseconds that the driver held pictures back, without much between.
    held: f32,
    /// Smoothed milliseconds from one picture to the next, and what the slower one of processor and card works on it.
    gap: f32,
    work: f32,
}

/// Milliseconds of that before something is done about it. Opening a window or a menu of the desktop takes less.
const PATIENCE: f32 = 800.0;

impl Flow {
    /// After a picture that came `gap` milliseconds after the one before. `refresh` is how many the screen shows in a second,
    /// or 0 if nobody knows. True once, when the driver shouldn't wait any more.
    pub fn next(&mut self, gap: f32, work: f32, refresh: f32) -> bool {
        // A pause says nothing, such as loading a stage.
        if self.is_own || refresh < 20.0 || gap > 500.0 {
            return false;
        }
        let follow = |old: f32, new: f32| if old == 0.0 { new } else { old + (new - old) * 0.1 };
        (self.gap, self.work) = (follow(self.gap, gap), follow(self.work, work));
        let is_held = self.gap > 1300.0 / refresh && self.gap > self.work * 1.5;
        self.held = if is_held { self.held + gap } else { (self.held - gap).max(0.0) };
        self.is_own = self.held > PATIENCE;
        self.is_own
    }

    /// For the log.
    pub fn words(&self, refresh: f32) -> String {
        format!(
            "graphics: the desktop took only {:.0} pictures a second on a screen of {refresh:.0}, as it does beside some recorders, and each needs {:.1} ms. Now the game keeps the pace itself",
            1000.0 / self.gap.max(0.1),
            self.work
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many seconds until the game keeps the pace itself, of ten.
    fn after(gap: impl Fn(u32) -> f32, work: f32, refresh: f32) -> Option<f32> {
        let (mut flow, mut time) = (Flow::default(), 0.0);
        for i in 0.. {
            let gap = gap(i);
            time += gap / 1000.0;
            if time > 10.0 {
                return None;
            }
            if flow.next(gap, work, refresh) {
                assert!(!flow.next(gap, work, refresh), "only once");
                return Some(time);
            }
        }
        None
    }

    #[test]
    fn helps_a_game_that_is_held_back() {
        // A recorder beside a screen of 144: every fourth picture, unevenly, although one needs 5 ms.
        let seconds = after(|i| [27.8, 20.8, 34.7][i as usize % 3], 5.0, 144.0).unwrap();
        assert!((0.8..1.5).contains(&seconds), "{seconds}");
        assert!(after(|_| 33.3, 7.0, 60.0).is_some());
        assert!(after(|_| 13.9, 5.0, 144.0).is_some(), "every second one");
    }

    #[test]
    fn leaves_all_others_alone() {
        assert!(after(|_| 6.9, 5.0, 144.0).is_none());
        assert!(after(|_| 16.7, 15.0, 60.0).is_none());
        assert!(after(|_| 33.3, 28.0, 60.0).is_none(), "it is slow by itself");
        assert!(after(|_| 33.3, 5.0, 0.0).is_none(), "a screen that nobody knows");
        assert!(after(|i| if i % 200 < 12 { 40.0 } else { 16.7 }, 5.0, 60.0).is_none(), "some stumbles");
        assert!(after(|i| if i % 9 == 0 { 700.0 } else { 16.7 }, 5.0, 60.0).is_none(), "loading");
    }
}
