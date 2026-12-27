//! Additional unit tests (16..28) for `aero-minds`: ears falloff, custom occluder,
//! text BT parser, hot-swap BT live, built-in actions, malformed inputs, snapshot, 500-tick hash,
//! and multi-thread bit-identity.

use crate::tests::{new_world, pos_of, spawn_agent, spawn_static_box};
use crate::*;
use aero_jobs::Pool;
use aero_math::Vec3;
use aero_nav::BtValue;
use aero_script::Component;
use aero_world::{Entity, Value, World};

#[test]
fn ears_ignores_sound_beyond_radius() {
    let mut w = new_world();
    let guard = spawn_agent(&mut w, Vec3::ZERO, false);
    w.add(guard, w.table_number(Ears::NAME).unwrap()).unwrap();
    let far = spawn_agent(&mut w, Vec3::new(50.0, 0.0, 0.0), false);
    let mut m = Minds::new();
    m.emit_sound(far, Vec3::new(50.0, 0.0, 0.0), 10.0, 1.0, 0);
    m.step(&mut w, &Pool::new(1), 1.0 / 60.0);
    let ev_hears = w.texts.put("hears");
    assert!(w.events.last().iter().all(|e| e.kind != ev_hears));
}

#[test]
fn custom_ray_occluder_blocks_eyes() {
    let mut w = new_world();
    let guard = spawn_agent(&mut w, Vec3::ZERO, false);
    w.add(guard, w.table_number(Eyes::NAME).unwrap()).unwrap();
    let tgt = spawn_agent(&mut w, Vec3::new(0.0, 0.0, -5.0), false);
    w.add(tgt, w.table_number(SenseTag::NAME).unwrap()).unwrap();
    let mut m = Minds::new();
    m.step_with(&mut w, &Pool::new(1), 1.0 / 60.0, Some(&|_, _, _, _| false));
    let seeing = match w.get(guard, Eyes::NAME, "seeing").unwrap() { Value::U32(s) => s, _ => 1 };
    assert_eq!(seeing, 0);
}

#[test]
fn eyes_respects_sense_tag_mask() {
    let mut w = new_world();
    let guard = spawn_agent(&mut w, Vec3::ZERO, false);
    w.add(guard, w.table_number(Eyes::NAME).unwrap()).unwrap();
    w.set(guard, Eyes::NAME, "mask", &Value::U32(2)).unwrap();
    let tgt = spawn_agent(&mut w, Vec3::new(0.0, 0.0, -5.0), false);
    w.add(tgt, w.table_number(SenseTag::NAME).unwrap()).unwrap();
    w.set(tgt, SenseTag::NAME, "bits", &Value::U32(1)).unwrap();
    let mut m = Minds::new();
    m.step(&mut w, &Pool::new(1), 1.0 / 60.0);
    let seeing = match w.get(guard, Eyes::NAME, "seeing").unwrap() { Value::U32(s) => s, _ => 1 };
    assert_eq!(seeing, 0);
}

#[test]
fn bt_parser_accepts_all_constructs_and_comments() {
    let txt = "
        // patrol and engage
        selector(
            seq(?sees_target, cond(target_dist < 10.0), cooldown(1.5, !chase)),
            mseq(?heard_sound, !investigate),
            par(1, not(fail), repeat(2, wait)),
            until_ok(action(patrol))
        )
    ";
    let compiled = parse_bt_text(txt).unwrap();
    assert!(compiled.actions.contains(&"chase".to_string()));
    assert!(compiled.actions.contains(&"investigate".to_string()));
    assert!(compiled.actions.contains(&"patrol".to_string()));
}

#[test]
fn bt_parser_rejects_empty_garbage_and_excess_depth() {
    assert!(parse_bt_text("   ").is_err());
    assert!(parse_bt_text("seq()").is_err());
    assert!(parse_bt_text("seq(a, b").is_err());
    assert!(parse_bt_text("cooldown(-1.0, wait)").is_err());
    assert!(parse_bt_text("cond(x == NaN)").is_err());
    let deep = format!("{}wait{}", "invert(".repeat(40), ")".repeat(40));
    assert!(parse_bt_text(&deep).is_err());
}

#[test]
fn mind_drives_chase_on_sight_and_investigate_on_sound() {
    let mut w = new_world();
    spawn_static_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(12.0, 0.5, 12.0));
    let guard = spawn_agent(&mut w, Vec3::ZERO, true);
    w.add(guard, w.table_number(Eyes::NAME).unwrap()).unwrap();
    w.add(guard, w.table_number(Ears::NAME).unwrap()).unwrap();
    w.add(guard, w.table_number(Goal::NAME).unwrap()).unwrap();
    w.add(guard, w.table_number(Mind::NAME).unwrap()).unwrap();
    let tid = w.texts.put("sel(seq(?sees_target, !chase), seq(?heard_sound, !investigate), !idle)");
    w.set(guard, Mind::NAME, "tree", &Value::Text(tid)).unwrap();
    w.set(guard, Goal::NAME, "active", &Value::U32(0)).unwrap();

    let prey = spawn_agent(&mut w, Vec3::new(0.0, 0.0, -6.0), false);
    w.add(prey, w.table_number(SenseTag::NAME).unwrap()).unwrap();
    let mut m = Minds::new();
    let pool = Pool::new(1);
    m.flush_nav(&w, &pool);
    m.step(&mut w, &pool, 1.0 / 60.0);
    let gt = match w.get(guard, Goal::NAME, "target").unwrap() { Value::Entity(e) => e, _ => Entity::NONE };
    assert_eq!(gt, prey, "mind did not switch Goal.target to seen prey");

    // Hide prey, emit sound -> mind switches to investigate!
    w.set(prey, "place", "position", &Value::Vec3(Vec3::new(0.0, 0.0, 10.0))).unwrap();
    w.set(guard, Eyes::NAME, "memory_time", &Value::F32(0.01)).unwrap();
    for _ in 0..5 { m.step(&mut w, &pool, 1.0 / 60.0); }
    m.emit_sound(prey, Vec3::new(4.0, 0.0, 2.0), 20.0, 1.0, 0);
    m.step(&mut w, &pool, 1.0 / 60.0);
    let act = match w.get(guard, Mind::NAME, "action").unwrap() {
        Value::Text(t) => t, _ => aero_world::Text(0),
    };
    assert_eq!(w.texts.get(act), "investigate");
}

#[test]
fn mind_hot_reloads_text_tree_at_runtime() {
    let mut w = new_world();
    let a = spawn_agent(&mut w, Vec3::ZERO, false);
    w.add(a, w.table_number(Mind::NAME).unwrap()).unwrap();
    let t1 = w.texts.put("action(patrol)");
    w.set(a, Mind::NAME, "tree", &Value::Text(t1)).unwrap();
    let mut m = Minds::new();
    m.step(&mut w, &Pool::new(1), 1.0 / 60.0);
    let act1 = match w.get(a, Mind::NAME, "action").unwrap() {
        Value::Text(t) => t, _ => aero_world::Text(0),
    };
    assert_eq!(w.texts.get(act1), "patrol");
    let t2 = w.texts.put("action(flee)");
    w.set(a, Mind::NAME, "tree", &Value::Text(t2)).unwrap();
    m.step(&mut w, &Pool::new(1), 1.0 / 60.0);
    let act2 = match w.get(a, Mind::NAME, "action").unwrap() {
        Value::Text(t) => t, _ => aero_world::Text(0),
    };
    assert_eq!(w.texts.get(act2), "flee");
}

#[test]
fn mind_reports_failure_for_bad_tree_text_safely() {
    let mut w = new_world();
    let a = spawn_agent(&mut w, Vec3::ZERO, false);
    w.add(a, w.table_number(Mind::NAME).unwrap()).unwrap();
    let bad = w.texts.put("selector(unclosed");
    w.set(a, Mind::NAME, "tree", &Value::Text(bad)).unwrap();
    let mut m = Minds::new();
    m.step(&mut w, &Pool::new(1), 1.0 / 60.0);
    let st = match w.get(a, Mind::NAME, "status").unwrap() { Value::U32(s) => s, _ => 99 };
    assert_eq!(st, 1);
}

#[test]
fn blackboard_helpers_read_and_write() {
    let mut w = new_world();
    let a = spawn_agent(&mut w, Vec3::ZERO, false);
    w.add(a, w.table_number(Mind::NAME).unwrap()).unwrap();
    let t = w.texts.put("seq(?custom_flag, !custom_act)");
    w.set(a, Mind::NAME, "tree", &Value::Text(t)).unwrap();
    let mut m = Minds::new();
    m.step(&mut w, &Pool::new(1), 1.0 / 60.0);
    m.blackboard_set(a, "custom_flag", BtValue::Bool(true));
    assert_eq!(m.blackboard_get(a, "custom_flag"), Some(BtValue::Bool(true)));
    m.step(&mut w, &Pool::new(1), 1.0 / 60.0);
    let act = match w.get(a, Mind::NAME, "action").unwrap() { Value::Text(x) => x, _ => aero_world::Text(0) };
    assert_eq!(w.texts.get(act), "custom_act");
}

#[test]
fn hostile_nan_goal_and_dt_are_safe() {
    let mut w = new_world();
    let a = spawn_agent(&mut w, Vec3::ZERO, true);
    w.add(a, w.table_number(Goal::NAME).unwrap()).unwrap();
    let pt = w.table_number("place").unwrap();
    let gt = w.table_number(Goal::NAME).unwrap();
    let pr = w.tables()[pt].row_of(a.index).unwrap();
    let ps = w.tables()[pt].stride();
    w.tables_mut()[pt].words_mut()[pr * ps] = f32::NAN.to_bits();
    w.tables_mut()[pt].words_mut()[pr * ps + 2] = f32::INFINITY.to_bits();
    let gr = w.tables()[gt].row_of(a.index).unwrap();
    let gs = w.tables()[gt].stride();
    let po = w.tables()[gt].schema().fields.iter()
        .find(|f| f.name == "position").unwrap().offset as usize / 4;
    let so = w.tables()[gt].schema().fields.iter()
        .find(|f| f.name == "speed").unwrap().offset as usize / 4;
    w.tables_mut()[gt].words_mut()[gr * gs + po] = f32::NEG_INFINITY.to_bits();
    w.tables_mut()[gt].words_mut()[gr * gs + po + 2] = f32::NAN.to_bits();
    w.tables_mut()[gt].words_mut()[gr * gs + so] = f32::NAN.to_bits();
    let mut m = Minds::new();
    m.step(&mut w, &Pool::new(1), f32::NAN);
    m.step(&mut w, &Pool::new(1), -1.0);
    m.step(&mut w, &Pool::new(1), 1.0 / 60.0);
}

#[test]
fn snapshot_rejects_corrupted_bytes_atomically() {
    let mut w = new_world();
    spawn_static_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(6.0, 0.5, 6.0));
    let mut m = Minds::new();
    m.flush_nav(&w, &Pool::new(1));
    let mut bytes = m.save();
    let last = bytes.len() - 1;
    bytes[last] ^= 0x55;
    assert!(m.load(&w, &bytes).is_err());
    assert!(m.nav.poly_count() > 0);
}

#[test]
fn save_load_500_ticks_exact_hash_and_thread_identity() {
    let setup = || -> (World, Minds) {
        let mut w = new_world();
        spawn_static_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(12.0, 0.5, 12.0));
        spawn_static_box(&mut w, Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.5, 1.0, 3.0));
        let bt = w.texts.put("sel(seq(?sees_target, !chase), seq(?heard_sound, !investigate), !wait)");
        for i in 0..10 {
            let a = spawn_agent(&mut w, Vec3::new(-5.0, 0.0, (i as f32 - 5.0) * 1.4), false);
            w.add(a, w.table_number(Goal::NAME).unwrap()).unwrap();
            w.add(a, w.table_number(Eyes::NAME).unwrap()).unwrap();
            w.add(a, w.table_number(Ears::NAME).unwrap()).unwrap();
            w.add(a, w.table_number(Mind::NAME).unwrap()).unwrap();
            w.set(a, Goal::NAME, "position",
                &Value::Vec3(Vec3::new(5.0, 0.0, (i as f32 - 5.0) * 1.4))).unwrap();
            w.set(a, Mind::NAME, "tree", &Value::Text(bt)).unwrap();
        }
        let target = spawn_agent(&mut w, Vec3::new(4.0, 0.0, 0.0), false);
        w.add(target, w.table_number(SenseTag::NAME).unwrap()).unwrap();
        (w, Minds::new())
    };
    let (mut w1, mut m1) = setup();
    let p1 = Pool::new(1);
    m1.flush_nav(&w1, &p1);
    for _ in 0..30 { m1.step(&mut w1, &p1, 1.0 / 60.0); w1.end_tick(); }
    let ws = w1.save();
    let ms = m1.save();
    let mut w2 = World::load(&ws).unwrap();
    let mut m2 = Minds::new();
    m2.load(&w2, &ms).unwrap();
    let p6 = Pool::new(6);
    for _ in 0..500 {
        m1.step(&mut w1, &p1, 1.0 / 60.0); w1.end_tick();
        m2.step(&mut w2, &p6, 1.0 / 60.0); w2.end_tick();
    }
    assert_eq!(w1.hash(), w2.hash());
}

#[test]
fn goal_removal_cleans_up_slot_map_safely() {
    let mut w = new_world();
    spawn_static_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(8.0, 0.5, 8.0));
    let a = spawn_agent(&mut w, Vec3::new(-2.0, 0.0, 0.0), false);
    let b = spawn_agent(&mut w, Vec3::new(2.0, 0.0, 0.0), false);
    let gt = w.table_number(Goal::NAME).unwrap();
    w.add(a, gt).unwrap(); w.add(b, gt).unwrap();
    let mut m = Minds::new();
    m.flush_nav(&w, &Pool::new(1));
    m.step(&mut w, &Pool::new(1), 1.0 / 60.0);
    assert!(w.despawn(a));
    m.step(&mut w, &Pool::new(1), 1.0 / 60.0);
    assert_eq!(m.goal_slots.len(), 1);
    assert_eq!(m.goal_slots[0].entity, b);
    // The last goal goes away, and later the same entity gets a new one.
    w.remove(b, gt);
    m.step(&mut w, &Pool::new(1), 1.0 / 60.0);
    w.add(b, gt).unwrap();
    m.step(&mut w, &Pool::new(1), 1.0 / 60.0);
    assert_eq!(m.goal_slots.len(), 1);
}

/// Nothing is built yet where the way leads: only the straight line is looked at first.
#[test]
fn finds_the_long_way_around_and_gives_up_where_there_is_none() {
    let mut w = new_world();
    spawn_static_box(&mut w, Vec3::new(0.0, -0.5, 0.0), Vec3::new(60.0, 0.5, 60.0));
    spawn_static_box(&mut w, Vec3::new(0.0, 1.5, 4.0), Vec3::new(0.5, 1.5, 20.0));
    // A yard without a gate.
    for (at, half) in [((40.0, -6.0), (6.5, 0.5)), ((40.0, 6.0), (6.5, 0.5)), ((34.0, 0.0), (0.5, 6.5)), ((46.0, 0.0), (0.5, 6.5))] {
        spawn_static_box(&mut w, Vec3::new(at.0, 1.5, at.1), Vec3::new(half.0, 1.5, half.1));
    }
    let mut goes = |from: Vec3, to: Vec3| {
        let who = spawn_agent(&mut w, from, false);
        w.add(who, w.table_number(Goal::NAME).unwrap()).unwrap();
        w.set(who, Goal::NAME, "position", &Value::Vec3(to)).unwrap();
        w.set(who, Goal::NAME, "speed", &Value::F32(8.0)).unwrap();
        who
    };
    let around = goes(Vec3::new(-6.0, 0.0, 4.0), Vec3::new(6.0, 0.0, 4.0));
    let never = goes(Vec3::new(20.0, 0.0, 0.0), Vec3::new(40.0, 0.0, 0.0));
    let (mut m, pool) = (Minds::new(), Pool::new(1));
    for _ in 0..900 { m.step(&mut w, &pool, 1.0 / 60.0); }
    let state = |who| match w.get(who, Goal::NAME, "state").unwrap() { Value::U32(s) => s, _ => 99 };
    assert_eq!((state(around), state(never)), (STATE_ARRIVED, STATE_STUCK), "{:?} {:?}", pos_of(&w, around), pos_of(&w, never));
    assert!(pos_of(&w, around).x > 4.0);
}
