//! Check an edit sequence against a private project instance, with no rendering or persistence.
use crate::session::Session;
use aero_codec::{parse_json, write_json, JsonValue as J};
use std::path::Path;
fn strval(x: impl Into<String>) -> J {
    J::String(x.into())
}
fn obj(fields: Vec<(&str, J)>) -> J {
    J::Object(fields.into_iter().map(|(k, v)| (k.into(), v)).collect())
}

fn check(s: &Session, line: &str) -> Result<String, String> {
    let words = aero_live::words(line);
    let verb = words.first().map(String::as_str).unwrap_or("");
    match verb {
        "remove"|"drop"|"delete"|"destroy"|"despawn"|"rm"=>return Err(format!("use del NAME to delete an entity or del NAME.COMPONENT to remove a component (received {verb})")),
        "shot"|"film"|"strip"=>return s.ask(&format!("check-shot {line}")),
        "schema"|"help"|"add"|"copy"|"build"|"rename"|"set"|"get"|"ls"|"near"|"find"|"del"|"step"|"restart"|"ray"|"wheels"|"expect"|"undo"=>{},
        _=>return Err(format!("'{verb}' is outside edit preflight. Use schema for available live commands. Open, save, keep, import and close are unnecessary here")),
    }
    if matches!(verb, "set" | "get" | "del" | "copy" | "rename") {
        if let Some(id) = words
            .get(1)
            .and_then(|w| w.split('.').next())
            .filter(|n| n.chars().any(|c| c.is_ascii_uppercase()))
        {
            let reply = s.ask(&format!("schema entity {id}"));
            if let Ok(reply) = reply {
                if let Ok(json) = parse_json(&reply, 16) {
                    if let Some(name) = json.get("name").and_then(J::as_str).filter(|n| *n != id) {
                        return Err(format!("entity {id:?} is named {name:?}. Use its exact name"));
                    }
                }
            }
        }
    }
    let reply = s.ask(line)?;
    if reply.lines().any(|line| line.starts_with("BUT ")) {
        return Err(reply);
    }
    Ok(reply)
}

fn batch(commands: &[String], mut run: impl FnMut(&str) -> Result<String, String>) -> Result<String, String> {
    let mut rows = Vec::new();
    let mut failed = None;
    for (i, command) in commands.iter().enumerate() {
        let (status, detail) = if failed.is_some() {
            ("skipped", J::Null)
        } else {
            match run(command) {
                Ok(msg) => (
                    if matches!(command.split_whitespace().next(), Some("shot" | "film" | "strip")) {
                        "validated"
                    } else {
                        "completed"
                    },
                    strval(msg),
                ),
                Err(msg) => {
                    failed = Some(i + 1);
                    ("failed", strval(msg))
                }
            }
        };
        rows.push(obj(vec![
            ("index", J::Number((i + 1) as f64)),
            ("command", strval(command)),
            ("status", strval(status)),
            ("detail", detail),
        ]));
    }
    let report = write_json(
        &obj(vec![
            ("ok", J::Bool(failed.is_none())),
            ("persisted", J::Bool(false)),
            ("failed_index", failed.map_or(J::Null, |n| J::Number(n as f64))),
            ("steps", J::Array(rows)),
        ]),
        false,
    );
    if failed.is_some() {
        Err(report)
    } else {
        Ok(report)
    }
}
pub fn run(game: &Path, script: &str) -> Result<String, String> {
    let commands = aero_live::commands(script);
    if commands.is_empty() {
        return Err("preflight GAME -- 'set sun.light.power=40; shot 720x720'".into());
    }
    let s = Session::start(game, None, true, false)?;
    let answer = batch(&commands, |cmd| check(&s, cmd));
    s.finish(answer)
}
#[cfg(test)]
mod tests {
    #[test]
    fn skip_everything_after_an_error() {
        let mut count = 0;
        let report = super::batch(&["ok".into(), "bad".into(), "skip".into()], |s| {
            count += 1;
            if s == "bad" {
                Err("no".into())
            } else {
                Ok("yes".into())
            }
        })
        .unwrap_err();
        assert_eq!(count, 2);
        assert!(report.contains("\"failed_index\":2") && report.contains("completed") && report.contains("skipped"));
    }
}
