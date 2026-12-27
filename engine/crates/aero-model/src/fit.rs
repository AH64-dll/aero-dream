//! Gives a model from elsewhere a real size: it stands on its place, is as high or long as somebody says, and looks
//! along -Z like everything else. The file stays as it was but for one node above all others.
use crate::types::{Model, ModelError, Result};
use crate::load_gltf;
use aero_codec::{parse_json, write_json, JsonValue};
use aero_math::{Mat4, Vec3};

/// What somebody wants. Metres and degrees.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fit {
    pub high: Option<f32>,
    /// The longer one of its two level sides.
    pub long: Option<f32>,
    pub turn: f32,
}

/// What is in a file, for whoever brought it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inside {
    pub size: Vec3,
    /// How far its lowest point is under its place.
    pub under: f32,
    pub triangles: usize,
    pub clips: Vec<String>,
    pub joints: usize,
}

/// Where every node stands, in its scene.
pub(crate) fn places(model: &Model) -> Vec<Mat4> {
    let mut all = vec![Mat4::IDENTITY; model.nodes.len()];
    let mut child = vec![false; model.nodes.len()];
    model.nodes.iter().flat_map(|n| &n.children).for_each(|c| child[*c] = true);
    let mut open: Vec<(usize, Mat4)> = (0..child.len()).filter(|i| !child[*i]).map(|i| (i, Mat4::IDENTITY)).collect();
    while let Some((i, above)) = open.pop() {
        let node = &model.nodes[i];
        all[i] = above * node.raw_matrix.unwrap_or_else(|| node.transform.matrix());
        open.extend(node.children.iter().map(|c| (*c, all[i])));
    }
    all
}

/// The least and the most of all corners in the scene, a body with bones in the pose it was made in.
pub fn bounds(model: &Model) -> (Vec3, Vec3) {
    let places = places(model);
    let (mut least, mut most) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for part in model.extract_parts().unwrap_or_default() {
        let skin = part.skin_index.and_then(|s| model.skins.get(s));
        let bones: Vec<Mat4> = skin.map_or(Vec::new(), |s| {
            s.joints.iter().enumerate().map(|(i, j)| places[*j] * s.inverse_bind_matrices.get(i).copied().unwrap_or(Mat4::IDENTITY)).collect()
        });
        for (i, p) in part.mesh.positions.iter().enumerate() {
            let p = Vec3::from(*p);
            let at = match (part.mesh.joints.get(i), part.mesh.weights.get(i)) {
                (Some(j), Some(w)) if !bones.is_empty() => (0..4)
                    .filter_map(|k| Some(bones.get(j[k] as usize)?.point(p).xyz() * w[k]))
                    .fold(Vec3::ZERO, |a, b| a + b),
                _ => part.world_transform.point(p).xyz(),
            };
            least = least.min(at);
            most = most.max(at);
        }
    }
    if least.x > most.x { (Vec3::ZERO, Vec3::ZERO) } else { (least, most) }
}

pub fn inside(model: &Model) -> Inside {
    let (least, most) = bounds(model);
    let used = model.meshes.iter().flat_map(|m| &m.primitives);
    Inside {
        size: most - least,
        under: -least.y,
        triangles: used.map(|p| p.mesh.indices.len().max(if p.mesh.indices.is_empty() { p.mesh.positions.len() } else { 0 }) / 3).sum(),
        clips: model.animations.iter().map(|a| a.name.clone()).collect(),
        joints: model.skins.iter().map(|s| s.joints.len()).max().unwrap_or(0),
    }
}

fn number(v: f32) -> JsonValue {
    JsonValue::Number(v as f64)
}

/// The same `.glb` with the size that `fit` asks for, and what is in it.
pub fn fit_glb(bytes: &[u8], fit: Fit) -> Result<(Vec<u8>, Inside)> {
    let broken = || ModelError::new("this .glb is broken");
    let model = load_gltf(bytes, &mut |_| Err(ModelError::new("it needs other files, so only a .glb with everything inside can get a size")))?;
    let (least, most) = bounds(&model);
    let size = most - least;
    let scale = match (fit.high, fit.long) {
        (Some(h), _) => h / size.y.max(1e-6),
        (None, Some(l)) => l / size.x.max(size.z).max(1e-6),
        _ => 1.0,
    };
    let word = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize).ok_or_else(broken);
    let long = word(12)?;
    let text = bytes.get(20..20 + long).and_then(|b| std::str::from_utf8(b).ok()).ok_or_else(broken)?;
    let mut doc = parse_json(text, 64).map_err(|e| ModelError::new(format!("{e}")))?;
    let half = fit.turn.to_radians() * 0.5;
    let (sin, cos) = (aero_math::sin(half), aero_math::cos(half));
    // Its middle comes over its place, and its lowest point down to it.
    let foot = Vec3::new((least.x + most.x) * -0.5, -least.y, (least.z + most.z) * -0.5) * scale;
    let (s, c) = (2.0 * sin * cos, cos * cos - sin * sin);
    let foot = Vec3::new(foot.x * c + foot.z * s, foot.y, foot.z * c - foot.x * s);
    let JsonValue::Object(fields) = &mut doc else { return Err(broken()) };
    let first = fields.iter().find(|f| f.0 == "scene").and_then(|f| f.1.as_usize()).unwrap_or(0);
    let count = fields.iter().find(|f| f.0 == "nodes").and_then(|f| f.1.as_array()).map_or(0, |n| n.len());
    let mut roots = None;
    for (name, value) in fields.iter_mut() {
        let JsonValue::Array(all) = value else { continue };
        if name == "scenes" {
            if let Some(JsonValue::Object(scene)) = all.get_mut(first) {
                if let Some(nodes) = scene.iter_mut().find(|f| f.0 == "nodes") {
                    roots = Some(std::mem::replace(&mut nodes.1, JsonValue::Array(vec![number(count as f32)])));
                }
            }
        }
    }
    let roots = roots.ok_or_else(|| ModelError::new("nothing is in its scene"))?;
    let list = |v: &[f32]| JsonValue::Array(v.iter().map(|v| number(*v)).collect());
    let above = JsonValue::Object(vec![
        ("name".into(), JsonValue::String("fitted".into())),
        ("children".into(), roots),
        ("translation".into(), list(&[foot.x, foot.y, foot.z])),
        ("rotation".into(), list(&[0.0, sin, 0.0, cos])),
        ("scale".into(), list(&[scale; 3])),
    ]);
    if let Some((_, JsonValue::Array(nodes))) = fields.iter_mut().find(|f| f.0 == "nodes") {
        nodes.push(above);
    }
    let mut text = write_json(&doc, false).into_bytes();
    text.resize(text.len().next_multiple_of(4), b' ');
    let rest = bytes.get(20 + long..).ok_or_else(broken)?;
    let mut out = Vec::with_capacity(20 + text.len() + rest.len());
    out.extend_from_slice(&bytes[..8]);
    out.extend_from_slice(&((20 + text.len() + rest.len()) as u32).to_le_bytes());
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(&bytes[16..20]);
    out.extend_from_slice(&text);
    out.extend_from_slice(rest);
    let made = load_gltf(&out, &mut |_| Err(broken()))?;
    Ok((out, inside(&made)))
}
