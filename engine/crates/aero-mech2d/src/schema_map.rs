//! Cached `World` table indices and word offsets for `aero-mech2d`, plus flat-world detection.

use aero_math::{Quat, Vec2, Vec3};
use aero_world::{Entity, Kind, Schema, Table, World};

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PlaceOffsets {
    pub table: usize,
    pub schema_len: usize,
    pub position: usize,
    pub rotation: usize,
    pub scale: usize,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BodyOffsets {
    pub table: usize,
    pub schema_len: usize,
    pub kind: usize,
    pub shape: usize,
    pub half: usize,
    pub velocity: usize,
    pub spin: usize,
    pub density: usize,
    pub friction: usize,
    pub bounce: usize,
    pub gravity: usize,
    pub sensor: usize,
    pub upright: usize,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct WalkerOffsets {
    pub table: usize,
    pub schema_len: usize,
    pub radius: usize,
    pub height: usize,
    pub step: usize,
    pub slope: usize,
    pub wish: usize,
    pub velocity: usize,
    pub jump: usize,
    pub flying: usize,
    pub grounded: usize,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SchemaOffsets2D {
    pub tables_len: usize,
    pub place: Option<PlaceOffsets>,
    pub body: Option<BodyOffsets>,
    pub walker: Option<WalkerOffsets>,
    pub sky_table: Option<(usize, usize)>,
    pub camera_table: Option<(usize, usize)>,
    pub flat_table: Option<(usize, usize)>,
}

fn word_off(sc: &Schema, name: &str, expect: Kind) -> Option<usize> {
    let f = sc.fields.iter().find(|f| f.name == name)?;
    if f.kind == expect { Some(f.offset as usize / 4) } else { None }
}

fn matches_t(tables: &[Table], idx: usize, name: &str, flen: usize) -> bool {
    tables.get(idx).map(|t| t.schema().name == name && t.schema().fields.len() == flen) == Some(true)
}

impl SchemaOffsets2D {
    pub fn is_valid(&self, world: &World) -> bool {
        let ts = world.tables();
        if ts.len() != self.tables_len { return false; }
        if let Some(p) = self.place { if !matches_t(ts, p.table, "place", p.schema_len) { return false; } }
        if let Some(b) = self.body { if !matches_t(ts, b.table, "body", b.schema_len) { return false; } }
        if let Some(w) = self.walker { if !matches_t(ts, w.table, "walker", w.schema_len) { return false; } }
        true
    }

    pub fn resolve(&mut self, world: &World) {
        let ts = world.tables();
        self.tables_len = ts.len();
        self.place = None;
        self.body = None;
        self.walker = None;
        self.sky_table = None;
        self.camera_table = None;
        self.flat_table = None;
        for (idx, t) in ts.iter().enumerate() {
            let sc = t.schema();
            let fl = sc.fields.len();
            match sc.name.as_str() {
                "place" => {
                    if let (Some(position), Some(rotation), Some(scale)) = (
                        word_off(sc, "position", Kind::Vec3),
                        word_off(sc, "rotation", Kind::Quat),
                        word_off(sc, "scale", Kind::Vec3),
                    ) {
                        self.place = Some(PlaceOffsets {
                            table: idx, schema_len: fl, position, rotation, scale,
                        });
                    }
                }
                "body" => {
                    if let (
                        Some(kind), Some(shape), Some(half), Some(velocity), Some(spin),
                        Some(density), Some(friction), Some(bounce), Some(gravity),
                        Some(sensor), Some(upright),
                    ) = (
                        word_off(sc, "kind", Kind::U32), word_off(sc, "shape", Kind::U32),
                        word_off(sc, "half", Kind::Vec3), word_off(sc, "velocity", Kind::Vec3),
                        word_off(sc, "spin", Kind::Vec3), word_off(sc, "density", Kind::F32),
                        word_off(sc, "friction", Kind::F32), word_off(sc, "bounce", Kind::F32),
                        word_off(sc, "gravity", Kind::F32), word_off(sc, "sensor", Kind::U32),
                        word_off(sc, "upright", Kind::U32),
                    ) {
                        self.body = Some(BodyOffsets {
                            table: idx, schema_len: fl, kind, shape, half, velocity, spin,
                            density, friction, bounce, gravity, sensor, upright,
                        });
                    }
                }
                "walker" => {
                    if let (
                        Some(radius), Some(height), Some(step), Some(slope),
                        Some(wish), Some(velocity), Some(jump), Some(flying), Some(grounded),
                    ) = (
                        word_off(sc, "radius", Kind::F32), word_off(sc, "height", Kind::F32),
                        word_off(sc, "step", Kind::F32), word_off(sc, "slope", Kind::F32),
                        word_off(sc, "wish", Kind::Vec3), word_off(sc, "velocity", Kind::Vec3),
                        word_off(sc, "jump", Kind::F32), word_off(sc, "flying", Kind::U32),
                        word_off(sc, "grounded", Kind::U32),
                    ) {
                        self.walker = Some(WalkerOffsets {
                            table: idx, schema_len: fl, radius, height, step, slope,
                            wish, velocity, jump, flying, grounded,
                        });
                    }
                }
                "sky" => {
                    if let Some(g) = word_off(sc, "gravity", Kind::F32) {
                        self.sky_table = Some((idx, g));
                    }
                }
                "camera" => {
                    if let Some(f) = word_off(sc, "flat", Kind::F32) {
                        self.camera_table = Some((idx, f));
                    }
                }
                "flat_world" => {
                    if let (Some(e), Some(_g)) = (
                        word_off(sc, "enabled", Kind::U32),
                        word_off(sc, "gravity", Kind::F32),
                    ) {
                        self.flat_table = Some((idx, e));
                    }
                }
                _ => {}
            }
        }
    }
}

/// Returns `true` when the world declares flat 2D mode via `FlatWorld { enabled: 1 }`
/// or an entity named `"sky"` carrying `Camera { flat > 0.0 }`.
pub fn is_flat_world(world: &World) -> bool {
    if let Ok(t) = world.table("flat_world") {
        if let Some(f) = t.schema().fields.iter().find(|f| f.name == "enabled") {
            let off = f.offset as usize / 4;
            let s = t.stride();
            for row in 0..t.len() {
                if t.words()[row * s + off] != 0 {
                    return true;
                }
            }
        }
    }
    // Not `World::find`: without a sky it would search all names for one like it.
    let sky = world.names().get("sky").filter(|e| world.table("camera").is_ok_and(|t| t.row_of(e.index).is_some()));
    if let Some(sky) = sky {
        if let Ok(aero_world::Value::F32(flat)) = world.get(*sky, "camera", "flat") {
            if flat.is_finite() && flat > 0.0 {
                return true;
            }
        }
    }
    false
}

#[inline] pub(crate) fn read_u32(w: &[u32], b: usize, o: usize) -> u32 { w[b + o] }
#[inline] pub(crate) fn read_f32(w: &[u32], b: usize, o: usize) -> f32 { f32::from_bits(w[b + o]) }
#[inline] pub(crate) fn read_vec3_bits(w: &[u32], b: usize, o: usize) -> [u32; 3] {
    [w[b + o], w[b + o + 1], w[b + o + 2]]
}
#[inline] pub(crate) fn read_quat_bits(w: &[u32], b: usize, o: usize) -> [u32; 4] {
    [w[b + o], w[b + o + 1], w[b + o + 2], w[b + o + 3]]
}
#[inline] pub(crate) fn read_vec3(w: &[u32], b: usize, o: usize) -> Vec3 {
    Vec3::new(f32::from_bits(w[b + o]), f32::from_bits(w[b + o + 1]), f32::from_bits(w[b + o + 2]))
}
#[inline] pub(crate) fn read_quat(w: &[u32], b: usize, o: usize) -> Quat {
    Quat::new(
        f32::from_bits(w[b + o]), f32::from_bits(w[b + o + 1]),
        f32::from_bits(w[b + o + 2]), f32::from_bits(w[b + o + 3]),
    )
}
#[inline] pub(crate) fn write_vec3(w: &mut [u32], b: usize, o: usize, v: Vec3) {
    w[b + o] = v.x.to_bits(); w[b + o + 1] = v.y.to_bits(); w[b + o + 2] = v.z.to_bits();
}
#[inline] pub(crate) fn write_quat(w: &mut [u32], b: usize, o: usize, q: Quat) {
    w[b + o] = q.x.to_bits(); w[b + o + 1] = q.y.to_bits();
    w[b + o + 2] = q.z.to_bits(); w[b + o + 3] = q.w.to_bits();
}
#[inline] pub(crate) fn clean_f(v: f32, fb: f32) -> f32 { if v.is_finite() { v } else { fb } }
#[inline] pub(crate) fn clean_v2(v: Vec2, fb: Vec2) -> Vec2 { if v.is_finite() { v } else { fb } }
#[inline] pub(crate) fn quat_to_angle_z(q: Quat) -> f32 {
    if !q.x.is_finite() || !q.y.is_finite() || !q.z.is_finite() || !q.w.is_finite() || q.dot(q) < 1e-8 {
        return 0.0;
    }
    let n = q.normalize();
    let siny = 2.0 * (n.w * n.z + n.x * n.y);
    let cosy = 1.0 - 2.0 * (n.y * n.y + n.z * n.z);
    aero_math::atan2(siny, cosy)
}
#[inline] pub(crate) fn angle_z_to_quat(angle: f32) -> Quat {
    Quat::from_axis_angle(Vec3::Z, angle)
}
#[inline] pub(crate) fn norm_v2_bits(v: Vec2) -> [u32; 2] {
    let f = |x: f32| if x == 0.0 { 0 } else { x.to_bits() };
    [f(v.x), f(v.y)]
}
#[inline] pub(crate) fn read_entity_safe(world: &World, e_idx: u32) -> Option<Entity> {
    world.entity(e_idx)
}
