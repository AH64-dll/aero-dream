//! Reproducible views for people and automation. All validation precedes the GPU launch.
use crate::{code, session::Session};
use aero_codec::{parse_json, write_json, JsonValue as J};
use std::{fs, path::Path, time::Instant};

fn strval(s: impl Into<String>) -> J {
    J::String(s.into())
}
fn num(n: u128) -> J {
    J::Number(n as f64)
}
fn obj(fields: Vec<(&str, J)>) -> J {
    J::Object(fields.into_iter().map(|(k, v)| (k.into(), v)).collect())
}
fn quoted(v: &J) -> String {
    write_json(v, false)
}
fn text<'a>(v: &'a J, key: &str) -> &'a str {
    v.get(key).and_then(J::as_str).unwrap_or("")
}

struct View {
    name: String,
    camera: String,
    size: String,
    tick: usize,
    settle: usize,
    edits: Vec<String>,
}
#[derive(Default)]
struct Options {
    names: Vec<String>,
    json: bool,
    list: bool,
    size: Option<String>,
    fallback: bool,
    edits: Vec<String>,
    gpu: Option<String>,
    repeat: Option<usize>,
    max_mae: Option<f64>,
    max_peak: Option<u8>,
    parts: Vec<String>,
    asks: Vec<String>,
}
/// A place in a picture: two numbers from 0 to 1, or a pixel.
fn spot(s: &str) -> Result<String, String> {
    let valid = |n: &str| n.parse::<f32>().is_ok_and(|n| (0.0..=1.0).contains(&n) || n.fract() == 0.0 && (0.0..3840.0).contains(&n));
    if !s.split_once(',').is_some_and(|(x, y)| valid(x) && valid(y)) {
        return Err(format!("{s:?} is no place in a picture. Write a pixel such as 420,310, or parts from 0,0 at the top left to 1,1"));
    }
    Ok(s.into())
}
pub(crate) fn size(s: &str) -> Result<String, String> {
    let valid = |n: &str| n.bytes().all(|b| b.is_ascii_digit()) && n.parse::<u32>().is_ok_and(|n| (64..=3840).contains(&n));
    if !s.split_once('x').is_some_and(|(w, h)| valid(w) && valid(h)) {
        return Err(format!(
            "invalid size {s:?}. Use WIDTHxHEIGHT, each dimension 64 through 3840 pixels"
        ));
    }
    Ok(s.into())
}
fn ident(s: &str) -> bool {
    s.len() <= 64
        && s.starts_with(|c: char| c.is_ascii_alphabetic())
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
fn assignment(s: &str) -> Result<String, String> {
    let key = s.split_once('=').map(|(k, _)| k).unwrap_or("");
    if !key.contains('.')
        || key
            .split('.')
            .any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
        || s.contains([';', '\n', '\r', '\0', '#', '"', '\'', '\\'])
        || s.contains(char::is_whitespace)
        || s.ends_with('=')
    {
        return Err(format!(
            "expected entity.component.field=value, for example eye.tour.detail=1. Got {s:?}"
        ));
    }
    Ok(s.into())
}
impl Options {
    fn read(words: &[&str]) -> Result<Self, String> {
        let mut o = Self::default();
        for &w in words {
            match w {
                "--json" => o.json=true,
                "--list" => o.list=true,
                "--fallback" => o.fallback=true,
                _ if w.starts_with("--repeat=") => o.repeat=Some(w[9..].parse::<usize>().ok().filter(|n|(2..=32).contains(n)).ok_or("repeat needs 2 to 32 captures")?),
                _ if w.starts_with("--max-mae=") => o.max_mae=Some(w[10..].parse::<f64>().ok().filter(|n|(0.0..=255.0).contains(n)).ok_or("max-mae needs a number from 0 to 255")?),
                _ if w.starts_with("--max-peak=") => o.max_peak=Some(w[11..].parse::<u8>().map_err(|_|"max-peak needs an integer from 0 to 255")?),
                _ if w.starts_with("--size=") => o.size=Some(size(&w[7..])?),
                _ if w.starts_with("--set=") => o.edits.push(assignment(&w[6..])?),
                _ if w.starts_with("--part=") => for part in w[7..].split(',') {
                    if !ident(part) || o.parts.iter().any(|p| p == part) { return Err(format!("{part:?} is no part of a picture, or comes twice. aero do GAME -- \"help shot\" lists them")); }
                    o.parts.push(part.into());
                },
                _ if w.starts_with("--explain=") => o.asks.push(spot(&w[10..])?),
                _ if w.starts_with("--gpu=") && w.len()>6 => o.gpu=Some(w[6..].into()),
                _ if ident(w) => o.names.push(w.into()),
                _ => return Err(format!("unknown review option {w:?}. Try review --list, --size=720x720, --gpu=fast, --fallback, --set=entity.component.field=value, --part=sun,lamps, --explain=0.5,0.5 or --json")),
            }
        }
        if o.repeat.is_none() && (o.max_mae.is_some() || o.max_peak.is_some()) {
            return Err("supply --repeat=3 to measure error limits".into());
        }
        if o.list && o.repeat.is_some(){return Err("--list cannot measure repeated captures".into());}
        Ok(o)
    }
}
fn parse_views(data: &str, o: &Options) -> Result<Vec<View>, String> {
    let v = parse_json(data.trim_start_matches('\u{feff}'), 32).map_err(|e| e.to_string())?;
    let views = v.as_array().filter(|a| !a.is_empty()).ok_or("expected a nonempty list of views")?;
    let mut all: Vec<View> = Vec::new();
    for (i, raw) in views.iter().enumerate() {
        let fields = raw.as_object().ok_or_else(|| format!("view {} must be an object", i + 1))?;
        for (j, (k, _)) in fields.iter().enumerate() {
            if !matches!(k.as_str(), "name" | "camera" | "size" | "tick" | "settle" | "set") || fields[..j].iter().any(|(t, _)| t == k)
            {
                return Err(format!("view {} has unknown or duplicate key {k:?}", i + 1));
            }
        }
        let name = text(raw, "name");
        if !ident(name) || all.iter().any(|v| v.name.eq_ignore_ascii_case(name)) {
            return Err(format!(
                "view {} needs a unique name starting with a letter, using ASCII letters, numbers, - and _ (up to 64)",
                i + 1
            ));
        }
        let camera = text(raw, "camera");
        if raw.get("camera").is_some() && (!ident(camera) || camera == "names") {
            return Err(format!("{name}: invalid camera ID"));
        }
        let dims = match raw.get("size") {
            Some(v) => size(v.as_str().ok_or("size must be a string")?)?,
            None => "720x720".into(),
        };
        let tick = |key: &str, default: usize| {
            raw.get(key).map_or(Ok(default), |v| {
                v.as_usize()
                    .filter(|&t| t <= 216000)
                    .ok_or_else(|| format!("{name}: {key} must be 0 through 216000 ticks at 60 Hz"))
            })
        };
        let mut edits = Vec::new();
        if let Some(e) = raw.get("set") {
            for a in e.as_array().ok_or("set must be an array of assignments")? {
                edits.push(assignment(a.as_str().ok_or("expected a string in set")?)?);
            }
        }
        edits.extend_from_slice(&o.edits);
        all.push(View {
            name: name.into(),
            camera: camera.into(),
            size: o.size.clone().unwrap_or(dims),
            tick: tick("tick", 1)?,
            settle: tick("settle", usize::from(!edits.is_empty()))?,
            edits,
        });
    }
    for n in &o.names {
        if !all.iter().any(|v| v.name == *n) {
            return Err(format!(
                "unknown view {n:?}. Available: {}",
                all.iter().map(|v| v.name.as_str()).collect::<Vec<_>>().join(", ")
            ));
        }
    }
    all.retain(|v| o.names.is_empty() || o.names.contains(&v.name));
    Ok(all)
}
impl View {
    fn setup(&self) -> String {
        let mut c = String::from("pace step; restart fresh");
        if self.tick > 0 {
            c += &format!("; step {}t", self.tick);
        }
        for e in &self.edits {
            c += &format!("; set {e}");
        }
        if self.settle > 0 {
            c += &format!("; step {}t", self.settle);
        }
        c
    }
    fn plan(&self) -> J {
        obj(vec![
            ("name", strval(&self.name)),
            ("camera", strval(&self.camera)),
            ("size", strval(&self.size)),
            ("tick", num(self.tick as u128)),
            ("settle", num(self.settle as u128)),
            ("set", J::Array(self.edits.iter().map(strval).collect())),
        ])
    }
    /// Parts of the same moment, and what is known about places in it, added to what `render` gave.
    fn look_closer(&self, s: &Session, row: &mut J, o: &Options, prefix: &str) -> Result<(), String> {
        let J::Object(fields) = row else { return Ok(()) };
        let mut parts = Vec::new();
        for part in &o.parts {
            let answer = s.ask(&format!("shot {} {} part={part} json=true", self.camera, self.size))?;
            let made = parse_json(answer.trim(), 16).map_err(|e| format!("invalid shot response {e}: {answer}"))?;
            let dest = s.state.join(format!("{prefix}view-{}-{part}.png", self.name));
            fs::rename(text(&made, "path"), &dest).map_err(|e| format!("saving {}: {e}", dest.display()))?;
            parts.push(obj(vec![("part", strval(part)), ("path", strval(code::slashes(&dest))), ("light", made.get("light").cloned().unwrap_or(J::Null))]));
        }
        let mut told = Vec::new();
        for at in &o.asks {
            let answer = s.ask(&format!("explain {at} {} {}", self.camera, self.size))?;
            told.push(parse_json(answer.trim(), 16).map_err(|e| format!("invalid answer {e}: {answer}"))?);
        }
        if !parts.is_empty() { fields.push(("parts".into(), J::Array(parts))); }
        if !told.is_empty() { fields.push(("explained".into(), J::Array(told))); }
        Ok(())
    }
    fn render(&self, s: &Session, prefix: &str, hold: bool) -> Result<J, String> {
        let time = Instant::now();
        if hold {
            for e in &self.edits {
                s.ask(&format!("set {e}"))?;
            }
        } else {
            s.ask(&self.setup())?;
        }
        let setup = time.elapsed().as_millis();
        let answer = s.ask(&format!("shot {} {} json=true", self.camera, self.size))?;
        let result = parse_json(answer.trim(), 16).map_err(|e| format!("invalid shot response {e}: {answer}"))?;
        let tick = result.get("tick").and_then(J::as_usize);
        if tick != Some(self.tick + self.settle) {
            return Err(format!("expected tick {}, got {tick:?}", self.tick + self.settle));
        }
        let original = Path::new(text(&result, "path"));
        if original.parent() != Some(s.state.as_path()) || original.extension() != Some("png".as_ref()) {
            return Err("shot path is outside this review".into());
        }
        let dest = s.state.join(format!("{prefix}view-{}.png", self.name));
        fs::rename(original, &dest).map_err(|e| format!("saving {}: {e}", dest.display()))?;
        let J::Object(mut fields) = result else {
            return Err("shot did not return an object".into());
        };
        fields.retain(|(k, _)| k != "path");
        fields.insert(0, ("name".into(), strval(&self.name)));
        fields.push(("path".into(), strval(code::slashes(&dest))));
        fields.push(("setup_ms".into(), num(setup)));
        fields.push(("capture_ms".into(), num(time.elapsed().as_millis() - setup)));
        fields.push(("plan".into(), self.plan()));
        Ok(J::Object(fields))
    }
}

fn load_views(game: &Path, o: &Options) -> Result<Vec<View>, String> {
    let file = game.join("views.json");
    let data = match fs::read_to_string(&file) {
        Ok(v) => v,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => r#"[{"name":"default"}]"#.into(),
        Err(e) => return Err(format!("{}: {e}", file.display())),
    };
    parse_views(&data, o).map_err(|e| format!("{}: {e}", file.display()))
}
fn execute(game: &Path, words: &[&str]) -> Result<String, String> {
    let o = Options::read(words)?;
    let views = load_views(game, &o)?;
    if o.list {
        return Ok(write_json(&J::Array(views.iter().map(View::plan).collect()), !o.json));
    }
    let s = Session::start(game, o.gpu.as_deref(), true, o.fallback)?;
    let answer = (|| {
        let manifest = s.state.join("manifest.json");
        let hash = code::shader_hash(&s.shaders)?;
        let mut results = Vec::new();
        let mut pretty = format!(
            "review {} started in {} ms\nshaders {} {}\nmanifest {}",
            s.id,
            s.start_ms,
            code::slashes(&s.shaders),
            hash,
            code::slashes(&manifest)
        );
        let mut success = true;
        for v in &views {
            let row = match v.render(&s, "", false).and_then(|mut first| {
                v.look_closer(&s, &mut first, &o, "")?;
                if let Some(count) = o.repeat {
                    let mut checks=Vec::new();
                    for index in 2..=count {
                        let next=v.render(&s,&format!("repeat-{index:02}-"),false)?;
                        if text(&first,"gpu")!=text(&next,"gpu") || text(&first,"shader_sha256")!=text(&next,"shader_sha256"){
                            return Err("GPU or shaders changed during repeat".to_string());
                        }
                        let output=s.state.join(format!("delta-{index:02}-{}.png",v.name));
                        let (pass,mut metrics,line)=crate::difference::compare(
                            Path::new(text(&first,"path")),Path::new(text(&next,"path")),&output,o.max_mae,o.max_peak)?;
                        let warnings=next.get("warnings").cloned().unwrap_or(J::Null);
                        let clean=warnings.as_array().is_some_and(|a|a.is_empty());
                        if let J::Object(fields)=&mut metrics { fields.push(("warnings".into(),warnings)); }
                        success &= pass && clean;
                        pretty+=&format!("\n{} {index}/{count} {line}",v.name);
                        checks.push(metrics);
                    }
                    success &= first.get("warnings").and_then(J::as_array).is_some_and(|a|a.is_empty());
                    if let J::Object(fields)=&mut first {fields.push(("comparisons".into(),J::Array(checks)));}
                }
                Ok(first)
            }) {
                Ok(r) => {
                    pretty += &format!(
                        "\n{} {} tick {} on {} ({} ms)",
                        text(&r, "path"),
                        v.name,
                        v.tick + v.settle,
                        text(&r, "gpu"),
                        r.get("capture_ms").and_then(J::as_usize).unwrap_or(0)
                    );
                    for part in r.get("parts").and_then(J::as_array).unwrap_or_default() {
                        pretty += &format!("\n{} {}", text(part, "path"), text(part, "part"));
                    }
                    for told in r.get("explained").and_then(J::as_array).unwrap_or_default() {
                        pretty += &format!("\nexplained {}", quoted(told));
                    }
                    if let Some(notes) = r.get("warnings").and_then(J::as_array).filter(|a| !a.is_empty()) {
                        pretty += &format!("\nwarnings {}", quoted(&J::Array(notes.to_vec())))
                    }
                    r
                }
                Err(e) => {
                    success = false;
                    pretty += &format!("\nERROR {}: {e}", v.name);
                    obj(vec![("name", strval(&v.name)), ("error", strval(e)), ("plan", v.plan())])
                }
            };
            results.push(row);
        }
        let out = obj(vec![
            ("version", num(1)),
            ("ok", J::Bool(success)),
            ("session", strval(&s.id)),
            ("manifest", strval(code::slashes(&manifest))),
            ("startup_ms", num(s.start_ms)),
            ("shader_dir", strval(code::slashes(&s.shaders))),
            ("shader_sha256", strval(hash)),
            ("fallback", J::Bool(o.fallback)),
            ("views", J::Array(results)),
        ]);
        fs::write(&manifest, write_json(&out, true)).map_err(|e| e.to_string())?;
        let output = if o.json { quoted(&out) } else { pretty };
        if success {
            Ok(output)
        } else {
            Err(output)
        }
    })();
    s.finish(answer)
}
pub fn run(game: &Path, words: &[&str]) -> Result<String, String> {
    execute(game, words).map_err(|e| {
        if words.contains(&"--json") && parse_json(&e, 32).is_err() {
            quoted(&obj(vec![("ok", J::Bool(false)), ("error", strval(e))]))
        } else {
            e
        }
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeat_limits_require_a_real_run() {
        for bad in ["--repeat=1","--repeat=33","--max-mae=1","--max-peak=255"] {
            assert!(Options::read(&[bad]).is_err());
        }
        for bad in ["--max-mae=NaN","--max-peak=256","--list"] {
            assert!(Options::read(&["--repeat=3",bad]).is_err());
        }
        let o=Options::read(&["--repeat=3","--max-peak=11","--max-mae=0.05"]).unwrap();
        assert_eq!((o.repeat,o.max_peak,o.max_mae),(Some(3),Some(11),Some(0.05)));
    }

    #[test]
    fn validate_before_launch() {
        let o = Options::read(&["--size=240x320", "--set=eye.tour.detail=2"]).unwrap();
        let v = parse_views(r#"[{"name":"picnic","tick":0}]"#, &o).unwrap();
        assert_eq!(v[0].setup(), "pace step; restart fresh; set eye.tour.detail=2; step 1t");
        assert_eq!(v[0].size, "240x320");
        for bad in [
            r#"[{"name":"../x"}]"#,
            r#"[{"name":"A"},{"name":"a"}]"#,
            r#"[{"name":"x","tick":-1}]"#,
            r#"[{"name":"x","size":"4000x4000"}]"#,
            r#"[{"name":"x","set":["x.a.b=0; quit"]}]"#,
            r#"[{"name":"x","ticks":2}]"#,
            r#"[{"name":"x","camera":"x; save"}]"#,
        ] {
            assert!(parse_views(bad, &o).is_err(), "{bad}");
        }
    }
}

/// Each line is independent by default. hold deliberately preserves previous changes
/// while tuning one paused frame. Changing view, tick or setup requires a fresh seek.
pub fn studio(game: &Path, words: &[&str]) -> Result<(), String> {
    use std::io::{BufRead, Write};
    let options = Options::read(words)?;
    if options.list || options.repeat.is_some() || !options.names.is_empty() || !options.edits.is_empty() {
        return Err("studio GAME [--fallback] [--gpu=fast] [--size=WxH]. Send view and set in each JSON request".into());
    }
    load_views(game, &options)?;
    let s = Session::start(game, options.gpu.as_deref(), true, options.fallback)?;
    let run = (|| {
        let mut log = fs::File::create(s.state.join("studio.jsonl")).map_err(|e| e.to_string())?;
        let mut respond = |r: J| -> Result<(), String> {
            let data = quoted(&r);
            writeln!(log, "{data}").map_err(|e| e.to_string())?;
            let mut out = std::io::stdout().lock();
            writeln!(out, "{data}").and_then(|_| out.flush()).map_err(|e| e.to_string())
        };
        respond(obj(vec![
            ("ready", J::Bool(true)),
            ("session", strval(&s.id)),
            ("startup_ms", num(s.start_ms)),
            ("fallback", J::Bool(options.fallback)),
            ("folder", strval(code::slashes(&s.state))),
        ]))?;
        let mut active = None;
        let mut last = J::Null;
        for (i, line) in std::io::stdin().lock().lines().enumerate() {
            let line = line.map_err(|e| e.to_string())?;
            if line.trim() == "close" {
                break;
            }
            let time = Instant::now();
            let one = (|| -> Result<J, String> {
                let req = parse_json(line.trim(), 16).map_err(|e| e.to_string())?;
                if let Some(batch) = req.get("survey") {
                    if req.as_object().unwrap().len() != 1 || active.is_none() {
                        return Err("load a view first, then send survey alone".into());
                    }
                    let words = batch.as_array().ok_or("survey expects an array of argument strings")?
                        .iter().map(|v| v.as_str().ok_or("expected survey argument string"))
                        .collect::<Result<Vec<_>, _>>()?;
                    let result = crate::survey::held(&s, &words)?;
                    return Ok(obj(vec![
                        ("ok", J::Bool(true)),
                        ("index", num(i as u128 + 1)),
                        ("survey", result),
                    ]));
                }
                for (k, _) in req.as_object().ok_or("send a JSON object with a view name")? {
                    if !matches!(k.as_str(), "view" | "size" | "set" | "hold" | "parts" | "explain") {
                        return Err(format!("unknown key {k:?}"));
                    }
                }
                let name = text(&req, "view");
                if !ident(name) {
                    return Err("expected a view name. Use review GAME --list".into());
                }
                let opt = Options {
                    names: vec![name.into()],
                    size: options.size.clone(),
                    ..Default::default()
                };
                let mut v = load_views(game, &opt)?.pop().ok_or("missing view")?;
                let fingerprint = quoted(&v.plan());
                let hold = req.get("hold").map_or(Ok(false), |v| v.as_bool().ok_or("hold must be a boolean"))?;
                if hold && active.as_ref() != Some(&fingerprint) {
                    return Err("load the same view without hold first".into());
                }
                if let Some(dim) = req.get("size") {
                    v.size = size(dim.as_str().ok_or("expected WIDTHxHEIGHT")?)?;
                }
                let mut edits = Vec::new();
                if let Some(set) = req.get("set") {
                    for item in set.as_array().ok_or("set must be a list of assignments")? {
                        edits.push(assignment(item.as_str().ok_or("expected a string assignment")?)?);
                    }
                }
                if hold {
                    v.edits.clear();
                }
                v.edits.extend(edits);
                let mut closer = Options::default();
                for (key, flag) in [("parts", "--part="), ("explain", "--explain=")] {
                    for item in req.get(key).map_or(Ok(&[][..]), |v| v.as_array().ok_or_else(|| format!("{key} must be a list")))? {
                        let one = Options::read(&[&format!("{flag}{}", item.as_str().ok_or_else(|| format!("expected a string in {key}"))?)])?;
                        closer.parts.extend(one.parts);
                        closer.asks.extend(one.asks);
                    }
                }
                active = None;
                let prefix = format!("{:04}-", i + 1);
                let mut row = v.render(&s, &prefix, hold)?;
                v.look_closer(&s, &mut row, &closer, &prefix)?;
                active = Some(fingerprint);
                last = strval(text(&row, "path"));
                Ok(obj(vec![
                    ("ok", J::Bool(true)),
                    ("index", num(i as u128 + 1)),
                    ("hold", J::Bool(hold)),
                    ("elapsed_ms", num(time.elapsed().as_millis())),
                    ("view", row),
                ]))
            })();
            respond(one.unwrap_or_else(|why| {
                obj(vec![
                    ("ok", J::Bool(false)),
                    ("index", num(i as u128 + 1)),
                    ("error", strval(why)),
                    ("last_good", last.clone()),
                ])
            }))?;
        }
        Ok(())
    })();
    s.finish(run)
}
