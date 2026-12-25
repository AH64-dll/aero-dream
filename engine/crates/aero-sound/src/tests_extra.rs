//! Extra Round 4 tests for `splash` and `blast` events and `System::heard`.
use super::*;
use aero_audio::synth_bank::{measure_centroid_hz, render_effect_by_name, EFFECT_NAMES};
use aero_game::Around;
use aero_jobs::Pool;
use aero_script::components::{engine_schemas, Camera, Place};

fn setup_world() -> World {
    let mut w = World::new();
    for s in engine_schemas() { w.define(s).unwrap(); }
    w
}

fn spawn_cam(w: &mut World) {
    let e = w.spawn(Some("cam"));
    w.add(e, w.table_number(Place::NAME).unwrap()).unwrap();
    w.add(e, w.table_number(Camera::NAME).unwrap()).unwrap();
}

#[test]
fn synth_bank_includes_splash_and_blast_with_distinct_spectra() {
    assert!(EFFECT_NAMES.len() >= 36);
    let splash = render_effect_by_name("splash", 48_000.0, 11).unwrap();
    let blast = render_effect_by_name("blast", 48_000.0, 11).unwrap();
    assert!(splash.len() >= 20_000 && blast.len() >= 50_000);
    let cs = measure_centroid_hz(&splash, 48_000.0);
    let cb = measure_centroid_hz(&blast, 48_000.0);
    assert!(cs > cb * 2.0, "expected splash brighter than blast: splash={cs}Hz blast={cb}Hz");
}

#[test]
fn auto_splash_and_blast_events_trigger_and_scale_by_reach() {
    let (mut sys, mut fill) = create_audio_pair(48_000.0).unwrap();
    let mut w = setup_world();
    spawn_cam(&mut w);
    let k_splash = w.texts.put("splash");
    let k_blast = w.texts.put("blast");
    // Splash close, splash too far (50 m > 32 m reach), blast at 50 m (< 85 m reach).
    w.events.send(aero_world::Event {
        kind: k_splash, source: Entity::NONE, target: Entity::NONE,
        value: 4.0, at: Vec3::new(0.0, 0.0, -4.0),
    });
    w.events.send(aero_world::Event {
        kind: k_splash, source: Entity::NONE, target: Entity::NONE,
        value: 4.0, at: Vec3::new(0.0, 0.0, -50.0),
    });
    w.events.send(aero_world::Event {
        kind: k_blast, source: Entity::NONE, target: Entity::NONE,
        value: 20.0, at: Vec3::new(0.0, 0.0, -50.0),
    });
    w.end_tick();
    sys.step(&mut w, &Around::alone(&Pool::new(1), 1.0 / 60.0));
    let mut lines = Vec::new();
    sys.heard(&w, &mut lines);
    assert_eq!(lines.len(), 2, "expected close splash + far blast, got {lines:?}");
    assert!(lines.iter().any(|l| l.starts_with("splash ahead, near")));
    assert!(lines.iter().any(|l| l.starts_with("blast ahead, far")));
    let mut buf = vec![0.0f32; 2048 * 2];
    fill(&mut buf);
    assert!(buf.iter().fold(0.0f32, |m, &s| m.max(s.abs())) > 0.05);
}

#[test]
fn blast_stronger_value_is_louder_than_weak_blast() {
    let run = |power: f32| {
        let (mut sys, _) = create_audio_pair(48_000.0).unwrap();
        let mut w = setup_world();
        spawn_cam(&mut w);
        let k_blast = w.texts.put("blast");
        w.events.send(aero_world::Event {
            kind: k_blast, source: Entity::NONE, target: Entity::NONE,
            value: power, at: Vec3::new(0.0, 0.0, -10.0),
        });
        w.end_tick();
        sys.step(&mut w, &Around::alone(&Pool::new(1), 1.0 / 60.0));
        sys.heard_events()[0].loudness
    };
    assert!(run(100.0) > run(1.0) * 1.4);
}

#[test]
fn sound_meta_overrides_bus_and_hrtf() {
    use aero_script::components::Sound;
    let (mut sys, mut fill) = create_audio_pair(48_000.0).unwrap();
    let mut w = setup_world();
    spawn_cam(&mut w);
    let e = w.spawn(Some("fx"));
    w.add(e, w.table_number(Place::NAME).unwrap()).unwrap();
    w.add(e, w.table_number(Sound::NAME).unwrap()).unwrap();
    w.add(e, w.table_number(SoundMeta::NAME).unwrap()).unwrap();
    let src = w.texts.put("laser");
    w.set(e, Place::NAME, "position", &Value::Vec3(Vec3::new(3.0, 0.0, 0.0))).unwrap();
    w.set(e, Sound::NAME, "source", &Value::Text(src)).unwrap();
    w.set(e, Sound::NAME, "reach", &Value::F32(20.0)).unwrap();
    w.set(e, Sound::NAME, "play", &Value::U32(1)).unwrap();
    w.set(e, SoundMeta::NAME, "bus", &Value::U32(BUS_UI as u32)).unwrap();
    w.set(e, SoundMeta::NAME, "hrtf", &Value::U32(1)).unwrap();
    sys.step(&mut w, &Around::alone(&Pool::new(1), 1.0 / 60.0));
    let mut buf = vec![0.0f32; 1024 * 2];
    fill(&mut buf);
    assert!(sys.bus_meter(BUS_UI).0 > 0.01);
}
