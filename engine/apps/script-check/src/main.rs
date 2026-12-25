//! Checks hot swapping with real shared objects, and measures a tick with 100,000 moving entities.
//! `script-check GOOD FAST [PANICS HANGS NAN WILD NOT_A_MODULE]`: paths of builds of `script-demo`.
use aero_host::{Clock, Module, Scripts, Side, Trial, Verdict};
use aero_script::Vec3;
use aero_world::{Value, World};
use std::process::ExitCode;
use std::time::{Duration, Instant};

const CLOCK: Clock = Clock { dt: 1.0 / 60.0, seed: 1 };

fn main() -> ExitCode {
    let paths: Vec<String> = std::env::args().skip(1).collect();
    match check(&paths) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            println!("FAILED: {why}");
            ExitCode::FAILURE
        }
    }
}

fn ticks(s: &mut Scripts, w: &mut World, count: usize) -> f32 {
    let mut log = Vec::new();
    let mut best = f32::MAX;
    for _ in 0..count {
        let started = Instant::now();
        s.run(w, CLOCK, &mut Side { ray: &|_| None, log: &mut log });
        w.end_tick();
        best = best.min(started.elapsed().as_secs_f32() * 1000.0);
    }
    best
}

fn check(paths: &[String]) -> Result<(), String> {
    let [good, fast, broken @ ..] = paths else { return Err("give the paths of two modules".into()) };
    let (mut w, mut s) = (World::new(), Scripts::new());
    for schema in aero_script::engine_schemas() {
        w.define(schema)?;
    }
    let started = Instant::now();
    s.put(&mut w, Module::open("demo", good)?)?;
    println!("loaded in {:.2} ms", started.elapsed().as_secs_f32() * 1000.0);
    let (mover, place) = (w.table_number("mover")?, w.table_number("place")?);
    for i in 0..100_000 {
        let e = w.spawn(None);
        w.add(e, mover)?;
        w.add(e, place)?;
        if i % 2 == 0 {
            w.set(e, "mover", "speed", &Value::Vec3(Vec3::new(0.0, 0.0, 2.0)))?;
        }
    }
    println!("100,000 movers: {:.3} ms per tick", ticks(&mut s, &mut w, 200));

    let started = Instant::now();
    let mut trial = Trial::start(&w, &s.modules(), "demo", fast, CLOCK, 60)?;
    let begin = started.elapsed();
    let mut frames = 0;
    let verdict = loop {
        let verdict = trial.verdict();
        if verdict != Verdict::Running {
            break verdict;
        }
        // The game goes on meanwhile.
        ticks(&mut s, &mut w, 1);
        frames += 1;
    };
    println!("trial: {verdict:?}, start took {:.2} ms, {frames} ticks played meanwhile", ms(begin));
    if verdict != Verdict::Good {
        return Err("the good module was refused".into());
    }
    let started = Instant::now();
    let (old, hash) = (s.modules(), w.hash());
    let _ = hash;
    let swapped = Instant::now();
    s.put(&mut w, Module::open("demo", fast)?)?;
    println!("swap: {:.3} ms (hash took {:.1} ms)", ms(swapped.elapsed()), ms(swapped - started));
    println!("after it: {:.3} ms per tick", ticks(&mut s, &mut w, 100));
    s.put(&mut w, old[0].clone())?;

    for path in broken {
        let before = w.hash();
        let mut trial = Trial::start(&w, &s.modules(), "demo", path, CLOCK, 60)?;
        let verdict = loop {
            match trial.verdict() {
                Verdict::Running => std::thread::sleep(Duration::from_millis(2)),
                other => break other,
            }
        };
        let name = path.rsplit('/').next().unwrap_or(path);
        println!("{name}: {verdict:?}");
        if !matches!(verdict, Verdict::Bad(_)) || w.hash() != before {
            return Err(format!("{name} should have been refused without a trace"));
        }
        ticks(&mut s, &mut w, 5);
    }
    println!("all as expected");
    Ok(())
}

fn ms(time: Duration) -> f32 {
    time.as_secs_f32() * 1000.0
}
