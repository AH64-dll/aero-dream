//! The Model Context Protocol on stdin and stdout: one tool that reaches the whole engine.
use crate::agent::Agent;
use aero_codec::{parse_json, write_json, JsonValue};
use std::io::{BufRead, Write};

/// Read by every agent in every session, so each word has to earn its place.
const ABOUT: &str = "\
Builds and plays games in the Aero engine while they run. `do` holds commands, separated by ; or newlines.
Begin: new FOLDER, open [FOLDER]. It opens no window, and you need none: the window is for the person, and only they ask for it.
Several agents share one running game. Always give who. Your own screen: screen at=crate, screen behind=player, screen turn=30, then shot and look show it, and nobody else notices. To step, restart, play or test without the others: open own, and close when done.
World: ls, set crate*.model.tint=1,0,0,1, add lamp place position=0,3,0 light power=200, del, copy, undo, try 2s { EDITS }.
Use schema COMPONENT for machine-readable fields, schema entity NAME for spelling. Render named shots with review --list, review VIEW or review VIEW --json. Use review VIEW --repeat=3 --json for full-resolution error maps. The project stores views.json. Use survey X,Z ... for terrain or survey --rays=TOP,BOTTOM X,Z ... for collision support. Use environment to plan geometry in environment.json and environment --apply to publish.\n\
Look: look [CAMERA] in words, shot [WIDTH] [names] as a picture. Play as a person: play forward 2s, look left 30, jump, until see door.
Code: edit FOLDER/code/lib.rs with your own tools, then: code. Files: import FILE. Keep the world: keep.
Details only when needed: help, help code, help COMMAND, help COMPONENT.
as=player sees and does only what a player can: use it to judge the game honestly.";

fn text(s: impl Into<String>) -> JsonValue {
    JsonValue::String(s.into())
}

fn object(fields: Vec<(&str, JsonValue)>) -> JsonValue {
    JsonValue::Object(fields.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn tool() -> JsonValue {
    let property = |about: &str| object(vec![("type", text("string")), ("description", text(about))]);
    let role = object(vec![("type", text("string")), ("enum", JsonValue::Array(vec![text("builder"), text("player")]))]);
    let properties = object(vec![
        ("do", property("commands")),
        ("as", role),
        ("who", property("your name, such as modeler, always the same: your screen, your own copy, claims and undo belong to it")),
        ("game", property("folder of the game, if it isn't the last one")),
    ]);
    let schema = object(vec![("type", text("object")), ("properties", properties), ("required", JsonValue::Array(vec![text("do")]))]);
    object(vec![("name", text("aero")), ("description", text(ABOUT)), ("inputSchema", schema)])
}

pub fn serve(agent: &mut Agent) -> Result<(), String> {
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match parse_json(&line, 64) {
            Err(why) => Some(failure(JsonValue::Null, -32700.0, &format!("{why:?}"))),
            Ok(message) => answer(agent, &message),
        };
        if let Some(reply) = reply {
            writeln!(out, "{}", write_json(&reply, false)).and_then(|_| out.flush()).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn failure(id: JsonValue, code: f64, why: &str) -> JsonValue {
    let error = object(vec![("code", JsonValue::Number(code)), ("message", text(why))]);
    object(vec![("jsonrpc", text("2.0")), ("id", id), ("error", error)])
}

/// `None` for messages that want no answer.
fn answer(agent: &mut Agent, message: &JsonValue) -> Option<JsonValue> {
    let id = message.get("id")?.clone();
    let method = message.get("method").and_then(JsonValue::as_str).unwrap_or("");
    let empty = JsonValue::Null;
    let params = message.get("params").unwrap_or(&empty);
    let result = match method {
        "initialize" => {
            let version = params.get("protocolVersion").and_then(JsonValue::as_str).unwrap_or("2025-06-18");
            let own = object(vec![("name", text("aero")), ("version", text(env!("CARGO_PKG_VERSION")))]);
            let can = object(vec![("tools", object(vec![]))]);
            object(vec![("protocolVersion", text(version)), ("capabilities", can), ("serverInfo", own)])
        }
        "ping" => object(vec![]),
        "tools/list" => object(vec![("tools", JsonValue::Array(vec![tool()]))]),
        "tools/call" => call(agent, params.get("arguments").unwrap_or(&empty)),
        _ => return Some(failure(id, -32601.0, &format!("no method {method}"))),
    };
    Some(object(vec![("jsonrpc", text("2.0")), ("id", id), ("result", result)]))
}

fn call(agent: &mut Agent, arguments: &JsonValue) -> JsonValue {
    let get = |key: &str| arguments.get(key).and_then(JsonValue::as_str);
    if let Some(folder) = get("game") {
        agent.game = crate::code::whole(folder).ok().or(agent.game.take());
    }
    if let Some(who) = get("who").filter(|w| crate::agent::is_name(w)) {
        agent.who = who.into();
    }
    let role = if get("as") == Some("player") { "player" } else { "builder" };
    let said = |s: String| object(vec![("type", text("text")), ("text", text(s))]);
    match agent.run(role, get("do").unwrap_or("help")) {
        Err(why) => object(vec![("content", JsonValue::Array(vec![said(why)])), ("isError", JsonValue::Bool(true))]),
        Ok(done) => {
            let mut content = Vec::new();
            for path in &done.pictures {
                if let Ok(bytes) = std::fs::read(path) {
                    content.push(object(vec![("type", text("image")), ("data", text(base64(&bytes))), ("mimeType", text("image/png"))]));
                }
            }
            // The agent has the picture itself, so its path is only noise.
            let is_path = |l: &&str| !l.contains("/.aero/shot-") || content.is_empty();
            let words = done.text.lines().filter(is_path).collect::<Vec<_>>().join("\n");
            if !words.is_empty() || content.is_empty() {
                content.insert(0, said(if words.is_empty() { "done".into() } else { words }));
            }
            object(vec![("content", JsonValue::Array(content))])
        }
    }
}

pub(crate) fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let n = (three[0] as u32) << 16 | (*three.get(1).unwrap_or(&0) as u32) << 8 | *three.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= three.len() { LETTERS[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speaks_the_protocol() {
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
        let mut agent = Agent { game: None, who: "test".into(), opened: None };
        let mut ask = |line: &str| answer(&mut agent, &parse_json(line, 64).unwrap()).map(|a| write_json(&a, false));
        assert!(ask(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none());
        let hello = ask(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#).unwrap();
        assert!(hello.contains(r#""id":1"#) && hello.contains("2025-06-18"), "{hello}");
        assert!(ask(r#"{"id":2,"method":"tools/list"}"#).unwrap().contains("inputSchema"));
        let lost = ask(r#"{"id":3,"method":"tools/call","params":{"name":"aero","arguments":{"do":"ls"}}}"#).unwrap();
        assert!(lost.contains("isError") && lost.contains("open FOLDER"), "{lost}");
        assert!(ask(r#"{"id":"x","method":"nothing"}"#).unwrap().contains("-32601"));
    }
}
