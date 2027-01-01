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

#[test]
fn menus_hold_the_world_and_settings_change_how_loud_it_is() {
    let (mut sound, mut fill) = crate::create_audio_pair(48_000.0).unwrap();
    let mut w = World::new();
    for s in aero_script::engine_schemas() {
        w.define(s).unwrap();
    }
    let e = w.spawn(Some("fan"));
    w.add(e, w.table_number(Place::NAME).unwrap()).unwrap();
    w.add(e, w.table_number(Sound::NAME).unwrap()).unwrap();
    let name = w.texts.put("engine");
    w.set(e, "sound", "source", &Value::Text(name)).unwrap();
    w.set(e, "sound", "looping", &Value::U32(1)).unwrap();
    w.set(e, "sound", "reach", &Value::F32(0.0)).unwrap();
    let pool = Pool::new(1);
    let around = Around::alone(&pool, 1.0 / 60.0);
    let mut out = vec![0.0f32; 1600];
    let mut loud = |fill: &mut Box<dyn FnMut(&mut [f32]) + Send>| {
        let mut sum = 0.0;
        for i in 0..20 {
            fill(&mut out);
            sum += if i > 3 { out.iter().map(|x| x * x).sum::<f32>() } else { 0.0 };
        }
        (sum / 16.0 / 1600.0).sqrt()
    };
    sound.step(&mut w, &around);
    let usual = loud(&mut fill);
    assert!(usual > 0.01, "{usual}");
    sound.waits(&w);
    assert!(loud(&mut fill) < 1e-4);
    // A button is heard while time stands still, once.
    let click = w.texts.put("click");
    w.events.send(aero_world::Event { kind: click, source: Entity::NONE, target: Entity::NONE, value: 1.0, at: Vec3::ZERO });
    sound.waits(&w);
    let mut first = vec![0.0f32; 4096];
    fill(&mut first);
    assert!(first.iter().any(|x| x.abs() > 1e-3));
    loud(&mut fill);
    sound.waits(&w);
    assert!(loud(&mut fill) < 1e-4);
    sound.step(&mut w, &around);
    assert!((loud(&mut fill) / usual - 1.0).abs() < 0.3);
    let prefs = w.spawn(Some("prefs"));
    w.add(prefs, w.table_number("loudness").unwrap()).unwrap();
    w.set(prefs, "loudness", "effects", &Value::F32(0.5)).unwrap();
    sound.step(&mut w, &around);
    let less = loud(&mut fill) / usual;
    assert!(less > 0.17 && less < 0.33, "{less}");
}

#[test]
fn sounds_move_to_another_mixer_and_back_into_silence() {
    let (mut sound, mut fill) = crate::create_audio_pair(48_000.0).unwrap();
    let mut w = World::new();
    for s in aero_script::engine_schemas() {
        w.define(s).unwrap();
    }
    let e = w.spawn(Some("fan"));
    w.add(e, w.table_number(Place::NAME).unwrap()).unwrap();
    w.add(e, w.table_number(Sound::NAME).unwrap()).unwrap();
    let name = w.texts.put("engine");
    w.set(e, "sound", "source", &Value::Text(name)).unwrap();
    w.set(e, "sound", "looping", &Value::U32(1)).unwrap();
    w.set(e, "sound", "play", &Value::U32(1)).unwrap();
    w.set(e, "sound", "reach", &Value::F32(0.0)).unwrap();
    let pool = Pool::new(1);
    let around = Around::alone(&pool, 1.0 / 60.0);
    let mut out = vec![0.0f32; 1600];
    let mut play = |sound: &mut SoundSystem, fill: &mut dyn FnMut(&mut [f32])| {
        let mut sum = 0.0;
        for _ in 0..30 {
            sound.step(&mut w, &around);
            fill(&mut out);
            sum += out.iter().map(|x| x * x).sum::<f32>();
        }
        sum
    };
    assert!(play(&mut sound, &mut fill) > 0.1);
    let next = sound.next_mixer();
    *next.borrow_mut() = Some(None);
    play(&mut sound, &mut fill);
    assert!(sound.handle.is_none());
    let (handle, mut other) = crate::create_mixer(48_000.0).unwrap();
    *next.borrow_mut() = Some(Some(handle));
    assert!(play(&mut sound, &mut other) > 0.1);
}

#[test]
fn a_long_song_has_its_pitch_both_sides_and_its_whole_length() {
    // 100 s in stereo at 44100: a second of 440 Hz on the left, and then nothing.
    let dir = std::env::temp_dir().join(format!("aero-long-song-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("song.ogg"), include_bytes!("long_song.ogg")).unwrap();
    std::fs::write(dir.join("broken.ogg"), b"not ogg data at all! 0123456789ab").unwrap();
    let (mut sys, mut fill) = create_audio_pair(48_000.0).unwrap();
    sys.set_asset_folder(&dir);
    let mut w = setup_world();
    spawn_cam(&mut w);
    let mut spawn = |source: &str| {
        let e = w.spawn(Some(source));
        w.add(e, w.table_number(Place::NAME).unwrap()).unwrap();
        w.add(e, w.table_number(Sound::NAME).unwrap()).unwrap();
        let source = w.texts.put(source);
        for (field, value) in [("source", Value::Text(source)), ("looping", Value::U32(1)), ("reach", Value::F32(0.0)), ("play", Value::U32(1))] {
            w.set(e, Sound::NAME, field, &value).unwrap();
        }
        e
    };
    let (song, _) = (spawn("song.ogg"), spawn("broken.ogg"));
    let pool = Pool::new(1);
    let mut told = Vec::new();
    for _ in 0..1000 {
        sys.step(&mut w, &Around::alone(&pool, 0.0));
        told.extend(sys.troubles(&w));
        if sys.voices.contains_key(&song.index) && !told.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(told.len() == 1 && told[0].starts_with("sound broken.ogg:"), "{told:?}");
    assert!((sys.voices[&song.index].duration_sec - 100.0).abs() < 0.01);
    let mut heard = vec![0.0f32; 48_000];
    heard.chunks_mut(1024).for_each(|part| fill(part));
    let side = |n: usize| heard[9600..].chunks(2).map(|f| f[n]).collect::<Vec<f32>>();
    let (left, right) = (side(0), side(1));
    let loud = |s: &[f32]| s.iter().fold(0.0f32, |a, b| a.max(b.abs()));
    assert!(loud(&left) > 0.1 && loud(&right) < loud(&left) * 0.05, "{} {}", loud(&left), loud(&right));
    let turns = left.windows(2).filter(|p| p[0] < 0.0 && p[1] >= 0.0).count() as f32;
    let pitch = turns / (left.len() as f32 / 48_000.0);
    assert!((pitch - 440.0).abs() < 6.0, "{pitch} Hz");
    let _ = std::fs::remove_dir_all(dir);
}

/// Any name gives a short sound, except that `motor` is long.
struct Many;
impl SoundSource for Many {
    fn load(&self, name: &str) -> Option<SoundBuffer> {
        let count = if name == "motor" { 48_000 } else { 480 };
        Some(SoundBuffer::mono((0..count).map(|i| aero_math::sin(i as f32 * 0.05) * 0.3).collect(), 48_000.0))
    }
}

#[test]
fn a_motor_goes_on_after_a_crowd_took_its_place_and_thousands_of_sounds_fit() {
    let (mut sys, mut fill) = create_audio_pair(48_000.0).unwrap();
    sys.set_source_loader(Box::new(Many));
    let mut w = setup_world();
    spawn_cam(&mut w);
    let add = |w: &mut World, name: &str, looping: u32, volume: f32| {
        let e = w.spawn(None);
        w.add(e, w.table_number(Sound::NAME).unwrap()).unwrap();
        let source = w.texts.put(name);
        w.set(e, Sound::NAME, "source", &Value::Text(source)).unwrap();
        w.set(e, Sound::NAME, "looping", &Value::U32(looping)).unwrap();
        w.set(e, Sound::NAME, "volume", &Value::F32(volume)).unwrap();
        w.set(e, Sound::NAME, "reach", &Value::F32(0.0)).unwrap();
        w.set(e, Sound::NAME, "play", &Value::U32(1)).unwrap();
        e
    };
    let motor = add(&mut w, "motor", 1, 0.2);
    let pool = Pool::new(1);
    let mut buf = vec![0.0f32; 800 * 2];
    let mut tick = |sys: &mut SoundSystem, w: &mut World| {
        w.end_tick();
        sys.step(w, &Around::alone(&pool, 1.0 / 60.0));
        fill(&mut buf);
        buf.iter().fold(0.0f32, |m, &s| m.max(s.abs()))
    };
    for _ in 0..5 { tick(&mut sys, &mut w); }
    // Louder ones than there are places.
    let crowd: Vec<_> = (0..300).map(|_| add(&mut w, "motor", 1, 0.8)).collect();
    for _ in 0..5 { tick(&mut sys, &mut w); }
    let (stolen, _) = sys.handle.as_ref().unwrap().stolen_and_dropped();
    assert!(stolen >= 45, "{stolen}");
    assert!(sys.counts().contains("ended early"), "{}", sys.counts());
    assert!(sys.voices[&motor.index].voice_id.is_none() && sys.voices[&motor.index].active);
    tick(&mut sys, &mut w);
    assert_eq!(stolen, sys.handle.as_ref().unwrap().stolen_and_dropped().0, "they push each other out");
    for e in crowd { assert!(w.despawn(e)); }
    for _ in 0..30 { tick(&mut sys, &mut w); }
    assert!(tick(&mut sys, &mut w) > 0.02, "silent for good");
    // Never more than a few at a time, but three thousand in all.
    for i in 0..3000 {
        sys.stamp += 10;
        assert!(sys.resolve_sound(&format!("one-{i}")).is_some(), "sound {i}");
        tick(&mut sys, &mut w);
    }
    assert!(tick(&mut sys, &mut w) > 0.02 && sys.cache.contains_key("motor"));
}
