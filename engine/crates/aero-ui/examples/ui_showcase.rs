//! Renders 6 finished-game `ui` screens at 1280x720, 1920x1080, 2560x1080, and 1.5x text scale.
use aero_codec::{encode_png_rgba8, RgbaImage};
use aero_math::Vec2;
use aero_ui::{rasterize, BitmapTestFont, DrawList, UiSystem};
use aero_world::{Field, Kind, Schema, Value, World};
use std::fs;
use std::path::PathBuf;

const SCREENS_UI: &str = r##"
screen main_menu fade=0.25 slide=20 bg=#09111f
  row w=100% h=100% pad=64 gap=48 anchor=stretch
    column w=460 gap=18 pad=32 anchor=mid_left
      text "AEROFRONT" size=44 bold=true color=#f8fafc
      text "CHRONICLES OF ASH & IRON" size=15 color=#38bdf8
      text "Forge alliances, cross shattered skies, and reclaim the sunken citadel." size=16 color=#94a3b8
      column gap=12 pad=0,16,0,0
        button "PLAY CAMPAIGN" does=start w=320 h=52 bg=#2563eb color=#ffffff radius=10 size=18
        button "CONTINUE SAVE" does=continue w=320 h=46 bg=#1e293b color=#e2e8f0 border=#475569 radius=10 size=16
        button "SETTINGS" does=open_settings w=320 h=46 bg=#1e293b color=#e2e8f0 border=#475569 radius=10 size=16
        button "QUIT" does=quit w=320 h=44 bg=#0f172a color=#94a3b8 border=#334155 radius=10 size=15
      text "BUILD 0.4.2  |  PRESS ENTER TO LAUNCH" size=12 color=#64748b
    panel w=490 pad=28 gap=14 anchor=mid_right bg=#0f172ae6 border=#38bdf8
      text "SEASON III: SKYWARD" size=14 bold=true color=#38bdf8
      text "Patch Highlights" size=24 bold=true color=#f8fafc
      text "- 42 procedural PBR materials" size=14 color=#cbd5e1
      text "- Single GPU pool at 200k+ sparks" size=14 color=#cbd5e1
      text "- Live hot-reloaded UI layouts" size=14 color=#cbd5e1
      bar label="Season Pass" value=72 max=100 accent=#22c55e w=420 h=18

screen action_hud fade=0.15 slide=0 bg=#142033
  stack w=100% h=100% anchor=stretch
    panel w=330 pad=16 gap=10 anchor=top_left bg=#090f1acc border=#334155
      row gap=10
        text "VANGUARD" size=16 bold=true color=#f8fafc
        text "LV 14" size=14 bold=true color=#facc15
      bar label="HP" value=player.health.now max=player.health.max accent=#ef4444 w=292 h=22
      bar label="SHIELD" value=player.shield.now max=100 accent=#38bdf8 w=292 h=16
      bar label="STAMINA" value=player.stamina.now max=100 accent=#22c55e w=292 h=14
    panel w=300 pad=14 gap=6 anchor=top_right bg=#090f1acc border=#334155
      text prefix="SCORE  " bind=player.score.now size=18 bold=true color=#f8fafc
      text "WAVE 04  |  COMBO x6" size=14 color=#fbbf24
      text "OBJECTIVE: HOLD THE BRIDGE" size=12 color=#94a3b8
    panel pad=14 gap=10 anchor=bottom_center bg=#090f1ad8 border=#38bdf8
      row gap=18
        column gap=2 w=270
          text "PULSE CARBINE" size=14 bold=true color=#38bdf8
          text "28 / 140 AMMO" size=16 bold=true color=#f8fafc
        button "[Q] DASH" does=dash w=132 h=40 bg=#1e293b color=#e2e8f0 radius=8 size=14
        button "[E] FLARE" does=flare w=132 h=40 bg=#1e293b color=#fbbf24 radius=8 size=14

screen inventory fade=0.2 slide=12 bg=#0b1220
  row w=100% h=100% pad=36 gap=24 anchor=stretch
    panel w=280 pad=20 gap=12 bg=#0f172ae8 border=#334155
      text "LOADOUT" size=18 bold=true color=#38bdf8
      text "ARMOR: 68  |  SPEED: 1.12x" size=13 color=#94a3b8
      text "WEIGHT: 18.4 / 30.0 kg" size=13 color=#cbd5e1
      bar label="Carry" value=61 max=100 accent=#f59e0b w=236 h=14
      button "HELMET: IRON VISOR" does=slot_head w=236 h=40 bg=#1e293b radius=8 size=13
      button "ARMOR: ASHPLATE" does=slot_chest w=236 h=40 bg=#1e293b radius=8 size=13
      button "WEAPON: SUNBLADE" does=slot_weapon w=236 h=40 bg=#1d4ed8 radius=8 size=13
    panel w=360 pad=20 gap=12 bg=#0f172ae8 border=#334155
      text "BACKPACK (7 / 24)" size=18 bold=true color=#f8fafc
      list items="Sunblade|Aegis Buckler|Health Tonic x3|Smoke Bomb x2|Cipher Key|Copper Ingot x5|Ash Cloak" row_h=40 w=316 h=310 selected=0 does=pick_item
    panel w=320 pad=22 gap=12 bg=#0f172ae8 border=#f59e0b
      text "SUNBLADE" size=24 bold=true color=#fbbf24
      text "RARE LONGSWORD" size=13 bold=true color=#38bdf8
      text "Tempered steel that holds fire along the fuller. Deals +18 bonus burn damage." size=14 color=#cbd5e1
      text "ATK 54   CRIT 16%   WT 4.2 kg" size=14 bold=true color=#f8fafc
      row gap=10
        button "EQUIP" does=equip w=132 h=44 bg=#2563eb radius=8 size=15
        button "DROP" does=drop w=132 h=44 bg=#7f1d1d radius=8 size=15

screen dialogue fade=0.2 slide=18 bg=#0e1626
  stack w=100% h=100% anchor=stretch
    panel w=92% pad=24 gap=16 anchor=bottom_center bg=#0b1120ed border=#38bdf8
      row gap=20
        image "warden.png" w=110 h=110 radius=12 bg=#1e293b
        column gap=8 w=82%
          text "WARDEN KALE  |  WATCHTOWER" size=14 bold=true color=#fbbf24
          text "The harbor lamps went dark before dawn. If you mean to cross the viaduct, take the signal flare and stay off the cobbles." size=17 color=#f8fafc
      row gap=14
        button "1. Take the flare" does=dlg_yes w=300 h=44 bg=#2563eb radius=8 size=14
        button "2. Who cut cables?" does=dlg_who w=300 h=44 bg=#1e293b border=#475569 radius=8 size=14
        button "3. Another way" does=dlg_no w=260 h=44 bg=#1e293b border=#475569 radius=8 size=14

screen settings fade=0.2 slide=10 bg=#09111f
  panel w=780 pad=28 gap=14 anchor=center bg=#0f172af0 border=#38bdf8
    row gap=12
      text "SETTINGS" size=26 bold=true color=#f8fafc
      button "VIDEO" does=tab_video w=110 h=34 bg=#2563eb radius=6 size=13
      button "AUDIO" does=tab_audio w=110 h=34 bg=#1e293b radius=6 size=13
      button "INPUT" does=tab_input w=110 h=34 bg=#1e293b radius=6 size=13
    row gap=24
      column w=340 gap=10
        text "MASTER VOLUME" size=13 bold=true color=#94a3b8
        slider label="Master" value=78 min=0 max=100 w=320 does=set_master
        text "MUSIC VOLUME" size=13 bold=true color=#94a3b8
        slider label="Music" value=55 min=0 max=100 w=320 does=set_music
        text "FIELD OF VIEW (DEG)" size=13 bold=true color=#94a3b8
        slider label="FOV" value=85 min=60 max=115 w=320 does=set_fov
      column w=340 gap=12
        toggle "V-Sync" checked=true does=toggle_vsync
        toggle "Subtitles" checked=true does=toggle_subs
        toggle "Screen Shake" checked=false does=toggle_shake
        toggle "Bloom & Glow" checked=true does=toggle_bloom
        text "RESOLUTION: 1920 x 1080  (BORDERLESS)" size=13 color=#cbd5e1
    row gap=12
      button "APPLY" does=apply w=160 h=44 bg=#16a34a radius=8 size=14
      button "RESET" does=reset w=150 h=44 bg=#1e293b border=#475569 radius=8 size=14
      button "BACK" does=back w=140 h=44 bg=#0f172a border=#334155 radius=8 size=14

screen results fade=0.25 slide=16 bg=#0a1220
  panel w=780 pad=32 gap=16 anchor=center bg=#0f172af0 border=#facc15
    text "VICTORY" size=42 bold=true color=#facc15
    text "SECTOR 4 CLEARED  |  RANK S" size=18 bold=true color=#38bdf8
    row gap=16
      panel w=220 pad=14 gap=4 bg=#1e293b border=#334155
        text "CLEAR TIME" size=12 color=#94a3b8
        text "04:18.6" size=24 bold=true color=#f8fafc
      panel w=220 pad=14 gap=4 bg=#1e293b border=#334155
        text "ACCURACY" size=12 color=#94a3b8
        text "87.4%" size=24 bold=true color=#22c55e
      panel w=220 pad=14 gap=4 bg=#1e293b border=#334155
        text "FINAL SCORE" size=12 color=#94a3b8
        text prefix="" bind=player.score.now size=24 bold=true color=#fbbf24
    text "EXPERIENCE  +1,450 XP  (LEVEL 14 -> 15)" size=14 bold=true color=#cbd5e1
    bar label="XP" value=84 max=100 accent=#a855f7 w=640 h=20
    row gap=16
      button "PLAY AGAIN" does=rematch w=220 h=48 bg=#2563eb radius=10 size=16
      button "MAIN MENU" does=menu w=220 h=48 bg=#1e293b border=#475569 radius=10 size=16
"##;

fn make_world() -> World {
    let mut w = World::new();
    let hp = Schema::new(
        "health",
        vec![
            Field::new("now", Kind::F32).default(Value::F32(74.0)),
            Field::new("max", Kind::F32).default(Value::F32(100.0)),
        ],
    )
    .unwrap();
    let sh = Schema::new("shield", vec![Field::new("now", Kind::F32).default(Value::F32(58.0))]).unwrap();
    let st = Schema::new("stamina", vec![Field::new("now", Kind::F32).default(Value::F32(82.0))]).unwrap();
    let sc = Schema::new("score", vec![Field::new("now", Kind::I32).default(Value::I32(14850))]).unwrap();
    let (h, s1, s2, s3) = (w.define(hp).unwrap(), w.define(sh).unwrap(), w.define(st).unwrap(), w.define(sc).unwrap());
    let p = w.spawn(Some("player"));
    w.add(p, h).unwrap();
    w.add(p, s1).unwrap();
    w.add(p, s2).unwrap();
    w.add(p, s3).unwrap();
    w
}

fn blit(sheet: &mut [u8], sw: u32, dx: u32, dy: u32, src: &[u8], w: u32, h: u32) {
    for y in 0..h {
        let s = (y * w * 4) as usize;
        let d = (((dy + y) * sw + dx) * 4) as usize;
        sheet[d..d + (w * 4) as usize].copy_from_slice(&src[s..s + (w * 4) as usize]);
    }
}

fn render_sheet(names: &[&str], w: u32, h: u32, font_scale: f32, out_name: &str) {
    let mut world = make_world();
    let mut ui = UiSystem::from_text(SCREENS_UI);
    ui.font_scale = font_scale;
    let font = BitmapTestFont;
    let (cols, rows) = (3u32, 2u32);
    let mut sheet = vec![0u8; (w * cols * h * rows * 4) as usize];
    for (i, &name) in names.iter().enumerate() {
        assert!(ui.set_screen(name), "missing screen {name}");
        for _ in 0..40 {
            ui.update(&mut world, 1.0 / 60.0);
        }
        let mut dl = DrawList::default();
        ui.paint_to(Vec2::new(w as f32, h as f32), &font, &mut dl);
        let canvas = rasterize(&dl, w, h, aero_math::Vec4::new(0.02, 0.03, 0.06, 1.0), &font);
        blit(&mut sheet, w * cols, (i as u32 % cols) * w, (i as u32 / cols) * h, &canvas.pixels, w, h);
    }
    let dir = PathBuf::from("target/interface/out");
    let _ = fs::create_dir_all(&dir);
    let png = encode_png_rgba8(&RgbaImage { width: w * cols, height: h * rows, pixels: sheet }).unwrap();
    fs::write(dir.join(out_name), png).unwrap();
}

fn main() {
    let names = ["main_menu", "action_hud", "inventory", "dialogue", "settings", "results"];
    // 1. 1280x720 sheet
    render_sheet(&names, 1280, 720, 1.0, "ui_sheet_720.png");
    // 2. 1920x1080 sheet (downscaled by 2x? No, full crisp 1920x1080 individual screens + 2x3 compact sheet)
    let mut world = make_world();
    let mut ui = UiSystem::from_text(SCREENS_UI);
    let font = BitmapTestFont;
    let dir = PathBuf::from("target/interface/out");
    let _ = fs::create_dir_all(&dir);
    for (name, w, h, scale, fname) in [
        ("action_hud", 1920u32, 1080u32, 1.0f32, "ui_hud_1080.png"),
        ("main_menu", 2560, 1080, 1.0, "ui_menu_2560x1080.png"),
        ("action_hud", 2560, 1080, 1.0, "ui_hud_2560x1080.png"),
    ] {
        ui.font_scale = scale;
        ui.set_screen(name);
        for _ in 0..40 { ui.update(&mut world, 1.0 / 60.0); }
        let mut dl = DrawList::default();
        ui.paint_to(Vec2::new(w as f32, h as f32), &font, &mut dl);
        let canvas = rasterize(&dl, w, h, aero_math::Vec4::new(0.02, 0.03, 0.06, 1.0), &font);
        let png = encode_png_rgba8(&RgbaImage { width: w, height: h, pixels: canvas.pixels }).unwrap();
        fs::write(dir.join(fname), png).unwrap();
    }
    // 3. 1.5x text scale check
    render_sheet(&names, 1280, 720, 1.5, "ui_scale15.png");
    println!("Wrote ui_sheet_720.png, ui_hud_1080.png, ui_menu_2560x1080.png, ui_hud_2560x1080.png, ui_scale15.png");
    println!("Agent see(action_hud): {}", {
        ui.font_scale = 1.0;
        ui.set_screen("action_hud");
        for _ in 0..40 { ui.update(&mut world, 1.0 / 60.0); }
        ui.see()
    });
}
