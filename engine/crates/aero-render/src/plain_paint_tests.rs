use super::*;
use crate::things::tests::world;
use crate::Library;
use aero_gpu::Memory;
use aero_math::Quat;
use aero_script::{Component, Effect, Graphics, Light, Mark, Sky};
use aero_world::{Entity, Value, World};

const SIZE: [u32; 2] = [160, 90];

struct Stage {
    gpu: Gpu,
    renderer: Renderer,
    world: World,
}

impl Stage {
    /// A street with a floor and a red box under a high sun. Nothing without a driver, or if there is a real card, which
    /// draws in another way.
    fn new() -> Option<Stage> {
        let mut gpu = Gpu::new(&aero_gpu::Options::default()).ok().filter(|g| g.is_processor)?;
        let shaders = ["shaders", "../../shaders"].into_iter().map(std::path::Path::new).find(|p| p.join("render").is_dir()).expect("no shaders");
        let renderer = Renderer::new(&mut gpu, shaders).unwrap();
        let mut world = world();
        for schema in [Graphics::schema(), Sky::schema(), Light::schema(), Mark::schema(), Effect::schema()] {
            world.define(schema).unwrap();
        }
        let mut stage = Stage { gpu, renderer, world };
        let rules = stage.add("rules", &["graphics"]);
        stage.set(rules, "graphics", "level", Value::U32(5));
        let floor = stage.thing("floor", Vec3::new(0.0, -0.5, 0.0), Vec3::new(40.0, 1.0, 40.0), Vec4::new(0.6, 0.6, 0.6, 1.0));
        assert!(stage.world.is_alive(floor));
        stage.thing("post", Vec3::new(0.0, 1.0, 0.0), Vec3::new(2.0, 2.0, 2.0), Vec4::new(0.9, 0.05, 0.05, 1.0));
        Some(stage)
    }

    fn add(&mut self, name: &str, tables: &[&str]) -> Entity {
        let e = self.world.spawn(Some(name));
        for t in tables {
            let t = self.world.table_number(t).unwrap();
            self.world.add(e, t).unwrap();
        }
        e
    }

    fn set(&mut self, e: Entity, table: &str, field: &str, to: Value) {
        self.world.set(e, table, field, &to).unwrap();
    }

    fn thing(&mut self, name: &str, at: Vec3, size: Vec3, tint: Vec4) -> Entity {
        let e = self.add(name, &["place", "model"]);
        let shape = self.world.texts.put("box");
        self.set(e, "model", "shape", Value::Text(shape));
        self.set(e, "place", "position", Value::Vec3(at));
        self.set(e, "place", "scale", Value::Vec3(size));
        self.set(e, "model", "tint", Value::Vec4(tint));
        e
    }

    /// The bytes of a picture after a few of them, drawn with a part of the pixels.
    fn picture(&mut self, scale: f32) -> Vec<[u8; 4]> {
        let mut targets = Targets::new(&mut self.gpu, SIZE, 1.0).unwrap();
        targets.set_scale(scale);
        let mut scene = Scene::new();
        scene.update(&self.world, 1.0 / 60.0);
        let from = Vec3::new(0.0, 3.0, 8.0);
        let mut eye = Eye::default_view();
        (eye.place.position, eye.place.rotation) = (from, Quat::look(Vec3::new(0.0, 1.0, 0.0) - from, Vec3::Y));
        let bytes = SIZE[0] as u64 * SIZE[1] as u64 * 4;
        let buffer = self.gpu.buffer(bytes, Memory::Readback).unwrap();
        for _ in 0..3 {
            let mut c = self.gpu.begin().unwrap();
            self.renderer.draw(&mut c, &mut targets, &scene, &eye, 1.0, 1.0).unwrap();
            c.barrier(Commands::ALL, Commands::COPY);
            c.read_image(&targets.output, &buffer);
            c.submit().unwrap();
        }
        self.gpu.wait().unwrap();
        assert!(self.renderer.paints());
        let out = buffer.read(0, (SIZE[0] * SIZE[1]) as usize);
        self.gpu.destroy_buffer(&buffer);
        targets.destroy(&mut self.gpu);
        out
    }

    fn end(self) {
        let Stage { mut gpu, renderer, .. } = self;
        assert_eq!(Gpu::messages(), 0);
        renderer.destroy(&mut gpu);
    }
}

fn at(picture: &[[u8; 4]], x: f32, y: f32) -> [i32; 3] {
    let (x, y) = ((x * SIZE[0] as f32) as usize, (y * SIZE[1] as f32) as usize);
    let c = picture[y * SIZE[0] as usize + x];
    [c[0] as i32, c[1] as i32, c[2] as i32]
}

fn mean_off(a: &[[u8; 4]], b: &[[u8; 4]]) -> f32 {
    let sum: u32 = a.iter().zip(b).flat_map(|(a, b)| (0..3).map(|i| a[i].abs_diff(b[i]) as u32)).sum();
    sum as f32 / (a.len() * 3) as f32
}

#[test]
fn a_processor_paints_things_sky_marks_and_fire() {
    let Some(mut stage) = Stage::new() else {
        println!("not the machine to test this with");
        return;
    };
    let plain = stage.picture(1.0);
    let [r, g, b] = at(&plain, 0.5, 0.5);
    assert!(r > g * 2 && r > b * 2, "the box is red: {r} {g} {b}");
    let [r, _, b] = at(&plain, 0.9, 0.03);
    assert!(b > r, "the sky is blue: {r} {b}");
    let [r, g, b] = at(&plain, 0.5, 0.93);
    assert!(r.abs_diff(g) < 40 && g.abs_diff(b) < 60 && g > 60, "the floor is grey: {r} {g} {b}");

    // Fewer pixels give nearly the same picture.
    let half = stage.picture(0.5);
    assert!(mean_off(&plain, &half) < 6.0, "{}", mean_off(&plain, &half));

    // Blood in front of the box.
    let mark = stage.add("blood", &["place", "mark"]);
    let kind = stage.world.texts.put("splat");
    stage.set(mark, "mark", "kind", Value::Text(kind));
    stage.set(mark, "mark", "size", Value::F32(3.0));
    stage.set(mark, "mark", "color", Value::Vec3(Vec3::new(0.7, 0.0, 0.0)));
    stage.set(mark, "place", "position", Value::Vec3(Vec3::new(0.0, 0.0, 3.0)));
    let marked = stage.picture(1.0);
    let more_red = marked.iter().zip(&plain).filter(|(a, b)| a[0] as i32 - a[1] as i32 > b[0] as i32 - b[1] as i32 + 50).count();
    assert!((60..3000).contains(&more_red), "{more_red} pixels got redder");
    // The eye gets used to the darker picture, by a step or two.
    let (now, was) = (at(&marked, 0.5, 0.45), at(&plain, 0.5, 0.45));
    assert!(now.iter().zip(&was).all(|(a, b)| a.abs_diff(*b) < 4), "the box stays as it was: {now:?} {was:?}");
    stage.world.despawn(mark);

    // A fire on top of it shines, and changes nothing far away.
    let fire = stage.add("fire", &["place", "effect"]);
    let kind = stage.world.texts.put("fire");
    stage.set(fire, "effect", "kind", Value::Text(kind));
    stage.set(fire, "place", "position", Value::Vec3(Vec3::new(-3.0, 0.0, 2.0)));
    stage.picture(1.0);
    stage.world.tick += 60;
    let burning = stage.picture(1.0);
    let brighter = burning.iter().zip(&plain).filter(|(a, b)| a[0] > b[0].saturating_add(25)).count();
    assert!(brighter > 60, "{brighter} pixels got brighter");
    stage.end();
}

#[test]
fn whose_a_pixel_is_can_be_asked() {
    let Some(mut stage) = Stage::new() else { return };
    let library = Library::default();
    stage.renderer.library = library;
    let mut targets = Targets::new(&mut stage.gpu, SIZE, 1.0).unwrap();
    let mut scene = Scene::new();
    scene.update(&stage.world, 1.0 / 60.0);
    let mut eye = Eye::default_view();
    (eye.place.position, eye.place.rotation) = (Vec3::new(0.0, 1.0, 8.0), Quat::IDENTITY);
    let buffer = stage.gpu.buffer(SIZE[0] as u64 * SIZE[1] as u64 * 8, Memory::Readback).unwrap();
    let mut c = stage.gpu.begin().unwrap();
    stage.renderer.tells_owners = true;
    stage.renderer.draw(&mut c, &mut targets, &scene, &eye, 1.0, 1.0).unwrap();
    c.barrier(Commands::ALL, Commands::COPY);
    c.read_image(targets.owners(), &buffer);
    c.submit().unwrap();
    stage.gpu.wait().unwrap();
    let all: Vec<[u32; 2]> = buffer.read(0, (SIZE[0] * SIZE[1]) as usize);
    let name = |x: u32, y: u32| match all[(y * SIZE[0] + x) as usize][0] {
        0 => "nothing".to_string(),
        n => stage.world.name(stage.renderer.drawn[n as usize - 1]),
    };
    assert_eq!((name(80, 45), name(80, 2), name(80, 85)), ("post".into(), "nothing".into(), "floor".into()));
    stage.gpu.destroy_buffer(&buffer);
    targets.destroy(&mut stage.gpu);
    stage.end();
}

#[test]
fn bytes_are_mixed_each_for_itself() {
    assert_eq!(mixed(0xff00_10ff, 0x00ff_2000, 0), 0xff00_10ff);
    assert_eq!(mixed(0xff00_10ff, 0x00ff_2000, 256), 0x00ff_2000);
    assert_eq!(mixed(0xff00_10ff, 0x00ff_2000, 128), 0x8080_1880);
}
