//! How a script turns the controls into steps, learned by watching. A guest sees its own figure go before the host has
//! answered, and nobody can know what a script will do, but it nearly always does what it did a moment ago. It is only
//! about what is shown: a wrong guess is made good little by little, and the game itself never hears of it.
use aero_math::{Quat, Vec3};
use aero_script::{row_of, rows, Controls, Mover, Walker};
use aero_world::World;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Default)]
pub(crate) struct Habit {
    /// Which figure had this number when it was seen.
    generation: u32,
    /// The way that ahead on the stick was in the last tick.
    ahead: f32,
    /// Metres per second for a full stick, without and with the key to run.
    speeds: [Option<f32>; 2],
    /// How much it turned since the figure last walked.
    turned: f32,
    /// How wrong it was lately to think that ahead stays the same, and that it turns with the look.
    wrong: [f32; 2],
    /// The keys that made it jump, and how fast.
    jump: (u32, f32),
}

/// Which way it goes, as an angle about Y: 0 is -Z.
fn heading(way: Vec3) -> f32 {
    aero_math::atan2(-way.x, -way.z)
}

fn around(angle: f32) -> f32 {
    (angle + aero_math::PI).rem_euclid(aero_math::TAU) - aero_math::PI
}

impl Habit {
    fn watch(&mut self, controls: &Controls, walker: &Walker) {
        self.turned = around(self.turned - controls.look.x);
        let pressed = controls.pressed & Controls::DOES;
        if walker.jump > 0.0 && pressed != 0 {
            // A key that was pressed in both jumps, so that one pressed by chance is soon forgotten.
            let both = self.jump.0 & pressed;
            self.jump = (if both != 0 { both } else { pressed }, walker.jump);
        }
        let stick = Vec3::new(controls.walk.x, 0.0, -controls.walk.y);
        let wish = Vec3::new(walker.wish.x, 0.0, walker.wish.z);
        if stick.length() < 0.2 {
            return;
        }
        let is_known = self.speeds.iter().any(|s| s.is_some());
        self.speeds[controls.holds(Controls::SPRINT) as usize] = Some(wish.length() / stick.length().min(1.0));
        if wish.length() < 0.1 {
            return;
        }
        let ahead = around(heading(wish) - heading(stick));
        if is_known {
            let off = [around(ahead - self.ahead), around(ahead - self.ahead - self.turned)];
            self.wrong = [0, 1].map(|i| self.wrong[i] * 0.95 + off[i].abs());
        }
        (self.ahead, self.turned) = (ahead, 0.0);
    }

    /// The wish and the jump of a figure for controls that the script didn't have yet.
    pub fn guess(&mut self, controls: &Controls, walker: &Walker, stands: bool) -> (Vec3, f32) {
        self.turned = around(self.turned - controls.look.x);
        let jumps = stands && controls.pressed & self.jump.0 != 0;
        let runs = controls.holds(Controls::SPRINT) as usize;
        let speed = self.speeds[runs].or(self.speeds[1 - runs]).unwrap_or(0.0);
        let ahead = self.ahead + if self.wrong[1] < self.wrong[0] { self.turned } else { 0.0 };
        let stick = Vec3::new(controls.walk.x, 0.0, -controls.walk.y);
        let wish = Quat::from_axis_angle(Vec3::Y, ahead) * stick * (speed / stick.length().max(1.0));
        (Vec3::new(wish.x, walker.wish.y, wish.z), if jumps { self.jump.1 } else { 0.0 })
    }
}

#[derive(Default)]
pub(crate) struct Habits(BTreeMap<u32, Habit>);

impl Habits {
    /// After the scripts of a tick and before the figures move. `mover` needs no guessing.
    pub fn watch(&mut self, world: &World) {
        let (ids, all) = rows::<Controls>(world);
        self.0.retain(|index, _| ids.contains(index));
        for (index, controls) in ids.iter().zip(all) {
            let (Some(walker), None) = (row_of::<Walker>(world, *index), row_of::<Mover>(world, *index)) else { continue };
            let Some(entity) = world.entity(*index) else { continue };
            let habit = self.0.entry(*index).or_default();
            if habit.generation != entity.generation {
                *habit = Habit { generation: entity.generation, ..Habit::default() };
            }
            habit.watch(controls, walker);
        }
    }

    /// `None` until it has walked once.
    pub fn of(&self, figure: aero_world::Entity) -> Option<Habit> {
        self.0.get(&figure.index).filter(|h| h.generation == figure.generation && h.speeds.iter().any(|s| s.is_some())).copied()
    }
}
