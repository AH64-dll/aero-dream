//! What differs between two worlds, for `changes` and `try`.
use crate::read::{entity, show};
use crate::words::{commands, matches, ticks, words};
use crate::{edit, Engine, Result};
use aero_world::World;

/// One line for each entity that differs.
pub fn diff(old: &World, new: &World) -> Vec<String> {
    let mut out: Vec<String> = old.entities().filter(|e| !new.is_alive(*e)).map(|e| format!("-{}", old.name(e))).collect();
    // Table by table, since most tables are the same and are done with one look. Sorted by entity afterwards.
    let mut parts: Vec<(u32, String)> = Vec::new();
    let stayed = |index: u32| new.entity(index).filter(|e| old.is_alive(*e));
    for table in new.tables() {
        let schema = table.schema();
        let before = old.table(&schema.name).ok();
        if before.is_some_and(|b| b.version == table.version) {
            continue;
        }
        for index in before.map_or(&[][..], |b| b.entities()) {
            if table.row_of(*index).is_none() && stayed(*index).is_some() {
                parts.push((*index, format!("-{}", schema.name)));
            }
        }
        let same_layout = before.is_some_and(|b| b.schema().same_layout(schema));
        let stride = table.stride();
        for (row, index) in table.entities().iter().enumerate() {
            let Some(e) = stayed(*index) else { continue };
            let Some((before, old_row)) = before.and_then(|b| Some((b, b.row_of(*index)?))) else {
                parts.push((*index, format!("+{}", schema.name)));
                continue;
            };
            // Most rows are the same, so whole rows are compared first.
            let of = |row: usize| row * stride..(row + 1) * stride;
            if same_layout && table.words()[of(row)] == before.words()[of(old_row)] {
                continue;
            }
            for f in &schema.fields {
                let value = |w: &World| show(w, e, &schema.name, &f.name).unwrap_or_else(|_| "nothing".into());
                let (a, b) = (value(old), value(new));
                if a != b {
                    parts.push((*index, format!("{}.{} {a} -> {b}", schema.name, f.name)));
                }
            }
        }
    }
    parts.sort_by_key(|p| p.0);
    let mut parts = parts.into_iter().peekable();
    for e in new.entities() {
        if !old.is_alive(e) {
            out.push(format!("+{}", entity(new, e).unwrap_or_default()));
            continue;
        }
        let mut own = Vec::new();
        while let Some((_, part)) = parts.next_if(|p| p.0 == e.index) {
            own.push(part);
        }
        if old.own_name(e) != new.own_name(e) {
            own.push(format!("was {}", old.name(e)));
        }
        if !own.is_empty() {
            out.push(format!("{}: {}", new.name(e), own.join(", ")));
        }
    }
    out
}

/// `changes [NAMES]`: since this agent last asked.
pub fn changes(world: &World, known: &mut Option<World>, args: &[String]) -> Result<String> {
    let Some(old) = known.replace(world.clone()) else {
        return Ok("from now on. Ask again to see what has changed".into());
    };
    let wanted = |line: &String| {
        let name = line.trim_start_matches(|c| c == '+' || c == '-').split(':').next().unwrap_or("");
        args.is_empty() || args.iter().any(|a| matches(a, name))
    };
    let lines: Vec<String> = diff(&old, world).into_iter().filter(wanted).collect();
    let ticks = world.tick.saturating_sub(old.tick);
    if lines.is_empty() {
        return Ok(format!("nothing in {ticks} ticks"));
    }
    Ok(format!("{ticks} ticks:\n{}", lines.join("\n")))
}

/// `try 2s { set .. }`: on a copy. The game itself doesn't change.
pub fn attempt(engine: &mut dyn Engine, args: &[String]) -> Result<String> {
    let usage = "write: try 2s { COMMANDS }";
    // A single edit needs no braces.
    let is_plain = |i: usize| args.get(i).is_some_and(|w| matches!(w.as_str(), "set" | "add" | "del" | "copy" | "build" | "wheels" | "rename"));
    let joined = (0..2).find(|i| is_plain(*i)).map(|i| args[i..].join(" "));
    let args = match &joined {
        Some(edit) if is_plain(0) => &[edit.clone()][..],
        Some(edit) => &[args[0].clone(), edit.clone()][..],
        None => args,
    };
    let (count, text) = match args {
        [time, text] => (ticks(time).ok_or(usage)?, text),
        [text] => (0, text),
        _ => return Err(usage.into()),
    };
    let mut copy = engine.world().clone();
    let plain = if count > 0 { Some(engine.simulate(copy.clone(), count)?) } else { None };
    for command in commands(text) {
        let mut args = words(&command);
        let verb = if args.is_empty() { String::new() } else { args.remove(0) };
        if !matches!(verb.as_str(), "set" | "add" | "del" | "copy" | "build" | "wheels" | "rename") {
            return Err(format!("only edits can be tried, not '{verb}'"));
        }
        edit::apply(&mut copy, &verb, &args)?;
    }
    let (before, after) = match plain {
        // Against the same time without the edits, so that only their effect shows.
        Some(plain) => (plain, engine.simulate(copy, count)?),
        None => (engine.world().clone(), copy),
    };
    let lines = diff(&before, &after);
    Ok(if lines.is_empty() { "no difference".into() } else { lines.join("\n") })
}
