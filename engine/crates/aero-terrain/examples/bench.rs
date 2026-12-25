//! What ground costs: one square, the first look at everything, and a change.
use aero_game::{Around, System};
use aero_jobs::Pool;
use aero_math::Vec3;
use aero_script::components::{engine_schemas, Camera, Place};
use aero_script::Component;
use aero_terrain::{scatter_tile, ScatterRule, Terrain, TerrainKind, TerrainSystem, TerrainTile};
use aero_world::{Value, World};
use std::time::Instant;

fn timed<T>(what: &str, times: u32, mut f: impl FnMut() -> T) -> T {
    let mut best = f64::MAX;
    let mut out = None;
    for _ in 0..times {
        let start = Instant::now();
        out = Some(f());
        best = best.min(start.elapsed().as_secs_f64() * 1000.0);
    }
    println!("{what}: {best:.2} ms");
    out.unwrap()
}

fn main() {
    let pool = Pool::new(8);
    let tile = timed("113 x 113 heights on one thread", 10, || TerrainTile::generate_kind(3, 2, 113, 1.0, 4, TerrainKind::Mountains, 120.0, 1, &Pool::new(1)));
    timed("scattering on it", 5, || scatter_tile(&tile, &[ScatterRule::default()], None, 9).len());
    let mut world = World::new();
    engine_schemas().into_iter().for_each(|s| { world.define(s).unwrap(); });
    let camera = world.spawn(Some("cam"));
    let ground = world.spawn(Some("ground"));
    for (e, name) in [(camera, Place::NAME), (camera, Camera::NAME), (ground, Terrain::NAME)] {
        world.add(e, world.table_number(name).unwrap()).unwrap();
    }
    let around = Around::alone(&pool, 1.0 / 60.0);
    let mut system = timed("everything in sight for the first time", 3, || {
        let mut system = TerrainSystem::new();
        system.step(&mut world, &around);
        system
    });
    println!("{} squares, {} of them solid", system.seen().count(), system.solid().count());
    timed("a tick when nothing happens", 50, || system.step(&mut world, &around));
    let words = ["raise", "3,3", "20", "0.5"].map(String::from);
    timed("a hill of 20 m where four squares meet", 10, || system.command(&world, "ground", &words, &pool));
    let mut worst = 0.0f64;
    for i in 0..600 {
        world.set(camera, Place::NAME, "position", &Value::Vec3(Vec3::new(i as f32 * 0.5, 30.0, 0.0))).unwrap();
        let start = Instant::now();
        system.step(&mut world, &around);
        worst = worst.max(start.elapsed().as_secs_f64() * 1000.0);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    println!("the worst tick at 30 m/s: {worst:.2} ms");
}
