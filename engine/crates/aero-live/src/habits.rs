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

/// Words of `add` that stand for several: a `trigger` is a body that only feels.
fn in_our_words(world: &World, word: &str) -> Vec<String> {
    let known = world.table(word).is_ok();
    if let Some(source) = word.strip_prefix("music=") {
        return ["sound", "reach=0", "looping=1", &format!("source={source}")].map(str::to_string).to_vec();
    }
    let ours = match word {
        "trigger" | "zone" | "area" | "sensor" => "body sensor=1 kind=still",
        "person" | "human" | "man" | "woman" | "child" | "boy" | "girl" => &format!("model shape={word} walker locomotion ragdoll rises=2"),
        "dog" | "wolf" | "cat" | "horse" | "pony" | "deer" | "cow" | "puppy" | "kitten" => {
            let (height, radius) = match word {
                "dog" => (0.6, 0.2), "wolf" => (0.8, 0.25), "cat" => (0.26, 0.09), "deer" => (1.1, 0.3), "cow" => (1.4, 0.45),
                "pony" => (1.15, 0.33), "puppy" => (0.28, 0.1), "kitten" => (0.14, 0.05), _ => (1.6, 0.4),
            };
            &format!("model shape={word} walker height={height} radius={radius} locomotion ragdoll rises=2")
        }
        "music" => "sound reach=0 looping=1",
        "pool" | "lake" | "pond" => "water",
        "sea" | "ocean" => "water open=1",
        "rain" | "snowfall" => &format!("sky {}=0.7", &word[..4]),
        _ => word,
    };
    if known || ours == word { vec![word.to_string()] } else { ours.split(' ').map(str::to_string).collect() }
}

/// The words of `add` in our own words. `box` alone is a model of that shape, but `model box` and `label box` are not two.
pub(crate) fn all_in_our_words(world: &World, words: &[String]) -> Vec<String> {
    const SHAPES: [&str; 11] = ["box", "cube", "sphere", "ball", "cylinder", "capsule", "cone", "wedge", "plane", "quad", "ramp"];
    let takes_text = |word: &String| {
        let field = main_field(world, word).and_then(|f| world.table(word).ok()?.schema().field(f).ok());
        field.is_some_and(|f| f.kind == Kind::Text)
    };
    let mut out = Vec::new();
    for (i, word) in words.iter().enumerate() {
        if SHAPES.contains(&word.as_str()) && !(i > 0 && takes_text(&words[i - 1])) {
            out.extend(["model".to_string(), format!("shape={word}")]);
        } else {
            out.extend(in_our_words(world, word));
        }
    }
    out
}

/// Turns something toward a point or an entity: `add lamp light=spot position=0,4,0 aim=door`.
pub(crate) const AIMS: [&str; 6] = ["aim", "look", "look_at", "lookat", "looks_at", "facing"];

/// Whether a word of `add` is that, and not a field of a component that `all` of its words name.
pub(crate) fn is_aim(world: &World, all: &[String], word: &str) -> bool {
    let head = word.split('=').next().unwrap_or("");
    let is_field = |w: &String| world.table(w.split('=').next().unwrap_or("")).is_ok_and(|t| t.schema().field(head).is_ok());
    // `look=wood` is about a material, `look=0,1,0` is not.
    let is_look = head == "look" && !word.contains(',');
    word.contains('=') && !is_look && AIMS.contains(&head.strip_prefix("place.").unwrap_or(head)) && !all.iter().any(is_field)
}

/// `place 0 4 0`, `label "hello world"` and `model oak` mean the main field of the component before them.
pub(crate) fn with_loose(world: &World, words: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut main: Option<(String, Kind)> = None;
    let mut numbers = 0;
    for word in words {
        let whole = our_component(world, word.split('=').next().unwrap_or("")).0;
        if word.contains('=') || world.table(whole).is_ok() {
            let is_name = !word.contains('=');
            main = main_field(world, whole).filter(|_| is_name).and_then(|f| Some((f.to_string(), world.table(whole).ok()?.schema().field(f).ok()?.kind)));
            numbers = 0;
            out.push(word);
            continue;
        }
        let is_number = word.parse::<f32>().is_ok();
        let is_text = word.contains(' ') || aero_world::closest(&word, world.tables().iter().map(|t| t.schema().name.as_str())).is_none();
        match &main {
            Some(_) if is_number && numbers > 0 => {
                let last = out.last_mut().expect("the number before");
                *last += ",";
                *last += &word;
                numbers += 1;
            }
            Some((field, kind)) if numbers == 0 && if is_number { *kind != Kind::Text } else { *kind == Kind::Text && is_text && with_hint(String::new(), &word).is_empty() } => {
                out.push(format!("{field}={word}"));
                numbers = is_number as u32;
                if !is_number {
                    main = None;
                }
            }
            _ => out.push(word),
        }
    }
    out
}

/// What to write for words that no single component is.
const HINTS: [(&str, &str); 10] = [
    ("boat ship motorbike plane hovercraft", "a vehicle is: model=.. body car kind=boat controls. `help car`"),
    ("weather storm", "that is in the sky: add sky sky rain=0.7 wind=8,0,0. `help sky`"),
    ("ui hud menu button panel image", "write a file game.ui in the game's folder (`help ui`), or for a line of text: label text=.. screen=1"),
    ("enemy npc ai", "somebody who acts by itself is: model=man walker locomotion mind. `help mind`"),
    ("house building room wall floor", "that is a model that stands: model=.. body kind=still, `shape` lists ready ones"),
    ("script behaviour behavior component", "a new component comes from code/lib.rs, then `code`. `help code`"),
    ("gravity", "that is in the sky: add sky sky gravity=2"),
    ("slowmo time timescale", "how fast time goes: add time tempo=0.3"),
    ("rotate turn", "write: set NAME.place.rotation=45,0,0 (degrees to the left, up, over), or set NAME.aim=0,1,0"),
    ("player character", "write: model=man walker locomotion controls mover"),
];

pub(crate) fn with_hint(why: String, word: &str) -> String {
    match HINTS.iter().find(|h| h.0.split(' ').any(|w| w == word)) {
        Some(hint) => format!("no '{word}'; {}", hint.1),
        None => why,
    }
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
    // `shape=box` and `look=wood` before their component say which one it is. `look` is also a component of numbers.
    let is_wood = head == "look" && value.starts_with(|c: char| c.is_ascii_alphabetic());
    let owner = if is_wood { "material" } else if matches!(field, "shape" | "mesh") { "model" } else { "" };
    if has_field(owner, field) {
        return (Some(if is_wood { "material" } else { "model" }), Some(word.into()));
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
        ("info" | "inspect" | "describe", _) => format!("ls {}", args.join(" ")),
        ("tree" | "hierarchy" | "scene", []) => "ls".into(),
        ("hide", [who]) => format!("set {who}.model.visible=0"),
        ("show", [who]) => format!("set {who}.model.visible=1"),
        ("click", [what]) => format!("ui press {what}"),
        ("jump" | "attack" | "press" | "walk" | "run" | "forward" | "face", _) => format!("play {verb} {}", args.join(" ")),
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
        // No view is wider than 3 radians, so 60 can only be degrees.
        Kind::F32 if field == "angle" => match word.trim_end_matches("deg").parse::<f32>() {
            Ok(degrees) if degrees > 3.2 || word.ends_with("deg") => Ok(degrees.to_radians().to_string().into()),
            _ => Ok(word.into()),
        },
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

/// Our numbers are what screens show, too, from 0 to 1.
fn colour(word: &str) -> Result<Cow<'_, str>> {
    let parts = aero_math::colour(word).ok_or_else(|| format!("'{word}' is no colour. Write red, #ff8800, or three numbers from 0 to 1"))?;
    let [r, g, b] = parts.map(|part| (part * 1000.0).round() / 1000.0);
    Ok(format!("{r},{g},{b}").into())
}
