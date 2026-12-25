//! Draws test scenes without a window and writes them as PNG: `render-check FOLDER [integrated|software] [--validate]`.
use aero_codec::{encode_png, PngColor};
use aero_gpu::{Gpu, Options, Prefer};
use aero_live::{Desk, Engine, Reply, Role};
use aero_render::{Picture, Renderer, Scene, Targets};
use aero_world::World;
use std::path::Path;

type Result<T> = std::result::Result<T, String>;

struct Stage(World);

impl Engine for Stage {
    fn world(&mut self) -> &mut World {
        &mut self.0
    }
    fn simulate(&mut self, world: World, _: u32) -> Result<World> {
        Ok(world)
    }
    fn command(&mut self, _: &str, _: &str, _: &[String]) -> Option<Reply> {
        None
    }
    fn commands(&self) -> &'static [(&'static str, bool, &'static str)] {
        &[]
    }
}

/// A world made with the same commands that agents use.
fn stage(commands: &str) -> Result<World> {
    let mut world = World::new();
    for schema in aero_script::engine_schemas() {
        world.define(schema)?;
    }
    let (mut desk, mut stage) = (Desk::new(), Stage(world));
    desk.take(0, "check", Role::Builder, commands);
    let said = desk.work(&mut stage).pop().map(|d| d.1).unwrap_or_default();
    if said.contains("ERROR") { Err(said) } else { Ok(stage.0) }
}

const YARD: &str = "
add floor place scale=60,1,60 model shape=plane
add red material color=0.8,0.12,0.08 roughness=0.35
add gold material color=1,0.77,0.34 metal=1 roughness=0.25
add chrome material color=0.95,0.95,0.95 metal=1 roughness=0.06
add blue material color=0.1,0.3,0.75 roughness=0.8
add crate place position=-2,0.5,0 rotation=25 model shape=box material=blue
add crate-top place position=-1.9,1.35,0.1 rotation=50 scale=0.7,0.7,0.7 model shape=box material=red
add ball place position=0,0.6,1 scale=1.2,1.2,1.2 model shape=sphere material=gold
add mirror place position=1.6,0.75,-0.4 scale=1.5,1.5,1.5 model shape=sphere material=chrome
add post place position=3.4,1.5,0.6 scale=0.5,3,0.5 model shape=cylinder
add cone place position=-0.6,0.5,2.6 model shape=cone material=red
add pill place position=-3.6,0.9,1.4 scale=1.8,1.8,1.8 model shape=capsule material=gold
add ramp place position=4.6,0.5,3 rotation=-120 scale=2,1,2 model shape=wedge
add wall place position=0,1.5,-4 scale=9,3,0.3 model shape=box
add lamp place position=2.5,2.2,2 light power=60 color=1,0.6,0.25 reach=8
add eye place position=1.5,2.6,8.5 rotation=6,-10 camera angle=0.9
";

/// A closed room with a window, coloured walls and two lamps behind things.
const ROOM: &str = "
add white material color=0.8,0.8,0.8 roughness=0.9
add red material color=0.75,0.08,0.06 roughness=0.9
add green material color=0.1,0.6,0.12 roughness=0.9
add wood material color=0.45,0.26,0.13 roughness=0.35
add steel material color=0.9,0.9,0.92 metal=1 roughness=0.12
add floor place position=0,-0.1,0 scale=8.4,0.2,10.4 model shape=box material=wood
add roof place position=0,4.1,0 scale=8.4,0.2,10.4 model shape=box material=white
add left place position=-4.1,2,0 scale=0.2,4,10.4 model shape=box material=red
add right-a place position=4.1,2,-3.6 scale=0.2,4,3.2 model shape=box material=green
add right-b place position=4.1,2,3.1 scale=0.2,4,4.2 model shape=box material=green
add right-c place position=4.1,0.5,-0.5 scale=0.2,1,3 model shape=box material=green
add right-d place position=4.1,3.6,-0.5 scale=0.2,0.8,3 model shape=box material=green
add back place position=0,2,-5.1 scale=8.4,4,0.2 model shape=box material=white
add front place position=0,2,5.1 scale=8.4,4,0.2 model shape=box material=white
add tall place position=-1.6,1.2,-2.4 rotation=20 scale=1.3,2.4,1.3 model shape=box material=white
add low place position=1.2,0.5,-1.2 rotation=-25 scale=1,1,1 model shape=box material=white
add ball place position=1.2,1.35,-1.2 scale=0.7,0.7,0.7 model shape=sphere material=steel
add cup place position=-0.4,0.35,0.6 scale=0.7,0.7,0.7 model shape=sphere material=red
add eye place position=-0.6,1.7,4.7 rotation=3,-4 camera angle=1.15
";

fn write(folder: &str, name: &str, picture: &Picture) -> Result<()> {
    let bytes = encode_png(picture.width, picture.height, PngColor::Rgba, &picture.pixels).map_err(|e| e.to_string())?;
    let path = format!("{folder}/{name}.png");
    std::fs::write(&path, bytes).map_err(|e| format!("{path}: {e}"))
}

fn check(args: &[String]) -> Result<()> {
    let folder = args.first().ok_or("write: render-check FOLDER")?;
    std::fs::create_dir_all(folder).map_err(|e| format!("{folder}: {e}"))?;
    let prefer = match args.get(1).map(String::as_str) {
        Some("integrated") => Prefer::Integrated,
        Some("software") => Prefer::Software,
        _ => Prefer::Fast,
    };
    let validate = args.iter().any(|a| a == "--validate");
    let mut gpu = Gpu::new(&Options { prefer, validate, ..Default::default() })?;
    let mut renderer = Renderer::new(&mut gpu, Path::new("shaders"))?;
    let views = [
        ("day", ""),
        ("evening", "add sky sky hour=17.7 clouds=0.55"),
        ("night", "add sky sky hour=23; set lamp.light.power=200; add lamp-2 place position=-3,1.6,3 light power=80 color=0.3,0.5,1"),
        ("fog", "add sky sky hour=9 fog=14 clouds=0.8"),
        ("flat", "set eye.camera.flat=8"),
    ];
    let rooms = [
        ("room", "add sky sky hour=15; add sun place rotation=70,-38 light kind=2 power=20"),
        ("room-lamps", "add sky sky hour=0; add lamp place position=-3,3.2,-3.5 light power=70 color=1,0.65,0.35 reach=14; add lamp-2 place position=2.9,0.5,-3.6 light power=25 color=0.3,0.5,1 reach=10; add tube place position=2.8,0.15,1.5 scale=0.2,0.2,1.5 model shape=box glow=8 tint=1,0.2,0.5,1"),
    ];
    let all = views.iter().map(|v| (YARD, v)).chain(rooms.iter().map(|v| (ROOM, v)));
    for (base, (name, more)) in all {
        let world = stage(&format!("{base}{more}"))?;
        let mut scene = Scene::new();
        scene.update(&world, 1.0 / 60.0);
        let picture = Picture::take(&mut gpu, &mut renderer, &scene, &scene.eye(None, 1.0), [960, 540])?;
        write(folder, name, &picture)?;
    }
    // Speed, with many things.
    let rows: String = (0..100)
        .map(|i| {
            let z = i as f32 * 0.6 - 60.0;
            format!("add r{i} place position=-40,0.4,{z} scale=0.5,0.8,0.5 model shape=sphere material=gold; copy r{i} 99 by 0.8,0,0\n")
        })
        .collect();
    let world = stage(&format!("{YARD}\n{rows}"))?;
    let mut scene = Scene::new();
    scene.update(&world, 1.0 / 60.0);
    let mut targets = Targets::new(&mut gpu, [1920, 1080], 1.0)?;
    let eye = scene.eye(None, 1.0);
    let started = std::time::Instant::now();
    for _ in 0..60 {
        let mut c = gpu.begin()?;
        renderer.draw(&mut c, &mut targets, &scene, &eye, 1.0, 0.016)?;
        c.submit()?;
    }
    let time = started.elapsed().as_secs_f32() * 1000.0 / 60.0;
    let zones: Vec<String> = gpu.timings().zones.iter().map(|z| format!("{} {:.2}", z.0, z.1)).collect();
    println!("{}: {} things, {} clusters at 1920x1080: GPU {:.2} ms, frame {time:.2} ms", gpu.name, scene.items.len(), renderer.clusters, gpu.timings().total);
    println!("  {}", zones.join(", "));
    write(folder, "many", &Picture::copy(&mut gpu, &targets)?)?;
    targets.destroy(&mut gpu);
    renderer.destroy(&mut gpu);
    println!("{} validation messages", Gpu::messages());
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(why) = check(&args) {
        println!("FAILED: {why}");
        std::process::exit(1);
    }
}
