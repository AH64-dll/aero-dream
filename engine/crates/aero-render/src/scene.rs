//! What the renderer takes from the world: where things are at the last two ticks, and what they look like.
use crate::camera::Eye;
use crate::data::{LightData, MaterialData, GRID, THIN};
use crate::marks::MarkSeen;
use crate::ground::{LAYERS, LOOKS};
use aero_math::{cos, sin, Affine, Vec3};
use aero_script::{row_of, rows, Body, Camera, Component, Effect, Label, Light, Look, Mark, Material, Model, Place, Sky, Smoke, Sprite, Walker, Water};
use aero_world::{Entity, World};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Default)]
struct Track {
    generation: u32,
    tick: u64,
    before: Affine,
    now: Affine,
}

/// One thing to draw.
#[derive(Clone)]
pub struct Item {
    pub entity: Entity,
    /// The number of its shape in `Scene::shapes`.
    pub shape: u32,
    pub material: u32,
    pub animation: Option<(String, f32)>,
    pub outgoing: Option<(String, f32, f32)>,
    pub pending: Option<String>,
    /// It never moves by itself.
    pub is_still: bool,
}

#[derive(Clone)]
pub(crate) struct Words {
    pub entity: Entity,
    pub label: Label,
    pub text: String,
}

#[derive(Clone, Copy)]
pub(crate) struct Picture2d {
    pub entity: Entity,
    pub sprite: Sprite,
    /// Its number in `Scene::pictures`.
    pub image: u32,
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
    /// Names of the images that sprites use. The first is none.
    pub(crate) pictures: Vec<String>,
    pub(crate) effects: Vec<EffectSeen>,
    /// Seconds in a tick.
    pub dt: f32,
    tracks: Vec<Track>,
    pub items: Vec<Item>,
    pub materials: Vec<MaterialData>,
    /// Names of the shapes that items use.
    pub shapes: Vec<String>,
    shape_numbers: BTreeMap<String, u32>,
    pub(crate) images: Vec<String>,
    /// For materials that nobody has chosen: how they colour those of the model's file.
    pub(crate) tints: Vec<Option<aero_math::Vec4>>,
    /// Materials of entities called `ground grass` and so on, for the ground.
    pub(crate) looks_of_ground: [Option<u32>; LAYERS],
    pub sky: Sky,
    pub look: Look,
    pub seconds: f64,
    lights: Vec<(Entity, Light)>,
    cameras: Vec<(Entity, Camera)>,
    tick: Option<u64>,
}

/// Further than this in one tick is a jump to another place, not a movement.
const JUMP: f32 = 4.0;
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
        let (entities, places) = rows::<Place>(world);
        for (index, place) in entities.iter().zip(places) {
            let i = *index as usize;
            if self.tracks.len() <= i {
                self.tracks.resize(i + 1, Track::default());
            }
            let generation = world.entity(*index).map_or(0, |e| e.generation);
            let now = in_world(world, place);
            let old = self.tracks[i];
            let is_same = old.generation == generation && follows && old.tick + 2 > world.tick;
            let before = if !is_same || now.position.distance(old.now.position) > JUMP {
                now
            } else if is_new_tick {
                old.now
            } else {
                // Edited while time stood still: it is there at once.
                if old.now == now { old.before } else { now }
            };
            self.tracks[i] = Track { generation, tick: world.tick, before, now };
        }
        self.collect(world);
    }

    fn collect(&mut self, world: &World) {
        self.items.clear();
        self.materials.clear();
        self.images.clear();
        self.tints.clear();
        // The one that the model names, or else the entity's own.
        let named = |text: aero_world::Text, own: u32| -> Option<&Material> {
            if text.0 == 0 {
                return row_of::<Material>(world, own);
            }
            let e = world.names().get(world.texts.get(text))?;
            row_of::<Material>(world, e.index)
        };
        let mut known: BTreeMap<(u32, u32, [u32; 6]), u32> = BTreeMap::new();
        let (entities, models) = rows::<Model>(world);
        for (index, model) in entities.iter().zip(models) {
            if model.visible == 0 || self.track(*index).is_none() {
                continue;
            }
            let Some(entity) = world.entity(*index) else { continue };
            let shapes = &mut self.shapes;
            let name = world.texts.get(model.shape);
            let shape = match self.shape_numbers.get(name) {
                Some(&id) => id,
                None => {
                    let id = shapes.len() as u32;
                    shapes.push(name.to_string());
                    self.shape_numbers.insert(name.to_string(), id);
                    id
                }
            };
            let t = model.tint;
            let is_floor = self.shapes[shape as usize] == "plane";
            let has_own = model.material.0 == 0 && row_of::<Material>(world, *index).is_some();
            let has_own = has_own || model.material.0 != 0;
            let key = (model.material.0, if has_own && model.material.0 == 0 { *index } else { u32::MAX }, [t.x, t.y, t.z, t.w, model.glow, is_floor as u32 as f32].map(f32::to_bits));
            let materials = &mut self.materials;
            let material = *known.entry(key).or_insert_with(|| {
                let own = named(model.material, *index);
                let m = own.copied().unwrap_or_default();
                // Colours are written as people see them, and light adds up in another scale.
                let color = Vec3::new(light(m.color.x * t.x), light(m.color.y * t.y), light(m.color.z * t.z));
                self.images.push(world.texts.get(m.image).to_string());
                self.tints.push((own.is_none()).then(|| Vec3::new(light(t.x), light(t.y), light(t.z)).extend(t.w)));
                materials.push(MaterialData {
                    color: color.extend(t.w),
                    glow: model.glow,
                    roughness: m.roughness,
                    metal: m.metal,
                    clear: m.clear,
                    repeat: m.repeat,
                    cutoff: 0.5,
                    flags: if is_floor && own.is_none() { GRID } else { 0 } | if t.w < 0.999 { THIN } else { 0 },
                    ..Default::default()
                });
                materials.len() as u32 - 1
            });
            let player = row_of::<aero_script::Animator>(world, *index).filter(|a| a.clip.0 != 0);
            // Between a live edit and its simulation tick, draw the last complete pair.
            // A third clip can also wait here while the two active cursors finish blending.
            let pending = player.filter(|a| {
                a.active_shape == model.shape && a.active.0 != 0 && a.active != a.clip && a.blend > 0.0
            }).map(|a| world.texts.get(a.clip).to_string());
            let animation = player.map(|a| {
                let id = if pending.is_some() { a.active } else { a.clip };
                (world.texts.get(id).to_string(), a.time)
            });
            let outgoing = player.and_then(|a| {
                if a.active_shape != model.shape || a.blend <= 0.0 || a.previous.0 == 0 {
                    return None;
                }
                Some((
                    world.texts.get(a.previous).to_string(),
                    a.previous_time,
                    a.blend_elapsed / a.blend,
                ))
            });
            let obeys = row_of::<Body>(world, *index).is_some_and(|b| b.kind != 0) || row_of::<Walker>(world, *index).is_some();
            let is_still = !obeys && animation.is_none();
            self.items.push(Item { entity, shape, material, animation, outgoing, pending, is_still });
        }
        self.looks_of_ground = LOOKS.map(|(name, ..)| {
            let e = world.names().get(&format!("ground {name}"))?;
            let m = row_of::<Material>(world, e.index)?;
            self.images.push(world.texts.get(m.image).to_string());
            self.tints.push(None);
            let color = Vec3::new(light(m.color.x), light(m.color.y), light(m.color.z)).extend(1.0);
            self.materials.push(MaterialData { color, roughness: m.roughness, metal: m.metal, repeat: m.repeat, ..Default::default() });
            Some(self.materials.len() as u32 - 1)
        });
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
        self.look = if with(Look::NAME) { rows::<Look>(world).1[0] } else { Look::start() };
        self.lights = pairs(world);
        self.cameras = pairs(world);
    }

    fn collect_flat(&mut self, world: &World) {
        self.sprites.clear();
        self.pictures.clear();
        self.pictures.push(String::new());
        let mut known = BTreeMap::from([(0, 0)]);
        for (entity, sprite) in pairs::<Sprite>(world) {
            let image = *known.entry(sprite.image.0).or_insert_with(|| {
                self.pictures.push(world.texts.get(sprite.image).to_string());
                self.pictures.len() as u32 - 1
            });
            self.sprites.push(Picture2d { entity, sprite, image });
        }
        let words = pairs::<Label>(world).into_iter();
        self.words = words.map(|(entity, label)| Words { entity, label, text: world.texts.get(label.text).to_string() }).collect();
    }

    fn collect_effects(&mut self, world: &World) {
        let old = std::mem::take(&mut self.effects);
        for (entity, effect) in pairs::<Effect>(world) {
            let before = old.iter().find(|e| e.entity == entity && e.effect.burst == effect.burst && e.since <= self.seconds);
            let since = before.map_or(self.seconds, |e| e.since);
            self.effects.push(EffectSeen { entity, effect, kind: world.texts.get(effect.kind).to_string(), since });
        }
    }

    fn track(&self, index: u32) -> Option<&Track> {
        self.tracks.get(index as usize).filter(|t| t.generation != 0 && Some(t.tick) == self.tick)
    }

    /// Where it is on the picture between two ticks.
    pub fn place(&self, entity: Entity, part: f32) -> Option<Affine> {
        let t = self.track(entity.index).filter(|t| t.generation == entity.generation)?;
        Some(if part >= 1.0 { t.now } else { t.before.lerp(&t.now, part) })
    }

    /// The camera with the highest rank, or the one of this entity. Any entity with a place can be looked from.
    pub fn eye(&self, from: Option<Entity>, part: f32) -> Eye {
        let found = match from {
            Some(e) => Some((e, self.cameras.iter().find(|c| c.0 == e).map_or(Camera::default(), |c| c.1))),
            None => self.cameras.iter().max_by_key(|c| (c.1.rank, u32::MAX - c.0.index)).copied(),
        };
        match found.and_then(|(e, camera)| Some((self.place(e, part)?, camera))) {
            Some((place, camera)) => Eye { place, camera },
            None => Eye::default_view(),
        }
    }

    /// The direction to the sun or moon, its colour, and how large it is.
    pub fn sun(&self, part: f32) -> (Vec3, Vec3, f32) {
        if let Some((e, l)) = self.lights.iter().find(|l| l.1.kind == 2) {
            if let Some(place) = self.place(*e, part) {
                let color = Vec3::new(light(l.color.x), light(l.color.y), light(l.color.z));
                return (place.rotation * Vec3::Z, color * (l.power * 0.2), (l.size * 0.1).max(0.004));
            }
        }
        let a = (self.sky.hour - 6.0) / 12.0 * std::f32::consts::PI;
        let sun = Vec3::new(cos(a), sin(a) * 0.92, 0.38).normalize();
        if sun.y > -0.06 {
            (sun, Vec3::new(1.0, 0.96, 0.9) * 20.0, 0.012)
        } else {
            // The moon stands across from the sun.
            let moon = Vec3::new(-sun.x, (-sun.y).max(0.25), 0.45).normalize();
            (moon, Vec3::new(0.55, 0.7, 1.0) * 0.12, 0.012)
        }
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
        lamps.filter_map(one).collect()
    }
}

fn pairs<T: Component>(world: &World) -> Vec<(Entity, T)> {
    let (entities, all) = rows::<T>(world);
    entities.iter().zip(all).filter_map(|(i, c)| Some((world.entity(*i)?, *c))).collect()
}

/// With all its parents.
fn in_world(world: &World, place: &Place) -> Affine {
    let mut at = place.affine();
    let mut parent = place.parent;
    // The limit is for parents that go in a circle.
    for _ in 0..64 {
        if parent.is_none() || !world.is_alive(parent) {
            break;
        }
        let Some(above) = row_of::<Place>(world, parent.index) else { break };
        at = above.affine().child(&at);
        parent = above.parent;
    }
    at
}

/// From the numbers that people write for colours to amounts of light.
pub(crate) fn light(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { aero_math::powf((c + 0.055) / 1.055, 2.4) }
}

/// Fog's colour, the part that it takes in each metre, and how much thinner it gets with each metre of height.
pub fn fog(sky: &Sky) -> (Vec3, f32, f32) {
    let c = sky.fog_color;
    let lost = if sky.fog > 0.0 { std::f32::consts::LN_2 / sky.fog } else { 0.0 };
    let thins = if sky.fog_height > 0.0 { std::f32::consts::LN_2 / sky.fog_height } else { 0.0 };
    (Vec3::new(light(c.x), light(c.y), light(c.z)), lost, thins)
}

