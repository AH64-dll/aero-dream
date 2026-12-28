//! `states`: which clip somebody plays now, and what has to happen for another one, without a script.
use crate::tween::value;
use aero_game::{Around, System};
use aero_live::{commands, words};
use aero_math::Vec3;
use aero_script::{row_of, rows, Animator, Component, States};
use aero_world::{Entity, Event, Text, Value, World};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

type Result<T> = std::result::Result<T, String>;

const HOW: [&str; 6] = [">=", "<=", "!=", ">", "<", "="];

enum When {
    /// COMPONENT, FIELD, one part of a vector or all of it, how, and with what.
    Field(String, String, Option<usize>, &'static str, String),
    Event(String),
    After(f32),
    /// Its clip has ended.
    Done,
}

struct Way {
    /// `None` is any state but the one it leads to.
    from: Option<usize>,
    to: usize,
    when: Vec<When>,
    fade: Option<f32>,
}

struct State {
    name: String,
    clip: String,
    speed: f32,
    is_once: bool,
    sets: Vec<(String, String, String)>,
    sends: Vec<String>,
}

#[derive(Default)]
struct Plan {
    states: Vec<State>,
    ways: Vec<Way>,
}

fn number(of: &str, words: &str) -> Result<f32> {
    words.parse::<f32>().ok().filter(|n| n.is_finite()).ok_or_else(|| format!("{of}: '{words}' is no number"))
}

fn state(all: &[String]) -> Result<State> {
    let mut out = State { name: all[0].clone(), clip: String::new(), speed: 1.0, is_once: false, sets: Vec::new(), sends: Vec::new() };
    for word in &all[1..] {
        match word.split_once('=') {
            Some(("clip", clip)) => out.clip = clip.into(),
            Some(("speed", speed)) => out.speed = number("speed", speed)?,
            Some((path, to)) => {
                let (component, field) = path.split_once('.').ok_or_else(|| format!("'{path}' is none of clip, speed or COMPONENT.FIELD"))?;
                out.sets.push((component.into(), field.into(), to.into()));
            }
            None if word == "once" => out.is_once = true,
            None => match word.strip_prefix('!') {
                Some(event) => out.sends.push(event.into()),
                None => return Err(format!("state '{}': '{word}' is none of clip=NAME, once, speed=2, COMPONENT.FIELD=VALUE and !EVENT", out.name)),
            },
        }
    }
    Ok(out)
}

fn when(word: &str) -> Result<When> {
    if word == "done" {
        return Ok(When::Done);
    }
    if let Some(event) = word.strip_prefix('!') {
        return Ok(When::Event(event.into()));
    }
    if let Some(seconds) = word.strip_prefix("after=") {
        return Ok(When::After(number("after", seconds)?));
    }
    let help = || format!("'{word}' is none of COMPONENT.FIELD>2, done, after=SECONDS, fade=SECONDS and !EVENT");
    let at = word.find(['>', '<', '=', '!']).ok_or_else(help)?;
    let (path, rest) = word.split_at(at);
    let how = HOW.into_iter().find(|h| rest.starts_with(h)).ok_or_else(help)?;
    let mut parts = path.split('.');
    let (Some(component), Some(field), part, None) = (parts.next(), parts.next(), parts.next(), parts.next()) else { return Err(help()) };
    let part = part.map(|p| ["x", "y", "z", "w"].iter().position(|n| *n == p).ok_or_else(help)).transpose()?;
    let to = rest[how.len()..].trim_start_matches('=');
    if to.is_empty() {
        return Err(help());
    }
    Ok(When::Field(component.into(), field.into(), part, how, to.into()))
}

impl Plan {
    fn read(text: &str) -> Result<Plan> {
        let mut plan = Plan::default();
        let lines: Vec<Vec<String>> = commands(text).iter().map(|l| words(l)).filter(|l| !l.is_empty()).collect();
        let (ways, states): (Vec<_>, Vec<_>) = lines.iter().partition(|l| l[0].contains('>'));
        for line in states {
            let new = state(line)?;
            if plan.states.iter().any(|s| s.name == new.name) {
                return Err(format!("there are two states '{}'", new.name));
            }
            plan.states.push(new);
        }
        if plan.states.is_empty() {
            return Err("no state yet. For example: idle clip=idle; run clip=run; idle>run walker.velocity>1; run>idle walker.velocity<1".into());
        }
        let find = |name: &str| plan.states.iter().position(|s| s.name == name).ok_or_else(|| {
            let all: Vec<&str> = plan.states.iter().map(|s| s.name.as_str()).collect();
            format!("no state '{name}' (have: {})", all.join(" "))
        });
        let mut found = Vec::new();
        for line in ways {
            let (from, to) = line[0].split_once('>').unwrap_or_default();
            let mut way = Way { from: if from == "*" { None } else { Some(find(from)?) }, to: find(to)?, when: Vec::new(), fade: None };
            for word in &line[1..] {
                match word.strip_prefix("fade=") {
                    Some(seconds) => way.fade = Some(number("fade", seconds)?.max(0.0)),
                    None => way.when.push(when(word)?),
                }
            }
            if way.when.is_empty() {
                return Err(format!("{}: say when, as in: {} done", line[0], line[0]));
            }
            found.push(way);
        }
        plan.ways = found;
        Ok(plan)
    }
}

fn compare(a: f32, how: &str, b: f32) -> bool {
    let is_same = (a - b).abs() <= b.abs() * 1e-5 + 1e-5;
    match how {
        ">" => a > b,
        "<" => a < b,
        ">=" => a >= b,
        "<=" => a <= b,
        "=" => is_same,
        _ => !is_same,
    }
}

fn holds(world: &World, own: Entity, states: &States, one: &When) -> Result<bool> {
    let When::Field(component, field, part, how, to) = one else {
        return Ok(match one {
            When::After(seconds) => states.time >= *seconds,
            When::Done => row_of::<Animator>(world, own.index).is_some_and(|a| a.ended != 0 && a.active == a.clip),
            When::Event(name) => world.events.last().iter().any(|e| {
                let is_mine = e.target == own || e.target.is_none() && (e.source == own || e.source.is_none());
                is_mine && world.texts.get(e.kind) == name
            }),
            When::Field(..) => false,
        });
    };
    let now = world.get(own, component, field)?;
    let now = match (part, now) {
        (Some(i), v) => v.part(*i).ok_or_else(|| format!("{component}.{field} has no part {}", ["x", "y", "z", "w"][*i]))?,
        (None, Value::F32(v)) => v,
        (None, Value::I32(v)) => v as f32,
        (None, Value::U32(v)) => v as f32,
        (None, Value::Bool(v)) => v as u32 as f32,
        // How fast it goes, whatever the direction.
        (None, Value::Vec2(v)) => v.length(),
        (None, Value::Vec3(v)) => v.length(),
        (None, other) => {
            let is_same = match other {
                Value::Text(t) => world.texts.get(t) == to || t.0 == 0 && to == "none",
                Value::Entity(e) => if to == "none" { !world.is_alive(e) } else { world.lookup(to) == Some(e) },
                _ => return Err(format!("{component}.{field} can't be compared")),
            };
            return match *how {
                "=" => Ok(is_same),
                "!=" => Ok(!is_same),
                _ => Err(format!("{component}.{field} is only = or != something")),
            };
        }
    };
    let to = match to.as_str() {
        "true" => 1.0,
        "false" => 0.0,
        other => number(field, other)?,
    };
    Ok(compare(now, how, to))
}

fn enter(world: &mut World, own: Entity, state: &State, fade: Option<f32>) -> Result<()> {
    let name = Value::Text(world.texts.put(&state.name));
    world.set(own, States::NAME, "state", &name)?;
    world.set(own, States::NAME, "time", &Value::F32(0.0))?;
    if let Some(old) = row_of::<Animator>(world, own.index).copied() {
        let clip = if state.clip.is_empty() { Text(0) } else { world.texts.put(&state.clip) };
        let mut all = vec![("clip", Value::Text(clip)), ("speed", Value::F32(state.speed)), ("looping", Value::U32(!state.is_once as u32)), ("ended", Value::U32(0))];
        if let Some(fade) = fade {
            all.push(("blend", Value::F32(fade)));
        }
        if old.active == clip && state.is_once {
            // The same once more, such as a second blow.
            all.push(("time", Value::F32(0.0)));
        }
        for (field, value) in all {
            world.set(own, Animator::NAME, field, &value)?;
        }
    } else if !state.clip.is_empty() {
        return Err("it needs an animator for its clips".into());
    }
    for (component, field, to) in &state.sets {
        let to = value(world, component, field, to)?;
        world.set(own, component, field, &to)?;
    }
    for name in &state.sends {
        let kind = world.texts.put(name);
        let at = aero_script::placed(world, own.index).map_or(Vec3::ZERO, |p| p.position);
        world.events.send(Event { kind, source: own, target: Entity::NONE, value: 1.0, at });
    }
    Ok(())
}

#[derive(Default)]
pub(crate) struct Machines {
    plans: BTreeMap<u32, Rc<Result<Plan>>>,
    said: BTreeSet<String>,
    troubles: Vec<String>,
}

impl Machines {
    fn trouble(&mut self, world: &World, entity: Entity, why: &str) {
        let line = format!("{}.states: {why}", world.name(entity));
        if self.said.len() < 1000 && self.said.insert(line.clone()) {
            self.troubles.push(line);
        }
    }
}

impl System for Machines {
    fn name(&self) -> &'static str {
        "states"
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        let (entities, list) = rows::<States>(world);
        let all: Vec<(u32, States)> = entities.iter().zip(list).filter(|e| e.1.rules.0 != 0).map(|(e, s)| (*e, *s)).collect();
        for (index, mut s) in all {
            let Some(own) = world.entity(index) else { continue };
            let plan = self.plans.entry(s.rules.0).or_insert_with(|| Rc::new(Plan::read(world.texts.get(s.rules)))).clone();
            let plan = match &*plan {
                Ok(plan) => plan,
                Err(why) => {
                    self.trouble(world, own, why);
                    continue;
                }
            };
            let now = plan.states.iter().position(|one| one.name == world.texts.get(s.state));
            let Some(now) = now else {
                if let Err(why) = enter(world, own, &plan.states[0], None) {
                    self.trouble(world, own, &why);
                }
                continue;
            };
            s.time += around.dt;
            let mut next = None;
            for way in plan.ways.iter().filter(|w| w.from.map_or(w.to != now, |f| f == now)) {
                let mut is_so = true;
                for one in &way.when {
                    is_so &= holds(world, own, &s, one).unwrap_or_else(|why| {
                        self.trouble(world, own, &why);
                        false
                    });
                }
                if is_so {
                    next = Some(way);
                    break;
                }
            }
            let done = match next {
                Some(way) => enter(world, own, &plan.states[way.to], way.fade),
                None => world.set(own, States::NAME, "time", &Value::F32(s.time)),
            };
            if let Err(why) = done {
                self.trouble(world, own, &why);
            }
        }
    }

    fn load(&mut self, _: &World, _: &[u8]) -> Result<()> {
        // The words of another game have other numbers.
        self.plans.clear();
        Ok(())
    }

    fn troubles(&mut self, _: &World) -> Vec<String> {
        std::mem::take(&mut self.troubles)
    }
}
