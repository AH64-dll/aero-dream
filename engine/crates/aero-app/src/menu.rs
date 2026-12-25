//! Plays `button`: a player goes through a menu with keys, a pad or the mouse.
use aero_game::{Around, System};
use aero_math::{Vec2, Vec4};
use aero_script::{row_of, rows, rows_mut, Button, Component, Controls, Label, Place, Sprite};
use aero_world::bytes::{put_words, Reader};
use aero_world::{Entity, Event, World};

type Result<T> = std::result::Result<T, String>;

/// How far a stick has to go.
const LEAST: f32 = 0.5;
/// Seconds until a held key goes on, and from then on between two steps.
const FIRST: f32 = 0.4;
const NEXT: f32 = 0.13;
/// What still reaches the game, so that it can close the menu.
const PASSED: u32 = Controls::MENU | Controls::DASH;

#[derive(Default)]
pub(crate) struct Menu {
    /// The way that is held, and seconds until it counts again.
    way: [i32; 2],
    wait: f32,
    pointer: Vec2,
}

/// Whether there is something to choose, so that the mouse has to be free.
pub(crate) fn is_open(world: &World) -> bool {
    rows::<Button>(world).1.iter().any(|b| b.on != 0)
}

/// The next one that way, or else the furthest one on the other side.
fn next(all: &[(u32, Vec2)], from: Vec2, way: [i32; 2]) -> Option<u32> {
    let way = Vec2::new(way[0] as f32, way[1] as f32);
    let far = |p: Vec2| {
        let to = p - from;
        let along = to.dot(way);
        // Beside the way counts more, so that columns stay columns.
        (along, along.abs() + (to - way * along).length() * 2.0)
    };
    let ahead = all.iter().filter(|b| far(b.1).0 > 1e-3).min_by(|a, b| far(a.1).1.total_cmp(&far(b.1).1));
    let around = || {
        let back = all.iter().filter(|b| far(b.1).0 < -1e-3);
        back.max_by(|a, b| (far(a.1).0.abs() * 3.0 - far(a.1).1).total_cmp(&(far(b.1).0.abs() * 3.0 - far(b.1).1)))
    };
    ahead.or_else(around).map(|b| b.0)
}

impl System for Menu {
    fn name(&self) -> &'static str {
        "menu"
    }

    /// Before the scripts, so that they see neither a step nor a jump that was meant for the menu.
    fn before(&mut self, world: &mut World, dt: f32) {
        let (entities, list) = rows::<Button>(world);
        if list.is_empty() {
            return;
        }
        // On the screen, x goes from 0 to 1 whatever its shape is, and up and down matter in the same way.
        let mut all: Vec<(u32, Vec2)> = Vec::new();
        for (e, _) in entities.iter().zip(list).filter(|b| b.1.on != 0) {
            let place = row_of::<Place>(world, *e).map_or(Vec2::ZERO, |p| Vec2::new(p.position.x, p.position.y));
            all.push((*e, place));
        }
        all.sort_by(|a, b| a.1.y.total_cmp(&b.1.y).then(a.1.x.total_cmp(&b.1.x)).then(a.0.cmp(&b.0)));
        let old = entities.iter().zip(list).find(|b| b.1.focus != 0 && b.1.on != 0).map(|b| *b.0);
        let mut focus = old.or(all.first().map(|b| b.0));
        let controls = rows::<Controls>(world).1.first().copied().unwrap_or_default();
        let mut chosen = None;
        if !all.is_empty() {
            let step = |v: f32| if v > LEAST { 1 } else if v < -LEAST { -1 } else { 0 };
            let mut way = [step(controls.walk.x), -step(controls.walk.y)];
            if way[1] != 0 {
                way[0] = 0;
            }
            self.wait -= dt;
            if way != self.way || self.wait <= 0.0 {
                self.wait = if way != self.way { FIRST } else { NEXT };
                self.way = way;
                let from = all.iter().find(|b| Some(b.0) == focus).map(|b| b.1);
                if let (true, Some(from)) = (way != [0, 0], from) {
                    focus = next(&all, from, way).or(focus);
                }
            }
            if controls.pressed & (Controls::JUMP | Controls::USE) != 0 {
                chosen = focus;
            }
            let pointer = controls.pointer;
            if pointer.x >= 0.0 {
                // `half` is in parts of the height. Most screens are 16 to 9.
                let is_on = |b: &&(u32, Vec2)| {
                    let half = row_of::<Button>(world, b.0).map_or(Vec2::ZERO, |b| b.half);
                    (pointer.x - b.1.x).abs() <= half.x * 0.5625 && (pointer.y - b.1.y).abs() <= half.y
                };
                let under = all.iter().find(is_on).map(|b| b.0);
                if pointer != self.pointer || controls.pressed & Controls::ATTACK != 0 {
                    focus = under.or(focus);
                }
                if controls.pressed & Controls::ATTACK != 0 {
                    chosen = under;
                }
            }
            self.pointer = pointer;
        }
        self.paint(world, focus);
        if all.is_empty() {
            return;
        }
        for c in rows_mut::<Controls>(world) {
            *c = Controls {
                held: c.held & PASSED, pressed: c.pressed & PASSED, released: c.released, pointer: c.pointer, ..Controls::default()
            };
        }
        if let Some(entity) = chosen.and_then(|e| world.entity(e)) {
            let kind = row_of::<Button>(world, entity.index).map_or_else(Default::default, |b| b.sends);
            let kind = if kind.0 == 0 { world.texts.put("chosen") } else { kind };
            let at = row_of::<Place>(world, entity.index).map_or_else(Default::default, |p| p.position);
            let player = world.table(Controls::NAME).ok().and_then(|t| t.entities().first().copied());
            let target = player.and_then(|p| world.entity(p)).unwrap_or(Entity::NONE);
            world.events.send(Event { kind, source: entity, target, value: 1.0, at });
        }
    }

    fn step(&mut self, _: &mut World, _: &Around) {}

    fn save(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let floats = [self.wait, self.pointer.x, self.pointer.y].map(f32::to_bits);
        put_words(&mut out, &[self.way[0] as u32, self.way[1] as u32, floats[0], floats[1], floats[2]]);
        out
    }

    fn load(&mut self, _: &World, bytes: &[u8]) -> Result<()> {
        *self = Menu::default();
        if !bytes.is_empty() {
            let w = Reader::new(bytes).words(5)?;
            let f = |i: usize| Some(f32::from_bits(w[i])).filter(|v| v.is_finite()).unwrap_or(0.0);
            *self = Menu { way: [w[0] as i32, w[1] as i32], wait: f(2), pointer: Vec2::new(f(3), f(4)) };
        }
        Ok(())
    }
}

impl Menu {
    /// Shows which one the player is on. Writes only what is different.
    fn paint(&self, world: &mut World, focus: Option<u32>) {
        let (entities, list) = rows::<Button>(world);
        let wanted: Vec<(u32, u32, Vec4, u32)> = entities
            .iter()
            .zip(list)
            .map(|(e, b)| {
                let is_focus = (Some(*e) == focus) as u32;
                (*e, is_focus, if is_focus != 0 { b.chosen } else { b.color }, b.focus)
            })
            .collect();
        for (row, (e, is_focus, color, was)) in wanted.into_iter().enumerate() {
            if was != is_focus {
                rows_mut::<Button>(world)[row].focus = is_focus;
            }
            let row = |world: &World, name: &str| world.table(name).ok().and_then(|t| t.row_of(e));
            if let Some(label) = row_of::<Label>(world, e).copied() {
                if let Some(row) = row(world, Label::NAME).filter(|_| label.color != color) {
                    rows_mut::<Label>(world)[row].color = color;
                }
            } else if let Some(sprite) = row_of::<Sprite>(world, e).copied() {
                if let Some(row) = row(world, Sprite::NAME).filter(|_| sprite.tint != color) {
                    rows_mut::<Sprite>(world)[row].tint = color;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aero_math::Vec3;
    use aero_world::Value;

    fn menu() -> (World, Vec<Entity>, Entity) {
        let mut world = World::new();
        for schema in aero_script::engine_schemas() {
            world.define(schema).unwrap();
        }
        let mut buttons = Vec::new();
        for (i, name) in ["play", "options", "leave"].iter().enumerate() {
            let e = world.spawn(Some(name));
            for c in ["place", "button", "label"] {
                world.add(e, world.table_number(c).unwrap()).unwrap();
            }
            world.set(e, "place", "position", &Value::Vec3(Vec3::new(0.5, 0.3 + 0.1 * i as f32, 0.0))).unwrap();
            let event = world.texts.put(name);
            world.set(e, "button", "sends", &Value::Text(event)).unwrap();
            buttons.push(e);
        }
        let player = world.spawn(Some("player"));
        world.add(player, world.table_number("controls").unwrap()).unwrap();
        (world, buttons, player)
    }

    fn does(world: &mut World, menu: &mut Menu, controls: Controls) -> Vec<String> {
        rows_mut::<Controls>(world)[0] = controls;
        menu.before(world, 1.0 / 60.0);
        world.end_tick();
        world.events.last().iter().map(|e| world.texts.get(e.kind).to_string()).collect()
    }

    #[test]
    fn keys_go_down_and_choose() {
        let (mut world, buttons, player) = menu();
        let mut m = Menu::default();
        let down = Controls { walk: Vec2::new(0.0, -1.0), ..Controls::default() };
        let on = |world: &World| buttons.iter().position(|b| row_of::<Button>(world, b.index).unwrap().focus == 1);
        does(&mut world, &mut m, Controls::default());
        assert_eq!(on(&world), Some(0));
        for expected in [1, 2, 0] {
            // Held for some ticks, it is still one step.
            does(&mut world, &mut m, down);
            does(&mut world, &mut m, down);
            assert_eq!(on(&world), Some(expected));
            assert_eq!(row_of::<Controls>(&world, player.index).unwrap().walk, Vec2::ZERO);
            does(&mut world, &mut m, Controls::default());
        }
        let jump = Controls { held: Controls::JUMP, pressed: Controls::JUMP, ..Controls::default() };
        assert_eq!(does(&mut world, &mut m, jump), ["play"]);
        assert_eq!(row_of::<Controls>(&world, player.index).unwrap().pressed, 0);
    }

    #[test]
    fn a_click_counts_where_it_is() {
        let (mut world, _, _) = menu();
        let mut m = Menu::default();
        let click = |y| Controls { pointer: Vec2::new(0.55, y), pressed: Controls::ATTACK, held: Controls::ATTACK, ..Controls::default() };
        assert_eq!(does(&mut world, &mut m, click(0.41)), ["options"]);
        assert!(does(&mut world, &mut m, click(0.9)).is_empty());
        assert!(is_open(&world));
    }
}
