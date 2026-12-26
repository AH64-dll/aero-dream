//! Input as plain values.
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
