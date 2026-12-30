//! What the renderer takes from the world: where things are at the last two ticks, and what they look like.
use crate::camera::Eye;
use crate::data::LightData;
use crate::marks::MarkSeen;
use crate::things::{Changes, Things, Tracks};
use aero_math::{cos, exp, sin, Affine, Quat, Vec2, Vec3, Vec4};
use aero_script::{row_of, rows, Bones2D, Camera, Component, Effect, Graphics, Label, Light, Locomotion, Look, Mark, Mover, Panel, Place, Sky, Smoke, Sprite, TileMap2D, Tiles, Walker, Water};
use aero_world::{Entity, World};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Before the number of an entity: its panel. No file is called like that.
pub(crate) const PANEL: &str = "panel:";

#[derive(Clone)]
pub(crate) struct Words {
    pub entity: Entity,
    pub label: Label,
    pub text: String,
    /// The file of its font, or nothing.
    pub font: String,
}

#[derive(Clone, Copy)]
pub(crate) struct Picture2d {
    pub entity: Entity,
    pub sprite: Sprite,
    /// Its number in `Scene::pictures`.
    pub image: u32,
    /// 1 and its number in `Scene::maps`, if it is a whole level of tiles.
    pub map: u32,
    /// The same in `Scene::bends`, if it has bones.
    pub bend: u32,
    /// Its picture is a screen of the interface.
    pub is_panel: bool,
}

pub(crate) struct EffectSeen {
    pub entity: Entity,
    pub effect: Effect,
    pub kind: String,
    /// When it appeared, or when its last burst came.
    pub since: f64,
}

impl EffectSeen {
    /// Rain and snow are around the camera, wherever they were put.
    pub fn is_weather(&self) -> bool {
        matches!(self.kind.as_str(), "rain" | "snow")
    }

    /// It goes on until it is turned off.
    pub fn is_lasting(&self) -> bool {
        self.effect.on != 0 && !self.is_weather() && self.kind != "explosion" && !self.kind.is_empty()
    }
}

#[derive(Default)]
pub struct Scene {
    pub(crate) smokes: Vec<(Entity, Smoke)>,
    pub(crate) waters: Vec<(Entity, Water)>,
    pub(crate) marks: Vec<MarkSeen>,
    pub(crate) words: Vec<Words>,
    pub(crate) sprites: Vec<Picture2d>,
    /// Levels of tiles, and the numbers of the texts that each was read from.
    pub(crate) maps: Vec<([u32; 2], Rc<Tiles>)>,
    /// Sprites with bones.
    pub(crate) bends: Vec<crate::bends::Bend>,
    /// Names of the images that sprites use. The first is none. Those of panels begin with `PANEL`.
    pub(crate) pictures: Vec<String>,
    pub(crate) effects: Vec<EffectSeen>,
    /// Seconds in a tick.
    pub dt: f32,
    tracks: Tracks,
    pub(crate) things: Things,
    /// Which scene it is among all, and how often it was updated.
    pub(crate) number: u64,
    pub(crate) version: u64,
    /// What the last updates found, by turns.
    changes: [Changes; KEEPS],
    pub sky: Sky,
    pub look: Look,
    /// What the player chose, if the game lets them.
    pub graphics: Option<Graphics>,
    pub seconds: f64,
    lights: Vec<(Entity, Light)>,
    cameras: Vec<(Entity, Camera)>,
    /// The one that the person here sees through.
    view: Option<Entity>,
    /// Whom it follows, if the engine moves it: that one, its `Mover`, and how high above its place the eye turns.
    leader: Option<(Entity, Mover, f32)>,
    /// Who the camera hangs on, if that is a person or an animal.
    pub own: Option<Entity>,
    /// What hangs at the bones of that body.
    pub held: Vec<Entity>,
    /// How the head of who sits there was and is moved, and how much of that the camera follows.
    pub head: Option<([Affine; 2], f32)>,
    /// Where the neck of who sits there is at rest, and how it was and is moved.
    pub neck: Option<(Vec3, [Affine; 2])>,
    /// How far that player has turned since, at the last tick and now. See `aero_game::Game::ahead`.
    pub ahead: [Vec2; 2],
    /// How far each camera went in the last tick, or `None` if it jumped: that is a cut, and not a fast flight.
    paces: Vec<(Entity, Option<f32>)>,
    tick: Option<u64>,
}

/// Updates that views may miss without looking at everything again.
const KEEPS: usize = 8;
/// How far eyes are from where they would be on top of the neck, when they look like this.
fn nod(rotation: Quat) -> Vec3 {
    const EYES: Vec3 = Vec3::new(0.0, 0.08, -0.1);
    rotation * EYES - Vec3::Y * EYES.y
}

/// Candela and lux to the renderer's own unit.
const LAMP: f32 = 0.05;

impl Scene {
    pub fn new() -> Self {
        Self::default()
    }

    /// Call it after each tick, and before a picture of a world that stands still but may have been edited.
    pub fn update(&mut self, world: &World, dt: f32) {
        let is_new_tick = self.tick != Some(world.tick);
        // Going back in time, or far forward, is another game. Nothing moves between the two.
        let follows = self.tick.is_some_and(|t| world.tick >= t && world.tick <= t + 1);
        self.tick = Some(world.tick);
        self.seconds = world.tick as f64 * dt as f64;
        self.dt = dt;
        self.version += 1;
        let changes = &mut self.changes[self.version as usize % KEEPS];
        changes.clear();
        let is_littered = self.things.is_littered();
        if is_littered {
            self.things.forget(changes);
        }
        let others = self.tracks.update(world, is_new_tick, follows, &mut changes.moved);
        let is_strange = self.things.update(world, &self.tracks, others, changes);
        if self.number == 0 || is_littered || is_strange {
            // The shapes have other numbers now: whoever follows starts again.
            static NEXT: AtomicU64 = AtomicU64::new(1);
            self.number = NEXT.fetch_add(1, Ordering::Relaxed);
        }
        self.collect(world);
        if is_new_tick {
            self.find_cuts();
        }
    }

    fn find_cuts(&mut self) {
        let old = std::mem::take(&mut self.paces);
        self.paces = self.cameras.iter().filter_map(|(entity, _)| {
            let (from, to) = (self.place(*entity, 0.0)?, self.place(*entity, 1.0)?);
            let way = (to.position - from.position).length();
            let known = old.iter().find(|o| o.0 == *entity).and_then(|o| o.1).unwrap_or(0.0);
            // Nothing that is looked from starts so suddenly or turns more than 60 degrees in a tick.
            let jumps = way > 1.0 + known * 3.0 || from.rotation.dot(to.rotation).abs() < 0.866;
            Some((*entity, (!jumps).then_some(way)))
        }).collect();
    }

    /// What became different after the update with this number, or `None` if that is forgotten.
    pub(crate) fn changes_since(&self, version: u64) -> Option<impl Iterator<Item = &Changes>> {
        let is_known = version <= self.version && self.version - version < KEEPS as u64;
        is_known.then(|| (version + 1..=self.version).map(|v| &self.changes[v as usize % KEEPS]))
    }

    /// Those that move between the last two ticks.
    pub(crate) fn moving(&self) -> &[u32] {
        &self.changes[self.version as usize % KEEPS].moved
    }

    /// How many things there are to draw.
    pub fn count(&self) -> usize {
        self.things.items.len()
    }

    fn collect(&mut self, world: &World) {
        self.collect_flat(world);
        self.collect_effects(world);
        self.marks = pairs::<Mark>(world).into_iter().filter_map(|(entity, mark)| {
            let on = Some(row_of::<Place>(world, entity.index)?.parent).filter(|p| !p.is_none());
            // It goes with the thing that it was on.
            if on.is_some_and(|on| !world.is_alive(on)) {
                return None;
            }
            let word = |t| world.texts.get(t).to_string();
            Some(MarkSeen { entity, on, mark, kind: word(mark.kind), image: word(mark.image) })
        }).collect();
        self.smokes = pairs(world);
        self.waters = pairs(world);
        let with = |table: &str| world.table(table).is_ok_and(|t| !t.is_empty());
        self.sky = if with(Sky::NAME) { rows::<Sky>(world).1[0] } else { Sky::start() };
        self.graphics = aero_script::own::<Graphics>(world);
        self.look = if with(Look::NAME) { rows::<Look>(world).1[0] } else { Look::start() };
        self.lights = pairs(world);
        self.cameras = pairs(world);
        self.view = aero_script::view_of(world, world.me);
        let parent = self.view.and_then(|v| row_of::<Place>(world, v.index)).map(|p| p.parent).filter(|p| world.is_alive(*p));
        self.own = parent.filter(|p| row_of::<Locomotion>(world, p.index).is_some());
        self.held.clear();
        if let Some(own) = self.own {
            let hangs = pairs::<Place>(world).into_iter().filter(|(_, p)| p.parent == own && p.joint.0 != 0);
            self.held.extend(hangs.map(|(e, _)| e));
        }
        self.leader = parent.and_then(|p| Some((p, *row_of::<Mover>(world, p.index)?, row_of::<Walker>(world, p.index).map_or(0.6, |w| w.height * 0.35))));
    }

    fn collect_flat(&mut self, world: &World) {
        self.sprites.clear();
        self.pictures.clear();
        self.pictures.push(String::new());
        let mut known = BTreeMap::from([(0, 0)]);
        let pictures = &mut self.pictures;
        let mut number = |image: aero_world::Text| {
            *known.entry(image.0).or_insert_with(|| {
                pictures.push(world.texts.get(image).to_string());
                pictures.len() as u32 - 1
            })
        };
        let old_bends = std::mem::take(&mut self.bends);
        for (entity, sprite) in pairs::<Sprite>(world) {
            let bones = row_of::<Bones2D>(world, entity.index);
            if let Some(bones) = bones {
                self.bends.push(crate::bends::Bend::new(world, entity, bones, &sprite, &old_bends));
            }
            let bend = bones.map_or(0, |_| self.bends.len() as u32);
            self.sprites.push(Picture2d { entity, sprite, image: number(sprite.image), map: 0, bend, is_panel: false });
        }
        let before = std::mem::take(&mut self.maps);
        for (entity, map) in pairs::<TileMap2D>(world) {
            let texts = [map.rows.0, map.letters.0];
            // A level is large and seldom changes, so it is read once.
            let old = before.iter().find(|m| m.0 == texts).map(|m| m.1.clone());
            let read = || Rc::new(Tiles::read(world.texts.get(map.rows), world.texts.get(map.letters), ""));
            self.maps.push((texts, old.unwrap_or_else(read)));
            let size = Vec2::splat(map.tile_size);
            let sprite = Sprite { size, tint: map.tint, sheet: map.sheet, layer: map.layer, ..Sprite::start() };
            self.sprites.push(Picture2d { entity, sprite, image: number(map.image), map: self.maps.len() as u32, bend: 0, is_panel: false });
        }
        for (entity, panel) in pairs::<Panel>(world) {
            self.pictures.push(format!("{PANEL}{}", entity.index));
            let sprite = Sprite { size: panel.size, layer: panel.layer, lit: panel.lit, ..Sprite::start() };
            self.sprites.push(Picture2d { entity, sprite, image: self.pictures.len() as u32 - 1, map: 0, bend: 0, is_panel: true });
        }
        let words = pairs::<Label>(world).into_iter();
        let read = |t| world.texts.get(t).to_string();
        self.words = words.map(|(entity, label)| Words { entity, label, text: read(label.text), font: read(label.font) }).collect();
    }

    fn collect_effects(&mut self, world: &World) {
        let old = std::mem::take(&mut self.effects);
        for (entity, effect) in pairs::<Effect>(world) {
            let before = old.iter().find(|e| e.entity == entity && e.effect.burst == effect.burst && e.since <= self.seconds);
            let since = before.map_or(self.seconds, |e| e.since);
            self.effects.push(EffectSeen { entity, effect, kind: world.texts.get(effect.kind).to_string(), since });
        }
    }

    /// Where it is on the picture between two ticks.
    pub fn place(&self, entity: Entity, part: f32) -> Option<Affine> {
        self.tracks.place(entity, part)
    }

    /// The camera with the highest rank, or the one of this entity. Any entity with a place can be looked from.
    pub fn eye(&self, from: Option<Entity>, part: f32) -> Eye {
        let found = match from {
            Some(e) => Some((e, self.cameras.iter().find(|c| c.0 == e).map_or(Camera::default(), |c| c.1))),
            None => self.cameras.iter().find(|c| Some(c.0) == self.view).copied(),
        };
        let jumps = |e: Entity| self.paces.iter().any(|p| p.0 == e && p.1.is_none());
        let seen = found.and_then(|(e, camera)| {
            let place = self.place(e, if jumps(e) { 1.0 } else { part })?;
            Some((if Some(e) == self.view { self.nodding(self.at_head(place, part)) } else { place }, camera))
        });
        match seen {
            Some((place, camera)) => Eye { place: if from.is_none() { self.shaken(self.turned(place, part), &camera, part) } else { place }, camera },
            None => Eye::default_view(),
        }
    }

    /// The eyes of who sits are where the head is, whatever it does.
    fn at_head(&self, place: Affine, part: f32) -> Affine {
        let Some(((head, much), own)) = self.head.zip(self.own.and_then(|o| self.place(o, part))) else { return place };
        let to = own.point(head[0].lerp(&head[1], part).point(own.inverse_point(place.position)));
        Affine { position: place.position.lerp(to, much), ..place }
    }

    /// Where the neck of who sees this is drawn if this is the eye, and how high it is at rest. And how far the body is
    /// moved for that: movements lean and hurry ahead, and nobody's chest gets before the own eyes.
    pub(crate) fn own_neck(&self, eye: &Eye, part: f32) -> Option<(Vec4, Vec3)> {
        let (rest, moved) = self.neck.filter(|_| self.leader.is_some_and(|l| l.1.view == 0))?;
        if (self.eye(self.view, part).place.position - eye.place.position).length() > 0.3 {
            return None;
        }
        // Where the collar ends.
        let rest = rest + Vec3::Y * 0.05;
        let now = self.place(self.own?, part)?.child(&moved[0].lerp(&moved[1], part));
        let (at, leans) = (now.point(rest), now.rotation * Vec3::Y);
        let below = eye.place.position - nod(eye.place.rotation) - Vec3::Y * 0.1 - at;
        // The chest is before the neck of who leans ahead.
        let much = (1.0 - leans.y * leans.y).max(0.0).sqrt();
        let shift = Vec3::new(below.x - leans.x * 0.3, below.y.min(0.0) - much * 0.15, below.z - leans.z * 0.3) * (1.0 - self.head.map_or(0.0, |h| h.1));
        Some(((at + shift).extend(rest.y), shift))
    }

    /// Where the eye is once the world knows how far its player has turned.
    fn turned(&self, place: Affine, part: f32) -> Affine {
        let look = self.ahead[0] + (self.ahead[1] - self.ahead[0]) * part;
        let Some((leader, mover, height)) = self.leader.filter(|l| look != Vec2::ZERO && l.1.view < 2) else { return place };
        let Some(at) = self.place(leader, part) else { return place };
        let tilt = (mover.tilt + look.y).clamp(-1.45, 1.45) - mover.tilt;
        let around = Quat::from_axis_angle(Vec3::Y, -look.x);
        let rotation = (around * place.rotation * Quat::from_axis_angle(Vec3::X, tilt)).normalize();
        let way = place.position - at.position;
        let position = if mover.view == 0 {
            at.position + around * way
        } else {
            let pivot = Vec3::Y * height;
            at.position + pivot + rotation * (place.rotation.conjugate() * (way - pivot))
        };
        Affine { position, rotation, ..place }
    }

    /// Eyes are in front of the neck, and go around it when somebody looks down at the own feet.
    fn nodding(&self, place: Affine) -> Affine {
        if self.neck.is_none() || self.leader.is_none_or(|l| l.1.view != 0) {
            return place;
        }
        Affine { position: place.position + nod(place.rotation), ..place }
    }

    /// A picture trembles, but nobody's aim does: only the eye moves.
    fn shaken(&self, place: Affine, camera: &Camera, part: f32) -> Affine {
        let much = self.look.shake * self.look.shake;
        if much <= 0.0 {
            return place;
        }
        let t = (self.seconds + (part as f64 - 1.0) * self.dt as f64) as f32;
        // Two waves that never meet again.
        let wave = |a: f32, b: f32| much * (sin(t * a) * 0.6 + sin(t * b + a) * 0.4);
        if camera.flat > 0.0 {
            let way = Vec3::new(wave(71.0, 113.3), wave(83.0, 127.1), 0.0) * (camera.flat * 0.03);
            return Affine { position: place.position + place.rotation * way, ..place };
        }
        let turn = Quat::from_euler(wave(61.0, 97.3) * 0.035, wave(73.0, 109.7) * 0.045, wave(53.0, 89.9) * 0.03);
        Affine { rotation: (place.rotation * turn).normalize(), ..place }
    }

    /// The sun, or the moon at night.
    pub fn sun(&self, part: f32) -> Sun {
        if let Some((e, l)) = self.lights.iter().find(|l| l.1.kind == 2) {
            if let Some(place) = self.place(*e, part) {
                // One that a game made by hand has the colour it shall have down here.
                let color = Vec3::new(light(l.color.x), light(l.color.y), light(l.color.z)) * (l.power * 0.2);
                return Sun { way: place.rotation * Vec3::Z, color, above: color, size: (l.size * 0.1).max(0.004), day: place.rotation * Vec3::Z, night: 0.0 };
            }
        }
        let a = (self.sky.hour - 6.0) / 12.0 * std::f32::consts::PI;
        let turn = Quat::from_axis_angle(Vec3::Y, self.sky.turn);
        let day = Vec3::new(cos(a), sin(a) * 0.92, 0.38).normalize();
        let way = turn * day;
        if way.y > -0.06 {
            return Sun { way, color: ABOVE * air_leaves(way.y), above: ABOVE, size: 0.012, day: way, night: 0.0 };
        }
        // The moon stands across from the sun. It takes over while the sky is still bright from below the horizon.
        let down = ((-0.06 - way.y) / 0.14).clamp(0.0, 1.0);
        let night = (down * down * (3.0 - 2.0 * down)).max(1e-3);
        let gone = way;
        let way = turn * Vec3::new(-day.x, (-day.y).max(0.25), 0.45).normalize();
        let color = Vec3::new(0.55, 0.7, 1.0) * (0.12 * night);
        Sun { way, color, above: color, size: 0.012, day: gone, night }
    }

    pub fn lights(&self, part: f32) -> Vec<LightData> {
        let lamps = self.lights.iter().filter(|l| l.1.kind != 2 && l.1.power > 0.0);
        let one = |(e, l): &(Entity, Light)| {
            let place = self.place(*e, part)?;
            Some(LightData {
                position: place.position,
                reach: l.reach,
                color: Vec3::new(light(l.color.x), light(l.color.y), light(l.color.z)) * (l.power * LAMP),
                size: l.size,
                forward: place.rotation * -Vec3::Z,
                cone: if l.kind == 1 { cos(l.angle) } else { -1.0 },
            })
        };
        let now = self.seconds + (part as f64 - 1.0) * self.dt as f64;
        let fires = self.effects.iter().filter(|e| e.kind == "fire" && e.effect.on != 0 && self.lights.iter().all(|l| l.0 != e.entity));
        let fires = fires.filter_map(|e| {
            let (lamp, above) = crate::flames::lamp(e.entity, e.effect.size, e.effect.amount, e.effect.color, now);
            let lit = one(&(e.entity, lamp))?;
            Some(LightData { position: lit.position + above, ..lit })
        });
        lamps.filter_map(one).chain(fires).collect()
    }
}

fn pairs<T: Component>(world: &World) -> Vec<(Entity, T)> {
    let (entities, all) = rows::<T>(world);
    entities.iter().zip(all).filter_map(|(i, c)| Some((world.entity(*i)?, *c))).collect()
}

/// From the numbers that people write for colours to amounts of light.
pub(crate) fn light(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { aero_math::powf((c + 0.055) / 1.055, 2.4) }
}

/// Fog's colour, the part that it takes in each metre, and how much thinner it gets with each metre of height.
pub struct Sun {
    /// Towards it.
    pub way: Vec3,
    /// Its light on the ground, and above the air, which takes some of it.
    pub color: Vec3,
    pub above: Vec3,
    /// Half of its width, in radians.
    pub size: f32,
    /// Towards the sun even if this is the moon, and how much it is night.
    pub day: Vec3,
    pub night: f32,
}

/// Sunlight above the air, so that about (1, 0.96, 0.9) * 20 of it arrives when the sun is high.
const ABOVE: Vec3 = Vec3::new(21.2, 22.2, 23.6);

/// The part of sunlight that gets through the air to the ground: less, and redder, the lower the sun. Matches sky_air.glsl.
fn air_leaves(up: f32) -> Vec3 {
    const GROUND: f32 = 6_360_000.0;
    let up = up.max(0.0);
    let far = |height: f32| {
        let b = GROUND * up;
        (b * b + 2.0 * GROUND * height + height * height).sqrt() - b
    };
    let (mut rayleigh, mut mie, mut ozone, mut last) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for i in 1..=16 {
        // Lower air is thicker and needs finer steps.
        let part = i as f32 / 16.0;
        let next = 100_000.0 * part * part;
        let (wide, height) = (far(next) - far(last), (last + next) * 0.5);
        rayleigh += exp(-height / 8000.0) * wide;
        mie += exp(-height / 1200.0) * wide;
        ozone += (1.0 - (height - 25_000.0).abs() / 15_000.0).max(0.0) * wide;
        last = next;
    }
    let left = |r: f32, o: f32| exp(-(r * rayleigh + 4.44e-6 * mie + o * ozone));
    Vec3::new(left(5.802e-6, 0.65e-6), left(13.558e-6, 1.881e-6), left(33.1e-6, 0.085e-6))
}

pub fn fog(sky: &Sky) -> (Vec3, f32, f32) {
    let c = sky.fog_color;
    let lost = if sky.fog > 0.0 { std::f32::consts::LN_2 / sky.fog } else { 0.0 };
    let thins = if sky.fog_height > 0.0 { std::f32::consts::LN_2 / sky.fog_height } else { 0.0 };
    (Vec3::new(light(c.x), light(c.y), light(c.z)), lost, thins)
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_sunlight_is_red() {
        let noon = ABOVE * air_leaves(0.9);
        assert!((noon - Vec3::new(20.0, 19.2, 18.0)).length() < 1.0, "{noon:?}");
        let (evening, last) = (air_leaves(0.1), air_leaves(0.0));
        assert!(evening.x > evening.y * 1.3 && evening.y > evening.z * 1.5, "{evening:?}");
        assert!(last.x < evening.x * 0.6 && last.z < 0.001, "{last:?}");
    }
}
