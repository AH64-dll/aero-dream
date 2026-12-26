//! 3D gizmo geometry, hit testing, and vector overlay rendered from the exact `Frame::eyes`.

use crate::model::math::{
    Quat, Vec3, closest_axis_param, dist_to_segment, point_in_quad, project_eyes, ray_eyes,
    ray_plane_hit, world_units_per_px,
};
use crate::model::parse::entity_affine;
use crate::model::{EditorModel, GizmoAxis, GizmoMode, GizmoSpace};
use crate::theme;
use rune::{Color, LineCap, Path, Shape};

/// Basis axes `(origin, rotation, len_world)` of the gizmo for the primary selected entity.
pub struct GizmoFrame {
    pub origin: Vec3,
    pub rot: Quat,
    pub len: f32,
    pub origin_px: [f32; 2],
}

pub fn gizmo_frame(m: &EditorModel, w: f32, h: f32) -> Option<GizmoFrame> {
    let ent = m.primary_entity()?;
    let aff = entity_affine(ent, &m.entities)?;
    let p = project_eyes(&m.shown_eyes, aff.position, w, h)?;
    let per_px = world_units_per_px(&m.shown_eyes, p[2], h);
    let len = (per_px * 76.0).clamp(0.25, 100.0);
    let rot = match m.gizmo_space {
        GizmoSpace::World => Quat::IDENTITY,
        GizmoSpace::Local => aff.rotation.normalize(),
    };
    Some(GizmoFrame { origin: aff.position, rot, len, origin_px: [p[0], p[1]] })
}

pub fn axis_dir(rot: Quat, axis: GizmoAxis) -> Vec3 {
    let local = match axis {
        GizmoAxis::X => Vec3::X,
        GizmoAxis::Y => Vec3::Y,
        GizmoAxis::Z => Vec3::Z,
        GizmoAxis::XY => Vec3::Z,
        GizmoAxis::YZ => Vec3::X,
        GizmoAxis::XZ => Vec3::Y,
    };
    rot.rot(local).normalize_or(local)
}

fn plane_axes(axis: GizmoAxis) -> (Vec3, Vec3) {
    match axis {
        GizmoAxis::XY => (Vec3::X, Vec3::Y),
        GizmoAxis::YZ => (Vec3::Y, Vec3::Z),
        GizmoAxis::XZ => (Vec3::X, Vec3::Z),
        _ => (Vec3::X, Vec3::Z),
    }
}

fn axis_color(axis: GizmoAxis) -> Color {
    match axis {
        GizmoAxis::X | GizmoAxis::YZ => theme::AXIS_X,
        GizmoAxis::Y | GizmoAxis::XZ => theme::AXIS_Y,
        GizmoAxis::Z | GizmoAxis::XY => theme::AXIS_Z,
    }
}

fn plane_quad_px(m: &EditorModel, gf: &GizmoFrame, axis: GizmoAxis, w: f32, h: f32) -> Option<[[f32; 2]; 4]> {
    let (u, v) = plane_axes(axis);
    let wu = gf.rot.rot(u).mul(gf.len);
    let wv = gf.rot.rot(v).mul(gf.len);
    let (a, b) = (0.28_f32, 0.52_f32);
    let p0 = project_eyes(&m.shown_eyes, gf.origin.add(wu.mul(a)).add(wv.mul(a)), w, h)?;
    let p1 = project_eyes(&m.shown_eyes, gf.origin.add(wu.mul(b)).add(wv.mul(a)), w, h)?;
    let p2 = project_eyes(&m.shown_eyes, gf.origin.add(wu.mul(b)).add(wv.mul(b)), w, h)?;
    let p3 = project_eyes(&m.shown_eyes, gf.origin.add(wu.mul(a)).add(wv.mul(b)), w, h)?;
    Some([[p0[0], p0[1]], [p1[0], p1[1]], [p2[0], p2[1]], [p3[0], p3[1]]])
}

/// Hit tests the active gizmo's plane quads (for Move/Scale) and X/Y/Z handles.
pub fn hit_gizmo(m: &EditorModel, lx: f32, ly: f32, w: f32, h: f32) -> Option<GizmoAxis> {
    if m.gizmo_mode == GizmoMode::Select {
        return None;
    }
    let gf = gizmo_frame(m, w, h)?;
    if matches!(m.gizmo_mode, GizmoMode::Move | GizmoMode::Scale) {
        for plane in [GizmoAxis::XY, GizmoAxis::YZ, GizmoAxis::XZ] {
            if let Some(q) = plane_quad_px(m, &gf, plane, w, h) {
                if point_in_quad([lx, ly], q) {
                    return Some(plane);
                }
            }
        }
    }
    let mut best = None;
    let mut best_d = 12.0_f32;
    if m.gizmo_mode == GizmoMode::Rotate {
        let segs = 28;
        for axis in [GizmoAxis::X, GizmoAxis::Y, GizmoAxis::Z] {
            let pts = ring_points_px(m, &gf, axis, w, h, segs);
            for pair in pts.windows(2) {
                let d = dist_to_segment([lx, ly], pair[0], pair[1]);
                if d < best_d {
                    best_d = d;
                    best = Some(axis);
                }
            }
        }
        return best;
    }
    for axis in [GizmoAxis::X, GizmoAxis::Y, GizmoAxis::Z] {
        let dir = axis_dir(gf.rot, axis);
        let Some(tip) = project_eyes(&m.shown_eyes, gf.origin.add(dir.mul(gf.len)), w, h) else { continue };
        let d = dist_to_segment([lx, ly], gf.origin_px, [tip[0], tip[1]]);
        if d < best_d {
            best_d = d;
            best = Some(axis);
        }
    }
    best
}

/// Computes world-space axis/plane intersection point for exact 3D gizmo drags.
pub fn sample_axis_t(m: &EditorModel, origin: Vec3, rot: Quat, axis: GizmoAxis, lx: f32, ly: f32, w: f32, h: f32) -> Option<f32> {
    let (ro, rd) = ray_eyes(&m.shown_eyes, lx, ly, w, h);
    let dir = axis_dir(rot, axis);
    closest_axis_param(ro, rd, origin, dir)
}

pub fn sample_plane_pt(m: &EditorModel, origin: Vec3, rot: Quat, axis: GizmoAxis, lx: f32, ly: f32, w: f32, h: f32) -> Option<Vec3> {
    let (ro, rd) = ray_eyes(&m.shown_eyes, lx, ly, w, h);
    let normal = axis_dir(rot, axis);
    ray_plane_hit(ro, rd, origin, normal)
}

fn ring_points_px(m: &EditorModel, gf: &GizmoFrame, axis: GizmoAxis, w: f32, h: f32, segs: usize) -> Vec<[f32; 2]> {
    let (u, v) = match axis {
        GizmoAxis::X => (Vec3::Y, Vec3::Z),
        GizmoAxis::Y => (Vec3::X, Vec3::Z),
        _ => (Vec3::X, Vec3::Y),
    };
    let wu = gf.rot.rot(u);
    let wv = gf.rot.rot(v);
    let r = gf.len * 0.92;
    let mut pts = Vec::with_capacity(segs + 1);
    for i in 0..=segs {
        let a = i as f32 * std::f32::consts::TAU / segs as f32;
        let world = gf.origin.add(wu.mul(a.cos() * r)).add(wv.mul(a.sin() * r));
        if let Some(p) = project_eyes(&m.shown_eyes, world, w, h) {
            pts.push([p[0], p[1]]);
        }
    }
    pts
}

pub fn build_overlay(m: &EditorModel, vw: f32, vh: f32, ox: f32, oy: f32, rw: f32, rh: f32, has_frame: bool) -> Shape {
    let mut sh = Shape::new();

    // Subtle ground reference grid in free-camera mode or before first frame arrives.
    if m.free_cam || !has_frame {
        let grid_c = theme::hexa(0x9AA5B8, if has_frame { 0.12 } else { 0.16 });
        let axis_x_c = theme::hexa(0xE05D66, 0.30);
        let axis_z_c = theme::hexa(0x5A9AF5, 0.30);
        for i in -8..=8 {
            let v = i as f32 * 2.0;
            let cz = if i == 0 { axis_z_c } else { grid_c };
            let cx = if i == 0 { axis_x_c } else { grid_c };
            if let (Some(a), Some(b)) = (
                project_eyes(&m.shown_eyes, Vec3::new(v, 0.0, -16.0), rw, rh),
                project_eyes(&m.shown_eyes, Vec3::new(v, 0.0, 16.0), rw, rh),
            ) {
                sh = sh.line([ox + a[0], oy + a[1]], [ox + b[0], oy + b[1]], 1.0, LineCap::Butt, cz);
            }
            if let (Some(a), Some(b)) = (
                project_eyes(&m.shown_eyes, Vec3::new(-16.0, 0.0, v), rw, rh),
                project_eyes(&m.shown_eyes, Vec3::new(16.0, 0.0, v), rw, rh),
            ) {
                sh = sh.line([ox + a[0], oy + a[1]], [ox + b[0], oy + b[1]], 1.0, LineCap::Butt, cx);
            }
        }
    }

    // Highlight selected entities (subtle ring) without cluttering unselected ones.
    for name in &m.selection {
        let Some(ent) = m.entities.iter().find(|e| &e.name == name) else { continue };
        let Some(aff) = entity_affine(ent, &m.entities) else { continue };
        let Some(p) = project_eyes(&m.shown_eyes, aff.position, rw, rh) else { continue };
        let (cx, cy) = (ox + p[0], oy + p[1]);
        let r = 7.0;
        let mut ring = Vec::with_capacity(17);
        for i in 0..=16 {
            let a = i as f32 * std::f32::consts::TAU / 16.0;
            ring.push([cx + a.cos() * r, cy + a.sin() * r]);
        }
        sh = sh.stroke(ring, 1.5, theme::ACCENT);
    }

    // Terrain brush ring lying on the land + Road/River spline preview.
    if !m.play_mode && m.terrain.active {
        if let Some(hit) = m.terrain.hover_hit {
            let r = m.terrain.radius.max(0.5);
            let ring_c = match m.terrain.tool {
                crate::model::terrain::TerrainTool::Lower => theme::ERR,
                crate::model::terrain::TerrainTool::Paint => {
                    let (_, hx) = crate::model::terrain::TERRAIN_MATERIALS
                        .get(m.terrain.material_idx)
                        .copied()
                        .unwrap_or(("grass", 0x5E9BFF));
                    theme::hex(hx)
                }
                crate::model::terrain::TerrainTool::Clear => theme::WARN,
                crate::model::terrain::TerrainTool::Plant => theme::OK,
                _ => theme::ACCENT,
            };
            let segs = 32;
            let mut outer = Vec::with_capacity(segs + 1);
            let mut inner = Vec::with_capacity(segs + 1);
            let ri = r * 0.35;
            for i in 0..=segs {
                let a = i as f32 * std::f32::consts::TAU / segs as f32;
                let (ca, sa) = (a.cos(), a.sin());
                if let Some(p) = project_eyes(&m.shown_eyes, Vec3::new(hit.x + ca * r, hit.y + 0.08, hit.z + sa * r), rw, rh) {
                    outer.push([ox + p[0], oy + p[1]]);
                }
                if let Some(p) = project_eyes(&m.shown_eyes, Vec3::new(hit.x + ca * ri, hit.y + 0.08, hit.z + sa * ri), rw, rh) {
                    inner.push([ox + p[0], oy + p[1]]);
                }
            }
            if outer.len() >= 2 {
                sh = sh.stroke(outer.clone(), 3.6, theme::hexa(0x0B0D11, 0.55));
                sh = sh.stroke(outer, 1.9, ring_c);
            }
            if inner.len() >= 2 {
                sh = sh.stroke(inner, 1.1, Color { a: 0.45, ..ring_c });
            }
            if let Some(cp) = project_eyes(&m.shown_eyes, Vec3::new(hit.x, hit.y + 0.08, hit.z), rw, rh) {
                let (cx, cy) = (ox + cp[0], oy + cp[1]);
                sh = sh.line([cx - 6.0, cy], [cx + 6.0, cy], 1.4, LineCap::Round, ring_c);
                sh = sh.line([cx, cy - 6.0], [cx, cy + 6.0], 1.4, LineCap::Round, ring_c);
            }
        }
        // Road / River queued spline points.
        let pts = &m.terrain.path_points;
        if !pts.is_empty() {
            let path_c = if m.terrain.tool == crate::model::terrain::TerrainTool::River {
                theme::ACCENT
            } else {
                theme::WARN
            };
            let mut screen_pts = Vec::with_capacity(pts.len());
            for wp in pts {
                if let Some(p) = project_eyes(&m.shown_eyes, Vec3::new(wp.x, wp.y + 0.15, wp.z), rw, rh) {
                    screen_pts.push([ox + p[0], oy + p[1]]);
                }
            }
            if screen_pts.len() >= 2 {
                sh = sh.stroke(screen_pts.clone(), 4.5, theme::hexa(0x0B0D11, 0.6));
                sh = sh.stroke(screen_pts.clone(), 2.4, path_c);
            }
            for sp in screen_pts {
                let mut dot = Vec::with_capacity(12);
                for i in 0..12 {
                    let a = i as f32 * std::f32::consts::TAU / 12.0;
                    dot.push([sp[0] + a.cos() * 4.5, sp[1] + a.sin() * 4.5]);
                }
                sh = sh.fill(dot, theme::TEXT);
            }
        }
    }

    // Active transform gizmo drawn strictly from `Frame::eyes`.
    if !m.play_mode && !m.terrain.active && m.gizmo_mode != GizmoMode::Select {
        if let Some(gf) = gizmo_frame(m, rw, rh) {
            let o = [ox + gf.origin_px[0], oy + gf.origin_px[1]];

            if m.gizmo_mode == GizmoMode::Rotate {
                for axis in [GizmoAxis::X, GizmoAxis::Y, GizmoAxis::Z] {
                    let hot = m.active_axis == Some(axis) || m.hover_axis == Some(axis);
                    let base = axis_color(axis);
                    let c = if hot { theme::TEXT } else { base };
                    let pts: Vec<[f32; 2]> = ring_points_px(m, &gf, axis, rw, rh, 36)
                        .into_iter()
                        .map(|p| [ox + p[0], oy + p[1]])
                        .collect();
                    if pts.len() >= 2 {
                        sh = sh.stroke(pts.clone(), if hot { 4.2 } else { 3.0 }, theme::hexa(0x0B0D11, 0.55));
                        sh = sh.stroke(pts, if hot { 2.6 } else { 1.8 }, c);
                    }
                }
            } else {
                // Plane handles (Move & Scale).
                for plane in [GizmoAxis::XY, GizmoAxis::YZ, GizmoAxis::XZ] {
                    if let Some(q) = plane_quad_px(m, &gf, plane, rw, rh) {
                        let hot = m.active_axis == Some(plane) || m.hover_axis == Some(plane);
                        let base = axis_color(plane);
                        let fill_c = if hot {
                            Color { a: 0.42, ..base }
                        } else {
                            Color { a: 0.16, ..base }
                        };
                        let stroke_c = if hot { theme::TEXT } else { Color { a: 0.65, ..base } };
                        let p = Path::new()
                            .move_to([ox + q[0][0], oy + q[0][1]])
                            .line_to([ox + q[1][0], oy + q[1][1]])
                            .line_to([ox + q[2][0], oy + q[2][1]])
                            .line_to([ox + q[3][0], oy + q[3][1]])
                            .close();
                        sh = sh.fill_path(&p, fill_c).stroke_path(&p, 1.2, LineCap::Round, stroke_c);
                    }
                }

                // Axis handles.
                for axis in [GizmoAxis::X, GizmoAxis::Y, GizmoAxis::Z] {
                    let dir = axis_dir(gf.rot, axis);
                    let Some(tip) = project_eyes(&m.shown_eyes, gf.origin.add(dir.mul(gf.len)), rw, rh) else { continue };
                    let tip = [ox + tip[0], oy + tip[1]];
                    let hot = m.active_axis == Some(axis) || m.hover_axis == Some(axis);
                    let c = if hot { theme::TEXT } else { axis_color(axis) };
                    sh = sh.line(o, tip, if hot { 4.8 } else { 3.8 }, LineCap::Round, theme::hexa(0x0B0D11, 0.58));
                    sh = sh.line(o, tip, if hot { 2.8 } else { 2.0 }, LineCap::Round, c);
                    if m.gizmo_mode == GizmoMode::Scale {
                        let b = Path::new()
                            .move_to([tip[0] - 4.0, tip[1] - 4.0])
                            .line_to([tip[0] + 4.0, tip[1] - 4.0])
                            .line_to([tip[0] + 4.0, tip[1] + 4.0])
                            .line_to([tip[0] - 4.0, tip[1] + 4.0])
                            .close();
                        sh = sh.fill_path(&b, c);
                    } else {
                        let dx = tip[0] - o[0];
                        let dy = tip[1] - o[1];
                        let len = (dx * dx + dy * dy).sqrt().max(1.0);
                        let (ux, uy) = (dx / len, dy / len);
                        let (nx, ny) = (-uy, ux);
                        let head = Path::new()
                            .move_to([tip[0] + ux * 6.0, tip[1] + uy * 6.0])
                            .line_to([tip[0] - ux * 5.0 + nx * 4.5, tip[1] - uy * 5.0 + ny * 4.5])
                            .line_to([tip[0] - ux * 5.0 - nx * 4.5, tip[1] - uy * 5.0 - ny * 4.5])
                            .close();
                        sh = sh.fill_path(&head, c);
                    }
                }
            }

            // Center pivot dot.
            let mut center = Vec::with_capacity(12);
            for i in 0..12 {
                let a = i as f32 * std::f32::consts::TAU / 12.0;
                center.push([o[0] + a.cos() * 3.8, o[1] + a.sin() * 3.8]);
            }
            sh = sh.fill(center, theme::TEXT);
        }
    }

    // Marquee box selection rectangle.
    if let Some((a, b)) = m.box_select {
        let (x0, x1) = (a[0].min(b[0]), a[0].max(b[0]));
        let (y0, y1) = (a[1].min(b[1]), a[1].max(b[1]));
        let rect = Path::new()
            .move_to([x0, y0])
            .line_to([x1, y0])
            .line_to([x1, y1])
            .line_to([x0, y1])
            .close();
        sh = sh.fill_path(&rect, theme::hexa(0x5E9BFF, 0.14)).stroke_path(&rect, 1.2, LineCap::Butt, theme::ACCENT);
    }

    sh.view_box(vw, vh)
}
