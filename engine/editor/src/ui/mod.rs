//! Root Rune UI state, `Viewer` + live-link polling, smooth camera controls, and keyboard bindings.

pub mod bottom_dock;
pub mod controls;
pub mod demo;
pub mod left_dock;
pub mod right_dock;
pub mod topbar;
pub mod viewport;
pub mod viewport_gizmo;
pub mod widgets;

use crate::link::{LinkEvent, LinkHandle, LinkReq};
use crate::model::assets::scan_assets;
use crate::model::commands::{
    AssetKind, cmd_copy_entity, cmd_del_entities, cmd_place_asset, cmd_set_field, cmd_set_multi,
    cmd_tuning_set,
};
use crate::model::math::{CamView, Vec3};
use crate::model::{BottomTab, ConnState, EditorModel, GizmoMode, GizmoSpace, LeftTab};
use crate::theme;
use crate::viewer::{ViewerCmd, ViewerEvent, ViewerHandle};
use aero_live::view::{MOST, Wish};
use rune::{Cx, El, Key, KeyEvent, Pixels, TextEdit, Tx, Waker, col, row};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

pub use demo::scenes;

pub struct AppState {
    pub model: EditorModel,
    pub link: Option<LinkHandle>,
    pub viewer: Option<ViewerHandle>,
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
    pub vp_scale: f32,
    pub last_wish: Option<Wish>,

    pub drag_mode: viewport::DragMode,
    pub drag_ent: Option<String>,
    pub drag_sent_preview: bool,
    pub drag_last_frame: u64,
    pub drag_last_val: String,

    pub auto_start: bool,
    pub demo_mode: bool,
    pub initial_select: Option<String>,
    last_poll_secs: f64,
    last_play_sent_secs: f64,
    ui_time_ema: f32,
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
            viewer: None,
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
            vp_last_size: (744.0, 620.0),
            vp_scale: 1.0,
            last_wish: None,
            drag_mode: viewport::DragMode::None,
            drag_ent: None,
            drag_sent_preview: false,
            drag_last_frame: u64::MAX,
            drag_last_val: String::new(),
            auto_start,
            demo_mode: false,
            initial_select: None,
            last_poll_secs: 0.0,
            last_play_sent_secs: 0.0,
            ui_time_ema: 0.0,
        }
    }

    pub fn start_link(&mut self, waker: Waker) {
        if self.demo_mode || self.link.is_some() || self.model.folder.is_empty() {
            return;
        }
        let w1 = waker.clone();
        let w2 = waker;
        let viewer = ViewerHandle::spawn(self.viewport_pixels.clone(), move || w1());
        self.viewer = Some(viewer);
        let link = LinkHandle::spawn(move || w2());
        link.send(LinkReq::LoadThumbs { assets: self.model.assets.clone() });
        link.send(LinkReq::Connect { folder: self.model.folder.clone(), start_game: self.auto_start });
        self.link = Some(link);
    }

    pub fn desired_view_size(&self) -> [u32; 2] {
        let w = ((self.vp_last_size.0 * self.vp_scale).round() as u32).clamp(64, MOST[0]);
        let h = ((self.vp_last_size.1 * self.vp_scale).round() as u32).clamp(64, MOST[1]);
        [(w & !1).max(64), (h & !1).max(64)]
    }

    pub fn update_vp_metrics(&mut self, w: f32, h: f32, scale: f32) {
        if w < 16.0 || h < 16.0 {
            return;
        }
        let changed = (self.vp_last_size.0 - w).abs() > 1.0
            || (self.vp_last_size.1 - h).abs() > 1.0
            || (self.vp_scale - scale).abs() > 0.01;
        self.vp_last_size = (w, h);
        self.vp_scale = scale.max(1.0);
        if changed {
            self.push_cam_wish();
        }
    }

    pub fn push_cam_wish(&mut self) {
        let wish = Wish {
            size: self.desired_view_size(),
            eyes: self.model.free_cam.then(|| self.model.cam.to_eyes()),
        };
        if self.last_wish == Some(wish) {
            return;
        }
        self.last_wish = Some(wish);
        if let Some(v) = &self.viewer {
            v.send(ViewerCmd::Wish(wish));
        }
    }

    pub fn ensure_free_cam(&mut self) {
        if !self.model.free_cam {
            self.model.cam = CamView::from_eyes(self.model.shown_eyes);
            self.model.free_cam = true;
        }
    }

    pub fn return_game_cam(&mut self) {
        self.model.free_cam = false;
        self.model.cam.flat = 0.0;
        self.model.cam_vel = Vec3::ZERO;
        self.model.last_info = "game camera".into();
        self.push_cam_wish();
    }

    pub fn toggle_play_mode(&mut self) {
        self.model.play_mode = !self.model.play_mode;
        self.model.held_keys.clear();
        self.model.cam_vel = Vec3::ZERO;
        if self.model.play_mode {
            self.model.free_cam = false;
            self.push_cam_wish();
            self.model.last_info = "play mode active (Esc to exit)".into();
        } else {
            self.model.last_info = "edit mode".into();
        }
    }

    pub fn send_play_cmd(&mut self, cmd: &str) {
        if let Some(link) = &self.link {
            link.send(LinkReq::PlayStep(cmd.to_string()));
        }
    }

    pub fn toggle_connect(&mut self) {
        if let Some(link) = &self.link {
            if self.model.conn == ConnState::Connected {
                link.send(LinkReq::Disconnect);
                if let Some(v) = &self.viewer { v.send(ViewerCmd::Close); }
            } else {
                link.send(LinkReq::Connect { folder: self.model.folder.clone(), start_game: false });
            }
        }
    }

    pub fn restart_game(&mut self) {
        if let Some(v) = &self.viewer { v.send(ViewerCmd::Close); }
        if let Some(link) = &self.link {
            link.send(LinkReq::RestartGame { folder: self.model.folder.clone() });
        }
    }

    pub fn refresh_all(&mut self) {
        if let Some(link) = &self.link {
            link.send(LinkReq::RefreshAll);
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

    pub fn request_pick(&self, u: f32, v: f32, additive: bool) {
        if let Some(viewer) = &self.viewer {
            viewer.send(ViewerCmd::Pick { x: u, y: v, additive });
        }
    }

    pub fn request_png_shot(&mut self) {
        if let Some(link) = &self.link {
            let [w, _] = self.desired_view_size();
            link.send(LinkReq::Shot { width: w.clamp(256, 1920) });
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
    }

    /// Coalesces drag updates to at most ONE `set` per shown picture, atomically replacing the
    /// prior preview via `undo; set ...` so the entire drag is ONE single undo step.
    pub fn preview_drag_field(&mut self, ent: &str, comp: &str, field: &str, value: &str) {
        self.preview_field_tuning(ent, comp, field, value, false);
    }

    pub fn preview_field_tuning(&mut self, ent: &str, comp: &str, field: &str, value: &str, tuning: bool) {
        if let Some(e) = self.model.entities.iter_mut().find(|e| e.name == ent) {
            e.components.entry(comp.to_string()).or_default().insert(field.to_string(), value.to_string());
        }
        if value == self.drag_last_val {
            return;
        }
        if self.model.shown_frame == self.drag_last_frame && self.drag_sent_preview {
            return;
        }
        let cmd = if tuning {
            cmd_tuning_set(&self.model.entities, comp, field, value)
        } else {
            cmd_set_field(ent, comp, field, value)
        };
        self.drag_last_frame = self.model.shown_frame;
        self.drag_last_val = value.to_string();
        let undo_prev = self.drag_sent_preview;
        self.drag_sent_preview = true;
        if let Some(link) = &self.link {
            link.send(LinkReq::DragSet { undo_prev, cmd });
        }
    }

    pub fn commit_drag_field(&mut self, ent: &str, comp: &str, field: &str, value: &str) {
        self.commit_field_tuning(ent, comp, field, value, false);
    }

    pub fn commit_field_tuning(&mut self, ent: &str, comp: &str, field: &str, value: &str, tuning: bool) {
        let cmd = if tuning {
            cmd_tuning_set(&self.model.entities, comp, field, value)
        } else {
            cmd_set_field(ent, comp, field, value)
        };
        if let Some(e) = self.model.entities.iter_mut().find(|e| e.name == ent) {
            e.components.entry(comp.to_string()).or_default().insert(field.to_string(), value.to_string());
        }
        let undo_prev = self.drag_sent_preview;
        self.drag_sent_preview = false;
        self.drag_last_val.clear();
        self.model.note_editor_edit(&cmd);
        if let Some(link) = &self.link {
            link.send(LinkReq::DragSet { undo_prev, cmd });
        }
    }

    pub fn cancel_drag_preview(&mut self) {
        if self.drag_sent_preview {
            self.drag_sent_preview = false;
            self.drag_last_val.clear();
            self.send_raw("undo", false);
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

    pub fn frame_selected(&mut self) {
        let Some(ent) = self.model.primary_entity() else { return };
        let Some(aff) = crate::model::parse::entity_affine(ent, &self.model.entities) else { return };
        let size = aff.scale.x.abs().max(aff.scale.y.abs()).max(aff.scale.z.abs()).max(1.0);
        self.ensure_free_cam();
        self.model.cam.focus_on(aff.position, (size * 3.5).clamp(2.5, 40.0));
        self.push_cam_wish();
    }

    pub fn align_cam_axis(&mut self, yaw_deg: f32, pitch_deg: f32, label: &str) {
        self.ensure_free_cam();
        self.model.cam.align_axis(yaw_deg, pitch_deg);
        self.model.last_info = format!("view: {label}");
        self.push_cam_wish();
    }

    pub fn place_asset_at(&mut self, rel_path: &str, kind: AssetKind, pos: Vec3) {
        let sel = self.model.selection.first().map(String::as_str);
        let cmd = cmd_place_asset(rel_path, kind, pos, sel);
        self.send_edit(&cmd);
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
    let t0 = Instant::now();
    let mut dirty = false;
    let dt = if s.last_poll_secs > 0.0 { (now - s.last_poll_secs).clamp(0.0, 0.05) as f32 } else { 0.0 };
    s.last_poll_secs = now;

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

    // Drain Viewer events (frame metadata, pick replies, lost stream).
    let viewer_events = s.viewer.as_ref().map(ViewerHandle::drain).unwrap_or_default();
    for ev in viewer_events {
        dirty = true;
        match ev {
            ViewerEvent::Opened => {
                s.model.view_alive = true;
                s.last_wish = None;
                s.push_cam_wish();
            }
            ViewerEvent::FrameInfo { number, tick, size, eyes, fps, latency_ms } => {
                s.model.shown_frame = number;
                s.model.tick = tick.max(s.model.tick);
                s.model.shown_size = size;
                s.model.shown_eyes = eyes;
                s.model.view_fps = fps;
                if latency_ms > 0.0 { s.model.view_latency_ms = latency_ms; }
                s.model.view_alive = true;
            }
            ViewerEvent::Picked { name, additive } => {
                if name.is_empty() {
                    if !additive { s.model.selection.clear(); }
                } else if additive {
                    if let Some(pos) = s.model.selection.iter().position(|x| x == &name) {
                        s.model.selection.remove(pos);
                    } else {
                        s.model.selection.push(name);
                    }
                } else {
                    s.model.selection = vec![name];
                }
            }
            ViewerEvent::Lost => {
                s.model.view_alive = false;
                if let Some(link) = &s.link {
                    link.send(LinkReq::RequestView);
                }
            }
            ViewerEvent::Error(e) => {
                s.model.last_error = e;
            }
        }
    }

    // Drain live-link events.
    let link_events = s.link.as_ref().map(LinkHandle::drain).unwrap_or_default();
    for ev in link_events {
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
                s.model.view_alive = false;
                s.model.last_error = why;
                if let Some(v) = &s.viewer { v.send(ViewerCmd::Close); }
            }
            LinkEvent::ViewPath(path) => {
                if let Some(v) = &s.viewer {
                    v.send(ViewerCmd::Open(path));
                }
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
                if let Some(want) = s.initial_select.take() {
                    if s.model.entities.iter().any(|e| e.name == want) {
                        s.model.selection = vec![want];
                    }
                }
                s.model.sync_selection();
            }
            LinkEvent::EntityPatch { upsert, removed, tick } => {
                s.model.apply_entity_patch(upsert, removed);
                s.model.tick = tick;
            }
            LinkEvent::Perf(p) => s.model.push_perf(p),
            LinkEvent::Log(lines) => s.model.logs = lines,
            LinkEvent::Changes(diffs) => s.model.record_diffs(diffs),
            LinkEvent::Console { sent, reply } => s.model.push_console(&sent, &reply),
            LinkEvent::Info(msg) => {
                s.model.last_info = msg;
                s.model.last_error.clear();
            }
            LinkEvent::Error(e) => s.model.last_error = e,
            LinkEvent::ShotSaved { ms, .. } => s.model.shot_ms = ms,
            LinkEvent::Thumb { rel_path, width, height, rgba } => {
                s.thumbs.insert(rel_path, Pixels::from_rgba(width, height, rgba));
            }
        }
    }

    // Smooth, time-based camera flight when keys are held.
    if s.model.step_camera(dt) {
        s.push_cam_wish();
        dirty = true;
    }

    // Play-mode key forwarding via `play` commands.
    if s.model.play_mode && now - s.last_play_sent_secs >= 0.22 {
        let mut moves = Vec::new();
        let has = |k: &str| s.model.held_keys.contains(k);
        if has("w") { moves.push("forward"); }
        if has("s") { moves.push("back"); }
        if has("a") { moves.push("left"); }
        if has("d") { moves.push("right"); }
        if has("shift") && !moves.is_empty() { moves.push("sprint"); }
        let mut parts = Vec::new();
        if !moves.is_empty() {
            parts.push(format!("{} 0.2s", moves.join("+")));
        }
        if has(" ") {
            parts.push("jump".into());
        }
        if !parts.is_empty() {
            s.last_play_sent_secs = now;
            s.send_play_cmd(&format!("play {}", parts.join(", ")));
        }
    }

    s.model.prune_changes();
    let elapsed_ms = t0.elapsed().as_secs_f32() * 1000.0;
    s.ui_time_ema = if s.ui_time_ema <= 0.0001 {
        elapsed_ms
    } else {
        s.ui_time_ema * 0.85 + elapsed_ms * 0.15
    };
    s.model.ui_frame_ms = s.ui_time_ema;
    dirty
}

fn held_key_name(key: &Key) -> Option<&'static str> {
    match key {
        Key::Text(t) => match t.to_ascii_lowercase().as_str() {
            "w" => Some("w"),
            "a" => Some("a"),
            "s" => Some("s"),
            "d" => Some("d"),
            "q" => Some("q"),
            "e" => Some("e"),
            " " => Some(" "),
            _ => None,
        },
        _ => None,
    }
}

pub fn on_key_capture(s: &mut AppState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.is_command('z') {
        if ev.mods.shift { s.do_redo(); } else { s.do_undo(); }
        return true;
    }
    if ev.key == Key::Escape {
        s.model.held_keys.clear();
        if s.model.play_mode {
            s.toggle_play_mode();
            return true;
        }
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
        s.model.selection.clear();
        return true;
    }
    if tx.text_focused() {
        return false;
    }
    if ev.is_command('d') {
        if let Some(name) = s.model.selection.first().cloned() {
            let cmd = cmd_copy_entity(&name, Vec3::new(1.5, 0.0, 0.0));
            s.send_edit(&cmd);
            return true;
        }
    }
    if ev.mods.shift {
        s.model.held_keys.insert("shift".into());
    } else {
        s.model.held_keys.remove("shift");
    }
    if s.model.play_mode {
        if let Some(k) = held_key_name(&ev.key) {
            s.model.held_keys.insert(k.into());
            return true;
        }
        return false;
    }
    // Fly movement while holding keys (WASD/QE always fly smoothly when right-mouse held,
    // or in free-cam mode when not pressing single-letter gizmo shortcuts).
    if s.model.cam_looking {
        if let Some(k) = held_key_name(&ev.key) {
            if k != " " {
                s.model.held_keys.insert(k.into());
                return true;
            }
        }
    }
    match &ev.key {
        Key::Text(t) => match t.as_str() {
            "a" | "A" | "s" | "S" | "d" | "D" if s.model.free_cam => {
                s.model.held_keys.insert(t.to_ascii_lowercase());
                true
            }
            " " => { s.toggle_pause(); true }
            "." => { s.send_raw("step 1t", false); true }
            "q" | "Q" => { s.model.gizmo_mode = GizmoMode::Select; true }
            "w" | "W" => { s.model.gizmo_mode = GizmoMode::Move; true }
            "e" | "E" => { s.model.gizmo_mode = GizmoMode::Rotate; true }
            "r" | "R" => { s.model.gizmo_mode = GizmoMode::Scale; true }
            "x" | "X" => {
                s.model.gizmo_space = match s.model.gizmo_space {
                    GizmoSpace::World => GizmoSpace::Local,
                    GizmoSpace::Local => GizmoSpace::World,
                };
                true
            }
            "g" | "G" => { s.model.snap_enabled = !s.model.snap_enabled; true }
            "f" | "F" => { s.frame_selected(); true }
            "0" => { s.return_game_cam(); true }
            "1" => { s.align_cam_axis(if ev.mods.shift { 180.0 } else { 0.0 }, 0.0, if ev.mods.shift { "Back" } else { "Front" }); true }
            "3" => { s.align_cam_axis(if ev.mods.shift { -90.0 } else { 90.0 }, 0.0, if ev.mods.shift { "Left" } else { "Right" }); true }
            "7" => { s.align_cam_axis(0.0, if ev.mods.shift { 89.0 } else { -89.0 }, if ev.mods.shift { "Bottom" } else { "Top" }); true }
            "5" => {
                s.ensure_free_cam();
                s.model.cam.toggle_flat();
                s.model.last_info = if s.model.cam.flat > 0.0 { "projection: flat".into() } else { "projection: perspective".into() };
                s.push_cam_wish();
                true
            }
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

pub fn on_key_up(s: &mut AppState, ev: &KeyEvent, _tx: &mut Tx) -> bool {
    if !ev.mods.shift {
        s.model.held_keys.remove("shift");
    }
    if let Some(k) = held_key_name(&ev.key) {
        return s.model.held_keys.remove(k);
    }
    false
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
        .on_key_up(on_key_up)
        .child(topbar::view(s))
        .child(mid)
        .child(bottom_dock::view(s))
}
