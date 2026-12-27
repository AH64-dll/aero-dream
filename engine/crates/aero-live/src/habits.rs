//! What people and agents write by habit, and what it is called here.
use aero_world::{Kind, Result, World};
use std::borrow::Cow;

/// Other engines' names for our fields.
const HABITS: [(&str, &str); 14] = [
    ("fov", "angle"), ("path", "shape"), ("mesh", "shape"), ("file", "shape"), ("color", "tint"), ("colour", "tint"),
    ("color", "colour"), ("pos", "position"), ("rot", "rotation"), ("size", "scale"), ("intensity", "power"),
    ("brightness", "power"), ("velocity", "speed"), ("emissive", "glow"),
];

/// Words for the numbers of a field. Several in one place mean the same.
const KINDS: [(&str, &str, &[&str]); 14] = [
    ("light", "kind", &["lamp point bulb", "spot", "sun directional"]),
    ("body", "kind", &["still static fixed", "moved kinematic", "free dynamic"]),
    ("body", "shape", &["model auto", "box cube", "sphere ball", "capsule", "cylinder", "hull convex", "mesh triangles"]),
    ("joint_link", "kind", &["fixed", "hinge", "slider", "ball", "rope", "spring"]),
    ("joint_2d", "kind", &["fixed", "hinge", "slider", "distance", "rope", "spring"]),
    ("terrain", "kind", &["hills", "mountains", "islands", "canyon", "dunes", "flat"]),
    ("car", "kind", &["car", "motorbike bike", "boat", "hovercraft", "plane"]),
    ("wheel", "number", &["front-left", "front-right", "rear-left", "rear-right"]),
    ("hit_sweep", "shape", &["sphere", "box", "capsule"]),
    ("mover", "view", &["eyes first", "behind third", "side", "above top"]),
    ("moving", "rounds", &["once", "around loop", "back pingpong"]),
    ("walker", "flying", &["no", "yes", "moved"]),
    ("label", "screen", &["world", "screen"]),
    ("sprite", "screen", &["world", "screen"]),
];

pub(crate) fn our_name<'a>(world: &World, component: &str, field: &'a str) -> &'a str {
    let Ok(table) = world.table(component) else { return field };
    let has = |f: &str| table.schema().field(f).is_ok();
    if has(field) {
        return field;
    }
    HABITS.iter().find(|(theirs, ours)| *theirs == field && has(ours)).map_or(field, |h| h.1)
}

/// A component as others call it, and what to set in it: `fire` is `effect kind=fire`.
fn our_component<'a>(world: &World, word: &'a str) -> (&'a str, Option<String>) {
    const EFFECTS: [&str; 9] = ["fire", "sparks", "explosion", "dust", "snow", "magic", "splash", "portal", "leaves"];
    const OTHERS: [(&str, &str); 7] = [
        ("transform", "place"), ("mesh", "model"), ("rigidbody", "body"), ("collider", "body"), ("physics", "body"),
        ("animation", "animator"), ("text", "label"),
    ];
    if world.table(word).is_ok() {
        return (word, None);
    }
    if EFFECTS.contains(&word) && world.table("effect").is_ok() {
        return ("effect", Some(format!("kind={word}")));
    }
    (OTHERS.iter().find(|o| o.0 == word && world.table(o.1).is_ok()).map_or(word, |o| o.1), None)
}

/// What `light=sun` or `place=0,1,0` sets. Of other components it is the first field.
fn main_field<'a>(world: &'a World, component: &str) -> Option<&'a str> {
    const MAIN: [(&str, &str); 8] = [
        ("place", "position"), ("model", "shape"), ("body", "kind"), ("light", "kind"), ("camera", "angle"),
        ("sky", "hour"), ("material", "look"), ("terrain", "kind"),
    ];
    let fields = &world.table(component).ok()?.schema().fields;
    let known = MAIN.iter().find(|m| m.0 == component).and_then(|m| fields.iter().find(|f| f.name == m.1));
    known.or(fields.first()).map(|f| f.name.as_str())
}

/// One word of `add`: the component that it names, and what it sets there or in one of those `before` it.
/// `body`, `power=5`, `light.power=5`, `light=sun`, `position=0,1,0` and `fire` all have a meaning.
pub(crate) fn parts_of<'a>(world: &World, before: &[&str], word: &'a str) -> (Option<&'a str>, Option<Cow<'a, str>>) {
    let (head, value) = word.split_once('=').map_or((word, None), |(head, value)| (head, Some(value)));
    let has_field = |c: &str, f: &str| world.table(c).is_ok_and(|t| t.schema().field(our_name(world, c, f)).is_ok());
    let (whole, sets) = our_component(world, head);
    let Some(value) = value else { return (Some(whole), sets.map(Cow::from)) };
    let field = head.split(['.', '+', '-', '*']).next().unwrap_or("");
    if before.iter().any(|c| has_field(c, field)) {
        return (None, Some(word.into()));
    }
    if let Some(main) = main_field(world, whole) {
        return (Some(whole), Some(format!("{main}={value}").into()));
    }
    match word.split_once('.') {
        Some((c, rest)) if world.table(our_component(world, c).0).is_ok() => (Some(our_component(world, c).0), Some(rest.into())),
        // It can only mean the place.
        _ if has_field("place", field) => (Some("place"), Some(word.into())),
        _ => (None, Some(word.into())),
    }
}

/// Commands as others call them.
pub(crate) fn our_command(verb: &str, args: &[String]) -> Option<String> {
    Some(match (verb, args) {
        ("pause" | "freeze", []) => "pace step".into(),
        ("resume" | "unpause", []) => "pace real".into(),
        ("wait" | "sleep" | "advance", [time]) => format!("step {time}"),
        ("exit", []) => "quit".into(),
        ("errors" | "logs" | "console", _) => format!("log {}", args.join(" ")),
        ("fps" | "stats" | "profile", _) => "perf".into(),
        ("move" | "teleport", [who, at]) if at.contains(',') => format!("set {who}.place.position={at}"),
        ("move" | "teleport", [who, x, y, z]) => format!("set {who}.place.position={x},{y},{z}"),
        _ => return None,
    })
}

/// The value in our numbers: `sun` is 2 for `light.kind`, `on` is 1 for a switch, and `red` or `#ff8800` is a colour.
pub(crate) fn meant_by<'a>(component: &str, field: &str, kind: Kind, word: &'a str) -> Result<Cow<'a, str>> {
    let is_word = word.starts_with(|c: char| c.is_ascii_alphabetic() || c == '#');
    match kind {
        Kind::U32 if is_word => number_for(component, field, word),
        Kind::Vec3 | Kind::Vec4 if is_word && ["color", "colour", "tint", "glow"].iter().any(|c| field.contains(c)) => colour(word),
        _ => Ok(word.into()),
    }
}

fn number_for<'a>(component: &str, field: &str, word: &'a str) -> Result<Cow<'a, str>> {
    let Some((_, _, words)) = KINDS.iter().find(|k| k.0 == component && k.1 == field) else {
        return Ok(match word {
            "on" | "yes" | "true" => "1".into(),
            "off" | "no" | "false" => "0".into(),
            _ => word.into(),
        });
    };
    let found = words.iter().position(|all| all.split(' ').any(|w| w == word));
    found.map(|i| i.to_string().into()).ok_or_else(|| {
        let names: Vec<&str> = words.iter().map(|all| all.split(' ').next().unwrap_or("")).collect();
        format!("{component}.{field}: '{word}' isn't one of {}", names.join(" "))
    })
}

const COLOURS: [(&str, u32); 22] = [
    ("white", 0xffffff), ("black", 0x101010), ("grey", 0x808080), ("gray", 0x808080), ("silver", 0xc0c0c0), ("red", 0xd42020),
    ("green", 0x2a9a35), ("blue", 0x2050d8), ("yellow", 0xf5d020), ("orange", 0xf58518), ("purple", 0x8030b8), ("violet", 0x8a50e0),
    ("pink", 0xf088b0), ("magenta", 0xe020c0), ("cyan", 0x20d0e0), ("turquoise", 0x30c8b8), ("brown", 0x7a4a28), ("beige", 0xe0d0b0),
    ("gold", 0xe8b030), ("navy", 0x182860), ("olive", 0x707828), ("lime", 0x90e030),
];

/// Pictures and people give colours as screens show them, lamps add them up: that is what our numbers do.
fn colour(word: &str) -> Result<Cow<'_, str>> {
    let hex = match word.strip_prefix('#') {
        Some(hex) if hex.len() == 6 => u32::from_str_radix(hex, 16).ok(),
        Some(_) => None,
        None => COLOURS.iter().find(|c| c.0 == word).map(|c| c.1),
    };
    let hex = hex.ok_or_else(|| format!("'{word}' is no colour. Write red, #ff8800, or three numbers from 0 to 1"))?;
    let part = |shift: u32| {
        let shown = (hex >> shift & 255) as f32 / 255.0;
        let light = if shown <= 0.04045 { shown / 12.92 } else { ((shown + 0.055) / 1.055).powf(2.4) };
        (light * 1000.0).round() / 1000.0
    };
    Ok(format!("{},{},{}", part(16), part(8), part(0)).into())
}
