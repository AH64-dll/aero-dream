//! Input as plain values, decoded from SDL's event bytes.
use crate::sdl::RawEvent;
use crate::Key;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Button {
    South,
    East,
    West,
    North,
    Back,
    Guide,
    Start,
    LeftStick,
    RightStick,
    LeftShoulder,
    RightShoulder,
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Axis {
    LeftX,
    LeftY,
    RightX,
    RightY,
    LeftTrigger,
    RightTrigger,
}

const BUTTONS: [Button; 15] = [
    Button::South,
    Button::East,
    Button::West,
    Button::North,
    Button::Back,
    Button::Guide,
    Button::Start,
    Button::LeftStick,
    Button::RightStick,
    Button::LeftShoulder,
    Button::RightShoulder,
    Button::Up,
    Button::Down,
    Button::Left,
    Button::Right,
];
const AXES: [Axis; 6] =
    [Axis::LeftX, Axis::LeftY, Axis::RightX, Axis::RightY, Axis::LeftTrigger, Axis::RightTrigger];

/// Mouse positions are in the window's points, from its top left corner.
#[derive(Clone, PartialEq, Debug)]
pub enum Event {
    Close,
    Resized,
    Focus(bool),
    Key { key: Key, down: bool, repeat: bool },
    /// What was typed, after the keyboard's layout and dead keys.
    Text(String),
    Mouse { x: f32, y: f32, dx: f32, dy: f32 },
    /// 0 is left, 1 middle, 2 right.
    MouseButton { button: u8, down: bool, x: f32, y: f32 },
    Wheel { x: f32, y: f32 },
    Pad { pad: u32, connected: bool },
    PadButton { pad: u32, button: Button, down: bool },
    /// From -1 to 1, or from 0 for a trigger. A stick's Y points down.
    PadAxis { pad: u32, axis: Axis, value: f32 },
}

impl RawEvent {
    pub fn u32(&self, at: usize) -> u32 {
        (self.words[at / 8] >> (at % 8 * 8)) as u32
    }
    fn i32(&self, at: usize) -> i32 {
        self.u32(at) as i32
    }
    fn u8(&self, at: usize) -> u8 {
        self.u32(at) as u8
    }
    fn f32(&self, at: usize) -> f32 {
        f32::from_bits(self.u32(at))
    }
    pub fn kind(&self) -> u32 {
        self.u32(0)
    }
    pub fn device(&self) -> i32 {
        self.i32(8)
    }

    /// Nothing for events that don't matter to a game.
    pub fn decode(&self) -> Option<Event> {
        let pad = self.u32(8);
        Some(match self.kind() {
            0x100 => Event::Close,
            0x200 => match self.u8(12) {
                5 | 6 => Event::Resized,
                12 => Event::Focus(true),
                13 => Event::Focus(false),
                14 => Event::Close,
                _ => return None,
            },
            0x300 | 0x301 => {
                Event::Key { key: Key::from_code(self.u32(16))?, down: self.u8(12) == 1, repeat: self.u8(13) != 0 }
            }
            0x303 => {
                let bytes: Vec<u8> = (12..44).map(|i| self.u8(i)).take_while(|b| *b != 0).collect();
                Event::Text(String::from_utf8_lossy(&bytes).to_string())
            }
            0x400 => Event::Mouse {
                x: self.i32(20) as f32,
                y: self.i32(24) as f32,
                dx: self.i32(28) as f32,
                dy: self.i32(32) as f32,
            },
            0x401 | 0x402 => Event::MouseButton {
                button: self.u8(16).wrapping_sub(1),
                down: self.u8(17) == 1,
                x: self.i32(20) as f32,
                y: self.i32(24) as f32,
            },
            0x403 => Event::Wheel { x: self.f32(28), y: self.f32(32) },
            0x650 => {
                let axis = *AXES.get(self.u8(12) as usize)?;
                let value = self.u32(16) as u16 as i16 as f32 / 32767.0;
                Event::PadAxis { pad, axis, value: value.max(-1.0) }
            }
            0x651 | 0x652 => {
                let button = *BUTTONS.get(self.u8(12) as usize)?;
                Event::PadButton { pad, button, down: self.u8(13) == 1 }
            }
            0x654 => Event::Pad { pad, connected: false },
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(fields: &[(usize, u32)]) -> RawEvent {
        let mut words = [0u64; 8];
        for (at, value) in fields {
            words[at / 8] |= (*value as u64) << (at % 8 * 8);
        }
        RawEvent { words }
    }

    #[test]
    fn decodes() {
        let key = raw(&[(0, 0x300), (12, 1), (16, 26)]).decode();
        assert_eq!(key, Some(Event::Key { key: Key::W, down: true, repeat: false }));
        let motion = raw(&[(0, 0x400), (20, 5), (24, 6), (28, -2i32 as u32), (32, 3)]).decode();
        assert_eq!(motion, Some(Event::Mouse { x: 5.0, y: 6.0, dx: -2.0, dy: 3.0 }));
        let axis = raw(&[(0, 0x650), (8, 7), (12, 1), (16, 0x8000)]).decode();
        assert_eq!(axis, Some(Event::PadAxis { pad: 7, axis: Axis::LeftY, value: -1.0 }));
        let typed = raw(&[(0, 0x303), (12, u32::from_le_bytes([0xd8, 0xb9, 0, 0]))]).decode();
        assert_eq!(typed, Some(Event::Text("ع".into())));
        assert_eq!(raw(&[(0, 0x650), (12, 99)]).decode(), None);
    }
}
