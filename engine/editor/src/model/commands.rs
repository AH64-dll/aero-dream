//! Turns editor actions into `aero-live` command strings.

use crate::model::math::Vec3;
use crate::model::parse::{ComponentSchema, EntityData, fmt_num, fmt_vec};
use std::collections::BTreeMap;

pub fn quote_if_needed(value: &str) -> String {
    if value.is_empty() || value.contains(char::is_whitespace) || value.contains(';') || value.contains('"') {
        let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{escaped}\"")
    } else {
        value.to_string()
    }
}

pub fn safe_entity_name(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        let c = ch.to_ascii_lowercase();
        if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-' {
            out.push(c);
        } else if c == ' ' || c == '.' || c == '/' {
            if !out.ends_with('-') && !out.is_empty() { out.push('-'); }
        }
    }
    while out.ends_with('-') { out.pop(); }
    if out.is_empty() { "item".into() } else { out }
}

pub fn cmd_set_field(entity: &str, comp: &str, field: &str, value: &str) -> String {
    format!("set {entity}.{comp}.{field}={}", quote_if_needed(value))
}

pub fn cmd_set_multi(entities: &[String], comp: &str, field: &str, value: &str) -> String {
    let q = quote_if_needed(value);
    entities
        .iter()
        .map(|e| format!("{e}.{comp}.{field}={q}"))
        .collect::<Vec<_>>()
        .join(" ")
        .prepended("set ")
}

trait Prepend {
    fn prepended(self, p: &str) -> String;
}
impl Prepend for String {
    fn prepended(self, p: &str) -> String {
        if self.is_empty() { String::new() } else { format!("{p}{self}") }
    }
}

pub fn cmd_add_entity(name: &str, pos: Vec3, shape: Option<&str>) -> String {
    let n = safe_entity_name(name);
    let p = fmt_vec(&pos.to_array());
    match shape {
        Some(sh) => format!("add {n}+ place position={p} model shape={}", quote_if_needed(sh)),
        None => format!("add {n}+ place position={p}"),
    }
}

pub fn cmd_add_component(entity: &str, comp: &str) -> String {
    format!("add {entity} {comp}")
}

pub fn cmd_del_entities(entities: &[String]) -> String {
    format!("del {}", entities.join(" "))
}

pub fn cmd_del_component(entity: &str, comp: &str) -> String {
    format!("del {entity}.{comp}")
}

pub fn cmd_copy_entity(entity: &str, offset: Vec3) -> String {
    format!("copy {entity} 1 by {}", fmt_vec(&offset.to_array()))
}

pub fn cmd_rename_entity(old_name: &str, new_name: &str) -> String {
    format!("rename {old_name} {}", safe_entity_name(new_name))
}

pub fn cmd_reset_field(
    entity: &str,
    comp: &str,
    field: &str,
    schemas: &BTreeMap<String, ComponentSchema>,
) -> Option<String> {
    let default = schemas.get(comp)?.field(field)?.default.clone();
    Some(cmd_set_field(entity, comp, field, &default))
}

/// Generates a command to update `sky` or `look`, spawning the entity if none exists yet.
pub fn cmd_tuning_set(
    entities: &[EntityData],
    comp: &str,
    field: &str,
    value: &str,
) -> String {
    let existing = entities.iter().find(|e| e.components.contains_key(comp));
    match existing {
        Some(e) => cmd_set_field(&e.name, comp, field, value),
        None => format!("add {comp} {comp} {field}={}", quote_if_needed(value)),
    }
}

pub fn cmd_place_asset(rel_path: &str, kind: AssetKind, pos: Vec3, selected: Option<&str>) -> String {
    let stem = rel_path
        .rsplit('/')
        .next()
        .unwrap_or(rel_path)
        .split('.')
        .next()
        .unwrap_or("asset");
    let name = safe_entity_name(stem);
    let p = fmt_vec(&pos.to_array());
    let path_q = quote_if_needed(rel_path);
    match kind {
        AssetKind::Model => format!("add {name}+ place position={p} model shape={path_q}"),
        AssetKind::Image => {
            if let Some(sel) = selected {
                format!("add {name}-mat material image={path_q}; set {sel}.model.material={name}-mat")
            } else {
                format!(
                    "add {name}-mat+ material image={path_q}; add {name}+ place position={p} sprite image={path_q}"
                )
            }
        }
        AssetKind::Audio => format!("add {name}+ place position={p} sound source={path_q}"),
        AssetKind::Font | AssetKind::Other => format!("add {name}+ place position={p}"),
    }
}

pub fn cmd_camera_place(name: &str, pos: Vec3, yaw_deg: f32, pitch_deg: f32, exists: bool) -> String {
    let p = fmt_vec(&pos.to_array());
    let r = format!("{},{},0", fmt_num(yaw_deg), fmt_num(pitch_deg));
    if exists {
        format!("set {name}.place.position={p} {name}.place.rotation={r}")
    } else {
        format!("add {name} place position={p} rotation={r}")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssetKind {
    Model,
    Image,
    Audio,
    Font,
    Other,
}

pub fn classify_asset(path: &str) -> AssetKind {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "glb" | "gltf" => AssetKind::Model,
        "png" | "jpg" | "jpeg" | "tga" | "hdr" => AssetKind::Image,
        "wav" | "ogg" => AssetKind::Audio,
        "ttf" | "otf" => AssetKind::Font,
        _ => AssetKind::Other,
    }
}
