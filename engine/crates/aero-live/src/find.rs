//! Addresses: which entities, component and field some words mean.
use crate::words::matches;
use crate::Result;
use aero_math::{Affine, Quat, Vec3};
use aero_world::{Entity, Value, World};

/// `ENTITY`, `ENTITY.COMPONENT` or `ENTITY.COMPONENT.FIELD`. The field may end in `.x`: see `split_part`.
pub struct Address<'a> {
    pub entity: &'a str,
    pub component: Option<&'a str>,
    pub field: Option<&'a str>,
}

pub fn address(words: &str) -> Result<Address<'_>> {
    let words = words.strip_prefix("/world/").unwrap_or(words).trim_start_matches('/');
    let mut parts = words.splitn(3, '.');
    let entity = parts.next().unwrap_or("");
    let (component, field) = (parts.next(), parts.next());
    if entity.is_empty() || field.is_some_and(|f| split_part(f).0.contains('.')) || component == Some("") || field == Some("") {
        return Err(format!("'{words}' isn't an address. Write ENTITY.COMPONENT.FIELD"));
    }
    Ok(Address { entity, component, field })
}

/// `crate.position` is `crate.place.position` if only one of its components has such a field.
pub fn with_component(world: &World, words: &str) -> Result<String> {
    let Some((name, rest)) = words.trim_start_matches('/').split_once('.') else { return Ok(words.into()) };
    let field = rest.split('.').next().unwrap_or("");
    if world.table_number(field).is_ok() {
        return Ok(words.into());
    }
    let Some(e) = entities(world, name, None)?.into_iter().next() else { return Ok(words.into()) };
    let has = world.tables().iter().filter(|t| t.row_of(e.index).is_some());
    let found: Vec<&str> = has.filter(|t| t.schema().fields.iter().any(|f| f.name == field)).map(|t| t.schema().name.as_str()).collect();
    match found[..] {
        [] if crate::habits::AIMS.contains(&field) => Ok(format!("{name}.place.{rest}")),
        // A single word after the name may be meant as a component. With a dot more it says so itself.
        [] if !rest.contains('.') => Err(nowhere(world, e, name, field)),
        [] => Ok(words.into()),
        [one] => Ok(format!("{name}.{one}.{rest}")),
        _ => Err(format!("{name} has more than one '{field}': {}. Write {name}.{}.{rest}", found.join(", "), found[0])),
    }
}

/// Says that no component of an entity has a field, and which other component would.
fn nowhere(world: &World, e: Entity, name: &str, field: &str) -> String {
    let own: Vec<&str> = world.tables().iter().filter(|t| t.row_of(e.index).is_some()).map(|t| t.schema().name.as_str()).collect();
    let other = world.tables().iter().find(|t| t.schema().field(field).is_ok()).map(|t| format!("; {} would have it", t.schema().name));
    let near = match field {
        "mass" | "weight" => Some("; body.density makes it heavy".to_string()),
        _ => aero_world::closest(field, world.tables().iter().map(|t| t.schema().name.as_str())).map(|n| format!(", did you mean '{n}'?")).or(other),
    };
    format!("nothing of {name} has '{field}'{} (it has: {})", near.unwrap_or_default(), own.join(" "))
}

/// `position.x` is one number of a field: gives the field and which number. Colours may say r, g, b and a.
pub fn split_part(field: &str) -> (&str, Option<usize>) {
    match field.rsplit_once('.') {
        Some((whole, part)) if part.len() == 1 => match "xyzw".find(part).or("rgba".find(part)) {
            Some(i) => (whole, Some(i)),
            None => (field, None),
        },
        _ => (field, None),
    }
}

/// The name of what `build` made stands for all of its parts, `hut` for `hut-floor1` and `hut-left1`. But `crate` isn't
/// `crate-1` and `crate-2`, which were never one thing.
pub fn is_building(world: &World, name: &str) -> bool {
    if name.is_empty() || name.contains(['*', '#']) || world.lookup(name).is_some() {
        return false;
    }
    let part = |n: &str| n.strip_prefix(name).and_then(|n| n.strip_prefix('-')).is_some_and(|n| !n.starts_with(|c: char| c.is_ascii_digit()));
    world.names().keys().any(|n| part(n.as_str()))
}

/// By name, `#index`, the name of a building, or a pattern with `*`. In a pattern, `with` leaves only those that have that component.
pub fn entities(world: &World, name: &str, with: Option<&str>) -> Result<Vec<Entity>> {
    let parts = is_building(world, name).then(|| format!("{name}-*"));
    let name = parts.as_deref().unwrap_or(name);
    if !name.contains('*') {
        return world.find(name).map(|e| vec![e]);
    }
    let table = with.map(|c| world.table(c)).transpose()?;
    let has = |e: &Entity| table.map_or(true, |t| t.row_of(e.index).is_some());
    // In a steady order, with `crate-2` before `crate-10`.
    let mut all: Vec<Entity> = world.entities().filter(has).filter(|e| matches(name, &world.name(*e))).collect();
    all.sort_by_key(|e| {
        let name = world.name(*e);
        (stem(&name).to_string(), number(&name), e.index)
    });
    if all.is_empty() {
        let what = with.map(|c| format!(" with {c}")).unwrap_or_default();
        return Err(format!("nothing is called '{name}'{what}"));
    }
    Ok(all)
}

/// `crate` for `crate-12`.
pub fn stem(name: &str) -> &str {
    match name.rsplit_once('-') {
        Some((stem, n)) if !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()) => stem,
        _ if name.starts_with('#') => "#",
        _ => name,
    }
}

fn number(name: &str) -> u32 {
    name.rsplit(|c| c == '-' || c == '#').next().and_then(|n| n.parse().ok()).unwrap_or(0)
}

/// Where an entity is in the world, with all its parents. `None` without a place.
pub fn where_is(world: &World, e: Entity) -> Option<Affine> {
    let one = |e: Entity| -> Option<(Affine, Entity)> {
        let (position, rotation, scale) = (
            world.get(e, "place", "position").ok()?,
            world.get(e, "place", "rotation").ok()?,
            world.get(e, "place", "scale").ok()?,
        );
        let parent = world.get(e, "place", "parent").ok()?;
        let (Value::Vec3(position), Value::Quat(rotation), Value::Vec3(scale), Value::Entity(parent)) =
            (position, rotation, scale, parent)
        else {
            return None;
        };
        Some((Affine { position, rotation, scale }, parent))
    };
    let (mut at, mut parent) = one(e)?;
    if let Ok(Value::Text(j)) = world.get(e, "place", "joint") {
        if j.0 != 0 {
            if let (Ok(Value::Vec3(p)), Ok(Value::Quat(r))) = (
                world.get(e, "socket_pose", "position"),
                world.get(e, "socket_pose", "rotation"),
            ) {
                return Some(Affine { position: p, rotation: r, scale: at.scale });
            }
        }
    }
    // The limit is for parents that go in a circle.
    for _ in 0..64 {
        let Some((above, next)) = one(parent) else { break };
        at = under(&above, &at);
        parent = next;
    }
    Some(at)
}

fn under(above: &Affine, at: &Affine) -> Affine {
    let position: Vec3 = above.position + above.rotation * (above.scale * at.position);
    let rotation: Quat = above.rotation * at.rotation;
    Affine { position, rotation, scale: above.scale * at.scale }
}
