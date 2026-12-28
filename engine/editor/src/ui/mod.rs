//! Root Rune UI state, `Viewer` + live-link polling, Play-in-Editor, terrain sculpting, and bindings.

pub mod atmosphere;
pub mod bottom_dock;
pub mod controls;
pub mod demo;
pub mod icons;
pub mod left_dock;
pub mod material_panel;
pub mod palette_view;
pub mod right_dock;
pub mod terrain_bar;
pub mod topbar;
pub mod viewport;
pub mod viewport_gizmo;
pub mod widgets;

use crate::link::{Dropped, LinkEvent, LinkHandle, LinkReq};
use crate::model::assets::scan_assets;
use crate::model::commands::{
    AssetKind, cmd_del_entities, cmd_pack_group, cmd_paste_entities, cmd_place_asset,
    cmd_set_field, cmd_set_multi, cmd_tuning_set,
};
use crate::model::mat_preview::{LOOK_PRESETS, MatParams, render_sphere_rgba};
use crate::model::math::{CamView, Vec3};
use crate::model::palette::palette_items;
use crate::model::tree::TreeRow;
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
    pub mat_ball_pixels: Pixels,
    pub mat_ball_key: u64,
    pub look_swatches: BTreeMap<&'static str, Pixels>,

    pub tree_cache: Vec<TreeRow>,
    pub tree_cache_ver: u64,

    pub search_edit: TextEdit,
    pub asset_edit: TextEdit,
    pub palette_search_edit: TextEdit,
    pub palette_speech_edit: TextEdit,
    pub pack_edit: TextEdit,
    pub cmd_edit: TextEdit,
    pub rename_edit: TextEdit,
    pub field_edit: TextEdit,

    pub renaming: Option<String>,
    pub editing_field: Option<String>,
    pub open_entity_picker: Option<String>,
    pub collapsed_comps: BTreeSet<String>,
    pub show_add_comp: bool,
    pub show_pack_bar: bool,
    pub vp_drop_hover: bool,
    pub vp_last_size: (f32, f32),
    pub vp_scale: f32,
    pub last_wish: Option<Wish>,

    pub drag_mode: viewport::DragMode,
    pub drag_ent: Option<String>,
    pub drag_sent_preview: bool,
    pub drag_last_frame: u64,
    pub drag_last_val: String,

    pub play_look_accum: [f32; 2],
    pub auto_start: bool,
    pub demo_mode: bool,
    pub initial_select: Option<String>,
    last_poll_secs: f64,
    last_play_sent_secs: f64,
    last_ground_query_secs: f64,
    ui_time_ema: f32,
}

impl AppState {
    pub fn new(folder: String, auto_start: bool) -> Self {
        let mut model = EditorModel::new(String::new());
        if !folder.is_empty() {
            model.set_folder(folder);
        }
        let mut look_swatches = BTreeMap::new();
        for preset in &LOOK_PRESETS {
            let rgba = render_sphere_rgba(&preset.params, 40);
            look_swatches.insert(preset.name, Pixels::from_rgba(40, 40, rgba));
        }
        let default_ball = render_sphere_rgba(&MatParams::default(), 96);
        let mat_ball_pixels = Pixels::from_rgba(96, 96, default_ball);
        let mut palette_speech_edit = TextEdit::default();
        palette_speech_edit.text = "Hello!".into();
        Self {
            model,
            link: None,
            viewer: None,
            viewport_pixels: Pixels::new(),
            thumbs: BTreeMap::new(),
            mat_ball_pixels,
            mat_ball_key: 0,
            look_swatches,
            tree_cache: Vec::new(),
            tree_cache_ver: 0,
            search_edit: TextEdit::default(),
            asset_edit: TextEdit::default(),
            palette_search_edit: TextEdit::default(),
            palette_speech_edit,
            pack_edit: TextEdit::default(),
            cmd_edit: TextEdit::default(),
            rename_edit: TextEdit::default(),
            field_edit: TextEdit::default(),
            renaming: None,
            editing_field: None,
            open_entity_picker: None,
            collapsed_comps: BTreeSet::new(),
            show_add_comp: false,
            show_pack_bar: false,
            vp_drop_hover: false,
            vp_last_size: (744.0, 620.0),
            vp_scale: 1.0,
            last_wish: None,
            drag_mode: viewport::DragMode::None,
            drag_ent: None,
            drag_sent_preview: false,
            drag_last_frame: u64::MAX,
            drag_last_val: String::new(),
            play_look_accum: [0.0; 2],
            auto_start,
            demo_mode: false,
            initial_select: None,
            last_poll_secs: 0.0,
            last_play_sent_secs: 0.0,
            last_ground_query_secs: 0.0,
            ui_time_ema: 0.0,
        }
    }

    pub fn rebuild_tree_cache(&mut self) {
        self.tree_cache = self.model.tree_rows();
        self.tree_cache_ver = self.tree_cache_ver.wrapping_add(1);
    }

    pub fn refresh_material_ball(&mut self) {
        let Some(ent) = self.model.primary_entity() else { return };
        if !ent.components.contains_key("material") { return; }
        let params = MatParams::from_entity(ent);
        let key = params.cache_key();
        if key != self.mat_ball_key {
            self.mat_ball_key = key;
            let rgba = render_sphere_rgba(&params, 96);
            self.mat_ball_pixels.replace(96, 96, rgba);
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

    /// Starts or stops Play-in-Editor (`F5`).
    /// Saves a snapshot before playing and restores the exact world on stop.
    pub fn toggle_play_mode(&mut self) {
        self.model.play_mode = !self.model.play_mode;
        self.model.held_keys.clear();
        self.model.cam_vel = Vec3::ZERO;
        self.play_look_accum = [0.0; 2];
        if self.model.play_mode {
            self.model.terrain.active = false;
            self.model.free_cam = false;
            self.model.play_mouse_locked = true;
            self.model.play_started_secs = self.model.now_secs;
            self.model.play_has_snapshot = true;
            self.send_raw("save _editor_play_snap; pace real", false);
            self.model.pace_label = "real".into();
            self.push_cam_wish();
            self.model.last_info = "playing (Esc frees mouse · F5 stops & restores world)".into();
        } else {
            self.model.play_mouse_locked = false;
            if self.model.play_has_snapshot {
                self.model.play_has_snapshot = false;
                self.send_raw("load _editor_play_snap", false);
                self.refresh_all();
            }
            self.model.last_info = "stopped play · world restored".into();
        }
    }

    pub fn queue_play_look(&mut self, dx: f32, dy: f32) {
        self.play_look_accum[0] += dx;
        self.play_look_accum[1] += dy;
    }

    pub fn send_play_cmd(&mut self, cmd: &str) {
        if let Some(link) = &self.link {
            link.send(LinkReq::PlayStep(cmd.to_string()));
        }
    }

    pub fn toggle_terrain_mode(&mut self) {
        self.model.terrain.active = !self.model.terrain.active;
        if self.model.terrain.active {
            if !self.model.has_terrain() {
                self.model.last_info = "land tools active (add a `terrain` entity to sculpt)".into();
            } else {
                self.model.last_info = "land brush active ([ / ] size · LMB sculpt · T exit)".into();
            }
        } else {
            self.model.terrain.path_points.clear();
            self.model.terrain.stroke_active = false;
            self.model.last_info = "land brush closed".into();
        }
    }

    pub fn update_terrain_hover(&mut self, hit: Vec3) {
        let prev = self.model.terrain.hover_hit;
        self.model.terrain.hover_hit = Some(Vec3::new(hit.x, prev.map(|p| p.y).unwrap_or(hit.y), hit.z));
        if self.model.has_terrain() && self.model.now_secs - self.last_ground_query_secs >= 0.08 {
            let moved = self
                .model
                .terrain
                .last_query_xz
                .is_none_or(|[ox, oz]| (ox - hit.x).hypot(oz - hit.z) > 0.35);
            if moved {
                self.last_ground_query_secs = self.model.now_secs;
                self.model.terrain.last_query_xz = Some([hit.x, hit.z]);
                if let Some(link) = &self.link {
                    link.send(LinkReq::QueryGroundAt { x: hit.x, z: hit.z });
                }
            }
        }
    }

    pub fn begin_terrain_stroke(&mut self, hit: Vec3) {
        self.model.terrain.stroke_active = true;
        self.model.terrain.stroke_dabs = 0;
        self.model.terrain.last_dab_xz = None;
        if self.model.terrain.tool == crate::model::terrain::TerrainTool::Flatten
            && self.model.terrain.flatten_height.is_none()
        {
            self.model.terrain.flatten_height = Some(hit.y);
        }
        self.dab_terrain_stroke(hit);
    }

    pub fn dab_terrain_stroke(&mut self, hit: Vec3) {
        let spacing = (self.model.terrain.radius * 0.35).clamp(0.6, 12.0);
        if let Some([ox, oz]) = self.model.terrain.last_dab_xz {
            if (ox - hit.x).hypot(oz - hit.z) < spacing {
                return;
            }
        }
        if let Some(cmd) = self.model.terrain.cmd_dab(hit.x, hit.z, hit.y) {
            self.model.terrain.last_dab_xz = Some([hit.x, hit.z]);
            self.model.terrain.stroke_dabs += 1;
            self.send_raw(&cmd, false);
        }
    }

    pub fn end_terrain_stroke(&mut self) {
        let count = self.model.terrain.stroke_dabs;
        let tool_lbl = self.model.terrain.tool.label();
        self.model.terrain.stroke_active = false;
        self.model.terrain.stroke_dabs = 0;
        self.model.terrain.last_dab_xz = None;
        if count > 0 {
            let label = format!("terrain {tool_lbl} ({count} dabs)");
            self.model.note_editor_batch(count, &label);
            self.model.last_info = format!("{label} · Ctrl+Z undoes whole stroke");
        }
    }

    pub fn commit_terrain_path(&mut self) {
        if let Some(cmd) = self.model.terrain.cmd_path() {
            let label = format!("ground {} ({} pts)", self.model.terrain.tool.label(), self.model.terrain.path_points.len());
            self.model.terrain.path_points.clear();
            self.send_edit(&cmd);
            self.model.last_info = label;
        }
    }

    pub fn toggle_entity_hidden(&mut self, name: &str) {
        let has_model = self.model.entities.iter().any(|e| e.name == name && e.components.contains_key("model"));
        let currently_hidden = self.model.is_hidden(name);
        if has_model {
            let next = if currently_hidden { "1" } else { "0" };
            if let Some(e) = self.model.entities.iter_mut().find(|e| e.name == name) {
                e.components.entry("model".into()).or_default().insert("visible".into(), next.into());
            }
            self.model.hidden_local.remove(name);
            self.send_edit(&cmd_set_field(name, "model", "visible", next));
        } else if currently_hidden {
            self.model.hidden_local.remove(name);
        } else {
            self.model.hidden_local.insert(name.to_string());
        }
        self.rebuild_tree_cache();
    }

    pub fn toggle_entity_locked(&mut self, name: &str) {
        if !self.model.locked.remove(name) {
            self.model.locked.insert(name.to_string());
        }
        self.rebuild_tree_cache();
    }

    pub fn copy_selected(&mut self) {
        let items: Vec<_> = self
            .model
            .selection
            .iter()
            .filter_map(|n| self.model.entities.iter().find(|e| &e.name == n).cloned())
            .collect();
        if !items.is_empty() {
            let n = items.len();
            self.model.clipboard = items;
            self.model.last_info = format!("copied {n} item(s)");
        }
    }

    pub fn paste_clipboard(&mut self) {
        if self.model.clipboard.is_empty() { return; }
        let items = self.model.clipboard.clone();
        let cmds = cmd_paste_entities(&items, Vec3::new(1.5, 0.0, 0.0));
        let count = cmds.len();
        let batch = cmds.join("; ");
        self.send_edit(&batch);
        self.model.last_info = format!("pasted {count} item(s)");
    }

    pub fn delete_selected(&mut self) {
        let targets: Vec<String> = self
            .model
            .selection
            .iter()
            .filter(|n| !self.model.is_locked(n))
            .cloned()
            .collect();
        if targets.is_empty() {
            if !self.model.selection.is_empty() {
                self.model.last_info = "selection is locked".into();
            }
            return;
        }
        let cmd = cmd_del_entities(&targets);
        self.send_edit(&cmd);
        self.model.selection.retain(|s| !targets.contains(s));
    }

    pub fn toggle_pack_bar(&mut self) {
        if self.model.selection.is_empty() {
            self.model.last_info = "select entities first to pack a prefab".into();
            return;
        }
        self.show_pack_bar = !self.show_pack_bar;
        if self.show_pack_bar && self.pack_edit.text.trim().is_empty() {
            let base = self.model.selection.first().map(String::as_str).unwrap_or("group");
            self.pack_edit.text = format!("{base}.aero");
        }
    }

    pub fn commit_pack_group(&mut self) {
        let fname = self.pack_edit.text.trim().to_string();
        if fname.is_empty() || self.model.selection.is_empty() {
            self.show_pack_bar = false;
            return;
        }
        let cmd = cmd_pack_group(&fname, &self.model.selection);
        self.send_raw(&cmd, true);
        self.show_pack_bar = false;
        self.rescan_assets();
        self.model.last_info = format!("packed {} -> {fname}", self.model.selection.len());
    }

    pub fn placement_point_ahead(&self) -> Vec3 {
        let eyes = &self.model.shown_eyes;
        let q = crate::model::math::Quat::from_array(eyes.rotation).normalize();
        let fwd = q.rot(Vec3::new(0.0, 0.0, -1.0));
        let pos = Vec3::from_array(eyes.position);
        let base_y = if self.model.has_terrain() {
            self.model.terrain.hover_hit.map(|h| h.y).unwrap_or(pos.y - 2.0)
        } else {
            0.0
        };
        let flat = Vec3::new(fwd.x, 0.0, fwd.z).normalize_or(Vec3::new(0.0, 0.0, -1.0));
        self.model.snap_vec(Vec3::new(pos.x + flat.x * 5.0, base_y, pos.z + flat.z * 5.0))
    }

    pub fn spawn_palette_item(&mut self, item_id: &str, pos: Vec3) {
        let Some(item) = palette_items().iter().find(|it| it.id == item_id) else { return };
        let cmd = item.spawn_command(pos, &self.model.palette_speech);
        self.send_edit(&cmd);
        self.model.last_info = format!("placed {}", item.name);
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
        if comp == "material" { self.refresh_material_ball(); }
    }

    pub fn preview_drag_field(&mut self, ent: &str, comp: &str, field: &str, value: &str) {
        self.preview_field_tuning(ent, comp, field, value, false);
    }

    pub fn preview_field_tuning(&mut self, ent: &str, comp: &str, field: &str, value: &str, tuning: bool) {
        if let Some(e) = self.model.entities.iter_mut().find(|e| e.components.contains_key(comp) && (tuning || e.name == ent)) {
            e.components.entry(comp.to_string()).or_default().insert(field.to_string(), value.to_string());
        }
        if comp == "material" { self.refresh_material_ball(); }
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
        if let Some(e) = self.model.entities.iter_mut().find(|e| e.components.contains_key(comp) && (tuning || e.name == ent)) {
            e.components.entry(comp.to_string()).or_default().insert(field.to_string(), value.to_string());
        }
        if comp == "material" { self.refresh_material_ball(); }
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
    s.rebuild_tree_cache();
    s.refresh_material_ball();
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
        s.rebuild_tree_cache();
        dirty = true;
    }
    if s.model.asset_filter != s.asset_edit.text {
        s.model.asset_filter = s.asset_edit.text.clone();
        dirty = true;
    }
    if s.model.palette_search != s.palette_search_edit.text {
        s.model.palette_search = s.palette_search_edit.text.clone();
        dirty = true;
    }
    if s.model.palette_speech != s.palette_speech_edit.text {
        s.model.palette_speech = s.palette_speech_edit.text.clone();
        dirty = true;
    }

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
                // When Land mode starts without a hover point, seed the ring at the viewport center.
                if s.model.terrain.active && s.model.terrain.hover_hit.is_none() && s.model.has_terrain() {
                    let q = crate::model::math::Quat::from_array(eyes.rotation).normalize();
                    let fwd = q.rot(Vec3::new(0.0, 0.0, -1.0));
                    let pos = Vec3::from_array(eyes.position);
                    let aim = Vec3::new(pos.x + fwd.x * 16.0, pos.y + fwd.y * 16.0, pos.z + fwd.z * 16.0);
                    s.update_terrain_hover(aim);
                }
            }
            ViewerEvent::Picked { name, additive } => {
                if !name.is_empty() && s.model.is_locked(&name) {
                    s.model.last_info = format!("{name} is locked");
                } else if name.is_empty() {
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
                s.refresh_material_ball();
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

    let link_events = s.link.as_ref().map(LinkHandle::drain).unwrap_or_default();
    let mut tree_dirty = false;
    for ev in link_events {
        dirty = true;
        match ev {
            LinkEvent::Starting => s.model.conn = ConnState::Starting,
            LinkEvent::Connecting { reconnecting } => {
                s.model.conn = if reconnecting { ConnState::Reconnecting } else { ConnState::Connecting };
            }
            LinkEvent::Connected { latency_ms } => {
                s.model.conn = ConnState::Connected;
                if latency_ms > 0.0 { s.model.latency_ms = latency_ms; }
                s.model.last_error.clear();
            }
            LinkEvent::Latency(rtt) => {
                s.model.latency_ms = if s.model.latency_ms <= 0.01 {
                    rtt
                } else {
                    s.model.latency_ms * 0.65 + rtt * 0.35
                };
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
                tree_dirty = true;
                s.refresh_material_ball();
            }
            LinkEvent::EntityPatch { upsert, removed, tick } => {
                s.model.apply_entity_patch(upsert, removed);
                s.model.tick = tick;
                tree_dirty = true;
                s.refresh_material_ball();
            }
            LinkEvent::GroundAt { x, z, height, slope, look } => {
                s.model.terrain.hover_hit = Some(Vec3::new(x, height, z));
                s.model.terrain.hover_info = format!("slope {slope:.2} {look}");
            }
            LinkEvent::Surface { point, what } => {
                let pos = Vec3::from_array(point);
                match what {
                    Dropped::Palette(id) => s.spawn_palette_item(id, pos),
                    Dropped::Asset(path, kind) => s.place_asset_at(&path, kind, pos),
                }
            }
            LinkEvent::ClaimConflict { who, pattern } => {
                s.model.note_claim(&who, &pattern);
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
    if tree_dirty {
        s.rebuild_tree_cache();
    }

    if s.model.step_camera(dt) {
        s.push_cam_wish();
        dirty = true;
    }

    // Play-mode key + pointer-lock look forwarding via `play` bursts (fallback until `patch-editor.diff` applied).
    if s.model.play_mode && now - s.last_play_sent_secs >= 0.18 {
        let mut moves = Vec::new();
        let has = |k: &str| s.model.held_keys.contains(k);
        if has("w") { moves.push("forward"); }
        if has("s") { moves.push("back"); }
        if has("a") { moves.push("left"); }
        if has("d") { moves.push("right"); }
        if has("shift") && !moves.is_empty() { moves.push("sprint"); }
        let mut parts = Vec::new();
        if !moves.is_empty() {
            parts.push(format!("{} 0.16s", moves.join("+")));
        }
        let [lx, ly] = s.play_look_accum;
        self_drain_look(&mut s.play_look_accum, lx, ly, &mut parts);
        if has(" ") { parts.push("jump".into()); }
        if !parts.is_empty() {
            s.last_play_sent_secs = now;
            s.send_play_cmd(&format!("play {}", parts.join(", ")));
            dirty = true;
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

fn self_drain_look(accum: &mut [f32; 2], lx: f32, ly: f32, parts: &mut Vec<String>) {
    if lx.abs() > 4.0 {
        let deg = (lx.abs() * 0.18).clamp(2.0, 90.0);
        parts.push(format!("look {} {deg:.0}", if lx > 0.0 { "right" } else { "left" }));
        accum[0] = 0.0;
    }
    if ly.abs() > 6.0 {
        let deg = (ly.abs() * 0.14).clamp(2.0, 60.0);
        parts.push(format!("look {} {deg:.0}", if ly > 0.0 { "down" } else { "up" }));
        accum[1] = 0.0;
    }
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
        Key::Up => Some("w"),
        Key::Down => Some("s"),
        Key::Left => Some("a"),
        Key::Right => Some("d"),
        _ => None,
    }
}

pub fn on_key_capture(s: &mut AppState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.key == Key::Function(5) {
        s.toggle_play_mode();
        return true;
    }
    if ev.is_command('z') {
        if ev.mods.shift { s.do_redo(); } else { s.do_undo(); }
        return true;
    }
    if ev.key == Key::Escape {
        s.model.held_keys.clear();
        if s.model.play_mode {
            if s.model.play_mouse_locked {
                s.model.play_mouse_locked = false;
                s.model.last_info = "mouse freed · click viewport to lock · F5 stops & restores".into();
            } else {
                s.toggle_play_mode();
            }
            return true;
        }
        if s.model.terrain.active && !s.model.terrain.path_points.is_empty() {
            s.model.terrain.path_points.clear();
            return true;
        }
        if s.renaming.is_some() || s.editing_field.is_some() || s.open_entity_picker.is_some() || s.show_add_comp || s.show_pack_bar {
            s.renaming = None;
            s.editing_field = None;
            s.open_entity_picker = None;
            s.show_add_comp = false;
            s.show_pack_bar = false;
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
    if ev.is_command('c') {
        s.copy_selected();
        return true;
    }
    if ev.is_command('v') {
        s.paste_clipboard();
        return true;
    }
    if ev.is_command('a') {
        s.model.selection = s.tree_cache.iter().map(|r| r.name.clone()).collect();
        return true;
    }
    if ev.is_command('d') {
        s.copy_selected();
        s.paste_clipboard();
        return true;
    }
    if ev.key == Key::Function(2) {
        if let Some(first) = s.model.selection.first().cloned() {
            s.renaming = Some(first.clone());
            s.rename_edit.text = first;
            return true;
        }
    }
    if ev.key == Key::Enter && s.model.terrain.active && s.model.terrain.tool.is_path() {
        s.commit_terrain_path();
        return true;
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
            "[" => { s.model.terrain.radius = (s.model.terrain.radius - 1.5).max(1.0); true }
            "]" => { s.model.terrain.radius = (s.model.terrain.radius + 1.5).min(64.0); true }
            "t" | "T" => { s.toggle_terrain_mode(); true }
            " " => { s.toggle_pause(); true }
            "." => { s.send_raw("step 1t", false); true }
            "q" | "Q" => { s.model.terrain.active = false; s.model.gizmo_mode = GizmoMode::Select; true }
            "w" | "W" => { s.model.terrain.active = false; s.model.gizmo_mode = GizmoMode::Move; true }
            "e" | "E" => { s.model.terrain.active = false; s.model.gizmo_mode = GizmoMode::Rotate; true }
            "r" | "R" => { s.model.terrain.active = false; s.model.gizmo_mode = GizmoMode::Scale; true }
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
            if s.model.terrain.active && s.model.terrain.tool.is_path() && !s.model.terrain.path_points.is_empty() {
                s.model.terrain.path_points.pop();
                return true;
            }
            if !s.model.selection.is_empty() {
                s.delete_selected();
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
        .on_layout_tx(|s: &mut AppState, rect, _tx| {
            if rect[2] > 100.0 && (s.model.window_w - rect[2]).abs() > 1.0 {
                s.model.window_w = rect[2];
            }
        })
        .on_key_up(on_key_up)
        .child(topbar::view(s))
        .child(atmosphere::view(s))
        .child(mid)
        .child(bottom_dock::view(s))
}
