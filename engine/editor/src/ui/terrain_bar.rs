//! Floating viewport bar for sculpting and painting endless terrain (`ground` commands).

use crate::model::terrain::{TERRAIN_MATERIALS, TERRAIN_PLANTS, TerrainTool};
use crate::theme;
use crate::ui::AppState;
use crate::ui::icons::icon_mountain;
use crate::ui::widgets::{btn, frac_bar, pill_btn};
use rune::{Cursor, Drag, El, Phase, canvas, col, el, row, text};

pub fn view(s: &AppState) -> El {
    let tb = &s.model.terrain;
    if !tb.active {
        return el();
    }

    let mut tools = row().gap(2.0).items_center().flex_wrap();
    for tool in TerrainTool::ALL {
        let active = tb.tool == tool;
        tools = tools.child(pill_btn(
            format!("tb-t-{}", tool.label()),
            tool.label(),
            active,
            move |s: &mut AppState| {
                s.model.terrain.tool = tool;
                if !tool.is_path() {
                    s.model.terrain.path_points.clear();
                }
            },
        ));
    }

    let second_label = if tb.tool.is_path() { "Width" } else { "Power" };
    let second_val = if tb.tool.is_path() { tb.path_width } else { tb.strength };
    let second_lo = if tb.tool.is_path() { 1.0 } else { 0.1 };
    let second_hi = if tb.tool.is_path() { 24.0 } else { 8.0 };

    let sliders = row()
        .gap(8.0)
        .items_center()
        .child(compact_slider("t-rad", "Size", tb.radius, 1.0, 64.0, "m", |s, v| {
            s.model.terrain.radius = v;
        }))
        .child(compact_slider("t-str", second_label, second_val, second_lo, second_hi, "", move |s, v| {
            if s.model.terrain.tool.is_path() {
                s.model.terrain.path_width = v;
            } else {
                s.model.terrain.strength = v;
            }
        }))
        .child(if let Some(h) = tb.hover_hit {
            text(format!("({:.0}, {:.1}, {:.0}) {}", h.x, h.y, h.z, tb.hover_info))
                .font(theme::mono(9.5, 400.0))
                .color(theme::TEXT_MUTE)
        } else {
            text("Move over land to aim").font(theme::mono(9.5, 400.0)).color(theme::TEXT_MUTE)
        });

    let extra = match tb.tool {
        TerrainTool::Paint => {
            let mut r = row().gap(3.0).items_center().flex_wrap();
            for (i, (name, hex_c)) in TERRAIN_MATERIALS.iter().enumerate() {
                let active = tb.material_idx == i;
                r = r.child(
                    row()
                        .key(format!("tmat-{name}"))
                        .h(20.0)
                        .px(5.0)
                        .gap(4.0)
                        .radius(3.0)
                        .fill(if active { theme::ACCENT_SOFT } else { theme::SURFACE })
                        .border_sides([1.0; 4], if active { theme::ACCENT } else { theme::BORDER })
                        .items_center()
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut AppState| s.model.terrain.material_idx = i)
                        .child(el().size(9.0, 9.0).radius(2.0).fill(theme::hex(*hex_c)))
                        .child(
                            text(*name)
                                .font(theme::ui(9.5, if active { 600.0 } else { 400.0 }))
                                .color(if active { theme::TEXT } else { theme::TEXT_DIM }),
                        ),
                );
            }
            r
        }
        TerrainTool::Plant => {
            let mut r = row().gap(3.0).items_center().flex_wrap();
            for (i, name) in TERRAIN_PLANTS.iter().enumerate() {
                let active = tb.plant_idx == i;
                r = r.child(pill_btn(format!("tplt-{name}"), *name, active, move |s: &mut AppState| {
                    s.model.terrain.plant_idx = i;
                }));
            }
            r
        }
        TerrainTool::Road | TerrainTool::River => {
            let pts = tb.path_points.len();
            row()
                .gap(5.0)
                .items_center()
                .child(text(format!("{pts} points (click land)")).font(theme::mono(10.0, 500.0)).color(theme::TEXT_DIM))
                .child(btn("tpath-apply", "Apply", pts >= 2, |s: &mut AppState| {
                    s.commit_terrain_path();
                }))
                .child(btn("tpath-back", "Pop", false, |s: &mut AppState| {
                    s.model.terrain.path_points.pop();
                }))
                .child(btn("tpath-clr", "Clear", false, |s: &mut AppState| {
                    s.model.terrain.path_points.clear();
                }))
        }
        TerrainTool::Flatten => {
            let fh = tb.flatten_height.map(|h| format!("Target y={h:.1}m")).unwrap_or_else(|| "Auto-samples on click".into());
            row()
                .gap(6.0)
                .items_center()
                .child(text(fh).font(theme::mono(9.5, 400.0)).color(theme::TEXT_DIM))
                .child(btn("tflat-clr", "Re-sample", false, |s: &mut AppState| {
                    s.model.terrain.flatten_height = None;
                }))
        }
        _ => el(),
    };

    col()
        .key("terrain-bar")
        .absolute(10.0, 44.0)
        .max_w(580.0)
        .padding(6.0)
        .gap(5.0)
        .radius(6.0)
        .fill(theme::PILL_BG)
        .border_sides([1.0; 4], theme::BORDER_STRONG)
        .wheel_passes_below()
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .gap(6.0)
                .pb(4.0)
                .border_sides([0.0, 0.0, 1.0, 0.0], theme::BORDER)
                .child(
                    row()
                        .items_center()
                        .gap(6.0)
                        .child(canvas(icon_mountain(theme::ACCENT)).size(13.0, 13.0))
                        .child(text("LAND").font(theme::ui(10.0, 700.0)).color(theme::ACCENT))
                        .child(tools),
                )
                .child(btn("tb-land-x", "Done", false, |s: &mut AppState| {
                    s.model.terrain.active = false;
                })),
        )
        .child(sliders)
        .child(extra)
}

fn compact_slider(
    key: &'static str,
    label: &'static str,
    val: f32,
    lo: f32,
    hi: f32,
    suffix: &'static str,
    on_change: impl Fn(&mut AppState, f32) + 'static,
) -> El {
    let frac = ((val - lo) / (hi - lo).max(0.001)).clamp(0.0, 1.0);
    row()
        .items_center()
        .gap(4.0)
        .child(text(label).font(theme::ui(10.0, 500.0)).color(theme::TEXT_DIM))
        .child(
            el().key(key)
                .w(78.0)
                .h(18.0)
                .radius(3.0)
                .fill(theme::WELL)
                .border_sides([1.0; 4], theme::BORDER)
                .hover_border(theme::BORDER_STRONG)
                .clip_soft(0.0)
                .cursor(Cursor::ResizeEw)
                .on_drag(move |s: &mut AppState, d: &mut Drag, _tx| {
                    if matches!(d.phase, Phase::Down | Phase::Move | Phase::Up) {
                        let next = (lo + (d.x / d.w.max(1.0)).clamp(0.0, 1.0) * (hi - lo)).clamp(lo, hi);
                        on_change(s, next);
                    }
                })
                .child(frac_bar(frac, theme::hexa(0x5E9BFF, 0.32), 0.0).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)))
                .child(
                    row()
                        .w_full()
                        .h_full()
                        .px(4.0)
                        .items_center()
                        .justify_end()
                        .child(text(format!("{val:.1}{suffix}")).font(theme::mono(9.5, 500.0)).color(theme::TEXT)),
                ),
        )
}
