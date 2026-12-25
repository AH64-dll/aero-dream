//! Center viewport: live `shot` image, vector gizmos, picking, camera flight, and asset drops.

use crate::model::commands::classify_asset;
use crate::model::math::{Vec3, dist_to_segment, fit_rect};
use crate::model::parse::{entity_affine, fmt_vec, parse_vec3};
use crate::model::{GizmoAxis, GizmoMode};
use crate::theme;
use crate::ui::AppState;
use crate::ui::left_dock::AssetDrag;
use crate::ui::widgets::{badge, icon_btn};
use rune::{Color, Cursor, Drag, El, LineCap, Path, Phase, Shape, SurfaceFit, WheelEvent, canvas, el, row, text};

pub fn view(s: &AppState) -> El {
    let m = &s.model;
    let tools = row()
        .key("vp-tools")
        .padding(3.0)
        .gap(2.0)
        .radius(6.0)
        .fill(theme::PILL_BG)
        .border_sides([1.0; 4], theme::BORDER_STRONG)
        .items_center()
        .absolute(10.0, 10.0)
        .child(icon_btn("gm-sel", theme::icon_select(mode_c(m.gizmo_mode == GizmoMode::Select)), "Select (Q)", m.gizmo_mode == GizmoMode::Select, |s: &mut AppState| {
            s.model.gizmo_mode = GizmoMode::Select;
        }))
        .child(icon_btn("gm-mov", theme::icon_move(mode_c(m.gizmo_mode == GizmoMode::Move)), "Move (W)", m.gizmo_mode == GizmoMode::Move, |s: &mut AppState| {
            s.model.gizmo_mode = GizmoMode::Move;
        }))
        .child(icon_btn("gm-rot", theme::icon_rotate(mode_c(m.gizmo_mode == GizmoMode::Rotate)), "Rotate (E)", m.gizmo_mode == GizmoMode::Rotate, |s: &mut AppState| {
            s.model.gizmo_mode = GizmoMode::Rotate;
        }))
        .child(icon_btn("gm-scl", theme::icon_scale(mode_c(m.gizmo_mode == GizmoMode::Scale)), "Scale (R)", m.gizmo_mode == GizmoMode::Scale, |s: &mut AppState| {
            s.model.gizmo_mode = GizmoMode::Scale;
        }))
        .child(el().w(1.0).h(16.0).fill(theme::BORDER))
        .child(icon_btn("gm-ref", theme::icon_refresh(theme::TEXT_DIM), "Refresh shot", false, |s: &mut AppState| {
            s.request_shot();
        }))
        .child(
            el().px(6.0)
                .h(22.0)
                .radius(4.0)
                .center()
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut AppState| s.frame_selected())
                .child(text("Frame").font(theme::ui(11.0, 500.0)).color(theme::TEXT_DIM)),
        );

    let res_label = if m.shot_size.0 > 0 {
        format!("{}x{}  {:.0}ms", m.shot_size.0, m.shot_size.1, m.shot_ms)
    } else {
        "no shot yet".into()
    };
    let info = row()
        .key("vp-info")
        .padding(4.0)
        .gap(6.0)
        .radius(6.0)
        .fill(theme::PILL_BG)
        .border_sides([1.0; 4], theme::BORDER_STRONG)
        .items_center()
        .pin(None, Some(10.0), Some(10.0), None)
        .child(badge(if m.free_cam { "FREE CAM" } else { "GAME CAM" }, theme::ACCENT, theme::ACCENT_SOFT))
        .child(text(res_label).font(theme::mono(10.5, 500.0)).color(theme::TEXT_DIM));

    let img_size = s.viewport_pixels.size();
    let img_el = if img_size.0 > 0 && img_size.1 > 0 {
        el().w_full().h_full().pixels_fit(&s.viewport_pixels, SurfaceFit::Fit)
    } else {
        el().w_full().h_full().center().child(
            rune::col()
                .center()
                .gap(6.0)
                .child(canvas(theme::icon_cube(theme::BORDER_STRONG)).size(36.0, 36.0))
                .child(text("Waiting for game picture...").font(theme::ui(12.0, 500.0)).color(theme::TEXT_MUTE)),
        )
    };

    let overlay_shape = build_overlay(s);
    let overlay_el = canvas(overlay_shape).w_full().h_full();

    let drop_hint = if s.vp_drop_hover {
        el().w_full()
            .h_full()
            .border_sides([2.0; 4], theme::ACCENT)
            .fill(theme::hexa(0x5E9BFF, 0.08))
            .center()
            .child(badge("Release to place asset in world", theme::TEXT, theme::ACCENT_SOFT))
    } else {
        el()
    };

    let hint_bar = row()
        .pin(None, None, Some(10.0), Some(10.0))
        .padding(4.0)
        .px(7.0)
        .radius(5.0)
        .fill(theme::PILL_BG)
        .border_sides([1.0; 4], theme::BORDER)
        .gap(8.0)
        .child(text("Click pick · Drag axis · Right/Alt-drag orbit · Wheel dolly · Drop asset").font(theme::mono(10.0, 400.0)).color(theme::TEXT_MUTE));

    let interactive = el()
        .key("vp-surface")
        .w_full()
        .h_full()
        .cursor(if m.active_axis.is_some() { Cursor::Crosshair } else { Cursor::Default })
        .on_drag(|s: &mut AppState, d: &mut Drag, _tx| handle_drag(s, d))
        .on_wheel(|s: &mut AppState, ev: WheelEvent, _tx| {
            let step = (-ev.dy * 0.03).clamp(-3.0, 3.0);
            if step.abs() > 1e-4 {
                s.dolly_cam(step);
                return true;
            }
            false
        })
        .on_payload_hover(|s: &mut AppState, hover, _tx| {
            s.vp_drop_hover = hover.phase() != rune::PayloadHoverPhase::Leave;
        })
        .on_payload_drop_as(|s: &mut AppState, asset: &AssetDrag, pt, _tx| {
            s.vp_drop_hover = false;
            let world_pt = screen_to_ground(s, pt.x, pt.y, pt.w, pt.h);
            s.place_asset_at(&asset.rel_path, asset.kind, world_pt);
        })
        .on_drop_files(|s: &mut AppState, paths, _tx| {
            if let Some(p) = paths.first() {
                let abs = p.to_string_lossy().to_string();
                let rel = p
                    .strip_prefix(&s.model.folder)
                    .ok()
                    .map(|r| r.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_else(|| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or(abs));
                let kind = classify_asset(&rel);
                s.place_asset_at(&rel, kind, Vec3::new(0.0, 0.5, 0.0));
            }
        });

    el().key("viewport")
        .grow(1.0)
        .min_w(320.0)
        .min_h(0.0)
        .h_full()
        .fill(theme::WELL)
        .clip_soft(0.0)
        .child(img_el)
        .child(overlay_el.pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)))
        .child(interactive.pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)))
        .child(drop_hint.pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)))
        .child(tools)
        .child(info)
        .child(hint_bar)
}

fn mode_c(active: bool) -> Color {
    if active { theme::ACCENT } else { theme::TEXT }
}

fn handle_drag(s: &mut AppState, d: &mut Drag) {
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
    let alt_orbit = d.press_mods.alt || d.press_mods.shift;

    match d.phase {
        Phase::Down => {
            s.vp_last_size = (vp_w, vp_h);
            s.drag_start_val = None;
            s.model.active_axis = None;
            if !alt_orbit && s.model.gizmo_mode != GizmoMode::Select {
                if let Some(axis) = hit_gizmo_axis(s, lx, ly, rect[2], rect[3]) {
                    s.model.active_axis = Some(axis);
                    s.drag_start_val = capture_selected_transform(s);
                    return;
                }
            }
            // Start potential camera orbit if dragged past threshold.
            s.drag_cam_start = Some((s.model.cam.yaw_deg, s.model.cam.pitch_deg));
        }
        Phase::Move => {
            if let (Some(axis), Some((ent_name, base_pos, base_rot, base_scale))) =
                (s.model.active_axis, s.drag_start_val.clone())
            {
                let delta_px = d.dx - d.dy;
                let snap = s.model.snap_enabled;
                match s.model.gizmo_mode {
                    GizmoMode::Move => {
                        let scale = 0.015;
                        let mut p = base_pos;
                        let amt = delta_px * scale;
                        match axis {
                            GizmoAxis::X => p.x += amt,
                            GizmoAxis::Y => p.y -= d.dy * scale,
                            GizmoAxis::Z => p.z += amt,
                        }
                        if snap { p = p.snapped(s.model.snap_pos); }
                        s.model.active_axis = Some(axis);
                        s.preview_field(&ent_name, "place", "position", &fmt_vec(&p.to_array()));
                    }
                    GizmoMode::Rotate => {
                        let mut r = base_rot;
                        let deg = d.dx * 0.6;
                        match axis {
                            GizmoAxis::Y => r[0] += deg,
                            GizmoAxis::X => r[1] += deg,
                            GizmoAxis::Z => r[2] += deg,
                        }
                        if snap {
                            for v in &mut r {
                                *v = (*v / s.model.snap_rot).round() * s.model.snap_rot;
                            }
                        }
                        s.preview_field(&ent_name, "place", "rotation", &fmt_vec(&r));
                    }
                    GizmoMode::Scale => {
                        let mut sc = base_scale;
                        let amt = (d.dx - d.dy) * 0.01;
                        match axis {
                            GizmoAxis::X => sc.x = (sc.x + amt).max(0.05),
                            GizmoAxis::Y => sc.y = (sc.y + amt).max(0.05),
                            GizmoAxis::Z => sc.z = (sc.z + amt).max(0.05),
                        }
                        if snap { sc = sc.snapped(s.model.snap_scale); }
                        s.preview_field(&ent_name, "place", "scale", &fmt_vec(&sc.to_array()));
                    }
                    GizmoMode::Select => {}
                }
            } else if let Some((yaw0, pitch0)) = s.drag_cam_start {
                if d.dx.abs() + d.dy.abs() > 4.0 {
                    s.model.free_cam = true;
                    s.model.cam.yaw_deg = yaw0 - d.dx * 0.28;
                    s.model.cam.pitch_deg = (pitch0 - d.dy * 0.22).clamp(-85.0, 85.0);
                    s.model.cam_dirty = true;
                }
            }
        }
        Phase::Up => {
            if let Some(axis) = s.model.active_axis.take() {
                if !d.cancelled() {
                    if let Some((ent_name, _, _, _)) = s.drag_start_val.take() {
                        s.commit_gizmo_drag(&ent_name, axis);
                    }
                } else {
                    s.drag_start_val = None;
                }
            } else if d.dx.abs() + d.dy.abs() <= 4.0 && !d.cancelled() {
                // Click in viewport -> pick nearest projected entity.
                if let Some(name) = pick_entity(s, lx, ly, rect[2], rect[3]) {
                    let toggle = d.press_mods.cmd || d.press_mods.ctrl;
                    if toggle {
                        if let Some(pos) = s.model.selection.iter().position(|x| x == &name) {
                            s.model.selection.remove(pos);
                        } else {
                            s.model.selection.push(name);
                        }
                    } else {
                        s.model.selection = vec![name];
                    }
                } else {
                    s.model.selection.clear();
                }
            } else if s.model.cam_dirty {
                s.sync_cam_and_shoot();
            }
            s.drag_cam_start = None;
        }
    }
}

fn capture_selected_transform(s: &AppState) -> Option<(String, Vec3, [f32; 3], Vec3)> {
    let ent = s.model.primary_entity()?;
    let fs = ent.components.get("place")?;
    let p = fs.get("position").map(|v| parse_vec3(v, [0.0; 3])).unwrap_or([0.0; 3]);
    let r = fs.get("rotation").map(|v| parse_vec3(v, [0.0; 3])).unwrap_or([0.0; 3]);
    let sc = fs.get("scale").map(|v| parse_vec3(v, [1.0; 3])).unwrap_or([1.0; 3]);
    Some((ent.name.clone(), Vec3::new(p[0], p[1], p[2]), r, Vec3::new(sc[0], sc[1], sc[2])))
}

fn gizmo_axes(s: &AppState, w: f32, h: f32) -> Option<([f32; 2], [(GizmoAxis, [f32; 2], Color); 3])> {
    let ent = s.model.primary_entity()?;
    let aff = entity_affine(ent, &s.model.entities)?;
    let origin = s.model.cam.project(aff.position, w, h)?;
    let len = (origin[2] * 0.16).clamp(0.4, 3.0);
    let px = s.model.cam.project(aff.position.add(Vec3::X.mul(len)), w, h)?;
    let py = s.model.cam.project(aff.position.add(Vec3::Y.mul(len)), w, h)?;
    let pz = s.model.cam.project(aff.position.add(Vec3::Z.mul(len)), w, h)?;
    Some((
        [origin[0], origin[1]],
        [
            (GizmoAxis::X, [px[0], px[1]], theme::AXIS_X),
            (GizmoAxis::Y, [py[0], py[1]], theme::AXIS_Y),
            (GizmoAxis::Z, [pz[0], pz[1]], theme::AXIS_Z),
        ],
    ))
}

fn hit_gizmo_axis(s: &AppState, lx: f32, ly: f32, w: f32, h: f32) -> Option<GizmoAxis> {
    let (o, axes) = gizmo_axes(s, w, h)?;
    let mut best = None;
    let mut best_d = 14.0;
    for (axis, tip, _) in axes {
        let d = dist_to_segment([lx, ly], o, tip);
        if d < best_d {
            best_d = d;
            best = Some(axis);
        }
    }
    best
}

fn pick_entity(s: &AppState, lx: f32, ly: f32, w: f32, h: f32) -> Option<String> {
    let mut best: Option<(f32, String)> = None;
    for e in &s.model.entities {
        if e.name == "editor-cam" { continue; }
        let Some(aff) = entity_affine(e, &s.model.entities) else { continue };
        let Some(p) = s.model.cam.project(aff.position, w, h) else { continue };
        let dist = ((p[0] - lx).powi(2) + (p[1] - ly).powi(2)).sqrt();
        if dist < 26.0 && best.as_ref().is_none_or(|b| dist < b.0) {
            best = Some((dist, e.name.clone()));
        }
    }
    best.map(|b| b.1)
}

fn screen_to_ground(s: &AppState, lx: f32, ly: f32, vw: f32, vh: f32) -> Vec3 {
    let (iw, ih) = s.viewport_pixels.size();
    let rect = if iw > 0 && ih > 0 { fit_rect(vw, vh, iw as f32, ih as f32) } else { [0.0, 0.0, vw, vh] };
    let hit = s
        .model
        .cam
        .ray_to_plane(lx - rect[0], ly - rect[1], rect[2], rect[3], 0.0)
        .unwrap_or(Vec3::new(0.0, 0.5, 0.0));
    s.model.snap_vec(Vec3::new(hit.x, hit.y.max(0.0), hit.z))
}

fn build_overlay(s: &AppState) -> Shape {
    let (vw, vh) = s.vp_last_size;
    let vw = vw.max(640.0);
    let vh = vh.max(360.0);
    let (iw, ih) = s.viewport_pixels.size();
    let rect = if iw > 0 && ih > 0 { fit_rect(vw, vh, iw as f32, ih as f32) } else { [0.0, 0.0, vw, vh] };
    let (ox, oy, rw, rh) = (rect[0], rect[1], rect[2], rect[3]);
    let mut sh = Shape::new();

    // Subtle ground reference grid in free-camera mode or when no image has arrived yet.
    if s.model.free_cam || iw == 0 {
        let grid_c = theme::hexa(0x5E9BFF, if iw == 0 { 0.14 } else { 0.10 });
        for i in -4..=4 {
            let v = i as f32 * 2.0;
            if let (Some(a), Some(b)) = (
                s.model.cam.project(Vec3::new(v, 0.0, -8.0), rw, rh),
                s.model.cam.project(Vec3::new(v, 0.0, 8.0), rw, rh),
            ) {
                sh = sh.line([ox + a[0], oy + a[1]], [ox + b[0], oy + b[1]], 1.0, LineCap::Butt, grid_c);
            }
            if let (Some(a), Some(b)) = (
                s.model.cam.project(Vec3::new(-8.0, 0.0, v), rw, rh),
                s.model.cam.project(Vec3::new(8.0, 0.0, v), rw, rh),
            ) {
                sh = sh.line([ox + a[0], oy + a[1]], [ox + b[0], oy + b[1]], 1.0, LineCap::Butt, grid_c);
            }
        }
    }

    // Small selection reticle dots on entities so picking targets are legible.
    for e in &s.model.entities {
        if e.name == "editor-cam" { continue; }
        let Some(aff) = entity_affine(e, &s.model.entities) else { continue };
        let Some(p) = s.model.cam.project(aff.position, rw, rh) else { continue };
        let sel = s.model.selection.contains(&e.name);
        let c = if sel { theme::ACCENT } else { theme::hexa(0xE4E8F0, 0.45) };
        let r = if sel { 4.5 } else { 2.5 };
        let mut pts = Vec::with_capacity(12);
        for i in 0..12 {
            let a = i as f32 * std::f32::consts::TAU / 12.0;
            pts.push([ox + p[0] + a.cos() * r, oy + p[1] + a.sin() * r]);
        }
        sh = sh.fill(pts, c);
    }

    // Active transform gizmo on primary selection with subtle axis endpoint rings.
    if s.model.gizmo_mode != GizmoMode::Select {
        if let Some((o, axes)) = gizmo_axes(s, rw, rh) {
            let o = [ox + o[0], oy + o[1]];
            // Scale/rotate/move axis handles with crisp arrowheads for Move mode.
            for (axis, tip, base_c) in axes {
                let tip = [ox + tip[0], oy + tip[1]];
                let hot = s.model.active_axis == Some(axis);
                let c = if hot { theme::TEXT } else { base_c };
                // Thin dark backing stroke keeps gizmo crisp over bright light blooms.
                sh = sh.line(o, tip, if hot { 5.0 } else { 4.0 }, LineCap::Round, theme::hexa(0x0B0D11, 0.55));
                sh = sh.line(o, tip, if hot { 3.0 } else { 2.2 }, LineCap::Round, c);
                if s.model.gizmo_mode == GizmoMode::Scale {
                    let tip_box = Path::new()
                        .move_to([tip[0] - 4.0, tip[1] - 4.0])
                        .line_to([tip[0] + 4.0, tip[1] - 4.0])
                        .line_to([tip[0] + 4.0, tip[1] + 4.0])
                        .line_to([tip[0] - 4.0, tip[1] + 4.0])
                        .close();
                    sh = sh.fill_path(&tip_box, c);
                } else if s.model.gizmo_mode == GizmoMode::Move {
                    let dx = tip[0] - o[0];
                    let dy = tip[1] - o[1];
                    let len = (dx * dx + dy * dy).sqrt().max(1.0);
                    let (ux, uy) = (dx / len, dy / len);
                    let (nx, ny) = (-uy, ux);
                    let head = Path::new()
                        .move_to([tip[0] + ux * 5.0, tip[1] + uy * 5.0])
                        .line_to([tip[0] - ux * 5.5 + nx * 4.5, tip[1] - uy * 5.5 + ny * 4.5])
                        .line_to([tip[0] - ux * 5.5 - nx * 4.5, tip[1] - uy * 5.5 - ny * 4.5])
                        .close();
                    sh = sh.fill_path(&head, c);
                } else {
                    let mut dot = Vec::with_capacity(12);
                    for i in 0..12 {
                        let a = i as f32 * std::f32::consts::TAU / 12.0;
                        dot.push([tip[0] + a.cos() * 6.0, tip[1] + a.sin() * 6.0]);
                    }
                    sh = sh.fill(dot, c);
                }
            }
            let mut center = Vec::with_capacity(12);
            for i in 0..12 {
                let a = i as f32 * std::f32::consts::TAU / 12.0;
                center.push([o[0] + a.cos() * 4.5, o[1] + a.sin() * 4.5]);
            }
            sh = sh.fill(center, theme::TEXT);
        }
    }
    sh.view_box(vw, vh)
}
