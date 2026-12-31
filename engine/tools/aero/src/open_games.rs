//! Which games are open on this computer. `open` writes each down, so that somebody who comes later finds those that nobody
//! needs any more.
use crate::code;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn folder() -> PathBuf {
    std::env::temp_dir().join("aero-open")
}

fn note(game: &Path) -> PathBuf {
    let name: String = aero_codec::sha256(game.to_string_lossy().as_bytes())[..8].iter().map(|b| format!("{b:02x}")).collect();
    folder().join(name)
}

/// Only a help, so nothing goes wrong if it can't be written.
pub fn remember(game: &Path) {
    let _ = std::fs::create_dir_all(folder());
    let _ = std::fs::write(note(game), code::slashes(game));
}

pub fn answers(game: &Path) -> Option<String> {
    let live = game.join(".aero/live");
    aero_live::ask_within(&live.to_string_lossy(), "list", "builder", "pace", Duration::from_secs(2)).ok()
}

/// Those that answer. What doesn't is forgotten.
fn all() -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    for file in std::fs::read_dir(folder()).into_iter().flatten().flatten() {
        let game = PathBuf::from(std::fs::read_to_string(file.path()).unwrap_or_default());
        match answers(&game) {
            Some(pace) => out.push((game, pace)),
            None => drop(std::fs::remove_file(file.path())),
        }
    }
    out.sort();
    out
}

pub fn list() -> String {
    let all = all();
    if all.is_empty() {
        return "no game is open".into();
    }
    all.iter().map(|(game, pace)| format!("{}  {}", code::slashes(game), pace.lines().next().unwrap_or(""))).collect::<Vec<_>>().join("\n")
}

/// Ends one game, or all of them.
pub fn close(which: Option<&Path>) -> Result<String, String> {
    let some = match which {
        Some(game) => vec![game.to_path_buf()],
        None => all().into_iter().map(|g| g.0).collect(),
    };
    let mut said = Vec::new();
    for game in some {
        let live = game.join(".aero/live").to_string_lossy().to_string();
        aero_live::ask(&live, "list", "builder", "quit").map_err(|e| format!("{}: {e}", game.display()))?;
        let started = Instant::now();
        while answers(&game).is_some() && started.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = std::fs::remove_file(note(&game));
        said.push(format!("closed {}", code::slashes(&game)));
    }
    Ok(if said.is_empty() { "no game is open".into() } else { said.join("\n") })
}
