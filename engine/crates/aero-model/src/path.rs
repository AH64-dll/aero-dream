//! Safe relative asset path validation and base64 decoding for embedded URIs.
use crate::types::{ModelError, Result};

/// Validates a relative URI/path so it can never escape the asset's folder.
///
/// Rejects absolute paths, drive prefixes, schemes, NUL bytes, backslashes, and `..` traversal.
pub fn safe_asset_path(raw: &str) -> Result<String> {
    if raw.is_empty() {
        return Err(ModelError::new("empty asset URI"));
    }
    let decoded = percent_decode(raw)?;
    if decoded.is_empty() || decoded.contains('\0') {
        return Err(ModelError::new("invalid or NUL byte in asset path"));
    }
    if decoded.starts_with('/') || decoded.starts_with('\\') {
        return Err(ModelError::new(format!("absolute asset path rejected: {raw}")));
    }
    if decoded.contains('\\') {
        return Err(ModelError::new(format!("backslash rejected in asset path: {raw}")));
    }
    if decoded.contains(':') {
        return Err(ModelError::new(format!("scheme or drive rejected in asset path: {raw}")));
    }
    let mut parts = Vec::new();
    for seg in decoded.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err(ModelError::new(format!("parent traversal rejected in asset path: {raw}")));
        }
        parts.push(seg);
    }
    if parts.is_empty() {
        return Err(ModelError::new("asset path resolves to empty"));
    }
    Ok(parts.join("/"))
}

fn percent_decode(s: &str) -> Result<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(ModelError::new("truncated percent-escape in URI"));
            }
            let hi = hex_val(bytes[i + 1])?;
            let lo = hex_val(bytes[i + 2])?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| ModelError::new("invalid UTF-8 in URI"))
}

fn hex_val(b: u8) -> Result<u8> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(ModelError::new("invalid hex digit in URI escape")),
    }
}

/// Decodes a `data:[mime];base64,<payload>` URI into `(mime_type, bytes)`.
pub fn decode_data_uri(uri: &str, max_bytes: usize) -> Result<(String, Vec<u8>)> {
    let rest = uri.strip_prefix("data:").ok_or_else(|| ModelError::new("not a data URI"))?;
    let (meta, payload) = rest.split_once(',').ok_or_else(|| ModelError::new("malformed data URI"))?;
    let Some(mime) = meta.strip_suffix(";base64") else {
        return Err(ModelError::new("only base64 data URIs are supported"));
    };
    let bytes = decode_base64(payload, max_bytes)?;
    Ok((mime.to_string(), bytes))
}

fn decode_base64(input: &str, max_bytes: usize) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity((input.len() / 4) * 3);
    let mut buf = [0u8; 4];
    let mut count = 0usize;
    let mut pad = 0usize;
    for b in input.bytes() {
        if b == b' ' || b == b'\n' || b == b'\r' || b == b'\t' {
            continue;
        }
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                pad += 1;
                0
            }
            _ => return Err(ModelError::new("invalid base64 character")),
        };
        buf[count] = v;
        count += 1;
        if count == 4 {
            if out.len().saturating_add(3 - pad.min(2)) > max_bytes {
                return Err(ModelError::new("embedded base64 exceeds limit"));
            }
            out.push((buf[0] << 2) | (buf[1] >> 4));
            if pad < 2 {
                out.push((buf[1] << 4) | (buf[2] >> 2));
            }
            if pad < 1 {
                out.push((buf[2] << 6) | buf[3]);
            }
            count = 0;
            pad = 0;
        }
    }
    if count != 0 {
        return Err(ModelError::new("truncated base64 payload"));
    }
    Ok(out)
}
