//! Thorough tests for `aero-sound`.
use super::*;
use aero_math::sin;
use aero_math::TAU;
use aero_script::components::{engine_schemas, Camera, Place};
use std::sync::{Arc, Mutex};

fn setup_world() -> World {
    let mut w = World::new();
    for s in engine_schemas() {
        w.define(s).unwrap();
    }
    w.define(SoundMeta::schema()).unwrap();
    w
}

fn spawn_sound(
    w: &mut World,
    name: &str,
    src: &str,
    pos: Vec3,
    looping: u32,
    reach: f32,
    play: u32,
) -> Entity {
    let e = w.spawn(Some(name));
    let pt = w.table_number(Place::NAME).unwrap();
    let st = w.table_number(Sound::NAME).unwrap();
    w.add(e, pt).unwrap();
    w.add(e, st).unwrap();
    let t = w.texts.put(src);
    w.set(e, Place::NAME, "position", &Value::Vec3(pos)).unwrap();
    w.set(e, Sound::NAME, "source", &Value::Text(t)).unwrap();
    w.set(e, Sound::NAME, "looping", &Value::U32(looping)).unwrap();
    w.set(e, Sound::NAME, "reach", &Value::F32(reach)).unwrap();
    w.set(e, Sound::NAME, "play", &Value::U32(play)).unwrap();
    e
}

fn spawn_camera(w: &mut World, pos: Vec3, rot: Quat, rank: i32) -> Entity {
    let e = w.spawn(Some("cam"));
    let pt = w.table_number(Place::NAME).unwrap();
    let ct = w.table_number(Camera::NAME).unwrap();
    w.add(e, pt).unwrap();
    w.add(e, ct).unwrap();
    w.set(e, Place::NAME, "position", &Value::Vec3(pos)).unwrap();
    w.set(e, Place::NAME, "rotation", &Value::Quat(rot)).unwrap();
    w.set(e, Camera::NAME, "rank", &Value::I32(rank)).unwrap();
    e
}

struct ToneLoader;
impl SoundSource for ToneLoader {
    fn load(&self, name: &str) -> Option<SoundBuffer> {
        if name == "tone.wav" {
            let pcm: Vec<f32> =
                (0..4800).map(|i| sin(TAU * 440.0 * i as f32 / 48_000.0) * 0.4).collect();
            Some(SoundBuffer::mono(pcm, 48_000.0).with_loop(0, 4800))
        } else {
            None
        }
    }
}

#[test]
fn builtins_and_custom_sound_source_render_via_fill_callback() {
    let (mut sys, mut fill) = create_audio_pair(48_000.0).unwrap();
    sys.set_source_loader(Box::new(ToneLoader));
    let mut w = setup_world();
    spawn_camera(&mut w, Vec3::ZERO, Quat::IDENTITY, 0);
    spawn_sound(&mut w, "f", "step", Vec3::new(0.0, 0.0, -2.0), 0, 20.0, 1);
    spawn_sound(&mut w, "t", "tone.wav", Vec3::new(2.0, 0.0, -1.0), 1, 20.0, 1);
    let pool = Pool::new(1);
    sys.step(&mut w, &pool, 1.0 / 60.0);
    let mut buf = vec![0.0f32; 512 * 2];
    fill(&mut buf);
    fill(&mut buf);
    let peak = buf.iter().fold(0.0f32, |a, &b| a.max(b.abs()));
    assert!(peak > 0.05, "expected audible mixer output via fill callback, got {peak}");
    for name in ["step", "impact", "wind", "rain", "fire", "engine", "magic"] {
        assert!(builtin_synth(name, 48_000.0, 1).is_some(), "missing built-in {name}");
    }
}

#[test]
fn rising_play_edge_retriggers_and_heard_direction_matches() {
    let (mut sys, mut fill) = create_audio_pair(48_000.0).unwrap();
    let mut w = setup_world();
    spawn_camera(&mut w, Vec3::ZERO, Quat::IDENTITY, 0);
    let s = spawn_sound(&mut w, "npc_step", "step", Vec3::new(0.0, 0.0, 4.0), 0, 20.0, 1);
    let pool = Pool::new(1);
    sys.step(&mut w, &pool, 1.0 / 60.0);
    assert_eq!(sys.heard_events().len(), 1);
    assert_eq!(sys.heard_events()[0].direction, "behind");
    assert!(sys.heard_labels()[0].contains("step behind"));
    // Advance past clip duration so non-looping sound finishes.
    for _ in 0..30 {
        sys.step(&mut w, &pool, 1.0 / 60.0);
    }
    assert!(sys.heard_events().is_empty());
    // Bump `play` to retrigger.
    w.set(s, Sound::NAME, "play", &Value::U32(2)).unwrap();
    sys.step(&mut w, &pool, 1.0 / 60.0);
    assert_eq!(sys.heard_events().len(), 1);
    let mut buf = vec![0.0f32; 256 * 2];
    fill(&mut buf);
    assert!(buf.iter().any(|&v| v.abs() > 0.01));
}

#[test]
fn wall_ray_muffles_sound_and_lowers_loudness() {
    let (mut sys, mut fill) = create_audio_pair(48_000.0).unwrap();
    let blocked = Arc::new(Mutex::new(false));
    let b2 = Arc::clone(&blocked);
    sys.set_wall_ray(Box::new(move |_, _, max_d| {
        if *b2.lock().unwrap() { Some(max_d * 0.5) } else { None }
    }));
    let mut w = setup_world();
    spawn_camera(&mut w, Vec3::ZERO, Quat::IDENTITY, 0);
    spawn_sound(&mut w, "rain_e", "rain", Vec3::new(0.0, 0.0, -5.0), 1, 30.0, 1);
    let pool = Pool::new(1);
    sys.step(&mut w, &pool, 1.0 / 60.0);
    let open_loud = sys.heard_events()[0].loudness;
    // Warm past rain's attack envelope (0.2 s) and master limiter lookahead.
    let mut open_buf = vec![0.0f32; 12_000 * 2];
    fill(&mut open_buf);
    *blocked.lock().unwrap() = true;
    sys.step(&mut w, &pool, 1.0 / 60.0);
    assert!(sys.heard_events()[0].occluded);
    let wall_loud = sys.heard_events()[0].loudness;
    assert!(wall_loud < open_loud * 0.5, "open={open_loud} wall={wall_loud}");
    let mut wall_buf = vec![0.0f32; 2048 * 2];
    fill(&mut wall_buf);
    let rms = |s: &[f32]| (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt();
    assert!(
        rms(&wall_buf[1024..]) < rms(&open_buf[open_buf.len() - 2048..]) * 0.35,
        "wall muffling too weak"
    );
}

#[test]
fn speech_bus_ducks_sfx_and_music_buses() {
    let (mut sys, mut fill) = create_audio_pair(48_000.0).unwrap();
    sys.set_source_loader(Box::new(ToneLoader));
    let mut w = setup_world();
    spawn_camera(&mut w, Vec3::ZERO, Quat::IDENTITY, 0);
    let sfx = spawn_sound(&mut w, "sfx", "tone.wav", Vec3::ZERO, 1, 0.0, 1);
    let mt = w.table_number(SoundMeta::NAME).unwrap();
    w.add(sfx, mt).unwrap();
    w.set(sfx, SoundMeta::NAME, "bus", &Value::U32(BUS_SFX as u32)).unwrap();
    let pool = Pool::new(1);
    sys.step(&mut w, &pool, 1.0 / 60.0);
    let mut buf = vec![0.0f32; 2048 * 2];
    fill(&mut buf);
    let (_, sfx_rms_dry) = sys.bus_meter(BUS_SFX);

    let spk = spawn_sound(&mut w, "spk", "tone.wav", Vec3::ZERO, 1, 0.0, 1);
    w.add(spk, mt).unwrap();
    w.set(spk, SoundMeta::NAME, "bus", &Value::U32(BUS_SPEECH as u32)).unwrap();
    w.set(spk, Sound::NAME, "volume", &Value::F32(2.0)).unwrap();
    sys.step(&mut w, &pool, 1.0 / 60.0);
    fill(&mut buf);
    let (_, sfx_rms_ducked) = sys.bus_meter(BUS_SFX);
    assert!(sfx_rms_ducked < sfx_rms_dry * 0.6, "dry={sfx_rms_dry} ducked={sfx_rms_ducked}");
}

#[test]
fn music_parameter_and_save_load_resume_exact_position() {
    let (mut sys, mut fill) = create_audio_pair(48_000.0).unwrap();
    let low = Arc::new(SoundBuffer::mono(vec![0.1; 48_000], 48_000.0));
    let high = Arc::new(SoundBuffer::mono(vec![0.6; 48_000], 48_000.0));
    let cue = MusicCue {
        layers: vec![
            aero_audio::MusicLayer::new(low, 0.0, 0.25),
            aero_audio::MusicLayer::new(high, 0.75, 1.0),
        ],
    };
    sys.attach_music_cues(vec![cue], 120.0).unwrap();
    sys.set_music_cue(0, Quantize::Immediate, 0.0);
    sys.set_music_param(0.0);
    let mut w = setup_world();
    spawn_camera(&mut w, Vec3::ZERO, Quat::IDENTITY, 0);
    spawn_sound(&mut w, "amb", "wind", Vec3::ZERO, 1, 0.0, 1);
    let pool = Pool::new(1);
    for _ in 0..10 {
        sys.step(&mut w, &pool, 1.0 / 60.0);
    }
    let mut buf = vec![0.0f32; 512 * 2];
    fill(&mut buf);
    let (_, quiet_mus) = sys.bus_meter(BUS_MUSIC);
    sys.set_music_param(1.0);
    fill(&mut buf);
    fill(&mut buf);
    let (_, loud_mus) = sys.bus_meter(BUS_MUSIC);
    assert!(loud_mus > quiet_mus * 3.0, "quiet={quiet_mus} loud={loud_mus}");

    let bytes = sys.save();
    let mut sys2 = SoundSystem::headless(48_000.0);
    sys2.load(&w, &bytes).unwrap();
    let bytes2 = sys2.save();
    assert_eq!(bytes, bytes2, "save/load did not preserve exact cursor/music state");
    // Step restored system; looping ambient must still be heard without needing play bump!
    sys2.step(&mut w, &pool, 1.0 / 60.0);
    assert_eq!(sys2.heard_events().len(), 1);
}

#[test]
fn headless_mode_leaves_world_bits_identical() {
    let mut w = setup_world();
    spawn_camera(&mut w, Vec3::ZERO, Quat::IDENTITY, 0);
    spawn_sound(&mut w, "s", "fire", Vec3::new(1.0, 0.0, -3.0), 1, 20.0, 1);
    let before = w.save();
    let mut sys = SoundSystem::headless(48_000.0);
    let pool = Pool::new(1);
    for _ in 0..100 {
        sys.step(&mut w, &pool, 1.0 / 60.0);
    }
    let after = w.save();
    assert_eq!(before, after, "SoundSystem mutated World bytes!");
}

#[test]
fn direction_classifier_covers_all_octants() {
    let r = Quat::IDENTITY;
    assert_eq!(classify_direction(Vec3::ZERO, r, Vec3::new(0.0, 0.0, -5.0)), "ahead");
    assert_eq!(classify_direction(Vec3::ZERO, r, Vec3::new(0.0, 0.0, 5.0)), "behind");
    assert_eq!(classify_direction(Vec3::ZERO, r, Vec3::new(5.0, 0.0, 0.0)), "right");
    assert_eq!(classify_direction(Vec3::ZERO, r, Vec3::new(-5.0, 0.0, 0.0)), "left");
    assert_eq!(classify_direction(Vec3::ZERO, r, Vec3::new(0.0, 5.0, 0.0)), "above");
    assert_eq!(classify_direction(Vec3::ZERO, r, Vec3::new(0.0, -5.0, 0.0)), "below");
    assert_eq!(classify_direction(Vec3::ZERO, r, Vec3::new(0.0, 0.0, 0.0)), "here");
}
