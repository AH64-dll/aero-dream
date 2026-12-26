//! `expect`: what should be true, as an agent says it, held against the world.
use crate::find::{address, entities, split_part, with_component};
use crate::read::show;
use crate::{ticks, Result};
use aero_world::{Entity, Kind, Value, World};

const USAGE: &str = "expect what? For example: expect player.position.y > 2 and no crate-1 within 3s, or: expect count crate* >= 4";

enum Part {
    There(String),
    Gone(String),
    Count(String, How, String),
    Is(String, How, String),
}

#[derive(Clone, Copy, PartialEq)]
enum How {
    Is,
    IsNot,
    Less,
    AtMost,
    More,
    AtLeast,
}

pub struct Expectation {
    parts: Vec<Part>,
}

impl Expectation {
    /// The conditions, and for how many ticks to wait for them.
    pub fn read(words: &[String]) -> Result<(Expectation, Option<u32>)> {
        let (words, most) = match words {
            [first @ .., within, time] if within == "within" => {
                let time = ticks(time).filter(|t| *t > 0).ok_or_else(|| format!("'{time}' isn't a time such as 2s"))?;
                (first, Some(time))
            }
            all => (all, None),
        };
        let parts = words.split(|w| w == "and").map(part).collect::<Result<Vec<Part>>>()?;
        Ok((Expectation { parts }, most))
    }

    /// `Ok(None)` if all of it is true, or else what is different. A mistake in the words is an error, since no
    /// waiting would help. Something that isn't there may still come.
    pub fn differs(&self, world: &World) -> Result<Option<String>> {
        for part in &self.parts {
            if let Part::There(name) | Part::Gone(name) | Part::Count(name, ..) = part {
                address(name)?.component.map(|c| world.table_number(c)).transpose()?;
            }
            let wrong = match part {
                Part::There(name) => some(world, name).err(),
                Part::Gone(name) => some(world, name).ok().map(|all| match all[..] {
                    [one] => format!("{} is there", world.name(one)),
                    _ => format!("{} things are '{name}'", all.len()),
                }),
                Part::Count(name, how, number) => {
                    let count = some(world, name).map_or(0, |all| all.len());
                    let wanted = number.parse::<f64>().map_err(|_| format!("'{number}' isn't a number"))?;
                    (!compare(count as f64, *how, wanted, 0.0)).then(|| format!("count {name} is {count}, not {} {number}", how.sign()))
                }
                Part::Is(what, how, right) => value(world, what, *how, right)?,
            };
            if wrong.is_some() {
                return Ok(wrong);
            }
        }
        Ok(None)
    }
}

fn part(words: &[String]) -> Result<Part> {
    let (counts, words) = match words {
        [first, rest @ ..] if first == "count" && !rest.is_empty() => (true, rest),
        all => (false, all),
    };
    let all = words.join(" ");
    let Some(at) = all.find(['<', '>', '=', '!']) else {
        return match words {
            [no, name] if no == "no" && !counts => Ok(Part::Gone(name.clone())),
            [name] if !counts => Ok(Part::There(name.clone())),
            _ => Err(USAGE.into()),
        };
    };
    let (left, rest) = all.split_at(at);
    let sign: String = rest.chars().take_while(|c| "<>=!".contains(*c)).collect();
    let how = match sign.as_str() {
        "=" | "==" => How::Is,
        "!=" => How::IsNot,
        "<" => How::Less,
        "<=" => How::AtMost,
        ">" => How::More,
        ">=" => How::AtLeast,
        _ => return Err(format!("'{sign}' compares nothing. Use == != < <= > >=")),
    };
    let (left, right) = (left.trim().to_string(), rest[sign.len()..].trim().to_string());
    if left.is_empty() || left.contains(' ') {
        return Err(USAGE.into());
    }
    Ok(if counts { Part::Count(left, how, right) } else { Part::Is(left, how, right) })
}

impl How {
    fn sign(self) -> &'static str {
        match self {
            How::Is => "==",
            How::IsNot => "!=",
            How::Less => "<",
            How::AtMost => "<=",
            How::More => ">",
            How::AtLeast => ">=",
        }
    }
}

/// `NAME`, `NAME.COMPONENT` or a pattern of either.
fn some(world: &World, what: &str) -> Result<Vec<Entity>> {
    let a = address(what)?;
    let all = entities(world, a.entity, a.component)?;
    let Some(component) = a.component else { return Ok(all) };
    let table = world.table(component)?;
    let has: Vec<Entity> = all.into_iter().filter(|e| table.row_of(e.index).is_some()).collect();
    if has.is_empty() { Err(format!("{} has no {component}", a.entity)) } else { Ok(has) }
}

fn compare(a: f64, how: How, b: f64, slack: f64) -> bool {
    match how {
        How::Is => (a - b).abs() <= slack,
        // Not a number is different from everything.
        How::IsNot => !((a - b).abs() <= slack),
        How::Less => a < b,
        How::AtMost => a <= b,
        How::More => a > b,
        How::AtLeast => a >= b,
    }
}

/// As much as `get` rounds away.
fn slack(of: f64) -> f64 {
    (of.abs() * 1e-5).max(0.0006)
}

fn number(value: &Value, part: Option<usize>) -> Option<f64> {
    match (part, value) {
        (Some(i), v) => v.part(i).map(f64::from),
        (None, Value::F32(v)) => Some(f64::from(*v)),
        (None, Value::I32(v)) => Some(f64::from(*v)),
        (None, Value::U32(v)) => Some(f64::from(*v)),
        _ => None,
    }
}

fn value(world: &World, what: &str, how: How, right: &str) -> Result<Option<String>> {
    let name = what.trim_start_matches('/').split('.').next().unwrap_or("");
    let found = match entities(world, name, None) {
        Ok(found) => found,
        Err(why) => return Ok(Some(why)),
    };
    let what = with_component(world, what)?;
    let a = address(&what)?;
    let (Some(component), Some(field)) = (a.component, a.field) else {
        return Err(format!("'{what}' needs a component and a field, such as {name}.place.position.y"));
    };
    let table = world.table(component)?;
    let (whole, part) = split_part(field);
    let kind = table.schema().field(whole)?.kind;
    let mut any = false;
    for e in found.into_iter().filter(|e| table.row_of(e.index).is_some()) {
        any = true;
        let is = world.get(e, component, whole)?;
        let fits = match number(&is, part) {
            Some(is) => {
                let wanted = match right.parse::<f64>() {
                    Ok(wanted) => wanted,
                    Err(_) => match other(world, right)? {
                        Ok(wanted) => wanted,
                        Err(why) => return Ok(Some(why)),
                    },
                };
                compare(is, how, wanted, slack(wanted))
            }
            None if part.is_some() => return Err(format!("{whole} has no such part")),
            None if !matches!(how, How::Is | How::IsNot) => {
                return Err(format!("{component}.{field} isn't one number: use == or !=, or a part such as {field}.x"));
            }
            None => same(&show(world, e, component, field)?, kind, right)? == (how == How::Is),
        };
        if !fits {
            let is = show(world, e, component, field)?;
            return Ok(Some(format!("{}.{component}.{field} is {is}, not {} {right}", world.name(e), how.sign())));
        }
    }
    Ok((!any).then(|| format!("{name} has no {component}")))
}

/// The number at another address, or why it isn't there now.
fn other(world: &World, right: &str) -> Result<Result<f64>> {
    let bad = || format!("'{right}' is neither a number nor the address of one");
    if !right.contains('.') {
        return Err(bad());
    }
    let name = right.split('.').next().unwrap_or("");
    let e = match world.find(name) {
        Ok(e) => e,
        Err(why) => return Ok(Err(why)),
    };
    let right = with_component(world, right)?;
    let a = address(&right)?;
    let (Some(component), Some(field)) = (a.component, a.field) else { return Err(bad()) };
    let (field, part) = split_part(field);
    world.table(component)?.schema().field(field)?;
    Ok(match world.get(e, component, field) {
        Ok(v) => Ok(number(&v, part).ok_or_else(bad)?),
        Err(why) => Err(why),
    })
}

/// Whether what `get` shows is what was meant.
fn same(shown: &str, kind: Kind, right: &str) -> Result<bool> {
    let list = |words: &str| words.split(',').map(|n| n.trim().parse::<f64>().ok()).collect::<Option<Vec<f64>>>();
    Ok(match kind {
        Kind::Bool => {
            let yes = |w: &str| matches!(w, "1" | "true" | "yes" | "on");
            if !yes(right) && !matches!(right, "0" | "false" | "no" | "off") {
                return Err(format!("'{right}' is neither true nor false"));
            }
            yes(shown) == yes(right)
        }
        Kind::Text | Kind::Entity => shown.trim_matches('"') == right.trim_matches('"'),
        _ => match (list(shown), list(right)) {
            (Some(is), Some(wanted)) if is.len() == wanted.len() => {
                // Angles are shown with fewer decimals.
                let more = if kind == Kind::Quat { 0.1 } else { 0.0 };
                is.iter().zip(&wanted).all(|(a, b)| (a - b).abs() <= slack(*b) + more)
            }
            _ => return Err(format!("write it as {shown}")),
        },
    })
}
