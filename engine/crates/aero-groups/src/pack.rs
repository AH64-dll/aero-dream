//! `pack`: things that are there become a file.
use crate::{one, Places, Result};
use aero_math::Vec3;
use aero_script::{Component, Filled, Member, Place};
use aero_world::{Entity, Kind, Value, World};
use std::path::Path;

pub fn pack(world: &World, folder: &Path, args: &[String]) -> Result<String> {
    let usage = "write: pack FILE.aero NAME.. such as: pack gate.aero post-* lamp";
    let (file, names) = args.split_first().filter(|a| !a.1.is_empty()).ok_or(usage)?;
    let is_plain = Path::new(file).components().all(|c| matches!(c, std::path::Component::Normal(_)));
    if !file.ends_with(".aero") || !is_plain || file == "start.aero" {
        return Err(format!("'{file}' has to be a new file in the game's folder, such as gate.aero"));
    }
    let path = folder.join(file);
    if path.exists() {
        return Err(format!("{file} is there already. Take another name, or delete it first"));
    }
    let mut all: Vec<Entity> = Vec::new();
    for name in names {
        all.extend(aero_live::entities(world, name, None)?);
    }
    let mut seen = std::collections::BTreeSet::new();
    all.retain(|e| seen.insert(*e));
    let (text, lost) = write(world, &all);
    if let Some(above) = path.parent() {
        std::fs::create_dir_all(above).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, text).map_err(|e| format!("{file}: {e}"))?;
    let at = Places::new(world).of(world, all[0].index).position;
    let lost = if lost.is_empty() { String::new() } else { format!("\nleft out, since they point to things that aren't in it: {}", lost.join(" ")) };
    Ok(format!(
        "{file}: {} things. In their place: del {}; add NAME place position={},{},{} group file={file}{lost}",
        all.len(),
        names.join(" "),
        at.x,
        at.y,
        at.z
    ))
}

fn write(world: &World, all: &[Entity]) -> (String, Vec<String>) {
    let middle = Places::new(world).of(world, all[0].index).position;
    let names: Vec<String> = all.iter().enumerate().map(|(i, e)| {
        let name = world.name(*e);
        if name.starts_with('#') { format!("thing-{i}") } else { name }
    }).collect();
    let (mut out, mut links, mut lost) = (String::new(), String::new(), Vec::new());
    for (e, name) in all.iter().zip(&names) {
        out += &format!("add {name}");
        for table in world.tables().iter().filter(|t| t.row_of(e.index).is_some()) {
            let schema = table.schema();
            if schema.name == Filled::NAME || schema.name == Member::NAME {
                continue;
            }
            out += &format!(" {}", schema.name);
            for field in &schema.fields {
                let Ok(mut value) = world.get(*e, &schema.name, &field.name) else { continue };
                if let (Value::Entity(to), false) = (value, value == field.default) {
                    match all.iter().position(|e| *e == to) {
                        Some(i) => links += &format!("set {name}.{}.{}={}\n", schema.name, field.name, names[i]),
                        None if !world.is_alive(to) => {}
                        None => lost.push(format!("{name}.{}.{}", schema.name, field.name)),
                    }
                    continue;
                }
                let is_top = || one::<Place>(world, *e).is_some_and(|p| p.parent.is_none());
                if let (Value::Vec3(position), true) = (value, schema.name == Place::NAME && field.name == "position" && is_top()) {
                    value = Value::Vec3(position - middle);
                }
                if value != field.default {
                    out += &format!(" {}={}", field.name, exactly(world, &value));
                }
            }
        }
        out.push('\n');
    }
    (out + &links, lost)
}

/// All digits, unlike what people get to read.
fn exactly(world: &World, value: &Value) -> String {
    let join = |all: &[f32]| all.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(",");
    let three = |v: Vec3| join(&[v.x, v.y, v.z]);
    match *value {
        Value::F32(v) => v.to_string(),
        Value::Vec2(v) => join(&[v.x, v.y]),
        Value::Vec3(v) => three(v),
        Value::Vec4(v) => join(&[v.x, v.y, v.z, v.w]),
        Value::Quat(q) => join(&[q.x, q.y, q.z, q.w]),
        Value::Text(t) => {
            let text = world.texts.get(t);
            let is_simple = !text.is_empty() && text.chars().all(|c| c.is_alphanumeric() || "-_./".contains(c));
            if is_simple { text.into() } else { format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n")) }
        }
        _ => {
            debug_assert!(value.kind() != Kind::Entity);
            value.show(&world.texts, &|e| world.name(e))
        }
    }
}
