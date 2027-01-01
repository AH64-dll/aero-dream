//! Which games are open on this computer. `open` writes each down, so that somebody who comes later finds those that nobody
//! needs any more.
use crate::code;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn folder() -> PathBuf {
    std::env::temp_dir().join("aero-open")
}

fn note(state: &Path) -> PathBuf {
    let name: String = aero_codec::sha256(state.to_string_lossy().as_bytes())[..8].iter().map(|b| format!("{b:02x}")).collect();
    folder().join(name)
}

/// `state` is the folder of its socket: `.aero` in the game's, or an agent's own in there. Only a help, so nothing goes
/// wrong if it can't be written.
pub fn remember(state: &Path) {
    let _ = std::fs::create_dir_all(folder());
    let _ = std::fs::write(note(state), code::slashes(state));
}

fn answers(state: &Path) -> Option<String> {
    aero_live::ask_within(&state.join("live").to_string_lossy(), "list", "builder", "pace; watch", Duration::from_secs(2)).ok()
}

/// The game's folder, and whose copy of it this is.
fn game_of(state: &Path) -> (String, Option<String>) {
    let text = code::slashes(state);
    match text.split_once("/.aero/own/") {
        Some((game, who)) => (game.into(), Some(who.into())),
        None => (text.strip_suffix("/.aero").unwrap_or(&text).into(), None),
    }
}

/// Those that answer. What doesn't is forgotten.
fn all() -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    for file in std::fs::read_dir(folder()).into_iter().flatten().flatten() {
        let noted = PathBuf::from(std::fs::read_to_string(file.path()).unwrap_or_default());
        // Engines before 0.3 wrote down the game's folder.
        let state = if noted.join(".aero").is_dir() { noted.join(".aero") } else { noted };
        match answers(&state) {
            Some(said) => out.push((state, said)),
            None => drop(std::fs::remove_file(file.path())),
        }
    }
    out.sort();
    out.dedup();
    out
}

pub fn list() -> String {
    let all = all();
    if all.is_empty() {
        return "no game is open".into();
    }
    let line = |(state, said): &(PathBuf, String)| {
        let (game, who) = game_of(state);
        let mut lines = said.lines();
        let pace = lines.next().unwrap_or("").trim_end_matches('.');
        let seen = lines.next().unwrap_or("").replace("this game has", "");
        format!("{game}{}  {pace}, {}", who.map(|w| format!(", the copy of {w}")).unwrap_or_default(), seen.trim())
    };
    all.iter().map(line).collect::<Vec<_>>().join("\n")
}

/// Ends one game with all copies of it, or all games.
pub fn close(which: Option<&Path>) -> Result<String, String> {
    let wanted = which.map(code::slashes);
    let mut said = Vec::new();
    for (state, _) in all() {
        let (game, who) = game_of(&state);
        if wanted.as_ref().is_some_and(|w| *w != game) {
            continue;
        }
        aero_live::ask(&state.join("live").to_string_lossy(), "list", "builder", "quit").map_err(|e| format!("{game}: {e}"))?;
        let started = Instant::now();
        while answers(&state).is_some() && started.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = std::fs::remove_file(note(&state));
        said.push(format!("closed {game}{}", who.map(|w| format!(", the copy of {w}")).unwrap_or_default()));
    }
    Ok(match (said.is_empty(), wanted) {
        (true, Some(game)) => return Err(format!("{game}: no game is running here")),
        (true, None) => "no game is open".into(),
        _ => said.join("\n"),
    })
}

/// Opens the window of a game that runs hidden. With a name it shows what that agent sees: its screen in the game that all
/// share, or its own copy.
pub fn watch(game: &Path, who: Option<&str>) -> Result<String, String> {
    let shared = game.join(".aero");
    let own = who.map(|who| shared.join("own").join(who)).filter(|own| answers(own).is_some());
    let ask = |state: &Path, what: &str| {
        let said = aero_live::ask(&state.join("live").to_string_lossy(), "user", "builder", what)?;
        if said.contains("ERROR ") { Err(said) } else { Ok(said.lines().last().unwrap_or("").to_string()) }
    };
    match (own, who) {
        (Some(own), Some(who)) => ask(&own, "window on").map(|said| format!("the copy of {who}: {said}")),
        (_, Some(who)) => ask(&shared, &format!("window on; watch {who}")),
        (_, None) => ask(&shared, "window on"),
    }
}
