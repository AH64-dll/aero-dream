//! Right dock: schema-driven `Details` inspector (with live PBR material ball & look swatches)
//! and `Tuning` (`sky` & `look` + look presets).

use crate::model::RightTab;
use crate::model::commands::{cmd_add_component, cmd_del_component, cmd_tuning_set};
use crate::model::parse::{EntityData, FieldSchema};
use crate::theme;
use crate::ui::AppState;
use crate::ui::controls::field_row;
use crate::ui::icons::{icon_eye, icon_lock};
use crate::ui::material_panel::{look_swatch_grid, material_preview_section};
use crate::ui::widgets::{badge, btn, icon_btn, tab_btn};
use rune::{Cursor, El, SurfaceFit, col, el, row, text};

pub fn view(s: &AppState) -> El {
    let tab = s.model.right_tab;
    let dock_w = if s.model.window_w < 920.0 {
        244.0
    } else if s.model.window_w < 1100.0 {
        268.0
    } else {
        296.0
    };

    let tabs = row()
        .w_full()
        .h(28.0)
        .items_center()
        .fill(theme::SURFACE_ALT)
        .border_sides([0.0, 0.0, 1.0, 0.0], theme::BORDER)
        .child(tab_btn("rt-details", "Details", tab == RightTab::Details, |s: &mut AppState| {
            s.model.right_tab = RightTab::Details;
        }))
        .child(tab_btn("rt-tuning", "Tuning", tab == RightTab::Tuning, |s: &mut AppState| {
            s.model.right_tab = RightTab::Tuning;
        }));

    let body = match tab {
        RightTab::Details => details_view(s),
        RightTab::Tuning => tuning_view(s),
    };

    col()
        .key("right-dock")
        .w(dock_w)
        .h_full()
        .min_h(0.0)
        .fill(theme::PANEL)
        .border_sides([0.0, 0.0, 0.0, 1.0], theme::BORDER)
        .child(tabs)
        .child(body)
}

fn details_view(s: &AppState) -> El {
    let Some(ent) = s.model.primary_entity() else {
        return col()
            .w_full()
            .grow(1.0)
            .center()
            .padding(16.0)
            .gap(6.0)
            .child(text("Nothing selected").font(theme::ui(12.5, 600.0)).color(theme::TEXT_DIM))
            .child(
                text("Pick an entity in Things or click it in the view.")
                    .font(theme::ui(11.0, 400.0))
                    .color(theme::TEXT_MUTE)
                    .wrap(),
            );
    };

    let sel_count = s.model.selection.len();
    let hidden = s.model.is_hidden(&ent.name);
    let locked = s.model.is_locked(&ent.name);
    let ent_eye = ent.name.clone();
    let ent_lock = ent.name.clone();
    let ent_mat = ent.name.clone();
    let needs_mat = ent.components.contains_key("model") && !ent.components.contains_key("material");

    let header = row()
        .w_full()
        .h(32.0)
        .px(7.0)
        .gap(4.0)
        .items_center()
        .justify_between()
        .border_sides([0.0, 0.0, 1.0, 0.0], theme::BORDER)
        .child(
            row()
                .gap(5.0)
                .items_center()
                .min_w(0.0)
                .shrink()
                .child(text(&ent.name).font(theme::ui(12.0, 600.0)).color(theme::TEXT).truncate())
                .child(if sel_count > 1 {
                    badge(format!("{sel_count}"), theme::ACCENT, theme::ACCENT_SOFT)
                } else {
                    el()
                }),
        )
        .child(
            row()
                .gap(2.0)
                .items_center()
                .child(icon_btn(
                    "det-eye",
                    icon_eye(!hidden, if hidden { theme::WARN } else { theme::TEXT_DIM }),
                    "Hide / Show",
                    hidden,
                    move |s: &mut AppState| s.toggle_entity_hidden(&ent_eye),
                ))
                .child(icon_btn(
                    "det-lock",
                    icon_lock(locked, if locked { theme::ACCENT } else { theme::TEXT_DIM }),
                    "Lock / Unlock",
                    locked,
                    move |s: &mut AppState| s.toggle_entity_locked(&ent_lock),
                ))
                .child(btn(
                    "det-add-comp",
                    if s.show_add_comp { "×" } else { "+ Comp" },
                    s.show_add_comp,
                    |s: &mut AppState| {
                        s.show_add_comp = !s.show_add_comp;
                    },
                )),
        );

    let mut list = col().w_full().padding(6.0).gap(6.0);
    if s.show_add_comp {
        let mut picker = row()
            .w_full()
            .padding(5.0)
            .gap(4.0)
            .flex_wrap()
            .radius(5.0)
            .fill(theme::SURFACE)
            .border_sides([1.0; 4], theme::BORDER_STRONG);
        let mut any = false;
        for comp_name in s.model.schemas.keys() {
            if ent.components.contains_key(comp_name) { continue; }
            any = true;
            let ent_n = ent.name.clone();
            let c_n = comp_name.clone();
            picker = picker.child(btn(format!("ac-{comp_name}"), comp_name, false, move |s: &mut AppState| {
                s.send_edit(&cmd_add_component(&ent_n, &c_n));
                s.show_add_comp = false;
            }));
        }
        if !any {
            picker = picker.child(
                text("All known components attached.")
                    .font(theme::ui(10.5, 400.0))
                    .color(theme::TEXT_MUTE),
            );
        }
        list = list.child(picker);
    }

    if needs_mat {
        list = list.child(
            row()
                .w_full()
                .padding(6.0)
                .items_center()
                .justify_between()
                .radius(5.0)
                .fill(theme::SURFACE)
                .border_sides([1.0; 4], theme::BORDER)
                .child(text("No custom material").font(theme::ui(10.5, 400.0)).color(theme::TEXT_DIM))
                .child(btn("det-add-mat", "+ Material", true, move |s: &mut AppState| {
                    s.send_edit(&cmd_add_component(&ent_mat, "material"));
                })),
        );
    }

    let mut comp_names: Vec<&String> = ent.components.keys().collect();
    comp_names.sort_by_key(|c| match c.as_str() {
        "place" => (0, c.as_str()),
        "material" => (1, c.as_str()),
        "model" => (2, c.as_str()),
        "light" => (3, c.as_str()),
        "terrain" => (0, c.as_str()),
        _ => (9, c.as_str()),
    });
    for comp_name in comp_names {
        list = list.child(component_card(s, ent, comp_name));
    }

    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(header)
        .child(
            el().key("details-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(rune::ScrollSpec::default())
                .child(list),
        )
}

fn component_card(s: &AppState, ent: &EntityData, comp_name: &str) -> El {
    let schema = s.model.schemas.get(comp_name);
    let collapsed = s.collapsed_comps.contains(comp_name);
    let c_key = comp_name.to_string();
    let ent_del = ent.name.clone();
    let c_del = comp_name.to_string();
    let title = schema.map(|sc| sc.name.clone()).unwrap_or_else(|| comp_name.to_string());

    let head = row()
        .w_full()
        .h(24.0)
        .px(6.0)
        .items_center()
        .justify_between()
        .fill(theme::SURFACE_ALT)
        .hover_fill(theme::HOVER)
        .border_sides([0.0, 0.0, if collapsed { 0.0 } else { 1.0 }, 0.0], theme::BORDER)
        .child(
            row()
                .gap(5.0)
                .items_center()
                .grow(1.0)
                .h_full()
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut AppState| {
                    if !s.collapsed_comps.remove(&c_key) {
                        s.collapsed_comps.insert(c_key.clone());
                    }
                })
                .child(rune::canvas(theme::icon_chevron(!collapsed, theme::TEXT_DIM)).size(10.0, 10.0))
                .child(text(title).font(theme::ui(11.0, 600.0)).color(theme::TEXT)),
        )
        .child(icon_btn(
            format!("rm-{comp_name}"),
            theme::icon_close(theme::TEXT_MUTE),
            format!("Remove {comp_name}"),
            false,
            move |s: &mut AppState| s.send_edit(&cmd_del_component(&ent_del, &c_del)),
        ));

    let mut card = col()
        .key(format!("card-{comp_name}"))
        .w_full()
        .radius(5.0)
        .fill(theme::SURFACE)
        .border_sides([1.0; 4], theme::BORDER)
        .clip_soft(0.0)
        .child(head);
    if collapsed { return card; }

    let mut body = col().w_full().padding(6.0).gap(4.0);

    // Live PBR material preview ball & look-preset pictures directly inside `material`.
    if comp_name == "material" {
        body = body.child(material_preview_section(s, ent));
    }

    if let Some(sc) = schema {
        if !sc.help.is_empty() && comp_name != "material" {
            body = body.child(text(&sc.help).font(theme::ui(9.5, 400.0)).color(theme::TEXT_MUTE).wrap());
        }
        if sc.fields.is_empty() {
            body = body.child(
                text("Marker component (no fields)")
                    .font(theme::ui(10.5, 400.0))
                    .color(theme::TEXT_MUTE),
            );
        }
        for f in &sc.fields {
            let raw = ent.raw_value(comp_name, &f.name, &s.model.schemas);
            let is_def = ent.is_default(comp_name, &f.name);
            body = body.child(field_row(s, &ent.name, sc, f, &raw, is_def, false));
        }
    } else if let Some(raw_fields) = ent.components.get(comp_name) {
        for (k, v) in raw_fields {
            let fake = FieldSchema {
                name: k.clone(),
                kind: "text".into(),
                default: String::new(),
                range: None,
                help: String::new(),
            };
            body = body.child(
                row()
                    .w_full()
                    .justify_between()
                    .child(text(&fake.name).font(theme::ui(10.5, 400.0)).color(theme::TEXT_DIM))
                    .child(text(v).font(theme::mono(10.5, 400.0)).color(theme::TEXT)),
            );
        }
    }
    card = card.child(body);
    card
}

fn tuning_view(s: &AppState) -> El {
    let img_sz = s.viewport_pixels.size();
    let preview = if img_sz.0 > 0 && img_sz.1 > 0 {
        el().w_full()
            .h(142.0)
            .radius(5.0)
            .fill(theme::WELL)
            .border_sides([1.0; 4], theme::BORDER)
            .clip_soft(0.0)
            .pixels_fit(&s.viewport_pixels, SurfaceFit::Fit)
    } else {
        el().w_full()
            .h(96.0)
            .radius(5.0)
            .fill(theme::WELL)
            .border_sides([1.0; 4], theme::BORDER)
            .center()
            .child(text("Live look preview").font(theme::ui(11.0, 400.0)).color(theme::TEXT_MUTE))
    };

    let presets = row()
        .w_full()
        .gap(3.0)
        .flex_wrap()
        .child(btn("pre-film", "Film", false, |s: &mut AppState| {
            apply_look_preset(s, 0.25, 1.08, 1.05, 0.12, 0.0, 0.0, 0.0);
        }))
        .child(btn("pre-toon", "Toon", false, |s: &mut AppState| {
            apply_look_preset(s, 0.05, 1.12, 1.25, 0.0, 3.0, 2.0, 0.0);
        }))
        .child(btn("pre-retro", "Retro", false, |s: &mut AppState| {
            apply_look_preset(s, 0.1, 1.1, 0.9, 0.15, 0.0, 0.0, 180.0);
        }))
        .child(btn("pre-clean", "Clean", false, |s: &mut AppState| {
            apply_look_preset(s, 0.15, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0);
        }));

    let mut content = col().w_full().padding(6.0).gap(6.0).child(preview).child(presets);

    // Quick look-preset sphere grid to apply onto currently selected entity.
    if let Some(sel) = s.model.selection.first() {
        content = content.child(
            col()
                .w_full()
                .padding(6.0)
                .gap(4.0)
                .radius(5.0)
                .fill(theme::SURFACE)
                .border_sides([1.0; 4], theme::BORDER)
                .child(text(format!("Looks -> {sel}")).font(theme::ui(10.5, 600.0)).color(theme::TEXT_DIM))
                .child(look_swatch_grid(s, sel, true)),
        );
    }

    // Schema-driven: automatically displays every field of `sky` and `look`, including newly merged fields.
    for comp_name in ["sky", "look"] {
        if let Some(sc) = s.model.schemas.get(comp_name) {
            let ent = s.model.entities.iter().find(|e| e.components.contains_key(comp_name));
            let ent_name = ent.map(|e| e.name.as_str()).unwrap_or(comp_name);
            let mut card = col()
                .w_full()
                .radius(5.0)
                .fill(theme::SURFACE)
                .border_sides([1.0; 4], theme::BORDER)
                .clip_soft(0.0)
                .child(
                    row()
                        .w_full()
                        .h(24.0)
                        .px(8.0)
                        .items_center()
                        .justify_between()
                        .fill(theme::SURFACE_ALT)
                        .border_sides([0.0, 0.0, 1.0, 0.0], theme::BORDER)
                        .child(text(comp_name).font(theme::ui(11.0, 600.0)).color(theme::TEXT))
                        .child(
                            text(if ent.is_some() { ent_name } else { "auto-create" })
                                .font(theme::mono(9.5, 400.0))
                                .color(theme::TEXT_MUTE),
                        ),
                );
            let mut fields_col = col().w_full().padding(6.0).gap(4.0);
            for f in &sc.fields {
                let raw = ent
                    .map(|e| e.raw_value(comp_name, &f.name, &s.model.schemas))
                    .unwrap_or_else(|| f.default.clone());
                let is_def = ent.is_none_or(|e| e.is_default(comp_name, &f.name));
                fields_col = fields_col.child(field_row(s, ent_name, sc, f, &raw, is_def, true));
            }
            card = card.child(fields_col);
            content = content.child(card);
        }
    }

    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(
            el().key("tuning-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(rune::ScrollSpec::default())
                .child(content),
        )
}

fn apply_look_preset(
    s: &mut AppState,
    bloom: f32,
    contrast: f32,
    sat: f32,
    warmth: f32,
    bands: f32,
    line: f32,
    pixels: f32,
) {
    for (field, val) in [
        ("bloom", bloom),
        ("contrast", contrast),
        ("saturation", sat),
        ("warmth", warmth),
        ("bands", bands),
        ("line", line),
        ("pixels", pixels),
    ] {
        let cmd = cmd_tuning_set(&s.model.entities, "look", field, &crate::model::parse::fmt_num(val));
        s.send_edit(&cmd);
    }
    s.model.last_info = "applied look preset".into();
}
