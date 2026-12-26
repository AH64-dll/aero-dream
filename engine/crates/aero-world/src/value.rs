use crate::{Entity, Kind, Result, Text, Texts};
use aero_math::{Quat, Vec2, Vec3, Vec4};

/// One field's value, for tools. Scripts and systems read rows directly.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Value {
    Bool(bool),
    I32(i32),
    U32(u32),
    F32(f32),
    Vec2(Vec2),
    Vec3(Vec3),
    Vec4(Vec4),
    Quat(Quat),
    Entity(Entity),
    Text(Text),
}

fn number(v: f32) -> String {
    // Three decimals say enough about metres and seconds, and cost an agent fewer tokens.
    let short = format!("{v:.3}");
    let short = if short.contains('.') { short.trim_end_matches('0').trim_end_matches('.') } else { &short };
    if v == 0.0 {
        return "0".into();
    }
    if short == "-0" || (short == "0" && v != 0.0) { format!("{v:.1e}") } else { short.to_string() }
}

impl Value {
    pub fn kind(&self) -> Kind {
        match self {
            Value::Bool(_) => Kind::Bool,
            Value::I32(_) => Kind::I32,
            Value::U32(_) => Kind::U32,
            Value::F32(_) => Kind::F32,
            Value::Vec2(_) => Kind::Vec2,
            Value::Vec3(_) => Kind::Vec3,
            Value::Vec4(_) => Kind::Vec4,
            Value::Quat(_) => Kind::Quat,
            Value::Entity(_) => Kind::Entity,
            Value::Text(_) => Kind::Text,
        }
    }

    pub fn zero(kind: Kind) -> Value {
        match kind {
            Kind::Bool => Value::Bool(false),
            Kind::I32 => Value::I32(0),
            Kind::U32 => Value::U32(0),
            Kind::F32 => Value::F32(0.0),
            Kind::Vec2 => Value::Vec2(Vec2::ZERO),
            Kind::Vec3 => Value::Vec3(Vec3::ZERO),
            Kind::Vec4 => Value::Vec4(Vec4::ZERO),
            Kind::Quat => Value::Quat(Quat::IDENTITY),
            Kind::Entity => Value::Entity(Entity::NONE),
            Kind::Text => Value::Text(Text(0)),
        }
    }

    pub(crate) fn numbers(&self) -> ([f32; 4], usize) {
        match *self {
            Value::F32(v) => ([v, 0.0, 0.0, 0.0], 1),
            Value::I32(v) => ([v as f32, 0.0, 0.0, 0.0], 1),
            Value::U32(v) => ([v as f32, 0.0, 0.0, 0.0], 1),
            Value::Vec2(v) => ([v.x, v.y, 0.0, 0.0], 2),
            Value::Vec3(v) => ([v.x, v.y, v.z, 0.0], 3),
            Value::Vec4(v) => ([v.x, v.y, v.z, v.w], 4),
            Value::Quat(v) => ([v.x, v.y, v.z, v.w], 4),
            _ => ([0.0; 4], 0),
        }
    }

    fn from_numbers(kind: Kind, n: [f32; 4]) -> Option<Value> {
        Some(match kind {
            Kind::F32 => Value::F32(n[0]),
            Kind::Vec2 => Value::Vec2(Vec2::new(n[0], n[1])),
            Kind::Vec3 => Value::Vec3(Vec3::new(n[0], n[1], n[2])),
            Kind::Vec4 => Value::Vec4(Vec4::new(n[0], n[1], n[2], n[3])),
            _ => return None,
        })
    }

    /// One number of a vector. `None` for rotations, whose numbers belong together, and for what has no parts.
    pub fn part(&self, i: usize) -> Option<f32> {
        let (all, count) = self.numbers();
        let is_vector = matches!(self, Value::Vec2(_) | Value::Vec3(_) | Value::Vec4(_));
        (is_vector && i < count).then(|| all[i])
    }

    pub fn with_part(&self, i: usize, to: f32) -> Option<Value> {
        self.part(i)?;
        let mut all = self.numbers().0;
        all[i] = to;
        Value::from_numbers(self.kind(), all)
    }

    /// All its numbers times one. `None` for words, entities and rotations.
    pub fn scaled(&self, by: f32) -> Option<Value> {
        match *self {
            Value::I32(v) => Some(Value::I32((v as f32 * by).round() as i32)),
            Value::U32(v) => Some(Value::U32((v as f32 * by).round() as u32)),
            _ => Value::from_numbers(self.kind(), self.numbers().0.map(|v| v * by)),
        }
    }

    /// `+`, `-` or `*` with a value of the same kind. Adding a rotation turns by it.
    pub fn combined(&self, how: char, by: &Value) -> Option<Value> {
        let whole = |a: i64, b: i64| match how {
            '+' => a + b,
            '-' => a - b,
            _ => a.saturating_mul(b),
        };
        match (*self, *by) {
            (Value::I32(a), Value::I32(b)) => {
                Some(Value::I32(whole(a as i64, b as i64).clamp(i32::MIN as i64, i32::MAX as i64) as i32))
            }
            (Value::U32(a), Value::U32(b)) => {
                Some(Value::U32(whole(a as i64, b as i64).clamp(0, u32::MAX as i64) as u32))
            }
            (Value::Quat(a), Value::Quat(b)) if how == '+' => Some(Value::Quat((b * a).normalize())),
            (Value::Quat(a), Value::Quat(b)) if how == '-' => Some(Value::Quat((b.conjugate() * a).normalize())),
            _ if self.kind() == by.kind() => {
                let (a, b) = (self.numbers().0, by.numbers().0);
                let mut out = [0.0; 4];
                for i in 0..4 {
                    out[i] = match how {
                        '+' => a[i] + b[i],
                        '-' => a[i] - b[i],
                        _ => a[i] * b[i],
                    };
                }
                Value::from_numbers(self.kind(), out)
            }
            _ => None,
        }
    }

    /// Up to 16 bytes, little-endian.
    pub(crate) fn to_bytes(self) -> [u8; 16] {
        let mut out = [0u8; 16];
        let mut words = |all: &[u32]| {
            for (i, w) in all.iter().enumerate() {
                out[i * 4..i * 4 + 4].copy_from_slice(&w.to_le_bytes());
            }
        };
        match self {
            Value::Bool(v) => words(&[v as u32]),
            Value::I32(v) => words(&[v as u32]),
            Value::U32(v) => words(&[v]),
            Value::Entity(v) => words(&[v.index, v.generation]),
            Value::Text(v) => words(&[v.0]),
            _ => {
                let (n, count) = self.numbers();
                words(&n.map(f32::to_bits)[..count]);
            }
        }
        out
    }

    pub(crate) fn from_bytes(kind: Kind, bytes: &[u8]) -> Value {
        let word = |i: usize| match bytes.get(i * 4..i * 4 + 4) {
            Some(b) => u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            None => 0,
        };
        let float = |i: usize| f32::from_bits(word(i));
        match kind {
            Kind::Bool => Value::Bool(word(0) & 0xff != 0),
            Kind::I32 => Value::I32(word(0) as i32),
            Kind::U32 => Value::U32(word(0)),
            Kind::F32 => Value::F32(float(0)),
            Kind::Vec2 => Value::Vec2(Vec2::new(float(0), float(1))),
            Kind::Vec3 => Value::Vec3(Vec3::new(float(0), float(1), float(2))),
            Kind::Vec4 => Value::Vec4(Vec4::new(float(0), float(1), float(2), float(3))),
            Kind::Quat => Value::Quat(Quat::new(float(0), float(1), float(2), float(3))),
            Kind::Entity => Value::Entity(Entity { index: word(0), generation: word(1) }),
            Kind::Text => Value::Text(Text(word(0))),
        }
    }

    /// Reads what a person or an agent wrote: `3`, `true`, `1,2,3`, `robot-2`. A rotation is
    /// yaw, pitch and roll in degrees (the last ones may be left out), or the four numbers of a quaternion. `find` looks up entities.
    pub fn parse(kind: Kind, words: &str, texts: &mut Texts, find: &dyn Fn(&str) -> Option<Entity>) -> Result<Value> {
        let words = words.trim().trim_matches('"');
        let bad = || format!("'{words}' isn't {}", kind.example());
        let floats = |count: usize| -> Result<[f32; 4]> {
            let mut out = [0.0; 4];
            let parts: Vec<&str> = words
                .trim_matches(|c| c == '(' || c == ')' || c == '[' || c == ']')
                .split(|c: char| c == ',' || c == ' ')
                .filter(|p| !p.is_empty())
                .collect();
            if parts.len() != count {
                return Err(bad());
            }
            for (i, part) in parts.iter().enumerate() {
                out[i] = part.parse::<f32>().ok().filter(|v| v.is_finite()).ok_or_else(bad)?;
            }
            Ok(out)
        };
        Ok(match kind {
            Kind::Bool => match words {
                "true" | "on" | "yes" | "1" => Value::Bool(true),
                "false" | "off" | "no" | "0" => Value::Bool(false),
                _ => return Err(bad()),
            },
            Kind::I32 => Value::I32(words.parse::<i32>().map_err(|_| bad())?),
            Kind::U32 => Value::U32(words.parse::<u32>().map_err(|_| bad())?),
            Kind::F32 => Value::F32(floats(1)?[0]),
            // One number stands for all, as in `scale=2`.
            Kind::Vec2 => floats(2).or_else(|e| floats(1).map(|v| [v[0]; 4]).map_err(|_| e)).map(|v| Value::Vec2(Vec2::new(v[0], v[1])))?,
            Kind::Vec3 => floats(3).or_else(|e| floats(1).map(|v| [v[0]; 4]).map_err(|_| e)).map(|v| Value::Vec3(Vec3::new(v[0], v[1], v[2])))?,
            // A colour may leave out how opaque it is.
            Kind::Vec4 => floats(4).or_else(|_| floats(3).map(|v| [v[0], v[1], v[2], 1.0])).map(|v| Value::Vec4(Vec4::new(v[0], v[1], v[2], v[3])))?,
            Kind::Quat => {
                if let Ok(v) = floats(1).or_else(|_| floats(2)).or_else(|_| floats(3)) {
                    let [yaw, pitch, roll] = [v[0], v[1], v[2]].map(|v| (v % 360.0).to_radians());
                    return Ok(Value::Quat(Quat::from_euler(yaw, pitch, roll)));
                }
                let v = floats(4)?;
                let q = Quat::new(v[0], v[1], v[2], v[3]);
                if !(1e-6..1e12).contains(&q.dot(q)) {
                    return Err(bad());
                }
                Value::Quat(q.normalize())
            }
            Kind::Entity if words == "none" => Value::Entity(Entity::NONE),
            Kind::Entity => Value::Entity(find(words).ok_or_else(|| format!("no entity '{words}'"))?),
            Kind::Text => Value::Text(texts.put(words)),
        })
    }

    /// Short, and `parse` reads it back.
    pub fn show(&self, texts: &Texts, name: &dyn Fn(Entity) -> String) -> String {
        match *self {
            Value::Bool(v) => v.to_string(),
            Value::I32(v) => v.to_string(),
            Value::U32(v) => v.to_string(),
            Value::Entity(e) => name(e),
            Value::Text(t) => {
                let text = texts.get(t);
                if text.contains(' ') || text.is_empty() { format!("\"{text}\"") } else { text.to_string() }
            }
            Value::Quat(q) => {
                let (yaw, pitch, roll) = q.to_euler();
                [yaw, pitch, roll].map(|v| number((v.to_degrees() * 100.0).round() / 100.0)).join(",")
            }
            _ => {
                let (n, count) = self.numbers();
                let all: Vec<String> = n[..count].iter().map(|v| number(*v)).collect();
                all.join(",")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_short() {
        let shown: Vec<String> = [1.0, -2.5, 0.1234567, 1e-5, 0.0, 1234.0, -0.0].iter().map(|v| number(*v)).collect();
        assert_eq!(shown, ["1", "-2.5", "0.123", "1.0e-5", "0", "1234", "0"]);
    }

    #[test]
    fn reads_what_it_shows_and_refuses_nonsense() {
        let mut texts = Texts::default();
        let find = |name: &str| if name == "door" { Some(Entity { index: 4, generation: 2 }) } else { None };
        let mut read = |kind, words: &str| Value::parse(kind, words, &mut texts, &find);
        assert_eq!(read(Kind::Vec3, "1, 2.5,-3"), Ok(Value::Vec3(Vec3::new(1.0, 2.5, -3.0))));
        assert_eq!(read(Kind::Vec3, "[1 2 3]"), Ok(Value::Vec3(Vec3::new(1.0, 2.0, 3.0))));
        assert_eq!(read(Kind::Quat, "90"), read(Kind::Quat, "90,0,0"));
        assert_eq!(read(Kind::Quat, "30,-20,10").unwrap().show(&Texts::default(), &|_| String::new()), "30,-20,10");
        assert_eq!(read(Kind::Bool, "on"), Ok(Value::Bool(true)));
        assert_eq!(read(Kind::Entity, "door"), Ok(Value::Entity(Entity { index: 4, generation: 2 })));
        for (kind, words) in [
            (Kind::F32, "NaN"),
            (Kind::F32, "1e99"),
            (Kind::Vec3, "1,2"),
            (Kind::U32, "-1"),
            (Kind::Quat, "0,0,0,0"),
            (Kind::Entity, "window"),
            (Kind::Bool, ""),
        ] {
            assert!(read(kind, words).is_err(), "{words}");
        }
    }

    #[test]
    fn through_bytes_and_back() {
        for v in [
            Value::Bool(true),
            Value::I32(-5),
            Value::U32(u32::MAX),
            Value::F32(0.1),
            Value::Vec2(Vec2::new(1.0, 2.0)),
            Value::Vec4(Vec4::new(1.0, 2.0, 3.0, 4.0)),
            Value::Entity(Entity { index: 9, generation: 8 }),
            Value::Text(Text(3)),
        ] {
            assert_eq!(Value::from_bytes(v.kind(), &v.to_bytes()), v);
        }
    }
}
