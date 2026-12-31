use super::*;
use aero_math::Quat;
use aero_render::Shape;
use aero_script::abi::RayHit;
use aero_script::Component;
use aero_world::World;

#[test]
fn reverse_wrap_pause_and_finish() {
    let mut a = Animator::start();
    a.speed = -1.0;
    assert_eq!(advance(&a, 1.0, 0.25), (0.75, 0));
    a.looping = 0;
    assert_eq!(advance(&a, 1.0, 0.25), (0.0, 1));
    a.time = 0.75;
    a.speed = 0.0;
    assert_eq!(advance(&a, 1.0, 1.0), (0.75, 0));
    a.speed = 2.0;
    assert_eq!(advance(&a, 1.0, 0.25), (1.0, 1));
}

#[test]
fn reverse_keeps_both_cursors_and_complements_the_weight() {
    let mut a = Animator::start();
    a.active_shape = Text(10);
    a.active = Text(1);
    a.previous = Text(2);
    a.clip = Text(2);
    a.time = 0.25;
    a.previous_time = 1.5;
    a.blend = 2.0;
    a.blend_elapsed = 0.5;
    select_clip(&mut a, Text(10), 3.0, true);
    assert_eq!((a.active, a.previous), (Text(2), Text(1)));
    assert_eq!((a.time, a.previous_time, a.blend_elapsed), (1.5, 0.25, 1.5));
    a.clip = Text(1);
    select_clip(&mut a, Text(10), 0.75, true);
    assert_eq!((a.time, a.previous_time, a.blend_elapsed), (0.25, 1.5, 0.5));
}

#[test]
fn pending_switch_can_be_replaced_cancelled_or_cut() {
    let mut a = Animator::start();
    a.active_shape = Text(10);
    a.active = Text(1);
    a.previous = Text(2);
    a.blend_elapsed = 0.05;
    a.time = 0.75;
    for id in [3, 4, 1, 5] {
        a.clip = Text(id);
        select_clip(&mut a, Text(10), 2.0, true);
        assert_eq!((a.active, a.previous, a.time), (Text(1), Text(2), 0.75));
    }
    a.blend = 0.0;
    select_clip(&mut a, Text(10), 2.0, true);
    assert_eq!((a.active, a.time), (Text(5), 0.0));
    a.blend = 1.0;
    a.speed = -1.0;
    select_clip(&mut a, Text(11), 3.5, true);
    assert_eq!((a.previous, a.active_shape, a.time), (Text(0), Text(11), 3.5));
}

/// How much of each clip is seen: older, previous, active.
fn seen(a: &Animator) -> [(Text, f32); 3] {
    let share = if a.previous.0 != 0 { a.blend_elapsed / a.blend } else { 1.0 };
    let below = if a.older.0 != 0 { a.older_share } else { 1.0 };
    [(a.older, (1.0 - share) * (1.0 - below)), (a.previous, (1.0 - share) * below), (a.active, share)]
}

#[test]
fn a_third_clip_begins_at_once_from_what_is_shown() {
    let mut a = Animator::start();
    (a.active_shape, a.blend) = (Text(10), 0.4);
    (a.active, a.previous) = (Text(1), Text(2));
    (a.time, a.previous_time, a.blend_elapsed) = (0.7, 1.9, 0.1);
    a.clip = Text(3);
    select_clip(&mut a, Text(10), 2.0, false);
    assert_eq!((a.active, a.previous, a.older, a.time), (Text(3), Text(1), Text(2), 0.0));
    assert_eq!((a.previous_time, a.older_time), (0.7, 1.9));
    // Nothing jumps: the first two are seen as much as before.
    let shown = seen(&a);
    assert!((shown[0].1 - 0.75).abs() < 1e-5 && (shown[1].1 - 0.25).abs() < 1e-5 && shown[2].1 == 0.0, "{shown:?}");
    // A fourth takes the place of the one that is seen least.
    a.blend_elapsed = 0.2;
    a.clip = Text(4);
    select_clip(&mut a, Text(10), 2.0, false);
    let shown = seen(&a);
    assert_eq!((a.active, a.previous, a.older), (Text(4), Text(3), Text(2)));
    assert!((shown[0].1 + shown[1].1 - 1.0).abs() < 1e-5 && (shown[1].1 / shown[0].1 - 0.5 / 0.375).abs() < 1e-3, "{shown:?}");
}

#[test]
fn layers_fade_into_each_other() {
    let mut a = Animator::start();
    (a.layer_clip, a.layer_blend) = (Text(1), 0.2);
    let dt = 0.05;
    assert!(select_layer(&mut a, dt));
    assert_eq!((a.layer_active, a.layer_previous, a.layer_elapsed), (Text(1), Text(0), dt));
    (0..4).for_each(|_| drop(select_layer(&mut a, dt)));
    a.layer_time = 0.6;
    select_layer(&mut a, dt);
    // The script changes clip and time together.
    (a.layer_clip, a.layer_time) = (Text(2), 0.0);
    select_layer(&mut a, dt);
    assert_eq!((a.layer_active, a.layer_previous, a.layer_previous_time), (Text(2), Text(1), 0.6));
    (0..4).for_each(|_| drop(select_layer(&mut a, dt)));
    assert_eq!(a.layer_previous, Text(0));
    assert!(!select_layer(&mut a, dt), "nothing left to do");
}

struct StepFloor(f32);

impl System for StepFloor {
    fn name(&self) -> &'static str { "step_floor" }
    fn step(&mut self, _: &mut World, _: &Around) {}
    fn ray(&self, ask: &RayAsk) -> Option<RayHit> {
        let y = if ask.from.x < 0.0 { self.0 } else { 0.0 };
        let dist = ask.from.y - y;
        (dist >= 0.0 && dist <= ask.reach).then(|| RayHit {
            entity: Entity::NONE,
            point: Vec3::new(ask.from.x, y, ask.from.z),
            normal: Vec3::Y,
            distance: dist,
        })
    }
}

fn make_world(count: usize) -> (World, Library) {
    let mut world = World::new();
    for s in aero_script::engine_schemas() {
        world.define(s).unwrap();
    }
    let lib = Library::default();
    let shape = make_test_humanoid();
    lib.put("humanoid", &shape).unwrap();
    let t_place = world.table_number("place").unwrap();
    let t_model = world.table_number("model").unwrap();
    let t_walker = world.table_number("walker").unwrap();
    let t_loco = world.table_number("locomotion").unwrap();
    let shape_id = world.texts.put("humanoid");
    for i in 0..count {
        let name = format!("h{i}");
        let e = world.spawn(Some(&name));
        for t in [t_place, t_model, t_walker, t_loco] {
            world.add(e, t).unwrap();
        }
        world.set(e, "place", "position", &Value::Vec3(Vec3::new((i % 20) as f32 * 2.0, 0.9, (i / 20) as f32 * 2.0))).unwrap();
        world.set(e, "model", "shape", &Value::Text(shape_id)).unwrap();
        world.set(e, "walker", "velocity", &Value::Vec3(Vec3::new(0.0, 0.0, -2.0))).unwrap();
        world.set(e, "walker", "grounded", &Value::U32(1)).unwrap();
    }
    (world, lib)
}

fn make_test_humanoid() -> Shape {
    let mut out = Shape { has_morphs: true, ..Shape::default() };
    for bone in 0..11u16 {
        let y = -0.9 + bone as f32 * 0.15;
        let base = out.positions.len() as u32;
        out.positions.extend([
            Vec3::new(-0.05, y, 0.0),
            Vec3::new(0.05, y, 0.0),
            Vec3::new(0.0, y + 0.1, 0.0),
        ]);
        out.normals.extend([Vec3::Z; 3]);
        out.uvs.extend([aero_math::Vec2::ZERO; 3]);
        out.colors.extend([aero_math::Vec4::ONE; 3]);
        out.joints.extend([[bone, 0, 0, 0]; 3]);
        out.weights.extend([aero_math::Vec4::new(1.0, 0.0, 0.0, 0.0); 3]);
        out.triangles.push([base, base + 1, base + 2]);
    }
    out
}

#[test]
fn deterministic_across_1_2_6_threads_and_save_load() {
    let run = |threads: usize, save_at: Option<usize>| {
        let (mut world, lib) = make_world(24);
        let mut pb = Playback::new(lib.clone());
        let pool = Pool::new(threads);
        for tick in 0..20 {
            if save_at == Some(tick) {
                let state = pb.save();
                let mut pb2 = Playback::new(lib.clone());
                pb2.load(&world, &state).unwrap();
                pb = pb2;
            }
            pb.step(&mut world, &Around::alone(&pool, 1.0 / 60.0));
            world.end_tick();
        }
        let mut phases = Vec::new();
        for i in 0..24 {
            let e = world.find(&format!("h{i}")).unwrap();
            let Value::F32(p) = world.get(e, "locomotion", "phase").unwrap() else { panic!() };
            phases.push(p.to_bits());
        }
        phases
    };
    let p1 = run(1, None);
    let p2 = run(2, None);
    let p6 = run(6, None);
    let ps = run(2, Some(10));
    assert_eq!(p1, p2, "1 vs 2 threads differ");
    assert_eq!(p1, p6, "1 vs 6 threads differ");
    assert_eq!(p1, ps, "save/load mid-walk differs");
}

#[test]
fn foot_ik_layers_springs_and_hand_attachment() {
    let (mut world, lib) = make_world(1);
    let hero = world.find("h0").unwrap();
    world.set(hero, "place", "position", &Value::Vec3(Vec3::new(0.0, 0.9, 0.0))).unwrap();
    let t_anim = world.table_number("animator").unwrap();
    let t_spring = world.table_number("spring_bone").unwrap();
    world.add(hero, t_anim).unwrap();
    world.add(hero, t_spring).unwrap();
    let wave = world.texts.put("wave");
    let mask = world.texts.put("upper_arm_r");
    let hit = world.texts.put("hit");
    let tail = world.texts.put("upper_arm_l*3 head*1 thigh_r*2 nothing*2");
    world.set(hero, "animator", "layer_clip", &Value::Text(wave)).unwrap();
    world.set(hero, "animator", "layer_mask", &Value::Text(mask)).unwrap();
    world.set(hero, "animator", "additive_clip", &Value::Text(hit)).unwrap();
    world.set(hero, "animator", "additive_time", &Value::F32(0.1)).unwrap();
    world.set(hero, "spring_bone", "joint", &Value::Text(tail)).unwrap();

    // Sword attached to hero's right hand.
    let sword = world.spawn(Some("sword"));
    let t_place = world.table_number("place").unwrap();
    world.add(sword, t_place).unwrap();
    let hand_r = world.texts.put("hand_r");
    world.set(sword, "place", "parent", &Value::Entity(hero)).unwrap();
    world.set(sword, "place", "joint", &Value::Text(hand_r)).unwrap();
    world.set(sword, "place", "rotation", &Value::Quat(Quat::IDENTITY)).unwrap();

    let mut pb = Playback::new(lib.clone());
    let pool = Pool::new(2);
    let earlier: Vec<Box<dyn System>> = vec![Box::new(StepFloor(-0.18))];
    for _ in 0..4 {
        pb.step(&mut world, &Around::after(&earlier, &pool, 1.0 / 60.0));
        world.end_tick();
    }
    let hand_world = lib.child_place(sword, 1.0).expect("hand socket resolved");
    assert!(hand_world.position.y > 0.5 && hand_world.position.is_finite(), "hand={:?}", hand_world.position);
    let springs = pb.springs.get(&hero.index).expect("spring chains not stepped").clone();
    assert_eq!(springs.chains.iter().map(|c| c[0].len()).collect::<Vec<_>>(), [3, 1, 2]);
    let mut bytes = Vec::new();
    springs.save(&mut bytes);
    let mut words = bytes.chunks(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]));
    assert_eq!(Springs::load(|| words.next().ok_or("too short".to_string())).unwrap(), springs);
    // Scripts, sounds and effects find it at the same place, and so does what hangs on the sword.
    let place = |e: Entity| aero_script::placed(&world, e.index).unwrap();
    assert!(place(sword).position.distance(hand_world.position) < 1e-4);
    assert_eq!(pb.joint(&world, hero, "Hand.R").is_some(), world.joints.of(hero, "hand_r").is_some());
    let tip = Place { position: Vec3::X, parent: sword, ..Place::start() };
    assert!(aero_script::in_world(&world, &tip).position.distance(hand_world.point(Vec3::X)) < 1e-4);
    assert!(aero_script::hangs_on_joint(&world, &tip) && !aero_script::hangs_on_joint(&world, &place(hero)));
    // A saved world still knows, so that scripts decide the same.
    let back = World::load(&world.save()).unwrap();
    assert_eq!(aero_script::placed(&back, sword.index).map(|p| p.position), Some(place(sword).position));
}

/// A chain feels that its figure starts, and forgets it while the figure goes on evenly.
#[test]
fn springs_feel_the_figure_move() {
    let far = |speed: f32, feels: f32| {
        let (mut world, lib) = make_world(1);
        let hero = world.find("h0").unwrap();
        world.add(hero, world.table_number("spring_bone").unwrap()).unwrap();
        let joint = world.texts.put("upper_arm_l*3");
        for (field, value) in [("joint", Value::Text(joint)), ("gravity", Value::F32(0.0)), ("wind", Value::F32(0.0)), ("feels", Value::F32(feels)), ("stiffness", Value::F32(120.0))] {
            world.set(hero, "spring_bone", field, &value).unwrap();
        }
        let mut pb = Playback::new(lib);
        let pool = Pool::new(1);
        let mut out = Vec::new();
        for tick in 0..240 {
            // It starts after a second.
            let along = (tick as f32 - 60.0).max(0.0) * speed / 60.0;
            world.set(hero, "place", "position", &Value::Vec3(Vec3::new(0.0, 0.9, -along))).unwrap();
            pb.step(&mut world, &Around::alone(&pool, 1.0 / 60.0));
            world.end_tick();
            out.push(world.joints.of(hero, "hand_l").unwrap().position.z);
        }
        out
    };
    let (still, moved, numb) = (far(0.0, 1.0), far(1.0, 1.0), far(1.0, 0.0));
    let most = |a: &[f32]| a.iter().zip(&still).map(|(a, b)| a - b).fold(0.0, f32::max);
    assert!(most(&moved[60..90]) > 0.01, "the hand stays behind: {}", most(&moved[60..90]));
    assert!(most(&moved[60..90]) > most(&numb[60..90]) * 1.5);
}

#[test]
fn bench_200_walking_humanoids() {
    let (mut world, lib) = make_world(200);
    let mut pb = Playback::new(lib);
    let pool = Pool::new(6);
    for _ in 0..5 {
        pb.step(&mut world, &Around::alone(&pool, 1.0 / 60.0));
        world.end_tick();
    }
    let started = std::time::Instant::now();
    let ticks = 30;
    for _ in 0..ticks {
        pb.step(&mut world, &Around::alone(&pool, 1.0 / 60.0));
        world.end_tick();
    }
    let ms = started.elapsed().as_secs_f64() * 1000.0 / ticks as f64;
    eprintln!("200 walking humanoids (6 threads): {ms:.3} ms/tick");
    assert!(ms < 20.0, "unexpectedly slow debug tick: {ms:.3} ms");
}

#[test]
fn custom_humanoid_and_quadruped_register_and_tick() {
    let mut world = World::new();
    for s in aero_script::engine_schemas() {
        world.define(s).unwrap();
    }
    let lib = Library::default();
    let mut pb = Playback::new(lib.clone());

    let t_place = world.table_number("place").unwrap();
    let t_model = world.table_number("model").unwrap();
    let t_walker = world.table_number("walker").unwrap();
    let t_loco = world.table_number("locomotion").unwrap();

    for (name, spec, speed, y) in [
        ("woman", "humanoid height 1.8 build 0.6 female shirt #234 trousers #333 hair short #211 skin 0.4", 1.6, 0.9),
        ("dog", "quadruped dog height 0.6 coat #853", 2.5, 0.0),
        ("horse", "quadruped horse height 1.6 coat #532", 6.0, 0.0),
    ] {
        let e = world.spawn(Some(name));
        for t in [t_place, t_model, t_walker, t_loco] {
            world.add(e, t).unwrap();
        }
        let sid = world.texts.put(spec);
        world.set(e, "place", "position", &Value::Vec3(Vec3::new(0.0, y, 0.0))).unwrap();
        world.set(e, "model", "shape", &Value::Text(sid)).unwrap();
        world.set(e, "walker", "velocity", &Value::Vec3(Vec3::new(0.0, 0.0, -speed))).unwrap();
        world.set(e, "walker", "grounded", &Value::U32(1)).unwrap();
    }

    let pool = Pool::new(2);
    pb.step(&mut world, &Around::alone(&pool, 1.0 / 60.0));
    world.end_tick();
    assert!(lib.has("quadruped dog height 0.6 coat #853"));
    assert!(lib.has("quadruped horse height 1.6 coat #532"));
    let dog = world.find("dog").unwrap();
    let Value::F32(dp) = world.get(dog, "locomotion", "phase").unwrap() else { panic!() };
    assert!(dp > 0.0, "dog phase did not advance");
}

#[test]
fn round7_async_worker_build_moves_and_help_words() {
    let help = crate::models::SHAPE_HELP;
    for word in ["female", "age", "face", "hair", "beard", "belt", "armour", "horse", "deer", "key=value"] {
        assert!(help.contains(word), "help shape missing '{word}'");
    }

    let mut world = World::new();
    for s in aero_script::engine_schemas() {
        world.define(s).unwrap();
    }
    let lib = Library::default();
    let mut pb = Playback::with_waits(lib.clone(), false, "../../motions".into());
    let e = world.spawn(Some("lady"));
    for name in ["place", "model", "animator"] {
        world.add(e, world.table_number(name).unwrap()).unwrap();
    }
    let spec = "humanoid female age=60 hair=grey coat=brown face=3";
    let sid = world.texts.put(spec);
    let slash = world.texts.put("slash1");
    world.set(e, "model", "shape", &Value::Text(sid)).unwrap();
    world.set(e, "animator", "clip", &Value::Text(slash)).unwrap();
    world.set(e, "animator", "looping", &Value::U32(0)).unwrap();

    let pool = Pool::new(2);
    let t0 = std::time::Instant::now();
    pb.step(&mut world, &Around::alone(&pool, 1.0 / 60.0));
    world.end_tick();
    let first_ms = t0.elapsed().as_secs_f64() * 1000.0;
    assert!(lib.has(spec), "stand-in must register immediately");
    eprintln!("first non-blocking frame (stand-in + enqueue worker): {first_ms:.2} ms");

    // Wait briefly for worker to finish building high-res textured multi-material model.
    let mut upgraded = false;
    // Others may use the processor too.
    for _ in 0..2000 {
        pb.step(&mut world, &Around::alone(&pool, 1.0 / 60.0));
        world.end_tick();
        if let Ok(Some(m)) = lib.get(spec, false) {
            if m.cooked.materials().len() >= 3 {
                upgraded = true;
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    assert!(upgraded, "worker should upgrade stand-in to textured multi-material model");

    // One-shot move `slash1` (1.3 s as it was recorded) completes and sets `ended = 1`.
    for _ in 0..90 {
        pb.step(&mut world, &Around::alone(&pool, 1.0 / 60.0));
        world.end_tick();
    }
    let Value::U32(ended) = world.get(e, "animator", "ended").unwrap() else { panic!() };
    assert_eq!(ended, 1, "slash1 one-shot should finish with ended=1");
}

#[test]
fn cloth_goes_on_the_same_after_loading_and_on_any_number_of_threads() {
    let run = |threads: usize, save_at: Option<usize>| {
        let (mut world, lib) = make_world(6);
        let words = world.texts.put("humanoid female gown=navy hair=tail cape=red");
        for i in 0..6 {
            let e = world.find(&format!("h{i}")).unwrap();
            world.set(e, "model", "shape", &Value::Text(words)).unwrap();
        }
        let mut pb = Playback::new(lib.clone());
        let pool = Pool::new(threads);
        for tick in 0..24u32 {
            if save_at == Some(tick as usize) {
                let state = pb.save();
                pb = Playback::new(lib.clone());
                pb.load(&world, &state).unwrap();
                assert_eq!(pb.save(), state);
            }
            for i in 0..6 {
                let e = world.find(&format!("h{i}")).unwrap();
                let at = Vec3::new(i as f32 * 2.0, 0.9, -2.0 * tick as f32 / 60.0);
                world.set(e, "place", "position", &Value::Vec3(at)).unwrap();
            }
            pb.step(&mut world, &Around::alone(&pool, 1.0 / 60.0));
            world.end_tick();
        }
        assert_eq!(pb.hangs.len(), 6);
        pb.save()
    };
    let one = run(1, None);
    assert!(one == run(4, None), "threads differ");
    assert!(one == run(2, Some(11)), "loading differs");
}

/// Somebody who sits down, sits, gets up and waves, with all bones after each tick. Its clips are asked for at those ticks.
fn acts(asks: &[(usize, &str)], ticks: usize) -> (Vec<String>, Vec<Vec<Vec3>>, World) {
    let (mut world, lib) = make_world(1);
    let e = world.find("h0").unwrap();
    world.add(e, world.table_number("animator").unwrap()).unwrap();
    world.set(e, "walker", "velocity", &Value::Vec3(Vec3::ZERO)).unwrap();
    let mut pb = Playback::new(lib.clone());
    let pool = Pool::new(2);
    let (mut active, mut bones) = (Vec::new(), Vec::new());
    for tick in 0..ticks {
        for (_, clip) in asks.iter().filter(|a| a.0 == tick) {
            let clip = world.texts.put(clip);
            world.set(e, "animator", "clip", &Value::Text(clip)).unwrap();
        }
        pb.step(&mut world, &Around::alone(&pool, 1.0 / 60.0));
        world.end_tick();
        let a = *row_of::<Animator>(&world, e.index).unwrap();
        active.push(world.texts.get(a.active).to_string());
        let (skeleton, _) = aero_anim::humanoid_skeleton();
        bones.push(lib.pose_of(e).unwrap().iter().zip(&skeleton.bind_model).map(|(p, bind)| p.point(bind.position)).collect());
    }
    (active, bones, world)
}

#[test]
fn people_sit_down_before_they_sit_and_get_up_before_they_wave() {
    let (active, bones, _) = acts(&[(20, "sit"), (200, "wave")], 330);
    let mut order: Vec<&str> = active.iter().map(String::as_str).collect();
    order.dedup();
    assert_eq!(order, ["", "sit_in", "sit", "sit_out", "wave"]);
    let hips = |tick: usize| bones[tick][aero_anim::H_PELVIS].y;
    assert!(hips(190) < hips(10) - 0.35 && hips(320) > hips(10) - 0.06, "{} {} {}", hips(10), hips(190), hips(320));
    for tick in 1..bones.len() {
        for (bone, (a, b)) in bones[tick - 1].iter().zip(&bones[tick]).take(aero_anim::MOVED).enumerate() {
            assert!((*b - *a).length() < 0.14, "bone {bone} jumps {} m in tick {tick}, {}", (*b - *a).length(), active[tick]);
        }
    }
    // Whoever changes its mind while it sits down gets up again, and then has nothing to do.
    let (active, _, world) = acts(&[(0, "sit"), (60, "")], 200);
    let mut order: Vec<&str> = active.iter().map(String::as_str).collect();
    order.dedup();
    assert_eq!(order, ["sit_in", "sit_out", ""]);
    let a = row_of::<Animator>(&world, world.find("h0").unwrap().index).unwrap();
    assert_eq!((a.time, a.ended, a.previous), (0.0, 0, Text(0)));
}

#[test]
fn a_move_that_nobody_has_is_told_once() {
    let (mut world, lib) = make_world(1);
    let e = world.find("h0").unwrap();
    world.add(e, world.table_number("animator").unwrap()).unwrap();
    let (clip, shape) = (world.texts.put("wavee"), world.texts.put("humanoid seed=1"));
    world.set(e, "animator", "clip", &Value::Text(clip)).unwrap();
    world.set(e, "model", "shape", &Value::Text(shape)).unwrap();
    let mut pb = Playback::new(lib);
    let pool = Pool::new(1);
    let mut told = Vec::new();
    for _ in 0..3 {
        pb.step(&mut world, &Around::alone(&pool, 1.0 / 60.0));
        world.end_tick();
        told.extend(pb.troubles(&world));
    }
    assert!(told.len() == 1 && told[0].contains("wavee"), "{told:?}");
}

#[test]
fn who_has_struck_stands_again() {
    let (_, bones, world) = acts(&[(10, "punch")], 140);
    let hand = |tick: usize| -bones[tick][aero_anim::H_HAND_L].z;
    let farthest = (10..60).map(hand).fold(0.0, f32::max);
    assert!(farthest > hand(5) + 0.35 && hand(139) < hand(5) + 0.15, "{} {farthest} {}", hand(5), hand(139));
    // It doesn't strike again by itself, although it was asked to loop.
    let a = row_of::<Animator>(&world, world.find("h0").unwrap().index).unwrap();
    assert_eq!((a.looping, a.ended), (1, 1));
}

/// Somebody with stiff limbs who sways a bit for two seconds.
fn recording() -> String {
    let joint = |name: &str, x: f32, y: f32, inner: String| {
        let end = if inner.is_empty() { "End Site\n{\nOFFSET 0 1 0\n}\n".to_string() } else { inner };
        format!("JOINT {name}\n{{\nOFFSET {x} {y} {}\nCHANNELS 3 Yrotation Xrotation Zrotation\n{end}}}\n", if name.ends_with("Toe") { 15 } else { 0 })
    };
    let chain = |side: &str, s: f32, parts: &[(&str, f32, f32)]| parts.iter().rev().fold(String::new(), |inner, (name, x, y)| joint(&format!("{side}{name}"), x * s, *y, inner));
    let arm = |side, s| chain(side, s, &[("Collar", 3.0, 15.0), ("Shoulder", 15.0, 0.0), ("Elbow", 28.0, 0.0), ("Wrist", 25.0, 0.0)]);
    let leg = |side, s| chain(side, s, &[("Hip", 9.0, 0.0), ("Knee", 0.0, -42.0), ("Ankle", 0.0, -40.0), ("Toe", 0.0, -8.0)]);
    let head = chain("", 1.0, &[("Neck", 0.0, 20.0), ("Head", 0.0, 10.0)]);
    let chest = joint("Chest2", 0.0, 10.0, joint("Chest4", 0.0, 15.0, head + &arm("Right", -1.0) + &arm("Left", 1.0)));
    let all = format!("HIERARCHY\nROOT Hips\n{{\nOFFSET 0 0 0\nCHANNELS 6 Xposition Yposition Zposition Yrotation Xrotation Zrotation\n{chest}{}{}}}\n", leg("Right", -1.0), leg("Left", 1.0));
    let joints = all.matches("JOINT").count() + 1;
    let frames = (0..121).map(|i| format!("{} 91 0{}\n", (i as f32 * 0.05).sin() * 5.0, " 0 0 0".repeat(joints)));
    format!("{all}MOTION\nFrames: 121\nFrame Time: 0.0166667\n{}", frames.collect::<String>())
}

#[test]
fn a_game_has_moves_of_its_own() {
    let game = std::env::temp_dir().join(format!("aero-moves-{}", std::process::id()));
    std::fs::create_dir_all(game.join("motions")).unwrap();
    std::fs::write(game.join("motions/moves_salute_loop.bvh"), recording()).unwrap();
    let mut all = Recordings::new(Some(game.clone()), "../../motions".into(), true);
    let found = all.get(MOVES).unwrap();
    let salute = found.motions.find("salute").unwrap();
    assert!(found.motions.is_round(salute) && found.motions.find("sit_in").is_some() && all.wrong.is_empty(), "{:?}", all.wrong);
    std::fs::remove_dir_all(&game).unwrap();
}

/// A wall across Z at -0.5, up to `0`.
struct Wall(f32);

impl System for Wall {
    fn name(&self) -> &'static str { "wall" }
    fn step(&mut self, _: &mut World, _: &Around) {}
    fn ray(&self, ask: &RayAsk) -> Option<RayHit> {
        let far = (ask.from.z + 0.5) / -ask.direction.z;
        (ask.direction.z < -0.1 && far > 0.0 && far <= ask.reach && ask.from.y < self.0).then(|| RayHit {
            entity: Entity::NONE, point: ask.from + ask.direction * far, normal: Vec3::Z, distance: far,
        })
    }
}

#[test]
fn hands_lie_on_a_wall_that_is_pushed_and_hold_what_reach_says() {
    let pool = Pool::new(1);
    for (top, high) in [(2.0, 1.26), (1.1, 0.98)] {
        let (mut world, lib) = make_world(2);
        let (a, b) = (world.find("h0").unwrap(), world.find("h1").unwrap());
        for e in [a, b] {
            world.set(e, "walker", "velocity", &Value::Vec3(Vec3::ZERO)).unwrap();
        }
        world.set(a, "walker", "wish", &Value::Vec3(Vec3::new(0.0, 0.0, -1.4))).unwrap();
        let knob = world.spawn(Some("knob"));
        for (e, table) in [(knob, "place"), (b, "reach")] {
            let table = world.table_number(table).unwrap();
            world.add(e, table).unwrap();
        }
        let at = Vec3::new(2.25, 1.1, -0.35);
        world.set(knob, "place", "position", &Value::Vec3(at)).unwrap();
        world.set(b, "reach", "right", &Value::Entity(knob)).unwrap();
        let earlier: Vec<Box<dyn System>> = vec![Box::new(Wall(top))];
        let mut pb = Playback::new(lib.clone());
        for _ in 0..40 {
            pb.step(&mut world, &Around::after(&earlier, &pool, 1.0 / 60.0));
            world.end_tick();
        }
        let skeleton = pb.rig_for("humanoid").unwrap().0.skeleton.clone();
        let wrist_of = |e: Entity, bone: usize| {
            let wrist = lib.pose_of(e).unwrap()[bone].point(skeleton.bind_model[bone].position);
            row_of::<Place>(&world, e.index).unwrap().position + wrist
        };
        for hand in [aero_anim::H_HAND_L, aero_anim::H_HAND_R] {
            let wrist = wrist_of(a, hand);
            // The wrist is below the palm, a bit before the wall.
            assert!((wrist.z + 0.48).abs() < 0.03 && wrist.y > high - 0.13 && wrist.y < high, "{wrist:?} {high}");
        }
        let far = (wrist_of(b, aero_anim::H_HAND_R) - at).length();
        assert!((far - 0.085).abs() < 0.01, "{far}");
        assert!((wrist_of(b, aero_anim::H_HAND_L) - at).length() > 0.4);
    }
}

#[test]
fn swimmers_lie_in_the_water_and_turn_without_a_jump() {
    let (mut world, lib) = make_world(1);
    let e = world.find("h0").unwrap();
    let mut pb = Playback::new(lib.clone());
    let pool = Pool::new(1);
    let (skeleton, _) = aero_anim::humanoid_skeleton();
    let mut go = |world: &mut World, depth: f32, velocity: Vec3, ticks: usize| {
        for (field, value) in [("depth", Value::F32(depth)), ("velocity", Value::Vec3(velocity)), ("grounded", Value::U32((depth == 0.0) as u32))] {
            world.set(e, "walker", field, &value).unwrap();
        }
        let mut bones: Vec<Vec<Vec3>> = Vec::new();
        for _ in 0..ticks {
            pb.step(world, &Around::alone(&pool, 1.0 / 60.0));
            world.end_tick();
            bones.push(lib.pose_of(e).unwrap().iter().zip(&skeleton.bind_model).map(|(p, bind)| p.point(bind.position)).collect());
        }
        bones
    };
    // How much higher the head is than the hips, and how far before them.
    let lies = |b: &Vec<Vec3>| (b[aero_anim::H_HEAD].y - b[aero_anim::H_PELVIS].y, b[aero_anim::H_PELVIS].z - b[aero_anim::H_HEAD].z);
    let mut all = go(&mut world, 0.0, Vec3::new(0.0, 0.0, -2.0), 60);
    all.extend(go(&mut world, 1.35, Vec3::new(0.0, 0.0, -1.6), 120));
    let (up, before) = lies(all.last().unwrap());
    assert!(up < 0.4 && before > 0.35, "crawl: {up} {before}");
    all.extend(go(&mut world, 1.35, Vec3::ZERO, 120));
    let (up, _) = lies(all.last().unwrap());
    assert!(up > 0.45, "tread: {up}");
    all.extend(go(&mut world, 3.0, Vec3::new(0.0, -1.2, -0.8), 120));
    let (up, _) = lies(all.last().unwrap());
    assert!(up < -0.1, "dive: {up}");
    all.extend(go(&mut world, 1.35, Vec3::new(0.0, 0.0, 1.0), 120));
    let (_, before) = lies(all.last().unwrap());
    assert!(before < -0.35, "on the back the head goes first: {before}");
    for (tick, two) in all.windows(2).enumerate() {
        for (bone, (a, b)) in two[0].iter().zip(&two[1]).take(aero_anim::MOVED).enumerate() {
            assert!((*b - *a).length() < 0.2, "bone {bone} jumps {} m in tick {tick}", (*b - *a).length());
        }
    }
}

/// Animals hold together when they fall, lie still in the end, and are seen where physics has them.
#[test]
fn animals_fall_in_one_piece() {
    use aero_physics::{BodyDesc, Ragdoll, Shape, World, WorldSettings};
    let pool = Pool::new(1);
    for (k, words) in ["horse", "dog", "wolf", "cat", "deer", "cow", "puppy"].into_iter().enumerate() {
        let limbs = crate::anim_rig::Limbs::of(words);
        let mut w = World::new(WorldSettings::default());
        let floor = w.add_shape(Shape::cuboid(Vec3::new(30.0, 0.5, 30.0)).unwrap());
        w.add_body(BodyDesc::static_body(floor, Vec3::new(0.0, -0.5, 0.0))).unwrap();
        let turn = Quat::from_euler(k as f32, 0.0, 0.06 * (k % 3) as f32);
        let one = Ragdoll::build(&mut w, &limbs.bodies, Vec3::Y * 0.05, turn, 1).unwrap();
        let tall = limbs.bodies[0].position.y;
        let mut most: f32 = 0.0;
        let rests = (0..900).find(|_| {
            w.step(&pool, 1.0 / 60.0);
            let now: Vec<_> = one.bodies.iter().map(|b| (w.position(*b).unwrap(), w.rotation(*b).unwrap())).collect();
            let large = limbs.bones_of(&now);
            let shown = limbs.bodies_of(&aero_anim::Quadruped::LARGE.map(|b| large[b]));
            most = shown.iter().zip(&now).map(|(a, b)| a.0.distance(b.0) / tall).fold(most, f32::max);
            one.bodies.iter().all(|b| w.is_asleep(*b) == Some(true))
        });
        let lies = w.position(one.bodies[1]).unwrap().y / tall;
        assert!(rests.is_some() && most < 0.12 && lies < 0.5, "{words}: {rests:?}, {most} apart, {lies} high");
    }
}

/// How long the parts of making a person take. `cargo test --release -p aero-app person_speed -- --ignored --nocapture`
#[test]
#[ignore]
fn person_speed() {
    let pool = Pool::new(1);
    let dir = std::env::temp_dir().join("aero-person-speed");
    let _ = std::fs::remove_dir_all(&dir);
    for words in ["humanoid seed=5", "humanoid female seed=6", "humanoid female seed=6", "horse", "horse"] {
        let start = std::time::Instant::now();
        let _ = aero_shape::people::build_body_from_words(words, 0).unwrap();
        let body = start.elapsed();
        let start = std::time::Instant::now();
        let (cooked, _) = cook_body(words, 0, &dir, &pool).unwrap();
        println!("{words}: body {body:.0?}, all of it {:.0?}, {} bytes", start.elapsed(), cooked.raw_bytes().len());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_look_continues_after_saving_and_old_headings_still_load() {
    let (mut world, lib) = make_world(2);
    let a = world.find("h0").unwrap();
    let b = world.find("h1").unwrap();
    world.set(a, "locomotion", "look_at", &Value::Entity(b)).unwrap();
    world.set(a, "locomotion", "crouching", &Value::U32(1)).unwrap();
    world.set(b, "place", "position", &Value::Vec3(Vec3::new(1.5, 1.6, -2.0))).unwrap();
    let mut pb = Playback::new(lib.clone());
    let pool = Pool::new(1);
    for _ in 0..5 {
        pb.step(&mut world, &Around::alone(&pool, 1.0 / 60.0));
        world.end_tick();
    }
    let gaze = pb.last_yaw[&a.index].gaze;
    assert!(gaze.head.z > 0.0 && gaze.head.z < 1.0);
    let mut restored = Playback::new(lib);
    restored.load(&world, &pb.save()).unwrap();
    assert_eq!(restored.last_yaw[&a.index].gaze, gaze);
    let crouch = restored.last_yaw[&a.index].crouch;
    assert!(crouch > 0.0 && crouch < 1.0);
    assert_eq!(crouch, pb.last_yaw[&a.index].crouch);
    // Paused views after a restore should show the next pose without
    // consuming a tick or resetting the gaze and crouch on that frame.
    let around = Around::alone(&pool, 1.0 / 60.0);
    let saved = restored.save();
    restored.look(&world, &around);
    let preview = restored.library.pose_of(a).unwrap();
    assert_eq!(restored.save(), saved);
    restored.look(&world, &around);
    assert_eq!(restored.library.pose_of(a).unwrap(), preview);
    pb.step(&mut world, &around);
    assert_eq!(pb.library.pose_of(a).unwrap(), preview);
    let mut old = Vec::from(*b"AAN8");
    for n in [0, 1, a.index, a.generation, 0.5f32.to_bits(), 0, 0, 0, 0, 0, 0, 0, 0] {
        old.extend(n.to_le_bytes());
    }
    restored.load(&world, &old).unwrap();
    assert_eq!(restored.last_yaw[&a.index].yaw, 0.5);
    assert_eq!(restored.last_yaw[&a.index].gaze, gaze::Gaze::default());
}
