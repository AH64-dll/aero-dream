//! What the renderer takes from the world: where things are at the last two ticks, and what they look like.
use crate::camera::Eye;
use crate::data::{LightData, MaterialData, GRID, METRES, THIN};
use aero_math::{cos, sin, Affine, Vec3};
use aero_script::{
    row_of, rows, Camera, Cloth, Component, Effect, Label, Light, Look, Material, Model, Place, RagdollRig, Rope, Sky, Smoke,
    Sprite, TileMap2D, Tiles, Water,
};
use aero_world::{Entity, World};
use std::collections::BTreeMap;
use std::rc::Rc;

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
    pub clips: Clips,
}

/// What a thing's `animator` plays.
#[derive(Clone, Default)]
pub struct Clips {
    /// A clip and its time.
    pub animation: Option<(String, f32)>,
    /// The one before it, its time, and how far the change between the two is done.
    pub outgoing: Option<(String, f32, f32)>,
    /// One that waits for its turn.
    pub pending: Option<String>,
}

impl Clips {
    pub(crate) fn of(world: &World, entity: u32, shape: aero_world::Text) -> Clips {
        let player = row_of::<aero_script::Animator>(world, entity).filter(|a| a.clip.0 != 0);
        // Between a live edit and its simulation tick, draw the last complete pair.
        // A third clip can also wait here while the two active cursors finish blending.
        let pending = player
            .filter(|a| a.active_shape == shape && a.active.0 != 0 && a.active != a.clip && a.blend > 0.0)
            .map(|a| world.texts.get(a.clip).to_string());
        let animation = player.map(|a| {
            let id = if pending.is_some() { a.active } else { a.clip };
            (world.texts.get(id).to_string(), a.time)
        });
        let outgoing = player.and_then(|a| {
            if a.active_shape != shape || a.blend <= 0.0 || a.previous.0 == 0 {
                return None;
            }
            Some((world.texts.get(a.previous).to_string(), a.previous_time, a.blend_elapsed / a.blend))
        });
        Clips { animation, outgoing, pending }
    }
}

#[derive(Clone)]
pub(crate) struct Words {
    pub entity: Entity,
    pub label: Label,
    pub text: String,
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
    pub(crate) words: Vec<Words>,
    pub(crate) sprites: Vec<Picture2d>,
    /// Levels of tiles, and the numbers of the texts that each was read from.
    pub(crate) maps: Vec<([u32; 2], Rc<Tiles>)>,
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
        let models = entities.iter().copied().zip(models.iter().copied());
        // Cloth, ropes and bodies that fell need no model to be seen: whoever moves them knows their shape.
        let bare = |e: &u32| row_of::<Model>(world, *e).is_none();
        let loose = rows::<Cloth>(world).0.iter().chain(rows::<Rope>(world).0).chain(rows::<RagdollRig>(world).0);
        let mut loose: Vec<u32> = loose.copied().filter(bare).collect();
        loose.sort_unstable();
        loose.dedup();
        for (index, model) in models.chain(loose.into_iter().map(|e| (e, Model::default()))) {
            if model.visible == 0 || self.track(index).is_none() {
                continue;
            }
            let Some(entity) = world.entity(index) else { continue };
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
            // Those with flat sides. On round ones a picture goes around once.
            let is_flat = matches!(self.shapes[shape as usize].as_str(), "box" | "plane" | "wedge");
            let has_own = model.material.0 == 0 && row_of::<Material>(world, index).is_some();
            let has_own = has_own || model.material.0 != 0;
            let key = (model.material.0, if has_own && model.material.0 == 0 { index } else { u32::MAX }, [t.x, t.y, t.z, t.w, model.glow, (is_floor as u32 + 2 * is_flat as u32) as f32].map(f32::to_bits));
            let materials = &mut self.materials;
            let material = *known.entry(key).or_insert_with(|| {
                let own = named(model.material, index);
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
                    flags: if is_floor && own.is_none() { GRID } else { 0 } | if t.w < 0.999 { THIN } else { 0 } | if is_flat { METRES } else { 0 },
                    ..Default::default()
                });
                materials.len() as u32 - 1
            });
            self.items.push(Item { entity, shape, material, clips: Clips::of(world, index, model.shape) });
        }
        self.collect_flat(world);
        self.collect_effects(world);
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
        let pictures = &mut self.pictures;
        let mut number = |image: aero_world::Text| {
            *known.entry(image.0).or_insert_with(|| {
                pictures.push(world.texts.get(image).to_string());
                pictures.len() as u32 - 1
            })
        };
        for (entity, sprite) in pairs::<Sprite>(world) {
            self.sprites.push(Picture2d { entity, sprite, image: number(sprite.image), map: 0 });
        }
        let before = std::mem::take(&mut self.maps);
        for (entity, map) in pairs::<TileMap2D>(world) {
            let texts = [map.rows.0, map.letters.0];
            // A level is large and seldom changes, so it is read once.
            let old = before.iter().find(|m| m.0 == texts).map(|m| m.1.clone());
            let read = || Rc::new(Tiles::read(world.texts.get(map.rows), world.texts.get(map.letters), ""));
            self.maps.push((texts, old.unwrap_or_else(read)));
            let size = aero_math::Vec2::splat(map.tile_size);
            let sprite = Sprite { size, tint: map.tint, sheet: map.sheet, layer: map.layer, ..Sprite::start() };
            self.sprites.push(Picture2d { entity, sprite, image: number(map.image), map: self.maps.len() as u32 });
        }
        let words = pairs::<Label>(world).into_iter();
        let text = |t: aero_world::Text| world.texts.get(t).to_string();
        self.words = words.map(|(entity, label)| Words { entity, label, text: text(label.text), font: text(label.font) }).collect();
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
            Some((place, camera)) if from.is_none() => Eye { place: self.shaken(place, &camera, part), camera },
            Some((place, camera)) => Eye { place, camera },
            None => Eye::default_view(),
        }
    }

    /// The player's camera while something shakes it: it turns more than it moves, as a head does.
    fn shaken(&self, mut place: Affine, camera: &Camera, part: f32) -> Affine {
        let hard = self.look.shake * self.look.shake;
        if hard <= 0.0 {
            return place;
        }
        // Noise only needs to know where in some minutes it is, and small numbers are finer.
        let time = ((self.seconds + (part as f64 - 1.0) * self.dt as f64) % 512.0) as f32;
        let swing = |which: u32| aero_math::noise::perlin(Vec3::new(time * 13.0, which as f32 * 7.3, 0.0), 17 + which) * hard;
        let side = Vec3::new(swing(0), swing(1), 0.0);
        if camera.flat > 0.0 {
            place.position += place.rotation * side * (camera.flat * 0.08);
            place.rotation = place.rotation * aero_math::Quat::from_axis_angle(Vec3::Z, swing(2) * 0.06);
        } else {
            place.position += place.rotation * side * 0.15;
            place.rotation = place.rotation * aero_math::Quat::from_euler(swing(3) * 0.09, swing(4) * 0.09, swing(2) * 0.12);
        }
        place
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
pub(crate) fn in_world(world: &World, place: &Place) -> Affine {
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
fn light(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { aero_math::powf((c + 0.055) / 1.055, 2.4) }
}

/// Fog as the part that is lost in each metre.
pub fn fog(sky: &Sky) -> (Vec3, f32) {
    let c = sky.fog_color;
    let lost = if sky.fog > 0.0 { std::f32::consts::LN_2 / sky.fog } else { 0.0 };
    (Vec3::new(light(c.x), light(c.y), light(c.z)), lost)
}

