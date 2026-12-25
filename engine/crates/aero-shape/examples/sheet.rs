//! Renders all 60 procedural `aero-shape` examples into a contact sheet PNG via `aero-render`.
//! Run: `cargo run --offline --release --example sheet -p aero-shape [software]`
use aero_codec::{encode_png, PngColor};
use aero_gpu::{Gpu, Options, Prefer};
use aero_math::{Quat, Vec3};
use aero_render::{Picture, Renderer, Scene, Shape};
use aero_script::components::{engine_schemas, Camera, Light, Material, Model, Place, Sky};
use aero_script::Component;
use aero_shape::{example_shapes, ShapeMesh};
use aero_world::{Value, World};
use std::path::Path;

fn to_render_shape(m: &ShapeMesh) -> Shape {
    let mut triangles = Vec::with_capacity(m.tri_count());
    for t in 0..m.tri_count() {
        triangles.push([m.indices[t * 3], m.indices[t * 3 + 1], m.indices[t * 3 + 2]]);
    }
    Shape {
        positions: m.positions.clone(),
        normals: m.normals.clone(),
        uvs: m.uvs.clone(),
        triangles,
    }
}

fn mat_style(name: &str) -> (Vec3, f32, f32) {
    match name {
        "wood" => (Vec3::new(0.55, 0.34, 0.17), 0.0, 0.65),
        "wood_dark" => (Vec3::new(0.28, 0.16, 0.08), 0.0, 0.72),
        "bark" => (Vec3::new(0.32, 0.21, 0.12), 0.0, 0.85),
        "stone" => (Vec3::new(0.58, 0.58, 0.55), 0.0, 0.80),
        "brick" => (Vec3::new(0.58, 0.24, 0.18), 0.0, 0.82),
        "roof" => (Vec3::new(0.48, 0.19, 0.14), 0.0, 0.75),
        "clay" => (Vec3::new(0.68, 0.38, 0.24), 0.0, 0.72),
        "plaster" => (Vec3::new(0.86, 0.82, 0.74), 0.0, 0.85),
        "cloth" => (Vec3::new(0.66, 0.62, 0.54), 0.0, 0.90),
        "leather" => (Vec3::new(0.35, 0.19, 0.10), 0.0, 0.60),
        "leaf" => (Vec3::new(0.18, 0.45, 0.16), 0.0, 0.78),
        "iron" => (Vec3::new(0.26, 0.27, 0.29), 0.85, 0.42),
        "steel" => (Vec3::new(0.75, 0.77, 0.80), 0.95, 0.28),
        "brass" => (Vec3::new(0.86, 0.66, 0.26), 0.92, 0.30),
        "glass_warm" => (Vec3::new(0.96, 0.78, 0.34), 0.0, 0.15),
        "glass_green" => (Vec3::new(0.22, 0.62, 0.36), 0.0, 0.12),
        "red_paint" => (Vec3::new(0.74, 0.14, 0.12), 0.1, 0.38),
        _ => (Vec3::new(0.65, 0.65, 0.68), 0.0, 0.60),
    }
}

fn add_mat(w: &mut World, name: &str) {
    let (color, metal, rough) = mat_style(name);
    let e = w.spawn(Some(name));
    w.add(e, w.table_number(Material::NAME).unwrap()).unwrap();
    w.set(e, Material::NAME, "color", &Value::Vec3(color)).unwrap();
    w.set(e, Material::NAME, "metal", &Value::F32(metal)).unwrap();
    w.set(e, Material::NAME, "roughness", &Value::F32(rough)).unwrap();
}

fn main() -> Result<(), String> {
    let use_sw = std::env::args().any(|a| a == "software");
    let prefer = if use_sw { Prefer::Software } else { Prefer::Fast };
    let mut gpu = Gpu::new(&Options { prefer, validate: false, ..Default::default() })?;
    let mut renderer = Renderer::new(&mut gpu, Path::new("shaders"))?;

    let mut w = World::new();
    for s in engine_schemas() { w.define(s)?; }

    let mat_names = [
        "wood", "wood_dark", "bark", "stone", "brick", "roof", "clay", "plaster", "cloth",
        "leather", "leaf", "iron", "steel", "brass", "glass_warm", "glass_green", "red_paint",
    ];
    for mn in mat_names { add_mat(&mut w, mn); }

    let sky = w.spawn(Some("sky"));
    w.add(sky, w.table_number(Sky::NAME).unwrap())?;
    w.set(sky, Sky::NAME, "hour", &Value::F32(14.5))?;
    w.set(sky, Sky::NAME, "clouds", &Value::F32(0.25))?;

    // Neutral studio backdrop wall behind the 10 x 6 showcase grid.
    let wall = w.spawn(Some("wall"));
    w.add(wall, w.table_number(Place::NAME).unwrap())?;
    w.add(wall, w.table_number(Model::NAME).unwrap())?;
    w.set(wall, Place::NAME, "position", &Value::Vec3(Vec3::new(0.0, 0.0, -5.5)))?;
    w.set(wall, Place::NAME, "scale", &Value::Vec3(Vec3::new(36.0, 22.0, 0.2)))?;
    let box_t = w.texts.put("box");
    let pl_t = w.texts.put("plaster");
    w.set(wall, Model::NAME, "shape", &Value::Text(box_t))?;
    w.set(wall, Model::NAME, "material", &Value::Text(pl_t))?;

    let shapes = example_shapes();
    let cols = 10usize;
    let rows = 6usize;
    let dx = 1.95f32;
    let dy = 1.85f32;
    let mut cmd = gpu.begin()?;
    for (idx, (name, ns)) in shapes.iter().enumerate() {
        let rshape = to_render_shape(&ns.mesh);
        renderer.add_shape(&mut cmd, name, &rshape)?;
        let c = idx % cols;
        let r = idx / cols;
        let x = (c as f32 - (cols - 1) as f32 * 0.5) * dx;
        let y = ((rows - 1) as f32 * 0.5 - r as f32) * dy;
        let e = w.spawn(Some(name));
        w.add(e, w.table_number(Place::NAME).unwrap())?;
        w.add(e, w.table_number(Model::NAME).unwrap())?;
        w.set(e, Place::NAME, "position", &Value::Vec3(Vec3::new(x, y, 0.0)))?;
        let rot = Quat::from_euler(0.45, -0.22, 0.0);
        w.set(e, Place::NAME, "rotation", &Value::Quat(rot))?;
        let st = w.texts.put(name);
        let mat_name = ns.parts.first().map_or("stone", |p| p.material.as_str());
        let mt = w.texts.put(mat_name);
        w.set(e, Model::NAME, "shape", &Value::Text(st))?;
        w.set(e, Model::NAME, "material", &Value::Text(mt))?;
    }
    cmd.submit()?;

    let key = w.spawn(Some("key"));
    w.add(key, w.table_number(Place::NAME).unwrap())?;
    w.add(key, w.table_number(Light::NAME).unwrap())?;
    w.set(key, Place::NAME, "position", &Value::Vec3(Vec3::new(7.0, 6.0, 12.0)))?;
    w.set(key, Light::NAME, "power", &Value::F32(1800.0))?;
    w.set(key, Light::NAME, "reach", &Value::F32(45.0))?;

    let fill = w.spawn(Some("fill"));
    w.add(fill, w.table_number(Place::NAME).unwrap())?;
    w.add(fill, w.table_number(Light::NAME).unwrap())?;
    w.set(fill, Place::NAME, "position", &Value::Vec3(Vec3::new(-9.0, -3.0, 10.0)))?;
    w.set(fill, Light::NAME, "power", &Value::F32(600.0))?;
    w.set(fill, Light::NAME, "color", &Value::Vec3(Vec3::new(0.75, 0.85, 1.0)))?;
    w.set(fill, Light::NAME, "reach", &Value::F32(45.0))?;

    let eye = w.spawn(Some("eye"));
    w.add(eye, w.table_number(Place::NAME).unwrap())?;
    w.add(eye, w.table_number(Camera::NAME).unwrap())?;
    w.set(eye, Place::NAME, "position", &Value::Vec3(Vec3::new(0.0, 0.0, 19.5)))?;
    w.set(eye, Camera::NAME, "angle", &Value::F32(0.62))?;

    let mut scene = Scene::new();
    scene.update(&w, 1.0 / 60.0);
    let pic = Picture::take(&mut gpu, &mut renderer, &scene, &scene.eye(None, 1.0), [1600, 960])?;
    std::fs::create_dir_all("target").map_err(|e| e.to_string())?;
    let png = encode_png(pic.width, pic.height, PngColor::Rgba, &pic.pixels).map_err(|e| e.to_string())?;
    let out_path = "target/shape_sheet.png";
    std::fs::write(out_path, png).map_err(|e| e.to_string())?;
    println!("rendered {} shapes -> {out_path} ({}x{}, gpu={})", shapes.len(), pic.width, pic.height, gpu.name);
    Ok(())
}
