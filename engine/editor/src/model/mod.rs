//! Pure editor state and logic, cleanly separated from Rune drawing.

pub mod assets;
pub mod commands;
pub mod complete;
pub mod math;
pub mod parse;
pub mod tree;

#[cfg(test)]
mod tests;

use aero_live::view::Eyes;
use assets::AssetEntry;
use math::{CamView, Vec3};
use parse::{ComponentSchema, DiffLine, EntityData, LogLine, PerfSample};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnState {
    Offline,
    Starting,
    Connecting,
    Connected,
    Reconnecting,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeftTab {
    Things,
    Files,
    Changes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RightTab {
    Details,
    Tuning,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BottomTab {
    Console,
    Log,
    Perf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GizmoMode {
    Select,
    Move,
    Rotate,
    Scale,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GizmoSpace {
    World,
    Local,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GizmoAxis {
    X,
    Y,
    Z,
    XY,
    YZ,
    XZ,
}

#[derive(Clone, Debug)]
pub struct ChangeRecord {
    pub id: u64,
    pub time_secs: f64,
    pub author: String,
    pub summary: String,
    pub entity: String,
    pub revert_cmd: Option<String>,
    pub from_editor_undo: bool,
}

#[derive(Clone, Debug)]
pub struct ConsoleEntry {
    pub sent: String,
    pub reply: String,
    pub is_error: bool,
}

#[derive(Clone, Debug)]
pub struct EditorModel {
    pub folder: String,
    pub socket_path: String,
    pub conn: ConnState,
    pub last_error: String,
    pub last_info: String,
    pub latency_ms: f32,
    pub tick: u64,
    pub pace_label: String,
    pub recording: bool,
    pub record_name: String,

    pub entities: Vec<EntityData>,
    pub schemas: BTreeMap<String, ComponentSchema>,
    pub verbs: Vec<String>,
    pub assets: Vec<AssetEntry>,

    pub selection: Vec<String>,
    pub select_anchor: Option<String>,
    pub collapsed: BTreeSet<String>,
    pub search_query: String,
    pub asset_filter: String,
    pub log_warn_only: bool,

    pub left_tab: LeftTab,
    pub right_tab: RightTab,
    pub bottom_tab: BottomTab,
    pub gizmo_mode: GizmoMode,
    pub gizmo_space: GizmoSpace,
    pub active_axis: Option<GizmoAxis>,
    pub hover_axis: Option<GizmoAxis>,
    pub snap_enabled: bool,
    pub snap_pos: f32,
    pub snap_rot: f32,
    pub snap_scale: f32,
    pub free_cam: bool,
    pub play_mode: bool,
    pub cam: CamView,
    pub cam_vel: Vec3,
    pub held_keys: BTreeSet<String>,
    pub cam_looking: bool,

    /// Exact camera and frame metadata of the picture currently shown in the viewport.
    pub shown_eyes: Eyes,
    pub shown_frame: u64,
    pub shown_size: [u32; 2],
    pub view_fps: f32,
    pub view_latency_ms: f32,
    pub ui_frame_ms: f32,
    pub view_alive: bool,
    pub shot_ms: f32,
    pub box_select: Option<([f32; 2], [f32; 2])>,

    pub logs: Vec<LogLine>,
    pub perf: Vec<PerfSample>,
    pub console: Vec<ConsoleEntry>,
    pub cmd_history: Vec<String>,
    pub cmd_hist_idx: Option<usize>,

    pub undo_stack: Vec<String>,
    pub redo_stack: Vec<String>,
    pub changes: Vec<ChangeRecord>,
    pub next_change_id: u64,
    pub now_secs: f64,
}

impl Default for EditorModel {
    fn default() -> Self {
        Self::new(String::new())
    }
}

impl EditorModel {
    pub fn new(folder: String) -> Self {
        let socket_path = if folder.is_empty() {
            String::new()
        } else {
            format!("{}/.aero/live", folder.trim_end_matches('/'))
        };
        let verbs = vec![
            "ls", "get", "find", "near", "changes", "set", "add", "del", "copy", "rename",
            "undo", "try", "claim", "unclaim", "more", "help", "shot", "view", "pace", "step",
            "save", "load", "record", "replay", "log", "perf", "play", "ui", "quit",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        let cam = CamView::default();
        let shown_eyes = cam.to_eyes();
        Self {
            folder,
            socket_path,
            conn: ConnState::Offline,
            last_error: String::new(),
            last_info: String::new(),
            latency_ms: 0.0,
            tick: 0,
            pace_label: "real".into(),
            recording: false,
            record_name: "take1".into(),
            entities: Vec::new(),
            schemas: BTreeMap::new(),
            verbs,
            assets: Vec::new(),
            selection: Vec::new(),
            select_anchor: None,
            collapsed: BTreeSet::new(),
            search_query: String::new(),
            asset_filter: String::new(),
            log_warn_only: false,
            left_tab: LeftTab::Things,
            right_tab: RightTab::Details,
            bottom_tab: BottomTab::Console,
            gizmo_mode: GizmoMode::Move,
            gizmo_space: GizmoSpace::World,
            active_axis: None,
            hover_axis: None,
            snap_enabled: true,
            snap_pos: 0.25,
            snap_rot: 15.0,
            snap_scale: 0.1,
            free_cam: false,
            play_mode: false,
            cam,
            cam_vel: Vec3::ZERO,
            held_keys: BTreeSet::new(),
            cam_looking: false,
            shown_eyes,
            shown_frame: 0,
            shown_size: [0, 0],
            view_fps: 0.0,
            view_latency_ms: 0.0,
            ui_frame_ms: 0.0,
            view_alive: false,
            shot_ms: 0.0,
            box_select: None,
            logs: Vec::new(),
            perf: Vec::new(),
            console: Vec::new(),
            cmd_history: Vec::new(),
            cmd_hist_idx: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            changes: Vec::new(),
            next_change_id: 1,
            now_secs: 0.0,
        }
    }

    pub fn set_folder(&mut self, folder: String) {
        self.folder = folder;
        self.socket_path = if self.folder.is_empty() {
            String::new()
        } else {
            format!("{}/.aero/live", self.folder.trim_end_matches('/'))
        };
        if !self.folder.is_empty() {
            self.assets = assets::scan_assets(std::path::Path::new(&self.folder));
        }
    }

    pub fn primary_entity(&self) -> Option<&EntityData> {
        let first = self.selection.first()?;
        self.entities.iter().find(|e| &e.name == first)
    }

    pub fn apply_entity_patch(&mut self, upsert: Vec<EntityData>, removed: Vec<String>) {
        if !removed.is_empty() {
            self.entities.retain(|e| !removed.iter().any(|r| r == &e.name));
        }
        for ent in upsert {
            if let Some(slot) = self.entities.iter_mut().find(|e| e.name == ent.name) {
                *slot = ent;
            } else {
                self.entities.push(ent);
            }
        }
        self.sync_selection();
    }

    pub fn note_editor_edit(&mut self, cmd: &str) {
        let trimmed = cmd.trim();
        if trimmed.is_empty() { return; }
        self.undo_stack.push(trimmed.to_string());
        if self.undo_stack.len() > 100 { self.undo_stack.remove(0); }
        self.redo_stack.clear();
        self.push_change("editor", trimmed, "", None, true);
    }

    pub fn pop_undo(&mut self) -> Option<String> {
        let cmd = self.undo_stack.pop()?;
        self.redo_stack.push(cmd);
        Some("undo".into())
    }

    pub fn pop_redo(&mut self) -> Option<String> {
        let cmd = self.redo_stack.pop()?;
        self.undo_stack.push(cmd.clone());
        Some(cmd)
    }

    pub fn record_diffs(&mut self, diffs: Vec<DiffLine>) {
        for d in diffs {
            self.push_change("agent/sim", &d.summary, &d.entity, d.revert_cmd, false);
        }
        self.prune_changes();
    }

    pub fn push_change(
        &mut self,
        author: &str,
        summary: &str,
        entity: &str,
        revert_cmd: Option<String>,
        from_editor_undo: bool,
    ) {
        let id = self.next_change_id;
        self.next_change_id += 1;
        self.changes.insert(
            0,
            ChangeRecord {
                id,
                time_secs: self.now_secs,
                author: author.to_string(),
                summary: summary.to_string(),
                entity: entity.to_string(),
                revert_cmd,
                from_editor_undo,
            },
        );
        if self.changes.len() > 120 { self.changes.truncate(120); }
    }

    pub fn prune_changes(&mut self) {
        let cutoff = self.now_secs - 60.0;
        self.changes.retain(|c| c.time_secs >= cutoff);
    }

    pub fn push_console(&mut self, sent: &str, reply: &str) {
        let is_error = reply.contains("ERROR");
        self.console.push(ConsoleEntry {
            sent: sent.to_string(),
            reply: reply.to_string(),
            is_error,
        });
        if self.console.len() > 200 {
            self.console.drain(..100);
        }
    }

    pub fn push_cmd_history(&mut self, cmd: &str) {
        let t = cmd.trim();
        if t.is_empty() { return; }
        if self.cmd_history.last().map(String::as_str) != Some(t) {
            self.cmd_history.push(t.to_string());
        }
        if self.cmd_history.len() > 100 { self.cmd_history.remove(0); }
        self.cmd_hist_idx = None;
    }

    pub fn step_cmd_history(&mut self, up: bool) -> Option<String> {
        if self.cmd_history.is_empty() { return None; }
        let len = self.cmd_history.len();
        let next = match (self.cmd_hist_idx, up) {
            (None, true) => len - 1,
            (Some(i), true) => i.saturating_sub(1),
            (Some(i), false) if i + 1 < len => i + 1,
            (Some(_), false) => {
                self.cmd_hist_idx = None;
                return Some(String::new());
            }
            (None, false) => return None,
        };
        self.cmd_hist_idx = Some(next);
        Some(self.cmd_history[next].clone())
    }

    pub fn push_perf(&mut self, sample: PerfSample) {
        self.perf.push(sample);
        if self.perf.len() > 120 {
            self.perf.remove(0);
        }
    }

    pub fn warn_error_count(&self) -> usize {
        self.logs.iter().filter(|l| l.level != parse::LogLevel::Info).count()
    }

    pub fn tree_rows(&self) -> Vec<tree::TreeRow> {
        tree::build_tree(&self.entities, &self.search_query, &self.collapsed, true)
    }

    pub fn sync_selection(&mut self) {
        self.selection.retain(|s| self.entities.iter().any(|e| &e.name == s));
    }

    pub fn snap_vec(&self, v: Vec3) -> Vec3 {
        if self.snap_enabled { v.snapped(self.snap_pos) } else { v }
    }

    /// Integrates smooth, time-based camera flight from held WASD/QE/Shift keys.
    /// Returns `true` if the camera moved this frame.
    pub fn step_camera(&mut self, dt: f32) -> bool {
        if self.play_mode || dt <= 0.0 {
            return false;
        }
        let dt = dt.clamp(0.0, 0.05);
        let mut dir = Vec3::ZERO;
        let has = |k: &str| self.held_keys.contains(k);
        if has("w") { dir = dir.add(self.cam.forward()); }
        if has("s") { dir = dir.sub(self.cam.forward()); }
        if has("d") { dir = dir.add(self.cam.right()); }
        if has("a") { dir = dir.sub(self.cam.right()); }
        if has("e") { dir = dir.add(Vec3::Y); }
        if has("q") { dir = dir.sub(Vec3::Y); }

        let speed_mul = if has("shift") { 3.0 } else { 1.0 };
        let target_vel = if dir.len() > 1e-4 {
            dir.normalize_or(Vec3::ZERO).mul(self.cam.fly_speed * speed_mul)
        } else {
            Vec3::ZERO
        };

        let blend = 1.0 - (-14.0 * dt).exp();
        self.cam_vel = self.cam_vel.lerp(target_vel, blend);
        if self.cam_vel.len() < 0.002 && target_vel == Vec3::ZERO {
            self.cam_vel = Vec3::ZERO;
            return false;
        }
        if !self.free_cam {
            self.cam = CamView::from_eyes(self.shown_eyes);
            self.free_cam = true;
        }
        let step = self.cam_vel.mul(dt);
        self.cam.position = self.cam.position.add(step);
        self.cam.orbit_pivot = self.cam.orbit_pivot.add(step);
        true
    }
}
