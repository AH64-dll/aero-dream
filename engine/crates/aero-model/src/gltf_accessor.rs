//! glTF 2.0 buffer view and accessor decoding (all component/value types including sparse).
use crate::types::{ModelError, Result};
use aero_codec::JsonValue;
use aero_math::{Mat4, Quat, Vec2, Vec3, Vec4};

pub(crate) struct BufferView {
    pub buffer: usize,
    pub offset: usize,
    pub length: usize,
    pub stride: Option<usize>,
}

pub(crate) fn parse_buffer_views(root: &JsonValue, buffers: &mut Vec<Vec<u8>>) -> Result<Vec<BufferView>> {
    let mut out = Vec::new();
    let Some(arr) = root.get("bufferViews").and_then(JsonValue::as_array) else {
        return Ok(out);
    };
    for v in arr {
        if let Some(ext) = v.get("extensions").and_then(|e| e.get("EXT_meshopt_compression")) {
            let src_buf = ext
                .get("buffer")
                .and_then(JsonValue::as_usize)
                .ok_or_else(|| ModelError::new("EXT_meshopt_compression missing buffer"))?;
            let src_off = ext.get("byteOffset").and_then(JsonValue::as_usize).unwrap_or(0);
            let src_len = ext
                .get("byteLength")
                .and_then(JsonValue::as_usize)
                .ok_or_else(|| ModelError::new("EXT_meshopt_compression missing byteLength"))?;
            let stride = ext
                .get("byteStride")
                .and_then(JsonValue::as_usize)
                .ok_or_else(|| ModelError::new("EXT_meshopt_compression missing byteStride"))?;
            let count = ext
                .get("count")
                .and_then(JsonValue::as_usize)
                .ok_or_else(|| ModelError::new("EXT_meshopt_compression missing count"))?;
            let mode = crate::meshopt::MeshoptMode::parse(
                ext.get("mode").and_then(JsonValue::as_str).unwrap_or(""),
            )?;
            let filter = crate::meshopt::MeshoptFilter::parse(
                ext.get("filter").and_then(JsonValue::as_str),
            )?;
            let src_end = src_off
                .checked_add(src_len)
                .ok_or_else(|| ModelError::new("EXT_meshopt_compression offset overflow"))?;
            let src = buffers
                .get(src_buf)
                .and_then(|b| b.get(src_off..src_end))
                .ok_or_else(|| ModelError::new("EXT_meshopt_compression source span out of bounds"))?;
            let decoded = crate::meshopt::decode_meshopt(src, count, stride, mode, filter)?;
            let decoded_len = decoded.len();
            let new_buf = buffers.len();
            buffers.push(decoded);
            out.push(BufferView {
                buffer: new_buf,
                offset: 0,
                length: decoded_len,
                stride: v.get("byteStride").and_then(JsonValue::as_usize),
            });
            continue;
        }
        let buffer = v
            .get("buffer")
            .and_then(JsonValue::as_usize)
            .ok_or_else(|| ModelError::new("bufferView missing buffer"))?;
        let offset = v.get("byteOffset").and_then(JsonValue::as_usize).unwrap_or(0);
        let length = v
            .get("byteLength")
            .and_then(JsonValue::as_usize)
            .ok_or_else(|| ModelError::new("bufferView missing byteLength"))?;
        let stride = v.get("byteStride").and_then(JsonValue::as_usize);
        out.push(BufferView {
            buffer,
            offset,
            length,
            stride,
        });
    }
    Ok(out)
}

fn comp_size(comp_type: u32) -> Result<usize> {
    match comp_type {
        5120 | 5121 => Ok(1),
        5122 | 5123 => Ok(2),
        5125 | 5126 => Ok(4),
        _ => Err(ModelError::new(format!(
            "unsupported accessor componentType {comp_type}"
        ))),
    }
}

fn type_count(kind: &str) -> Result<usize> {
    match kind {
        "SCALAR" => Ok(1),
        "VEC2" => Ok(2),
        "VEC3" => Ok(3),
        "VEC4" | "MAT2" => Ok(4),
        "MAT3" => Ok(9),
        "MAT4" => Ok(16),
        _ => Err(ModelError::new(format!("unsupported accessor type {kind}"))),
    }
}

fn read_comp_f32(b: &[u8], off: usize, comp_type: u32, norm: bool) -> Result<f32> {
    let sz = comp_size(comp_type)?;
    let s = b
        .get(off..off + sz)
        .ok_or_else(|| ModelError::new("accessor element out of bounds"))?;
    let v = match comp_type {
        5120 => {
            let x = s[0] as i8 as f32;
            if norm {
                (x / 127.0).max(-1.0)
            } else {
                x
            }
        }
        5121 => {
            let x = s[0] as f32;
            if norm {
                x / 255.0
            } else {
                x
            }
        }
        5122 => {
            let x = i16::from_le_bytes([s[0], s[1]]) as f32;
            if norm {
                (x / 32_767.0).max(-1.0)
            } else {
                x
            }
        }
        5123 => {
            let x = u16::from_le_bytes([s[0], s[1]]) as f32;
            if norm {
                x / 65_535.0
            } else {
                x
            }
        }
        5125 => {
            let x = u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f32;
            if norm {
                x / 4_294_967_295.0
            } else {
                x
            }
        }
        _ => f32::from_le_bytes([s[0], s[1], s[2], s[3]]),
    };
    Ok(v)
}

fn read_comp_u32(b: &[u8], off: usize, comp_type: u32) -> Result<u32> {
    let sz = comp_size(comp_type)?;
    let s = b
        .get(off..off + sz)
        .ok_or_else(|| ModelError::new("index element out of bounds"))?;
    match comp_type {
        5121 => Ok(s[0] as u32),
        5123 => Ok(u16::from_le_bytes([s[0], s[1]]) as u32),
        5125 => Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]])),
        _ => Err(ModelError::new(format!(
            "unsupported index componentType {comp_type}"
        ))),
    }
}

/// Reads an accessor as flat `f32` values (`count * num_components`), applying sparse overrides.
/// Check the whole strided span before allocating or looking up any element.
fn span<'a>(
    spec: &JsonValue,
    views: &[BufferView],
    buffers: &'a [Vec<u8>],
    count: usize,
    width: usize,
    packed: bool,
) -> Result<(&'a [u8], usize)> {
    let view = spec
        .get("bufferView")
        .and_then(JsonValue::as_usize)
        .and_then(|i| views.get(i))
        .ok_or_else(|| ModelError::new("bad bufferView"))?;
    let bytes = buffers
        .get(view.buffer)
        .and_then(|b| b.get(view.offset..))
        .and_then(|b| b.get(..view.length))
        .ok_or_else(|| ModelError::new("bad view bounds"))?;
    let offset = spec.get("byteOffset").and_then(JsonValue::as_usize).unwrap_or(0);
    let stride = view.stride.unwrap_or(width);
    let len = count
        .checked_sub(1)
        .and_then(|n| n.checked_mul(stride))
        .and_then(|n| n.checked_add(width))
        .ok_or_else(|| ModelError::new("bad element span"))?;
    if stride < width || (packed && view.stride.is_some()) {
        return Err(ModelError::new("invalid accessor stride"));
    }
    let data = bytes
        .get(offset..)
        .and_then(|b| b.get(..len))
        .ok_or_else(|| ModelError::new("accessor exceeds view"))?;
    Ok((data, stride))
}

fn component(spec: &JsonValue) -> Result<u32> {
    spec.get("componentType")
        .and_then(JsonValue::as_usize)
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| ModelError::new("bad componentType"))
}

fn decode<T: Default + Copy>(
    root: &JsonValue,
    views: &[BufferView],
    buffers: &[Vec<u8>],
    idx: usize,
    read: impl Fn(&[u8], usize, u32, bool) -> Result<T>,
) -> Result<(Vec<T>, usize, usize)> {
    let acc = root
        .get("accessors")
        .and_then(JsonValue::as_array)
        .and_then(|a| a.get(idx))
        .ok_or_else(|| ModelError::new("accessor index out of range"))?;
    let ty = component(acc)?;
    let size = comp_size(ty)?;
    let norm = acc
        .get("normalized")
        .and_then(JsonValue::as_bool)
        .unwrap_or(false);
    let n = type_count(acc.get("type").and_then(JsonValue::as_str).unwrap_or(""))?;
    let count = acc.get("count").and_then(JsonValue::as_usize).unwrap_or(0);
    if count == 0 || count > 16_777_216 / n {
        return Err(ModelError::new("empty or oversized accessor"));
    }
    let base = if acc.get("bufferView").is_some() {
        Some(span(acc, views, buffers, count, size * n, false)?)
    } else {
        None
    };
    let mut out = vec![T::default(); count * n];
    let mut write = |index: usize, bytes: &[u8]| -> Result<()> {
        for c in 0..n {
            out[index * n + c] = read(bytes, c * size, ty, norm)?;
        }
        Ok(())
    };
    if let Some((data, stride)) = base {
        for i in 0..count {
            write(i, &data[i * stride..])?;
        }
    }
    if let Some(s) = acc.get("sparse") {
        let num = s
            .get("count")
            .and_then(JsonValue::as_usize)
            .filter(|&v| v > 0 && v <= count)
            .ok_or_else(|| ModelError::new("bad sparse count"))?;
        let indices = s
            .get("indices")
            .ok_or_else(|| ModelError::new("missing sparse indices"))?;
        let values = s
            .get("values")
            .ok_or_else(|| ModelError::new("missing sparse values"))?;
        let it = component(indices)?;
        let (ib, step) = span(indices, views, buffers, num, comp_size(it)?, true)?;
        let (vb, width) = span(values, views, buffers, num, size * n, true)?;
        let mut next = 0;
        for i in 0..num {
            let target = read_comp_u32(ib, i * step, it)? as usize;
            if target < next || target >= count {
                return Err(ModelError::new("bad sparse index"));
            }
            write(target, &vb[i * width..])?;
            next = target + 1;
        }
    }
    Ok((out, count, n))
}

pub(crate) fn read_accessor_f32(
    root: &JsonValue,
    views: &[BufferView],
    buffers: &[Vec<u8>],
    idx: usize,
) -> Result<(Vec<f32>, usize, usize)> {
    decode(root, views, buffers, idx, read_comp_f32)
}

pub(crate) fn read_accessor_u32(
    root: &JsonValue,
    views: &[BufferView],
    buffers: &[Vec<u8>],
    idx: usize,
) -> Result<(Vec<u32>, usize, usize)> {
    decode(root, views, buffers, idx, |b, off, ty, _| {
        read_comp_u32(b, off, ty)
    })
}
pub(crate) fn to_vec2(flat: &[f32], ncomp: usize) -> Result<Vec<Vec2>> {
    if ncomp != 2 {
        return Err(ModelError::new("expected VEC2 accessor"));
    }
    Ok(flat.chunks_exact(2).map(|c| Vec2::new(c[0], c[1])).collect())
}

pub(crate) fn to_vec3(flat: &[f32], ncomp: usize) -> Result<Vec<Vec3>> {
    if ncomp != 3 {
        return Err(ModelError::new("expected VEC3 accessor"));
    }
    Ok(flat
        .chunks_exact(3)
        .map(|c| Vec3::new(c[0], c[1], c[2]))
        .collect())
}

pub(crate) fn to_vec4(flat: &[f32], ncomp: usize) -> Result<Vec<Vec4>> {
    if ncomp == 4 {
        Ok(flat
            .chunks_exact(4)
            .map(|c| Vec4::new(c[0], c[1], c[2], c[3]))
            .collect())
    } else if ncomp == 3 {
        Ok(flat
            .chunks_exact(3)
            .map(|c| Vec4::new(c[0], c[1], c[2], 1.0))
            .collect())
    } else {
        Err(ModelError::new("expected VEC3/VEC4 accessor"))
    }
}

pub(crate) fn to_quat(flat: &[f32], ncomp: usize) -> Result<Vec<Quat>> {
    if ncomp != 4 {
        return Err(ModelError::new("expected VEC4 rotation accessor"));
    }
    Ok(flat
        .chunks_exact(4)
        .map(|c| Quat::new(c[0], c[1], c[2], c[3]))
        .collect())
}

pub(crate) fn to_mat4(flat: &[f32], ncomp: usize) -> Result<Vec<Mat4>> {
    if ncomp != 16 {
        return Err(ModelError::new("expected MAT4 accessor"));
    }
    Ok(flat
        .chunks_exact(16)
        .map(|m| Mat4 {
            x: Vec4::new(m[0], m[1], m[2], m[3]),
            y: Vec4::new(m[4], m[5], m[6], m[7]),
            z: Vec4::new(m[8], m[9], m[10], m[11]),
            w: Vec4::new(m[12], m[13], m[14], m[15]),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_integer_indices_and_view_limits() {
        let json = r#"{"accessors":[{"count":3,"type":"SCALAR","componentType":5121,
            "sparse":{"count":2,"indices":{"bufferView":0,"componentType":5121},
            "values":{"bufferView":1}}}],"bufferViews":[{"buffer":0,"byteLength":2},
            {"buffer":0,"byteOffset":2,"byteLength":2}]}"#;
        let doc = aero_codec::parse_json(json, 16).unwrap();
        let mut data = vec![vec![1, 2, 7, 9]];
        let mut views = parse_buffer_views(&doc, &mut data).unwrap();
        assert_eq!(read_accessor_u32(&doc, &views, &data, 0).unwrap().0, [0, 7, 9]);
        assert!(read_accessor_u32(&doc, &views, &[vec![2, 1, 7, 9]], 0).is_err());
        views[1].length = 1;
        assert!(read_accessor_u32(&doc, &views, &data, 0).is_err());
        assert!(read_accessor_f32(&doc, &views, &data, 0).is_err());
    }

    #[test]
    fn huge_counts_and_strides_are_rejected_before_allocation() {
        for (count, stride) in [(999999999, 4u64), (5, 9000000000000000000)] {
            let json = format!(
                r#"{{"accessors":[{{"count":{count},"type":"SCALAR",
                "componentType":5125,"bufferView":0}}],"bufferViews":[{{"buffer":0,
                "byteLength":4,"byteStride":{stride}}}]}}"#
            );
            let doc = aero_codec::parse_json(&json, 16).unwrap();
            let mut bufs = vec![vec![0; 4]];
            let views = parse_buffer_views(&doc, &mut bufs).unwrap();
            assert!(read_accessor_u32(&doc, &views, &bufs, 0).is_err());
            assert!(read_accessor_f32(&doc, &views, &bufs, 0).is_err());
        }
    }
}
