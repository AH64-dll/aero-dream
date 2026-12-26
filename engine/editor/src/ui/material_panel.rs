//! Live PBR material preview ball and clickable look-preset swatches inside `Details` & `Tuning`.

use crate::model::mat_preview::{LOOK_PRESETS, MatParams};
use crate::model::parse::EntityData;
use crate::theme;
use crate::ui::AppState;
use rune::{Cursor, El, SurfaceFit, col, el, row, text};

pub fn material_preview_section(s: &AppState, ent: &EntityData) -> El {
    let params = MatParams::from_entity(ent);
    let summary = format!(
        "rough {:.2} · metal {:.2}{}",
        params.roughness,
        params.metal,
        if params.coat > 0.05 { " · coat" } else if params.clear > 0.05 { " · glass" } else if params.fuzz > 0.05 { " · fuzz" } else if params.waxy > 0.05 { " · waxy" } else { "" },
    );

    let ball = el()
        .size(84.0, 84.0)
        .radius(42.0)
        .fill(theme::WELL)
        .clip_soft(0.0)
        .pixels_fit(&s.mat_ball_pixels, SurfaceFit::Fit);

    let header = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(ball)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(text("Material Preview").font(theme::ui(11.0, 600.0)).color(theme::TEXT))
                .child(text(summary).font(theme::mono(9.5, 400.0)).color(theme::TEXT_DIM).wrap())
                .child(text("Pick a look below or drag sliders.").font(theme::ui(9.5, 400.0)).color(theme::TEXT_MUTE).wrap()),
        );

    let swatches = look_swatch_grid(s, &ent.name, false);

    col()
        .w_full()
        .pb(4.0)
        .gap(6.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], theme::BORDER)
        .child(header)
        .child(swatches)
}

pub fn look_swatch_grid(s: &AppState, ent_name: &str, ensure_comp: bool) -> El {
    let mut grid = col().w_full().gap(if ensure_comp { 2.0 } else { 3.0 });
    let cols = 6;
    for chunk in LOOK_PRESETS.chunks(cols) {
        let mut r = row().w_full().gap(if ensure_comp { 2.0 } else { 3.0 });
        for preset in chunk {
            let e_n = ent_name.to_string();
            let pname = preset.name;
            let pval = preset.params;
            let px_opt = s.look_swatches.get(pname);
            let thumb_sz = if ensure_comp { 22.0 } else { 28.0 };
            let thumb = if let Some(px) = px_opt {
                el().size(thumb_sz, thumb_sz).radius(4.0).clip_soft(0.0).pixels_fit(px, SurfaceFit::Fit)
            } else {
                el().size(thumb_sz, thumb_sz).radius(4.0).fill(theme::WELL)
            };
            r = r.child(
                col()
                    .key(format!("lsw-{pname}"))
                    .grow(1.0)
                    .min_w(0.0)
                    .py(2.0)
                    .gap(1.0)
                    .radius(4.0)
                    .items_center()
                    .fill(theme::WELL)
                    .hover_fill(theme::HOVER)
                    .border_sides([1.0; 4], theme::BORDER)
                    .hover_border(theme::ACCENT)
                    .cursor(Cursor::Pointer)
                    .label(pname)
                    .on_press(move |s: &mut AppState| {
                        let target = if ensure_comp {
                            s.model.selection.first().cloned().unwrap_or_else(|| e_n.clone())
                        } else {
                            e_n.clone()
                        };
                        if let Some(ent) = s.model.entities.iter_mut().find(|e| e.name == target) {
                            let m = ent.components.entry("material".into()).or_default();
                            m.insert("color".into(), crate::model::parse::fmt_vec(&pval.color));
                            m.insert("roughness".into(), crate::model::parse::fmt_num(pval.roughness));
                            m.insert("metal".into(), crate::model::parse::fmt_num(pval.metal));
                            m.insert("clear".into(), crate::model::parse::fmt_num(pval.clear));
                            m.insert("coat".into(), crate::model::parse::fmt_num(pval.coat));
                            m.insert("fuzz".into(), crate::model::parse::fmt_num(pval.fuzz));
                            m.insert("waxy".into(), crate::model::parse::fmt_num(pval.waxy));
                        }
                        let mut cmd = pval.apply_cmd(&target);
                        if ensure_comp {
                            let has_mat = s.model.entities.iter().any(|e| e.name == target && e.components.contains_key("material"));
                            if !has_mat {
                                cmd = format!("add {target} material; {cmd}");
                            }
                        }
                        s.send_edit(&cmd);
                        s.refresh_material_ball();
                    })
                    .child(thumb)
                    .child(
                        text(short_look_name(pname))
                            .font(theme::ui(8.0, 400.0))
                            .color(theme::TEXT_MUTE)
                            .truncate(),
                    ),
            );
        }
        grid = grid.child(r);
    }
    grid
}

fn short_look_name(name: &str) -> &str {
    match name {
        "wood_dark" => "darkwd",
        "concrete" => "concr",
        "car_paint" => "car",
        _ => name,
    }
}
