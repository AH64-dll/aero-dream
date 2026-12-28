//! `set`, `add`, `del`, `copy`, `rename`, `undo` and claims.
use crate::desk::Desk;
use crate::find::{address, entities, split_part, with_component};
use crate::habits::{all_in_our_words, is_aim, with_loose, AIMS, meant_by, our_name, parts_of, with_hint};
use crate::words::matches;
use crate::Result;
use aero_math::{Quat, Vec3};
use aero_script::{placed, row_of, Place};
use aero_world::{Entity, Kind, Value, World};

/// How to take back a part of an edit.
pub enum Back {
    Set { entity: Entity, component: String, field: String, value: Value },
    Despawn(Entity),
    Remove { entity: Entity, component: String },
    Add { entity: Entity, component: String, fields: Vec<(String, Value)> },
    /// It gets a new number, so what pointed to it no longer does.
    Spawn { name: String, components: Vec<(String, Vec<(String, Value)>)> },
    Rename { entity: Entity, name: String },
}

pub struct Undo {
    what: String,
    /// In the order in which they were done.
    parts: Vec<Back>,
}

const MOST_UNDO: usize = 100;
/// A slip such as `copy crate 1000000` mustn't fill the memory.
const MOST_COPIES: usize = 10_000;

pub fn edit(desk: &mut Desk, world: &mut World, who: &str, verb: &str, args: &[String]) -> Result<String> {
    for word in args {
        let name = word.split(|c| c == '.' || c == '=').next().unwrap_or("");
        for (other, agent) in desk.agents.iter().filter(|(other, _)| *other != who) {
            let touches = |claim: &String| matches(claim, name) || (name.contains('*') && matches(name, claim));
            if let Some(claim) = agent.claims.iter().find(|c| touches(c)) {
                return Err(format!("{other} has claimed '{claim}'"));
            }
        }
    }
    let (parts, said) = apply(world, verb, args)?;
    let undo = &mut desk.agents.entry(who.into()).or_default().undo;
    if undo.len() >= MOST_UNDO {
        undo.remove(0);
    }
    undo.push(Undo { what: format!("{verb} {}", args.join(" ")), parts });
    Ok(said)
}

/// Runs a whole file of edits, all of it or nothing. Gives the entities that it made.
pub fn build_all(world: &mut World, text: &str) -> Result<Vec<Entity>> {
    let mut parts = Vec::new();
    for command in crate::words::commands(text) {
        let all = crate::words::words(&command);
        let Some((verb, args)) = all.split_first() else { continue };
        let done = if matches!(verb.as_str(), "set" | "add" | "del" | "copy" | "rename") {
            apply(world, verb, args)
        } else {
            Err("only set, add, del, copy and rename can be in here".into())
        };
        match done {
            Ok((more, _)) => parts.extend(more),
            Err(why) => {
                take_back(world, parts);
                return Err(format!("{command}: {why}"));
            }
        }
    }
    let made = |part: &Back| if let Back::Despawn(e) = part { Some(*e) } else { None };
    Ok(parts.iter().filter_map(made).filter(|e| world.is_alive(*e)).collect())
}

/// Does all of it or nothing.
pub fn apply(world: &mut World, verb: &str, args: &[String]) -> Result<(Vec<Back>, String)> {
    let mut parts = Vec::new();
    let done = match verb {
        "set" => set(world, args, &mut parts),
        "add" => add(world, args, &mut parts),
        "del" => del(world, args, &mut parts),
        "copy" => copy(world, args, &mut parts),
        "build" => build(world, args, &mut parts),
        "wheels" => wheels(world, args, &mut parts),
        _ => rename(world, args, &mut parts),
    };
    match done {
        Ok(said) => Ok((parts, said)),
        Err(why) => {
            take_back(world, parts);
            Err(why)
        }
    }
}

fn values(world: &World, e: Entity, component: &str) -> Result<Vec<(String, Value)>> {
    let fields = &world.table(component)?.schema().fields;
    fields.iter().map(|f| Ok((f.name.clone(), world.get(e, component, &f.name)?))).collect()
}

fn change(world: &mut World, e: Entity, component: &str, field: &str, value: &Value, parts: &mut Vec<Back>) -> Result<()> {
    let old = world.get(e, component, field)?;
    world.set(e, component, field, value).map_err(|why| format!("{}.{component}: {why}", world.name(e)))?;
    parts.push(Back::Set { entity: e, component: component.into(), field: field.into(), value: old });
    Ok(())
}

/// The rotation with which -Z of an entity goes to a point or to another entity.
fn aimed(world: &World, e: Entity, at: &str) -> Result<Value> {
    let point = match world.lookup(at) {
        Some(other) => placed(world, other.index).map(|p| p.position),
        None => {
            let parts: Vec<f32> = at.split(',').filter_map(|v| v.trim().parse().ok()).collect();
            <[f32; 3]>::try_from(parts).ok().map(Vec3::from_array)
        }
    };
    let point = point.ok_or_else(|| format!("aim goes to a point such as 0,1,0 or to an entity with a place, not '{at}'"))?;
    let own = placed(world, e.index).ok_or("only something with a place can aim")?;
    let away = point - own.position;
    if away.length() < 1e-4 {
        return Err("it stands on the point that it should aim at".into());
    }
    let up = if away.x.abs() + away.z.abs() < 1e-3 * away.y.abs() { Vec3::Z } else { Vec3::Y };
    let local = row_of::<Place>(world, e.index).map_or(Quat::IDENTITY, |p| p.rotation);
    // What its parents turn it by is already there.
    let parents = own.rotation * local.conjugate();
    Ok(Value::Quat(parents.conjugate() * Quat::look(away, up)))
}

/// `now=5`, `now+=5`, `now-=5` or `now*=2` for one entity.
fn assign(world: &mut World, e: Entity, component: &str, words: &str, parts: &mut Vec<Back>) -> Result<()> {
    let (left, right) = words.split_once('=').ok_or_else(|| format!("'{words}' needs a value: FIELD=VALUE"))?;
    let how = left.chars().last().filter(|c| "+-*".contains(*c));
    let field = left.trim_end_matches(|c| "+-*".contains(c));
    let (field, part) = split_part(field);
    let field = our_name(world, component, field);
    if component == "place" && AIMS.contains(&field) {
        let toward = aimed(world, e, right)?;
        return change(world, e, component, "rotation", &toward, parts);
    }
    if let Some(i) = part {
        let old = world.get(e, component, field)?;
        let (Some(now), Ok(by)) = (old.part(i), right.parse::<f32>()) else {
            return Err(format!("{component}.{field}: a part such as .x takes one number, and rotations are set as a whole"));
        };
        let new = match how { None => by, Some('+') => now + by, Some('-') => now - by, _ => now * by };
        let value = old.with_part(i, new).unwrap_or(old);
        return change(world, e, component, field, &value, parts);
    }
    let kind = match world.table(component)?.schema().field(field) {
        Ok(found) => found.kind,
        Err(why) => return Err(in_another(world, e, component, field, why.to_string())),
    };
    let found = if kind == Kind::Entity { world.lookup(right) } else { None };
    let old = world.get(e, component, field)?;
    let right = &*meant_by(component, field, kind, right)?;
    let read = |kind, words: &str, world: &mut World| {
        Value::parse(kind, words, &mut world.texts, &|_| found).map_err(|why| format!("{component}.{field}: {why}"))
    };
    let value = match how {
        None => read(kind, right, world)?,
        Some(how) => {
            // `*=` may take one number for all parts.
            let one = right.parse::<f32>().ok().filter(|_| how == '*').and_then(|n| old.scaled(n));
            match one {
                Some(value) => value,
                None => {
                    let by = read(kind, right, world)?;
                    old.combined(how, &by).ok_or_else(|| format!("{field} can't take {how}="))?
                }
            }
        }
    };
    change(world, e, component, field, &value, parts)
}

/// Adds to an error which other component of the entity has such a field.
fn in_another(world: &World, e: Entity, component: &str, field: &str, why: String) -> String {
    let has = |t: &&aero_world::Table| t.schema().name != component && t.row_of(e.index).is_some() && t.schema().field(field).is_ok();
    match world.tables().iter().find(has) {
        Some(other) => format!("{why}. But {}.{}.{field} is there", world.name(e), other.schema().name),
        None => why,
    }
}

fn set(world: &mut World, args: &[String], parts: &mut Vec<Back>) -> Result<String> {
    if args.is_empty() {
        return Err("set what? For example: set player.place.position=0,1,0".into());
    }
    let (mut count, mut said) = (0, 0);
    let mut words = args.iter().peekable();
    // `set door.place position=1,0,2 scale=2,2,2` and `set door place position=1,0,2` name it once for all that follow.
    let (mut whose, mut which) = ("", "");
    while let Some(word) = words.next() {
        if !word.contains('=') && words.peek().is_some_and(|next| next.contains('=') || world.table_number(next).is_ok()) {
            (whose, which) = match word.split_once('.') {
                Some(both) => both,
                None if !whose.is_empty() && world.table_number(word).is_ok() => (whose, word.as_str()),
                None => (word.as_str(), ""),
            };
            if !which.is_empty() {
                world.table_number(which)?;
            }
            continue;
        }
        said += 1;
        let first = word.split(['.', '=', '+', '-', '*']).next().unwrap_or("");
        let is_short = !which.is_empty() && world.table(which)?.schema().field(first).is_ok();
        // `set sun look.bands=3`: the entity came before.
        let is_part = !whose.is_empty() && !is_short && world.lookup(first).is_none() && {
            let field = word.split(['.', '=', '+', '-', '*']).nth(1).unwrap_or("");
            world.table(first).is_ok_and(|t| t.schema().field(field).is_ok())
        };
        let word = &if is_short { format!("{whose}.{which}.{word}") } else if is_part { format!("{whose}.{word}") } else { word.clone() };
        // The value may hold dots, so the address ends at the first `=`. A space does as well.
        let (left, right) = match word.split_once('=') {
            Some(both) => both,
            None => {
                let value = words.next_if(|next| !next.contains('='));
                (word.as_str(), value.ok_or_else(|| format!("'{word}' needs a value: ADDRESS=VALUE"))?.as_str())
            }
        };
        let how: String = left.chars().rev().take_while(|c| "+-*".contains(*c) && !left.ends_with(".*")).collect();
        let left = with_component(world, &left[..left.len() - how.len()])?;
        let a = address(&left)?;
        let (Some(c), Some(f)) = (a.component, a.field) else {
            return Err(format!("'{left}' needs a component and a field: ENTITY.COMPONENT.FIELD=VALUE"));
        };
        for e in entities(world, a.entity, Some(c))? {
            assign(world, e, c, &format!("{f}{how}={right}"), parts)?;
            count += 1;
        }
    }
    Ok(if count == said { String::new() } else { format!("set {count}") })
}

/// `add door place position=1,0,2 body kind=0`: a new entity, or more components for one that exists.
/// `door+` always makes a new one.
fn add(world: &mut World, args: &[String], parts: &mut Vec<Back>) -> Result<String> {
    let Some((name, rest)) = args.split_first() else {
        return Err("add what? For example: add box-1 place position=0,2,0 model shape=box body".into());
    };
    // `add place position=0,1,0 model shape=box`: somebody forgot the name, or doesn't care. It is a new thing each time.
    let is_field = |word: &String| word.split_once('=').is_some_and(|(f, _)| world.table(name).is_ok_and(|t| t.schema().field(our_name(world, name, f)).is_ok()));
    if world.lookup(name).is_none() && rest.first().is_some_and(is_field) {
        let shape = args.iter().find_map(|w| w.strip_prefix("shape=")).map(|s| s.trim_matches(['"', '\'']));
        let word: String = shape.unwrap_or(name).chars().take_while(|c| c.is_alphanumeric()).collect();
        let named: Vec<String> = std::iter::once(format!("{}+", if word.is_empty() { name } else { &word })).chain(args.iter().cloned()).collect();
        return add(world, &named, parts);
    }
    let new = name.strip_suffix('+');
    let name = new.unwrap_or(name);
    if name.contains(|c| c == '.' || c == '=' || c == '*') {
        return Err(format!("'{name}' isn't a name. Write: add NAME COMPONENT FIELD=VALUE COMPONENT .."));
    }
    let found = if new.is_some() { None } else { world.lookup(name) };
    let e = match found {
        Some(e) => e,
        None => {
            let e = world.spawn(Some(name));
            parts.push(Back::Despawn(e));
            e
        }
    };
    let mut component = "";
    let mut before: Vec<&str> = Vec::new();
    let rest: Vec<String> = all_in_our_words(world, rest);
    let (aims, rest): (Vec<String>, Vec<String>) = {
        let all = with_loose(world, rest);
        let marks: Vec<bool> = all.iter().map(|word| is_aim(world, &all, word)).collect();
        let mut marks = marks.into_iter();
        all.into_iter().partition(|_| marks.next().unwrap_or(false))
    };
    for word in &rest {
        let (named, sets) = parts_of(world, &before, word);
        if let Some(c) = named {
            before.push(c);
            component = c;
            let table = world.table_number(c).map_err(|why| with_hint(why.to_string(), c))?;
            if world.tables()[table].row_of(e.index).is_none() {
                world.add(e, table)?;
                parts.push(Back::Remove { entity: e, component: c.to_string() });
            }
        }
        if let Some(word) = &sets {
            if component.is_empty() {
                return Err(format!("'{word}' comes before any component"));
            }
            // `place moving spin=0,90,0 scale=2,2,2` can only mean the place's.
            let field = word.split(['.', '=', '+', '-', '*']).next().unwrap_or("");
            let has = |c: &str| world.table(c).is_ok_and(|t| t.schema().field(our_name(world, c, field)).is_ok());
            let of = if has(component) { component } else { before.iter().rev().copied().find(|c| has(c)).unwrap_or(component) };
            assign(world, e, of, word, parts)?;
        }
    }
    // Wherever it stands in the line, it is seen from the place that all the others gave.
    for word in &aims {
        assign(world, e, "place", word, parts)?;
    }
    Ok(if found.is_some() { String::new() } else { format!("+{}", world.name(e)) })
}

fn keep(world: &World, e: Entity) -> Result<Vec<(String, Vec<(String, Value)>)>> {
    let has = world.tables().iter().filter(|t| t.row_of(e.index).is_some());
    let names: Vec<String> = has.map(|t| t.schema().name.clone()).collect();
    names.into_iter().map(|c| values(world, e, &c).map(|v| (c, v))).collect()
}

fn del(world: &mut World, args: &[String], parts: &mut Vec<Back>) -> Result<String> {
    if args.is_empty() {
        return Err("del what? For example: del crate-3 door.light".into());
    }
    let mut count = 0;
    for word in args {
        let a = address(word)?;
        if a.field.is_some() {
            return Err("a field can't be deleted, only a component or an entity".into());
        }
        for e in entities(world, a.entity, a.component)? {
            count += 1;
            match a.component {
                Some(c) => {
                    let table = world.table_number(c)?;
                    if world.tables()[table].row_of(e.index).is_none() {
                        return Err(format!("{} has no {c}", world.name(e)));
                    }
                    parts.push(Back::Add { entity: e, component: c.into(), fields: values(world, e, c)? });
                    world.remove(e, table);
                }
                None => {
                    parts.push(Back::Spawn { name: world.name(e), components: keep(world, e)? });
                    world.despawn(e);
                }
            }
        }
    }
    Ok(format!("-{count}"))
}

/// `build house barn at 5,-10 floors=2`. Whatever had that name before goes away, so building again changes it.
fn build(world: &mut World, args: &[String], parts: &mut Vec<Back>) -> Result<String> {
    let plan = crate::build::plan(args)?;
    let name = plan.first().and_then(|line| line[0].rsplit_once('-')).map_or("", |n| n.0);
    // The name may hold a `-` as well, and so may the parts.
    let name = args.iter().skip(1).find(|w| !w.contains('=') && name.starts_with(w.as_str())).map_or(args[0].as_str(), String::as_str);
    let old = format!("{name}-*");
    if entities(world, &old, None).is_ok_and(|all| !all.is_empty()) {
        del(world, &[old.clone()], parts)?;
    }
    for line in &plan {
        add(world, line, parts)?;
    }
    Ok(format!("+{} {old}", plan.len()))
}

/// `wheels taxi [SHAPE]`: what one sees of the wheels that carry a car. New ones replace old ones.
fn wheels(world: &mut World, args: &[String], parts: &mut Vec<Back>) -> Result<String> {
    let usage = "write: wheels CAR [SHAPE]. CAR is something with `car`, SHAPE has its axis along X and a radius of 0.4";
    let car = world.find(args.first().ok_or(usage)?)?;
    let of = *aero_script::row_of::<aero_script::Car>(world, car.index).ok_or(usage)?;
    let (name, shape) = (&args[0], if args.len() > 1 { args[1..].join(" ") } else { "ready car_wheel".into() });
    if entities(world, &format!("{name}-wheel*"), None).is_ok_and(|all| !all.is_empty()) {
        del(world, &[format!("{name}-wheel*")], parts)?;
    }
    let count = match of.kind { 0 | 4 => 4, 1 => 2, _ => 0 };
    let size = of.wheel_radius / 0.4;
    for number in 0..count {
        let line = [format!("{name}-wheel{number}"), "place".into(), format!("parent={name}"), format!("scale={size}"), "model".into(), format!("shape={shape}"), "wheel".into(), format!("number={number}")];
        add(world, &line, parts)?;
    }
    Ok(format!("+{count} {name}-wheel*"))
}

/// `copy crate 5 by 2,0,0`: five more, each two metres on.
fn copy(world: &mut World, args: &[String], parts: &mut Vec<Back>) -> Result<String> {
    let usage = "write: copy NAME COUNT by X,Y,Z, or: copy NAME NEW place.position=X,Y,Z";
    let from = world.find(args.first().ok_or(usage)?)?;
    // One with a name of its own, and with what is different about it.
    let new = args.get(1).filter(|n| n.parse::<usize>().is_err() && *n != "by" && !n.contains('='));
    let count = if new.is_some() { 1 } else { args.get(1).filter(|n| !n.contains('=')).map_or(Ok(1), |n| n.parse::<usize>().map_err(|_| usage))? };
    if count > MOST_COPIES {
        return Err(format!("at most {MOST_COPIES} copies"));
    }
    let step = args.iter().position(|a| a == "by").and_then(|i| args.get(i + 1)).map(String::as_str);
    let name = world.name(from);
    let mut at = step.map(|_| world.get(from, "place", "position")).transpose()?;
    let mut base = new.cloned().unwrap_or(if name.starts_with('#') { "copy".to_string() } else { name });
    let mut names = Vec::new();
    for _ in 0..count {
        let e = world.spawn(Some(&base));
        parts.push(Back::Despawn(e));
        world.copy_onto(from, e);
        if let (Some(step), Some(at)) = (step, &mut at) {
            // On from the last one.
            world.set(e, "place", "position", at)?;
            assign(world, e, "place", &format!("position+={step}"), &mut Vec::new())?;
            *at = world.get(e, "place", "position")?;
        }
        for (to, value) in args[1..].iter().filter_map(|a| a.split_once('=')) {
            let (component, field) = to.split_once('.').ok_or(usage)?;
            assign(world, e, component, &format!("{field}={value}"), &mut Vec::new())?;
        }
        // The next number is most likely free, so nobody has to look for one.
        base = world.name(e);
        names.push(base.clone());
    }
    Ok(match names.len() {
        0 => String::new(),
        1 => format!("+{}", names[0]),
        n => format!("+{} .. {}", names[0], names[n - 1]),
    })
}

fn fill(world: &mut World, e: Entity, components: &[(String, Vec<(String, Value)>)]) -> Result<()> {
    for (component, fields) in components {
        let table = world.table_number(component)?;
        world.add(e, table)?;
        for (field, value) in fields {
            world.set(e, component, field, value)?;
        }
    }
    Ok(())
}

fn rename(world: &mut World, args: &[String], parts: &mut Vec<Back>) -> Result<String> {
    let [from, to] = args else { return Err("write: rename OLD NEW".into()) };
    let e = world.find(from)?;
    parts.push(Back::Rename { entity: e, name: world.name(e) });
    let got = world.rename(e, to);
    Ok(if got == *to { String::new() } else { format!("called {got}") })
}

/// A part that no longer fits, since the game went on, is left out. Gives how many those are.
fn take_back(world: &mut World, parts: Vec<Back>) -> usize {
    let mut lost = 0;
    for part in parts.into_iter().rev() {
        let done = match part {
            Back::Set { entity, component, field, value } => world.set(entity, &component, &field, &value).is_ok(),
            Back::Despawn(e) => world.despawn(e),
            Back::Remove { entity, component } => {
                world.table_number(&component).is_ok_and(|table| world.remove(entity, table))
            }
            Back::Add { entity, component, fields } => fill(world, entity, &[(component, fields)]).is_ok(),
            Back::Spawn { name, components } => {
                let e = world.spawn(Some(&name));
                fill(world, e, &components).is_ok()
            }
            Back::Rename { entity, name } => !world.rename(entity, &name).is_empty(),
        };
        lost += !done as usize;
    }
    lost
}

pub fn undo(desk: &mut Desk, world: &mut World, who: &str) -> Result<String> {
    let last = desk.agents.get_mut(who).and_then(|a| a.undo.pop()).ok_or("nothing to undo")?;
    let lost = take_back(world, last.parts);
    let what: String = last.what.chars().take(80).collect();
    Ok(if lost == 0 { format!("undid: {what}") } else { format!("undid: {what} ({lost} parts are gone already)") })
}

/// Others can still read what is claimed.
pub fn claim(desk: &mut Desk, who: &str, on: bool, args: &[String]) -> Result<String> {
    for name in args.iter().filter(|_| on) {
        for (other, agent) in desk.agents.iter().filter(|(other, _)| *other != who) {
            if let Some(c) = agent.claims.iter().find(|c| matches(c, name) || matches(name, c)) {
                return Err(format!("{other} has claimed '{c}'"));
            }
        }
    }
    let claims = &mut desk.agents.entry(who.into()).or_default().claims;
    if on {
        claims.extend(args.iter().cloned());
    } else if args.is_empty() {
        claims.clear();
    } else {
        claims.retain(|c| !args.contains(c));
    }
    Ok(if claims.is_empty() { "no claims".into() } else { format!("yours: {}", claims.join(" ")) })
}
