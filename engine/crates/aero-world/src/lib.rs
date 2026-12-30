//! The game's state: entities, and tables of components whose fields are known by name while the game runs.
//!
//! One list of fields per component (`Schema`) gives saving, live editing, undo, and new fields without a restart.
//!
//! ```
//! use aero_world::{Field, Kind, Schema, Value, World};
//! let mut world = World::new();
//! let health = Schema::new("health", vec![Field::new("now", Kind::F32).default(Value::F32(100.0)).range(0.0, 500.0)]);
//! let health = world.define(health.unwrap()).unwrap();
//! let robot = world.spawn(Some("robot"));
//! world.add(robot, health).unwrap();
//! world.set(robot, "health", "now", &Value::F32(40.0)).unwrap();
//! assert_eq!(world.get(robot, "health", "now"), Ok(Value::F32(40.0)));
//! ```
/// Writing and careful reading of saved data.
pub mod bytes;
mod copy;
mod events;
pub mod joints;
mod schema;
mod snapshot;
mod table;
mod text;
mod value;
mod world;

pub use events::{Event, Events};
pub use joints::Joints;
pub use schema::{Field, Kind, Schema};
pub use table::Table;
pub use text::{Text, Texts};
pub use value::Value;
pub use world::{Entity, World};

pub type Result<T> = std::result::Result<T, String>;

/// The closest of some names, for "did you mean".
pub fn closest<'a>(word: &str, names: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let mut best: Option<(usize, &str)> = None;
    // Of a short word two other letters make another word.
    let most = if word.len() < 5 { 1 } else { 1 + word.len() / 3 };
    // One bit for each letter in it. Letters that only one of both has must all change.
    let letters = |s: &str| s.bytes().fold(0u32, |all, b| all | 1 << (b & 31));
    let own = letters(word);
    for name in names {
        if word.len().abs_diff(name.len()) > most * 4 || (own ^ letters(name)).count_ones() as usize > 2 * most {
            continue;
        }
        let d = distance(word, name);
        if d <= most && best.map_or(true, |b| d < b.0) {
            best = Some((d, name));
        }
    }
    best.map(|b| b.1)
}

/// How many letters must change.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let next = (corner + (x != *y) as usize).min(row[j] + 1).min(row[j + 1] + 1);
            corner = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}

pub(crate) fn unknown<'a>(what: &str, word: &str, names: impl Iterator<Item = &'a str>) -> String {
    match closest(word, names) {
        Some(near) => format!("no {what} '{word}', did you mean '{near}'?"),
        None => format!("no {what} '{word}'"),
    }
}
