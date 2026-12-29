//! Gather placement evidence at one fixed simulation tick.
use crate::session::Session;
use aero_codec::{JsonValue as J, parse_json, write_json};
use std::path::Path;

struct Query {
    tick: Option<usize>,
    /// Each asks for up to `AT_ONCE` places.
    asks: Vec<(String, usize)>,
}

/// As many as the game answers in one go.
const AT_ONCE: usize = 128;
/// Places in a file, one `X,Z` on each line.
const MOST: usize = 50_000;

fn pair(s: &str) -> Result<(f32, f32), String> {
    let (a, b) = s.split_once(',').ok_or("expected X,Z")?;
    let parse = |v: &str| {
        v.parse::<f32>()
            .ok()
            .filter(|x| x.abs() <= 500_000.)
            .ok_or_else(|| format!("invalid survey coordinate {v:?}"))
    };
    Ok((parse(a)?, parse(b)?))
}

impl Query {
    fn read(words: &[&str]) -> Result<Self, String> {
        let (mut tick, mut rays) = (None, None);
        let mut points = Vec::new();
        let mut limit = AT_ONCE;
        for word in words {
            if let Some(s) = word.strip_prefix("--tick=") {
                if tick.is_some() {
                    return Err("duplicate tick".into());
                }
                tick = Some(
                    s.parse::<usize>()
                        .ok()
                        .filter(|n| (1..=36000).contains(n))
                        .ok_or("expected tick 1..36000")?,
                );
            } else if let Some(s) = word.strip_prefix("--rays=") {
                let (top, bottom) = pair(s)?;
                if rays.is_some() || top <= bottom {
                    return Err("provide one --rays=TOP,BOTTOM with TOP above BOTTOM".into());
                }
                rays = Some(format!("support {top},{bottom}"));
            } else if let Some(file) = word.strip_prefix("--points=") {
                limit = MOST;
                let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
                for line in text.lines().filter(|l| !l.trim().is_empty()) {
                    let (x, z) = pair(line.trim())?;
                    points.push(format!("{x},{z}"));
                }
            } else {
                let (x, z) = pair(word)?;
                points.push(format!("{x},{z}"));
            }
        }
        if !(1..=limit).contains(&points.len()) {
            return Err(format!("expected 1 to {limit} X,Z points. --points=FILE takes up to {MOST}, one on each line"));
        }
        let prefix = rays.unwrap_or_else(|| "ground sample".into());
        Ok(Self {
            tick,
            asks: points.chunks(AT_ONCE).map(|some| (format!("{prefix} {}", some.join(" ")), some.len())).collect(),
        })
    }

    fn ask(&self, session: &Session) -> Result<J, String> {
        let mut whole: Option<J> = None;
        for (cmd, count) in &self.asks {
            let answer = session.ask(cmd)?;
            let result = parse_json(answer.trim(), 12).map_err(|e| format!("invalid survey reply: {e}, {answer}"))?;
            if result.get("samples").and_then(J::as_array).map(|a| a.len()) != Some(*count) {
                return Err("survey reply missing samples".into());
            }
            match (&mut whole, result) {
                (None, first) => whole = Some(first),
                (Some(J::Object(fields)), J::Object(more)) => {
                    let more = more.into_iter().find(|f| f.0 == "samples").map(|f| f.1);
                    if let (Some((_, J::Array(all))), Some(J::Array(more))) = (fields.iter_mut().find(|f| f.0 == "samples"), more) {
                        all.extend(more);
                    }
                }
                _ => return Err("survey reply isn't an object".into()),
            }
        }
        whole.ok_or_else(|| "nothing was asked".into())
    }
}

pub fn held(session: &Session, words: &[&str]) -> Result<J, String> {
    let query = Query::read(words)?;
    if query.tick.is_some() {
        return Err("studio surveys use the active tick".into());
    }
    query.ask(session)
}

/// How large models are, one name or shape in words on each line of a file. In the order of the file.
fn sizes(game: &Path, file: &str) -> Result<String, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    let names: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if names.is_empty() || names.len() > 1000 || names.iter().any(|n| n.contains([';', '"', '{', '}'])) {
        return Err("expected 1 to 1000 models, one on each line, without quotes, braces and semicolons".into());
    }
    let s = Session::start(game, None, true, false)?;
    let result = (|| {
        let mut rows = Vec::new();
        for name in names {
            let said = s.ask(&format!("shape {name}")).map_err(|e| format!("model {name:?}: {e}"))?;
            // "size 1,2,3 from -0.5,0,-1.5 to 0.5,2,1.5, 12 triangles"
            let find = |from: &str| {
                let part = said.split_once(from)?.1.split_whitespace().next()?;
                let all: Vec<f64> = part.trim_end_matches(',').split(',').filter_map(|n| n.parse().ok()).collect();
                (all.len() == 3).then(|| J::Array(all.into_iter().map(J::Number).collect()))
            };
            let (Some(least), Some(most)) = (find(" from "), find(" to ")) else { return Err(format!("model {name:?}: {said}")) };
            rows.push(J::Object(vec![("model".into(), J::String(name.into())), ("min_m".into(), least), ("max_m".into(), most)]));
        }
        Ok(write_json(&J::Object(vec![("sizes".into(), J::Array(rows))]), false))
    })();
    s.finish(result)
}

pub fn run(game: &Path, words: &[&str]) -> Result<String, String> {
    if let [word] = words {
        if let Some(file) = word.strip_prefix("--sizes=") {
            return sizes(game, file);
        }
    }
    let q = Query::read(words)?;
    let tick = q.tick.unwrap_or(1);
    let s = Session::start(game, None, true, false)?;
    let result = (|| {
        s.ask(&format!("pace step; restart fresh; step {tick}t"))?;
        let row = q.ask(&s)?;
        if row.get("tick").and_then(J::as_usize) != Some(tick) {
            return Err("unexpected survey tick".into());
        }
        Ok(write_json(&row, false))
    })();
    s.finish(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validate_before_opening_game() {
        for bad in [
            "1,2;quit",
            "NaN,0",
            "1,inf",
            "--tick=0",
            "--rays=1,2",
            "1,2,3",
            "1,500001",
        ] {
            assert!(Query::read(&["0,0", bad]).is_err());
        }
        assert!(Query::read(&["1,2"; 129]).is_err());
        assert_eq!(
            Query::read(&["--rays=10,-1", "-1,3", "4,5"]).unwrap().asks[0].0,
            "support 10,-1 -1,3 4,5"
        );
    }
}
