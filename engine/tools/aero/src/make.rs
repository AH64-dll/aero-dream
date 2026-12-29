//! `make model` and `make image`: things that words can't build, made by Meshy with the person's own account. A program
//! of its own waits for them, so that nobody else has to, and puts them into the game's folder, where a running game
//! takes them at once.
use crate::agent::Agent;
use aero_codec::{parse_json, write_json, JsonValue};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

pub const HELP: &str = "make model NAME WORDS.. pay=yes [from=PICTURE] [triangles=8000] [high=1.2 | long=4.8] [turn=180] [bones=bird|fish|sitter] - \
a textured NAME.glb made by Meshy, from words or from a picture. make image NAME WORDS.. pay=yes [shape=1:1|16:9|9:16|4:3|3:4] [opaque=1] - NAME.png. \
Both return at once and the file comes into the running game by itself, after minutes. make: how far they are. \
They cost credits of the person's account, so ask them before you write pay=yes. The key is read from MESHY_API_KEY";

/// Never bigger than this, whatever the other side sends.
const MOST_BYTES: &str = "300000000";
/// A worker that said nothing for so long is gone.
const SILENT: Duration = Duration::from_secs(90);

fn object(fields: Vec<(&str, JsonValue)>) -> JsonValue {
    JsonValue::Object(fields.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn text(s: impl Into<String>) -> JsonValue {
    JsonValue::String(s.into())
}

/// One order, kept in the game's folder until it was asked about when done.
struct Job {
    name: String,
    task: String,
    /// What `import` gets to know.
    fit: String,
    state: String,
}

impl Job {
    fn file(game: &Path, name: &str) -> PathBuf {
        game.join(".aero/making").join(format!("{}.json", name.replace(['/', '\\'], "+")))
    }

    fn read(path: &Path) -> Option<Job> {
        let all = parse_json(&std::fs::read_to_string(path).ok()?, 8).ok()?;
        let get = |key: &str| all.get(key).and_then(JsonValue::as_str).map(String::from);
        Some(Job { name: get("name")?, task: get("task")?, fit: get("fit")?, state: get("state")? })
    }

    fn write(&self, game: &Path) -> Result<(), String> {
        let all = object(vec![("name", text(&*self.name)), ("task", text(&*self.task)), ("fit", text(&*self.fit)), ("state", text(&*self.state))]);
        let path = Job::file(game, &self.name);
        let part = path.with_extension("part");
        std::fs::write(&part, write_json(&all, false)).and_then(|()| std::fs::rename(&part, &path)).map_err(|e| format!("{}: {e}", path.display()))
    }

    fn is_over(&self) -> bool {
        self.state.starts_with("done") || self.state.starts_with("failed")
    }
}

/// Where Meshy is. Tests may put a program on this computer in its place, and nobody else, as the key goes there.
fn base() -> String {
    let own = std::env::var("AERO_MESHY_URL").ok().filter(|u| u.starts_with("http://127.0.0.1:"));
    own.unwrap_or_else(|| "https://api.meshy.ai".into())
}

fn key() -> Result<String, String> {
    let key = std::env::var("MESHY_API_KEY").unwrap_or_default();
    if key.is_empty() {
        return Err("no MESHY_API_KEY in the environment. The person has to set it: on Windows `setx MESHY_API_KEY ...`, on Linux a line in \
                    ~/.config/environment.d/meshy.conf. Then start the agent anew. Never ask for the key in a chat"
            .into());
    }
    if !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err("MESHY_API_KEY holds more than a key".into());
    }
    Ok(key)
}

/// Asks with curl, which both Windows and Linux have. All that is secret goes through its input: others can read the
/// words that a program was started with.
fn curl(lines: &[String]) -> Result<Vec<u8>, String> {
    let mut one = Command::new("curl")
        .args(["--silent", "--show-error", "--config", "-"])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|e| format!("curl is needed for this: {e}"))?;
    let mut all = lines.join("\n");
    all.push('\n');
    if let Some(mut to) = one.stdin.take() {
        to.write_all(all.as_bytes()).map_err(|e| e.to_string())?;
    }
    let done = one.wait_with_output().map_err(|e| e.to_string())?;
    if done.status.success() { Ok(done.stdout) } else { Err(String::from_utf8_lossy(&done.stderr).trim().to_string()) }
}

/// A line for curl's config. Addresses come from outside, so nothing in them may end the line.
fn line(what: &str, value: &str) -> Result<String, String> {
    if value.chars().any(|c| c.is_control() || c == '"' || c == '\\') {
        return Err(format!("odd letters in {what}"));
    }
    Ok(format!("{what} = \"{value}\""))
}

fn ask(path: &str, body: Option<&Path>) -> Result<JsonValue, String> {
    let mut lines = vec![line("url", &format!("{}{path}", base()))?, line("header", &format!("Authorization: Bearer {}", key()?))?, line("max-time", "120")?];
    if let Some(body) = body {
        lines.push(line("header", "Content-Type: application/json")?);
        lines.push(line("data-binary", &format!("@{}", crate::code::slashes(body)))?);
    }
    let said = curl(&lines)?;
    let said = parse_json(&String::from_utf8_lossy(&said), 32).map_err(|_| "Meshy's answer can't be read".to_string())?;
    if said.get("id").is_none() {
        let why = said.get("message").or_else(|| said.get("error").and_then(|e| e.get("message"))).and_then(JsonValue::as_str);
        return Err(format!("Meshy says: {}", why.unwrap_or("no")));
    }
    Ok(said)
}

/// `make ..` in a game.
pub fn make(agent: &mut Agent, game: &Path, words: &[&str]) -> Result<String, String> {
    let kind = match words.first() {
        None => return list(game),
        Some(kind @ (&"model" | &"image")) => *kind,
        Some(_) => return Err(HELP.into()),
    };
    let (mut plain, mut fit, mut from, mut triangles, mut shape, mut opaque, mut pays) = (Vec::new(), Vec::new(), None, 8000u32, "1:1", false, false);
    for word in &words[1..] {
        let word = word.trim_matches(['"', '\'']);
        match word.split_once('=') {
            Some(("pay", yes)) => pays = yes == "yes",
            Some(("from", file)) => from = Some(file.to_string()),
            Some(("triangles", n)) => triangles = n.parse().ok().filter(|n| (100..=300_000).contains(n)).ok_or("triangles=100 to 300000")?,
            Some(("shape", s)) if ["1:1", "16:9", "9:16", "4:3", "3:4"].contains(&s) => shape = s,
            Some(("opaque", s)) => opaque = s != "0",
            Some(("high" | "long" | "turn" | "bones", _)) => fit.push(word),
            Some(_) => return Err(format!("make doesn't know '{word}'. {HELP}")),
            None if !word.is_empty() => plain.push(word),
            None => {}
        }
    }
    let name = *plain.first().ok_or(HELP)?;
    let what = plain[1..].join(" ");
    let is_model = kind == "model";
    let file = if name.contains('.') { name.to_string() } else { format!("{name}{}", if is_model { ".glb" } else { ".png" }) };
    if !crate::agent::is_inside(&file) || is_model && !file.ends_with(".glb") || !is_model && !file.ends_with(".png") {
        return Err(format!("'{name}' can't be its name"));
    }
    if what.is_empty() && from.is_none() || what.chars().count() > 800 {
        return Err("say in up to 800 letters what it is".into());
    }
    if !pays {
        return Err(format!("this costs credits of the person's Meshy account ({}). Ask them, then write it again with pay=yes",
            if is_model { "about 30 for a textured model" } else { "about 4 for a picture" }));
    }
    key()?;
    let mut fields = Vec::new();
    let path = if is_model {
        // A clean net of so few triangles comes from another model than a very fine one.
        if triangles <= 30_000 {
            fields.extend([("ai_model", text("meshy-t3-preview")), ("topology", text("triangle"))]);
        } else {
            fields.extend([("ai_model", text("latest")), ("should_remesh", JsonValue::Bool(true))]);
        }
        fields.extend([
            ("target_polycount", JsonValue::Number(triangles as f64)),
            ("should_texture", JsonValue::Bool(true)),
            ("texture_model", text("meshy-7")),
            ("enable_pbr", JsonValue::Bool(true)),
            ("target_formats", JsonValue::Array(vec![text("glb")])),
        ]);
        match from {
            None => {
                fields.push(("prompt", text(what)));
                "/openapi/v2/text-to-3d"
            }
            Some(picture) => {
                fields.push(("image_url", text(as_words(game, &picture)?)));
                if !what.is_empty() {
                    fields.push(("texture_prompt", text(what)));
                }
                "/openapi/v2/image-to-3d"
            }
        }
    } else {
        fields.extend([("prompt", text(what)), ("ai_model", text("nano-banana-2-1")), ("aspect_ratio", text(shape))]);
        fields.push(("background", text(if opaque { "opaque" } else { "transparent" })));
        "/openapi/v2/text-to-image"
    };
    let place = Job::file(game, &file);
    std::fs::create_dir_all(place.parent().unwrap_or(game)).map_err(|e| e.to_string())?;
    if Job::read(&place).is_some_and(|old| !old.is_over()) {
        return Err(format!("{file} is being made already. make: how far it is"));
    }
    let body = place.with_extension("ask");
    std::fs::write(&body, write_json(&object(fields), false)).map_err(|e| e.to_string())?;
    let said = ask(path, Some(&body));
    let _ = std::fs::remove_file(&body);
    let said = said?;
    let task = said.get("id").and_then(JsonValue::as_str).unwrap_or("").to_string();
    if task.is_empty() || !task.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err("Meshy gave no number for it".into());
    }
    Job { name: file.clone(), task, fit: fit.join(" "), state: "waiting".into() }.write(game)?;
    start(game, &file)?;
    let costs = said.get("consumed_credits").and_then(JsonValue::as_f64).map_or(String::new(), |c| format!(" for {c:.0} credits"));
    let _ = agent;
    Ok(format!("{file} is being made{costs}. Go on with something else: it comes into the game by itself. make: how far it is"))
}

/// A picture as the text that Meshy takes.
fn as_words(game: &Path, picture: &str) -> Result<String, String> {
    let inside = game.join(picture);
    let path = if inside.is_file() { inside } else { PathBuf::from(picture) };
    let bytes = std::fs::read(&path).map_err(|e| format!("{picture}: {e}"))?;
    let kind = kind_of(&bytes).ok_or(format!("{picture} is neither PNG nor JPEG"))?;
    if bytes.len() > 20_000_000 {
        return Err(format!("{picture} has more than 20 MB"));
    }
    Ok(format!("data:image/{kind};base64,{}", crate::mcp::base64(&bytes)))
}

fn kind_of(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG") {
        Some("png")
    } else if bytes.starts_with(&[0xff, 0xd8]) {
        Some("jpeg")
    } else {
        None
    }
}

/// Another program that waits, without a window, and lives on when this one ends.
fn start(game: &Path, name: &str) -> Result<(), String> {
    let mut one = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
    one.arg("making").arg(game).arg(name).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        one.creation_flags(0x0800_0000 | 0x0000_0200); // no window, a group of its own
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        one.process_group(0);
    }
    one.spawn().map(|_| ()).map_err(|e| e.to_string())
}

fn list(game: &Path) -> Result<String, String> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(game.join(".aero/making")).into_iter().flatten().flatten() {
        let path = entry.path();
        let Some(job) = Job::read(&path).filter(|_| path.extension().is_some_and(|e| e == "json")) else { continue };
        out.push(format!("{}: {}", job.name, job.state));
        if job.is_over() {
            // Said once.
            let _ = std::fs::remove_file(&path);
            continue;
        }
        let age = entry.metadata().and_then(|m| m.modified()).ok().and_then(|t| SystemTime::now().duration_since(t).ok());
        if age.is_some_and(|a| a > SILENT) {
            start(game, &job.name)?;
        }
    }
    out.sort();
    Ok(if out.is_empty() { "nothing is being made".into() } else { out.join("\n") })
}

/// `aero making GAME NAME`: waits for one, and brings it.
pub fn wait(game: PathBuf, name: &str) -> Result<(), String> {
    let mut job = Job::read(&Job::file(&game, name)).ok_or("no such order")?;
    // An hour at most. Asking again with `make` goes on from there.
    for turn in 0..720 {
        match step(&game, &mut job) {
            Ok(true) => return job.write(&game),
            Ok(false) => job.write(&game)?,
            // The net may be away for a while.
            Err(why) if turn < 700 && !why.starts_with("failed") => job.write(&game)?,
            Err(why) => {
                job.state = if why.starts_with("failed") { why } else { format!("failed: {why}") };
                return job.write(&game);
            }
        }
        let quick = base().starts_with("http://127");
        std::thread::sleep(Duration::from_millis(if quick { 100 } else { 5000 }));
    }
    Ok(())
}

/// Whether it is there.
fn step(game: &Path, job: &mut Job) -> Result<bool, String> {
    let said = ask(&format!("/openapi/v2/tasks/{}", job.task), None)?;
    let state = said.get("status").and_then(JsonValue::as_str).unwrap_or("");
    match state {
        "SUCCEEDED" => {}
        "FAILED" | "CANCELED" => {
            let why = said.get("task_error").and_then(|e| e.get("message")).and_then(JsonValue::as_str).unwrap_or("Meshy could not make it");
            return Err(format!("failed: {why}"));
        }
        _ => {
            job.state = format!("{:.0}%", said.get("progress").and_then(JsonValue::as_f64).unwrap_or(0.0));
            return Ok(false);
        }
    }
    let output = said.get("output").ok_or("failed: nothing came")?;
    let model = output.get("model_urls").and_then(|m| m.get("glb"));
    let from = model.or_else(|| output.get("image_urls").and_then(JsonValue::as_array).and_then(|a| a.first()));
    let from = from.and_then(JsonValue::as_str).ok_or("failed: nothing came")?;
    let is_test = base().starts_with("http://127") && from.starts_with("http://127.0.0.1:");
    if !from.starts_with("https://") && !is_test {
        return Err("failed: it is at an odd address".into());
    }
    let to = Job::file(game, &job.name).with_extension("came");
    let mut lines = vec![line("url", from)?, line("output", &crate::code::slashes(&to))?, line("max-time", "600")?, line("max-filesize", MOST_BYTES)?];
    lines.extend(["fail".into(), "location".into(), line("proto", if is_test { "=http" } else { "=https" })?]);
    curl(&lines)?;
    let bytes = std::fs::read(&to).map_err(|e| e.to_string())?;
    if let Some(name) = job.name.strip_suffix(".png").map(String::from) {
        let kind = kind_of(&bytes).ok_or("failed: what came is no picture")?;
        if kind == "jpeg" {
            job.name = format!("{name}.jpg");
            let _ = std::fs::remove_file(Job::file(game, &format!("{name}.png")));
        }
    } else if !bytes.starts_with(b"glTF") {
        return Err("failed: what came is no model".into());
    }
    let mut agent = Agent { game: Some(game.into()), who: "make".into(), opened: None };
    let from = to.to_string_lossy().to_string();
    let mut words = vec![from.as_str(), job.name.as_str()];
    words.extend(job.fit.split_whitespace());
    let said = agent.own("import", &words).map_err(|why| format!("failed: {why}"));
    let _ = std::fs::remove_file(&to);
    job.state = format!("done, {}", said?);
    Ok(true)
}
