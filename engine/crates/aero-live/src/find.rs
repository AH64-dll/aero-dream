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

/// By name, `#index`, or a pattern with `*`. In a pattern, `with` leaves only those that have that component.
pub fn entities(world: &World, name: &str, with: Option<&str>) -> Result<Vec<Entity>> {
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
