//! Keyboard, mouse and pad as one player's controls.
use aero_math::Vec2;
use aero_script::Controls;
use aero_window::{Axis, Button, Event, Key};

/// What a person holds down.
#[derive(Default)]
pub struct Hands {
    keys: Vec<Key>,
    mouse: [bool; 3],
    pad: Vec<Button>,
    sticks: [f32; 6],
    /// Actions that went down since the last frame. They may be up again already.
    tapped: u32,
    /// Movement of the mouse since the last frame, in points.
    moved: Vec2,
    /// The mouse belongs to the game after a click, until Escape.
    pub is_captured: bool,
    /// There is a menu, where the mouse points at things.
    pub in_menu: bool,
    /// Where the mouse is, in points of the window.
    at: Option<Vec2>,
    /// The window's size in points.
    pub window: [u32; 2],
}

/// Radians for one point of mouse movement, and for a second of a stick.
const MOUSE: f32 = 0.0022;
const STICK: f32 = 3.2;

const KEYS: [(Key, u32); 14] = [
    (Key::Space, Controls::JUMP),
    (Key::F, Controls::HEAVY),
    (Key::Q, Controls::DASH),
    (Key::E, Controls::USE),
    (Key::C, Controls::CROUCH),
    (Key::LeftControl, Controls::CROUCH),
    (Key::LeftShift, Controls::SPRINT),
    (Key::R, Controls::RELOAD),
    (Key::Tab, Controls::MENU),
    (Key::Z, Controls::LAST),
    (Key::X, Controls::NEXT),
    (Key::Digit1, Controls::A),
    (Key::Digit2, Controls::B),
    (Key::Digit3, Controls::C),
];
const PAD: [(Button, u32); 13] = [
    (Button::South, Controls::JUMP),
    (Button::East, Controls::DASH),
    (Button::West, Controls::USE),
    (Button::North, Controls::HEAVY),
    (Button::LeftShoulder, Controls::BLOCK),
    (Button::RightShoulder, Controls::RELOAD),
    (Button::LeftStick, Controls::SPRINT),
    (Button::RightStick, Controls::CROUCH),
    (Button::Start, Controls::MENU),
    (Button::Left, Controls::LAST),
    (Button::Right, Controls::NEXT),
    (Button::Up, Controls::A),
    (Button::Down, Controls::B),
];

impl Hands {
    pub fn take(&mut self, event: &Event) {
        match event {
            Event::Key { key, down, repeat } => {
                self.keys.retain(|k| k != key);
                if *down {
                    self.keys.push(*key);
                    if !repeat {
                        self.tapped |= action(&KEYS, *key);
                    }
                }
            }
            Event::MouseButton { button, down, .. } if *button < 3 => {
                self.mouse[*button as usize] = *down;
                if *down && (self.is_captured || self.in_menu) {
                    self.tapped |= [Controls::ATTACK, 0, Controls::AIM | Controls::BLOCK][*button as usize];
                }
            }
            Event::Mouse { dx, dy, .. } if self.is_captured => self.moved += Vec2::new(*dx, *dy),
            Event::Mouse { x, y, .. } => self.at = Some(Vec2::new(*x, *y)),
            Event::PadButton { button, down, .. } => {
                self.pad.retain(|b| b != button);
                if *down {
                    self.pad.push(*button);
                    self.tapped |= action(&PAD, *button);
                }
            }
            Event::PadAxis { axis, value, .. } => self.sticks[*axis as usize] = *value,
            // Whatever was held when the window lost its keyboard would stay down for ever.
            Event::Focus(false) => {
                self.keys.clear();
                self.mouse = [false; 3];
                self.tapped = 0;
            }
            Event::Pad { connected: false, .. } => {
                self.pad.clear();
                self.sticks = [0.0; 6];
            }
            _ => {}
        }
    }

    /// Adds to `out`, whose `look` and `pressed` are what no tick has used yet.
    pub fn controls(&mut self, out: &mut Controls, seconds: f32) {
        let key = |a: Key, b: Key| (self.keys.contains(&a) || self.keys.contains(&b)) as i32 as f32;
        let mut walk = Vec2::new(
            key(Key::D, Key::Right) - key(Key::A, Key::Left),
            key(Key::W, Key::Up) - key(Key::S, Key::Down),
        );
        let stick = |x: Axis, y: Axis| {
            let v = Vec2::new(self.sticks[x as usize], -self.sticks[y as usize]);
            // Worn sticks don't rest in the middle.
            let length = v.length();
            if length < 0.16 { Vec2::ZERO } else { v / length * ((length - 0.16) / 0.84).min(1.0) }
        };
        walk += stick(Axis::LeftX, Axis::LeftY);
        let length = walk.length();
        out.walk = if length > 1.0 { walk / length } else { walk };
        let turn = stick(Axis::RightX, Axis::RightY);
        let mouse = Vec2::new(self.moved.x, -self.moved.y) * MOUSE;
        // Slow near the middle, for aiming.
        let look = out.look + mouse + turn * turn.length() * (STICK * seconds);
        out.look = Vec2::new(look.x.clamp(-3.0, 3.0), look.y.clamp(-3.0, 3.0));
        self.moved = Vec2::ZERO;
        let mut held = 0;
        for (key, bit) in KEYS {
            held |= if self.keys.contains(&key) { bit } else { 0 };
        }
        for (button, bit) in PAD {
            held |= if self.pad.contains(&button) { bit } else { 0 };
        }
        let trigger = |axis: Axis| self.sticks[axis as usize] > 0.4;
        let is_down = |on: bool, bit: u32| if on { bit } else { 0 };
        let mouse = |i: usize| (self.is_captured || self.in_menu) && self.mouse[i];
        held |= is_down(mouse(0) || trigger(Axis::RightTrigger), Controls::ATTACK);
        held |= is_down(mouse(2) || trigger(Axis::LeftTrigger), Controls::AIM | Controls::BLOCK);
        out.held = held;
        let [w, h] = self.window.map(|n| n.max(1) as f32);
        let on_screen = |p: Vec2| Vec2::new((p.x / w).clamp(0.0, 1.0), (p.y / h).clamp(0.0, 1.0));
        out.pointer = self.at.filter(|_| self.in_menu && !self.is_captured).map_or(Vec2::splat(-1.0), on_screen);
        out.pressed |= std::mem::take(&mut self.tapped);
    }
}

/// What a key or a button does.
fn action<T: Copy + PartialEq>(all: &[(T, u32)], what: T) -> u32 {
    all.iter().filter(|a| a.0 == what).fold(0, |sum, a| sum | a.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hands_become_controls() {
        let mut hands = Hands { is_captured: true, ..Hands::default() };
        let mut out = Controls::default();
        let key = |key, down| Event::Key { key, down, repeat: false };
        for event in [key(Key::W, true), key(Key::D, true), key(Key::Space, true), key(Key::Space, true)] {
            hands.take(&event);
        }
        hands.take(&Event::Mouse { x: 0.0, y: 0.0, dx: 100.0, dy: 50.0 });
        hands.controls(&mut out, 0.016);
        assert!((out.walk.length() - 1.0).abs() < 1e-5 && out.walk.x > 0.7 && out.walk.y > 0.7);
        assert_eq!(out.held, Controls::JUMP);
        assert!(out.look.x > 0.2 && out.look.y < -0.1);
        // No tick has used it yet, so it isn't lost, and not counted again.
        let look = out.look;
        hands.controls(&mut out, 0.016);
        assert_eq!(out.look, look);
        hands.take(&key(Key::Space, false));
        hands.controls(&mut out, 0.016);
        assert_eq!(out.held, 0);
        // A tap that is over before any tick has seen it still counts, once.
        out.pressed = 0;
        hands.take(&key(Key::E, true));
        hands.take(&key(Key::E, false));
        hands.controls(&mut out, 0.016);
        assert_eq!((out.held, out.pressed), (0, Controls::USE));
        out.pressed = 0;
        hands.controls(&mut out, 0.016);
        assert_eq!(out.pressed, 0);
        hands.take(&Event::PadAxis { pad: 0, axis: Axis::RightTrigger, value: 1.0 });
        hands.take(&Event::PadAxis { pad: 0, axis: Axis::LeftY, value: 0.05 });
        hands.take(&Event::Focus(false));
        hands.controls(&mut out, 0.016);
        assert_eq!((out.walk, out.held), (Vec2::ZERO, Controls::ATTACK));
    }
}
