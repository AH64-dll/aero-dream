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

pub(crate) fn parse_buffer_views(root: &JsonValue) -> Result<Vec<BufferView>> {
    let mut out = Vec::new();
    let Some(arr) = root.get("bufferViews").and_then(JsonValue::as_array) else {
        return Ok(out);
    };
    for v in arr {
        let buffer = v.get("buffer").and_then(JsonValue::as_usize)
            .ok_or_else(|| ModelError::new("bufferView missing buffer"))?;
        let offset = v.get("byteOffset").and_then(JsonValue::as_usize).unwrap_or(0);
        let length = v.get("byteLength").and_then(JsonValue::as_usize)
            .ok_or_else(|| ModelError::new("bufferView missing byteLength"))?;
        let stride = v.get("byteStride").and_then(JsonValue::as_usize);
        out.push(BufferView { buffer, offset, length, stride });
    }
    Ok(out)
}

fn comp_size(comp_type: u32) -> Result<usize> {
    match comp_type {
        5120 | 5121 => Ok(1),
        5122 | 5123 => Ok(2),
        5125 | 5126 => Ok(4),
        _ => Err(ModelError::new(format!("unsupported accessor componentType {comp_type}"))),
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
    let s = b.get(off..off + sz).ok_or_else(|| ModelError::new("accessor element out of bounds"))?;
    let v = match comp_type {
        5120 => {
            let x = s[0] as i8 as f32;
            if norm { (x / 127.0).max(-1.0) } else { x }
        }
        5121 => {
            let x = s[0] as f32;
            if norm { x / 255.0 } else { x }
        }
        5122 => {
            let x = i16::from_le_bytes([s[0], s[1]]) as f32;
            if norm { (x / 32_767.0).max(-1.0) } else { x }
        }
        5123 => {
            let x = u16::from_le_bytes([s[0], s[1]]) as f32;
            if norm { x / 65_535.0 } else { x }
        }
        5125 => {
            let x = u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f32;
            if norm { x / 4_294_967_295.0 } else { x }
        }
        _ => f32::from_le_bytes([s[0], s[1], s[2], s[3]]),
    };
    Ok(v)
}

fn read_comp_u32(b: &[u8], off: usize, comp_type: u32) -> Result<u32> {
    let sz = comp_size(comp_type)?;
    let s = b.get(off..off + sz).ok_or_else(|| ModelError::new("index element out of bounds"))?;
    match comp_type {
        5121 => Ok(s[0] as u32),
        5123 => Ok(u16::from_le_bytes([s[0], s[1]]) as u32),
        5125 => Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]])),
        _ => Err(ModelError::new(format!("unsupported index componentType {comp_type}"))),
    }
}

/// Reads an accessor as flat `f32` values (`count * num_components`), applying sparse overrides.
pub(crate) fn read_accessor_f32(
    root: &JsonValue,
    views: &[BufferView],
    buffers: &[Vec<u8>],
    idx: usize,
) -> Result<(Vec<f32>, usize, usize)> {
    let acc = root.get("accessors").and_then(JsonValue::as_array)
        .and_then(|a| a.get(idx))
        .ok_or_else(|| ModelError::new("accessor index out of range"))?;
    let comp_type = acc.get("componentType").and_then(JsonValue::as_usize)
        .ok_or_else(|| ModelError::new("accessor missing componentType"))? as u32;
    let kind = acc.get("type").and_then(JsonValue::as_str)
        .ok_or_else(|| ModelError::new("accessor missing type"))?;
    let count = acc.get("count").and_then(JsonValue::as_usize)
        .ok_or_else(|| ModelError::new("accessor missing count"))?;
    let norm = acc.get("normalized").and_then(JsonValue::as_bool).unwrap_or(false);
    let ncomp = type_count(kind)?;
    let csz = comp_size(comp_type)?;
    let elem_sz = csz * ncomp;
    let total = count.checked_mul(ncomp).ok_or_else(|| ModelError::new("accessor count overflow"))?;
    let mut out = vec![0.0f32; total];

    if let Some(bv_idx) = acc.get("bufferView").and_then(JsonValue::as_usize) {
        let bv = views.get(bv_idx).ok_or_else(|| ModelError::new("accessor bufferView out of range"))?;
        let buf = buffers.get(bv.buffer).ok_or_else(|| ModelError::new("buffer index out of range"))?;
        let acc_off = acc.get("byteOffset").and_then(JsonValue::as_usize).unwrap_or(0);
        let base = bv.offset.checked_add(acc_off).ok_or_else(|| ModelError::new("accessor offset overflow"))?;
        let stride = bv.stride.unwrap_or(elem_sz);
        if stride < elem_sz {
            return Err(ModelError::new("bufferView stride smaller than element"));
        }
        let end = bv.offset.checked_add(bv.length).ok_or_else(|| ModelError::new("bufferView overflow"))?;
        if end > buf.len() {
            return Err(ModelError::new("bufferView exceeds buffer length"));
        }
        for i in 0..count {
            let e_off = base.checked_add(i * stride).ok_or_else(|| ModelError::new("element overflow"))?;
            if e_off + elem_sz > end {
                return Err(ModelError::new("accessor exceeds bufferView length"));
            }
            for c in 0..ncomp {
                out[i * ncomp + c] = read_comp_f32(buf, e_off + c * csz, comp_type, norm)?;
            }
        }
    }

    if let Some(sparse) = acc.get("sparse") {
        let scount = sparse.get("count").and_then(JsonValue::as_usize)
            .ok_or_else(|| ModelError::new("sparse accessor missing count"))?;
        let s_idx = sparse.get("indices").ok_or_else(|| ModelError::new("sparse missing indices"))?;
        let s_val = sparse.get("values").ok_or_else(|| ModelError::new("sparse missing values"))?;
        let ibv = views.get(s_idx.get("bufferView").and_then(JsonValue::as_usize)
            .ok_or_else(|| ModelError::new("sparse indices missing bufferView"))?)
            .ok_or_else(|| ModelError::new("sparse index bufferView out of range"))?;
        let icomp = s_idx.get("componentType").and_then(JsonValue::as_usize)
            .ok_or_else(|| ModelError::new("sparse indices missing componentType"))? as u32;
        let ioff = ibv.offset + s_idx.get("byteOffset").and_then(JsonValue::as_usize).unwrap_or(0);
        let ibuf = buffers.get(ibv.buffer).ok_or_else(|| ModelError::new("sparse index buffer missing"))?;
        let isz = comp_size(icomp)?;

        let vbv = views.get(s_val.get("bufferView").and_then(JsonValue::as_usize)
            .ok_or_else(|| ModelError::new("sparse values missing bufferView"))?)
            .ok_or_else(|| ModelError::new("sparse value bufferView out of range"))?;
        let voff = vbv.offset + s_val.get("byteOffset").and_then(JsonValue::as_usize).unwrap_or(0);
        let vbuf = buffers.get(vbv.buffer).ok_or_else(|| ModelError::new("sparse value buffer missing"))?;

        for k in 0..scount {
            let target = read_comp_u32(ibuf, ioff + k * isz, icomp)? as usize;
            if target >= count {
                return Err(ModelError::new("sparse index exceeds accessor count"));
            }
            let ve = voff + k * elem_sz;
            for c in 0..ncomp {
                out[target * ncomp + c] = read_comp_f32(vbuf, ve + c * csz, comp_type, norm)?;
            }
        }
    }
    Ok((out, count, ncomp))
}

pub(crate) fn read_accessor_u32(
    root: &JsonValue,
    views: &[BufferView],
    buffers: &[Vec<u8>],
    idx: usize,
) -> Result<(Vec<u32>, usize, usize)> {
    let acc = root.get("accessors").and_then(JsonValue::as_array)
        .and_then(|a| a.get(idx))
        .ok_or_else(|| ModelError::new("accessor index out of range"))?;
    let comp_type = acc.get("componentType").and_then(JsonValue::as_usize)
        .ok_or_else(|| ModelError::new("accessor missing componentType"))? as u32;
    let kind = acc.get("type").and_then(JsonValue::as_str)
        .ok_or_else(|| ModelError::new("accessor missing type"))?;
    let count = acc.get("count").and_then(JsonValue::as_usize)
        .ok_or_else(|| ModelError::new("accessor missing count"))?;
    let ncomp = type_count(kind)?;
    let csz = comp_size(comp_type)?;
    let elem_sz = csz * ncomp;
    let mut out = vec![0u32; count * ncomp];
    if let Some(bv_idx) = acc.get("bufferView").and_then(JsonValue::as_usize) {
        let bv = views.get(bv_idx).ok_or_else(|| ModelError::new("bufferView out of range"))?;
        let buf = buffers.get(bv.buffer).ok_or_else(|| ModelError::new("buffer out of range"))?;
        let base = bv.offset + acc.get("byteOffset").and_then(JsonValue::as_usize).unwrap_or(0);
        let stride = bv.stride.unwrap_or(elem_sz);
        for i in 0..count {
            let e_off = base + i * stride;
            for c in 0..ncomp {
                out[i * ncomp + c] = read_comp_u32(buf, e_off + c * csz, comp_type)?;
            }
        }
    }
    Ok((out, count, ncomp))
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
    Ok(flat.chunks_exact(3).map(|c| Vec3::new(c[0], c[1], c[2])).collect())
}

pub(crate) fn to_vec4(flat: &[f32], ncomp: usize) -> Result<Vec<Vec4>> {
    if ncomp == 4 {
        Ok(flat.chunks_exact(4).map(|c| Vec4::new(c[0], c[1], c[2], c[3])).collect())
    } else if ncomp == 3 {
        Ok(flat.chunks_exact(3).map(|c| Vec4::new(c[0], c[1], c[2], 1.0)).collect())
    } else {
        Err(ModelError::new("expected VEC3/VEC4 accessor"))
    }
}

pub(crate) fn to_quat(flat: &[f32], ncomp: usize) -> Result<Vec<Quat>> {
    if ncomp != 4 {
        return Err(ModelError::new("expected VEC4 rotation accessor"));
    }
    Ok(flat.chunks_exact(4).map(|c| Quat::new(c[0], c[1], c[2], c[3]).normalize()).collect())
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
