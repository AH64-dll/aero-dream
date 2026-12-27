//! Gives bones and a few movements to a model that came without: a bird with spread wings, a fish, an animal that sits
//! or stands upright. It looks along -Z, as `fit_glb` leaves it.
//!
//! The bones stand at measured places, and every corner follows those next to it, so nobody has to paint weights.
use crate::fit::{bounds, inside, places, Inside};
use crate::load_gltf;
use crate::types::{Model, ModelError, Result};
use aero_codec::{parse_json, write_json, JsonValue};
use aero_math::{sin, Mat4, Quat, Vec3};

const TURN: f32 = std::f32::consts::TAU;
/// Pictures a second of what gets written down. Between them it goes straight.
const RATE: f32 = 20.0;

pub const KINDS: [&str; 3] = ["bird", "fish", "sitter"];

struct Bone {
    name: &'static str,
    above: usize,
    at: Vec3,
}

/// One movement: its name, how long it takes, and how a bone is turned (pitch, yaw, roll) and shifted at a time 0..1.
type Move = (&'static str, f32, fn(usize, f32) -> (Vec3, Vec3));

struct Plan {
    bones: Vec<Bone>,
    /// The two bones a corner follows, and how much the second one.
    follows: Box<dyn Fn(Vec3) -> (usize, usize, f32)>,
    moves: Vec<Move>,
}

fn soft(from: f32, to: f32, v: f32) -> f32 {
    let t = ((v - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn wave(t: f32) -> f32 {
    sin(t * TURN)
}

/// 0..1 that rests at both ends and changes quickly between: how animals look around.
fn hold(t: f32, from: f32, to: f32) -> f32 {
    soft(from, from + 0.04, t) - soft(to, to + 0.05, t)
}

/// Wings to both sides, three bones each.
fn bird(least: Vec3, most: Vec3, corners: &[Vec3]) -> Plan {
    let middle = (least + most) * 0.5;
    let half = (most.x - least.x) * 0.5;
    // How high and how far back the wing is where a bone begins.
    let slice = |x: f32| near(corners, middle, |p| (p.x - x).abs() < half * 0.04);
    let mut bones = vec![Bone { name: "body", above: 0, at: middle }];
    for (side, names) in [(-1.0, ["wing_l_1", "wing_l_2", "wing_l_3"]), (1.0, ["wing_r_1", "wing_r_2", "wing_r_3"])] {
        for (i, name) in names.into_iter().enumerate() {
            let x = middle.x + side * half * [0.12, 0.4, 0.7][i];
            let above = if i == 0 { 0 } else { bones.len() - 1 };
            bones.push(Bone { name, above, at: Vec3::new(x, slice(x).y, slice(x).z) });
        }
    }
    fn flap(bone: usize, t: f32) -> (Vec3, Vec3) {
        if bone == 0 {
            return (Vec3::ZERO, Vec3::new(0.0, -0.06 * wave(t + 0.02), 0.0));
        }
        let (side, i) = (if bone < 4 { -1.0 } else { 1.0 }, (bone - 1) % 3);
        // The outer wing comes later, folds on its way up and is stretched on its way down.
        let up = [0.62, 0.42, 0.34][i] * wave(t - [0.0, 0.1, 0.18][i]) + [0.1, -0.1, -0.08][i];
        let back = [0.0, 0.18, 0.25][i] * (0.5 + 0.5 * wave(t + 0.2));
        (Vec3::new(-0.16 * wave(t + 0.25) * (i == 0) as u32 as f32, -side * back, side * up), Vec3::ZERO)
    }
    fn glide(bone: usize, t: f32) -> (Vec3, Vec3) {
        if bone == 0 {
            return (Vec3::new(0.0, 0.0, 0.07 * wave(t)), Vec3::new(0.0, 0.01 * wave(t * 2.0), 0.0));
        }
        let (side, i) = (if bone < 4 { -1.0 } else { 1.0 }, (bone - 1) % 3);
        (Vec3::new(0.0, 0.0, side * ([0.05, 0.0, 0.03][i] + 0.035 * wave(t * 3.0 - i as f32 * 0.1))), Vec3::ZERO)
    }
    Plan {
        bones,
        follows: Box::new(move |p| {
            let u = (p.x - middle.x) / half;
            let first = if u < 0.0 { 1 } else { 4 };
            let u = u.abs();
            match u {
                _ if u < 0.26 => (0, first, soft(0.05, 0.19, u)),
                _ if u < 0.55 => (first, first + 1, soft(0.32, 0.48, u)),
                _ => (first + 1, first + 2, soft(0.62, 0.78, u)),
            }
        }),
        moves: vec![("flap", 0.7, flap), ("glide", 6.0, glide)],
    }
}

/// Six bones from its head to its tail.
fn fish(least: Vec3, most: Vec3) -> Plan {
    let middle = (least + most) * 0.5;
    let long = most.z - least.z;
    let names = ["head", "chest", "belly", "back", "tail", "fin"];
    let step = long / names.len() as f32;
    let bones = names.into_iter().enumerate().map(|(i, name)| Bone { name, above: i.saturating_sub(1), at: Vec3::new(middle.x, middle.y, least.z + step * (i as f32 + 0.15)) });
    fn swim(bone: usize, t: f32) -> (Vec3, Vec3) {
        let far = bone as f32 / 5.0;
        (Vec3::new(0.0, (0.06 + 0.4 * far * far) * wave(t - far * 0.55), 0.0), Vec3::ZERO)
    }
    fn dart(bone: usize, t: f32) -> (Vec3, Vec3) {
        let (turn, shift) = swim(bone, t);
        (turn * 1.7, shift)
    }
    Plan {
        bones: bones.collect(),
        follows: Box::new(move |p| {
            let u = (p.z - least.z) / step - 0.15;
            let i = (u.max(0.0) as usize).min(5);
            let next = (i + 1).min(5);
            (i, next, soft(0.5, 1.0, u - i as f32) * (next != i) as u32 as f32)
        }),
        moves: vec![("swim", 0.9, swim), ("dart", 0.28, dart)],
    }
}

/// Feet that stay, a chest that breathes, a head that looks around, and a tail behind.
fn sitter(least: Vec3, most: Vec3, corners: &[Vec3]) -> Plan {
    let middle = (least + most) * 0.5;
    let (high, deep) = (most.y - least.y, most.z - least.z);
    let behind = least.z + deep * 0.62;
    let slice = |y: f32| near(corners, middle, |p| (p.y - y).abs() < high * 0.04 && p.z < behind);
    let place = |part: f32| Vec3::new(middle.x, least.y + high * part, slice(least.y + high * part).z);
    let bones = vec![
        Bone { name: "feet", above: 0, at: place(0.05) },
        Bone { name: "chest", above: 0, at: place(0.3) },
        Bone { name: "head", above: 1, at: place(0.68) },
        Bone { name: "tail", above: 0, at: Vec3::new(middle.x, least.y + high * 0.15, behind) },
        Bone { name: "tail_tip", above: 3, at: Vec3::new(middle.x, least.y + high * 0.55, least.z + deep * 0.8) },
    ];
    fn still(bone: usize, t: f32, breaths: f32) -> Vec3 {
        let breath = wave(t * breaths);
        match bone {
            1 => Vec3::new(0.02 * breath, 0.0, 0.0),
            2 => Vec3::new(-0.015 * breath, 0.0, 0.0),
            3 => Vec3::new(0.03 * wave(t * 2.0), 0.0, 0.05 * wave(t)),
            4 => Vec3::new(0.06 * wave(t * 2.0 - 0.15) + 0.2 * hold(t, 0.55, 0.6) * wave(t * 12.0), 0.0, 0.08 * wave(t - 0.1)),
            _ => Vec3::ZERO,
        }
    }
    fn idle(bone: usize, t: f32) -> (Vec3, Vec3) {
        let look = if bone == 2 { Vec3::new(0.05 * hold(t, 0.3, 0.6), 0.25 * hold(t, 0.3, 0.6) - 0.2 * hold(t, 0.72, 0.9), 0.0) } else { Vec3::ZERO };
        (still(bone, t, 5.0) + look, Vec3::ZERO)
    }
    fn look(bone: usize, t: f32) -> (Vec3, Vec3) {
        let yaw = 0.75 * hold(t, 0.08, 0.3) - 0.8 * hold(t, 0.42, 0.68) + 0.3 * hold(t, 0.78, 0.92);
        let turn = match bone {
            1 => Vec3::new(0.0, yaw * 0.25, 0.0),
            2 => Vec3::new(-0.12 * hold(t, 0.42, 0.68), yaw, 0.1 * yaw),
            _ => Vec3::ZERO,
        };
        (still(bone, t, 5.0) + turn, Vec3::ZERO)
    }
    fn eat(bone: usize, t: f32) -> (Vec3, Vec3) {
        // Three times it nibbles, and looks up between.
        let busy = hold(t, 0.03, 0.28) + hold(t, 0.38, 0.62) + hold(t, 0.7, 0.93);
        let turn = match bone {
            1 => Vec3::new(-0.06 * busy, 0.0, 0.0),
            2 => Vec3::new(-(0.14 + 0.045 * wave(t * 28.0)) * busy, 0.22 * hold(t, 0.31, 0.36), 0.03 * wave(t * 14.0) * busy),
            _ => Vec3::ZERO,
        };
        (still(bone, t, 4.0) + turn, Vec3::ZERO)
    }
    Plan {
        bones,
        follows: Box::new(move |p| {
            let (u, z) = ((p.y - least.y) / high, (p.z - least.z) / deep);
            let tail = soft(0.54, 0.7, z);
            if tail > 0.5 {
                let far = soft(0.4, 0.7, u.max((z - 0.62) * 2.0));
                return if far > 0.0 { (3, 4, far) } else { (0, 3, (tail - 0.5) * 2.0) };
            }
            if u < 0.5 { (0, 1, soft(0.1, 0.45, u)) } else { (1, 2, soft(0.58, 0.76, u)) }
        }),
        moves: vec![("idle", 6.0, idle), ("look", 6.0, look), ("eat", 5.0, eat)],
    }
}

fn moved(mut place: Mat4, by: Vec3) -> Mat4 {
    place.w = place.w + aero_math::Vec4::new(by.x, by.y, by.z, 0.0);
    place
}

/// The middle of the corners that somebody picks.
fn near(corners: &[Vec3], otherwise: Vec3, is_near: impl Fn(&Vec3) -> bool) -> Vec3 {
    let (sum, count) = corners.iter().filter(|p| is_near(p)).fold((Vec3::ZERO, 0.0), |a, p| (a.0 + *p, a.1 + 1.0));
    if count > 0.0 { sum / count } else { otherwise }
}

fn number(v: usize) -> JsonValue {
    JsonValue::Number(v as f64)
}

fn numbers(v: &[f32]) -> JsonValue {
    JsonValue::Array(v.iter().map(|v| JsonValue::Number(*v as f64)).collect())
}

fn object(fields: Vec<(&str, JsonValue)>) -> JsonValue {
    JsonValue::Object(fields.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn text(t: &str) -> JsonValue {
    JsonValue::String(t.into())
}

/// A field of an object, made if it isn't there.
fn field<'a>(of: &'a mut JsonValue, name: &str, new: JsonValue) -> Result<&'a mut JsonValue> {
    let JsonValue::Object(fields) = of else { return Err(ModelError::new("this .glb is broken")) };
    let at = fields.iter().position(|f| f.0 == name).unwrap_or_else(|| {
        fields.push((name.into(), new));
        fields.len() - 1
    });
    Ok(&mut fields[at].1)
}

fn list<'a>(of: &'a mut JsonValue, name: &str) -> Result<&'a mut Vec<JsonValue>> {
    match field(of, name, JsonValue::Array(Vec::new()))? {
        JsonValue::Array(all) => Ok(all),
        _ => Err(ModelError::new("this .glb is broken")),
    }
}

/// The file while it grows.
struct Grown {
    doc: JsonValue,
    data: Vec<u8>,
}

impl Grown {
    /// Numbers for the file. Says under which number they are found.
    fn add(&mut self, bytes: &[u8], count: usize, component: usize, kind: &str, ends: Option<(f32, f32)>) -> Result<usize> {
        self.data.resize(self.data.len().next_multiple_of(4), 0);
        let views = list(&mut self.doc, "bufferViews")?;
        let view = views.len();
        views.push(object(vec![("buffer", number(0)), ("byteOffset", number(self.data.len())), ("byteLength", number(bytes.len()))]));
        self.data.extend_from_slice(bytes);
        let mut about = vec![("bufferView", number(view)), ("componentType", number(component)), ("count", number(count)), ("type", text(kind))];
        if let Some((least, most)) = ends {
            about.push(("min", numbers(&[least])));
            about.push(("max", numbers(&[most])));
        }
        let all = list(&mut self.doc, "accessors")?;
        all.push(object(about));
        Ok(all.len() - 1)
    }

    fn floats(&mut self, values: &[f32], wide: usize, kind: &str, ends: Option<(f32, f32)>) -> Result<usize> {
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        self.add(&bytes, values.len() / wide, 5126, kind, ends)
    }
}

/// The same `.glb` with bones and movements for that kind of animal.
pub fn give_bones(bytes: &[u8], kind: &str) -> Result<(Vec<u8>, Inside)> {
    let broken = || ModelError::new("this .glb is broken");
    let model: Model = load_gltf(bytes, &mut |_| Err(ModelError::new("only a .glb with everything inside can get bones")))?;
    if !model.skins.is_empty() {
        return Err(ModelError::new("it has bones already"));
    }
    let stands = places(&model);
    let parts = model.extract_parts()?;
    let corners: Vec<Vec3> = parts.iter().flat_map(|p| p.mesh.positions.iter().map(|v| p.world_transform.point(Vec3::from(*v)).xyz())).collect();
    let (least, most) = bounds(&model);
    let plan = match kind {
        "bird" => bird(least, most, &corners),
        "fish" => fish(least, most),
        "sitter" => sitter(least, most, &corners),
        _ => return Err(ModelError::new(format!("no bones for '{kind}'. There are {}", KINDS.join(", ")))),
    };
    let word = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let long = word(12).ok_or_else(broken)?;
    let written = bytes.get(20..20 + long).and_then(|b| std::str::from_utf8(b).ok()).ok_or_else(broken)?;
    let start = 28 + long;
    let data = word(20 + long).and_then(|l| bytes.get(start..start + l)).ok_or_else(broken)?;
    let mut file = Grown { doc: parse_json(written, 64).map_err(|e| ModelError::new(format!("{e}")))?, data: data.to_vec() };

    // The bones stand beside everything else, straight, so that a turn means the same for each.
    let first = list(&mut file.doc, "nodes")?.len();
    for (i, bone) in plan.bones.iter().enumerate() {
        let at = if i == 0 { bone.at } else { bone.at - plan.bones[bone.above].at };
        let below: Vec<JsonValue> = (1..plan.bones.len()).filter(|b| plan.bones[*b].above == i).map(|b| number(first + b)).collect();
        let mut node = vec![("name", text(bone.name)), ("translation", numbers(&[at.x, at.y, at.z]))];
        if !below.is_empty() {
            node.push(("children", JsonValue::Array(below)));
        }
        list(&mut file.doc, "nodes")?.push(object(node));
    }
    let scene = model.default_scene.unwrap_or(0);
    list(list(&mut file.doc, "scenes")?.get_mut(scene).ok_or_else(broken)?, "nodes")?.push(number(first));

    let mut done = vec![false; model.meshes.len()];
    for part in &parts {
        // Every place of a mesh has its own way from the mesh to the bones.
        if part.primitive_index == 0 {
            let ways: Vec<f32> = plan.bones.iter().flat_map(|b| moved(stands[part.node_index], b.at * -1.0).to_array()).collect();
            let ways = file.floats(&ways, 16, "MAT4", None)?;
            let skins = list(&mut file.doc, "skins")?;
            let joints = (0..plan.bones.len()).map(|b| number(first + b)).collect();
            skins.push(object(vec![("inverseBindMatrices", number(ways)), ("joints", JsonValue::Array(joints)), ("skeleton", number(first))]));
            let skin = number(skins.len() - 1);
            let node = list(&mut file.doc, "nodes")?.get_mut(part.node_index).ok_or_else(broken)?;
            *field(node, "skin", JsonValue::Null)? = skin;
        }
        if done[part.mesh_index] {
            continue;
        }
        done[part.mesh_index] = part.primitive_index + 1 == model.meshes[part.mesh_index].primitives.len();
        let (mut joints, mut weights) = (Vec::new(), Vec::new());
        for p in &part.mesh.positions {
            let (a, b, much) = (plan.follows)(part.world_transform.point(Vec3::from(*p)).xyz());
            joints.extend_from_slice(&[a as u8, b as u8, 0, 0]);
            weights.extend_from_slice(&[1.0 - much, much, 0.0, 0.0]);
        }
        let joints = number(file.add(&joints, part.mesh.positions.len(), 5121, "VEC4", None)?);
        let weights = number(file.floats(&weights, 4, "VEC4", None)?);
        let mesh = list(&mut file.doc, "meshes")?.get_mut(part.mesh_index).ok_or_else(broken)?;
        let piece = list(mesh, "primitives")?.get_mut(part.primitive_index).ok_or_else(broken)?;
        let with = field(piece, "attributes", JsonValue::Null)?;
        *field(with, "JOINTS_0", JsonValue::Null)? = joints;
        *field(with, "WEIGHTS_0", JsonValue::Null)? = weights;
    }

    let size = (most - least).max_element();
    for (name, seconds, how) in &plan.moves {
        let count = (seconds * RATE).ceil().max(12.0) as usize;
        let times: Vec<f32> = (0..=count).map(|i| seconds * i as f32 / count as f32).collect();
        let times = file.floats(&times, 1, "SCALAR", Some((0.0, *seconds)))?;
        let (mut samplers, mut channels) = (Vec::new(), Vec::new());
        for (b, bone) in plan.bones.iter().enumerate() {
            let (mut turns, mut shifts) = (Vec::new(), Vec::new());
            for i in 0..=count {
                let (turn, shift) = how(b, i as f32 / count as f32);
                let q = Quat::from_axis_angle(Vec3::Y, turn.y) * Quat::from_axis_angle(Vec3::X, turn.x) * Quat::from_axis_angle(Vec3::Z, turn.z);
                turns.extend_from_slice(&[q.x, q.y, q.z, q.w]);
                let at = bone.at + shift * size;
                shifts.extend_from_slice(&[at.x, at.y, at.z]);
            }
            let mut add = |file: &mut Grown, values: &[f32], wide: usize, kind: &str, path: &str| -> Result<()> {
                let out = file.floats(values, wide, kind, None)?;
                channels.push(object(vec![("sampler", number(samplers.len())), ("target", object(vec![("node", number(first + b)), ("path", text(path))]))]));
                samplers.push(object(vec![("input", number(times)), ("output", number(out)), ("interpolation", text("LINEAR"))]));
                Ok(())
            };
            add(&mut file, &turns, 4, "VEC4", "rotation")?;
            if b == 0 {
                add(&mut file, &shifts, 3, "VEC3", "translation")?;
            }
        }
        list(&mut file.doc, "animations")?.push(object(vec![("name", text(name)), ("samplers", JsonValue::Array(samplers)), ("channels", JsonValue::Array(channels))]));
    }

    file.data.resize(file.data.len().next_multiple_of(4), 0);
    let buffer = list(&mut file.doc, "buffers")?.get_mut(0).ok_or_else(broken)?;
    *field(buffer, "byteLength", JsonValue::Null)? = number(file.data.len());
    let mut written = write_json(&file.doc, false).into_bytes();
    written.resize(written.len().next_multiple_of(4), b' ');
    let mut out = Vec::with_capacity(28 + written.len() + file.data.len());
    out.extend_from_slice(&bytes[..8]);
    out.extend_from_slice(&((28 + written.len() + file.data.len()) as u32).to_le_bytes());
    out.extend_from_slice(&(written.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&written);
    out.extend_from_slice(&(file.data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&file.data);
    let made = load_gltf(&out, &mut |_| Err(broken()))?;
    Ok((out, inside(&made)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fit::{fit_glb, Fit};

    /// A box of many corners, two wide, one high, as a `.glb`.
    fn block() -> Vec<u8> {
        let mut file = Grown { doc: object(vec![]), data: Vec::new() };
        let mut corners = Vec::new();
        for i in 0..200 {
            let k = i as f32 / 199.0;
            corners.extend_from_slice(&[k * 2.0, (i % 5) as f32 * 0.25, (i % 7) as f32 * 0.1]);
        }
        let index: Vec<u8> = (0..198u16).flat_map(|i| [i, i + 1, i + 2]).flat_map(|i| i.to_le_bytes()).collect();
        let at = file.floats(&corners, 3, "VEC3", None).unwrap();
        let index = file.add(&index, 594, 5123, "SCALAR", None).unwrap();
        let piece = object(vec![("attributes", object(vec![("POSITION", number(at))])), ("indices", number(index))]);
        list(&mut file.doc, "meshes").unwrap().push(object(vec![("primitives", JsonValue::Array(vec![piece]))]));
        list(&mut file.doc, "nodes").unwrap().push(object(vec![("mesh", number(0))]));
        list(&mut file.doc, "scenes").unwrap().push(object(vec![("nodes", JsonValue::Array(vec![number(0)]))]));
        list(&mut file.doc, "buffers").unwrap().push(object(vec![("byteLength", number(file.data.len()))]));
        field(&mut file.doc, "asset", object(vec![("version", text("2.0"))])).unwrap();
        file.data.resize(file.data.len().next_multiple_of(4), 0);
        let mut words = write_json(&file.doc, false).into_bytes();
        words.resize(words.len().next_multiple_of(4), b' ');
        let mut out = b"glTF\x02\0\0\0".to_vec();
        out.extend(((28 + words.len() + file.data.len()) as u32).to_le_bytes());
        out.extend((words.len() as u32).to_le_bytes());
        out.extend(b"JSON");
        out.extend(words);
        out.extend((file.data.len() as u32).to_le_bytes());
        out.extend(b"BIN\0");
        out.extend(file.data);
        out
    }

    #[test]
    fn gets_a_size_and_bones() {
        let (sized, what) = fit_glb(&block(), Fit { high: Some(3.0), turn: 90.0, ..Default::default() }).unwrap();
        assert!((what.size - Vec3::new(1.8, 3.0, 6.0)).length() < 1e-3 && what.under.abs() < 1e-4, "{what:?}");
        for kind in KINDS {
            let (made, now) = give_bones(&sized, kind).unwrap();
            assert!(now.clips.len() >= 2 && now.joints >= 5 && (now.size - what.size).length() < 1e-3, "{kind}: {now:?}");
            let model = load_gltf(&made, &mut |_| Err(ModelError::new("none"))).unwrap();
            let sums = model.meshes[0].primitives[0].mesh.weights.iter().all(|w| (w.x + w.y + w.z + w.w - 1.0).abs() < 1e-5);
            assert!(sums && give_bones(&made, kind).is_err());
        }
        assert!(give_bones(&sized, "snail").is_err() && fit_glb(&sized[..60], Fit::default()).is_err());
    }
}
