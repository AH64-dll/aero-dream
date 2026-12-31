//! Checks hot swapping with real shared objects, and measures a tick with 100,000 moving entities.
//! `script-check GOOD FAST [PANICS HANGS NAN WILD NOT_A_MODULE]`: paths of builds of `script-demo`.
use aero_host::{Clock, Module, Scripts, Side, Trial, Verdict};
use aero_script::Vec3;
use aero_world::{Value, World};
use std::process::ExitCode;
use std::time::{Duration, Instant};

const CLOCK: Clock = Clock {
    dt: 1.0 / 60.0,
    seed: 1,
};

fn main() -> ExitCode {
    aero_host::begin();
    let paths: Vec<String> = std::env::args().skip(1).collect();
    let result = match paths.as_slice() {
        [flag, folder, good, late] if flag == "--rescue" => rescue(folder, good, late),
        _ => check(&paths),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            println!("FAILED: {why}");
            ExitCode::FAILURE
        }
    }
}

fn tick(s: &mut Scripts, w: &mut World) {
    let mut log = Vec::new();
    s.run(
        w,
        CLOCK,
        &mut Side {
            ray: &|_| None, joint: &|_, _, _| None,
            log: &mut log,
        },
    );
    w.end_tick();
}

fn measure(s: &mut Scripts, w: &mut World, label: &str, gain: f32) -> Result<(), String> {
    for _ in 0..20 {
        tick(s, w);
    }
    let mut samples = [0u64; 500];
    for ns in &mut samples {
        let start = Instant::now();
        tick(s, w);
        *ns = start.elapsed().as_nanos() as u64;
    }
    samples.sort_unstable();
    let ms = |i: usize| samples[i] as f64 / 1e6;
    println!(
        "{label}: 100,000 movers, 500 ticks, median {:.3}, p95 {:.3}, max {:.3} ms",
        ms(249),
        ms(474),
        ms(499)
    );
    let (_, rows) = aero_script::rows::<aero_script::Place>(w);
    let before: Vec<_> = rows.iter().map(|r| (r.position, r.rotation)).collect();
    tick(s, w);
    let (ids, rows) = aero_script::rows::<aero_script::Place>(w);
    if rows.len() != 100_000 {
        return Err("missing movers".into());
    }
    for (i, row) in rows.iter().enumerate() {
        let e = w.entity(ids[i]).ok_or("dead mover")?;
        let Value::Vec3(v) = w.get(e, "drifter", "speed")? else {
            return Err("bad speed".into());
        };
        let expected = before[i].0 + v * (CLOCK.dt * gain);
        let rotation = before[i].1.integrate(Vec3::Y, CLOCK.dt * gain);
        if row.rotation != rotation || before[i].1 == rotation {
            return Err(format!("incorrect turn of mover {i}"));
        }
        if v == Vec3::ZERO || row.position != expected {
            return Err(format!("incorrect motion of mover {i}"));
        }
    }
    Ok(())
}

fn check(paths: &[String]) -> Result<(), String> {
    let [good, fast, broken @ ..] = paths else {
        return Err("give the paths of two modules".into());
    };
    let (mut w, mut s) = (World::new(), Scripts::new());
    for schema in aero_script::engine_schemas() {
        w.define(schema)?;
    }
    let started = Instant::now();
    s.put(&mut w, Module::open("demo", good)?)?;
    println!("loaded in {:.2} ms", started.elapsed().as_secs_f32() * 1000.0);
    let (mover, place) = (w.table_number("drifter")?, w.table_number("place")?);
    for i in 0..100_000 {
        let e = w.spawn(None);
        w.add(e, mover)?;
        w.add(e, place)?;
        if i % 2 == 0 {
            w.set(e, "drifter", "speed", &Value::Vec3(Vec3::new(0.0, 0.0, 2.0)))?;
        }
    }
    measure(&mut s, &mut w, "original", 1.0)?;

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
        tick(&mut s, &mut w);
        frames += 1;
    };
    println!(
        "trial: {verdict:?}, start took {:.2} ms, {frames} ticks played meanwhile",
        ms(begin)
    );
    if verdict != Verdict::Good {
        return Err("the good module was refused".into());
    }
    let old = s.modules();
    let rows = w.table("drifter")?.words().to_vec();
    let places = w.table("place")?.words().to_vec();
    let tick_before = w.tick;
    let swapped = Instant::now();
    let swap = s.put(&mut w, Module::open("demo", fast)?)?;
    println!("field migration: {:.3} ms", ms(swapped.elapsed()));
    if swap.changed != ["drifter"] || w.tick != tick_before || w.table("place")?.words() != places {
        return Err("swap did not preserve the world".into());
    }
    let migrated = w.table("drifter")?;
    if migrated.len() != 100_000 || migrated.stride() != 5 {
        return Err("bad migrated table".into());
    }
    for (before, after) in rows.chunks_exact(4).zip(migrated.words().chunks_exact(5)) {
        if before[..3] != after[..3] || after[3] != 2f32.to_bits() || after[4] != before[3] {
            return Err("field migration lost a value or used the wrong default".into());
        }
    }
    measure(&mut s, &mut w, "migrated", 2.0)?;
    s.put(&mut w, old[0].clone())?;
    if w.table("drifter")?.words() != rows {
        return Err("rollback changed mover data".into());
    }

    for path in broken {
        let before = w.hash();
        let mut trial = Trial::start(&w, &s.modules(), "demo", path, CLOCK, 60)?;
        let verdict = loop {
            match trial.verdict() {
                Verdict::Running => std::thread::sleep(Duration::from_millis(2)),
                other => break other,
            }
        };
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
        println!("{name}: {verdict:?}");
        if !matches!(verdict, Verdict::Bad(_)) || w.hash() != before {
            return Err(format!("{name} should have been refused without a trace"));
        }
        for _ in 0..5 {
            tick(&mut s, &mut w);
        }
    }
    if let Ok(dir) = std::env::var("AERO_CHECK_GUARDED") {
        let folder = aero_game::Folder::new(std::path::Path::new(&dir), true)?;
        let mut game = aero_game::Game::new(folder, aero_jobs::Pool::new(1))?;
        game.world = w;
        game.open_module("demo", good)?;
        let start = Instant::now();
        game.tick();
        let cold = start.elapsed();
        for _ in 1..45 {
            game.tick();
        }
        let mut samples = [0u64; 500];
        for ns in &mut samples {
            let start = Instant::now();
            game.tick();
            *ns = start.elapsed().as_nanos() as u64;
        }
        let mut snapshots: Vec<_> = samples.iter().step_by(15).copied().collect();
        snapshots.sort_unstable();
        println!(
            "first guarded tick {:.3} ms, {} scheduled checkpoint ticks, median {:.3} ms",
            ms(cold),
            snapshots.len(),
            snapshots[snapshots.len() / 2] as f64 / 1e6
        );
        samples.sort_unstable();
        println!(
            "guarded game tick: median {:.3}, p95 {:.3}, max {:.3} ms",
            samples[249] as f64 / 1e6,
            samples[474] as f64 / 1e6,
            samples[499] as f64 / 1e6
        );
    }
    println!("all as expected");
    Ok(())
}

fn ms(time: Duration) -> f32 {
    time.as_secs_f32() * 1000.0
}

/// Run before starting threads. A real module fails after a successful trial.
fn rescue(folder: &str, good: &str, late: &str) -> Result<(), String> {
    use aero_game::{guard, After, Folder, Game};
    use aero_jobs::Pool;
    let root = Folder::new(std::path::Path::new(folder), true)?;
    let run = |after: Option<After>| -> Result<(), String> {
        let mut game = Game::new(root.clone(), Pool::new(1))?;
        if let Some(restart) = after {
            if restart.modules != [("demo".to_string(), good.to_string())] {
                return Err("wrong module after crash".into());
            }
            game.begin_modules(&restart.modules)?;
            game.load(&restart.save.ok_or("no checkpoint")?)?;
            let saved = game.world.tick;
            if saved > 137 || 137 - saved >= 60 {
                return Err(format!("stale checkpoint {saved}"));
            }
            let entity = game.world.find("probe")?;
            let position = game.world.get(entity, "place", "position")?;
            let mut expected = 0.0f32;
            for _ in 0..saved {
                expected += CLOCK.dt;
            }
            if position != Value::Vec3(Vec3::X * expected) {
                return Err("position was lost".into());
            }
            while game.world.tick < 160 {
                game.tick();
            }
            eprintln!(
                "crash at 137, restored {saved}, lost {} ticks, resumed to 160",
                137 - saved
            );
            return Ok(());
        }
        game.begin_modules(&[("demo".into(), good.into())])?;
        let e = game.world.spawn(Some("probe"));
        for table in ["place", "drifter"] {
            game.world.add(e, game.world.table_number(table)?)?;
        }
        let mut trial = Trial::start(&game.world, &[], "demo", late, CLOCK, 60)?;
        loop {
            match trial.verdict() {
                Verdict::Running => std::thread::sleep(Duration::from_millis(1)),
                Verdict::Good => break,
                Verdict::Bad(why) => return Err(why),
            }
        }
        game.open_module("demo", late)?;
        for _ in 0..150 {
            game.tick();
        }
        Err("delayed failure did not occur".into())
    };
    let result = guard(&root, |after| match run(after) {
        Ok(()) => 0,
        Err(why) => {
            eprintln!("{why}");
            1
        }
    });
    if result != 0 {
        return Err(format!("guard returned {result}"));
    }
    Ok(())
}
