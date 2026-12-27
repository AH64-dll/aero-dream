use crate::{Result, Value};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
#[repr(u32)]
pub enum Kind {
    Bool,
    I32,
    U32,
    F32,
    Vec2,
    Vec3,
    Vec4,
    Quat,
    Entity,
    Text,
}

impl Kind {
    pub const ALL: [Kind; 10] = [
        Kind::Bool,
        Kind::I32,
        Kind::U32,
        Kind::F32,
        Kind::Vec2,
        Kind::Vec3,
        Kind::Vec4,
        Kind::Quat,
        Kind::Entity,
        Kind::Text,
    ];

    /// Bytes in a row. Always a multiple of 4, and every field is aligned to 4.
    pub fn size(self) -> u32 {
        match self {
            Kind::Bool | Kind::I32 | Kind::U32 | Kind::F32 | Kind::Text => 4,
            Kind::Vec2 | Kind::Entity => 8,
            Kind::Vec3 => 12,
            Kind::Vec4 | Kind::Quat => 16,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Bool => "bool",
            Kind::I32 => "i32",
            Kind::U32 => "u32",
            Kind::F32 => "f32",
            Kind::Vec2 => "vec2",
            Kind::Vec3 => "vec3",
            Kind::Vec4 => "vec4",
            Kind::Quat => "quat",
            Kind::Entity => "entity",
            Kind::Text => "text",
        }
    }

    pub(crate) fn example(self) -> &'static str {
        match self {
            Kind::Bool => "true or false",
            Kind::I32 => "a whole number",
            Kind::U32 => "a whole number from 0",
            Kind::F32 => "a number",
            Kind::Vec2 => "two numbers like 1,2",
            Kind::Vec3 => "three numbers like 1,2,3",
            Kind::Vec4 => "four numbers like 1,2,3,4",
            Kind::Quat => "a rotation: yaw,pitch,roll in degrees",
            Kind::Entity => "an entity's name",
            Kind::Text => "a text",
        }
    }

    pub fn from_number(n: u32) -> Option<Kind> {
        Kind::ALL.get(n as usize).copied()
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Field {
    pub name: String,
    pub kind: Kind,
    /// Bytes from the start of a row. `Schema::new` sets it.
    pub offset: u32,
    pub default: Value,
    /// What editing allows, for each number in the field.
    pub range: Option<(f32, f32)>,
    pub help: String,
}

impl Field {
    pub fn new(name: &str, kind: Kind) -> Self {
        Self { name: name.into(), kind, offset: 0, default: Value::zero(kind), range: None, help: String::new() }
    }
    pub fn default(mut self, value: Value) -> Self {
        self.default = value;
        self
    }
    pub fn range(mut self, least: f32, most: f32) -> Self {
        self.range = Some((least, most));
        self
    }
    pub fn help(mut self, help: &str) -> Self {
        self.help = help.into();
        self
    }

    pub fn allows(&self, value: &Value) -> Result<()> {
        if value.kind() != self.kind {
            return Err(format!("{} is {}, not {}", self.name, self.kind.name(), value.kind().name()));
        }
        let (numbers, count) = value.numbers();
        for v in &numbers[..count] {
            if !v.is_finite() {
                return Err(format!("{} must be finite", self.name));
            }
            if let Some((least, most)) = self.range.filter(|r| !(r.0..=r.1).contains(v)) {
                let hint = if self.name.contains("angle") { " (radians: 30 degrees are 0.524)" } else { "" };
                return Err(format!("{} goes from {least} to {most}, not {v}{hint}", self.name));
            }
        }
        Ok(())
    }
}

/// What one kind of component is made of.
#[derive(Clone, PartialEq, Debug)]
pub struct Schema {
    pub name: String,
    pub fields: Vec<Field>,
    pub help: String,
    size: u32,
}

/// Rows larger than this belong in an asset, not in the world.
const MOST_BYTES: u32 = 4096;

pub(crate) fn good_name(name: &str) -> bool {
    let first = name.chars().next().is_some_and(|c| c.is_ascii_lowercase());
    first && name.len() <= 64 && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

impl Schema {
    /// Lays the fields out in order with no gaps, as `#[repr(C)]` does for these kinds.
    pub fn new(name: &str, mut fields: Vec<Field>) -> Result<Self> {
        if !good_name(name) {
            return Err(format!("'{name}' isn't a good component name: use a-z, 0-9, _ and -"));
        }
        let mut size = 0;
        for i in 0..fields.len() {
            let field = &fields[i];
            if !good_name(&field.name) || fields[..i].iter().any(|f| f.name == field.name) {
                return Err(format!("{name}: '{}' is a bad or repeated field name", field.name));
            }
            field.allows(&field.default).map_err(|e| format!("{name}: the default is wrong: {e}"))?;
            fields[i].offset = size;
            size += fields[i].kind.size();
            if size > MOST_BYTES {
                return Err(format!("{name} is over {MOST_BYTES} bytes"));
            }
        }
        Ok(Self { name: name.into(), fields, help: String::new(), size })
    }

    pub fn help(mut self, help: &str) -> Self {
        self.help = help.into();
        self
    }

    /// Bytes for a row. A marker with no fields has 0.
    pub fn size(&self) -> usize {
        self.size as usize
    }

    pub fn field(&self, name: &str) -> Result<&Field> {
        let names = || self.fields.iter().map(|f| f.name.as_str());
        self.fields.iter().find(|f| f.name == name).ok_or_else(|| {
            let all: Vec<&str> = names().collect();
            format!("{} in {} (it has: {})", crate::unknown("field", name, names()), self.name, all.join(" "))
        })
    }

    /// Whether rows of one can be read as rows of the other.
    pub fn same_layout(&self, o: &Schema) -> bool {
        self.fields.len() == o.fields.len()
            && self.fields.iter().zip(&o.fields).all(|(a, b)| a.name == b.name && a.kind == b.kind)
    }

    pub(crate) fn default_row(&self) -> Vec<u8> {
        let mut row = Vec::with_capacity(self.size());
        for field in &self.fields {
            row.extend_from_slice(&field.default.to_bytes()[..field.kind.size() as usize]);
        }
        row
    }
}
