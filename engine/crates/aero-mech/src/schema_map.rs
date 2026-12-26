//! Schema table-index and word-offset lookup plus raw `Table` word helpers.

use aero_math::{Quat, Vec3};
use aero_world::{Entity, Kind, Schema, Table, World};

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PlaceOffsets {
    pub table: usize,
    pub schema_len: usize,
    pub position: usize,
    pub rotation: usize,
    pub scale: usize,
    pub parent: usize,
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
    pub depth: usize,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ModelOffsets {
    pub table: usize,
    pub schema_len: usize,
    pub shape: usize,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SkyOffsets {
    pub table: usize,
    pub schema_len: usize,
    pub gravity: usize,
    pub wind: Option<usize>,
}

/// Cached word offsets resolved once per schema change from `World::tables()`.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SchemaOffsets {
    pub tables_len: usize,
    pub place: Option<PlaceOffsets>,
    pub body: Option<BodyOffsets>,
    pub walker: Option<WalkerOffsets>,
    pub model: Option<ModelOffsets>,
    pub sky: Option<SkyOffsets>,
}

fn word_off(schema: &Schema, field: &str, expect: Kind) -> Option<usize> {
    let f = schema.fields.iter().find(|f| f.name == field)?;
    if f.kind != expect {
        return None;
    }
    Some(f.offset as usize / 4)
}

fn table_matches(tables: &[Table], idx: usize, name: &str, flen: usize) -> bool {
    tables
        .get(idx)
        .map(|t| t.schema().name == name && t.schema().fields.len() == flen)
        == Some(true)
}

impl SchemaOffsets {
    /// Returns true if cached indices and field counts still match `world`.
    pub fn is_valid(&self, world: &World) -> bool {
        let tables = world.tables();
        if tables.len() != self.tables_len {
            return false;
        }
        if let Some(p) = self.place {
            if !table_matches(tables, p.table, "place", p.schema_len) { return false; }
        }
        if let Some(b) = self.body {
            if !table_matches(tables, b.table, "body", b.schema_len) { return false; }
        }
        if let Some(w) = self.walker {
            if !table_matches(tables, w.table, "walker", w.schema_len) { return false; }
        }
        if let Some(m) = self.model {
            if !table_matches(tables, m.table, "model", m.schema_len) { return false; }
        }
        if let Some(s) = self.sky {
            if !table_matches(tables, s.table, "sky", s.schema_len) { return false; }
        }
        true
    }

    pub fn resolve(&mut self, world: &World) {
        let tables = world.tables();
        self.tables_len = tables.len();
        self.place = None;
        self.body = None;
        self.walker = None;
        self.model = None;
        self.sky = None;
        for (idx, t) in tables.iter().enumerate() {
            let sc = t.schema();
            let fl = sc.fields.len();
            match sc.name.as_str() {
                "place" => {
                    if let (Some(position), Some(rotation), Some(scale), Some(parent)) = (
                        word_off(sc, "position", Kind::Vec3),
                        word_off(sc, "rotation", Kind::Quat),
                        word_off(sc, "scale", Kind::Vec3),
                        word_off(sc, "parent", Kind::Entity),
                    ) {
                        self.place = Some(PlaceOffsets {
                            table: idx, schema_len: fl, position, rotation, scale, parent,
                        });
                    }
                }
                "body" => {
                    if let (
                        Some(kind), Some(shape), Some(half), Some(velocity), Some(spin),
                        Some(density), Some(friction), Some(bounce), Some(gravity),
                        Some(sensor), Some(upright),
                    ) = (
                        word_off(sc, "kind", Kind::U32),
                        word_off(sc, "shape", Kind::U32),
                        word_off(sc, "half", Kind::Vec3),
                        word_off(sc, "velocity", Kind::Vec3),
                        word_off(sc, "spin", Kind::Vec3),
                        word_off(sc, "density", Kind::F32),
                        word_off(sc, "friction", Kind::F32),
                        word_off(sc, "bounce", Kind::F32),
                        word_off(sc, "gravity", Kind::F32),
                        word_off(sc, "sensor", Kind::U32),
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
                        Some(wish), Some(velocity), Some(jump), Some(flying), Some(grounded), Some(depth),
                    ) = (
                        word_off(sc, "radius", Kind::F32),
                        word_off(sc, "height", Kind::F32),
                        word_off(sc, "step", Kind::F32),
                        word_off(sc, "slope", Kind::F32),
                        word_off(sc, "wish", Kind::Vec3),
                        word_off(sc, "velocity", Kind::Vec3),
                        word_off(sc, "jump", Kind::F32),
                        word_off(sc, "flying", Kind::U32),
                        word_off(sc, "grounded", Kind::U32),
                        word_off(sc, "depth", Kind::F32),
                    ) {
                        self.walker = Some(WalkerOffsets {
                            table: idx, schema_len: fl, radius, height, step, slope,
                            wish, velocity, jump, flying, grounded, depth,
                        });
                    }
                }
                "model" => {
                    if let Some(shape) = word_off(sc, "shape", Kind::Text) {
                        self.model = Some(ModelOffsets { table: idx, schema_len: fl, shape });
                    }
                }
                "sky" => {
                    if let Some(gravity) = word_off(sc, "gravity", Kind::F32) {
                        let wind = word_off(sc, "wind", Kind::Vec3);
                        self.sky = Some(SkyOffsets { table: idx, schema_len: fl, gravity, wind });
                    }
                }
                _ => {}
            }
        }
    }
}

#[inline]
pub(crate) fn read_u32(words: &[u32], base: usize, off: usize) -> u32 {
    words[base + off]
}

#[inline]
pub(crate) fn read_f32_w(words: &[u32], base: usize, off: usize) -> f32 {
    f32::from_bits(words[base + off])
}

#[inline]
pub(crate) fn read_vec3_w(words: &[u32], base: usize, off: usize) -> Vec3 {
    Vec3::new(
        f32::from_bits(words[base + off]),
        f32::from_bits(words[base + off + 1]),
        f32::from_bits(words[base + off + 2]),
    )
}

#[inline]
pub(crate) fn read_quat_w(words: &[u32], base: usize, off: usize) -> Quat {
    Quat::new(
        f32::from_bits(words[base + off]),
        f32::from_bits(words[base + off + 1]),
        f32::from_bits(words[base + off + 2]),
        f32::from_bits(words[base + off + 3]),
    )
}

#[inline]
pub(crate) fn read_entity_w(words: &[u32], base: usize, off: usize) -> Entity {
    Entity { index: words[base + off], generation: words[base + off + 1] }
}

#[inline]
pub(crate) fn write_vec3_w(words: &mut [u32], base: usize, off: usize, v: Vec3) {
    words[base + off] = v.x.to_bits();
    words[base + off + 1] = v.y.to_bits();
    words[base + off + 2] = v.z.to_bits();
}

#[inline]
pub(crate) fn write_quat_w(words: &mut [u32], base: usize, off: usize, q: Quat) {
    words[base + off] = q.x.to_bits();
    words[base + off + 1] = q.y.to_bits();
    words[base + off + 2] = q.z.to_bits();
    words[base + off + 3] = q.w.to_bits();
}

#[inline]
pub(crate) fn write_entity_w(words: &mut [u32], base: usize, off: usize, e: Entity) {
    words[base + off] = e.index;
    words[base + off + 1] = e.generation;
}

#[inline]
pub(crate) fn vec3_words(v: Vec3) -> [u32; 3] {
    [v.x.to_bits(), v.y.to_bits(), v.z.to_bits()]
}

/// Normalizes `-0.0` to `+0.0` so shape cache keys deduplicate signed zeroes.
#[inline]
pub(crate) fn norm_vec3_words(v: Vec3) -> [u32; 3] {
    let f = |x: f32| if x == 0.0 { 0u32 } else { x.to_bits() };
    [f(v.x), f(v.y), f(v.z)]
}

#[inline]
pub(crate) fn quat_words(q: Quat) -> [u32; 4] {
    [q.x.to_bits(), q.y.to_bits(), q.z.to_bits(), q.w.to_bits()]
}

#[inline]
pub(crate) fn read_vec3_bits(words: &[u32], base: usize, off: usize) -> [u32; 3] {
    [words[base + off], words[base + off + 1], words[base + off + 2]]
}

#[inline]
pub(crate) fn read_quat_bits(words: &[u32], base: usize, off: usize) -> [u32; 4] {
    [words[base + off], words[base + off + 1], words[base + off + 2], words[base + off + 3]]
}

/// Computes world `(pos, rot, scale)` walking up `Place.parent` with cycle protection.
pub(crate) fn world_transform(
    place: &Table,
    po: &PlaceOffsets,
    entity_idx: u32,
) -> (Vec3, Quat, Vec3) {
    let words = place.words();
    let stride = place.stride();
    let mut chain = [(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE); 32];
    let mut visited = [u32::MAX; 32];
    let mut depth = 0usize;
    let mut cur = entity_idx;
    while depth < 32 {
        if visited[..depth].contains(&cur) {
            break;
        }
        visited[depth] = cur;
        let Some(row) = place.row_of(cur) else { break };
        let base = row * stride;
        let p = read_vec3_w(words, base, po.position);
        let q = read_quat_w(words, base, po.rotation);
        let s = read_vec3_w(words, base, po.scale);
        let clean_p = if p.is_finite() { p } else { Vec3::ZERO };
        let q_ok = q.x.is_finite() && q.y.is_finite() && q.z.is_finite()
            && q.w.is_finite() && q.dot(q) > 1e-8;
        let clean_q = if q_ok { q.normalize() } else { Quat::IDENTITY };
        let clean_s = if s.is_finite() { s } else { Vec3::ONE };
        chain[depth] = (clean_p, clean_q, clean_s);
        depth += 1;
        let parent = read_entity_w(words, base, po.parent);
        if parent.is_none() || place.row_of(parent.index).is_none() {
            break;
        }
        cur = parent.index;
    }
    if depth == 0 {
        return (Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
    }
    let (mut wp, mut wq, mut ws) = chain[depth - 1];
    for i in (0..(depth - 1)).rev() {
        let (lp, lq, ls) = chain[i];
        wp += wq * (ws * lp);
        wq = (wq * lq).normalize();
        ws = ws * ls;
    }
    (wp, wq, ws)
}
