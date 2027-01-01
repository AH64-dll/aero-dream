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
    /// Steam shows a pad a second time, as one of its own, so several may say the same.
    pads: Vec<Pad>,
    /// Notches of the wheel that no action has had yet: up is more than 0.
    wheel: f32,
    /// When the last one was given to an action, and which.
    rolled: Option<(Instant, bool)>,
    /// The player used a pad last. It has gone since.
    by_pad: bool,
    has_lost: bool,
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

/// What is held down on one pad, and its sticks and triggers.
struct Pad {
    id: u32,
    down: Vec<Button>,
    axes: [f32; 6],
}

/// Radians for one point of mouse movement, and for a second of a stick.
const MOUSE: f32 = 0.0022;
const STICK: f32 = 3.2;
/// A notch of the wheel is a press of half this time, and then the next one may come.
const NOTCH: Duration = Duration::from_millis(70);

/// Something that can be held down.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Input {
    Key(Key),
    Mouse(u8),
    Pad(Button),
    Trigger(Axis),
    /// One notch of the wheel, up or down.
    Wheel(bool),
}

const MICE: [&str; 3] = ["mouse_left", "mouse_middle", "mouse_right"];

impl Input {
    /// As in the component `keys`: `space`, `mouse_left`, `pad_south`, `pad_lefttrigger`.
    pub fn named(name: &str) -> Option<Input> {
        let name = name.to_ascii_lowercase();
        if let Some(i) = MICE.iter().position(|m| *m == name) {
            return Some(Input::Mouse(i as u8));
        }
        if let Some(way) = name.strip_prefix("wheel_") {
            return (way == "up" || way == "down").then_some(Input::Wheel(way == "up"));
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
            Input::Wheel(is_up) => if is_up { "wheel_up" } else { "wheel_down" }.into(),
        }
    }

    /// The first thing that goes down in this event.
    pub fn pressed(event: &Event) -> Option<Input> {
        match event {
            Event::Key { key, down: true, repeat: false } => Some(Input::Key(*key)),
            Event::MouseButton { button, down: true, .. } if *button < 3 => Some(Input::Mouse(*button)),
            Event::PadButton { button, down: true, .. } => Some(Input::Pad(*button)),
            Event::PadAxis { axis: axis @ (Axis::LeftTrigger | Axis::RightTrigger), value, .. } if *value > 0.6 => Some(Input::Trigger(*axis)),
            Event::Wheel { y, .. } if y.abs() > 0.5 => Some(Input::Wheel(*y > 0.0)),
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

/// The four ways to walk, as bits that `Controls` has no action for.
const WAYS: usize = 24;

/// For each action of `Keys` in its order: which bit it is, and the usual inputs.
const USUAL: [(usize, &str); 26] = [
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
    (16, "digit4"),
    (17, "digit5"),
    (18, "digit6"),
    (19, "digit7"),
    (20, "digit8"),
    (21, "digit9"),
];

fn inputs(words: &str) -> Vec<Input> {
    words.split_whitespace().filter_map(Input::named).collect()
}

/// What each input does. What was chosen for an action replaces its usual inputs on the same device, and something
/// that was chosen for one action is no longer the usual one of another.
fn map(chosen: &[&str; 26]) -> Vec<(Input, u32)> {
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
    /// The pad shakes with the picture or alone, as strongly as the player wants.
    pub fn feel(&mut self, window: &mut Window, look: &aero_script::Look) {
        const EACH: Duration = Duration::from_millis(80);
        let shake = look.shake.max(look.rumble) * self.chosen.map_or(1.0, |k| k.rumble);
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
            k.next, k.last, k.menu, k.a, k.b, k.c, k.d, k.e, k.f, k.g, k.h, k.i,
        ];
        self.map = map(&all.map(|t| world.texts.get(t)));
    }

    fn is_down(&self, input: Input) -> bool {
        match input {
            Input::Key(key) => self.keys.contains(&key),
            Input::Mouse(i) => self.is_captured && self.mouse[i as usize],
            Input::Pad(button) => self.pads.iter().any(|p| p.down.contains(&button)),
            Input::Trigger(axis) => self.axis(axis) > 0.4,
            Input::Wheel(is_up) => self.rolled.is_some_and(|(at, up)| up == is_up && at.elapsed() < NOTCH / 2),
        }
    }

    /// What the pad says on which it is pushed the most.
    fn axis(&self, axis: Axis) -> f32 {
        self.pads.iter().map(|p| p.axes[axis as usize]).fold(0.0, |most, v| if v.abs() > most.abs() { v } else { most })
    }

    fn pad(&mut self, id: u32) -> &mut Pad {
        let at = self.pads.iter().position(|p| p.id == id).unwrap_or_else(|| {
            self.pads.push(Pad { id, down: Vec::new(), axes: [0.0; 6] });
            self.pads.len() - 1
        });
        &mut self.pads[at]
    }

    /// Notices whether keyboard and mouse or a pad are used. A stick that lies there and trembles isn't.
    fn notice(&mut self, event: &Event) {
        let by_pad = match event {
            Event::PadButton { down: true, .. } => true,
            Event::PadAxis { value, .. } if value.abs() > 0.4 => true,
            Event::Key { down: true, .. } | Event::MouseButton { down: true, .. } | Event::Wheel { .. } => false,
            Event::Mouse { dx, dy, .. } if dx.abs() + dy.abs() > 4.0 => false,
            _ => return,
        };
        (self.by_pad, self.has_lost) = (by_pad, false);
    }

    pub fn take(&mut self, event: &Event) {
        self.notice(event);
        match event {
            Event::Key { key, down, .. } => {
                self.keys.retain(|k| k != key);
                if *down {
                    self.keys.push(*key);
                }
            }
            Event::MouseButton { button, down, .. } if *button < 3 => self.mouse[*button as usize] = *down,
            Event::Mouse { dx, dy, .. } if self.is_captured => self.moved += Vec2::new(*dx, *dy),
            Event::Wheel { y, .. } => self.wheel = (self.wheel + y).clamp(-4.0, 4.0),
            Event::PadButton { pad, button, down } => {
                let pad = self.pad(*pad);
                pad.down.retain(|b| b != button);
                if *down {
                    pad.down.push(*button);
                }
            }
            Event::PadAxis { pad, axis, value } => self.pad(*pad).axes[*axis as usize] = *value,
            // Whatever was held when the window lost its keyboard would stay down for ever.
            Event::Focus(true) => self.is_away = false,
            Event::Focus(false) => {
                self.is_away = true;
                self.keys.clear();
                self.mouse = [false; 3];
            }
            Event::Pad { pad, connected: false } => {
                self.pads.retain(|p| p.id != *pad);
                // A wireless one whose battery is empty: whoever held it can't even stop the game.
                self.has_lost |= self.by_pad && self.pads.is_empty();
            }
            Event::Pad { pad, connected: true } => {
                self.pad(*pad);
            }
            _ => {}
        }
    }

    /// Adds to `out`, whose `look` is what no tick has used yet.
    pub fn controls(&mut self, out: &mut Controls, seconds: f32) {
        self.roll();
        let held = self.map.iter().filter(|m| self.is_down(m.0)).fold(0u32, |bits, m| bits | m.1);
        let way = |i: usize| (held >> (WAYS + i) & 1) as f32;
        let mut walk = Vec2::new(way(3) - way(2), way(0) - way(1));
        let stick = |x: Axis, y: Axis| {
            let v = Vec2::new(self.axis(x), -self.axis(y));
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
        out.held = held & Controls::DOES;
        // Two notches are two presses for a tick, and one that ends between two ticks isn't lost.
        out.pressed |= self.map.iter().filter(|m| matches!(m.0, Input::Wheel(_)) && self.is_down(m.0)).fold(0, |bits, m| bits | m.1);
        out.held |= if self.by_pad { Controls::PAD } else { 0 } | if self.has_lost { Controls::PAD_LOST } else { 0 };
    }

    /// Gives the next notch of the wheel to its action, when the last one has been let go of.
    fn roll(&mut self) {
        if self.wheel.abs() < 0.99 || self.rolled.is_some_and(|(at, _)| at.elapsed() < NOTCH) {
            return;
        }
        let is_up = self.wheel > 0.0;
        self.wheel -= self.wheel.signum();
        self.rolled = Some((Instant::now(), is_up));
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
        assert_eq!((out.walk, out.held), (Vec2::ZERO, Controls::ATTACK | Controls::PAD));
        // Other keys, while the usual ones of the pad stay.
        let prefs = world.spawn(Some("prefs"));
        let keys = world.table_number("keys").unwrap();
        world.add(prefs, keys).unwrap();
        for (field, name) in [("jump", "e"), ("use", "mouse_left k"), ("forward", "I")] {
            let name = world.texts.put(name);
            world.set(prefs, "keys", field, &aero_world::Value::Text(name)).unwrap();
        }
        hands.learn(&world);
        hands.pads.clear();
        let mut held_with = |event: Event| {
            let mut out = Controls::default();
            hands.take(&event);
            hands.controls(&mut out, 0.016);
            hands.keys.clear();
            hands.mouse = [false; 3];
            hands.pads.clear();
            (out.held & Controls::DOES, out.walk.y)
        };
        assert_eq!(held_with(key(Key::E, true)), (Controls::JUMP, 0.0));
        assert_eq!(held_with(key(Key::K, true)), (Controls::USE, 0.0));
        assert_eq!(held_with(Event::MouseButton { button: 0, down: true, x: 0.0, y: 0.0 }), (Controls::USE, 0.0));
        assert_eq!(held_with(key(Key::Space, true)), (0, 0.0));
        assert_eq!(held_with(Event::PadButton { pad: 0, button: Button::South, down: true }), (Controls::JUMP, 0.0));
        assert_eq!((held_with(key(Key::I, true)), held_with(key(Key::W, true))), ((0, 1.0), (0, 0.0)));
        for input in BUTTONS.map(Input::Pad).into_iter().chain([Input::Mouse(2), Input::Trigger(Axis::LeftTrigger), Input::Key(Key::Digit4), Input::Wheel(true), Input::Wheel(false)]) {
            assert_eq!(Input::named(&input.name()), Some(input));
        }
        assert_eq!(Input::named("4"), Some(Input::Key(Key::Digit4)));
    }

    fn ready(keys: &[(&str, &str)]) -> Hands {
        let mut world = World::new();
        aero_script::engine_schemas().into_iter().for_each(|s| assert!(world.define(s).is_ok()));
        let prefs = world.spawn(Some("prefs"));
        world.add(prefs, world.table_number("keys").unwrap()).unwrap();
        for (field, name) in keys {
            let name = world.texts.put(name);
            world.set(prefs, "keys", field, &aero_world::Value::Text(name)).unwrap();
        }
        let mut hands = Hands { is_captured: true, ..Hands::default() };
        hands.learn(&world);
        hands
    }

    fn now(hands: &mut Hands) -> Controls {
        let mut out = Controls::default();
        hands.controls(&mut out, 0.016);
        out
    }

    #[test]
    fn two_pads_and_one_that_goes() {
        let mut hands = ready(&[]);
        let axis = |pad, value| Event::PadAxis { pad, axis: Axis::LeftX, value };
        hands.take(&axis(0, 0.9));
        // The second one lies on the table and trembles.
        hands.take(&axis(1, 0.02));
        let out = now(&mut hands);
        assert!(out.walk.x > 0.8 && out.held == Controls::PAD);
        hands.take(&Event::PadButton { pad: 1, button: Button::South, down: true });
        hands.take(&Event::Pad { pad: 0, connected: false });
        let out = now(&mut hands);
        assert!(out.walk.x == 0.0 && out.held == Controls::PAD | Controls::JUMP);
        hands.take(&Event::Pad { pad: 1, connected: false });
        assert_eq!(now(&mut hands).held, Controls::PAD | Controls::PAD_LOST);
        // The player takes the keyboard instead. A pad that goes then is no trouble.
        hands.take(&Event::Key { key: Key::K, down: true, repeat: false });
        assert_eq!(now(&mut hands).held, 0);
        hands.take(&Event::Pad { pad: 2, connected: true });
        hands.take(&Event::Pad { pad: 2, connected: false });
        assert_eq!(now(&mut hands).held, 0);
    }

    #[test]
    fn notches_of_the_wheel_are_presses() {
        let mut hands = ready(&[("next", "wheel_down"), ("last", "wheel_up x"), ("d", "digit1")]);
        hands.take(&Event::Wheel { x: 0.0, y: -2.0 });
        let first = now(&mut hands);
        assert_eq!((first.held, first.pressed), (Controls::NEXT, Controls::NEXT));
        std::thread::sleep(NOTCH / 2);
        assert_eq!(now(&mut hands).held, 0);
        std::thread::sleep(NOTCH / 2);
        assert_eq!(now(&mut hands).held, Controls::NEXT);
        std::thread::sleep(NOTCH);
        assert_eq!(now(&mut hands).held, 0);
        // Fine wheels and touchpads give parts of a notch.
        hands.take(&Event::Wheel { x: 0.0, y: 0.5 });
        assert_eq!(now(&mut hands).held, 0);
        hands.take(&Event::Wheel { x: 0.0, y: 0.5 });
        assert_eq!(now(&mut hands).held, Controls::LAST);
        hands.take(&Event::Key { key: Key::Digit1, down: true, repeat: false });
        assert!(now(&mut hands).holds(Controls::D) && !now(&mut hands).holds(Controls::A));
    }
}
