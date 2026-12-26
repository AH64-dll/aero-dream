//! What differs between two worlds, for `changes` and `try`.
use crate::read::{entity, show};
use crate::words::{commands, matches, ticks, words};
use crate::{edit, Engine, Result};
use aero_world::World;

/// One line for each entity that differs.
pub fn diff(old: &World, new: &World) -> Vec<String> {
    let mut out = Vec::new();
    for e in old.entities().filter(|e| !new.is_alive(*e)) {
        out.push(format!("-{}", old.name(e)));
    }
    for e in new.entities() {
        if !old.is_alive(e) {
            out.push(format!("+{}", entity(new, e).unwrap_or_default()));
            continue;
        }
        let mut parts = Vec::new();
        for table in new.tables() {
            let schema = table.schema();
            let row = table.row_of(e.index);
            let before = old.table(&schema.name).ok();
            let old_row = before.and_then(|t| t.row_of(e.index));
            let (Some(row), Some(old_row), Some(before)) = (row, old_row, before) else {
                match (row, old_row) {
                    (Some(_), None) => parts.push(format!("+{}", schema.name)),
                    (None, Some(_)) => parts.push(format!("-{}", schema.name)),
                    _ => {}
                }
                continue;
            };
            let (stride, width) = (table.stride(), before.stride());
            // Most rows are the same, so whole rows are compared first.
            if before.schema().same_layout(schema)
                && table.words()[row * stride..(row + 1) * stride] == before.words()[old_row * width..(old_row + 1) * width]
            {
                continue;
            }
            for f in &schema.fields {
                let value = |w: &World| show(w, e, &schema.name, &f.name).unwrap_or_else(|_| "nothing".into());
                let (a, b) = (value(old), value(new));
                if a != b {
                    parts.push(format!("{}.{} {a} -> {b}", schema.name, f.name));
                }
            }
        }
        if old.name(e) != new.name(e) {
            parts.push(format!("was {}", old.name(e)));
        }
        if !parts.is_empty() {
            out.push(format!("{}: {}", new.name(e), parts.join(", ")));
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
    let is_plain = |i: usize| args.get(i).is_some_and(|w| matches!(w.as_str(), "set" | "add" | "del" | "copy" | "rename"));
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
        if !matches!(verb.as_str(), "set" | "add" | "del" | "copy" | "rename") {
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
