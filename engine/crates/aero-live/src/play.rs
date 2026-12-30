//! Plays as a person would: with a controller, and with what can be seen and heard.
//!
//! `forward+sprint 2s, look left 30, jump, until see door or hurt`
use crate::words::{matches, ticks};
use crate::Result;
use aero_math::Vec2;
use aero_script::Controls;

/// One thing on the player's screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub name: String,
    /// The view has no depth, as in a 2D game.
    pub is_flat: bool,
    /// Degrees from the middle of the view: right and up are positive. In a flat view: metres from the player.
    pub right: f32,
    pub up: f32,
    pub metres: f32,
    /// How much of the picture it fills, from 0 to 1.
    pub part: f32,
}

/// What reaches the player in this tick.
pub struct Ears<'a> {
    pub seen: &'a [Seen],
    /// Names of events that concern the player or can be heard.
    pub heard: &'a [String],
    /// Metres per second along the ground.
    pub speed: f32,
}

#[derive(Clone, Debug, PartialEq)]
enum Act {
    Walk(Vec2),
    Hold(u32),
    /// Radians in all: right and up.
    Look(Vec2),
    /// Turns until it is in the middle, and keeps it there.
    Face(String),
    /// A button of the interface, by what is written on it.
    Press(String),
}

#[derive(Clone, Debug)]
struct Step {
    acts: Vec<Act>,
    ticks: u32,
}

#[derive(Clone, Debug)]
enum Until {
    See(String),
    Lose(String),
    Near(String, f32),
    /// An event such as `hurt`.
    Hear(String),
    Stuck,
}

/// What the player's hands do, one tick after another.
#[derive(Clone, Debug)]
pub struct Pilot {
    steps: Vec<Step>,
    until: Vec<Until>,
    step: usize,
    inside: u32,
    total: u32,
    /// Ticks for which it wanted to walk but didn't move.
    still: u32,
    presses: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ended {
    pub why: String,
    pub ticks: u32,
}

/// Radians per tick: 360 degrees in a second, as fast as a good player turns.
const FASTEST: f32 = std::f32::consts::TAU / 60.0;
const LONGEST: u32 = 60 * 120;

impl Pilot {
    pub fn read(words: &str) -> Result<Pilot> {
        let mut pilot = Pilot { steps: Vec::new(), until: Vec::new(), step: 0, inside: 0, total: 0, still: 0, presses: Vec::new() };
        // `forward 3s until stuck` needs no comma.
        let words = words.replace(" until ", ", until ").replace(",,", ",");
        let parts = words.split(',').map(str::trim).filter(|p| !p.is_empty());
        let mut longest = None;
        for part in parts {
            match part.strip_prefix("until ") {
                Some(rest) => {
                    // `until see door 5s` waits so long at most.
                    let (rest, most) = match rest.rsplit_once(' ').and_then(|(r, last)| Some((r, last.strip_suffix('s')?.parse::<f32>().ok()?))) {
                        Some((r, seconds)) if seconds > 0.0 => (r, Some((seconds * 60.0) as u32)),
                        _ => (rest, None),
                    };
                    longest = most.or(longest);
                    for one in rest.split(" or ") {
                        pilot.until.push(until(one.trim())?);
                    }
                }
                None => pilot.steps.push(step(part)?),
            }
        }
        if pilot.steps.is_empty() {
            if pilot.until.is_empty() {
                return Err("play what? For example: play forward+sprint 2s, look left 30, jump, until see door or hurt".into());
            }
            pilot.steps.push(Step { acts: Vec::new(), ticks: longest.unwrap_or(600).max(1) });
        }
        let total: u32 = pilot.steps.iter().map(|s| s.ticks).sum();
        if total > LONGEST {
            return Err(format!("at most {} s at a time", LONGEST / 60));
        }
        Ok(pilot)
    }

    /// Whether it does anything that somebody with `controls` must be there for.
    pub fn needs_a_figure(&self) -> bool {
        self.steps.iter().flat_map(|s| &s.acts).any(|a| !matches!(a, Act::Press(_)))
    }

    /// Ticks that may pass before it has to look at the screen again. It is told at the end what was in view, and some look all
    /// the time. A picture can take longer than a hundred ticks.
    pub fn blind(&self) -> u32 {
        const OFTEN: u32 = 4;
        let looks = |u: &Until| matches!(u, Until::See(_) | Until::Lose(_) | Until::Near(..));
        if self.until.iter().any(looks) || self.steps.iter().flat_map(|s| &s.acts).any(|a| matches!(a, Act::Face(_))) {
            return OFTEN;
        }
        let all: u32 = self.steps.iter().map(|s| s.ticks).sum();
        let left = all.saturating_sub(self.total);
        // What it waits for may come at any time, and then it tells what it saw half a second ago.
        let most = if self.until.is_empty() { u32::MAX } else { 30 };
        if left > OFTEN { (left - OFTEN).min(most) } else { OFTEN }
    }

    /// The controls for the next tick, or why it is over. Only `walk`, `look` and `held` are set.
    pub fn next(&mut self, ears: &Ears) -> std::result::Result<Controls, Ended> {
        let wants_to_walk = |s: &Step| s.acts.iter().any(|a| matches!(a, Act::Walk(_)));
        let walks = self.steps.get(self.step).is_some_and(wants_to_walk);
        self.still = if walks && self.inside > 5 && ears.speed < 0.1 { self.still + 1 } else { 0 };
        // Not in the first tick, or a `play` that begins with a visible door would end at once.
        if self.total > 0 {
            if let Some(why) = self.until.iter().find_map(|u| self.fulfilled(u, ears)) {
                return Err(Ended { why, ticks: self.total });
            }
        }
        while self.steps.get(self.step).is_some_and(|s| self.inside >= s.ticks) {
            self.step += 1;
            self.inside = 0;
        }
        let Some(step) = self.steps.get(self.step) else {
            return Err(Ended { why: "done".into(), ticks: self.total });
        };
        let mut out = Controls::default();
        for act in &step.acts {
            match act {
                Act::Walk(way) => out.walk += *way,
                Act::Hold(what) => out.held |= what,
                Act::Press(name) if self.inside == 0 => self.presses.push(name.clone()),
                Act::Press(_) => {}
                Act::Look(all) => out.look += *all * (1.0 / step.ticks as f32),
                Act::Face(name) => {
                    if let Some(s) = best(ears.seen, name).filter(|s| !s.is_flat) {
                        out.look += Vec2::new(calm(s.right), calm(s.up));
                    }
                }
            }
        }
        if out.walk.length() > 1.0 {
            out.walk = out.walk.normalize();
        }
        self.inside += 1;
        self.total += 1;
        Ok(out)
    }

    /// Buttons to press in this tick.
    pub fn presses(&mut self) -> Vec<String> {
        std::mem::take(&mut self.presses)
    }

    pub fn ends(&self, why: String) -> Ended {
        Ended { why, ticks: self.total }
    }

    fn fulfilled(&self, until: &Until, ears: &Ears) -> Option<String> {
        match until {
            Until::See(name) => best(ears.seen, name).map(|s| format!("see {}", s.name)),
            Until::Lose(name) => best(ears.seen, name).is_none().then(|| format!("lost {name}")),
            Until::Near(name, metres) => {
                let s = best(ears.seen, name).filter(|s| s.metres <= *metres)?;
                Some(format!("near {}", s.name))
            }
            Until::Hear(kind) => {
                // A sound comes with where it is from: `steps behind, close`.
                let is_it = |h: &&String| h.strip_prefix(kind.as_str()).is_some_and(|r| r.is_empty() || r.starts_with(' '));
                ears.heard.iter().find(is_it).cloned()
            },
            Until::Stuck => (self.still > 20).then(|| "stuck".to_string()),
        }
    }
}

/// The part of the way to turn in this tick, for an angle in degrees.
fn calm(degrees: f32) -> f32 {
    (degrees.to_radians() * 0.25).clamp(-FASTEST, FASTEST)
}

/// The closest one with that name, where `guard` also means `guard-2`.
fn best<'a>(seen: &'a [Seen], name: &str) -> Option<&'a Seen> {
    let fits = |s: &&Seen| s.name == name || matches(name, &s.name) || crate::find::stem(&s.name) == name;
    seen.iter().filter(fits).min_by(|a, b| a.metres.total_cmp(&b.metres))
}

fn until(words: &str) -> Result<Until> {
    let parts: Vec<&str> = words.split_whitespace().collect();
    Ok(match parts[..] {
        ["see", name] => Until::See(name.into()),
        ["lose", name] => Until::Lose(name.into()),
        ["near", name, metres] => {
            let far = metres.trim_end_matches('m').parse::<f32>();
            Until::Near(name.into(), far.map_err(|_| format!("'{metres}' isn't a distance"))?)
        }
        ["stuck"] => Until::Stuck,
        ["hear" | "heard", kind] | [kind] => Until::Hear(kind.into()),
        _ => return Err(format!("'{words}' can't end a play. Use: see X, lose X, near X 2, stuck, or an event")),
    })
}

fn step(words: &str) -> Result<Step> {
    let mut acts = Vec::new();
    // Quick taps, unless something says otherwise.
    let mut length = 1;
    let mut asked = None;
    let mut words = words;
    // `play 2s` lets time pass.
    let (rest, last) = words.trim().rsplit_once(' ').unwrap_or(("wait", words.trim()));
    let is_look = ["look", "press"].iter().any(|w| rest.trim_start().starts_with(w));
    if !is_look && last.parse::<f32>().is_ok_and(|s| s > 0.0) {
        // `forward 2` without a unit means seconds.
        asked = ticks(&format!("{last}s"));
        words = rest.trim();
    } else if last.ends_with(|c| c == 's' || c == 't') && last.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
        asked = Some(ticks(last).filter(|t| *t > 0).ok_or_else(|| format!("'{last}' isn't a time such as 2s"))?);
        words = rest.trim();
    }
    let words = words.trim_start();
    // Often written again after each comma.
    let words = words.strip_prefix("play ").unwrap_or(words);
    for part in words.split('+').map(str::trim) {
        // `walk back` and `run left` are how one says it.
        let part = part.strip_prefix("walk ").or_else(|| part.strip_prefix("go ")).unwrap_or(part);
        let part = match part.strip_prefix("run ") {
            Some(rest) => {
                acts.push(Act::Hold(Controls::SPRINT));
                rest
            }
            None => part,
        };
        let pieces: Vec<&str> = part.split_whitespace().collect();
        match pieces[..] {
            ["face", name] | ["look", "at", name] => {
                length = length.max(30);
                acts.push(Act::Face(name.into()));
            }
            ["look", way, angle] => {
                let angle = angle.parse::<f32>().ok().filter(|a| (0.0..=360.0).contains(a));
                let angle = angle.ok_or("look goes from 0 to 360 degrees")?.to_radians();
                let way = match way {
                    "left" => Vec2::new(-1.0, 0.0),
                    "right" => Vec2::new(1.0, 0.0),
                    "up" => Vec2::new(0.0, 1.0),
                    "down" => Vec2::new(0.0, -1.0),
                    _ => return Err(format!("look left, right, up or down, not '{way}'")),
                };
                length = length.max((angle / FASTEST).ceil() as u32);
                acts.push(Act::Look(way * angle));
            }
            ["press", _, ..] => {
                // Long enough to see what it did.
                length = length.max(2);
                acts.push(Act::Press(part["press".len()..].trim().to_string()));
            }
            ["wait"] => length = length.max(30),
            ["run" | "walk"] => {
                length = length.max(30);
                acts.push(Act::Walk(Vec2::new(0.0, 1.0)));
                acts.extend((pieces[0] == "run").then_some(Act::Hold(Controls::SPRINT)));
            }
            [word] => match direction(word) {
                Some(way) => {
                    length = length.max(30);
                    acts.push(Act::Walk(way));
                }
                None => {
                    let known = Controls::ACTIONS.iter().find(|a| a.0 == word);
                    acts.push(Act::Hold(known.ok_or_else(|| unknown(word))?.1));
                }
            },
            // `right jump` means `right+jump`.
            [first, ..] if direction(first).is_some() || Controls::ACTIONS.iter().any(|a| a.0 == first) => {
                let rest = part[first.len()..].trim();
                let (one, more) = (self::step(first)?, self::step(rest)?);
                length = length.max(one.ticks).max(more.ticks);
                acts.extend(one.acts.into_iter().chain(more.acts));
            }
            _ => return Err(unknown(part)),
        }
    }
    // Turning faster than a person can isn't allowed, whatever time was asked for.
    let least = acts.iter().map(|a| if let Act::Look(v) = a { (v.length() / FASTEST).ceil() as u32 } else { 1 }).max();
    Ok(Step { acts, ticks: asked.unwrap_or(length).max(least.unwrap_or(1)) })
}

fn direction(word: &str) -> Option<Vec2> {
    Some(match word {
        "forward" => Vec2::new(0.0, 1.0),
        "back" => Vec2::new(0.0, -1.0),
        "left" => Vec2::new(-1.0, 0.0),
        "right" => Vec2::new(1.0, 0.0),
        _ => return None,
    })
}

fn unknown(word: &str) -> String {
    let actions: Vec<&str> = Controls::ACTIONS.iter().map(|a| a.0).collect();
    format!("can't '{word}'. Use: forward back left right wait, look left 30, face NAME, press BUTTON, {}", actions.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without a graphics card a picture takes as long as hundreds of ticks.
    #[test]
    fn looks_only_if_it_has_to() {
        let mut p = Pilot::read("forward 3s").unwrap();
        assert_eq!(p.blind(), 176);
        let ears = Ears { seen: &[], heard: &[], speed: 5.0 };
        (0..178).for_each(|_| drop(p.next(&ears)));
        assert_eq!(p.blind(), 4, "at its end it tells what is in view");
        for words in ["forward 3s until see door", "face door 2s"] {
            assert_eq!(Pilot::read(words).unwrap().blind(), 4, "{words}");
        }
        assert_eq!(Pilot::read("forward 3s until hurt").unwrap().blind(), 30);
    }
}
