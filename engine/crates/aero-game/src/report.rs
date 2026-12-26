//! What a player is told: only what is on the screen or can be heard.
use crate::Game;
use aero_live::{Ended, Seen};
use aero_world::Value;

impl Game {
    pub(crate) fn report(&self, end: &Ended) -> String {
        let mut parts = vec![format!("{:.1}s", end.ticks as f32 / 60.0)];
        let mut words = self.words_on_screen();
        words.extend(self.systems.iter().map(|s| s.words()).filter(|w| !w.is_empty()));
        if !words.is_empty() {
            parts.push(format!("screen: {}", words.join(" / ")));
        }
        parts.push(format!("see: {}", sight(&self.seen)));
        if let Some(playing) = self.playing.as_ref().filter(|p| !p.all_heard.is_empty()) {
            parts.push(format!("heard: {}", playing.all_heard.join("; ")));
        }
        parts.push(format!("stopped: {}", end.why));
        parts.join(" | ")
    }

    /// Texts that the game itself shows, such as `80 HP`.
    fn words_on_screen(&self) -> Vec<String> {
        let Ok(table) = self.world.table("label") else { return Vec::new() };
        let mut out = Vec::new();
        for e in table.entities().iter().filter_map(|e| self.world.entity(*e)) {
            if self.world.get(e, "label", "screen") == Ok(Value::U32(1)) {
                if let Ok(Value::Text(text)) = self.world.get(e, "label", "text") {
                    let text = self.world.texts.get(text);
                    if !text.is_empty() {
                        out.push(text.replace('\n', " "));
                    }
                }
            }
        }
        out
    }
}

/// `door-3 ahead 4m, guard right 20 up 5 7m`, the largest first.
pub fn sight(seen: &[Seen]) -> String {
    let mut all: Vec<&Seen> = seen.iter().collect();
    all.sort_by(|a, b| b.part.total_cmp(&a.part).then_with(|| a.name.cmp(&b.name)));
    let one = |s: &&Seen| {
        let mut out = s.name.clone();
        if s.is_flat {
            let far = |v: f32, more: &str, less: &str| {
                if v.abs() < 0.25 { String::new() } else { format!(" {} {:.1}m", if v > 0.0 { more } else { less }, v.abs()) }
            };
            let words = far(s.right, "right", "left") + &far(s.up, "up", "down");
            return out + if words.is_empty() { " here" } else { &words };
        }
        let (right, up) = (s.right.round() as i32, s.up.round() as i32);
        match right {
            -5..=5 => out += " ahead",
            6.. => out += &format!(" right {right}"),
            _ => out += &format!(" left {}", -right),
        }
        if up.abs() > 15 {
            out += &format!(" {} {}", if up > 0 { "up" } else { "down" }, up.abs());
        }
        if s.metres < 10.0 { out + &format!(" {:.1}m", s.metres) } else { out + &format!(" {:.0}m", s.metres) }
    };
    let most = 12;
    let mut out: Vec<String> = all.iter().take(most).map(one).collect();
    if all.len() > most {
        out.push(format!("and {} smaller", all.len() - most));
    }
    if out.is_empty() { "nothing".into() } else { out.join(", ") }
}
