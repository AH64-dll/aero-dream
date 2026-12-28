//! Center viewport driven by `aero_live::view::Viewer`, exact `Frame::eyes` gizmos,
//! real Play-in-Editor pointer lock, terrain sculpting ring, palette drops, and OS file import.

use crate::link::{Dropped, LinkReq};
use crate::model::commands::{classify_asset, import_dropped_file};
use crate::model::math::{Quat, Vec3, fit_rect, project_eyes, ray_eyes, ray_plane_hit};
use crate::model::parse::{entity_affine, fmt_vec, parse_vec3};
use crate::model::{EditorModel, GizmoAxis, GizmoMode, GizmoSpace};
use crate::theme;
use crate::ui::AppState;
use crate::ui::left_dock::AssetDrag;
use crate::ui::palette_view::PaletteDrag;
use crate::ui::terrain_bar;
use crate::ui::viewport_gizmo::{axis_dir, build_overlay, hit_gizmo, sample_axis_t, sample_plane_pt};
use crate::ui::widgets::{badge, icon_btn, pill_btn};
use rune::{
    Color, Cursor, Drag, El, Phase, PointerButton, SurfaceFit, WheelEvent, canvas, col, el, row,
    text,
};

#[derive(Clone, Copy, Debug)]
pub enum DragMode {
    None,
    Gizmo {
        axis: GizmoAxis,
        origin: Vec3,
        rot: Quat,
        base_pos: Vec3,
        base_rot: [f32; 3],
        base_scale: Vec3,
        start_t: f32,
        start_plane: Vec3,
        start_angle: f32,
    },
    TerrainStroke,
    Look { yaw0: f32, pitch0: f32 },
    Orbit { yaw0: f32, pitch0: f32 },
    Pan { start_pos: Vec3, start_pivot: Vec3 },
    BoxSelect { start: [f32; 2], additive: bool },
}

pub fn view(s: &AppState) -> El {
    let m = &s.model;
    let narrow = m.window_w < 1050.0;

    let mut tools = row()
        .key("vp-tools")
        .padding(3.0)
        .gap(2.0)
        .radius(6.0)
        .fill(theme::PILL_BG)
        .border_sides([1.0; 4], theme::BORDER_STRONG)
        .items_center()
        .wheel_passes_below()
        .absolute(10.0, 10.0)
        .child(icon_btn(
            "gm-sel",
            theme::icon_select(mode_c(!m.terrain.active && m.gizmo_mode == GizmoMode::Select)),
            "Select (Q)",
            !m.terrain.active && m.gizmo_mode == GizmoMode::Select,
            |s: &mut AppState| {
                s.model.terrain.active = false;
                s.model.gizmo_mode = GizmoMode::Select;
            },
        ))
        .child(icon_btn(
            "gm-mov",
            theme::icon_move(mode_c(!m.terrain.active && m.gizmo_mode == GizmoMode::Move)),
            "Move (W)",
            !m.terrain.active && m.gizmo_mode == GizmoMode::Move,
            |s: &mut AppState| {
                s.model.terrain.active = false;
                s.model.gizmo_mode = GizmoMode::Move;
            },
        ))
        .child(icon_btn(
            "gm-rot",
            theme::icon_rotate(mode_c(!m.terrain.active && m.gizmo_mode == GizmoMode::Rotate)),
            "Rotate (E)",
            !m.terrain.active && m.gizmo_mode == GizmoMode::Rotate,
            |s: &mut AppState| {
                s.model.terrain.active = false;
                s.model.gizmo_mode = GizmoMode::Rotate;
            },
        ))
        .child(icon_btn(
            "gm-scl",
            theme::icon_scale(mode_c(!m.terrain.active && m.gizmo_mode == GizmoMode::Scale)),
            "Scale (R)",
            !m.terrain.active && m.gizmo_mode == GizmoMode::Scale,
            |s: &mut AppState| {
                s.model.terrain.active = false;
                s.model.gizmo_mode = GizmoMode::Scale;
            },
        ))
        .child(el().w(1.0).h(14.0).fill(theme::BORDER))
        .child(pill_btn(
            "gm-land",
            "Land",
            m.terrain.active,
            |s: &mut AppState| s.toggle_terrain_mode(),
        ));
    if !narrow {
        tools = tools
            .child(pill_btn(
                "gm-space",
                if m.gizmo_space == GizmoSpace::World { "World" } else { "Local" },
                m.gizmo_space == GizmoSpace::Local,
                |s: &mut AppState| {
                    s.model.gizmo_space = match s.model.gizmo_space {
                        GizmoSpace::World => GizmoSpace::Local,
                        GizmoSpace::Local => GizmoSpace::World,
                    };
                },
            ))
            .child(pill_btn(
                "gm-proj",
                if m.cam.flat > 0.0 { "Flat" } else { "Persp" },
                m.cam.flat > 0.0,
                |s: &mut AppState| {
                    s.ensure_free_cam();
                    s.model.cam.toggle_flat();
                    s.push_cam_wish();
                },
            ))
            .child(pill_btn("gm-frame", "Frame", false, |s: &mut AppState| s.frame_selected()))
            .child(el().w(1.0).h(14.0).fill(theme::BORDER))
            .child(pill_btn("gm-shot", "Shot", false, |s: &mut AppState| s.request_png_shot()));
    }

    let res_label = if m.shown_size[0] > 0 {
        if m.view_fps >= 0.5 {
            format!("{}×{} · {:.0} fps", m.shown_size[0], m.shown_size[1], m.view_fps)
        } else {
            format!("{}×{}", m.shown_size[0], m.shown_size[1])
        }
    } else {
        "waiting...".into()
    };
    let cam_badge = if m.play_mode {
        let secs = (m.now_secs - m.play_started_secs).max(0.0);
        let lock_txt = if m.play_mouse_locked { "LOCKED" } else { "MOUSE FREE" };
        badge(format!("PLAY {secs:.0}s · {lock_txt}"), theme::OK, theme::OK_SOFT)
    } else if m.free_cam {
        pill_btn("vp-cam-mode", "FREE · 0 Game", true, |s: &mut AppState| s.return_game_cam())
    } else {
        badge("GAME CAM", theme::TEXT_DIM, theme::SURFACE)
    };
    let info = row()
        .key("vp-info")
        .padding(3.0)
        .px(5.0)
        .gap(6.0)
        .radius(6.0)
        .fill(theme::PILL_BG)
        .border_sides([1.0; 4], theme::BORDER_STRONG)
        .items_center()
        .wheel_passes_below()
        .pin(None, Some(10.0), Some(10.0), None)
        .child(cam_badge)
        .child(if narrow {
            el()
        } else {
            text(res_label).font(theme::mono(10.0, 500.0)).color(theme::TEXT_DIM)
        });

    let img_size = s.viewport_pixels.size();
    let has_frame = img_size.0 > 0 && img_size.1 > 0;
    let img_el = if has_frame {
        el().w_full().h_full().pixels_fit(&s.viewport_pixels, SurfaceFit::Fit)
    } else {
        el().w_full().h_full().center().child(
            col()
                .center()
                .gap(6.0)
                .child(canvas(theme::icon_cube(theme::BORDER_STRONG)).size(36.0, 36.0))
                .child(text("Connecting to live game stream...").font(theme::ui(12.0, 500.0)).color(theme::TEXT_MUTE)),
        )
    };

    let (vw, vh) = s.vp_last_size;
    let rect = if has_frame {
        fit_rect(vw.max(1.0), vh.max(1.0), img_size.0 as f32, img_size.1 as f32)
    } else {
        [0.0, 0.0, vw.max(1.0), vh.max(1.0)]
    };
    let overlay_shape = build_overlay(m, vw.max(1.0), vh.max(1.0), rect[0], rect[1], rect[2], rect[3], has_frame);
    let overlay_el = canvas(overlay_shape).w_full().h_full();

    let drop_hint = if s.vp_drop_hover {
        el().w_full()
            .h_full()
            .border_sides([2.0; 4], theme::ACCENT)
            .fill(theme::hexa(0x5E9BFF, 0.08))
            .center()
            .child(badge("Release to place on surface", theme::TEXT, theme::ACCENT_SOFT))
    } else if m.play_mode {
        el().w_full().h_full().border_sides([2.0; 4], theme::OK)
    } else if m.terrain.active {
        el().w_full().h_full().border_sides([1.5; 4], theme::hexa(0x5E9BFF, 0.55))
    } else {
        el()
    };

    let hint_txt = if m.play_mode {
        if m.play_mouse_locked {
            "WASD move · Shift sprint · Space jump · Mouse look · Esc free mouse · F5 stop & revert"
        } else {
            "Mouse free · Click viewport to lock · F5 stop & revert world"
        }
    } else if m.terrain.active {
        "LMB sculpt/paint · [ / ] brush size · Ctrl+Z undo whole stroke · T exit Land"
    } else {
        "RMB+WASD fly · MMB pan · Alt+LMB orbit · LMB pick/box · F5 play · T land · 0 game"
    };
    let hint_bar = row()
        .pin(None, None, Some(10.0), Some(10.0))
        .max_w((vw - 24.0).clamp(160.0, 560.0))
        .padding(3.0)
        .px(7.0)
        .radius(5.0)
        .fill(theme::PILL_BG)
        .border_sides([1.0; 4], theme::BORDER)
        .wheel_passes_below()
        .child(text(hint_txt).font(theme::mono(9.5, 400.0)).color(theme::TEXT_MUTE).truncate());

    let interactive = el()
        .key("vp-surface")
        .w_full()
        .h_full()
        .cursor(if m.play_mode && m.play_mouse_locked {
            Cursor::Crosshair
        } else if m.terrain.active {
            Cursor::Crosshair
        } else if m.active_axis.is_some() {
            Cursor::Crosshair
        } else if m.cam_looking {
            Cursor::Grabbing
        } else if m.hover_axis.is_some() {
            Cursor::Pointer
        } else {
            Cursor::Default
        })
        .pointer_buttons([PointerButton::Secondary, PointerButton::Middle])
        .pointer_lock(|s: &mut AppState, [dx, dy], _tx| {
            if s.model.play_mode {
                s.model.play_mouse_locked = true;
                s.queue_play_look(dx, dy);
            }
        })
        .on_layout_tx(|s: &mut AppState, rect, tx| {
            let scale = tx.scale().max(1.0);
            s.update_vp_metrics(rect[2], rect[3], scale);
        })
        .on_pointer_move_local(|s: &mut AppState, ev, _tx| {
            if s.model.active_axis.is_some() || s.model.play_mode {
                return;
            }
            let (iw, ih) = s.viewport_pixels.size();
            let rect = if iw > 0 && ih > 0 {
                fit_rect(s.vp_last_size.0, s.vp_last_size.1, iw as f32, ih as f32)
            } else {
                [0.0, 0.0, s.vp_last_size.0, s.vp_last_size.1]
            };
            if s.model.terrain.active {
                let hit = screen_to_surface(s, ev.x, ev.y, s.vp_last_size.0, s.vp_last_size.1);
                s.update_terrain_hover(hit);
                return;
            }
            s.model.hover_axis = hit_gizmo(&s.model, ev.x - rect[0], ev.y - rect[1], rect[2], rect[3]);
        })
        .on_drag(|s: &mut AppState, d: &mut Drag, tx| handle_drag(s, d, tx.button()))
        .on_wheel(|s: &mut AppState, ev: WheelEvent, _tx| {
            let dy = (-ev.dy * 0.025).clamp(-4.0, 4.0);
            if dy.abs() < 1e-4 {
                return false;
            }
            if s.model.cam_looking {
                let factor = (1.0 + dy * 0.15).clamp(0.5, 2.0);
                s.model.cam.fly_speed = (s.model.cam.fly_speed * factor).clamp(0.5, 80.0);
                s.model.last_info = format!("fly speed {:.1} m/s", s.model.cam.fly_speed);
                return true;
            }
            if !s.model.play_mode {
                s.ensure_free_cam();
                s.model.cam.dolly(dy);
                s.push_cam_wish();
                return true;
            }
            false
        })
        .on_payload_hover(|s: &mut AppState, hover, _tx| {
            s.vp_drop_hover = hover.phase() != rune::PayloadHoverPhase::Leave;
        })
        .on_payload_drop_as(|s: &mut AppState, asset: &AssetDrag, pt, _tx| {
            s.vp_drop_hover = false;
            let world_pt = screen_to_surface(s, pt.x, pt.y, pt.w, pt.h);
            let what = Dropped::Asset(asset.rel_path.clone(), asset.kind);
            drop_on_surface(s, pt.x, pt.y, pt.w, pt.h, world_pt, what);
        })
        .on_payload_drop_as(|s: &mut AppState, pal: &PaletteDrag, pt, _tx| {
            s.vp_drop_hover = false;
            let world_pt = screen_to_surface(s, pt.x, pt.y, pt.w, pt.h);
            s.model.palette_speech = pal.speech.clone();
            drop_on_surface(s, pt.x, pt.y, pt.w, pt.h, world_pt, Dropped::Palette(pal.item_id));
        })
        .on_drop_files(|s: &mut AppState, paths, _tx| {
            let mut imported = 0usize;
            let base_pos = s.placement_point_ahead();
            for (i, p) in paths.iter().enumerate() {
                match import_dropped_file(p, &s.model.folder) {
                    Ok(rel) => {
                        let kind = classify_asset(&rel);
                        let pos = Vec3::new(base_pos.x + i as f32 * 1.2, base_pos.y, base_pos.z);
                        s.place_asset_at(&rel, kind, pos);
                        imported += 1;
                    }
                    Err(e) => s.model.last_error = e,
                }
            }
            if imported > 0 {
                s.rescan_assets();
                s.model.last_info = format!("imported {imported} file(s) into game folder");
            }
        });

    el().key("viewport")
        .grow(1.0)
        .min_w(260.0)
        .min_h(0.0)
        .h_full()
        .fill(theme::WELL)
        .clip_soft(0.0)
        .child(img_el)
        .child(overlay_el.pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)))
        .child(interactive.pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)))
        .child(drop_hint.pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)))
        .child(if m.play_mode { el() } else { tools })
        .child(if m.play_mode { el() } else { terrain_bar::view(s) })
        .child(info)
        .child(hint_bar)
}

fn mode_c(active: bool) -> Color {
    if active { theme::ACCENT } else { theme::TEXT }
}

fn handle_drag(s: &mut AppState, d: &mut Drag, button: PointerButton) {
    let vp_w = d.w.max(1.0);
    let vp_h = d.h.max(1.0);
    let (iw, ih) = s.viewport_pixels.size();
    let rect = if iw > 0 && ih > 0 {
        fit_rect(vp_w, vp_h, iw as f32, ih as f32)
    } else {
        [0.0, 0.0, vp_w, vp_h]
    };
    let lx = d.x - rect[0];
    let ly = d.y - rect[1];
    let additive = d.press_mods.ctrl || d.press_mods.cmd;

    if s.model.play_mode {
        if d.phase == Phase::Down {
            s.model.play_mouse_locked = true;
        }
        if d.phase == Phase::Move && (d.dx.abs() > 1.0 || d.dy.abs() > 1.0) {
            s.queue_play_look(d.dx * 0.15, d.dy * 0.15);
        }
        return;
    }

    match d.phase {
        Phase::Down => {
            s.vp_last_size = (vp_w, vp_h);
            s.drag_mode = DragMode::None;
            s.model.active_axis = None;
            s.model.box_select = None;

            if button == PointerButton::Secondary {
                s.ensure_free_cam();
                s.model.cam_looking = true;
                s.drag_mode = DragMode::Look { yaw0: s.model.cam.yaw_deg, pitch0: s.model.cam.pitch_deg };
                return;
            }
            if button == PointerButton::Middle {
                s.ensure_free_cam();
                s.drag_mode = DragMode::Pan {
                    start_pos: s.model.cam.position,
                    start_pivot: s.model.cam.orbit_pivot,
                };
                return;
            }
            if d.press_mods.alt {
                s.ensure_free_cam();
                if let Some(ent) = s.model.primary_entity() {
                    if let Some(aff) = entity_affine(ent, &s.model.entities) {
                        s.model.cam.orbit_pivot = aff.position;
                        s.model.cam.orbit_dist = s.model.cam.position.sub(aff.position).len().max(1.0);
                    }
                }
                s.drag_mode = DragMode::Orbit { yaw0: s.model.cam.yaw_deg, pitch0: s.model.cam.pitch_deg };
                return;
            }
            if s.model.terrain.active {
                let hit = screen_to_surface(s, d.x, d.y, vp_w, vp_h);
                s.update_terrain_hover(hit);
                if s.model.terrain.tool.is_path() {
                    s.model.terrain.path_points.push(hit);
                    s.model.last_info = format!("path point {} at ({:.1}, {:.1})", s.model.terrain.path_points.len(), hit.x, hit.z);
                } else {
                    s.begin_terrain_stroke(hit);
                    s.drag_mode = DragMode::TerrainStroke;
                }
                return;
            }
            if let Some(axis) = hit_gizmo(&s.model, lx, ly, rect[2], rect[3]) {
                if let Some((ent_name, base_pos, base_rot, base_scale)) = capture_selected_transform(s) {
                    if s.model.is_locked(&ent_name) {
                        s.model.last_info = format!("{ent_name} is locked");
                        return;
                    }
                    let rot = match s.model.gizmo_space {
                        GizmoSpace::World => Quat::IDENTITY,
                        GizmoSpace::Local => s
                            .model
                            .primary_entity()
                            .and_then(|e| entity_affine(e, &s.model.entities))
                            .map(|a| a.rotation.normalize())
                            .unwrap_or(Quat::IDENTITY),
                    };
                    let start_t = sample_axis_t(&s.model, base_pos, rot, axis, lx, ly, rect[2], rect[3]).unwrap_or(0.0);
                    let start_plane = sample_plane_pt(&s.model, base_pos, rot, axis, lx, ly, rect[2], rect[3]).unwrap_or(base_pos);
                    let start_angle = project_eyes(&s.model.shown_eyes, base_pos, rect[2], rect[3])
                        .map(|o| (ly - o[1]).atan2(lx - o[0]))
                        .unwrap_or(0.0);
                    s.model.active_axis = Some(axis);
                    s.drag_ent = Some(ent_name);
                    s.drag_sent_preview = false;
                    s.drag_last_frame = u64::MAX;
                    s.drag_last_val.clear();
                    s.drag_mode = DragMode::Gizmo {
                        axis, origin: base_pos, rot, base_pos, base_rot, base_scale, start_t, start_plane, start_angle,
                    };
                    return;
                }
            }
            s.drag_mode = DragMode::BoxSelect { start: [d.x, d.y], additive };
        }
        Phase::Move => match s.drag_mode {
            DragMode::TerrainStroke => {
                let hit = screen_to_surface(s, d.x, d.y, vp_w, vp_h);
                s.update_terrain_hover(hit);
                s.dab_terrain_stroke(hit);
            }
            DragMode::Look { yaw0, pitch0 } => {
                s.model.cam.yaw_deg = yaw0 - d.dx * 0.22;
                s.model.cam.pitch_deg = (pitch0 - d.dy * 0.20).clamp(-89.0, 89.0);
                s.push_cam_wish();
            }
            DragMode::Orbit { yaw0, pitch0 } => {
                s.model.cam.orbit_around(yaw0 - d.dx * 0.28, pitch0 - d.dy * 0.22);
                s.push_cam_wish();
            }
            DragMode::Pan { start_pos, start_pivot } => {
                let scale = if s.model.cam.flat > 0.0 {
                    s.model.cam.flat / vp_h.max(1.0)
                } else {
                    (s.model.cam.orbit_dist * 0.0018).clamp(0.004, 0.25)
                };
                let delta = s.model.cam.right().mul(-d.dx * scale).add(s.model.cam.up().mul(d.dy * scale));
                s.model.cam.position = start_pos.add(delta);
                s.model.cam.orbit_pivot = start_pivot.add(delta);
                s.push_cam_wish();
            }
            DragMode::BoxSelect { start, .. } => {
                if d.dx.abs() + d.dy.abs() > 5.0 {
                    s.model.box_select = Some((start, [d.x, d.y]));
                }
            }
            DragMode::Gizmo { axis, origin, rot, base_pos, base_rot, base_scale, start_t, start_plane, start_angle } => {
                let Some(ent_name) = s.drag_ent.clone() else { return };
                let snap = s.model.snap_enabled ^ (d.press_mods.ctrl || d.press_mods.cmd);
                let (field, val) = compute_gizmo_value(
                    &s.model,
                    s.model.gizmo_mode,
                    axis,
                    origin,
                    rot,
                    base_pos,
                    base_rot,
                    base_scale,
                    start_t,
                    start_plane,
                    start_angle,
                    lx,
                    ly,
                    rect[2],
                    rect[3],
                    d.dx,
                    snap,
                );
                s.preview_drag_field(&ent_name, "place", field, &val);
            }
            DragMode::None => {}
        },
        Phase::Up => {
            s.model.cam_looking = false;
            match s.drag_mode {
                DragMode::TerrainStroke => {
                    s.end_terrain_stroke();
                }
                DragMode::Gizmo { axis, origin, rot, base_pos, base_rot, base_scale, start_t, start_plane, start_angle } => {
                    s.model.active_axis = None;
                    if let Some(ent_name) = s.drag_ent.take() {
                        if d.cancelled() {
                            s.cancel_drag_preview();
                        } else {
                            let snap = s.model.snap_enabled ^ (d.press_mods.ctrl || d.press_mods.cmd);
                            let (field, val) = compute_gizmo_value(
                                &s.model,
                                s.model.gizmo_mode,
                                axis,
                                origin,
                                rot,
                                base_pos,
                                base_rot,
                                base_scale,
                                start_t,
                                start_plane,
                                start_angle,
                                lx,
                                ly,
                                rect[2],
                                rect[3],
                                d.dx,
                                snap,
                            );
                            s.commit_drag_field(&ent_name, "place", field, &val);
                        }
                    }
                }
                DragMode::BoxSelect { start, additive } => {
                    s.model.box_select = None;
                    if !d.cancelled() {
                        if d.dx.abs() + d.dy.abs() <= 4.0 {
                            if rect[2] > 1.0 && rect[3] > 1.0 {
                                let u = (lx / rect[2]).clamp(0.0, 0.9999);
                                let v = (ly / rect[3]).clamp(0.0, 0.9999);
                                s.request_pick(u, v, additive);
                            }
                        } else {
                            box_select_entities(s, start, [d.x, d.y], rect, additive);
                        }
                    }
                }
                _ => {}
            }
            s.drag_mode = DragMode::None;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_gizmo_value(
    m: &EditorModel,
    mode: GizmoMode,
    axis: GizmoAxis,
    origin: Vec3,
    rot: Quat,
    base_pos: Vec3,
    base_rot: [f32; 3],
    base_scale: Vec3,
    start_t: f32,
    start_plane: Vec3,
    start_angle: f32,
    lx: f32,
    ly: f32,
    w: f32,
    h: f32,
    dx_px: f32,
    snap: bool,
) -> (&'static str, String) {
    match mode {
        GizmoMode::Move => {
            let mut p = match axis {
                GizmoAxis::X | GizmoAxis::Y | GizmoAxis::Z => {
                    if let Some(cur_t) = sample_axis_t(m, origin, rot, axis, lx, ly, w, h) {
                        base_pos.add(axis_dir(rot, axis).mul(cur_t - start_t))
                    } else {
                        base_pos
                    }
                }
                GizmoAxis::XY | GizmoAxis::YZ | GizmoAxis::XZ => {
                    if let Some(cur_p) = sample_plane_pt(m, origin, rot, axis, lx, ly, w, h) {
                        base_pos.add(cur_p.sub(start_plane))
                    } else {
                        base_pos
                    }
                }
            };
            if snap { p = p.snapped(m.snap_pos); }
            ("position", fmt_vec(&p.to_array()))
        }
        GizmoMode::Rotate => {
            let mut r = base_rot;
            let deg = project_eyes(&m.shown_eyes, origin, w, h)
                .map(|o| {
                    let cur = (ly - o[1]).atan2(lx - o[0]);
                    let mut d = cur - start_angle;
                    while d > std::f32::consts::PI { d -= std::f32::consts::TAU; }
                    while d < -std::f32::consts::PI { d += std::f32::consts::TAU; }
                    d.to_degrees()
                })
                .unwrap_or(dx_px * 0.5);
            match axis {
                GizmoAxis::Y | GizmoAxis::XZ => r[0] += deg,
                GizmoAxis::X | GizmoAxis::YZ => r[1] += deg,
                GizmoAxis::Z | GizmoAxis::XY => r[2] += deg,
            }
            if snap {
                for v in &mut r {
                    *v = (*v / m.snap_rot).round() * m.snap_rot;
                }
            }
            ("rotation", fmt_vec(&r))
        }
        GizmoMode::Scale => {
            let mut sc = base_scale;
            let delta = match axis {
                GizmoAxis::X | GizmoAxis::Y | GizmoAxis::Z => {
                    sample_axis_t(m, origin, rot, axis, lx, ly, w, h).map(|t| t - start_t).unwrap_or(0.0)
                }
                GizmoAxis::XY | GizmoAxis::YZ | GizmoAxis::XZ => dx_px * 0.015,
            };
            match axis {
                GizmoAxis::X => sc.x = (sc.x + delta).max(0.05),
                GizmoAxis::Y => sc.y = (sc.y + delta).max(0.05),
                GizmoAxis::Z => sc.z = (sc.z + delta).max(0.05),
                GizmoAxis::XY => {
                    sc.x = (sc.x + delta).max(0.05);
                    sc.y = (sc.y + delta).max(0.05);
                }
                GizmoAxis::YZ => {
                    sc.y = (sc.y + delta).max(0.05);
                    sc.z = (sc.z + delta).max(0.05);
                }
                GizmoAxis::XZ => {
                    sc.x = (sc.x + delta).max(0.05);
                    sc.z = (sc.z + delta).max(0.05);
                }
            }
            if snap { sc = sc.snapped(m.snap_scale); }
            ("scale", fmt_vec(&sc.to_array()))
        }
        GizmoMode::Select => ("position", fmt_vec(&base_pos.to_array())),
    }
}

fn box_select_entities(s: &mut AppState, a: [f32; 2], b: [f32; 2], rect: [f32; 4], additive: bool) {
    let (x0, x1) = (a[0].min(b[0]) - rect[0], a[0].max(b[0]) - rect[0]);
    let (y0, y1) = (a[1].min(b[1]) - rect[1], a[1].max(b[1]) - rect[1]);
    let mut hits = Vec::new();
    for e in &s.model.entities {
        if s.model.is_locked(&e.name) { continue; }
        let Some(aff) = entity_affine(e, &s.model.entities) else { continue };
        let Some(p) = project_eyes(&s.model.shown_eyes, aff.position, rect[2], rect[3]) else { continue };
        if p[0] >= x0 && p[0] <= x1 && p[1] >= y0 && p[1] <= y1 {
            hits.push(e.name.clone());
        }
    }
    if additive {
        for h in hits {
            if !s.model.selection.contains(&h) {
                s.model.selection.push(h);
            }
        }
    } else {
        s.model.selection = hits;
    }
}

fn capture_selected_transform(s: &AppState) -> Option<(String, Vec3, [f32; 3], Vec3)> {
    let ent = s.model.primary_entity()?;
    let fs = ent.components.get("place")?;
    let p = fs.get("position").map(|v| parse_vec3(v, [0.0; 3])).unwrap_or([0.0; 3]);
    let r = fs.get("rotation").map(|v| parse_vec3(v, [0.0; 3])).unwrap_or([0.0; 3]);
    let sc = fs.get("scale").map(|v| parse_vec3(v, [1.0; 3])).unwrap_or([1.0; 3]);
    Some((ent.name.clone(), Vec3::from_array(p), r, Vec3::from_array(sc)))
}

/// Asks the game what is under the mouse. `fallback` is where it goes if there is nothing, such as in the sky.
fn drop_on_surface(s: &mut AppState, lx: f32, ly: f32, vw: f32, vh: f32, fallback: Vec3, what: Dropped) {
    let (ro, rd) = view_ray(s, lx, ly, vw, vh);
    if let Some(link) = &s.link {
        link.send(LinkReq::SurfaceAt { from: ro.to_array(), along: rd.to_array(), fallback: fallback.to_array(), what });
    }
}

fn view_ray(s: &AppState, lx: f32, ly: f32, vw: f32, vh: f32) -> (Vec3, Vec3) {
    let (iw, ih) = s.viewport_pixels.size();
    let rect = if iw > 0 && ih > 0 { fit_rect(vw, vh, iw as f32, ih as f32) } else { [0.0, 0.0, vw, vh] };
    ray_eyes(&s.model.shown_eyes, lx - rect[0], ly - rect[1], rect[2], rect[3])
}

fn screen_to_surface(s: &AppState, lx: f32, ly: f32, vw: f32, vh: f32) -> Vec3 {
    let (ro, rd) = view_ray(s, lx, ly, vw, vh);
    let plane_y = if s.model.has_terrain() {
        s.model.terrain.hover_hit.map(|h| h.y).unwrap_or(s.model.shown_eyes.position[1] - 4.0)
    } else {
        0.0
    };
    let hit = ray_plane_hit(ro, rd, Vec3::new(0.0, plane_y, 0.0), Vec3::Y)
        .unwrap_or(Vec3::new(ro.x + rd.x * 16.0, plane_y, ro.z + rd.z * 16.0));
    if s.model.terrain.active {
        Vec3::new(hit.x, plane_y, hit.z)
    } else {
        s.model.snap_vec(Vec3::new(hit.x, hit.y.max(plane_y), hit.z))
    }
}
