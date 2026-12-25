use std::collections::BTreeMap;

/// A short text kept once for the whole world, as a number. 0 is the empty text.
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct Text(pub u32);

#[derive(Clone, Default)]
pub struct Texts {
    all: Vec<String>,
    numbers: BTreeMap<String, u32>,
}

impl Texts {
    pub fn put(&mut self, text: &str) -> Text {
        if text.is_empty() {
            return Text(0);
        }
        if let Some(n) = self.numbers.get(text) {
            return Text(*n);
        }
        self.all.push(text.to_string());
        let n = self.all.len() as u32;
        self.numbers.insert(text.to_string(), n);
        Text(n)
    }

    /// Empty for a number that no text has.
    pub fn get(&self, text: Text) -> &str {
        match text.0 {
            0 => "",
            n => self.all.get(n as usize - 1).map_or("", |s| s.as_str()),
        }
    }

    pub fn all(&self) -> &[String] {
        &self.all
    }
}
