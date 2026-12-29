use crate::desk::Role;
use crate::{Engine, Result};
use aero_world::closest;

/// Name, how to write it, what it does.
pub const VERBS: [(&str, &str, &str); 23] = [
    ("ls", "ls [NAME|COMPONENT|NAME.COMPONENT]..", "what there is, without default values"),
    ("get", "get NAME.COMPONENT.FIELD..", "exact values"),
    ("find", "find WORDS", "search names, components, fields and texts"),
    ("near", "near NAME METRES [COMPONENT]", "what is around it: how far, and x,y,z from it"),
    ("expect", "expect CONDITION [and ..] [within 3s]", "an error unless it is true: expect player.position.y > 2, expect no crate-1 within 5s, expect count crate* >= 4. within lets time go on until then"),
    ("changes", "changes [NAME]..", "what differs since you last asked"),
    ("set", "set NAME.COMPONENT.FIELD=VALUE..", "or NAME.COMPONENT FIELD=VALUE FIELD=VALUE... Also += -= *=. Names may hold *"),
    ("add", "add NAME COMPONENT FIELD=VALUE.. COMPONENT..", "new entity, or more for an old one"),
    ("del", "del NAME|NAME.COMPONENT..", "remove"),
    ("copy", "copy NAME COUNT by X,Y,Z", "more of the same, in a row. Or one: copy NAME NEW place.position=1,0,2"),
    ("build", "build house NAME at X,Z", "a house of pieces that break and fall: size=8,6 floors=2 of=brick|stone|concrete|plaster|wood roof=gable|flat|none windows=0 turn=90. Its door looks along -z. Also: build tower NAME at X,Z, build wall NAME from X,Z to X,Z high=3 doors=1 windows=2, build fence|bridge NAME from .. to ... X,Y,Z where the ground isn't flat. The parts are NAME-*, `del NAME` takes all of them away, and building NAME again replaces it"),
    ("wheels", "wheels CAR [SHAPE]", "gives something with `car` the wheels that one sees"),
    ("rename", "rename OLD NEW", ""),
    ("undo", "undo [5|all] [of=NAME]", "your last edit, or several, or those of another agent that aren't kept yet"),
    ("edits", "edits [NAME]", "who changed what since the last keep"),
    ("keep", "keep", "writes everybody's edits into start.aero, so that they are there next time"),
    ("restart", "restart [fresh]", "the first world again, with the edits so far. fresh discards your own unkept changes"),
    ("try", "try 2s { EDITS }", "on a copy: shows only what they would change"),
    ("claim", "claim NAME..", "others can't edit these. unclaim gives them back"),
    ("unclaim", "unclaim [NAME]..", ""),
    ("claims", "claims", "who has claimed what"),
    ("more", "more", "the rest of a long reply"),
    ("help", "help [COMMAND|COMPONENT]", ""),
];

/// Commands with more than one line of help show the first one in the list.
pub fn help(engine: &mut dyn Engine, role: Role, args: &[String]) -> Result<String> {
    let commands = engine.commands();
    let Some(word) = args.first() else {
        let mut out = Vec::new();
        if role == Role::Builder {
            out.extend(VERBS.iter().map(|v| if v.2.is_empty() { v.1.to_string() } else { format!("{} - {}", v.1, v.2) }));
        }
        out.extend(commands.iter().filter(|c| c.1 || role == Role::Builder).map(|c| c.2.lines().next().unwrap_or("").to_string()));
        if role == Role::Builder {
            let names: Vec<&str> = engine.world().tables().iter().map(|t| t.schema().name.as_str()).collect();
            out.push(format!("components: {}", names.join(" ")));
        }
        return Ok(out.join("\n"));
    };
    if let Some(v) = VERBS.iter().find(|v| v.0 == word) {
        return Ok(format!("{} - {}", v.1, v.2));
    }
    let command = commands.iter().find(|c| c.0 == word).map(|c| c.2);
    if role == Role::Player {
        return command.map(String::from).ok_or(format!("no command '{word}'"));
    }
    let name = word.split('.').next().unwrap_or(word);
    let world = engine.world();
    let Ok(table) = world.table(name) else {
        let all = VERBS.iter().map(|v| v.0).chain(world.tables().iter().map(|t| t.schema().name.as_str()));
        let near = closest(word, all).map(|n| format!(", did you mean '{n}'?")).unwrap_or_default();
        return command.map(String::from).ok_or(format!("no command or component '{word}'{near}"));
    };
    let schema = table.schema();
    // Some words are both, such as `look`.
    let mut out: Vec<String> = command.map(|c| format!("command: {c}")).into_iter().collect();
    out.push(format!("{} x{}: {}", schema.name, table.len(), schema.help));
    for f in &schema.fields {
        let default = f.default.show(&world.texts, &|_| "none".into());
        let range = f.range.map(|(least, most)| format!(" ({least} to {most})")).unwrap_or_default();
        out.push(format!("  {}: {} = {default}{range} {}", f.name, f.kind.name(), f.help).trim_end().to_string());
    }
    Ok(out.join("\n"))
}
