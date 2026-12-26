//! Parser and easing evaluation for human-readable `NAME.scene` cutscene scripts.
use aero_anim::Easing;
use aero_math::{Vec3, Vec4};
use std::collections::BTreeMap;

pub const SCENE_HELP: &str = "\
scene play [NAME]          - play NAME.scene (reloads automatically when saved)
scene stop                 - stop the playing scene and restore controls
scene at SEC [NAME]        - jump to exact second SEC and apply that frame
scene skip                 - skip to end, apply final state, restore controls
scene film NAME FILE       - export 60 fps PNG frames FILE-00001.png ..
Format of NAME.scene (one line per beat, # for comments):
  0.0  cam cut intro_cam
  0.0  cam rail 0,2,8 -> 0,2,4 ease=smooth
  0.0  hero.place.position 0,1,4
  1.5  hero.place.position 0,1,1 ease=smooth
  1.5  play hero walk
  1.5  sound step
  2.0  say \"Hello there!\"
  2.5  call door_open
  4.0  end
Easings: linear, in, out, smooth, bounce, spring, step";

#[derive(Clone, Debug, PartialEq)]
pub enum SceneEase {
    Linear,
    In,
    Out,
    Smooth,
    Bounce,
    Spring,
    Step,
}

impl SceneEase {
    fn parse(word: &str) -> Option<Self> {
        match word.to_ascii_lowercase().as_str() {
            "linear" => Some(Self::Linear),
            "in" | "easein" => Some(Self::In),
            "out" | "easeout" => Some(Self::Out),
            "smooth" | "easeinout" | "ease" => Some(Self::Smooth),
            "bounce" => Some(Self::Bounce),
            "spring" => Some(Self::Spring),
            "step" | "hold" => Some(Self::Step),
            _ => None,
        }
    }

    pub fn eval(&self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Linear => Easing::Linear.eval(t),
            Self::In => Easing::CubicIn.eval(t),
            Self::Out => Easing::CubicOut.eval(t),
            Self::Smooth => Easing::CubicInOut.eval(t),
            Self::Bounce => Easing::BounceOut.eval(t),
            Self::Spring => Easing::Spring { stiffness: 180.0, damping: 14.0 }.eval(t),
            Self::Step => Easing::Step.eval(t),
        }
    }
}

#[derive(Clone, Debug)]
pub enum SceneValue {
    Num(f32),
    Vec3(Vec3),
    Vec4(Vec4),
    Text(String),
}

impl SceneValue {
    fn parse(s: &str) -> Self {
        let s = s.trim();
        let unquoted = s.strip_prefix('"').and_then(|x| x.strip_suffix('"')).unwrap_or(s);
        let parts: Vec<&str> = unquoted.split(',').collect();
        if parts.len() == 1 {
            if let Ok(v) = parts[0].parse::<f32>() {
                return Self::Num(v);
            }
        } else if parts.len() == 3 {
            if let (Ok(x), Ok(y), Ok(z)) = (parts[0].parse(), parts[1].parse(), parts[2].parse()) {
                return Self::Vec3(Vec3::new(x, y, z));
            }
        } else if parts.len() == 4 {
            if let (Ok(x), Ok(y), Ok(z), Ok(w)) =
                (parts[0].parse(), parts[1].parse(), parts[2].parse(), parts[3].parse())
            {
                return Self::Vec4(Vec4::new(x, y, z, w));
            }
        }
        Self::Text(unquoted.to_string())
    }

    pub fn lerp(a: &Self, b: &Self, t: f32) -> Self {
        match (a, b) {
            (Self::Num(x), Self::Num(y)) => Self::Num(x + (y - x) * t),
            (Self::Vec3(x), Self::Vec3(y)) => Self::Vec3(*x + (*y - *x) * t),
            (Self::Vec4(x), Self::Vec4(y)) => Self::Vec4(*x + (*y - *x) * t),
            (_, other) => other.clone(),
        }
    }
}

#[derive(Clone, Debug)]
pub enum SceneBeat {
    Prop { entity: String, component: String, field: String, value: SceneValue, ease: SceneEase },
    CamCut { target: String },
    CamTo { pos: Vec3, look: Option<String>, _ease: SceneEase },
    CamRail { from: Vec3, to: Vec3, look: Option<String>, ease: SceneEase },
    Play { entity: String, clip: String },
    Sound { name: String, volume: f32 },
    Say { text: String },
    Call { event: String, entity: Option<String> },
    End,
}

#[derive(Clone, Debug)]
pub struct ParsedScene {
    pub duration: f32,
    pub beats: Vec<(f32, SceneBeat)>,
    pub tracks: BTreeMap<(String, String, String), Vec<(f32, SceneValue, SceneEase)>>,
}

/// Parses a `.scene` text file, returning errors with exact line numbers and concrete fixes.
pub fn parse_scene(text: &str) -> Result<ParsedScene, String> {
    let mut beats = Vec::new();
    let mut tracks: BTreeMap<(String, String, String), Vec<(f32, SceneValue, SceneEase)>> = BTreeMap::new();
    let mut max_time = 0.0f32;
    for (idx, raw) in text.lines().enumerate() {
        let lineno = idx + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((t_str, rest)) = split_first(line) else {
            return Err(format!("line {lineno}: missing action after time. Try: 0.0 say \"Hello\""));
        };
        let time: f32 = t_str.trim_end_matches('s').parse().map_err(|_| {
            format!("line {lineno}: '{t_str}' is not a time in seconds. Try: 1.5 hero.place.position 0,1,0")
        })?;
        if !time.is_finite() || time < 0.0 {
            return Err(format!("line {lineno}: time '{t_str}' must be >= 0. Try: 0.0 {rest}"));
        }
        max_time = max_time.max(time);
        let beat = parse_beat(lineno, rest)?;
        if let SceneBeat::Prop { entity, component, field, value, ease } = &beat {
            tracks
                .entry((entity.clone(), component.clone(), field.clone()))
                .or_default()
                .push((time, value.clone(), ease.clone()));
        }
        beats.push((time, beat));
    }
    for list in tracks.values_mut() {
        list.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    beats.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(ParsedScene { duration: max_time, beats, tracks })
}

pub fn eval_track(keys: &[(f32, SceneValue, SceneEase)], t: f32) -> SceneValue {
    if t <= keys[0].0 {
        return keys[0].1.clone();
    }
    for w in keys.windows(2) {
        let (t0, v0, _) = &w[0];
        let (t1, v1, ease) = &w[1];
        if t <= *t1 {
            let u = if *t1 > *t0 { ((t - t0) / (t1 - t0)).clamp(0.0, 1.0) } else { 1.0 };
            return SceneValue::lerp(v0, v1, ease.eval(u));
        }
    }
    keys.last().unwrap().1.clone()
}

pub fn parse_vec3(word: &str) -> Option<Vec3> {
    let p: Vec<&str> = word.split(',').collect();
    if p.len() != 3 {
        return None;
    }
    Some(Vec3::new(p[0].parse().ok()?, p[1].parse().ok()?, p[2].parse().ok()?))
}

fn split_first(s: &str) -> Option<(&str, &str)> {
    let s = s.trim();
    let end = s.find(char::is_whitespace)?;
    Some((&s[..end], s[end..].trim()))
}

fn parse_beat(line: usize, rest: &str) -> Result<SceneBeat, String> {
    let tokens = tokenize(rest);
    if tokens.is_empty() {
        return Err(format!("line {line}: empty beat. Try: 0.0 say \"Hello\""));
    }
    match tokens[0].to_ascii_lowercase().as_str() {
        "end" => Ok(SceneBeat::End),
        "say" => Ok(SceneBeat::Say { text: tokens.get(1).cloned().unwrap_or_default() }),
        "play" | "clip" => {
            if tokens.len() < 3 {
                return Err(format!("line {line}: 'play' needs ENTITY CLIP. Try: play hero walk"));
            }
            Ok(SceneBeat::Play { entity: tokens[1].clone(), clip: tokens[2].clone() })
        }
        "sound" => {
            let name = tokens
                .get(1)
                .ok_or_else(|| format!("line {line}: 'sound' needs a name. Try: sound step 0.8"))?;
            let volume = tokens.get(2).and_then(|v| v.parse().ok()).unwrap_or(1.0);
            Ok(SceneBeat::Sound { name: name.clone(), volume })
        }
        "call" | "event" => {
            let event = tokens
                .get(1)
                .ok_or_else(|| format!("line {line}: 'call' needs an event name. Try: call door_open"))?;
            Ok(SceneBeat::Call { event: event.clone(), entity: tokens.get(2).cloned() })
        }
        "cam" | "camera" => parse_cam(line, &tokens[1..]),
        _ => {
            let addr = &tokens[0];
            let parts: Vec<&str> = addr.split('.').collect();
            if parts.len() != 3 {
                return Err(format!(
                    "line {line}: '{addr}' is not ENTITY.COMPONENT.FIELD or a command \
                     (cam, play, sound, say, call, end). Try: hero.place.position 0,1,0"
                ));
            }
            let val_s = tokens.get(1).ok_or_else(|| {
                format!("line {line}: '{addr}' is missing a value. Try: {addr} 0,1,0 ease=smooth")
            })?;
            let mut ease = SceneEase::Linear;
            for tok in &tokens[2..] {
                if let Some(e) = tok.strip_prefix("ease=") {
                    ease = SceneEase::parse(e).ok_or_else(|| {
                        format!(
                            "line {line}: unknown ease '{e}'. \
                             Use: linear, in, out, smooth, bounce, spring, step"
                        )
                    })?;
                }
            }
            Ok(SceneBeat::Prop {
                entity: parts[0].into(),
                component: parts[1].into(),
                field: parts[2].into(),
                value: SceneValue::parse(val_s),
                ease,
            })
        }
    }
}

fn parse_cam(line: usize, args: &[String]) -> Result<SceneBeat, String> {
    let sub = args.first().map(|s| s.to_ascii_lowercase()).unwrap_or_default();
    let mut look = None;
    let mut ease = SceneEase::Smooth;
    let mut i = 1;
    while i < args.len() {
        if args[i] == "look" {
            look = args.get(i + 1).cloned();
            i += 2;
        } else if let Some(e) = args[i].strip_prefix("ease=") {
            ease = SceneEase::parse(e).ok_or_else(|| {
                format!(
                    "line {line}: unknown ease '{e}'. \
                     Use: linear, in, out, smooth, bounce, spring, step"
                )
            })?;
            i += 1;
        } else {
            i += 1;
        }
    }
    match sub.as_str() {
        "cut" => {
            let target = args
                .get(1)
                .ok_or_else(|| format!("line {line}: 'cam cut' needs a camera name. Try: cam cut cam1"))?;
            Ok(SceneBeat::CamCut { target: target.clone() })
        }
        "to" => {
            let p = args.get(1).and_then(|s| parse_vec3(s)).ok_or_else(|| {
                format!("line {line}: 'cam to' needs x,y,z. Try: cam to 0,2,6 look hero")
            })?;
            Ok(SceneBeat::CamTo { pos: p, look, _ease: ease })
        }
        "rail" => {
            let from = args.get(1).and_then(|s| parse_vec3(s)).ok_or_else(|| {
                format!("line {line}: 'cam rail' needs FROM -> TO. Try: cam rail 0,2,8 -> 0,2,4")
            })?;
            let to_idx = if args.get(2).map(String::as_str) == Some("->") { 3 } else { 2 };
            let to = args.get(to_idx).and_then(|s| parse_vec3(s)).ok_or_else(|| {
                format!("line {line}: 'cam rail' needs a destination x,y,z. Try: cam rail 0,2,8 -> 0,2,4")
            })?;
            Ok(SceneBeat::CamRail { from, to, look, ease })
        }
        _ => Err(format!("line {line}: unknown cam command '{sub}'. Use: cam cut|to|rail")),
    }
}

fn tokenize(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = s.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
        } else if c == '"' {
            chars.next();
            let mut buf = String::new();
            while let Some(ch) = chars.next() {
                if ch == '"' { break; }
                buf.push(ch);
            }
            out.push(buf);
        } else {
            let mut buf = String::new();
            while let Some(&ch) = chars.peek() {
                if ch.is_whitespace() { break; }
                buf.push(ch);
                chars.next();
            }
            out.push(buf);
        }
    }
    out
}
