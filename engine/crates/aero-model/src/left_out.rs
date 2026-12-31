//! What a glTF file holds and the engine doesn't take over. Nobody looks for a fault in a file that loads without a word.
use crate::gltf::document;
use crate::types::{ModelError, Result};
use aero_codec::{parse_json, JsonValue};
use std::collections::{BTreeMap, BTreeSet};

/// Extensions that the reader knows, also those that it only reads and `left_out` then tells about.
const KNOWN: [&str; 15] = [
    "EXT_mesh_gpu_instancing", "EXT_meshopt_compression", "KHR_lights_punctual", "KHR_materials_clearcoat",
    "KHR_materials_diffuse_transmission", "KHR_materials_emissive_strength", "KHR_materials_ior", "KHR_materials_sheen",
    "KHR_materials_specular", "KHR_materials_transmission", "KHR_materials_unlit", "KHR_materials_volume",
    "KHR_mesh_quantization", "KHR_texture_transform", "KHR_xmp_json_ld",
];
/// What Blender's settings call the ones that people meet.
const ADVICE: [(&str, &str); 3] = [
    ("KHR_draco_mesh_compression", "in Blender's export switch Compression off"),
    ("EXT_texture_webp", "in Blender's export choose Automatic or JPEG under Images"),
    ("KHR_texture_basisu", "save its pictures as PNG or JPEG"),
];

fn list<'a>(v: &'a JsonValue, key: &str) -> &'a [JsonValue] {
    v.get(key).and_then(JsonValue::as_array).unwrap_or(&[])
}

fn extension<'a>(v: &'a JsonValue, name: &str) -> Option<&'a JsonValue> {
    v.get("extensions")?.get(name)
}

/// A file that says that it can't be read without something is wrong without it.
pub(crate) fn check_required(root: &JsonValue) -> Result<()> {
    for name in list(root, "extensionsRequired").iter().filter_map(JsonValue::as_str).filter(|n| !KNOWN.contains(n)) {
        let what = ADVICE.iter().find(|a| a.0 == name).map_or("export it without that", |a| a.1);
        return Err(ModelError::new(format!("it needs {name}, which Aero doesn't read: {what}")));
    }
    Ok(())
}

/// One line for each kind of thing, with what to do about it. Nothing for files of other kinds.
pub fn left_out(bytes: &[u8]) -> Vec<String> {
    document(bytes).ok().and_then(|(text, _)| parse_json(text, 64).ok()).map_or(Vec::new(), |root| of(&root))
}

fn of(root: &JsonValue) -> Vec<String> {
    let mut out = Vec::new();
    let name = |v: &JsonValue| v.get("name").and_then(JsonValue::as_str).unwrap_or("unnamed").to_string();
    let some = |names: &BTreeSet<String>| {
        let shown = names.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
        if names.len() > 3 { format!("{shown} and {} more", names.len() - 3) } else { shown }
    };
    let mut say = |names: &BTreeSet<String>, what: &str| {
        if !names.is_empty() {
            out.push(format!("{what} ({})", some(names)));
        }
    };
    let primitives = || list(root, "meshes").iter().flat_map(|m| list(m, "primitives").iter().map(move |p| (m, p)));
    let having = |key: &str| -> BTreeSet<String> { primitives().filter(|(_, p)| p.get("attributes").is_some_and(|a| a.get(key).is_some())).map(|(m, _)| name(m)).collect() };

    // Pictures: on another UV map, or shifted and scaled.
    let (mut second, mut moved, mut finer): (BTreeSet<String>, BTreeSet<String>, BTreeMap<&str, BTreeSet<String>>) = Default::default();
    for m in list(root, "materials") {
        let base = m.get("pbrMetallicRoughness");
        let own = ["normalTexture", "occlusionTexture", "emissiveTexture"].iter().filter_map(|k| m.get(k));
        for t in own.chain(["baseColorTexture", "metallicRoughnessTexture"].iter().filter_map(|k| base?.get(k))) {
            let change = extension(t, "KHR_texture_transform");
            let map = change.and_then(|c| c.get("texCoord")).or(t.get("texCoord")).and_then(JsonValue::as_usize);
            if map.unwrap_or(0) > 0 {
                second.insert(name(m));
            }
            let is = |key: &str, plain: f64| {
                change.and_then(|c| c.get(key)).is_some_and(|v| match v.as_array() {
                    Some(all) => all.iter().any(|v| v.as_f64() != Some(plain)),
                    None => v.as_f64() != Some(plain),
                })
            };
            if is("offset", 0.0) || is("scale", 1.0) || is("rotation", 0.0) {
                moved.insert(name(m));
            }
        }
        // Blender writes these for every material, with the values that change nothing.
        let number = |of: &str, key: &str| extension(m, of).and_then(|e| e.get(key)).and_then(JsonValue::as_f64);
        if number("KHR_materials_ior", "ior").is_some_and(|v| (v - 1.5).abs() > 0.02) {
            finer.entry("ior").or_default().insert(name(m));
        }
        let is_tinted = extension(m, "KHR_materials_specular").and_then(|e| e.get("specularColorFactor")).and_then(JsonValue::as_array).is_some_and(|c| c.iter().any(|v| v.as_f64() != Some(1.0)));
        if is_tinted || number("KHR_materials_specular", "specularFactor").is_some_and(|v| (v - 1.0).abs() > 0.02) {
            finer.entry("specular").or_default().insert(name(m));
        }
        if number("KHR_materials_volume", "thicknessFactor").is_some_and(|v| v > 0.0) {
            finer.entry("volume").or_default().insert(name(m));
        }
    }
    say(&second, "pictures on a second UV map lie on the first one: bake them there");
    say(&moved, "offset, scale and rotation of pictures: put them into the UV map itself");
    for (what, who) in &finer {
        say(who, &format!("{what} of materials"));
    }
    let nodes = list(root, "nodes");
    let with = |test: &dyn Fn(&JsonValue) -> bool| -> BTreeSet<String> { nodes.iter().filter(|n| test(n)).map(&name).collect() };
    say(&with(&|n| extension(n, "EXT_mesh_gpu_instancing").is_some()), "copies on points: make them real before the export");
    say(&with(&|n| extension(n, "KHR_lights_punctual").is_some()), "lights: add them in the scene, as entities with light");
    say(&with(&|n| n.get("camera").is_some()), "cameras: add them in the scene, as entities with camera");
    say(&having("JOINTS_1"), "bones beyond four at a vertex: limit the total to 4 in weight paint");
    let keys = primitives().filter(|(m, p)| !list(p, "targets").is_empty() && m.get("extras").is_some_and(|e| e.get("targetNames").is_some()));
    say(&keys.map(|(m, _)| name(m)).collect(), "names of shape keys: they are known by number");
    let is_told = |v: &JsonValue| v.get("extras").and_then(JsonValue::as_object).is_some_and(|all| all.iter().any(|(k, _)| k != "targetNames"));
    let owners = nodes.iter().chain(list(root, "meshes")).chain(list(root, "materials"));
    say(&owners.filter(|v| is_told(v)).map(&name).collect(), "custom properties");
    out
}
