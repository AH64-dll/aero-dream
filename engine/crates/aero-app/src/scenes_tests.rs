use super::*;
use aero_script::Place;

const SAMPLE_SCENE: &str = "\
# Opening cutscene (12 lines)
0.0  cam rail 0,2,8 -> 0,2,4 ease=smooth
0.0  hero.place.position 0,1,4
0.0  say \"A stranger approaches...\"
1.0  hero.place.position 0,1,0 ease=smooth
1.0  sound step 0.8
1.5  play hero wave
1.5  say \"Hello there!\"
2.0  call door_open hero
2.5  say \"\"
2.5  end
";

#[test]
fn parses_valid_scene_and_reports_helpful_errors() {
    let p = parse_scene(SAMPLE_SCENE).expect("valid sample");
    assert!((p.duration - 2.5).abs() < 1e-5);
    assert!(p.tracks.contains_key(&("hero".into(), "place".into(), "position".into())));

    let e1 = parse_scene("0.0\nbad hero.place.position 0,1,0").unwrap_err();
    assert!(e1.contains("line 1") || e1.contains("line 2"), "{e1}");
    let e2 = parse_scene("1.0 hero.place 0,1,0").unwrap_err();
    assert!(e2.contains("line 1") && e2.contains("ENTITY.COMPONENT.FIELD"), "{e2}");
    let e3 = parse_scene("1.0 hero.place.position 0,1,0 ease=wobbly").unwrap_err();
    assert!(e3.contains("line 1") && e3.contains("smooth"), "{e3}");
    let e4 = parse_scene("-1.0 say \"nope\"").unwrap_err();
    assert!(e4.contains("line 1"), "{e4}");
}

#[test]
fn runtime_locks_controls_interpolates_skips_and_saves() {
    let dir = std::env::temp_dir().join(format!("aero-scene-test-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    std::fs::write(dir.join("intro.scene"), SAMPLE_SCENE).unwrap();

    let mut world = World::new();
    for s in aero_script::engine_schemas() {
        world.define(s).unwrap();
    }
    let hero = world.spawn(Some("hero"));
    for t in ["place", "animator"] {
        world.add(hero, world.table_number(t).unwrap()).unwrap();
    }
    let player = world.spawn(Some("player"));
    world.add(player, world.table_number("controls").unwrap()).unwrap();
    let tl = world.spawn(Some("tl"));
    world.add(tl, world.table_number("timeline").unwrap()).unwrap();
    let file_id = world.texts.put("intro");
    world.set(tl, "timeline", "file", &Value::Text(file_id)).unwrap();
    world.set(tl, "timeline", "playing", &Value::U32(1)).unwrap();

    let queue: FilmQueue = Rc::new(RefCell::new(Vec::new()));
    let mut sys = Scenes::new(dir.clone(), queue);
    let pool = Pool::new(1);

    // Controls get zeroed while the scene plays.
    world.set(player, "controls", "walk", &Value::Vec2(aero_math::Vec2::new(1.0, 1.0))).unwrap();
    for _ in 0..30 {
        sys.step(&mut world, &Around::alone(&pool, 1.0 / 60.0));
        world.end_tick();
    }
    let Value::Vec2(walk) = world.get(player, "controls", "walk").unwrap() else { panic!() };
    assert_eq!(walk, aero_math::Vec2::ZERO);
    let Value::Vec3(hp) = world.get(hero, "place", "position").unwrap() else { panic!() };
    assert!(hp.z > 0.5 && hp.z < 3.5, "expected eased midpoint, got {hp:?}");
    let cam = world.find("scene_cam").expect("cam rail spawned scene_cam");
    let Value::Vec3(cp) = world.get(cam, "place", "position").unwrap() else { panic!() };
    assert!(cp.z > 7.8 && cp.z < 7.95, "expected smooth ease start at 0.5s, got {cp:?}");
    for _ in 0..45 {
        sys.step(&mut world, &Around::alone(&pool, 1.0 / 60.0));
        world.end_tick();
    }
    let Value::Vec3(cp_mid) = world.get(cam, "place", "position").unwrap() else { panic!() };
    assert!((cp_mid.z - 6.0).abs() < 0.05, "expected camera midpoint 6.0 at 1.25s, got {cp_mid:?}");

    // Save/load mid-scene resumes cleanly.
    let saved = sys.save();
    let mut sys2 = Scenes::new(dir.clone(), Rc::new(RefCell::new(Vec::new())));
    sys2.load(&world, &saved).unwrap();

    // Skip jumps to end, sets final value, ends scene.
    world.set(tl, "timeline", "skip", &Value::U32(1)).unwrap();
    sys2.step(&mut world, &Around::alone(&pool, 1.0 / 60.0));
    let Value::Vec3(final_hp) = world.get(hero, "place", "position").unwrap() else { panic!() };
    assert!((final_hp.z - 0.0).abs() < 1e-4, "final={final_hp:?}");
    let Value::U32(ended) = world.get(tl, "timeline", "ended").unwrap() else { panic!() };
    assert_eq!(ended, 1);

    let _ = std::fs::remove_dir_all(&dir);
    let _ = Place::default();
}
