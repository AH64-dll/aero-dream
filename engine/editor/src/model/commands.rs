//! Turns editor actions into `aero-live` command strings.

use crate::model::math::Vec3;
use crate::model::parse::{ComponentSchema, EntityData, fmt_vec};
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
        AssetKind::Prefab => format!("add {name}+ place position={p} group file={path_q}"),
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

pub fn cmd_pack_group(file: &str, entities: &[String]) -> String {
    let fname = file.trim();
    let fname = if fname.ends_with(".aero") { fname.to_string() } else { format!("{fname}.aero") };
    format!("pack {} {}", quote_if_needed(&fname), entities.join(" "))
}

pub fn cmd_paste_entities(items: &[EntityData], offset: Vec3) -> Vec<String> {
    let mut cmds = Vec::new();
    for ent in items {
        let base = safe_entity_name(&ent.name);
        let mut parts = vec![format!("add {base}+")];
        for (comp, fields) in &ent.components {
            parts.push(comp.clone());
            for (k, v) in fields {
                if comp == "place" && k == "position" {
                    let pv = crate::model::parse::parse_vec3(v, [0.0; 3]);
                    let np = Vec3::new(pv[0] + offset.x, pv[1] + offset.y, pv[2] + offset.z);
                    parts.push(format!("position={}", fmt_vec(&np.to_array())));
                } else {
                    parts.push(format!("{k}={}", quote_if_needed(v)));
                }
            }
        }
        cmds.push(parts.join(" "));
    }
    cmds
}

/// Copies an external dropped file into `<game_folder>/assets/<filename>` (deduping if needed).
/// Returns the relative path inside `game_folder`.
pub fn import_dropped_file(src: &std::path::Path, game_folder: &str) -> Result<String, String> {
    if game_folder.is_empty() {
        return Err("no game folder open".into());
    }
    let root = std::path::Path::new(game_folder);
    let root_canon = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let src_canon = std::fs::canonicalize(src).unwrap_or_else(|_| src.to_path_buf());
    if let Ok(rel) = src_canon.strip_prefix(&root_canon) {
        return Ok(rel.to_string_lossy().replace('\\', "/"));
    }
    let fname = src.file_name().and_then(|n| n.to_str()).ok_or("invalid file name")?;
    let assets_dir = root.join("assets");
    std::fs::create_dir_all(&assets_dir).map_err(|e| format!("create assets/: {e}"))?;
    let mut target = assets_dir.join(fname);
    if target.exists() {
        let stem = src.file_stem().and_then(|n| n.to_str()).unwrap_or("asset");
        let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("");
        for n in 2..=99 {
            let cand = if ext.is_empty() {
                assets_dir.join(format!("{stem}-{n}"))
            } else {
                assets_dir.join(format!("{stem}-{n}.{ext}"))
            };
            if !cand.exists() {
                target = cand;
                break;
            }
        }
    }
    std::fs::copy(src, &target).map_err(|e| format!("copy failed: {e}"))?;
    let rel = target.strip_prefix(root).unwrap_or(&target);
    Ok(rel.to_string_lossy().replace('\\', "/"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssetKind {
    Model,
    Image,
    Audio,
    Font,
    Prefab,
    Other,
}

pub fn classify_asset(path: &str) -> AssetKind {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "glb" | "gltf" | "obj" | "shape" => AssetKind::Model,
        "png" | "jpg" | "jpeg" | "tga" | "hdr" => AssetKind::Image,
        "wav" | "ogg" => AssetKind::Audio,
        "ttf" | "otf" => AssetKind::Font,
        "aero" => AssetKind::Prefab,
        _ => AssetKind::Other,
    }
}
