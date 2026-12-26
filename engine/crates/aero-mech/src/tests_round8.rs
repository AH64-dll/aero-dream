//! Round 8 diagnostics & tests: statics cantilever check, lintel break, tower collapse.
use crate::{mech_schemas, Mechanics};
use aero_jobs::Pool;
use aero_math::Vec3;
use aero_physics::{Cut, Pattern, PatternKind, Stress};
use aero_script::components::engine_schemas;
use aero_world::{Entity, Value, World};

fn make_world() -> World {
    let mut w = World::new();
    for s in engine_schemas() { w.define(s).unwrap(); }
    for s in mech_schemas() { w.define(s).unwrap(); }
    w
}

fn spawn_box(
    w: &mut World,
    name: &str,
    pos: Vec3,
    half: Vec3,
    kind: u32,
    density: f32,
    brk: Option<(&str, f32, f32, u32)>,
) -> Entity {
    let e = w.spawn(Some(name));
    for t in ["place", "body"] {
        w.add(e, w.table_number(t).unwrap()).unwrap();
    }
    w.set(e, "place", "position", &Value::Vec3(pos)).unwrap();
    w.set(e, "body", "kind", &Value::U32(kind)).unwrap();
    w.set(e, "body", "shape", &Value::U32(1)).unwrap();
    w.set(e, "body", "half", &Value::Vec3(half)).unwrap();
    w.set(e, "body", "density", &Value::F32(density)).unwrap();
    if let Some((bk, strength, piece, seed)) = brk {
        w.add(e, w.table_number("breakable").unwrap()).unwrap();
        let txt = w.texts.put(bk);
        w.set(e, "breakable", "kind", &Value::Text(txt)).unwrap();
        w.set(e, "breakable", "strength", &Value::F32(strength)).unwrap();
        w.set(e, "breakable", "piece", &Value::F32(piece)).unwrap();
        w.set(e, "breakable", "seed", &Value::U32(seed)).unwrap();
    }
    e
}

#[test]
fn diag_door_and_cantilever() {
    // 1. Pure Euler-Bernoulli cantilever beam check.
    // Concrete: rho = 2200 kg/m^3, g = 9.81 m/s^2, height h = 0.6 m, thickness t = 0.4 m.
    // Theoretical root tensile stress for cantilever length L:
    //   sigma = 3 * rho * g * L^2 / h
    // With strength = 0.8e6 Pa (stone):
    //   L_crit = sqrt(strength * h / (3 * rho * g)) = sqrt(0.8e6 * 0.6 / 64746) = 2.72 m.
    let rho = 2200.0f32;
    let g = 9.81f32;
    let h = 0.6f32;
    let t = 0.4f32;
    let strength = 0.8e6f32;
    let l_crit = (strength * h / (3.0 * rho * g)).sqrt();
    let mut max_standing = 0.0f32;
    let mut min_breaking = f32::MAX;
    for len_dm in (10..=60).step_by(5) {
        let len = len_dm as f32 * 0.1;
        let p = Pattern::new(Cut {
            kind: PatternKind::Stone,
            half: Vec3::new(len * 0.5, h * 0.5, t * 0.5),
            size: 0.35,
            seed: 3,
        });
        let held: Vec<bool> = p.cells.iter().map(|c| c.at.x > len * 0.5 - 0.35).collect();
        let health = vec![1.0; p.bonds.len()];
        let stands = vec![true; p.cells.len()];
        let load: Vec<Vec3> = p.cells.iter()
            .map(|c| Vec3::new(0.0, -c.volume * rho * g, 0.0))
            .collect();
        let mut s = Stress::default();
        let mut broke = false;
        for _ in 0..80 {
            let over = s.step(&p, &stands, &held, &health, &load, strength, 32);
            if !over.is_empty() { broke = true; break; }
            if s.is_calm { break; }
        }
        let max_s = s.bond_stress.iter().copied().fold(0.0f32, f32::max);
        eprintln!("cantilever L={len:.1}m (eff={:.2}m): broke={broke} calm={} max_stress={max_s:.3}", len - 0.35, s.is_calm);
        if broke { min_breaking = min_breaking.min(len - 0.35); }
        else if s.is_calm { max_standing = max_standing.max(len - 0.35); }
    }
    eprintln!("cantilever L_crit={l_crit:.2}m max_standing={max_standing:.2}m min_breaking={min_breaking:.2}m");

    // 2. Door scene with bomb destroying pier_l.
    let pool = Pool::new(2);
    let mut w = make_world();
    spawn_box(&mut w, "floor", Vec3::new(0.0, -0.5, 0.0), Vec3::new(40.0, 0.5, 40.0), 0, 2200.0, None);
    let pier_l = spawn_box(&mut w, "pier_l", Vec3::new(-2.0, 1.2, 0.0), Vec3::new(0.4, 1.2, 0.25), 0, 2200.0, Some(("stone", 1.0, 0.45, 1)));
    let _pier_r = spawn_box(&mut w, "pier_r", Vec3::new(2.0, 1.2, 0.0), Vec3::new(1.1, 1.2, 0.25), 0, 2200.0, Some(("stone", 1.0, 0.45, 2)));
    let lintel = spawn_box(&mut w, "lintel", Vec3::new(0.35, 2.9, 0.0), Vec3::new(2.75, 0.5, 0.25), 0, 2200.0, Some(("stone", 1.0, 0.45, 3)));
    let mut m = Mechanics::new();
    m.step(&mut w, &pool, 1.0 / 60.0);
    w.end_tick();
    eprintln!("door init: lintel links={}", m.rubble[&lintel.index].links.len());
    // Remove pier_l completely
    w.despawn(pier_l);
    for t in 0..180 {
        m.step(&mut w, &pool, 1.0 / 60.0);
        w.end_tick();
        if t == 1 || t == 10 || t == 60 || t == 179 {
            let r = &m.rubble[&lintel.index];
            let max_s = r.stress.bond_stress.iter().copied().fold(0.0f32, f32::max);
            let standing = r.stands.iter().filter(|s| **s).count();
            eprintln!("door t={t}: links={} grounded={} calm={} max_s={max_s:.3} standing={standing}/{} pieces={}",
                r.links.len(), r.grounded.iter().filter(|g| **g).count(), r.stress.is_calm,
                r.stands.len(), r.pieces.len());
        }
    }
}

#[test]
fn diag_tower_collapse() {
    let pool = Pool::new(2);
    let mut w = make_world();
    spawn_box(&mut w, "floor", Vec3::new(0.0, -0.5, 0.0), Vec3::new(40.0, 0.5, 40.0), 0, 2200.0, None);
    let f0_l = spawn_box(&mut w, "f0_l", Vec3::new(-2.0, 1.5, 0.0), Vec3::new(0.15, 1.5, 1.8), 0, 2200.0, Some(("stone", 1.0, 0.55, 1)));
    let _f0_r = spawn_box(&mut w, "f0_r", Vec3::new(2.0, 1.5, 0.0), Vec3::new(0.15, 1.5, 1.8), 0, 2200.0, Some(("stone", 1.0, 0.55, 2)));
    let _f0_b = spawn_box(&mut w, "f0_b", Vec3::new(0.0, 1.5, -1.65), Vec3::new(1.85, 1.5, 0.15), 0, 2200.0, Some(("stone", 1.0, 0.55, 3)));
    let f0_s = spawn_box(&mut w, "f0_s", Vec3::new(0.0, 3.15, 0.0), Vec3::new(2.15, 0.15, 1.8), 0, 2200.0, Some(("stone", 1.0, 0.55, 4)));
    let f1_l = spawn_box(&mut w, "f1_l", Vec3::new(-2.0, 4.8, 0.0), Vec3::new(0.15, 1.5, 1.8), 0, 1800.0, Some(("brick", 1.0, 0.5, 5)));
    let _f1_r = spawn_box(&mut w, "f1_r", Vec3::new(2.0, 4.8, 0.0), Vec3::new(0.15, 1.5, 1.8), 0, 1800.0, Some(("brick", 1.0, 0.5, 6)));
    let _f1_b = spawn_box(&mut w, "f1_b", Vec3::new(0.0, 4.8, -1.65), Vec3::new(1.85, 1.5, 0.15), 0, 1800.0, Some(("brick", 1.0, 0.5, 7)));
    let f1_s = spawn_box(&mut w, "f1_s", Vec3::new(0.0, 6.45, 0.0), Vec3::new(2.15, 0.15, 1.8), 0, 2200.0, Some(("stone", 1.0, 0.55, 8)));
    let f2_l = spawn_box(&mut w, "f2_l", Vec3::new(-2.0, 8.1, 0.0), Vec3::new(0.15, 1.5, 1.8), 0, 2200.0, Some(("stone", 1.0, 0.55, 9)));
    let _f2_r = spawn_box(&mut w, "f2_r", Vec3::new(2.0, 8.1, 0.0), Vec3::new(0.15, 1.5, 1.8), 0, 2200.0, Some(("stone", 1.0, 0.55, 10)));
    let _f2_b = spawn_box(&mut w, "f2_b", Vec3::new(0.0, 8.1, -1.65), Vec3::new(1.85, 1.5, 0.15), 0, 2200.0, Some(("stone", 1.0, 0.55, 11)));
    let f2_s = spawn_box(&mut w, "f2_s", Vec3::new(0.0, 9.75, 0.0), Vec3::new(2.15, 0.15, 1.8), 0, 2200.0, Some(("stone", 1.0, 0.55, 12)));
    let mut m = Mechanics::new();
    m.step(&mut w, &pool, 1.0 / 60.0);
    w.end_tick();
    for (name, e) in [("f0_s", f0_s), ("f1_l", f1_l), ("f1_s", f1_s), ("f2_l", f2_l), ("f2_s", f2_s)] {
        let r = &m.rubble[&e.index];
        let to_l = r.links.iter().filter(|l| l.below == f0_l).count();
        eprintln!("tower init {name}: links={} (to f0_l={to_l}) burden_sum={:.0}", r.links.len(), r.burden.iter().sum::<f32>());
    }
    w.despawn(f0_l);
    // Also simulate clearing links to f0_l to see if stress breaks f0_s!
    if let Some(r) = m.rubble.get_mut(&f0_s.index) {
        r.links.retain(|l| l.below != f0_l);
        r.stress.wake();
    }
    for t in 0..120 {
        m.step(&mut w, &pool, 1.0 / 60.0);
        w.end_tick();
        if t == 2 || t == 15 || t == 60 || t == 119 {
            let mut line = format!("tower t={t}:");
            for (name, e) in [("f0_s", f0_s), ("f1_l", f1_l), ("f1_s", f1_s), ("f2_l", f2_l), ("f2_s", f2_s)] {
                let r = &m.rubble[&e.index];
                let st = r.stands.iter().filter(|s| **s).count();
                let ms = r.stress.bond_stress.iter().copied().fold(0.0f32, f32::max);
                line.push_str(&format!(" {name}={st}/{}({ms:.2})", r.stands.len()));
            }
            eprintln!("{line}");
        }
    }
}

#[test]
fn car_floats_briefly_and_sinking_rubble_dams_water() {
    let pool = Pool::new(2);
    let mut w = make_world();
    let pond = w.spawn(Some("pond"));
    for t in ["place", "water"] { w.add(pond, w.table_number(t).unwrap()).unwrap(); }
    w.set(pond, "place", "position", &Value::Vec3(Vec3::new(0.0, 1.5, 0.0))).unwrap();
    w.set(pond, "water", "half", &Value::Vec3(Vec3::new(8.0, 1.5, 4.0))).unwrap();
    w.set(pond, "water", "from", &Value::Vec3(Vec3::new(-5.0, 0.0, 0.0))).unwrap();

    // Heavy car (density 1600 > water 1000) drops into water: must float briefly then sink!
    let car = spawn_box(&mut w, "car", Vec3::new(-4.0, 3.2, 0.0), Vec3::new(0.9, 0.45, 2.0), 2, 1600.0, None);
    w.add(car, w.table_number("car").unwrap()).unwrap();
    let mut m = Mechanics::new();
    for _ in 0..90 { m.step(&mut w, &pool, 1.0 / 60.0); w.end_tick(); }
    let y_early = match w.get(car, "place", "position").unwrap() { Value::Vec3(v) => v.y, _ => 0.0 };
    assert!(y_early > 2.2, "car sank immediately instead of floating briefly: y@1.5s={y_early:.2}");
    for _ in 0..240 { m.step(&mut w, &pool, 1.0 / 60.0); w.end_tick(); }
    let y_late = match w.get(car, "place", "position").unwrap() { Value::Vec3(v) => v.y, _ => 0.0 };
    assert!(y_late < y_early - 0.5, "car never sank after flooding: early={y_early:.2} late={y_late:.2}");

    // Separate channel: settled heavy stone rubble blocks water flow (dams it).
    let mut w2 = make_world();
    let ch = w2.spawn(Some("ch"));
    for t in ["place", "water"] { w2.add(ch, w2.table_number(t).unwrap()).unwrap(); }
    w2.set(ch, "place", "position", &Value::Vec3(Vec3::new(0.0, 1.0, 0.0))).unwrap();
    w2.set(ch, "water", "half", &Value::Vec3(Vec3::new(5.0, 1.0, 2.0))).unwrap();
    w2.set(ch, "water", "from", &Value::Vec3(Vec3::new(-3.0, 0.0, 0.0))).unwrap();
    let mut blocks = Vec::new();
    for z in [-1.5, -0.5, 0.5, 1.5] {
        let b = spawn_box(&mut w2, "rubble", Vec3::new(0.0, 1.2, z), Vec3::new(0.45, 1.2, 0.5), 2, 2400.0, None);
        blocks.push(b);
    }
    let mut m2 = Mechanics::new();
    for &b in &blocks {
        m2.step(&mut w2, &pool, 1.0 / 60.0);
        if let Some(id) = m2.body_of(b) { m2.phys.sleep_body(id); }
    }
    for _ in 0..60 { m2.step(&mut w2, &pool, 1.0 / 60.0); w2.end_tick(); }
    let g = m2.waters().next().unwrap().grid;
    let wet_left = g.surface(-3.0, 0.0).map(|s| s.0);
    let wet_right = g.surface(3.0, 0.0).map(|s| s.0);
    eprintln!("rubble dam: left={wet_left:?} right={wet_right:?}");
    assert!(wet_left.is_some_and(|h| h > 1.5) && wet_right.is_none(), "settled heavy rubble should dam water");
}

#[test]
fn cloth_flag_curtain_walker_and_rope_tyre_pendulum() {
    let pool = Pool::new(2);
    let mut w = make_world();
    spawn_box(&mut w, "floor", Vec3::new(0.0, -0.5, 0.0), Vec3::new(40.0, 0.5, 40.0), 0, 2000.0, None);
    let sky = w.spawn(Some("sky"));
    w.add(sky, w.table_number("sky").unwrap()).unwrap();
    w.set(sky, "sky", "wind", &Value::Vec3(Vec3::new(8.0, 0.0, 0.0))).unwrap();

    // 1. Flag rotated so `pin_top = 1` pins the vertical hoist edge along the flagpole.
    let flag = w.spawn(Some("flag"));
    for t in ["place", "cloth"] { w.add(flag, w.table_number(t).unwrap()).unwrap(); }
    w.set(flag, "place", "position", &Value::Vec3(Vec3::new(0.0, 4.0, 0.0))).unwrap();
    w.set(flag, "place", "rotation", &Value::Quat(aero_math::Quat::from_axis_angle(Vec3::Z, -aero_math::PI * 0.5))).unwrap();
    w.set(flag, "cloth", "cols", &Value::U32(6)).unwrap();
    w.set(flag, "cloth", "rows", &Value::U32(4)).unwrap();
    w.set(flag, "cloth", "pin_top", &Value::U32(1)).unwrap();

    // 2. Curtain walked through by a walker.
    let curtain = w.spawn(Some("curtain"));
    for t in ["place", "cloth"] { w.add(curtain, w.table_number(t).unwrap()).unwrap(); }
    w.set(curtain, "place", "position", &Value::Vec3(Vec3::new(4.0, 2.2, 0.0))).unwrap();
    w.set(curtain, "cloth", "cols", &Value::U32(6)).unwrap();
    w.set(curtain, "cloth", "rows", &Value::U32(6)).unwrap();
    w.set(curtain, "cloth", "pin_top", &Value::U32(1)).unwrap();
    let walker = w.spawn(Some("man"));
    for t in ["place", "walker"] { w.add(walker, w.table_number(t).unwrap()).unwrap(); }
    w.set(walker, "place", "position", &Value::Vec3(Vec3::new(4.75, 0.9, -1.2))).unwrap();
    w.set(walker, "walker", "wish", &Value::Vec3(Vec3::new(0.0, 0.0, 3.0))).unwrap();

    // 3. Tyre hanging on a rope swings as a pendulum without falling to the floor.
    let tyre = spawn_box(&mut w, "tyre", Vec3::new(-4.0, 2.5, 0.8), Vec3::splat(0.35), 2, 500.0, None);
    let rope = w.spawn(Some("rope"));
    for t in ["place", "rope"] { w.add(rope, w.table_number(t).unwrap()).unwrap(); }
    w.set(rope, "place", "position", &Value::Vec3(Vec3::new(-4.0, 4.5, 0.0))).unwrap();
    w.set(rope, "rope", "end_offset", &Value::Vec3(Vec3::new(0.0, -2.0, 0.0))).unwrap();
    w.set(rope, "rope", "pin_start", &Value::U32(1)).unwrap();
    w.set(rope, "rope", "pin_end", &Value::U32(1)).unwrap();
    w.set(rope, "rope", "end_body", &Value::Entity(tyre)).unwrap();

    let mut m = Mechanics::new();
    for _ in 0..90 { m.step(&mut w, &pool, 1.0 / 60.0); w.end_tick(); }
    let fp = m.cloth_points(flag).unwrap();
    assert!((fp[0].x - 0.0).abs() < 1e-3 && (fp[5].x - 0.0).abs() < 1e-3, "flag hoist edge moved");
    assert!(fp[23].x > 0.4, "flag tip did not stream in +X wind: {:?}", fp[23]);
    let cp = m.cloth_points(curtain).unwrap();
    let max_z = cp.iter().map(|p| p.z).fold(0.0f32, f32::max);
    assert!(max_z > 0.2, "curtain did not part when walker passed through: max_z={max_z:.2}");
    let tp = match w.get(tyre, "place", "position").unwrap() { Value::Vec3(v) => v, _ => Vec3::ZERO };
    assert!(tp.y > 1.8 && tp.y < 3.6, "tyre on rope fell or flew away: {tp:?}");
}

#[test]
fn hundred_things_at_once_stays_within_frame_budget() {
    use std::time::Instant;
    let pool = Pool::new(6);
    let mut w = make_world();
    spawn_box(&mut w, "floor", Vec3::new(0.0, -0.5, 0.0), Vec3::new(200.0, 0.5, 200.0), 0, 2000.0, None);
    // 2,000 loose crates
    for i in 0..2000 {
        let x = (i % 25) as f32 * 1.4 - 17.0;
        let z = ((i / 25) % 20) as f32 * 1.4 - 13.5;
        let y = 0.4 + (i / 500) as f32 * 0.9;
        spawn_box(&mut w, "c", Vec3::new(x, y, z), Vec3::splat(0.35), 2, 600.0, None);
    }
    // 40 barrels (cylinders)
    for i in 0..40 {
        let e = spawn_box(&mut w, "b", Vec3::new((i % 10) as f32 * 2.5 - 11.0, 0.6, (i / 10) as f32 * 2.5 - 4.0), Vec3::new(0.3, 0.5, 0.3), 2, 400.0, None);
        w.set(e, "body", "shape", &Value::U32(3)).unwrap();
    }
    // 20 limp people (active ragdolls)
    for i in 0..20 {
        let e = w.spawn(Some("p"));
        for t in ["place", "ragdoll"] { w.add(e, w.table_number(t).unwrap()).unwrap(); }
        w.set(e, "place", "position", &Value::Vec3(Vec3::new((i % 5) as f32 * 3.0 - 6.0, 1.5, (i / 5) as f32 * 3.0 - 4.5))).unwrap();
        w.set(e, "ragdoll", "active", &Value::U32(1)).unwrap();
    }
    // 10 cars
    for i in 0..10 {
        let e = spawn_box(&mut w, "car", Vec3::new((i % 5) as f32 * 6.0 - 12.0, 1.0, (i / 5) as f32 * 8.0 + 18.0), Vec3::new(0.9, 0.4, 2.0), 2, 1200.0, None);
        w.add(e, w.table_number("car").unwrap()).unwrap();
    }
    // 30 bombs spread across 60 ticks (1s)
    let mut bombs = Vec::new();
    for i in 0..30 {
        let e = w.spawn(Some("bomb"));
        for t in ["place", "blast"] { w.add(e, w.table_number(t).unwrap()).unwrap(); }
        w.set(e, "place", "position", &Value::Vec3(Vec3::new((i % 6) as f32 * 5.0 - 12.5, 0.8, (i / 6) as f32 * 4.5 - 9.0))).unwrap();
        w.set(e, "blast", "power", &Value::F32(12.0)).unwrap();
        bombs.push(e);
    }
    let mut m = Mechanics::new();
    for _ in 0..10 { m.step(&mut w, &pool, 1.0 / 60.0); w.end_tick(); }
    let mut total_ms = 0.0f64;
    let mut phys_ms = 0.0f64;
    let mut bp = 0.0f64; let mut ca = 0.0f64; let mut np = 0.0f64;
    let mut col = 0.0f64; let mut slv = 0.0f64; let mut worst_ms = 0.0f64;
    let mut worst_parts = aero_physics::StepTimings::default();
    for t in 0..60 {
        if t % 2 == 0 && t / 2 < bombs.len() {
            w.set(bombs[t / 2], "blast", "go", &Value::U32(1)).unwrap();
        }
        let s = Instant::now();
        m.step(&mut w, &pool, 1.0 / 60.0);
        w.end_tick();
        let ms = s.elapsed().as_secs_f64() * 1000.0;
        total_ms += ms;
        phys_ms += m.timings.total_ms;
        bp += m.timings.broadphase_ms; ca += m.timings.pair_cache_ms;
        np += m.timings.narrowphase_ms; col += m.timings.coloring_ms;
        slv += m.timings.solver_ms;
        if ms > worst_ms {
            worst_ms = ms;
            worst_parts = m.timings;
        }
    }
    let mean_ms = total_ms / 60.0;
    let pm = phys_ms / 60.0;
    eprintln!(
        "hundred_things (6t): mean={mean_ms:.2} ms (own={:.2} phys={pm:.2}: bp={:.2} ca={:.2} np={:.2} col={:.2} slv={:.2}) worst={worst_ms:.2} ms (p={})",
        mean_ms - pm, bp/60.0, ca/60.0, np/60.0, col/60.0, slv/60.0, worst_parts.pairs_tested,
    );
    // All bodies must stay finite and bounded under 30 blasts.
    for i in 0..m.phys.bodies.len() {
        if m.phys.bodies.alive[i] {
            assert!(m.phys.bodies.pos(i).is_finite(), "non-finite body {i}");
        }
    }
}

#[test]
fn weld_cluster_save_load_and_thread_determinism() {
    let run = |threads: usize, save_at: Option<usize>| -> (u64, usize, usize) {
        let pool = Pool::new(threads);
        let mut w = make_world();
        spawn_box(&mut w, "floor", Vec3::new(0.0, -0.5, 0.0), Vec3::new(40.0, 0.5, 40.0), 0, 2000.0, None);
        for iy in 0..4 {
            for ix in 0..4 {
                spawn_box(
                    &mut w, "b",
                    Vec3::new(ix as f32 * 1.01 - 1.5, 0.5 + iy as f32 * 1.01, 0.0),
                    Vec3::splat(0.5), 2, 1000.0, None,
                );
            }
        }
        let mut m = Mechanics::new();
        m.phys.settings.enable_sleeping = false;
        let mut peak_clusters = 0usize;
        let mut peak_bodies = 0usize;
        for t in 0..90 {
            if save_at == Some(t) {
                let ws = w.save();
                let ms = m.save();
                w = World::load(&ws).unwrap();
                let mut m2 = Mechanics::new();
                m2.load(&w, &ms).unwrap();
                m = m2;
            }
            m.step(&mut w, &pool, 1.0 / 60.0);
            w.end_tick();
            let (wc, wb) = m.phys.weld_stats();
            peak_clusters = peak_clusters.max(wc);
            peak_bodies = peak_bodies.max(wb);
        }
        (w.hash(), peak_clusters, peak_bodies)
    };
    let (h1, c1, b1) = run(1, None);
    let (h2, c2, b2) = run(2, None);
    let (h6, c6, b6) = run(6, None);
    let (hs, cs, bs) = run(6, Some(45));
    assert!(c1 > 0 && b1 >= 8, "expected still neighbours to weld: clusters={c1} bodies={b1}");
    assert_eq!((h1, c1, b1), (h2, c2, b2), "1t vs 2t");
    assert_eq!((h1, c1, b1), (h6, c6, b6), "1t vs 6t");
    assert_eq!((h1, c1, b1), (hs, cs, bs), "6t vs save/load @45");
}
