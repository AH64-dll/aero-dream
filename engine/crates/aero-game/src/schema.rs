//! Discover what a project actually registered, including its own component types.
use crate::{Game, Result};
use aero_codec::{write_json, JsonValue as J};
use aero_live::Engine;

fn text(v: impl Into<String>) -> J {
    J::String(v.into())
}
fn obj(fields: Vec<(&str, J)>) -> J {
    J::Object(fields.into_iter().map(|(k, v)| (k.into(), v)).collect())
}
fn unit(component: &str, field: &str) -> J {
    match (component, field) {
        ("place", "position") | ("light", "reach") | ("water", "half") => text("m"),
        ("place", "rotation") => text("deg (yaw,pitch,roll)"),
        ("camera", "angle") => text("rad"),
        ("sky", "hour") => text("h"),
        _ => J::Null,
    }
}
pub fn describe(game: &Game, args: &[String]) -> Result<String> {
    let w = &game.world;
    let result = match args.first().map(String::as_str) {
        None => {
            let commands =
                aero_live::VERBS
                    .iter()
                    .map(|(name, usage, help)| obj(vec![("name", text(*name)), ("usage", text(*usage)), ("help", text(*help))]))
                    .chain(game.commands().into_iter().map(|(name, player, usage)| {
                        obj(vec![("name", text(name)), ("usage", text(usage)), ("player", J::Bool(player))])
                    }))
                    .collect();
            let types = w.tables().iter().map(|t| text(&t.schema().name)).collect();
            obj(vec![
                ("commands", J::Array(commands)),
                ("components", J::Array(types)),
                ("ticks_per_second", J::Number(crate::game::TICKS_PER_SECOND as f64)),
                ("entities", J::Number(w.count() as f64)),
            ])
        }
        Some("entities") => {
            let prefix = args.get(1).map(|s| s.to_lowercase()).unwrap_or_default();
            J::Array(
                w.names()
                    .keys()
                    .filter(|n| n.to_lowercase().starts_with(&prefix))
                    .map(text)
                    .collect(),
            )
        }
        Some("entity") => {
            let name = args.get(1).ok_or("schema entity NAME")?;
            let id = w
                .lookup(name)
                .or_else(|| w.names().iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, id)| *id))
                .ok_or_else(|| format!("no entity {name:?}. Use schema entities [PREFIX]"))?;
            let types = w
                .tables()
                .iter()
                .filter(|t| t.row_of(id.index).is_some())
                .map(|t| text(&t.schema().name))
                .collect();
            obj(vec![
                ("name", text(w.name(id))),
                ("index", J::Number(id.index as f64)),
                ("components", J::Array(types)),
            ])
        }
        Some(name) => {
            let schema = w.table(name)?.schema();
            let fields = schema
                .fields
                .iter()
                .map(|f| {
                    let limits = f
                        .range
                        .map_or(J::Null, |(lo, hi)| J::Array(vec![J::Number(lo as f64), J::Number(hi as f64)]));
                    obj(vec![
                        ("name", text(&f.name)),
                        ("type", text(f.kind.name())),
                        ("default", text(f.default.show(&w.texts, &|_| "none".into()))),
                        ("range", limits),
                        ("unit", unit(name, &f.name)),
                        ("help", text(&f.help)),
                    ])
                })
                .collect();
            obj(vec![
                ("name", text(&schema.name)),
                ("help", text(&schema.help)),
                ("fields", J::Array(fields)),
            ])
        }
    };
    Ok(write_json(&result, false))
}
