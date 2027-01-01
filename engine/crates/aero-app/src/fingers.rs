//! Hands that an agent lends to a game: `input` presses keys, mouse and pad as if somebody did, so all of it goes the same
//! way, through menus and the player's own keys. So a game's controls can be tried without a window and without a pad.
use crate::hands::Input;
use crate::Result;
use aero_window::{Axis, Event};
use std::collections::VecDeque;

/// The pad that nobody can see.
const PAD: u32 = u32::MAX;
/// How long a press takes if nobody says it, in ticks.
const PRESS: f32 = 6.0;

#[derive(Clone, PartialEq, Debug)]
enum Part {
    Press(Input),
    Push(Axis, f32),
    /// Points to the right and down, spread over the step.
    Mouse(f32, f32),
    Wheel(f32),
    Text(String),
    Plug(bool),
}

#[derive(Clone, PartialEq, Debug)]
struct Step {
    parts: Vec<Part>,
    ticks: f32,
    begins: bool,
    ends: bool,
}

/// What is still to be done, and for whom.
pub(crate) struct Fingers {
    pub reply: u64,
    steps: VecDeque<Step>,
    /// Ticks since the first one of these began, or nothing before that.
    since: Option<f32>,
}

const HOW: &str = "write: input pad_south, pad_leftx=1 0.5s, pad_leftshoulder+pad_rightx=0.7 0.3s, key_enter, w+space 1s, mouse=200:-30, \
mouse_left, wheel=-1, text=abc, wait 0.5s, down key_q, up key_q, unplug, plug";

const AXES: [Axis; 6] = [Axis::LeftX, Axis::LeftY, Axis::RightX, Axis::RightY, Axis::LeftTrigger, Axis::RightTrigger];

fn part(word: &str, ends_only: bool) -> Result<Part> {
    let unknown = || format!("'{word}' is no key, button or stick. {HOW}");
    let number = |v: &str| v.parse::<f32>().ok().filter(|n| n.is_finite()).ok_or_else(unknown);
    if let Some((name, value)) = word.split_once('=') {
        return match name {
            "wheel" => Ok(Part::Wheel(number(value)?.clamp(-20.0, 20.0))),
            "text" => Ok(Part::Text(value.into())),
            "mouse" => {
                let (x, y) = value.split_once(':').ok_or_else(unknown)?;
                Ok(Part::Mouse(number(x)?, number(y)?))
            }
            _ => {
                let axis = AXES.into_iter().find(|a| format!("pad_{a:?}").eq_ignore_ascii_case(name)).ok_or_else(unknown)?;
                Ok(Part::Push(axis, number(value)?.clamp(-1.0, 1.0)))
            }
        };
    }
    // `up pad_rightx` lets go of a stick.
    if let Some(axis) = AXES.into_iter().take(4).find(|a| format!("pad_{a:?}").eq_ignore_ascii_case(word)) {
        return if ends_only { Ok(Part::Push(axis, 0.0)) } else { Err(format!("how far? For example {word}=1 or {word}=-0.5")) };
    }
    match Input::named(word.strip_prefix("key_").unwrap_or(word)).ok_or_else(unknown)? {
        Input::Trigger(axis) => Ok(Part::Push(axis, 1.0)),
        Input::Wheel(is_up) => Ok(Part::Wheel(if is_up { 1.0 } else { -1.0 })),
        input => Ok(Part::Press(input)),
    }
}

fn step(text: &str) -> Result<Step> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let (first, rest) = words.split_first().ok_or(HOW)?;
    let (begins, ends) = (*first != "up", *first != "down");
    let (named, rest) = match *first {
        "wait" | "unplug" | "plug" => (None, rest),
        "up" | "down" => (Some(*rest.first().ok_or(HOW)?), &rest[1..]),
        word => (Some(word), rest),
    };
    let mut parts = named.map_or(Ok(Vec::new()), |n| n.split('+').map(|w| part(w, !begins)).collect::<Result<Vec<Part>>>())?;
    if let "unplug" | "plug" = *first {
        parts.push(Part::Plug(*first == "plug"));
    }
    let ticks = match rest {
        [] if *first == "wait" => return Err(HOW.into()),
        [] => if begins && ends { PRESS } else { 1.0 },
        [time] => aero_live::ticks(time).ok_or_else(|| format!("'{time}' isn't a time like 0.5s"))? as f32,
        _ => return Err(format!("a comma between two steps, in '{}'. {HOW}", text.trim())),
    };
    Ok(Step { parts, ticks: ticks.max(1.0), begins, ends })
}

impl Fingers {
    pub fn read(reply: u64, text: &str) -> Result<Fingers> {
        let steps = text.split(',').map(step).collect::<Result<VecDeque<Step>>>()?;
        if steps.iter().map(|s| s.ticks).sum::<f32>() > 60.0 * 60.0 {
            return Err("that is more than a minute".into());
        }
        Ok(Fingers { reply, steps, since: None })
    }

    /// What they do in the next `ticks`. False once they are done.
    pub fn go_on(&mut self, ticks: f32, out: &mut Vec<Event>) -> bool {
        let Some(step) = self.steps.front() else { return false };
        let Some(before) = self.since else {
            self.since = Some(0.0);
            step.parts.iter().filter(|_| step.begins).for_each(|p| p.send(true, out));
            return true;
        };
        let after = before + ticks;
        let share = (after.min(step.ticks) - before.min(step.ticks)) / step.ticks;
        for part in step.parts.iter().filter(|_| step.begins) {
            if let Part::Mouse(x, y) = part {
                out.push(Event::Mouse { x: 0.0, y: 0.0, dx: x * share, dy: y * share });
            }
        }
        self.since = Some(after);
        if after >= step.ticks {
            step.parts.iter().filter(|_| step.ends).for_each(|p| p.send(false, out));
            // The next one begins a tick later, so that the same key can be pressed again.
            self.steps.pop_front();
            self.since = None;
        }
        true
    }
}

impl Part {
    fn send(&self, down: bool, out: &mut Vec<Event>) {
        match self {
            Part::Press(Input::Key(key)) => out.push(Event::Key { key: *key, down, repeat: false }),
            Part::Press(Input::Mouse(button)) => out.push(Event::MouseButton { button: *button, down, x: 0.0, y: 0.0 }),
            Part::Press(Input::Pad(button)) => out.push(Event::PadButton { pad: PAD, button: *button, down }),
            Part::Push(axis, value) => out.push(Event::PadAxis { pad: PAD, axis: *axis, value: if down { *value } else { 0.0 } }),
            Part::Wheel(y) if down => out.push(Event::Wheel { x: 0.0, y: *y }),
            Part::Text(text) if down => out.push(Event::Text(text.clone())),
            Part::Plug(connected) if down => out.push(Event::Pad { pad: PAD, connected: *connected }),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aero_window::{Button, Key};

    #[test]
    fn presses_one_after_the_other() {
        let mut f = Fingers::read(1, "pad_south 2t, down key_q, pad_rightx=0.5+mouse=30:0 3t, up key_q").unwrap();
        let mut all = Vec::new();
        for _ in 0..40 {
            let mut now = Vec::new();
            if !f.go_on(1.0, &mut now) {
                break;
            }
            all.push(now);
        }
        let south = |down| Event::PadButton { pad: PAD, button: Button::South, down };
        let q = |down| Event::Key { key: Key::Q, down, repeat: false };
        let stick = |value| Event::PadAxis { pad: PAD, axis: Axis::RightX, value };
        assert_eq!(all[..5], [vec![south(true)], vec![], vec![south(false)], vec![q(true)], vec![]]);
        assert_eq!(all[5], [stick(0.5)]);
        let moved: f32 = all.iter().flatten().map(|e| if let Event::Mouse { dx, .. } = e { *dx } else { 0.0 }).sum();
        assert!((moved - 30.0).abs() < 1e-3);
        assert_eq!(all.iter().flatten().filter(|e| **e == stick(0.0) || **e == q(false)).count(), 2);
    }

    #[test]
    fn says_what_it_does_not_understand() {
        for wrong in ["", "pad_moon", "pad_south pad_north", "wait", "pad_leftx=much", "pad_leftx", "mouse=3", "key_w 900s", "down", "w 2x"] {
            assert!(Fingers::read(1, wrong).is_err(), "{wrong}");
        }
        for right in ["key_w+space 1s", "4", "mouse_left", "wheel_up", "wheel=-2, wait 1s, text=ab", "unplug, plug", "pad_lefttrigger 10t", "down pad_leftx=1, up pad_leftx"] {
            assert!(Fingers::read(1, right).is_ok(), "{right}");
        }
    }
}
