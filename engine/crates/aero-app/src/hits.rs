//! Tells sound and effects what hit what, and what both are made of.
use aero_game::{Hit, HitList, STUFF};
use aero_mech::Mechanics;
use aero_script::components::{Body, Breakable, Material, Model, Walker};
use aero_script::row_of;
use aero_world::{Entity, Text, World};

pub(crate) fn list(list: &mut HitList, mechanics: &Mechanics, floor: Entity, world: &World) {
    list.tick = Some(world.tick);
    list.all.clear();
    for i in mechanics.impacts() {
        // A walker has no body: a step names the walker itself.
        let who = if i.is_footstep { world.entity(i.body_a.index).unwrap_or(Entity::NONE) } else { mechanics.entity_of(i.body_a) };
        let on = mechanics.entity_of(i.body_b);
        let stuff = |known: u8, e: Entity| if known != 0 { STUFF[(known & 7) as usize] } else { made_of(world, e, floor) };
        list.all.push(Hit {
            at: i.point,
            normal: i.normal,
            impulse: i.impulse,
            speed: i.speed,
            of: stuff(i.mat_a, who),
            on: stuff(i.mat_b, on),
            who: if who.is_none() { on } else { who },
            is_step: i.is_footstep,
        });
    }
}

/// What it says itself, or else what it looks like, or else what weighs as much.
fn made_of(world: &World, e: Entity, floor: Entity) -> &'static str {
    if e.is_none() {
        return "stone";
    }
    if e == floor {
        return "dirt";
    }
    let word = |t: Text| named(world.texts.get(t));
    let body = row_of::<Body>(world, e.index);
    if let Some(said) = body.and_then(|b| word(b.made)) {
        return said;
    }
    if row_of::<Walker>(world, e.index).is_some() {
        return "flesh";
    }
    if let Some(b) = row_of::<Breakable>(world, e.index) {
        return word(b.kind).unwrap_or("stone");
    }
    if let Some(m) = row_of::<Material>(world, e.index) {
        if m.clear > 0.5 {
            return "glass";
        }
        if m.metal > 0.5 {
            return "metal";
        }
        if let Some(looks) = word(m.look).or_else(|| word(m.image)) {
            return looks;
        }
    }
    if let Some(seen) = row_of::<Model>(world, e.index).and_then(|m| word(m.material).or_else(|| word(m.shape))) {
        return seen;
    }
    match body {
        Some(b) if b.kind == 2 && b.density < 1200.0 => "wood",
        Some(b) if b.kind == 2 && b.density > 4500.0 => "metal",
        _ => "stone",
    }
}

/// The first word in a name that tells a material: `images/old_planks.png` is wood.
fn named(name: &str) -> Option<&'static str> {
    const WORDS: [(&str, &str); 30] = [
        ("brick", "brick"), ("glass", "glass"), ("window", "glass"), ("bottle", "glass"), ("wood", "wood"), ("plank", "wood"),
        ("oak", "wood"), ("pine", "wood"), ("bark", "wood"), ("crate", "wood"), ("metal", "metal"), ("steel", "metal"),
        ("iron", "metal"), ("rust", "metal"), ("copper", "metal"), ("gold", "metal"), ("barrel", "metal"), ("flesh", "flesh"),
        ("skin", "flesh"), ("dirt", "dirt"), ("soil", "dirt"), ("grass", "dirt"), ("sand", "dirt"), ("mud", "dirt"),
        ("snow", "dirt"), ("water", "water"), ("stone", "stone"), ("rock", "stone"), ("concrete", "stone"), ("marble", "stone"),
    ];
    if name.is_empty() {
        return None;
    }
    let low = name.to_ascii_lowercase();
    WORDS.iter().find(|w| low.contains(w.0)).map(|w| w.1)
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_tell_what_things_are_made_of() {
        for (name, stuff) in [("oak planks=4 wear=0.3", Some("wood")), ("images/Red_Bricks.png", Some("brick")), ("models/tree.glb", None), ("", None)] {
            assert_eq!(super::named(name), stuff, "{name}");
        }
    }
}
