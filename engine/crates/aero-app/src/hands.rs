//! Keyboard, mouse and pad as one player's controls.
use aero_math::Vec2;
use aero_script::components::own;
use aero_script::{Controls, Keys};
use aero_window::{Axis, Button, Event, Key, Window};
use aero_world::World;
use std::time::{Duration, Instant};

/// What a person holds down.
#[derive(Default)]
pub struct Hands {
    keys: Vec<Key>,
    mouse: [bool; 3],
    pad: Vec<Button>,
    sticks: [f32; 6],
    /// Movement of the mouse since the last frame, in points.
    moved: Vec2,
    /// The mouse belongs to the game after a click, until Escape.
    pub is_captured: bool,
    /// A menu had the mouse in the last frame.
    pub was_free: bool,
    /// Another window has the keyboard.
    pub is_away: bool,
    map: Vec<(Input, u32)>,
    /// Whose map it is.
    chosen: Option<Keys>,
    /// How strongly the pad shakes, and since when.
    felt: Option<(f32, Instant)>,
}

/// Radians for one point of mouse movement, and for a second of a stick.
const MOUSE: f32 = 0.0022;
const STICK: f32 = 3.2;

/// Something that can be held down.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Input {
    Key(Key),
    Mouse(u8),
    Pad(Button),
    Trigger(Axis),
}

const MICE: [&str; 3] = ["mouse_left", "mouse_middle", "mouse_right"];

impl Input {
    /// As in the component `keys`: `space`, `mouse_left`, `pad_south`, `pad_lefttrigger`.
    pub fn named(name: &str) -> Option<Input> {
        let name = name.to_ascii_lowercase();
        if let Some(i) = MICE.iter().position(|m| *m == name) {
            return Some(Input::Mouse(i as u8));
        }
        let Some(pad) = name.strip_prefix("pad_") else {
            let digit = format!("digit{name}");
            return Key::named(if name.len() == 1 && name.as_bytes()[0].is_ascii_digit() { &digit } else { &name }).map(Input::Key);
        };
        match pad {
            "lefttrigger" => return Some(Input::Trigger(Axis::LeftTrigger)),
            "righttrigger" => return Some(Input::Trigger(Axis::RightTrigger)),
            _ => {}
        }
        BUTTONS.iter().find(|b| format!("{b:?}").eq_ignore_ascii_case(pad)).map(|b| Input::Pad(*b))
    }

    pub fn name(self) -> String {
        match self {
            Input::Key(key) => key.name().to_ascii_lowercase(),
            Input::Mouse(i) => MICE[i as usize % 3].into(),
            Input::Pad(button) => format!("pad_{button:?}").to_ascii_lowercase(),
            Input::Trigger(axis) => format!("pad_{axis:?}").to_ascii_lowercase(),
        }
    }

    /// The first thing that goes down in this event.
    pub fn pressed(event: &Event) -> Option<Input> {
        match event {
            Event::Key { key, down: true, repeat: false } => Some(Input::Key(*key)),
            Event::MouseButton { button, down: true, .. } if *button < 3 => Some(Input::Mouse(*button)),
            Event::PadButton { button, down: true, .. } => Some(Input::Pad(*button)),
            Event::PadAxis { axis: axis @ (Axis::LeftTrigger | Axis::RightTrigger), value, .. } if *value > 0.6 => Some(Input::Trigger(*axis)),
            _ => None,
        }
    }

    /// Keyboard and mouse are one device, and the pad is another.
    fn is_pad(self) -> bool {
        matches!(self, Input::Pad(_) | Input::Trigger(_))
    }
}

const BUTTONS: [Button; 15] = [
    Button::South, Button::East, Button::West, Button::North, Button::Back, Button::Guide, Button::Start, Button::LeftStick,
    Button::RightStick, Button::LeftShoulder, Button::RightShoulder, Button::Up, Button::Down, Button::Left, Button::Right,
];

/// The four ways to walk, behind the bits of `Controls::held`.
const WAYS: usize = 16;

/// For each action of `Keys` in its order: which bit it is, and the usual inputs.
const USUAL: [(usize, &str); 20] = [
    (WAYS, "w up"),
    (WAYS + 1, "s down"),
    (WAYS + 2, "a left"),
    (WAYS + 3, "d right"),
    (0, "space pad_south"),
    (1, "mouse_left pad_righttrigger"),
    (2, "f pad_north"),
    (3, "mouse_right pad_lefttrigger pad_leftshoulder"),
    (4, "q pad_east"),
    (5, "e pad_west"),
    (6, "c leftcontrol pad_rightstick"),
    (7, "leftshift pad_leftstick"),
    (8, "r pad_rightshoulder"),
    (9, "mouse_right pad_lefttrigger"),
    (10, "x pad_right"),
    (11, "z pad_left"),
    (12, "tab pad_start"),
    (13, "digit1 pad_up"),
    (14, "digit2 pad_down"),
    (15, "digit3"),
];

fn inputs(words: &str) -> Vec<Input> {
    words.split_whitespace().filter_map(Input::named).collect()
}

/// What each input does. What was chosen for an action replaces its usual inputs on the same device, and something
/// that was chosen for one action is no longer the usual one of another.
fn map(chosen: &[&str; 20]) -> Vec<(Input, u32)> {
    let chosen = chosen.map(inputs);
    let mut out = Vec::new();
    for (own, (bit, usual)) in chosen.iter().zip(USUAL) {
        let left = inputs(usual).into_iter().filter(|i| {
            own.iter().all(|o| o.is_pad() != i.is_pad()) && !chosen.iter().flatten().any(|c| c == i)
        });
        out.extend(own.iter().copied().chain(left).map(|i| (i, 1 << bit)));
    }
    out
}

impl Hands {
    /// The pad shakes with the picture, as strongly as the player wants.
    pub fn feel(&mut self, window: &mut Window, shake: f32) {
        const EACH: Duration = Duration::from_millis(80);
        let shake = shake * self.chosen.map_or(1.0, |k| k.rumble);
        if self.is_away || shake < 0.03 {
            self.felt = None;
        } else if self.felt.is_none_or(|(old, at)| shake > old + 0.1 || at.elapsed() > EACH) {
            // A little longer than until the next time, so that it has no gaps and ends by itself.
            window.rumble(shake * shake, shake * 0.6, EACH.as_secs_f32() * 1.5);
            self.felt = Some((shake, Instant::now()));
        }
    }

    /// Follows what the player chose in the game's settings.
    pub fn learn(&mut self, world: &World) {
        let keys = own::<Keys>(world).unwrap_or_default();
        if self.chosen.replace(keys) == Some(keys) && !self.map.is_empty() {
            return;
        }
        let k = &keys;
        let all = [
            k.forward, k.back, k.left, k.right, k.jump, k.attack, k.heavy, k.block, k.dash, k.r#use, k.crouch, k.sprint, k.reload, k.aim,
            k.next, k.last, k.menu, k.a, k.b, k.c,
        ];
        self.map = map(&all.map(|t| world.texts.get(t)));
    }

    fn is_down(&self, input: Input) -> bool {
        match input {
            Input::Key(key) => self.keys.contains(&key),
            Input::Mouse(i) => self.is_captured && self.mouse[i as usize],
            Input::Pad(button) => self.pad.contains(&button),
            Input::Trigger(axis) => self.sticks[axis as usize] > 0.4,
        }
    }

    pub fn take(&mut self, event: &Event) {
        match event {
            Event::Key { key, down, .. } => {
                self.keys.retain(|k| k != key);
                if *down {
                    self.keys.push(*key);
                }
            }
            Event::MouseButton { button, down, .. } if *button < 3 => self.mouse[*button as usize] = *down,
            Event::Mouse { dx, dy, .. } if self.is_captured => self.moved += Vec2::new(*dx, *dy),
            Event::PadButton { button, down, .. } => {
                self.pad.retain(|b| b != button);
                if *down {
                    self.pad.push(*button);
                }
            }
            Event::PadAxis { axis, value, .. } => self.sticks[*axis as usize] = *value,
            // Whatever was held when the window lost its keyboard would stay down for ever.
            Event::Focus(true) => self.is_away = false,
            Event::Focus(false) => {
                self.is_away = true;
                self.keys.clear();
                self.mouse = [false; 3];
            }
            Event::Pad { connected: false, .. } => {
                self.pad.clear();
                self.sticks = [0.0; 6];
            }
            _ => {}
        }
    }

    /// Adds to `out`, whose `look` is what no tick has used yet.
    pub fn controls(&mut self, out: &mut Controls, seconds: f32) {
        let held = self.map.iter().filter(|m| self.is_down(m.0)).fold(0u32, |bits, m| bits | m.1);
        let way = |i: usize| (held >> (WAYS + i) & 1) as f32;
        let mut walk = Vec2::new(way(3) - way(2), way(0) - way(1));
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
        let keys = self.chosen.unwrap_or_default();
        let mouse = Vec2::new(self.moved.x, -self.moved.y) * (MOUSE * keys.mouse);
        // Slow near the middle, for aiming.
        let mut turned = mouse + turn * turn.length() * (STICK * keys.stick * seconds);
        turned.y *= if keys.inverted == 1 { -1.0 } else { 1.0 };
        let look = out.look + turned;
        out.look = Vec2::new(look.x.clamp(-3.0, 3.0), look.y.clamp(-3.0, 3.0));
        self.moved = Vec2::ZERO;
        out.held = held & ((1 << WAYS) - 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hands_become_controls() {
        let mut hands = Hands { is_captured: true, ..Hands::default() };
        let mut world = World::new();
        aero_script::engine_schemas().into_iter().for_each(|s| assert!(world.define(s).is_ok()));
        hands.learn(&world);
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
        hands.take(&Event::PadAxis { pad: 0, axis: Axis::RightTrigger, value: 1.0 });
        hands.take(&Event::PadAxis { pad: 0, axis: Axis::LeftY, value: 0.05 });
        hands.take(&Event::Focus(false));
        hands.controls(&mut out, 0.016);
        assert_eq!((out.walk, out.held), (Vec2::ZERO, Controls::ATTACK));
        // Other keys, while the usual ones of the pad stay.
        let prefs = world.spawn(Some("prefs"));
        let keys = world.table_number("keys").unwrap();
        world.add(prefs, keys).unwrap();
        for (field, name) in [("jump", "e"), ("use", "mouse_left k"), ("forward", "I")] {
            let name = world.texts.put(name);
            world.set(prefs, "keys", field, &aero_world::Value::Text(name)).unwrap();
        }
        hands.learn(&world);
        hands.sticks = [0.0; 6];
        let mut held_with = |event: Event| {
            let mut out = Controls::default();
            hands.take(&event);
            hands.controls(&mut out, 0.016);
            hands.keys.clear();
            (hands.mouse, hands.pad) = ([false; 3], Vec::new());
            (out.held, out.walk.y)
        };
        assert_eq!(held_with(key(Key::E, true)), (Controls::JUMP, 0.0));
        assert_eq!(held_with(key(Key::K, true)), (Controls::USE, 0.0));
        assert_eq!(held_with(Event::MouseButton { button: 0, down: true, x: 0.0, y: 0.0 }), (Controls::USE, 0.0));
        assert_eq!(held_with(key(Key::Space, true)), (0, 0.0));
        assert_eq!(held_with(Event::PadButton { pad: 0, button: Button::South, down: true }), (Controls::JUMP, 0.0));
        assert_eq!((held_with(key(Key::I, true)), held_with(key(Key::W, true))), ((0, 1.0), (0, 0.0)));
        for input in BUTTONS.map(Input::Pad).into_iter().chain([Input::Mouse(2), Input::Trigger(Axis::LeftTrigger), Input::Key(Key::Digit4)]) {
            assert_eq!(Input::named(&input.name()), Some(input));
        }
        assert_eq!(Input::named("4"), Some(Input::Key(Key::Digit4)));
    }
}
