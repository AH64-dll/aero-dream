//! Seeded demo scenes for quick headless layout inspection (`--scene overview|files|tuning`).

use crate::model::assets::AssetEntry;
use crate::model::commands::AssetKind;
use crate::model::parse::{LogLevel, LogLine, PerfSample, parse_ls_entities, parse_schema};
use crate::model::{BottomTab, ConnState, LeftTab, RightTab};
use crate::ui::AppState;
use rune::Pixels;

pub fn seed_demo_state(s: &mut AppState) {
    s.demo_mode = true;
    s.model.folder = "fixtures/lamp".into();
    s.model.conn = ConnState::Connected;
    s.model.latency_ms = 2.0;
    s.model.tick = 1482;
    s.model.pace_label = "step".into();
    s.model.now_secs = 42.0;
    s.model.view_fps = 60.0;
    s.model.ui_frame_ms = 0.4;
    s.model.view_alive = true;

    for raw in [
        "place x5: Where it is, in its parent's space if it has a parent.\n  position: vec3 = 0,0,0 Metres.\n  rotation: quat = 0,0,0\n  scale: vec3 = 1,1,1 (-10000 to 10000)\n  parent: entity = none",
        "model x3: Something to see.\n  shape: text = \"\" An asset or built-in shape.\n  material: text = \"\"\n  tint: vec4 = 1,1,1,1 (0 to 1)\n  glow: f32 = 0 (0 to 1000)\n  visible: u32 = 1 (0 to 1)",
        "light x1: A lamp.\n  kind: u32 = 0 (0 to 2)\n  color: vec3 = 1,1,1 (0 to 1)\n  power: f32 = 100 (0 to 200000) Candela or lux.\n  reach: f32 = 10 (0.01 to 1000)\n  angle: f32 = 0.6 (0.01 to 1.55)",
        "camera x1: An eye.\n  angle: f32 = 1.05 (0.05 to 3)\n  near: f32 = 0.05 (0.001 to 10)\n  rank: i32 = 0",
        "sky x1: Air, light from the sky, and gravity.\n  hour: f32 = 15 (0 to 24)\n  clouds: f32 = 0.3 (0 to 1)\n  fog: f32 = 0 (0 to 100000)\n  fog_color: vec3 = 0.6,0.7,0.8 (0 to 1)\n  light: f32 = 1 (0 to 10)\n  wind: vec3 = 2,0,0.5 (-100 to 100)\n  gravity: f32 = 9.81 (-100 to 100)",
        "look x1: The last look of the picture.\n  bloom: f32 = 0.15 (0 to 2)\n  contrast: f32 = 1 (0 to 3)\n  saturation: f32 = 1 (0 to 3)\n  warmth: f32 = 0 (-1 to 1)\n  vignette: f32 = 0.15 (0 to 1)\n  grain: f32 = 0 (0 to 1)",
        "trail x1: Ribbon left behind a moving thing.\n  width: f32 = 0.25 (0 to 10)\n  life: f32 = 0.8 (0.05 to 10)\n  color: vec4 = 0.35,0.75,1,0.8 (0 to 1)",
    ] {
        if let Some(sc) = parse_schema(raw) {
            s.model.schemas.insert(sc.name.clone(), sc);
        }
    }

    s.model.entities = parse_ls_entities(
        "\
player: place position=0,1.5,5.5 | camera angle=1.05
signal-lamp: place position=0,0.4,0 rotation=18,0,0 | model shape=signal-lamp.glb tint=0.25,0.82,0.68,1 glow=1.4 | light color=0.2,0.9,0.72 power=420 reach=12 | trail width=0.2 life=0.6
beacon-cap: place parent=signal-lamp position=0,1.15,0 scale=0.45,0.2,0.45 | model shape=cylinder
courtyard: place position=0,-0.5,0 scale=14,1,14 | model shape=box tint=0.24,0.28,0.34,1
wall-north: place position=0,1.2,-4 scale=10,3.4,0.25 | model shape=box material=tiles
env-sky: sky hour=17.4 clouds=0.42 fog=65 fog_color=0.48,0.56,0.72
env-look: look bloom=0.28 contrast=1.08 saturation=1.12 warmth=0.14 vignette=0.22",
    );
    s.model.selection = vec!["signal-lamp".into()];
    s.model.select_anchor = Some("signal-lamp".into());

    s.model.assets = vec![
        AssetEntry { rel_path: "signal-lamp.glb".into(), abs_path: String::new(), name: "signal-lamp.glb".into(), kind: AssetKind::Model, bytes: 182_400 },
        AssetEntry { rel_path: "garden-stack.png".into(), abs_path: String::new(), name: "garden-stack.png".into(), kind: AssetKind::Image, bytes: 64_120 },
        AssetEntry { rel_path: "wind-loop.ogg".into(), abs_path: String::new(), name: "wind-loop.ogg".into(), kind: AssetKind::Audio, bytes: 412_900 },
        AssetEntry { rel_path: "crate.glb".into(), abs_path: String::new(), name: "crate.glb".into(), kind: AssetKind::Model, bytes: 48_300 },
    ];

    let (w, h) = (640u32, 360u32);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let ny = y as f32 / h as f32;
        for x in 0..w {
            let nx = x as f32 / w as f32;
            let glow = ((nx - 0.48).powi(2) * 5.0 + (ny - 0.46).powi(2) * 4.0).mul_add(-3.2, 0.0).exp();
            let floor = if ny > 0.56 { 1.0 } else { 0.0 };
            let r = (18.0 + 38.0 * (1.0 - ny) + glow * 45.0 + floor * 12.0).clamp(0.0, 255.0) as u8;
            let g = (24.0 + 48.0 * (1.0 - ny) + glow * 135.0 + floor * 14.0).clamp(0.0, 255.0) as u8;
            let b = (36.0 + 72.0 * (1.0 - ny) + glow * 120.0 + floor * 20.0).clamp(0.0, 255.0) as u8;
            px.extend_from_slice(&[r, g, b, 255]);
        }
    }
    s.viewport_pixels.set(w, h, px);
    s.model.shown_size = [w, h];
    s.model.shot_ms = 24.0;

    let mut th = Vec::with_capacity(48 * 48 * 4);
    for y in 0..48u32 {
        for x in 0..48u32 {
            let c = ((x / 8) + (y / 8)) % 2 == 0;
            if c { th.extend_from_slice(&[46, 134, 110, 255]); } else { th.extend_from_slice(&[28, 74, 68, 255]); }
        }
    }
    s.thumbs.insert("garden-stack.png".into(), Pixels::from_rgba(48, 48, th));

    s.model.push_change("builder-ai", "wall-north: place.scale 10,3,0.25 -> 10,3.4,0.25", "wall-north", Some("set wall-north.place.scale=10,3,0.25".into()), false);
    s.model.now_secs = 51.0;
    s.model.push_change("editor", "set signal-lamp.light.power=420", "signal-lamp", None, true);
    s.model.now_secs = 55.0;
    s.model.undo_stack.push(crate::model::UndoEntry::Single("set signal-lamp.light.power=420".into()));

    s.model.logs = vec![
        LogLine { level: LogLevel::Info, text: "loaded signal-lamp.glb (2480 tris, 1 clip: pulse)".into() },
        LogLine { level: LogLevel::Warn, text: "WARNING courtyard missing collider; falling back to bounds".into() },
        LogLine { level: LogLevel::Info, text: "shader finish.comp reloaded in 18 ms".into() },
        LogLine { level: LogLevel::Error, text: "ERROR signal-lamp missing audio source 'door-creak.ogg'".into() },
    ];
    s.model.push_console("set signal-lamp.light.power=420", "ok");
    s.model.push_console("ls signal-lamp", "signal-lamp: place rotation=18,0,0 | model shape=signal-lamp.glb | light power=420");
    s.cmd_edit.text = "set signal-lamp.".into();
    s.model.note_claim("builder-ai", "wall-north");
    s.model.note_claim("editor", "signal-lamp");
    s.rebuild_tree_cache();
    s.refresh_material_ball();

    for i in 0..48 {
        let wave = (i as f32 * 0.27).sin();
        s.model.push_perf(PerfSample {
            tick_us: 2400.0 + wave * 900.0 + (i % 7) as f32 * 180.0,
            budget_us: 16_666.0,
            systems: vec![
                ("physics".into(), 1120.0 + wave * 180.0),
                ("anim".into(), 540.0),
                ("scripts".into(), 430.0),
                ("cull".into(), 260.0),
            ],
            gpu_ms: 4.8 + (i as f32 * 0.19).cos() * 1.4,
            resolution: (640, 360),
            things: 7,
            clusters: 26,
            gpu_zones: vec![],
        });
    }
}

pub fn scenes() -> &'static [(&'static str, fn(&mut AppState))] {
    &[
        ("overview", seed_demo_state),
        ("files", |s| {
            seed_demo_state(s);
            s.model.left_tab = LeftTab::Files;
            s.model.bottom_tab = BottomTab::Log;
        }),
        ("tuning", |s| {
            seed_demo_state(s);
            s.model.right_tab = RightTab::Tuning;
            s.model.left_tab = LeftTab::Changes;
            s.model.bottom_tab = BottomTab::Perf;
        }),
        ("create", |s| {
            seed_demo_state(s);
            s.model.left_tab = LeftTab::Create;
            s.model.bottom_tab = BottomTab::Log;
        }),
        ("land", |s| {
            seed_demo_state(s);
            s.model.terrain.active = true;
            s.model.terrain.hover_hit = Some(crate::model::math::Vec3::new(0.0, 0.0, 0.0));
            s.model.terrain.hover_info = "slope 0.08 grass".into();
            s.model.left_tab = LeftTab::Things;
            s.model.bottom_tab = BottomTab::Perf;
        }),
    ]
}
