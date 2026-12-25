use aero_fx::{presets, ParticlePool};
use aero_jobs::Pool;
use std::time::Instant;

fn main() {
    let mut desc = presets::portal();
    desc.max_particles = 100_000;
    let mut fx = ParticlePool::new(desc, 42);
    fx.fill_all();
    let jobs = Pool::new(6);
    for _ in 0..5 {
        fx.step_parallel(1.0 / 60.0, &jobs);
    }
    let iters = 200;
    let start = Instant::now();
    for _ in 0..iters {
        fx.step_parallel(1.0 / 60.0, &jobs);
        for k in 0..8 {
            fx.age[k] = 0.0;
        }
    }
    let avg_ms = start.elapsed().as_secs_f64() * 1000.0 / iters as f64;
    println!("aero-fx: 100,000 particles on 6 threads -> {avg_ms:.3} ms/tick ({iters} ticks)");
}
