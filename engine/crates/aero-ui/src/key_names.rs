//! What people call the inputs that `keys` has: `mouse_right pad_lefttrigger` is `Mouse right / LT`.

const NAMES: [(&str, &str); 37] = [
    ("space", "Space"),
    ("enter", "Enter"),
    ("tab", "Tab"),
    ("escape", "Esc"),
    ("backspace", "Backspace"),
    ("leftshift", "Left Shift"),
    ("rightshift", "Right Shift"),
    ("leftcontrol", "Left Ctrl"),
    ("rightcontrol", "Right Ctrl"),
    ("leftalt", "Left Alt"),
    ("rightalt", "Right Alt"),
    ("up", "Up"),
    ("down", "Down"),
    ("left", "Left"),
    ("right", "Right"),
    ("mouse_left", "Mouse left"),
    ("mouse_right", "Mouse right"),
    ("mouse_middle", "Mouse middle"),
    ("wheel_up", "Wheel up"),
    ("wheel_down", "Wheel down"),
    ("pad_south", "A"),
    ("pad_east", "B"),
    ("pad_west", "X"),
    ("pad_north", "Y"),
    ("pad_leftshoulder", "LB"),
    ("pad_rightshoulder", "RB"),
    ("pad_lefttrigger", "LT"),
    ("pad_righttrigger", "RT"),
    ("pad_leftstick", "L3"),
    ("pad_rightstick", "R3"),
    ("pad_up", "D-pad up"),
    ("pad_down", "D-pad down"),
    ("pad_left", "D-pad left"),
    ("pad_right", "D-pad right"),
    ("pad_back", "Back"),
    ("pad_start", "Start"),
    ("pad_guide", "Guide"),
];

fn name(input: &str) -> Option<String> {
    if let Some(known) = NAMES.iter().find(|n| n.0 == input) {
        return Some(known.1.into());
    }
    let short = input.strip_prefix("digit").unwrap_or(input);
    let is_function = short.strip_prefix('f').is_some_and(|n| n.parse::<u32>().is_ok());
    // A slash stands between two of them in labels that were written by hand.
    (short.chars().count() == 1 && short != "/" || is_function).then(|| short.to_uppercase())
}

/// Whether this is a key of the keyboard, and not a button of a pad or a mouse.
pub(crate) fn is_key(input: &str) -> bool {
    !input.starts_with("pad_") && !input.starts_with("mouse_") && !input.starts_with("wheel_") && name(input).is_some()
}

/// The label of a button that waits for a key. What isn't made of inputs stays as it is, and so does a `Jump: ` before them.
pub(crate) fn readable(label: &str) -> String {
    let (before, inputs) = label.rfind(": ").map_or(("", label), |at| label.split_at(at + 2));
    let names: Option<Vec<String>> = inputs.split_whitespace().map(name).collect();
    names.filter(|n| !n.is_empty()).map_or_else(|| label.into(), |n| before.to_string() + &n.join(" / "))
}

#[cfg(test)]
mod tests {
    use super::{is_key, readable};

    #[test]
    fn inputs_are_called_as_people_do() {
        assert_eq!(readable("mouse_right pad_lefttrigger"), "Mouse right / LT");
        assert_eq!(readable("Jump: space pad_south"), "Jump: Space / A");
        assert_eq!(readable("x wheel_up pad_right"), "X / Wheel up / D-pad right");
        assert_eq!(readable("digit1 f5"), "1 / F5");
        for same in ["Left Shift / L3", "E / X", "Press me", "", "Jump: "] {
            assert_eq!(readable(same), same);
        }
        assert!(is_key("down") && is_key("f5") && !is_key("pad_south") && !is_key("play"));
    }
}
