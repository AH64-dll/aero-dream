//! Marks get older and go, and explosions leave soot.
use aero_game::{Around, System};
use aero_math::Vec3;
use aero_render::Library;
use aero_script::{row_of, rows, Blast, Component, Mark, Place};
use aero_world::{Entity, Value, World};

/// So many of the engine's own stay. Then the oldest goes.
const MOST: usize = 96;
/// Their name begins with this.
const NAME: &str = "soot";
/// Embers cool quickly so blast floors show dark soot instead of lingering lava carpets.
const COOLS: f32 = 3.2;

pub(crate) struct Marks {
    pub library: Library,
}

/// Metres that the soot of a kilogram of explosive reaches. It grows with the cube root, as fireballs do.
fn reach(power: f32) -> f32 {
    2.6 * aero_math::powf(power.max(1e-3), 1.0 / 3.0)
}

impl System for Marks {
    fn name(&self) -> &'static str {
        "marks"
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        let (ids, list) = rows::<Mark>(world);
        let aging: Vec<(u32, Mark)> = ids.iter().zip(list).filter(|m| m.1.seconds > 0.0 || is_hot(world, *m.0, m.1)).map(|m| (*m.0, *m.1)).collect();
        for (index, mark) in aging {
            let Some(entity) = world.entity(index) else { continue };
            let age = mark.age + around.dt;
            if mark.seconds > 0.0 && age >= mark.seconds {
                world.despawn(entity);
                continue;
            }
            let _ = world.set(entity, Mark::NAME, "age", &Value::F32(age));
            if is_hot(world, index, &mark) {
                let glow = mark.glow * (1.0 - around.dt * 3.0 / COOLS);
                let _ = world.set(entity, Mark::NAME, "glow", &Value::F32(if glow < 0.02 { 0.0 } else { glow }));
            }
        }
        let booms: Vec<(Vec3, f32)> = self.library.air(|air| air.booms_now().collect());
        for (at, power) in booms {
            self.leave_soot(world, at, power);
        }
    }
}

/// Only what an explosion left cools by itself.
fn is_hot(world: &World, index: u32, mark: &Mark) -> bool {
    mark.glow > 0.0 && world.entity(index).is_some_and(|e| world.name(e).starts_with(NAME))
}

impl Marks {
    fn leave_soot(&self, world: &mut World, at: Vec3, power: f32) {
        let (ids, blasts) = rows::<Blast>(world);
        let from = ids.iter().zip(blasts).find(|(i, b)| b.power == power && aero_script::placed(world, **i).is_some_and(|p| p.position == at));
        let strength = from.map_or(1.0, |f| f.1.soot);
        if strength <= 0.0 {
            return;
        }
        let size = reach(power) * 2.0;
        let own: Vec<(Entity, Mark, Vec3)> = {
            let (ids, marks) = rows::<Mark>(world);
            let one = |(i, m): (&u32, &Mark)| {
                let e = world.entity(*i)?;
                world.name(e).starts_with(NAME).then_some((e, *m, row_of::<Place>(world, *i)?.position))
            };
            ids.iter().zip(marks).filter_map(one).collect()
        };
        // Where there is some already, it only gets hot again.
        if let Some((entity, mark, _)) = own.iter().find(|(_, m, p)| p.distance(at) < size * 0.12 && m.size >= size * 0.8) {
            let _ = world.set(*entity, Mark::NAME, "glow", &Value::F32(mark.glow.max(GLOW)));
            return;
        }
        let number = |e: Entity| world.name(e)[NAME.len()..].parse::<u32>().unwrap_or(0);
        let oldest = own.iter().map(|o| (number(o.0), o.0)).min_by_key(|o| o.0).filter(|_| own.len() >= MOST);
        let name = format!("{NAME}{}", own.iter().map(|o| number(o.0)).max().unwrap_or(0) + 1);
        if let Some((_, oldest)) = oldest {
            world.despawn(oldest);
        }
        let kind = world.texts.put("soot");
        let entity = world.spawn(Some(&name));
        for (component, field, value) in [
            (Place::NAME, "position", Value::Vec3(at)),
            (Mark::NAME, "kind", Value::Text(kind)),
            (Mark::NAME, "size", Value::F32(size.clamp(0.01, 1000.0))),
            (Mark::NAME, "strength", Value::F32(strength)),
            (Mark::NAME, "glow", Value::F32(GLOW)),
        ] {
            let done = world.table_number(component).and_then(|t| world.add(entity, t)).and_then(|_| world.set(entity, component, field, &value));
            if let Err(why) = done {
                eprintln!("soot: {why}");
            }
        }
    }
}

/// How bright fresh embers are.
const GLOW: f32 = 2.6;
