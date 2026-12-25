//! Compact RFC 8259 JSON parser (exact line/column errors, depth limit) and writer.
use crate::error::{CodecError, Result};

/// JSON value preserving object key insertion order without hashing.
#[derive(Clone, Debug, PartialEq)]
pub enum JsonValue {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<JsonValue>),
    Object(Vec<(String, JsonValue)>),
}

impl JsonValue {
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(n) => Some(*n),
            _ => None,
        }
    }
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Number(n) if n.is_finite() && *n >= i64::MIN as f64 && *n <= i64::MAX as f64 => {
                if n.fract() == 0.0 { Some(*n as i64) } else { None }
            }
            _ => None,
        }
    }
    pub fn as_usize(&self) -> Option<usize> {
        let i = self.as_i64()?;
        if i >= 0 { Some(i as usize) } else { None }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            _ => None,
        }
    }
    pub fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            Self::Array(a) => Some(a.as_slice()),
            _ => None,
        }
    }
    pub fn as_object(&self) -> Option<&[(String, JsonValue)]> {
        match self {
            Self::Object(o) => Some(o.as_slice()),
            _ => None,
        }
    }
    /// Looks up an object field by exact name.
    pub fn get(&self, key: &str) -> Option<&JsonValue> {
        let obj = self.as_object()?;
        for (k, v) in obj {
            if k == key {
                return Some(v);
            }
        }
        None
    }
}

struct Parser<'a> {
    src: &'a [u8],
    pos: usize,
    line: u32,
    col: u32,
    depth: usize,
    max_depth: usize,
}

/// Parses UTF-8 JSON with a nesting depth limit and exact 1-based line/column errors.
pub fn parse_json(input: &str, max_depth: usize) -> Result<JsonValue> {
    let mut p = Parser { src: input.as_bytes(), pos: 0, line: 1, col: 1, depth: 0, max_depth };
    p.skip_ws();
    let val = p.parse_value()?;
    p.skip_ws();
    if p.pos != p.src.len() {
        return Err(p.err("unexpected trailing content"));
    }
    Ok(val)
}

impl<'a> Parser<'a> {
    fn err(&self, msg: impl Into<String>) -> CodecError {
        CodecError::syntax(self.line, self.col, self.pos, msg)
    }

    fn peek(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        if b == b'\n' {
            self.line += 1;
            self.col = 1;
        } else if (b & 0xC0) != 0x80 {
            self.col += 1;
        }
        Some(b)
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            match b {
                b' ' | b'\t' | b'\r' | b'\n' => {
                    self.bump();
                }
                _ => break,
            }
        }
    }

    fn expect_bytes(&mut self, lit: &[u8]) -> Result<()> {
        for &want in lit {
            match self.peek() {
                Some(b) if b == want => {
                    self.bump();
                }
                _ => return Err(self.err(format!("expected '{}'", want as char))),
            }
        }
        Ok(())
    }

    fn parse_value(&mut self) -> Result<JsonValue> {
        self.skip_ws();
        match self.peek() {
            Some(b'n') => {
                self.expect_bytes(b"null")?;
                Ok(JsonValue::Null)
            }
            Some(b't') => {
                self.expect_bytes(b"true")?;
                Ok(JsonValue::Bool(true))
            }
            Some(b'f') => {
                self.expect_bytes(b"false")?;
                Ok(JsonValue::Bool(false))
            }
            Some(b'"') => self.parse_string().map(JsonValue::String),
            Some(b'[') => self.parse_array(),
            Some(b'{') => self.parse_object(),
            Some(b'-') | Some(b'0'..=b'9') => self.parse_number(),
            Some(b) => Err(self.err(format!("unexpected character '{}'", b as char))),
            None => Err(self.err("unexpected end of input")),
        }
    }

    fn enter(&mut self) -> Result<()> {
        if self.depth >= self.max_depth {
            return Err(CodecError::depth(self.line, self.col, self.pos, self.max_depth));
        }
        self.depth += 1;
        Ok(())
    }

    fn parse_array(&mut self) -> Result<JsonValue> {
        self.enter()?;
        self.bump();
        self.skip_ws();
        let mut out = Vec::new();
        if self.peek() == Some(b']') {
            self.bump();
            self.depth -= 1;
            return Ok(JsonValue::Array(out));
        }
        loop {
            out.push(self.parse_value()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.bump();
                }
                Some(b']') => {
                    self.bump();
                    self.depth -= 1;
                    return Ok(JsonValue::Array(out));
                }
                _ => return Err(self.err("expected ',' or ']' in array")),
            }
        }
    }

    fn parse_object(&mut self) -> Result<JsonValue> {
        self.enter()?;
        self.bump();
        self.skip_ws();
        let mut out = Vec::new();
        if self.peek() == Some(b'}') {
            self.bump();
            self.depth -= 1;
            return Ok(JsonValue::Object(out));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(self.err("expected string key in object"));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.bump() != Some(b':') {
                return Err(self.err("expected ':' after object key"));
            }
            let val = self.parse_value()?;
            out.push((key, val));
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.bump();
                }
                Some(b'}') => {
                    self.bump();
                    self.depth -= 1;
                    return Ok(JsonValue::Object(out));
                }
                _ => return Err(self.err("expected ',' or '}' in object")),
            }
        }
    }

    fn parse_hex4(&mut self) -> Result<u16> {
        let mut val = 0u16;
        for _ in 0..4 {
            let b = self.bump().ok_or_else(|| self.err("truncated unicode escape"))?;
            let digit = match b {
                b'0'..=b'9' => (b - b'0') as u16,
                b'a'..=b'f' => (b - b'a' + 10) as u16,
                b'A'..=b'F' => (b - b'A' + 10) as u16,
                _ => return Err(self.err("invalid hex digit in unicode escape")),
            };
            val = (val << 4) | digit;
        }
        Ok(val)
    }

    fn parse_string(&mut self) -> Result<String> {
        self.bump(); // opening quote
        let mut out = Vec::new();
        loop {
            let start = self.pos;
            while let Some(&b) = self.src.get(self.pos) {
                if b == b'"' || b == b'\\' || b < 0x20 {
                    break;
                }
                self.pos += 1;
                if (b & 0xC0) != 0x80 {
                    self.col += 1;
                }
            }
            out.extend_from_slice(&self.src[start..self.pos]);
            match self.peek() {
                Some(b'"') => {
                    self.bump();
                    return String::from_utf8(out).map_err(|_| self.err("invalid UTF-8 string"));
                }
                Some(b'\\') => {
                    self.bump();
                    let esc = self.bump().ok_or_else(|| self.err("unterminated escape"))?;
                    match esc {
                        b'"' => out.push(b'"'),
                        b'\\' => out.push(b'\\'),
                        b'/' => out.push(b'/'),
                        b'b' => out.push(0x08),
                        b'f' => out.push(0x0C),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let u1 = self.parse_hex4()?;
                            let ch = if (0xD800..=0xDBFF).contains(&u1) {
                                if self.bump() != Some(b'\\') || self.bump() != Some(b'u') {
                                    return Err(self.err("missing low surrogate escape"));
                                }
                                let u2 = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&u2) {
                                    return Err(self.err("invalid low surrogate"));
                                }
                                let cp = 0x10000
                                    + (((u1 - 0xD800) as u32) << 10)
                                    + ((u2 - 0xDC00) as u32);
                                char::from_u32(cp).ok_or_else(|| self.err("invalid code point"))?
                            } else if (0xDC00..=0xDFFF).contains(&u1) {
                                return Err(self.err("unexpected low surrogate"));
                            } else {
                                char::from_u32(u1 as u32)
                                    .ok_or_else(|| self.err("invalid code point"))?
                            };
                            let mut tmp = [0u8; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut tmp).as_bytes());
                        }
                        _ => return Err(self.err("invalid escape sequence")),
                    }
                }
                Some(_) => return Err(self.err("unescaped control character in string")),
                None => return Err(self.err("unterminated string")),
            }
        }
    }

    fn parse_number(&mut self) -> Result<JsonValue> {
        let start = self.pos;
        let (sl, sc) = (self.line, self.col);
        if self.peek() == Some(b'-') {
            self.bump();
        }
        match self.peek() {
            Some(b'0') => {
                self.bump();
                if matches!(self.peek(), Some(b'0'..=b'9')) {
                    return Err(self.err("leading zero in number"));
                }
            }
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.bump();
                }
            }
            _ => return Err(self.err("expected digit in number")),
        }
        if self.peek() == Some(b'.') {
            self.bump();
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.err("expected digit after decimal point"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.bump();
            }
        }
        if matches!(self.peek(), Some(b'e') | Some(b'E')) {
            self.bump();
            if matches!(self.peek(), Some(b'+') | Some(b'-')) {
                self.bump();
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.err("expected digit in exponent"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.bump();
            }
        }
        let s = std::str::from_utf8(&self.src[start..self.pos])
            .map_err(|_| CodecError::syntax(sl, sc, start, "invalid UTF-8 in number"))?;
        let n: f64 = s.parse().map_err(|_| CodecError::syntax(sl, sc, start, "invalid number"))?;
        if !n.is_finite() {
            return Err(CodecError::syntax(sl, sc, start, "number out of f64 range"));
        }
        Ok(JsonValue::Number(n))
    }
}

/// Serializes `value` to compact or indented UTF-8 JSON.
pub fn write_json(value: &JsonValue, pretty: bool) -> String {
    let mut out = String::new();
    write_val(value, pretty, 0, &mut out);
    out
}

fn write_indent(depth: usize, out: &mut String) {
    for _ in 0..depth {
        out.push_str("  ");
    }
}

fn write_str(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x08' => out.push_str("\\b"),
            '\x0C' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_val(value: &JsonValue, pretty: bool, depth: usize, out: &mut String) {
    match value {
        JsonValue::Null => out.push_str("null"),
        JsonValue::Bool(true) => out.push_str("true"),
        JsonValue::Bool(false) => out.push_str("false"),
        JsonValue::Number(n) => {
            if !n.is_finite() {
                out.push_str("null");
            } else if n.fract() == 0.0 && *n >= -9_007_199_254_740_992.0
                && *n <= 9_007_199_254_740_992.0
            {
                let v = *n as i64;
                if v == 0 && n.is_sign_negative() {
                    out.push_str("-0");
                } else {
                    out.push_str(&v.to_string());
                }
            } else {
                out.push_str(&n.to_string());
            }
        }
        JsonValue::String(s) => write_str(s, out),
        JsonValue::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if pretty {
                    out.push('\n');
                    write_indent(depth + 1, out);
                }
                write_val(item, pretty, depth + 1, out);
            }
            if pretty {
                out.push('\n');
                write_indent(depth, out);
            }
            out.push(']');
        }
        JsonValue::Object(entries) => {
            if entries.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push('{');
            for (i, (k, v)) in entries.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if pretty {
                    out.push('\n');
                    write_indent(depth + 1, out);
                }
                write_str(k, out);
                out.push_str(if pretty { ": " } else { ":" });
                write_val(v, pretty, depth + 1, out);
            }
            if pretty {
                out.push('\n');
                write_indent(depth, out);
            }
            out.push('}');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_errors() {
        let src = "{\n  \"a\": [1, -2.5e2, true, null, \"\\uD83D\\uDE00\\n\"],\n  \"b\": {}\n}";
        let val = parse_json(src, 16).unwrap();
        assert_eq!(val.get("a").unwrap().as_array().unwrap()[4].as_str().unwrap(), "😀\n");
        let compact = write_json(&val, false);
        assert_eq!(parse_json(&compact, 16).unwrap(), val);
        let pretty = write_json(&val, true);
        assert_eq!(parse_json(&pretty, 16).unwrap(), val);

        let err = parse_json("{\n  \"x\": 01\n}", 16).unwrap_err();
        assert_eq!(err.line, Some(2));
        assert_eq!(err.col, Some(9));
        let derr = parse_json("[[[[1]]]]", 3).unwrap_err();
        assert_eq!(derr.kind, crate::error::ErrorKind::DepthLimit);
        assert!(parse_json("[1,]", 8).is_err());
        assert!(parse_json("\"a\nb\"", 8).is_err());
        assert!(parse_json("{\"a\":1}x", 8).is_err());
    }
}
