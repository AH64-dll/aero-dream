//! Keys by their place on the keyboard, not by the letter printed on them, so WASD works on every layout.
//! The numbers are USB's, which don't change.

macro_rules! keys {
    ($($name:ident = $code:literal,)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
        #[repr(u8)]
        pub enum Key {
            $($name = $code,)*
        }

        impl Key {
            pub const ALL: &'static [Key] = &[$(Key::$name,)*];

            pub fn from_code(code: u32) -> Option<Key> {
                match code {
                    $($code => Some(Key::$name),)*
                    _ => None,
                }
            }
            /// As it is written in settings files.
            pub fn name(self) -> &'static str {
                match self {
                    $(Key::$name => stringify!($name),)*
                }
            }
            /// The key with that name, in any case.
            pub fn named(name: &str) -> Option<Key> {
                Key::ALL.iter().copied().find(|k| k.name().eq_ignore_ascii_case(name))
            }
        }
    };
}

keys! {
    A = 4,
    B = 5,
    C = 6,
    D = 7,
    E = 8,
    F = 9,
    G = 10,
    H = 11,
    I = 12,
    J = 13,
    K = 14,
    L = 15,
    M = 16,
    N = 17,
    O = 18,
    P = 19,
    Q = 20,
    R = 21,
    S = 22,
    T = 23,
    U = 24,
    V = 25,
    W = 26,
    X = 27,
    Y = 28,
    Z = 29,
    Digit1 = 30,
    Digit2 = 31,
    Digit3 = 32,
    Digit4 = 33,
    Digit5 = 34,
    Digit6 = 35,
    Digit7 = 36,
    Digit8 = 37,
    Digit9 = 38,
    Digit0 = 39,
    Enter = 40,
    Escape = 41,
    Backspace = 42,
    Tab = 43,
    Space = 44,
    Minus = 45,
    Equals = 46,
    LeftBracket = 47,
    RightBracket = 48,
    Backslash = 49,
    Semicolon = 51,
    Quote = 52,
    Backquote = 53,
    Comma = 54,
    Period = 55,
    Slash = 56,
    CapsLock = 57,
    F1 = 58,
    F2 = 59,
    F3 = 60,
    F4 = 61,
    F5 = 62,
    F6 = 63,
    F7 = 64,
    F8 = 65,
    F9 = 66,
    F10 = 67,
    F11 = 68,
    F12 = 69,
    PrintScreen = 70,
    Insert = 73,
    Home = 74,
    PageUp = 75,
    Delete = 76,
    End = 77,
    PageDown = 78,
    Right = 79,
    Left = 80,
    Down = 81,
    Up = 82,
    PadDivide = 84,
    PadMultiply = 85,
    PadMinus = 86,
    PadPlus = 87,
    PadEnter = 88,
    Pad1 = 89,
    Pad2 = 90,
    Pad3 = 91,
    Pad4 = 92,
    Pad5 = 93,
    Pad6 = 94,
    Pad7 = 95,
    Pad8 = 96,
    Pad9 = 97,
    Pad0 = 98,
    PadPeriod = 99,
    LeftControl = 224,
    LeftShift = 225,
    LeftAlt = 226,
    LeftSuper = 227,
    RightControl = 228,
    RightShift = 229,
    RightAlt = 230,
    RightSuper = 231,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_lead_back() {
        for key in Key::ALL {
            assert_eq!(Key::named(&key.name().to_lowercase()), Some(*key));
            assert_eq!(Key::from_code(*key as u32), Some(*key));
        }
        assert_eq!(Key::from_code(3), None);
    }
}
