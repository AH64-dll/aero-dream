//! What `does=` means: things that a menu does by itself, or else an event for the scripts.
use crate::UiSystem;
use aero_math::Vec3;
use aero_world::bytes::{put_text, put_words, Reader};
use aero_world::{Entity, Event, Value, World};

/// What somebody did with a control.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Did {
    Pressed,
    /// A toggle, slider or list now stands so.
    Is(f32),
}

/// For recordings, and for others who play along: those also learn which player it was.
pub(crate) fn write(acts: &[(String, Did, Option<u32>)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (does, did, who) in acts {
        put_text(&mut out, does);
        let (kind, value) = if let Did::Is(value) = did { (1, *value) } else { (0, 0.0) };
        put_words(&mut out, &[kind | who.map_or(0, |w| (w + 1) << 8), value.to_bits()]);
    }
    out
}

pub(crate) fn read(bytes: &[u8]) -> Vec<(String, Did, Option<u32>)> {
    let mut r = Reader::new(bytes);
    let mut one = || {
        let does = r.text().ok()?.to_string();
        let (kind, value) = (r.u32().ok()?, f32::from_bits(r.u32().ok()?));
        let did = if kind & 255 == 1 && value.is_finite() { Did::Is(value) } else { Did::Pressed };
        Some((does, did, (kind >> 8).checked_sub(1)))
    };
    std::iter::from_fn(&mut one).collect()
}

/// `door.lift.open`, but not `2.5` or a sentence.
pub(crate) fn is_path(words: &str) -> bool {
    let good = |p: &str| !p.is_empty() && p.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_');
    words.split('.').count() == 3 && words.split('.').all(good) && !words.starts_with(|c: char| c.is_ascii_digit())
}

/// The copy of a thing that belongs to this player: `hero.health.left` is that of `hero-p1` for player 1.
pub(crate) fn mine(world: &World, one: &str, who: u32) -> String {
    let (path, rest) = one.split_at(one.find('=').unwrap_or(one.len()));
    let path = path.trim();
    if who == 0 || !is_path(path) {
        return one.into();
    }
    let (name, field) = path.split_once('.').unwrap_or((path, ""));
    let own = format!("{name}-p{who}");
    if world.names().contains_key(&own) { format!("{own}.{field}{rest}") } else { one.into() }
}

/// Whether `own` would do it.
pub(crate) fn is_own(one: &str) -> bool {
    matches!(one, "back" | "quit") || ["go ", "listen ", "together "].iter().any(|v| one.starts_with(v))
}

/// What only concerns this screen: `go settings`, `back`, `quit`, `listen prefs.keys.jump`, `together host`. `None` if it is about the world.
pub(crate) fn own(ui: &mut UiSystem, one: &str) -> Option<Result<(), String>> {
    if one == "back" {
        ui.go_back();
    } else if one == "quit" {
        ui.quits = true;
    } else if let Some(path) = one.strip_prefix("listen ") {
        ui.listen(path.trim());
    } else if let Some(wish) = one.strip_prefix("together ") {
        ui.wishes.push(wish.trim().into());
    } else if let Some(name) = one.strip_prefix("go ") {
        if !ui.set_screen(name.trim()) {
            return Some(Err(format!("no screen called '{}' (have: {})", name.trim(), ui.screens().join(" "))));
        }
    } else {
        return None;
    }
    Some(Ok(()))
}

/// For the sound that buttons make.
pub(crate) fn click(world: &mut World, did: Did) {
    if did == Did::Pressed {
        let kind = world.texts.put("click");
        world.events.send(Event { kind, source: Entity::NONE, target: Entity::NONE, value: 1.0, at: Vec3::ZERO });
    }
}

/// Several things are separated by `;`: those of `own`, `NAME.COMPONENT.FIELD=VALUE`, the same without a value (adds 1,
/// or takes what the control shows), and anything else is an event with that name, from what the player `who` controls.
pub(crate) fn act(ui: &mut UiSystem, world: &mut World, does: &str, did: Did, who: u32) -> Result<(), String> {
    for one in does.split(';').map(str::trim).filter(|o| !o.is_empty()) {
        let (path, value) = one.split_once('=').map_or((one, None), |(p, v)| (p.trim(), Some(v.trim())));
        if let Some(done) = own(ui, one) {
            done?;
        } else if is_path(path) {
            set(world, path, value, did).map_err(|why| format!("does={one}: {why}"))?;
        } else {
            let value = if let Did::Is(value) = did { value } else { 1.0 };
            let kind = world.texts.put(one);
            let source = aero_script::figure_of(world, who).unwrap_or(Entity::NONE);
            world.events.send(Event { kind, source, target: Entity::NONE, value, at: Vec3::ZERO });
        }
    }
    Ok(())
}

fn set(world: &mut World, path: &str, value: Option<&str>, did: Did) -> Result<(), String> {
    let mut parts = path.split('.');
    let mut part = || parts.next().unwrap_or("");
    let (name, component, field) = (part(), part(), part());
    let entity = world.find(name)?;
    let old = world.get(entity, component, field)?;
    let value = match (value, did) {
        (Some(words), _) => {
            let mut texts = std::mem::take(&mut world.texts);
            let read = Value::parse(old.kind(), words, &mut texts, &|n| world.lookup(n));
            world.texts = texts;
            read?
        }
        (None, Did::Pressed) => match old {
            Value::Bool(v) => Value::Bool(!v),
            Value::U32(v) => Value::U32(v.wrapping_add(1)),
            Value::I32(v) => Value::I32(v.wrapping_add(1)),
            Value::F32(v) => Value::F32(v + 1.0),
            _ => return Err("write which value it gets, such as =1,0,0".into()),
        },
        (None, Did::Is(v)) => match old {
            Value::Bool(_) => Value::Bool(v > 0.5),
            Value::U32(_) => Value::U32(v.max(0.0).round() as u32),
            Value::I32(_) => Value::I32(v.round() as i32),
            Value::F32(_) => Value::F32(v),
            _ => return Err("this kind of field can't follow a control".into()),
        },
    };
    world.set(entity, component, field, &value)
}
