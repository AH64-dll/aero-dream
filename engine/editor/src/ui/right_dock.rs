//! Right dock: schema-driven `Details` inspector and `Tuning` (`sky` & `look` + preview).

use crate::model::RightTab;
use crate::model::commands::{cmd_add_component, cmd_del_component, cmd_tuning_set};
use crate::model::parse::{EntityData, FieldSchema};
use crate::theme;
use crate::ui::AppState;
use crate::ui::controls::field_row;
use crate::ui::widgets::{badge, btn, icon_btn, tab_btn};
use rune::{Cursor, El, SurfaceFit, col, el, row, text};

pub fn view(s: &AppState) -> El {
    let tab = s.model.right_tab;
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
        .w(292.0)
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
    let header = row()
        .w_full()
        .h(32.0)
        .px(8.0)
        .items_center()
        .justify_between()
        .border_sides([0.0, 0.0, 1.0, 0.0], theme::BORDER)
        .child(
            row()
                .gap(6.0)
                .items_center()
                .min_w(0.0)
                .shrink()
                .child(text(&ent.name).font(theme::ui(12.5, 600.0)).color(theme::TEXT).truncate())
                .child(if sel_count > 1 {
                    badge(format!("{sel_count} sel"), theme::ACCENT, theme::ACCENT_SOFT)
                } else {
                    el()
                }),
        )
        .child(btn(
            "det-add-comp",
            if s.show_add_comp { "Close" } else { "+ Comp" },
            s.show_add_comp,
            |s: &mut AppState| {
                s.show_add_comp = !s.show_add_comp;
            },
        ));

    let mut list = col().w_full().padding(6.0).gap(5.0);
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

    let mut comp_names: Vec<&String> = ent.components.keys().collect();
    comp_names.sort_by_key(|c| (c.as_str() != "place", c.as_str()));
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
                .child(text(title).font(theme::ui(11.5, 600.0)).color(theme::TEXT)),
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
    if let Some(sc) = schema {
        if !sc.help.is_empty() {
            body = body.child(text(&sc.help).font(theme::ui(10.0, 400.0)).color(theme::TEXT_MUTE).wrap());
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
                    .child(text(&fake.name).font(theme::ui(11.0, 400.0)).color(theme::TEXT_DIM))
                    .child(text(v).font(theme::mono(11.0, 400.0)).color(theme::TEXT)),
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
            .h(157.0)
            .radius(5.0)
            .fill(theme::WELL)
            .border_sides([1.0; 4], theme::BORDER)
            .clip_soft(0.0)
            .pixels_fit(&s.viewport_pixels, SurfaceFit::Fit)
    } else {
        el().w_full()
            .h(100.0)
            .radius(5.0)
            .fill(theme::WELL)
            .border_sides([1.0; 4], theme::BORDER)
            .center()
            .child(text("Live look preview").font(theme::ui(11.0, 400.0)).color(theme::TEXT_MUTE))
    };

    let presets = row()
        .w_full()
        .gap(4.0)
        .child(btn("pre-dawn", "Dawn", false, |s: &mut AppState| {
            let cmd = cmd_tuning_set(&s.model.entities, "sky", "hour", "6.2");
            s.send_edit(&cmd);
            let w = cmd_tuning_set(&s.model.entities, "look", "warmth", "0.35");
            s.send_edit(&w);
        }).grow(1.0))
        .child(btn("pre-noon", "Noon", false, |s: &mut AppState| {
            let cmd = cmd_tuning_set(&s.model.entities, "sky", "hour", "12.5");
            s.send_edit(&cmd);
            let w = cmd_tuning_set(&s.model.entities, "look", "warmth", "0");
            s.send_edit(&w);
        }).grow(1.0))
        .child(btn("pre-dusk", "Dusk", false, |s: &mut AppState| {
            let cmd = cmd_tuning_set(&s.model.entities, "sky", "hour", "18.2");
            s.send_edit(&cmd);
            let w = cmd_tuning_set(&s.model.entities, "look", "warmth", "0.45");
            s.send_edit(&w);
        }).grow(1.0))
        .child(btn("pre-night", "Night", false, |s: &mut AppState| {
            let cmd = cmd_tuning_set(&s.model.entities, "sky", "hour", "23.0");
            s.send_edit(&cmd);
            let w = cmd_tuning_set(&s.model.entities, "look", "warmth", "-0.35");
            s.send_edit(&w);
        }).grow(1.0));

    let mut content = col().w_full().padding(6.0).gap(6.0).child(preview).child(presets);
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
                        .child(text(comp_name).font(theme::ui(11.5, 600.0)).color(theme::TEXT))
                        .child(
                            text(if ent.is_some() { ent_name } else { "auto-create" })
                                .font(theme::mono(10.0, 400.0))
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
