//! Gather placement evidence at one fixed simulation tick.
use crate::session::Session;
use aero_codec::{JsonValue as J, parse_json, write_json};
use std::path::Path;

struct Query {
    tick: Option<usize>,
    cmd: String,
    count: usize,
}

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
            } else {
                let (x, z) = pair(word)?;
                points.push(format!("{x},{z}"));
            }
        }
        if !(1..=128).contains(&points.len()) {
            return Err("expected 1 to 128 X,Z points".into());
        }
        let prefix = rays.unwrap_or_else(|| "ground sample".into());
        Ok(Self {
            tick,
            cmd: format!("{prefix} {}", points.join(" ")),
            count: points.len(),
        })
    }

    fn ask(&self, session: &Session) -> Result<J, String> {
        let answer = session.ask(&self.cmd)?;
        let result = parse_json(answer.trim(), 12)
            .map_err(|e| format!("invalid survey reply: {e}, {answer}"))?;
        if result.get("samples").and_then(J::as_array).map(|a| a.len()) != Some(self.count) {
            return Err("survey reply missing samples".into());
        }
        Ok(result)
    }
}

pub fn held(session: &Session, words: &[&str]) -> Result<J, String> {
    let query = Query::read(words)?;
    if query.tick.is_some() {
        return Err("studio surveys use the active tick".into());
    }
    query.ask(session)
}

pub fn run(game: &Path, words: &[&str]) -> Result<String, String> {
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
            Query::read(&["--rays=10,-1", "-1,3", "4,5"]).unwrap().cmd,
            "support 10,-1 -1,3 4,5"
        );
    }
}
