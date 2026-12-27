//! `ls`, `get`, `find` and `near`.
use crate::find::{address, entities, is_building, split_part, stem, where_is, with_component};
use crate::Result;
use aero_world::{Entity, Schema, Value, World};
use std::collections::BTreeMap;

fn components(world: &World, e: Entity) -> Vec<&str> {
    // What the engine keeps for itself is no news to anybody.
    let has = world.tables().iter().filter(|t| t.row_of(e.index).is_some() && !t.schema().help.starts_with("Kept by the engine"));
    has.map(|t| t.schema().name.as_str()).collect()
}

pub fn show(world: &World, e: Entity, component: &str, field: &str) -> Result<String> {
    let (field, part) = split_part(field);
    if let Some(i) = part {
        let one = world.get(e, component, field)?.part(i).ok_or_else(|| format!("{field} has no such part"))?;
        return Ok(Value::F32(one).show(&world.texts, &|_| String::new()));
    }
    Ok(world.get(e, component, field)?.show(&world.texts, &|e| world.name(e)))
}

/// `position=1,2,3 scale=2,2,2`, without what has its default value.
pub fn fields(world: &World, e: Entity, schema: &Schema) -> Result<String> {
    let mut out = schema.name.clone();
    for f in &schema.fields {
        if world.get(e, &schema.name, &f.name)? != f.default {
            out += &format!(" {}={}", f.name, show(world, e, &schema.name, &f.name)?);
        }
    }
    Ok(out)
}

/// Everything about one entity on one line.
pub fn entity(world: &World, e: Entity) -> Result<String> {
    let mut parts = Vec::new();
    for name in components(world, e) {
        parts.push(fields(world, e, world.table(name)?.schema())?);
    }
    Ok(format!("{}: {}", world.name(e), if parts.is_empty() { "empty".into() } else { parts.join(" | ") }))
}

pub fn ls(world: &World, args: &[String]) -> Result<String> {
    let Some(first) = args.first() else { return Ok(overview(world)) };
    let mut lines = Vec::new();
    for word in args {
        // A component's name lists those that have it, unless an entity has that name too.
        if world.lookup(word).is_none() && world.table(word).is_ok() {
            for e in entities(world, "*", Some(word))? {
                lines.push(format!("{}: {}", world.name(e), fields(world, e, world.table(word)?.schema())?));
            }
            continue;
        }
        let a = address(word)?;
        if a.component.is_none() && !word.contains(['*', '#']) && world.lookup(word).is_none() && !is_building(world, word) {
            let tables = world.tables().iter().map(|t| t.schema().name.as_ref());
            let near = tables.chain(world.names().keys().map(|n| n.as_str())).collect::<Vec<_>>();
            let near = aero_world::closest(word, near.into_iter()).map(|n| format!(", did you mean '{n}'?"));
            return Err(format!("no entity or component '{word}'{}", near.unwrap_or_default()));
        }
        for e in entities(world, a.entity, a.component)? {
            lines.push(match (a.component, a.field) {
                (None, _) => entity(world, e)?,
                (Some(c), None) => {
                    let line = fields(world, e, world.table(c)?.schema())?;
                    format!("{}: {line}", world.name(e))
                }
                (Some(c), Some(f)) => format!("{}={}", world.name(e), show(world, e, c, f)?),
            });
        }
    }
    if lines.is_empty() {
        return Err(format!("nothing at '{first}'"));
    }
    Ok(lines.join("\n"))
}

/// Entities whose names differ only in their number are one line.
fn overview(world: &World) -> String {
    let mut groups: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for e in world.entities() {
        let name = world.name(e);
        let key = (stem(&name).to_string(), components(world, e).join(" "));
        groups.entry(key).or_default().push(name);
    }
    let mut out = format!("tick {}, {} entities", world.tick, world.count());
    for ((stem, components), names) in groups {
        let who = if names.len() == 1 { names[0].clone() } else { format!("{stem}* x{}", names.len()) };
        out += &format!("\n{who}: {components}");
    }
    out
}

pub fn get(world: &World, args: &[String]) -> Result<String> {
    if args.is_empty() {
        return Err("get what? For example: get player.place.position".into());
    }
    let mut out = Vec::new();
    for word in args {
        let word = &with_component(world, word)?;
        let a = address(word)?;
        let (Some(c), Some(f)) = (a.component, a.field) else {
            out.push(ls(world, std::slice::from_ref(word))?);
            continue;
        };
        let all = entities(world, a.entity, Some(c))?;
        for e in &all {
            let value = show(world, *e, c, f)?;
            out.push(if all.len() == 1 && args.len() == 1 { value } else { format!("{}.{c}.{f}={value}", world.name(*e)) });
        }
    }
    Ok(out.join("\n"))
}

/// Looks for words in names, texts, components and their help.
pub fn find(world: &World, args: &[String]) -> Result<String> {
    let wanted: Vec<String> = args.iter().map(|w| w.to_lowercase()).collect();
    if wanted.is_empty() {
        return Err("find what? For example: find door".into());
    }
    let has = |text: &str| {
        let text = text.to_lowercase();
        wanted.iter().all(|w| text.contains(w.as_str()))
    };
    let mut out = Vec::new();
    for table in world.tables() {
        let schema = table.schema();
        if has(&format!("{} {}", schema.name, schema.help)) {
            out.push(format!("component {} x{}: {}", schema.name, table.len(), first_line(&schema.help)));
        }
        for f in schema.fields.iter().filter(|f| has(&format!("{} {}", f.name, f.help))) {
            out.push(format!("field {}.{}: {}", schema.name, f.name, first_line(&f.help)));
        }
        for f in schema.fields.iter().filter(|f| f.kind == aero_world::Kind::Text) {
            for index in table.entities() {
                let Some(e) = world.entity(*index) else { continue };
                let value = show(world, e, &schema.name, &f.name)?;
                if has(&value) {
                    out.push(format!("{}.{}.{}={value}", world.name(e), schema.name, f.name));
                }
            }
        }
    }
    for (name, e) in world.names().iter().filter(|(name, _)| has(name)) {
        out.push(format!("entity {name}: {}", components(world, *e).join(" ")));
    }
    if out.is_empty() { Err(format!("nothing has '{}'", wanted.join(" "))) } else { Ok(out.join("\n")) }
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or("")
}

/// `near player 10 [light]`: what is around, the closest first.
pub fn near(world: &World, args: &[String]) -> Result<String> {
    let usage = "write: near ENTITY METRES [COMPONENT]";
    let center = world.find(args.first().ok_or(usage)?)?;
    let from = where_is(world, center).ok_or("it has no place")?.position;
    let reach = match args.get(1) {
        Some(word) => word.trim_end_matches('m').parse::<f32>().map_err(|_| usage)?,
        None => 10.0,
    };
    let with = args.get(2).map(|c| world.table(c)).transpose()?;
    let mut all: Vec<(f32, Entity)> = Vec::new();
    for index in world.table("place")?.entities() {
        let Some(e) = world.entity(*index).filter(|e| *e != center) else { continue };
        if with.is_some_and(|t| t.row_of(e.index).is_none()) {
            continue;
        }
        let far = where_is(world, e).map_or(f32::MAX, |a| a.position.distance(from));
        if far <= reach {
            all.push((far, e));
        }
    }
    all.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.index.cmp(&b.1.index)));
    if all.is_empty() {
        return Ok(format!("nothing within {reach} m"));
    }
    let one = |(far, e): &(f32, Entity)| {
        let at = where_is(world, *e).map_or(from, |a| a.position) - from;
        format!("{} {far:.1}m ({:.1},{:.1},{:.1})", world.name(*e), at.x, at.y, at.z)
    };
    Ok(all.iter().map(one).collect::<Vec<_>>().join("\n"))
}
