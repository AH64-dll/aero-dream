//! Writes the reference for people out of what the running engine says about itself, so that both always agree.
use crate::agent::Agent;
use crate::code;
use std::path::Path;

const COMMANDS: &str = "\
# Commands

Everything that can be said to a running game: in the editor's command line, with `aero do GAME -- \"COMMANDS\"` from a
shell, or by an agent. Several are separated by `;`. The first ones are for whoever builds the game, `aero do GAME player -- ..`
plays it.

";
const COMPONENTS: &str = "\
# Components

Everything in a game is a thing with a name and some of these. `add crate place position=0,2,0 model shape=box body`
makes one of three. `crate.place.position` is the address of a field. Units are metres, seconds, kilograms and radians;
a rotation is written in degrees as yaw,pitch,roll: turned to the left, then up, then tilted. Y is up, and -Z is forward.

Written by `aero pages`, from the same words that `help NAME` gives.

";

pub fn write(folder: &Path) -> Result<(), String> {
    let game = std::env::temp_dir().join(format!("aero-pages-{}", std::process::id()));
    std::fs::create_dir_all(&game).map_err(|e| format!("{}: {e}", game.display()))?;
    std::fs::write(game.join("start.aero"), "add eye place camera\n").map_err(|e| e.to_string())?;
    let mut agent = Agent { game: Some(code::whole(&game).map_err(|e| e.to_string())?), who: "pages".into(), opened: None };
    let made = agent.run("builder", "open").and_then(|_| ask(&mut agent));
    let _ = agent.run("builder", "close");
    let _ = std::fs::remove_dir_all(&game);
    let (commands, components) = made?;
    std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    for (name, text) in [("COMMANDS.md", commands), ("COMPONENTS.md", components)] {
        let file = folder.join(name);
        std::fs::write(&file, text).map_err(|e| format!("{}: {e}", file.display()))?;
        println!("{}", file.display());
    }
    Ok(())
}

fn ask(agent: &mut Agent) -> Result<(String, String), String> {
    let all = whole(agent, "help")?;
    let mut commands = COMMANDS.to_string();
    let mut components = COMPONENTS.to_string();
    let mut names = Vec::new();
    for line in all.lines().filter(|l| !l.trim().is_empty()) {
        match line.strip_prefix("components: ") {
            Some(all) => names.extend(all.split_whitespace().map(str::to_string)),
            None => {
                let (how, what) = line.split_once(" - ").unwrap_or((line, ""));
                commands += &format!("- `{how}`{}{what}\n", if what.is_empty() { "" } else { ": " });
            }
        }
    }
    if names.is_empty() {
        return Err("the game names no components".into());
    }
    names.sort();
    components += &names.iter().map(|n| format!("[{n}](#{n})")).collect::<Vec<_>>().join(" · ");
    components += "\n";
    for name in names {
        let said = whole(agent, &format!("help {name}"))?;
        // `light x0: Lights its surroundings.` and then a line for each field.
        let head = format!("{name} x");
        let mut lines = said.lines().skip_while(|l| !l.starts_with(&head));
        let about = lines.next().and_then(|l| l.split_once(": ")).map_or("", |l| l.1);
        components += &format!("\n## {name}\n\n{about}\n");
        let fields: Vec<&str> = lines.filter(|l| l.starts_with("  ")).collect();
        if !fields.is_empty() {
            components += "\n| Field | Kind, usual value and range | |\n|---|---|---|\n";
        }
        for line in fields {
            let (field, rest) = line.trim().split_once(": ").unwrap_or((line.trim(), ""));
            // The value ends before the first word of the explanation, which begins with a capital letter or a digit.
            let (kind, about) = cut(rest);
            components += &format!("| `{field}` | {} | {} |\n", bars(kind), bars(about));
        }
    }
    Ok((commands, components))
}

/// `f32 = 1 (0 to 5) Metres.` as the value and what is said about it.
fn cut(rest: &str) -> (&str, &str) {
    let Some(value) = rest.find(" = ").map(|i| i + 3) else { return (rest, "") };
    if let Some(end) = rest[value..].find(')').filter(|_| rest[value..].contains(" (") && rest[value..].contains(" to ")) {
        let (first, open) = (value + end + 1, value + rest[value..].find(" (").unwrap_or(0));
        // A bracket in the explanation isn't the range.
        if !rest[value..open].contains(' ') {
            return (&rest[..first], rest[first..].trim());
        }
    }
    let is_quoted = rest[value..].starts_with('"');
    let end = if is_quoted { rest[value + 1..].find('"').map(|i| i + 2) } else { rest[value..].find(' ') };
    let end = end.map_or(rest.len(), |i| value + i);
    (&rest[..end], rest[end..].trim())
}

fn bars(text: &str) -> String {
    text.replace('|', "\\|")
}

/// Long replies come in parts.
fn whole(agent: &mut Agent, command: &str) -> Result<String, String> {
    let live = agent.game.as_ref().ok_or("no game")?.join(".aero/live").to_string_lossy().to_string();
    let mut all = aero_live::ask(&live, "pages", "builder", command)?;
    while let Some(at) = all.rfind("\n+").filter(|at| all[*at..].trim_end().ends_with(" more lines: more")) {
        all.truncate(at + 1);
        all += &aero_live::ask(&live, "pages", "builder", "more")?;
    }
    Ok(all)
}
