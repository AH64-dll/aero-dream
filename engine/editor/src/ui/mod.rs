//! Root Rune UI state, event polling, global shortcuts, and headless preview scenes.

pub mod bottom_dock;
pub mod left_dock;
pub mod right_dock;
pub mod topbar;
pub mod viewport;
pub mod widgets;

use crate::link::{LinkEvent, LinkHandle, LinkReq};
use crate::model::assets::{AssetEntry, scan_assets};
use crate::model::commands::{
    AssetKind, cmd_camera_place, cmd_del_entities, cmd_place_asset, cmd_set_field, cmd_set_multi,
    cmd_tuning_set,
};
use crate::model::math::Vec3;
use crate::model::parse::{LogLevel, LogLine, PerfSample, parse_ls_entities, parse_schema};
use crate::model::{BottomTab, ConnState, EditorModel, GizmoAxis, GizmoMode, LeftTab, RightTab};
use crate::theme;
use rune::{Cx, El, Key, KeyEvent, Pixels, TextEdit, Tx, Waker, col, row};
use std::collections::{BTreeMap, BTreeSet};

pub struct AppState {
    pub model: EditorModel,
    pub link: Option<LinkHandle>,
    pub viewport_pixels: Pixels,
    pub thumbs: BTreeMap<String, Pixels>,

    pub search_edit: TextEdit,
    pub asset_edit: TextEdit,
    pub cmd_edit: TextEdit,
    pub rename_edit: TextEdit,
    pub field_edit: TextEdit,

    pub renaming: Option<String>,
    pub editing_field: Option<String>,
    pub open_entity_picker: Option<String>,
    pub collapsed_comps: BTreeSet<String>,
    pub show_add_comp: bool,
    pub vp_drop_hover: bool,
    pub vp_last_size: (f32, f32),
    pub drag_start_val: Option<(String, Vec3, [f32; 3], Vec3)>,
    pub drag_cam_start: Option<(f32, f32)>,
    pub auto_start: bool,
    pub demo_mode: bool,
    last_preview_at: f64,
}

impl AppState {
    pub fn new(folder: String, auto_start: bool) -> Self {
        let mut model = EditorModel::new(String::new());
        if !folder.is_empty() {
            model.set_folder(folder);
        }
        Self {
            model,
            link: None,
            viewport_pixels: Pixels::new(),
            thumbs: BTreeMap::new(),
            search_edit: TextEdit::default(),
            asset_edit: TextEdit::default(),
            cmd_edit: TextEdit::default(),
            rename_edit: TextEdit::default(),
            field_edit: TextEdit::default(),
            renaming: None,
            editing_field: None,
            open_entity_picker: None,
            collapsed_comps: BTreeSet::new(),
            show_add_comp: false,
            vp_drop_hover: false,
            vp_last_size: (890.0, 650.0),
            drag_start_val: None,
            drag_cam_start: None,
            auto_start,
            demo_mode: false,
            last_preview_at: 0.0,
        }
    }

    pub fn start_link(&mut self, waker: Waker) {
        if self.demo_mode || self.link.is_some() || self.model.folder.is_empty() {
            return;
        }
        let link = LinkHandle::spawn(move || waker());
        link.send(LinkReq::LoadThumbs { assets: self.model.assets.clone() });
        link.send(LinkReq::Connect { folder: self.model.folder.clone(), start_game: self.auto_start });
        self.link = Some(link);
    }

    pub fn toggle_connect(&mut self) {
        if let Some(link) = &self.link {
            if self.model.conn == ConnState::Connected {
                link.send(LinkReq::Disconnect);
            } else {
                link.send(LinkReq::Connect { folder: self.model.folder.clone(), start_game: false });
            }
        }
    }

    pub fn restart_game(&mut self) {
        if let Some(link) = &self.link {
            link.send(LinkReq::RestartGame { folder: self.model.folder.clone() });
        }
    }

    pub fn rescan_assets(&mut self) {
        if !self.model.folder.is_empty() {
            self.model.assets = scan_assets(std::path::Path::new(&self.model.folder));
            if let Some(link) = &self.link {
                link.send(LinkReq::LoadThumbs { assets: self.model.assets.clone() });
            }
        }
    }

    pub fn send_raw(&mut self, cmd: &str, from_console: bool) {
        if let Some(link) = &self.link {
            link.send(LinkReq::Command { text: cmd.to_string(), from_console });
        }
    }

    pub fn send_edit(&mut self, cmd: &str) {
        self.model.note_editor_edit(cmd);
        self.send_raw(cmd, false);
    }

    pub fn apply_field_edit(&mut self, ent: &str, comp: &str, field: &str, value: &str, tuning: bool) {
        let cmd = if tuning {
            cmd_tuning_set(&self.model.entities, comp, field, value)
        } else if self.model.selection.len() > 1 && self.model.selection.iter().any(|s| s == ent) {
            let targets: Vec<String> = self
                .model
                .selection
                .iter()
                .filter(|name| {
                    self.model.entities.iter().any(|e| e.name == **name && e.components.contains_key(comp))
                })
                .cloned()
                .collect();
            for t in &targets {
                if let Some(e) = self.model.entities.iter_mut().find(|e| e.name == *t) {
                    e.components.entry(comp.to_string()).or_default().insert(field.to_string(), value.to_string());
                }
            }
            if targets.len() > 1 { cmd_set_multi(&targets, comp, field, value) } else { cmd_set_field(ent, comp, field, value) }
        } else {
            if let Some(e) = self.model.entities.iter_mut().find(|e| e.name == ent) {
                e.components.entry(comp.to_string()).or_default().insert(field.to_string(), value.to_string());
            }
            cmd_set_field(ent, comp, field, value)
        };
        self.send_edit(&cmd);
        self.request_shot();
    }

    pub fn preview_field(&mut self, ent: &str, comp: &str, field: &str, value: &str) {
        self.preview_field_tuning(ent, comp, field, value, false);
    }

    pub fn preview_field_tuning(&mut self, ent: &str, comp: &str, field: &str, value: &str, tuning: bool) {
        if let Some(e) = self.model.entities.iter_mut().find(|e| e.name == ent) {
            e.components.entry(comp.to_string()).or_default().insert(field.to_string(), value.to_string());
        }
        if self.model.now_secs - self.last_preview_at >= 0.06 {
            self.last_preview_at = self.model.now_secs;
            let cmd = if tuning {
                cmd_tuning_set(&self.model.entities, comp, field, value)
            } else {
                cmd_set_field(ent, comp, field, value)
            };
            self.send_raw(&cmd, false);
            self.request_shot();
        }
    }

    pub fn commit_gizmo_drag(&mut self, ent: &str, _axis: GizmoAxis) {
        let (field, fallback) = match self.model.gizmo_mode {
            GizmoMode::Move => ("position", "0,0,0"),
            GizmoMode::Rotate => ("rotation", "0,0,0"),
            GizmoMode::Scale => ("scale", "1,1,1"),
            GizmoMode::Select => return,
        };
        let val = self
            .model
            .entities
            .iter()
            .find(|e| e.name == ent)
            .and_then(|e| e.components.get("place"))
            .and_then(|m| m.get(field))
            .cloned()
            .unwrap_or_else(|| fallback.into());
        self.send_edit(&cmd_set_field(ent, "place", field, &val));
        self.request_shot();
    }

    pub fn request_shot(&self) {
        if let Some(link) = &self.link {
            let from = if self.model.free_cam { Some("editor-cam".into()) } else { None };
            link.send(LinkReq::Shot { from, width: self.model.desired_shot_width() });
        }
    }

    pub fn toggle_pause(&mut self) {
        let next = if self.model.pace_label == "step" { "real" } else { "step" };
        self.set_pace(next);
    }

    pub fn set_pace(&mut self, pace: &str) {
        self.model.pace_label = pace.to_string();
        self.send_raw(&format!("pace {pace}"), false);
    }

    pub fn toggle_record(&mut self) {
        if self.model.recording {
            self.model.recording = false;
            self.send_raw("record stop", true);
        } else {
            self.model.recording = true;
            let name = self.model.record_name.clone();
            self.send_raw(&format!("record {name}"), true);
        }
    }

    pub fn do_undo(&mut self) {
        if let Some(cmd) = self.model.pop_undo() {
            self.send_raw(&cmd, true);
        }
    }

    pub fn do_redo(&mut self) {
        if let Some(cmd) = self.model.pop_redo() {
            self.send_raw(&cmd, true);
        }
    }

    pub fn undo_change(&mut self, id: u64) {
        let Some(idx) = self.model.changes.iter().position(|c| c.id == id) else { return };
        let rec = self.model.changes.remove(idx);
        if rec.from_editor_undo {
            self.do_undo();
        } else if let Some(cmd) = rec.revert_cmd {
            self.send_raw(&cmd, true);
        }
    }

    pub fn toggle_free_cam(&mut self) {
        self.model.free_cam = !self.model.free_cam;
        if self.model.free_cam {
            // Start free camera from the game's highest-ranked camera entity if present.
            if let Some(cam_ent) = self.model.entities.iter().find(|e| e.components.contains_key("camera")) {
                if let Some(aff) = crate::model::parse::entity_affine(cam_ent, &self.model.entities) {
                    self.model.cam = crate::model::math::CamView::from_affine(aff, 1.05);
                }
            }
            self.sync_cam_and_shoot();
        } else {
            self.request_shot();
        }
    }

    pub fn dolly_cam(&mut self, amount: f32) {
        self.model.free_cam = true;
        let fwd = self.model.cam.forward();
        self.model.cam.position = self.model.cam.position.add(fwd.mul(amount));
        self.sync_cam_and_shoot();
    }

    pub fn frame_selected(&mut self) {
        if let Some(ent) = self.model.primary_entity() {
            if let Some(aff) = crate::model::parse::entity_affine(ent, &self.model.entities) {
                self.model.free_cam = true;
                self.model.cam.focus_on(aff.position, 4.5);
                self.sync_cam_and_shoot();
            }
        }
    }

    pub fn sync_cam_and_shoot(&mut self) {
        let exists = self.model.entities.iter().any(|e| e.name == "editor-cam");
        let cmd = cmd_camera_place(
            "editor-cam",
            self.model.cam.position,
            self.model.cam.yaw_deg,
            self.model.cam.pitch_deg,
            exists,
        );
        self.model.cam_dirty = false;
        self.send_raw(&cmd, false);
        self.request_shot();
    }

    pub fn fly_cam(&mut self, fwd_amt: f32, right_amt: f32, up_amt: f32) {
        self.model.free_cam = true;
        let delta = self
            .model
            .cam
            .forward()
            .mul(fwd_amt)
            .add(self.model.cam.right().mul(right_amt))
            .add(self.model.cam.up().mul(up_amt));
        self.model.cam.position = self.model.cam.position.add(delta);
        self.sync_cam_and_shoot();
    }

    pub fn place_asset_at(&mut self, rel_path: &str, kind: AssetKind, pos: Vec3) {
        let sel = self.model.selection.first().map(String::as_str);
        let cmd = cmd_place_asset(rel_path, kind, pos, sel);
        self.send_edit(&cmd);
        self.request_shot();
    }

    pub fn submit_console(&mut self) {
        let cmd = self.cmd_edit.text.trim().to_string();
        if cmd.is_empty() { return; }
        self.model.push_cmd_history(&cmd);
        self.model.bottom_tab = BottomTab::Console;
        self.send_raw(&cmd, true);
        self.cmd_edit.text.clear();
        self.cmd_edit.set_caret(0);
    }
}

pub fn setup(s: &mut AppState, waker: Waker) {
    s.start_link(waker);
}

pub fn poll(s: &mut AppState, now: f64, _tx: &mut Tx) -> bool {
    let mut dirty = false;
    if !s.demo_mode {
        s.model.now_secs = now;
    }
    if s.model.search_query != s.search_edit.text {
        s.model.search_query = s.search_edit.text.clone();
        dirty = true;
    }
    if s.model.asset_filter != s.asset_edit.text {
        s.model.asset_filter = s.asset_edit.text.clone();
        dirty = true;
    }
    let Some(link) = &s.link else { return dirty };
    let events = link.drain();
    for ev in events {
        dirty = true;
        match ev {
            LinkEvent::Starting => s.model.conn = ConnState::Starting,
            LinkEvent::Connecting { reconnecting } => {
                s.model.conn = if reconnecting { ConnState::Reconnecting } else { ConnState::Connecting };
            }
            LinkEvent::Connected { latency_ms } => {
                s.model.conn = ConnState::Connected;
                s.model.latency_ms = latency_ms;
                s.model.last_error.clear();
            }
            LinkEvent::Disconnected { why } => {
                s.model.conn = ConnState::Reconnecting;
                s.model.last_error = why;
            }
            LinkEvent::HelpIndex { verbs } => {
                if !verbs.is_empty() { s.model.verbs = verbs; }
            }
            LinkEvent::Schema(sc) => {
                s.model.schemas.insert(sc.name.clone(), sc);
            }
            LinkEvent::Entities { entities, tick } => {
                s.model.entities = entities;
                s.model.tick = tick;
                s.model.sync_selection();
            }
            LinkEvent::Perf(p) => s.model.push_perf(p),
            LinkEvent::Log(lines) => s.model.logs = lines,
            LinkEvent::Changes(diffs) => s.model.record_diffs(diffs),
            LinkEvent::Console { sent, reply } => s.model.push_console(&sent, &reply),
            LinkEvent::Error(e) => s.model.last_error = e,
            LinkEvent::ShotImage { width, height, rgba, ms } => {
                s.viewport_pixels.set(width, height, rgba);
                s.model.shot_size = (width, height);
                s.model.shot_ms = ms;
            }
            LinkEvent::Thumb { rel_path, width, height, rgba } => {
                let px = Pixels::from_rgba(width, height, rgba);
                s.thumbs.insert(rel_path, px);
            }
        }
    }
    s.model.prune_changes();
    dirty
}

pub fn on_key_capture(s: &mut AppState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.is_command('z') {
        if ev.mods.shift { s.do_redo(); } else { s.do_undo(); }
        return true;
    }
    if ev.key == Key::Escape {
        if s.renaming.is_some() || s.editing_field.is_some() || s.open_entity_picker.is_some() || s.show_add_comp {
            s.renaming = None;
            s.editing_field = None;
            s.open_entity_picker = None;
            s.show_add_comp = false;
            return true;
        }
        if tx.text_focused() {
            tx.blur();
            return true;
        }
    }
    if tx.text_focused() {
        return false;
    }
    if ev.is_command('d') {
        if let Some(name) = s.model.selection.first().cloned() {
            let cmd = crate::model::commands::cmd_copy_entity(&name, Vec3::new(1.5, 0.0, 0.0));
            s.send_edit(&cmd);
            return true;
        }
    }
    match &ev.key {
        Key::Up => {
            if ev.mods.shift { s.fly_cam(0.0, 0.0, 0.6); } else { s.fly_cam(0.8, 0.0, 0.0); }
            true
        }
        Key::Down => {
            if ev.mods.shift { s.fly_cam(0.0, 0.0, -0.6); } else { s.fly_cam(-0.8, 0.0, 0.0); }
            true
        }
        Key::Left => { s.fly_cam(0.0, -0.8, 0.0); true }
        Key::Right => { s.fly_cam(0.0, 0.8, 0.0); true }
        Key::Text(t) => match t.as_str() {
            " " => { s.toggle_pause(); true }
            "." => { s.send_raw("step 1t", false); true }
            "q" | "Q" => { s.model.gizmo_mode = GizmoMode::Select; true }
            "w" | "W" => { s.model.gizmo_mode = GizmoMode::Move; true }
            "e" | "E" => { s.model.gizmo_mode = GizmoMode::Rotate; true }
            "r" | "R" => { s.model.gizmo_mode = GizmoMode::Scale; true }
            "g" | "G" => { s.model.snap_enabled = !s.model.snap_enabled; true }
            "f" | "F" => { s.frame_selected(); true }
            "/" => { s.model.left_tab = LeftTab::Things; tx.focus("things-search", true); true }
            ":" => { tx.focus("cmd-input", true); true }
            _ => false,
        },
        Key::Delete | Key::Backspace => {
            if !s.model.selection.is_empty() {
                let cmd = cmd_del_entities(&s.model.selection);
                s.send_edit(&cmd);
                s.model.selection.clear();
                return true;
            }
            false
        }
        _ => false,
    }
}

pub fn view(s: &AppState, _cx: &mut Cx<AppState>) -> El {
    let mid = row()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(left_dock::view(s))
        .child(viewport::view(s))
        .child(right_dock::view(s));

    col()
        .key("root")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(theme::WELL)
        .child(topbar::view(s))
        .child(mid)
        .child(bottom_dock::view(s))
}

/// Seeds realistic scene data for headless screenshot inspection (`--scene overview|files|tuning|changes|perf`).
pub fn seed_demo_state(s: &mut AppState) {
    s.demo_mode = true;
    s.model.folder = "fixtures/lamp".into();
    s.model.conn = ConnState::Connected;
    s.model.latency_ms = 2.0;
    s.model.tick = 1482;
    s.model.pace_label = "step".into();
    s.model.now_secs = 42.0;

    for raw in [
        "place x5: Where it is, in its parent's space if it has a parent.\n  position: vec3 = 0,0,0 Metres.\n  rotation: quat = 0,0,0\n  scale: vec3 = 1,1,1 (-10000 to 10000)\n  parent: entity = none",
        "model x3: Something to see.\n  shape: text = \"\" An asset or built-in shape.\n  material: text = \"\"\n  tint: vec4 = 1,1,1,1 (0 to 1)\n  glow: f32 = 0 (0 to 1000)\n  visible: u32 = 1 (0 to 1)",
        "light x1: A lamp.\n  kind: u32 = 0 (0 to 2)\n  color: vec3 = 1,1,1 (0 to 1)\n  power: f32 = 100 (0 to 200000) Candela or lux.\n  reach: f32 = 10 (0.01 to 1000)\n  angle: f32 = 0.6 (0.01 to 1.55)",
        "camera x1: An eye.\n  angle: f32 = 1.05 (0.05 to 3)\n  near: f32 = 0.05 (0.001 to 10)\n  rank: i32 = 0",
        "sky x1: Air, light from the sky, and gravity.\n  hour: f32 = 15 (0 to 24)\n  clouds: f32 = 0.3 (0 to 1)\n  fog: f32 = 0 (0 to 100000)\n  fog_color: vec3 = 0.6,0.7,0.8 (0 to 1)\n  light: f32 = 1 (0 to 10)\n  wind: vec3 = 2,0,0.5 (-100 to 100)\n  gravity: f32 = 9.81 (-100 to 100)",
        "look x1: The last look of the picture.\n  bloom: f32 = 0.15 (0 to 2)\n  contrast: f32 = 1 (0 to 3)\n  saturation: f32 = 1 (0 to 3)\n  warmth: f32 = 0 (-1 to 1)\n  vignette: f32 = 0.15 (0 to 1)\n  grain: f32 = 0 (0 to 1)",
        "guard_ai x1: Script-invented patrol behavior.\n  alert: bool = false\n  patrol_speed: f32 = 2.4 (0 to 12)\n  target: entity = none",
    ] {
        if let Some(sc) = parse_schema(raw) {
            s.model.schemas.insert(sc.name.clone(), sc);
        }
    }

    s.model.entities = parse_ls_entities(
        "\
player: place position=0,1.5,5.5 | camera angle=1.05
signal-lamp: place position=0,0.4,0 rotation=18,0,0 | model shape=signal-lamp.glb tint=0.25,0.82,0.68,1 glow=1.4 | light color=0.2,0.9,0.72 power=420 reach=12
beacon-cap: place parent=signal-lamp position=0,1.15,0 scale=0.45,0.2,0.45 | model shape=cylinder
courtyard: place position=0,-0.5,0 scale=14,1,14 | model shape=box tint=0.24,0.28,0.34,1
wall-north: place position=0,1.2,-4 scale=10,3.4,0.25 | model shape=box material=tiles
sentinel: place position=2.6,0,-1.4 | model shape=capsule | guard_ai alert=true patrol_speed=3.1 target=player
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
    // Synthetic preview viewport & thumbnail so headless captures show realistic framing.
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
    s.model.shot_size = (w, h);
    s.model.shot_ms = 24.0;

    // Synthetic tile thumbnail for garden-stack.png.
    let mut th = Vec::with_capacity(48 * 48 * 4);
    for y in 0..48u32 {
        for x in 0..48u32 {
            let c = ((x / 8) + (y / 8)) % 2 == 0;
            if c { th.extend_from_slice(&[46, 134, 110, 255]); } else { th.extend_from_slice(&[28, 74, 68, 255]); }
        }
    }
    s.thumbs.insert("garden-stack.png".into(), Pixels::from_rgba(48, 48, th));

    s.model.push_change("builder-ai", "sentinel: guard_ai.patrol_speed 2.4 -> 3.1", "sentinel", Some("set sentinel.guard_ai.patrol_speed=2.4".into()), false);
    s.model.now_secs = 51.0;
    s.model.push_change("editor", "set signal-lamp.light.power=420", "signal-lamp", None, true);
    s.model.now_secs = 55.0;
    s.model.undo_stack.push("set signal-lamp.light.power=420".into());

    s.model.logs = vec![
        LogLine { level: LogLevel::Info, text: "loaded signal-lamp.glb (2480 tris, 1 clip: pulse)".into() },
        LogLine { level: LogLevel::Warn, text: "WARNING sentinel missing collider; falling back to bounds".into() },
        LogLine { level: LogLevel::Info, text: "shader sky.wgsl reloaded in 18 ms".into() },
        LogLine { level: LogLevel::Error, text: "ERROR missing audio source 'door-creak.ogg'".into() },
    ];
    s.model.push_console("set signal-lamp.light.power=420", "ok");
    s.model.push_console("ls signal-lamp", "signal-lamp: place rotation=18,0,0 | model shape=signal-lamp.glb | light power=420");
    s.cmd_edit.text = "set signal-lamp.".into();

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
    ]
}
