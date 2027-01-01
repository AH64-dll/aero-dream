//! Unit tests for `ui_doc`, `ui_bind`, and `UiSystem` (`aero_game::System`, live reload, `see`, `press`).
use super::*;
use aero_game::{Around, System};
use aero_jobs::Pool;
use aero_math::Vec2;
use aero_world::{Field, Kind, Schema, Value, World};

fn make_world() -> World {
    let mut w = World::new();
    let health = Schema::new(
        "health",
        vec![
            Field::new("now", Kind::F32).default(Value::F32(60.0)),
            Field::new("max", Kind::F32).default(Value::F32(100.0)),
        ],
    )
    .unwrap();
    let score = Schema::new("score", vec![Field::new("now", Kind::I32).default(Value::I32(120))]).unwrap();
    let ht = w.define(health).unwrap();
    let st = w.define(score).unwrap();
    let p = w.spawn(Some("player"));
    w.add(p, ht).unwrap();
    w.add(p, st).unwrap();
    w
}

#[test]
fn ui_doc_parse_live_bindings_see_and_press() {
    let src = r#"
screen hud fade=0.2 slide=16 bg=#0b1020
  column pad=16 gap=8 anchor=top_left
    text "Health" size=18 bold=true
    bar label="health" value=player.health.now max=player.health.max w=240 h=22
    text prefix="Score: " bind=player.score.now
    button "Play" does=start w=160 h=44
"#;
    let mut world = make_world();
    let mut ui = UiSystem::from_text(src);
    assert!(ui.error.is_none(), "{:?}", ui.error);
    let pool = Pool::new(1);
    for _ in 0..30 {
        ui.step(&mut world, &Around::alone(&pool, 1.0 / 60.0));
    }
    let mut dl = DrawList::default();
    ui.paint_to(Vec2::new(1280.0, 720.0), &BitmapTestFont, &mut dl);
    let seen = ui.see();
    assert!(seen.contains("button Play (focused)"), "{seen}");
    assert!(seen.contains("health 60/100"), "{seen}");
    assert!(seen.contains("Score: 120"), "{seen}");

    assert!(ui.press("Play"));
    ui.step(&mut world, &Around::alone(&pool, 1.0 / 60.0));
    assert!(world.events.now().iter().any(|e| world.texts.get(e.kind) == "start"));

    // Smooth numeric binding interpolation.
    let p = world.names().get("player").copied().unwrap();
    world.set(p, "health", "now", &Value::F32(20.0)).unwrap();
    ui.step(&mut world, &Around::alone(&pool, 1.0 / 60.0));
    let mid = ui.binds.read_num("player.health.now", 0.0);
    assert!(mid > 20.0 && mid < 60.0, "expected smooth interpolation, got {mid}");

    // Bad syntax preserves last valid screen and reports error in `see()` and `log`.
    assert!(!ui.apply_source("bogus_widget foo=1"));
    assert!(ui.error.is_some());
    assert!(ui.see().contains("error ui line 1"));
    assert!(ui.see().contains("button Play"));

    // Save / load round-trip.
    ui.scale_override = Some(1.0);
    let saved = ui.save();
    let mut ui2 = UiSystem::from_text(src);
    ui2.font_scale = 2.0;
    ui2.load(&world, &saved).unwrap();
    assert_eq!(ui2.active_screen, "hud");
    assert!((ui2.font_scale - 1.0).abs() < 1e-4);
}

#[test]
fn ui_doc_hot_reload_and_never_panics() {
    let dir = std::env::temp_dir().join("aero_ui_hot_reload_test");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("ui");
    std::fs::write(&path, "screen menu\n  button \"Go\" does=go\n").unwrap();
    let mut ui = UiSystem::new(Some(path.clone()));
    let mut w = make_world();
    ui.update(&mut w, 0.016);
    assert!(ui.see().contains("button Go"));
    // Fuzz arbitrary garbage into parser: never panics.
    for s in ["", "\"unterminated", "screen", "button bg=#zzz", "row pad=1,2,3", "bar unknown=1", "   }"] {
        let _ = parse_ui(s);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn menus_do_things_without_a_script() {
    let src = r#"
screen title pause=1
  button "New" does="go play"
  button "Go on" bind=one.box.name does=one.box.count if=one.box.count
  slider bind=one.box.loud min=0 max=1
screen play
  key escape does="go pause"
  button "Shoot" does=shoot key=e
screen pause pause=1
  key escape does=back
  button "Home" does="one.box.loud=0.25; go title"
  button "End" does=quit
"#;
    let mut world = World::new();
    let fields = vec![Field::new("count", Kind::U32), Field::new("loud", Kind::F32).range(0.0, 1.0), Field::new("name", Kind::Text)];
    let table = world.define(Schema::new("box", fields).unwrap()).unwrap();
    let one = world.spawn(Some("one"));
    world.add(one, table).unwrap();
    let mut ui = UiSystem::from_text(src);
    let pool = Pool::new(1);
    let step = |ui: &mut UiSystem, world: &mut World| ui.step(world, &Around::alone(&pool, 1.0 / 60.0));
    for _ in 0..40 {
        step(&mut ui, &mut world);
    }
    let mut list = crate::DrawList::default();
    ui.paint_to(aero_math::Vec2::new(640.0, 360.0), &crate::BitmapTestFont, &mut list);
    assert!(list.quads.iter().any(|q| q.opacity > 0.99), "it has faded in");
    // Nothing to go on with yet.
    assert!(ui.pauses() && !ui.see().contains("Go on"));
    let name = world.texts.put("Cave");
    world.set(one, "box", "count", &Value::U32(3)).unwrap();
    world.set(one, "box", "name", &Value::Text(name)).unwrap();
    step(&mut ui, &mut world);
    assert!(ui.see().contains("button Cave"), "{}", ui.see());
    assert!(ui.press("cave"));
    step(&mut ui, &mut world);
    assert_eq!(world.get(one, "box", "count"), Ok(Value::U32(4)));
    ui.press("new");
    step(&mut ui, &mut world);
    assert!(!ui.pauses() && ui.active_screen == "play");
    assert!(ui.key("e") && ui.key("escape") && !ui.key("f"));
    step(&mut ui, &mut world);
    let sent = world.events.now().iter().filter(|e| world.texts.get(e.kind) == "shoot").count();
    assert!(sent == 1 && ui.active_screen == "pause");
    ui.key("escape");
    step(&mut ui, &mut world);
    assert_eq!(ui.active_screen, "play");
    ui.key("escape");
    step(&mut ui, &mut world);
    // A game that was saved in its menu can leave it, and what was pressed can be done again elsewhere.
    let mut other = UiSystem::from_text(src);
    other.load(&world, &ui.save()).unwrap();
    assert!(other.pauses());
    ui.key("escape");
    other.redo(&ui.did());
    step(&mut other, &mut world);
    assert_eq!(other.active_screen, "play");
    ui.pending_events.clear();
    assert!(ui.press("home"));
    step(&mut ui, &mut world);
    assert_eq!((ui.active_screen.as_str(), world.get(one, "box", "loud")), ("title", Ok(Value::F32(0.25))));
    // Going back from here leads nowhere, and nothing breaks.
    ui.go_back();
    assert!(!ui.quits);
}

#[test]
fn a_chosen_button_can_have_a_look_of_its_own() {
    let own = "radius=0 bg=#1e1428 border=#ffffff bw=1 size=20 focus_bg=#f7c52b focus_color=#1e1428 focus_border=#e8408f focus_size=30";
    let src = format!("screen menu\n  column\n    button \"Go\" id=first does=start {own}\n    button \"Options\" does=options {own}\n");
    let mut ui = UiSystem::from_text(&src);
    assert!(ui.error.is_none(), "{:?}", ui.error);
    let (mut world, pool) = (make_world(), Pool::new(1));
    let mut draw = |ui: &mut UiSystem| {
        let mut out = DrawList::default();
        (0..30).for_each(|_| ui.step(&mut world, &Around::alone(&pool, 1.0 / 60.0)));
        ui.tree.paint_dirty = true;
        ui.paint_to(Vec2::new(1920.0, 1080.0), &BitmapTestFont, &mut out);
        out
    };
    let is = |a: Color, hex: &str| assert_eq!(a, ui_doc::parse_color(hex, 0).unwrap());
    let seen = draw(&mut ui);
    assert_eq!(ui.chosen(), "first");
    assert_eq!(seen.quads.len(), 2, "no ring besides the two buttons");
    assert!(seen.quads.iter().all(|q| q.radii == [0.0; 4]), "square was asked for");
    is(seen.quads[0].color, "#f7c52b");
    is(seen.quads[0].border_color, "#e8408f");
    is(seen.quads[1].color, "#1e1428");
    let (g, o) = (&seen.glyphs[0], seen.glyphs.last().unwrap());
    is(g.color, "#1e1428");
    assert!(g.rect.h > o.rect.h * 1.3, "{} {}", g.rect.h, o.rect.h);
    ui.handle_input(InputEvent::FocusMove(FocusDir::Down));
    assert_eq!(ui.chosen(), "options", "without an id it is what it does");
    is(draw(&mut ui).quads[1].color, "#f7c52b");
    // Without any of it the ring stays, and usual buttons have round corners.
    let mut ui = UiSystem::from_text("screen menu\n  button \"Go\" does=start\n");
    let seen = draw(&mut ui);
    assert_eq!(seen.quads.len(), 2);
    assert!(seen.quads[0].radii[0] >= 10.0);
}

#[test]
fn going_back_begins_on_the_button_that_led_away() {
    let src = "screen title\n  column\n    button \"Play\" does=play\n    button \"Options\" id=more does=\"screen options\"\n    button \"Quit\" does=quit\nscreen options\n  column\n    button \"Sound\" does=sound\n    button \"Back\" does=back\n";
    let mut ui = UiSystem::from_text(src);
    assert!(ui.error.is_none(), "{:?}", ui.error);
    let size = Vec2::new(1280.0, 720.0);
    ui.lay_out(size, &BitmapTestFont);
    ui.handle_input(InputEvent::FocusMove(FocusDir::Down));
    assert_eq!(ui.chosen(), "more");
    ui.set_screen("options");
    ui.lay_out(size, &BitmapTestFont);
    assert_eq!(ui.chosen(), "sound");
    ui.go_back();
    ui.lay_out(size, &BitmapTestFont);
    assert_eq!(ui.chosen(), "more");
    // Only once: whoever comes there anew begins at the top.
    ui.set_screen("none");
    ui.set_screen("title");
    ui.lay_out(size, &BitmapTestFont);
    assert_eq!(ui.chosen(), "play");
}
