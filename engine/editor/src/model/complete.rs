//! Command-line completion and history navigation.

use crate::model::parse::{ComponentSchema, EntityData};
use std::collections::BTreeMap;

/// Returns up to 8 candidate completions replacing the last whitespace token in `input`.
pub fn completions(
    input: &str,
    verbs: &[String],
    entities: &[EntityData],
    schemas: &BTreeMap<String, ComponentSchema>,
) -> Vec<String> {
    let trailing_ws = input.ends_with(char::is_whitespace);
    let parts: Vec<&str> = input.split_whitespace().collect();
    if parts.is_empty() || (parts.len() == 1 && !trailing_ws) {
        let prefix = parts.first().copied().unwrap_or("").to_ascii_lowercase();
        let mut out: Vec<String> = verbs
            .iter()
            .filter(|v| v.starts_with(&prefix))
            .cloned()
            .collect();
        out.sort();
        out.truncate(8);
        return out;
    }
    let verb = parts[0];
    let token = if trailing_ws { "" } else { parts.last().copied().unwrap_or("") };
    let mut out = Vec::new();
    match verb {
        "pace" if parts.len() <= 2 => {
            for opt in ["step", "slow", "real", "0.5", "2.0"] {
                if opt.starts_with(token) { out.push(opt.to_string()); }
            }
        }
        "help" => {
            for v in verbs {
                if v.starts_with(token) { out.push(v.clone()); }
            }
            for c in schemas.keys() {
                if c.starts_with(token) { out.push(c.clone()); }
            }
        }
        "set" | "get" | "ls" | "del" | "add" | "copy" | "rename" | "near" => {
            complete_address(token, verb, entities, schemas, &mut out);
        }
        _ => {}
    }
    out.sort();
    out.dedup();
    out.truncate(8);
    out
}

fn complete_address(
    token: &str,
    verb: &str,
    entities: &[EntityData],
    schemas: &BTreeMap<String, ComponentSchema>,
    out: &mut Vec<String>,
) {
    let segs: Vec<&str> = token.split('.').collect();
    match segs.as_slice() {
        [ent_prefix] => {
            let low = ent_prefix.to_ascii_lowercase();
            for e in entities {
                if e.name.to_ascii_lowercase().starts_with(&low) {
                    out.push(e.name.clone());
                }
            }
            if matches!(verb, "ls" | "add") {
                for c in schemas.keys() {
                    if c.starts_with(&low) { out.push(c.clone()); }
                }
            }
        }
        [ent, comp_prefix] => {
            if let Some(e) = entities.iter().find(|e| e.name == *ent) {
                for c in e.components.keys() {
                    if c.starts_with(comp_prefix) { out.push(format!("{ent}.{c}")); }
                }
            } else {
                for c in schemas.keys() {
                    if c.starts_with(comp_prefix) { out.push(format!("{ent}.{c}")); }
                }
            }
        }
        [ent, comp, field_prefix] => {
            if let Some(schema) = schemas.get(*comp) {
                let fp = field_prefix.split('=').next().unwrap_or("");
                for f in &schema.fields {
                    if f.name.starts_with(fp) {
                        out.push(format!("{ent}.{comp}.{}=", f.name));
                    }
                }
            }
        }
        _ => {}
    }
}

/// Replaces the last whitespace-delimited token of `input` with `choice`.
pub fn apply_completion(input: &str, choice: &str) -> String {
    if input.ends_with(char::is_whitespace) || input.is_empty() {
        return format!("{input}{choice}");
    }
    match input.rfind(char::is_whitespace) {
        Some(i) => format!("{}{choice}", &input[..=i]),
        None => choice.to_string(),
    }
}
