//! Plays `timeline`: values that change with time, and events at certain moments.
use aero_game::{Around, System};
use aero_live::{commands, words};
use aero_math::{lerp, sin, PI};
use aero_script::{row_of, rows, rows_mut, Place, Timeline};
use aero_world::{Entity, Event, Value, World};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ease {
    Smooth,
    Linear,
    In,
    Out,
    Back,
    Bounce,
    Jump,
}

const EASES: [(&str, Ease); 7] = [
    ("smooth", Ease::Smooth), ("linear", Ease::Linear), ("in", Ease::In), ("out", Ease::Out), ("back", Ease::Back),
    ("bounce", Ease::Bounce), ("jump", Ease::Jump),
];

impl Ease {
    fn at(self, t: f32) -> f32 {
        let u = 1.0 - t;
        match self {
            Ease::Smooth => t * t * (3.0 - 2.0 * t),
            Ease::Linear => t,
            Ease::In => t * t * t,
            Ease::Out => 1.0 - u * u * u,
            // A little too far, and then back.
            Ease::Back => 1.0 - u * u * (u * 2.7 - 1.7),
            // It arrives, and jumps twice, each time lower.
            Ease::Bounce => {
                let (from, long, high) = match t {
                    t if t < 0.4 => return t * t / 0.16,
                    t if t < 0.75 => (0.4, 0.35, 0.2),
                    _ => (0.75, 0.25, 0.06),
                };
                1.0 - high * sin((t - from) / long * PI)
            }
            Ease::Jump => if t < 1.0 { 0.0 } else { 1.0 },
        }
    }
}

struct Key {
    at: f32,
    value: String,
    ease: Ease,
}

/// One value, with its keys in the order of their times.
struct Track {
    /// Empty is the entity that has the timeline.
    entity: String,
    component: String,
    field: String,
    keys: Vec<Key>,
}

#[derive(Default)]
struct Plan {
    tracks: Vec<Track>,
    events: Vec<(f32, String)>,
    length: f32,
}

impl Plan {
    fn read(text: &str) -> Result<Plan> {
        let mut plan = Plan::default();
        for line in commands(text) {
            let all = words(&line);
            let (first, rest) = all.split_first().ok_or("an empty key")?;
            let at: f32 = first.parse().ok().filter(|t: &f32| t.is_finite() && *t >= 0.0).ok_or_else(|| {
                format!("'{line}' has to begin with its second, as in: 1.5 door.place.position=0,2,0")
            })?;
            plan.length = plan.length.max(at);
            // It counts for the whole key, wherever it stands in it.
            let named = |word: &String| EASES.iter().find(|e| e.0 == word).map(|e| e.1);
            let ease = rest.iter().find_map(named).unwrap_or(Ease::Smooth);
            for word in rest.iter().filter(|w| named(w).is_none()) {
                if let Some(event) = word.strip_prefix('!') {
                    plan.events.push((at, event.into()));
                    continue;
                }
                let (address, value) = word.split_once('=').ok_or_else(|| {
                    let known: Vec<&str> = EASES.iter().map(|e| e.0).collect();
                    format!("'{word}' is no ENTITY.COMPONENT.FIELD=VALUE, no !EVENT, and none of {}", known.join(" "))
                })?;
                let mut parts = address.rsplitn(3, '.');
                let (Some(field), Some(component)) = (parts.next(), parts.next()) else {
                    return Err(format!("'{address}' needs a component and a field"));
                };
                let entity = parts.next().unwrap_or("");
                let is_same = |t: &&mut Track| t.entity == entity && t.component == component && t.field == field;
                let key = Key { at, value: value.into(), ease };
                match plan.tracks.iter_mut().find(is_same) {
                    Some(track) => track.keys.push(key),
                    None => plan.tracks.push(Track {
                        entity: entity.into(),
                        component: component.into(),
                        field: field.into(),
                        keys: vec![key],
                    }),
                }
            }
        }
        plan.tracks.iter_mut().for_each(|t| t.keys.sort_by(|a, b| a.at.total_cmp(&b.at)));
        plan.events.sort_by(|a, b| a.0.total_cmp(&b.0));
        // A single key at 0 is still something that happens.
        plan.length = plan.length.max(1e-3);
        Ok(plan)
    }
}

/// A part of the time that a tick goes through. The second may be before the first.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Way(f32, f32);

impl Way {
    /// Whether it comes by. Where one ends and the next begins counts once, and the ends of all time always.
    fn passes(self, at: f32, length: f32) -> bool {
        let Way(from, to) = self;
        if to >= from {
            from <= at && at < to || at >= length && to >= length
        } else {
            to < at && at <= from || at <= 0.0 && to <= 0.0
        }
    }
}

/// Where a timeline goes in one tick: the ways, its new speed, and whether it has ended.
fn go(t: &Timeline, length: f32, dt: f32) -> (Vec<Way>, f32, bool) {
    let step = t.speed * dt;
    let from = t.time.clamp(0.0, length);
    let to = from + step;
    if (0.0..length).contains(&to) && (to > 0.0 || step > 0.0) {
        return (vec![Way(from, to)], t.speed, false);
    }
    let (end, start) = if step > 0.0 { (length, 0.0) } else { (0.0, length) };
    match t.repeat {
        0 => (vec![Way(from, end)], t.speed, true),
        1 => {
            // At most once around, however short it is.
            let over = (to - end).abs() % length;
            (vec![Way(from, end), Way(start, if step > 0.0 { over } else { length - over })], t.speed, false)
        }
        _ => (vec![Way(from, end)], -t.speed, false),
    }
}

#[derive(Default)]
pub(crate) struct Timelines {
    /// By the number of the text.
    plans: BTreeMap<u32, Rc<Result<Plan>>>,
    said: BTreeSet<String>,
    troubles: Vec<String>,
}

impl Timelines {
    fn trouble(&mut self, world: &World, entity: Entity, why: &str) {
        let line = format!("{}.timeline: {why}", world.name(entity));
        if self.said.len() < 1000 && self.said.insert(line.clone()) {
            self.troubles.push(line);
        }
    }
}

fn mixed(a: Value, b: Value, t: f32) -> Option<Value> {
    Some(match (a, b) {
        (Value::F32(a), Value::F32(b)) => Value::F32(lerp(a, b, t)),
        (Value::Vec2(a), Value::Vec2(b)) => Value::Vec2(a.lerp(b, t)),
        (Value::Vec3(a), Value::Vec3(b)) => Value::Vec3(a.lerp(b, t)),
        (Value::Vec4(a), Value::Vec4(b)) => Value::Vec4(a.lerp(b, t)),
        (Value::Quat(a), Value::Quat(b)) => Value::Quat(a.slerp(b, t)),
        _ => return None,
    })
}

fn value(world: &mut World, component: &str, field: &str, words: &str) -> Result<Value> {
    let kind = world.table(component)?.schema().field(field)?.kind;
    let found = world.find(words).ok();
    Value::parse(kind, words, &mut world.texts, &|_| found).map_err(|why| format!("{component}.{field}: {why}"))
}

fn show(world: &mut World, own: Entity, track: &Track, ways: &[Way], length: f32) -> Result<()> {
    let now = ways.last().map_or(0.0, |w| w.1);
    let Some(last) = track.keys.iter().rposition(|k| k.at <= now) else { return Ok(()) };
    let entity = if track.entity.is_empty() { own } else { world.find(&track.entity)? };
    let (key, next) = (&track.keys[last], track.keys.get(last + 1));
    let from = value(world, &track.component, &track.field, &key.value)?;
    let mut to = None;
    if let Some(next) = next {
        let share = next.ease.at((now - key.at) / (next.at - key.at).max(1e-6));
        to = mixed(from, value(world, &track.component, &track.field, &next.value)?, share);
    }
    // After its last key, and between things that can't be mixed, a value belongs to others again.
    if to.is_none() && !ways.iter().any(|w| track.keys.iter().any(|k| w.passes(k.at, length))) {
        return Ok(());
    }
    world.set(entity, &track.component, &track.field, &to.unwrap_or(from))
}

impl System for Timelines {
    fn name(&self) -> &'static str {
        "timeline"
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        let (entities, list) = rows::<Timeline>(world);
        let moves = |t: &Timeline| t.speed != 0.0 && t.keys.0 != 0;
        let all: Vec<(u32, Timeline)> = entities.iter().zip(list).filter(|e| moves(e.1)).map(|(e, t)| (*e, *t)).collect();
        for (index, mut t) in all {
            let Some(entity) = world.entity(index) else { continue };
            let plan = self.plans.entry(t.keys.0).or_insert_with(|| Rc::new(Plan::read(world.texts.get(t.keys)))).clone();
            let plan = match &*plan {
                Ok(plan) => plan,
                Err(why) => {
                    self.trouble(world, entity, why);
                    continue;
                }
            };
            let is_over = if t.speed > 0.0 { t.time >= plan.length } else { t.time <= 0.0 };
            if t.repeat == 0 && is_over {
                continue;
            }
            let (ways, speed, is_done) = go(&t, plan.length, around.dt);
            (t.time, t.speed) = (ways.last().map_or(t.time, |w| w.1), speed);
            // Written first, so that a key can also set this timeline.
            let row = world.table("timeline").ok().and_then(|table| table.row_of(index));
            if let Some(own) = row.and_then(|row| rows_mut::<Timeline>(world).get_mut(row)) {
                *own = t;
            }
            for track in &plan.tracks {
                if let Err(why) = show(world, entity, track, &ways, plan.length) {
                    self.trouble(world, entity, &why);
                }
            }
            let at = row_of::<Place>(world, index).map_or_else(Default::default, |p| p.position);
            let events = ways.iter().flat_map(|w| plan.events.iter().filter(|e| w.passes(e.0, plan.length)));
            for name in events.map(|e| e.1.as_str()).chain(is_done.then_some("done")) {
                let kind = world.texts.put(name);
                world.events.send(Event { kind, source: entity, target: Entity::NONE, value: t.time, at });
            }
        }
    }

    fn load(&mut self, _: &World, _: &[u8]) -> Result<()> {
        // Texts of another game may have the same numbers.
        self.plans.clear();
        Ok(())
    }

    fn troubles(&mut self) -> Vec<String> {
        std::mem::take(&mut self.troubles)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aero_jobs::Pool;
    use aero_math::Vec3;
    use aero_script::Component;

    fn played(keys: &str, repeat: u32, ticks: u32) -> (World, Entity, Vec<String>, Timelines) {
        let mut world = World::new();
        for schema in aero_script::engine_schemas() {
            world.define(schema).unwrap();
        }
        let e = world.spawn(Some("door"));
        for name in [Place::NAME, Timeline::NAME] {
            world.add(e, world.table_number(name).unwrap()).unwrap();
        }
        let keys = world.texts.put(keys);
        world.set(e, "timeline", "keys", &Value::Text(keys)).unwrap();
        world.set(e, "timeline", "repeat", &Value::U32(repeat)).unwrap();
        let (mut all, pool, mut events) = (Timelines::default(), Pool::new(1), Vec::new());
        for _ in 0..ticks {
            all.step(&mut world, &Around::alone(&pool, 0.1));
            world.end_tick();
            events.extend(world.events.last().iter().map(|e| world.texts.get(e.kind).to_string()));
        }
        (world, e, events, all)
    }

    fn height(world: &World, e: Entity) -> f32 {
        row_of::<Place>(world, e.index).unwrap().position.y
    }

    #[test]
    fn a_door_opens_and_says_so() {
        let keys = "0 place.position=0,0,0 !begin; 1 place.position=0,2,0 linear !open";
        let (world, e, events, _) = played(keys, 0, 5);
        assert!((height(&world, e) - 1.0).abs() < 1e-4 && events == ["begin"], "{events:?}");
        let (mut world, e, events, mut all) = played(keys, 0, 20);
        assert!((height(&world, e) - 2.0).abs() < 1e-4 && events == ["begin", "open", "done"], "{events:?}");
        // It is over, and doesn't hold the door any longer.
        world.set(e, "place", "position", &Value::Vec3(Vec3::ZERO)).unwrap();
        all.step(&mut world, &Around::alone(&Pool::new(1), 0.1));
        assert_eq!(height(&world, e), 0.0);
    }

    #[test]
    fn it_repeats() {
        let keys = "0 place.position=0,0,0; 1 place.position=0,2,0 linear; 0.5 !half";
        let (_, _, events, _) = played(keys, 1, 30);
        assert_eq!(events, ["half"; 3]);
        let (world, e, events, _) = played(keys, 2, 15);
        assert!((height(&world, e) - 1.0).abs() < 0.21 && events.len() == 2, "{} {events:?}", height(&world, e));
    }

    #[test]
    fn mistakes_are_told_once() {
        for (keys, what) in [("door", "second"), ("0 place.position", "EVENT"), ("0 dor.place.position=0,0,0", "dor")] {
            let (_, _, _, mut all) = played(keys, 1, 5);
            let troubles = all.troubles();
            assert!(troubles.len() == 1 && troubles[0].contains(what), "{troubles:?}");
        }
    }

    #[test]
    fn eases_begin_and_end() {
        for (name, ease) in EASES {
            assert!(ease.at(0.0).abs() < 1e-4 && (ease.at(1.0) - 1.0).abs() < 1e-4, "{name}");
        }
    }
}
