//! Comprehensive verification tests for `aero-sound` (27 tests).
use super::*;
use aero_jobs::Pool;
use aero_audio::synth_bank::{
    max_sample_step, measure_centroid_hz, measure_lufs_mono, measure_peak_db,
    render_effect_by_name, EFFECT_NAMES,
};
use aero_audio::synth_bank_more::{build_music_piece, MUSIC_NAMES};
use aero_codec::{encode_wav, AudioBuffer, WavFormat};
use aero_math::{sin, TAU};
use aero_script::components::{engine_schemas, Body, Camera, Place, Walker};
use std::fs;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn setup_world() -> World {
    let mut w = World::new();
    for s in engine_schemas() { w.define(s).unwrap(); }
    w.define(SoundMeta::schema()).unwrap();
    w.define(Room::schema()).unwrap();
    w
}

fn spawn_sound(
    w: &mut World, name: &str, src: &str, pos: Vec3, looping: u32, reach: f32, play: u32,
) -> Entity {
    let e = w.spawn(Some(name));
    w.add(e, w.table_number(Place::NAME).unwrap()).unwrap();
    w.add(e, w.table_number(Sound::NAME).unwrap()).unwrap();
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
    w.add(e, w.table_number(Place::NAME).unwrap()).unwrap();
    w.add(e, w.table_number(Camera::NAME).unwrap()).unwrap();
    w.set(e, Place::NAME, "position", &Value::Vec3(pos)).unwrap();
    w.set(e, Place::NAME, "rotation", &Value::Quat(rot)).unwrap();
    w.set(e, Camera::NAME, "rank", &Value::I32(rank)).unwrap();
    e
}

struct ToneLoader;
impl SoundSource for ToneLoader {
    fn load(&self, name: &str) -> Option<SoundBuffer> {
        if name == "tone.wav" {
            let pcm: Vec<f32> = (0..4800).map(|i| sin(TAU * 440.0 * i as f32 / 48_000.0) * 0.4).collect();
            Some(SoundBuffer::mono(pcm, 48_000.0).with_loop(0, 4800))
        } else { None }
    }
}

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let p = std::env::temp_dir().join(format!("aero_sound_{tag}_{nanos}"));
    fs::create_dir_all(&p).unwrap();
    p
}

#[test]
fn all_34_effects_have_valid_lufs_peak_and_no_dc_clicks() {
    assert!(EFFECT_NAMES.len() >= 30);
    for name in EFFECT_NAMES {
        let pcm = render_effect_by_name(name, 48_000.0, 42).unwrap();
        let lufs = measure_lufs_mono(&pcm, 48_000.0);
        let peak_db = measure_peak_db(&pcm);
        let cent = measure_centroid_hz(&pcm, 48_000.0);
        assert!(pcm.iter().all(|s| s.is_finite()), "{name} non-finite");
        assert!(lufs > -36.0 && lufs < -3.0, "{name} lufs={lufs}");
        assert!(peak_db > -12.0 && peak_db <= 0.0, "{name} peak_db={peak_db}");
        assert!(cent > 80.0 && cent < 18_000.0, "{name} cent={cent}");
        assert!(pcm[0].abs() < 0.02 && pcm[pcm.len() - 1].abs() < 0.02, "{name} edge click");
        assert!(max_sample_step(&pcm) < 1.2, "{name} huge click");
    }
}

#[test]
fn material_spectra_are_physically_ordered() {
    let cent = |n| measure_centroid_hz(&render_effect_by_name(n, 48_000.0, 1).unwrap(), 48_000.0);
    assert!(cent("step_metal") > cent("step_stone") * 2.0);
    assert!(cent("impact_glass") > cent("impact_wood") * 4.0);
    assert!(cent("impact_metal") > cent("impact_flesh") * 5.0);
}

#[test]
fn four_music_pieces_respond_to_intensity() {
    assert_eq!(MUSIC_NAMES.len(), 4);
    for name in MUSIC_NAMES {
        let (bpm, cue) = build_music_piece(name, 48_000.0).unwrap();
        assert!(bpm >= 60.0 && bpm <= 180.0);
        let run = |intensity: f32| {
            let mut m = MusicDirector::new(48_000.0, bpm, 4);
            let id = m.add_cue(cue.clone());
            m.intensity = intensity;
            m.queue_cue(id, Quantize::Immediate, 0.0);
            let mut st = vec![0.0f32; 48_000 * 2 * 2];
            m.render_stereo(&mut st);
            let mono: Vec<f32> = st.chunks_exact(2).map(|f| 0.5 * (f[0] + f[1])).collect();
            measure_lufs_mono(&mono, 48_000.0)
        };
        let lo = run(0.05);
        let hi = run(0.95);
        assert!(hi > lo + 1.0, "{name} intensity did not lift loudness: lo={lo} hi={hi}");
    }
}

#[test]
fn builtins_and_custom_source_render_via_fill_callback() {
    let (mut sys, mut fill) = create_audio_pair(48_000.0).unwrap();
    sys.set_source_loader(Box::new(ToneLoader));
    let mut w = setup_world();
    spawn_camera(&mut w, Vec3::ZERO, Quat::IDENTITY, 0);
    spawn_sound(&mut w, "f", "step_wood", Vec3::new(0.0, 0.0, -2.0), 0, 20.0, 1);
    spawn_sound(&mut w, "t", "tone.wav", Vec3::new(2.0, 0.0, -1.0), 1, 20.0, 1);
    sys.step(&mut w, &Around::alone(&Pool::new(1), 1.0 / 60.0));
    let mut buf = vec![0.0f32; 512 * 2];
    fill(&mut buf);
    fill(&mut buf);
    assert!(buf.iter().fold(0.0f32, |a, &b| a.max(b.abs())) > 0.05);
}

#[test]
fn rising_play_edge_retriggers_and_heard_is_short_and_clear() {
    let (mut sys, mut fill) = create_audio_pair(48_000.0).unwrap();
    let mut w = setup_world();
    spawn_camera(&mut w, Vec3::ZERO, Quat::IDENTITY, 0);
    let s = spawn_sound(&mut w, "npc", "step_stone", Vec3::new(-2.0, 0.0, 2.0), 0, 20.0, 1);
    let pool = Pool::new(1);
    sys.step(&mut w, &Around::alone(&pool, 1.0 / 60.0));
    let lbl = &sys.heard_labels()[0];
    assert!(lbl.contains("steps") && lbl.contains("behind left") && lbl.contains("close"), "got `{lbl}`");
    let mut buf = vec![0.0f32; 256 * 2];
    fill(&mut buf);
    assert!(buf.iter().any(|&v| v.abs() > 0.01));
    for _ in 0..100 {
        fill(&mut buf);
        sys.step(&mut w, &Around::alone(&pool, 1.0 / 60.0));
    }
    assert!(sys.heard_events().is_empty());
    w.set(s, Sound::NAME, "play", &Value::U32(2)).unwrap();
    sys.step(&mut w, &Around::alone(&pool, 1.0 / 60.0));
    assert_eq!(sys.heard_events().len(), 1);
    fill(&mut buf);
    assert!(buf.iter().any(|&v| v.abs() > 0.01));
}

#[test]
fn heard_deduplicates_and_caps_at_six() {
    let mut raw = Vec::new();
    for i in 0..20 {
        raw.push(HeardSound {
            entity: Entity { index: i, generation: 1 },
            name: if i < 10 { "step_stone".into() } else { format!("fx_{i}") },
            direction: if i < 10 { "behind" } else { "ahead" },
            distance: 2.0,
            loudness: (i + 1) as f32 * 0.05,
            occluded: false,
        });
    }
    let filtered = filter_top_heard(raw);
    assert!(filtered.len() <= MAX_HEARD);
    let step_count = filtered.iter().filter(|h| h.summary().starts_with("steps")).count();
    assert!(step_count <= 1, "steps should deduplicate per direction");
}

struct Wall(Arc<Mutex<bool>>);

impl System for Wall {
    fn name(&self) -> &'static str { "wall" }
    fn step(&mut self, _: &mut World, _: &Around) {}
    fn ray(&self, ask: &aero_script::abi::RayAsk) -> Option<aero_script::abi::RayHit> {
        let distance = ask.reach * 0.5;
        self.0.lock().unwrap().then(|| aero_script::abi::RayHit { distance, ..Default::default() })
    }
}

#[test]
fn wall_ray_muffles_sound_and_lowers_loudness() {
    let (mut sys, mut fill) = create_audio_pair(48_000.0).unwrap();
    let blocked = Arc::new(Mutex::new(false));
    let b2 = Arc::clone(&blocked);
    let walls: [Box<dyn System>; 1] = [Box::new(Wall(b2))];
    let mut w = setup_world();
    spawn_camera(&mut w, Vec3::ZERO, Quat::IDENTITY, 0);
    spawn_sound(&mut w, "r", "rain", Vec3::new(0.0, 0.0, -5.0), 1, 30.0, 1);
    let pool = Pool::new(1);
    sys.step(&mut w, &Around::after(&walls, &pool, 1.0 / 60.0));
    let open_loud = sys.heard_events()[0].loudness;
    let mut open_buf = vec![0.0f32; 12_000 * 2];
    fill(&mut open_buf);
    *blocked.lock().unwrap() = true;
    sys.step(&mut w, &Around::after(&walls, &pool, 1.0 / 60.0));
    assert!(sys.heard_events()[0].occluded);
    assert!(sys.heard_events()[0].loudness < open_loud * 0.5);
    let mut wall_buf = vec![0.0f32; 2048 * 2];
    fill(&mut wall_buf);
    let rms = |s: &[f32]| (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt();
    assert!(rms(&wall_buf[1024..]) < rms(&open_buf[open_buf.len() - 2048..]) * 0.35);
}

#[test]
fn speech_bus_ducks_sfx_bus() {
    let (mut sys, mut fill) = create_audio_pair(48_000.0).unwrap();
    sys.set_source_loader(Box::new(ToneLoader));
    let mut w = setup_world();
    spawn_camera(&mut w, Vec3::ZERO, Quat::IDENTITY, 0);
    let sfx = spawn_sound(&mut w, "sfx", "tone.wav", Vec3::ZERO, 1, 0.0, 1);
    let mt = w.table_number(SoundMeta::NAME).unwrap();
    w.add(sfx, mt).unwrap();
    w.set(sfx, SoundMeta::NAME, "bus", &Value::U32(BUS_SFX as u32)).unwrap();
    let pool = Pool::new(1);
    sys.step(&mut w, &Around::alone(&pool, 1.0 / 60.0));
    let mut buf = vec![0.0f32; 2048 * 2];
    fill(&mut buf);
    let (_, dry) = sys.bus_meter(BUS_SFX);
    let spk = spawn_sound(&mut w, "spk", "tone.wav", Vec3::ZERO, 1, 0.0, 1);
    w.add(spk, mt).unwrap();
    w.set(spk, SoundMeta::NAME, "bus", &Value::U32(BUS_SPEECH as u32)).unwrap();
    w.set(spk, Sound::NAME, "volume", &Value::F32(2.0)).unwrap();
    sys.step(&mut w, &Around::alone(&pool, 1.0 / 60.0));
    fill(&mut buf);
    assert!(sys.bus_meter(BUS_SFX).1 < dry * 0.6);
}

#[test]
fn audio_thread_reports_live_voice_cursor() {
    let (mut sys, mut fill) = create_audio_pair(48_000.0).unwrap();
    let mut w = setup_world();
    spawn_camera(&mut w, Vec3::ZERO, Quat::IDENTITY, 0);
    let e = spawn_sound(&mut w, "amb", "wind", Vec3::ZERO, 1, 0.0, 1);
    let pool = Pool::new(1);
    sys.step(&mut w, &Around::alone(&pool, 1.0 / 60.0));
    let mut buf = vec![0.0f32; 4800 * 2]; // 0.10 s rendered on audio thread
    fill(&mut buf);
    sys.step(&mut w, &Around::alone(&pool, 1.0 / 60.0));
    let cur = sys.voice_cursor_sec(e).unwrap();
    assert!(cur >= 0.08 && cur <= 0.14, "expected audio-thread cursor ~0.10s, got {cur}");
}

#[test]
fn room_component_fades_reverb_as_camera_walks_in() {
    let (mut sys, mut fill) = create_audio_pair(48_000.0).unwrap();
    let mut w = setup_world();
    let cam = spawn_camera(&mut w, Vec3::new(20.0, 0.0, 0.0), Quat::IDENTITY, 0);
    let room = w.spawn(Some("hall"));
    w.add(room, w.table_number(Place::NAME).unwrap()).unwrap();
    w.add(room, w.table_number(Room::NAME).unwrap()).unwrap();
    w.set(room, Room::NAME, "half", &Value::Vec3(Vec3::splat(4.0))).unwrap();
    w.set(room, Room::NAME, "wetness", &Value::F32(0.5)).unwrap();
    let pool = Pool::new(1);
    sys.step(&mut w, &Around::alone(&pool, 1.0 / 60.0));
    assert_eq!(sys.active_room_reverb().2, 0.0);
    w.set(cam, Place::NAME, "position", &Value::Vec3(Vec3::new(5.5, 0.0, 0.0))).unwrap();
    sys.step(&mut w, &Around::alone(&pool, 1.0 / 60.0));
    let mid_wet = sys.active_room_reverb().2;
    assert!(mid_wet > 0.1 && mid_wet < 0.4, "mid_wet={mid_wet}");
    w.set(cam, Place::NAME, "position", &Value::Vec3(Vec3::ZERO)).unwrap();
    sys.step(&mut w, &Around::alone(&pool, 1.0 / 60.0));
    assert!((sys.active_room_reverb().2 - 0.5).abs() < 0.02);
    let mut buf = vec![0.0f32; 512 * 2];
    fill(&mut buf);
}

#[test]
fn doppler_reads_body_velocity() {
    let mut w = setup_world();
    let e = spawn_sound(&mut w, "car", "engine", Vec3::new(0.0, 0.0, -5.0), 1, 30.0, 1);
    w.add(e, w.table_number(Body::NAME).unwrap()).unwrap();
    w.set(e, Body::NAME, "velocity", &Value::Vec3(Vec3::new(0.0, 0.0, 15.0))).unwrap();
    assert_eq!(resolve::read_velocity(&w, e), Some(Vec3::new(0.0, 0.0, 15.0)));
}

#[test]
fn auto_footsteps_trigger_by_distance_walked() {
    let (mut sys, _) = create_audio_pair(48_000.0).unwrap();
    sys.set_surface_material(Box::new(|_| "wood"));
    let mut w = setup_world();
    spawn_camera(&mut w, Vec3::ZERO, Quat::IDENTITY, 0);
    let player = w.spawn(Some("p"));
    w.add(player, w.table_number(Place::NAME).unwrap()).unwrap();
    w.add(player, w.table_number(Walker::NAME).unwrap()).unwrap();
    w.set(player, Walker::NAME, "grounded", &Value::U32(1)).unwrap();
    let pool = Pool::new(1);
    sys.step(&mut w, &Around::alone(&pool, 1.0 / 60.0));
    assert!(sys.heard_events().is_empty());
    w.set(player, Place::NAME, "position", &Value::Vec3(Vec3::new(1.0, 0.0, 0.0))).unwrap();
    sys.step(&mut w, &Around::alone(&pool, 1.0 / 60.0));
    assert_eq!(sys.heard_events().len(), 1);
    assert_eq!(sys.heard_events()[0].name, "step_wood");
}

#[test]
fn auto_impact_triggers_on_physics_hit_event() {
    let (mut sys, _) = create_audio_pair(48_000.0).unwrap();
    let mut w = setup_world();
    spawn_camera(&mut w, Vec3::ZERO, Quat::IDENTITY, 0);
    let crate_e = w.spawn(Some("crate"));
    w.add(crate_e, w.table_number(Place::NAME).unwrap()).unwrap();
    let kind = w.texts.put("hit");
    w.events.send(aero_world::Event {
        kind, source: crate_e, target: crate_e, value: 5.0, at: Vec3::new(1.0, 0.0, -2.0),
    });
    w.end_tick();
    sys.step(&mut w, &Around::alone(&Pool::new(1), 1.0 / 60.0));
    assert_eq!(sys.heard_events().len(), 1);
    assert!(sys.heard_events()[0].name.starts_with("impact_"));
}

#[test]
fn empty_load_bytes_restarts_from_nothing() {
    let (mut sys, _) = create_audio_pair(48_000.0).unwrap();
    let mut w = setup_world();
    spawn_camera(&mut w, Vec3::ZERO, Quat::IDENTITY, 0);
    spawn_sound(&mut w, "s", "wind", Vec3::ZERO, 1, 0.0, 1);
    sys.set_music_param(0.9);
    sys.step(&mut w, &Around::alone(&Pool::new(1), 1.0 / 60.0));
    assert!(!sys.heard_events().is_empty());
    sys.load(&w, &[]).unwrap();
    assert!(sys.heard_events().is_empty());
    assert_eq!(sys.active_room_reverb().2, 0.0);
    assert_eq!(sys.save().len(), 36); // header + 0 voices
}

#[test]
fn save_load_resumes_sound_and_music_position() {
    let (mut sys, mut fill) = create_audio_pair(48_000.0).unwrap();
    let (bpm, cue) = build_music_piece("music_explore", 48_000.0).unwrap();
    sys.attach_music_cues(vec![cue], bpm).unwrap();
    sys.set_music_cue(0, Quantize::Immediate, 0.0);
    sys.set_music_param(0.2);
    let mut w = setup_world();
    spawn_camera(&mut w, Vec3::ZERO, Quat::IDENTITY, 0);
    spawn_sound(&mut w, "amb", "wind", Vec3::ZERO, 1, 0.0, 1);
    let pool = Pool::new(1);
    for _ in 0..8 { sys.step(&mut w, &Around::alone(&pool, 1.0 / 60.0)); }
    let mut buf = vec![0.0f32; 512 * 2];
    fill(&mut buf);
    let bytes = sys.save();
    let mut sys2 = SoundSystem::headless(48_000.0);
    sys2.load(&w, &bytes).unwrap();
    assert_eq!(bytes, sys2.save());
    sys2.step(&mut w, &Around::alone(&pool, 1.0 / 60.0));
    assert_eq!(sys2.heard_events().len(), 1);
}

#[test]
fn missing_file_logged_once_and_silent() {
    let dir = temp_dir("missing");
    let (mut sys, _) = create_audio_pair(48_000.0).unwrap();
    sys.set_asset_folder(&dir);
    let mut w = setup_world();
    spawn_camera(&mut w, Vec3::ZERO, Quat::IDENTITY, 0);
    spawn_sound(&mut w, "m", "nope.wav", Vec3::ZERO, 0, 20.0, 1);
    let pool = Pool::new(1);
    for _ in 0..5 { sys.step(&mut w, &Around::alone(&pool, 1.0 / 60.0)); }
    assert_eq!(sys.log_lines.len(), 1);
    assert!(sys.log_lines[0].contains("nope.wav"));
    assert!(sys.heard_events().is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn async_wav_file_loads_and_hot_reloads() {
    let dir = temp_dir("wavload");
    let wav_path = dir.join("bell.wav");
    let pcm1: Vec<f32> = (0..4800).map(|i| sin(TAU * 440.0 * i as f32 / 48_000.0) * 0.4).collect();
    let ab1 = AudioBuffer { sample_rate: 48_000, channels: 1, samples: pcm1 };
    fs::write(&wav_path, encode_wav(&ab1, WavFormat::Pcm16).unwrap()).unwrap();

    let (mut sys, mut fill) = create_audio_pair(48_000.0).unwrap();
    sys.set_asset_folder(&dir);
    let mut w = setup_world();
    spawn_camera(&mut w, Vec3::ZERO, Quat::IDENTITY, 0);
    let bell = spawn_sound(&mut w, "bell", "bell.wav", Vec3::ZERO, 1, 0.0, 1);
    let pool = Pool::new(1);
    for _ in 0..20 {
        sys.step(&mut w, &Around::alone(&pool, 1.0 / 60.0));
        if !sys.heard_events().is_empty() { break; }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(sys.heard_events().len(), 1);
    let mut buf = vec![0.0f32; 512 * 2];
    fill(&mut buf);
    assert!(buf.iter().fold(0.0f32, |a, &b| a.max(b.abs())) > 0.05);
    // Hot-reload with a different length/pitch file and confirm reload succeeds.
    std::thread::sleep(Duration::from_millis(140));
    let pcm2: Vec<f32> = (0..7200).map(|i| sin(TAU * 880.0 * i as f32 / 48_000.0) * 0.5).collect();
    let ab2 = AudioBuffer { sample_rate: 48_000, channels: 1, samples: pcm2 };
    fs::write(&wav_path, encode_wav(&ab2, WavFormat::Pcm16).unwrap()).unwrap();
    let mut reloaded = false;
    for _ in 0..30 {
        sys.step(&mut w, &Around::alone(&pool, 1.0 / 60.0));
        if sys.voices.get(&bell.index).is_some_and(|v| v.duration_sec > 0.12) {
            reloaded = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(reloaded, "expected bell.wav hot-reload to update duration from 0.10s to 0.15s");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn headless_mode_leaves_world_bits_identical() {
    let mut w = setup_world();
    spawn_camera(&mut w, Vec3::ZERO, Quat::IDENTITY, 0);
    spawn_sound(&mut w, "s", "fire", Vec3::new(1.0, 0.0, -3.0), 1, 20.0, 1);
    let before = w.save();
    let mut sys = SoundSystem::headless(48_000.0);
    let pool = Pool::new(1);
    for _ in 0..60 { sys.step(&mut w, &Around::alone(&pool, 1.0 / 60.0)); }
    assert_eq!(before, w.save());
}

#[test]
fn damaged_save_bytes_rejected_cleanly() {
    let mut sys = SoundSystem::headless(48_000.0);
    let w = setup_world();
    assert!(sys.load(&w, b"BAD!").is_err());
    assert!(sys.load(&w, b"ASND\x01").is_err());
}

#[test]
fn direction_classifier_covers_all_octants_and_diagonals() {
    let r = Quat::IDENTITY;
    assert_eq!(classify_direction(Vec3::ZERO, r, Vec3::new(0.0, 0.0, -5.0)), "ahead");
    assert_eq!(classify_direction(Vec3::ZERO, r, Vec3::new(0.0, 0.0, 5.0)), "behind");
    assert_eq!(classify_direction(Vec3::ZERO, r, Vec3::new(5.0, 0.0, 0.0)), "right");
    assert_eq!(classify_direction(Vec3::ZERO, r, Vec3::new(-5.0, 0.0, 0.0)), "left");
    assert_eq!(classify_direction(Vec3::ZERO, r, Vec3::new(3.0, 0.0, -3.0)), "ahead right");
    assert_eq!(classify_direction(Vec3::ZERO, r, Vec3::new(-3.0, 0.0, 3.0)), "behind left");
    assert_eq!(classify_direction(Vec3::ZERO, r, Vec3::new(0.0, 5.0, 0.0)), "above");
    assert_eq!(classify_direction(Vec3::ZERO, r, Vec3::new(0.0, -5.0, 0.0)), "below");
    assert_eq!(classify_direction(Vec3::ZERO, r, Vec3::ZERO), "here");
}

#[test]
fn bus_inference_routes_speech_ui_music_ambience_sfx() {
    assert_eq!(resolve::infer_bus("speech:intro", 10.0, None), BUS_SPEECH);
    assert_eq!(resolve::infer_bus("ui_click", 0.0, None), BUS_UI);
    assert_eq!(resolve::infer_bus("music:theme", 0.0, None), BUS_MUSIC);
    assert_eq!(resolve::infer_bus("birds", 20.0, None), BUS_AMBIENCE);
    assert_eq!(resolve::infer_bus("explosion", 30.0, None), BUS_SFX);
}

#[test]
fn distance_labels_bucket_correctly() {
    let mk = |d| HeardSound {
        entity: Entity::NONE, name: "step_stone".into(), direction: "ahead",
        distance: d, loudness: 0.5, occluded: false,
    };
    assert_eq!(mk(1.5).distance_label(), "close");
    assert_eq!(mk(7.0).distance_label(), "near");
    assert_eq!(mk(20.0).distance_label(), "far");
}

#[test]
fn music_pieces_loop_edges_click_free() {
    for name in MUSIC_NAMES {
        let (_, cue) = build_music_piece(name, 48_000.0).unwrap();
        for layer in &cue.layers {
            let s = &layer.buffer.samples;
            assert!((s[0] - s[s.len() - 1]).abs() < 0.01, "{name} loop seam click");
        }
    }
}

#[test]
fn door_coin_explosion_laser_birds_distinct() {
    let c = |n| measure_centroid_hz(&render_effect_by_name(n, 48_000.0, 7).unwrap(), 48_000.0);
    assert!(c("birds") > c("door_close") * 4.0);
    assert!(c("coin") > c("explosion") * 2.0);
    assert!(c("laser") > c("land") * 3.0);
}

#[test]
fn ogg_stream_adapter_rejects_corrupt_bytes_gracefully() {
    assert!(file_loader::OggFileStream::from_bytes(b"not ogg data at all! 0123456789ab", 48_000.0).is_err());
}

#[test]
fn auto_sounds_disabled_flag_suppresses_walker_steps() {
    let (mut sys, _) = create_audio_pair(48_000.0).unwrap();
    sys.set_auto_sounds(false);
    let mut w = setup_world();
    spawn_camera(&mut w, Vec3::ZERO, Quat::IDENTITY, 0);
    let p = w.spawn(Some("p"));
    w.add(p, w.table_number(Place::NAME).unwrap()).unwrap();
    w.add(p, w.table_number(Walker::NAME).unwrap()).unwrap();
    w.set(p, Walker::NAME, "grounded", &Value::U32(1)).unwrap();
    let pool = Pool::new(1);
    sys.step(&mut w, &Around::alone(&pool, 1.0 / 60.0));
    w.set(p, Place::NAME, "position", &Value::Vec3(Vec3::new(2.0, 0.0, 0.0))).unwrap();
    sys.step(&mut w, &Around::alone(&pool, 1.0 / 60.0));
    assert!(sys.heard_events().is_empty());
}

#[test]
fn sound_meta_overrides_bus_and_hrtf() {
    let (mut sys, mut fill) = create_audio_pair(48_000.0).unwrap();
    let mut w = setup_world();
    spawn_camera(&mut w, Vec3::ZERO, Quat::IDENTITY, 0);
    let e = spawn_sound(&mut w, "fx", "laser", Vec3::new(3.0, 0.0, 0.0), 0, 20.0, 1);
    w.add(e, w.table_number(SoundMeta::NAME).unwrap()).unwrap();
    w.set(e, SoundMeta::NAME, "bus", &Value::U32(BUS_UI as u32)).unwrap();
    w.set(e, SoundMeta::NAME, "hrtf", &Value::U32(1)).unwrap();
    sys.step(&mut w, &Around::alone(&Pool::new(1), 1.0 / 60.0));
    let mut buf = vec![0.0f32; 1024 * 2];
    fill(&mut buf);
    assert!(sys.bus_meter(BUS_UI).0 > 0.01);
}
