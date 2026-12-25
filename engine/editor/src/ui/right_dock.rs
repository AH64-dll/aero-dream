//! Right dock: schema-driven `Details` inspector and `Tuning` (`sky` & `look` + preview).

use crate::model::RightTab;
use crate::model::commands::{cmd_add_component, cmd_del_component, cmd_reset_field, cmd_tuning_set};
use crate::model::parse::{
    ComponentSchema, EntityData, FieldSchema, fmt_num, fmt_vec, is_angle_rad_field, is_color_field,
    parse_numbers,
};
use crate::theme;
use crate::ui::AppState;
use crate::ui::widgets::{badge, btn, frac_bar, icon_btn, switch_el, tab_btn};
use rune::{Color, Cursor, Drag, El, Phase, SurfaceFit, col, el, row, text, text_input};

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
        .w(306.0)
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
                    badge(format!("+{sel_count}"), theme::ACCENT, theme::ACCENT_SOFT)
                } else {
                    el()
                }),
        )
        .child(btn("det-add-comp", if s.show_add_comp { "Close" } else { "+ Comp" }, s.show_add_comp, |s: &mut AppState| {
            s.show_add_comp = !s.show_add_comp;
        }));

    let mut list = col().w_full().padding(5.0).gap(5.0);
    if s.show_add_comp {
        let mut picker = row().w_full().padding(5.0).gap(4.0).flex_wrap().radius(5.0).fill(theme::SURFACE).border_sides([1.0; 4], theme::BORDER_STRONG);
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
            picker = picker.child(text("All known components attached.").font(theme::ui(10.5, 400.0)).color(theme::TEXT_MUTE));
        }
        list = list.child(picker);
    }

    for comp_name in ent.components.keys() {
        list = list.child(component_card(s, ent, comp_name));
    }

    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(header)
        .child(el().key("details-scroll").w_full().grow(1.0).min_h(0.0).scroll(rune::ScrollSpec::default()).child(list))
}

fn component_card(s: &AppState, ent: &EntityData, comp_name: &str) -> El {
    let schema = s.model.schemas.get(comp_name);
    let collapsed = s.collapsed_comps.contains(comp_name);
    let c_key = comp_name.to_string();
    let ent_del = ent.name.clone();
    let c_del = comp_name.to_string();
    let title = schema
        .map(|sc| if sc.help.is_empty() { sc.name.clone() } else { format!("{}", sc.name) })
        .unwrap_or_else(|| comp_name.to_string());

    let head = row()
        .w_full()
        .h(24.0)
        .px(6.0)
        .items_center()
        .justify_between()
        .fill(theme::SURFACE_ALT)
        .border_sides([0.0, 0.0, if collapsed { 0.0 } else { 1.0 }, 0.0], theme::BORDER)
        .child(
            row()
                .gap(5.0)
                .items_center()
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

    let mut body = col().w_full().padding(5.0).gap(4.0);
    if let Some(sc) = schema {
        if !sc.help.is_empty() {
            body = body.child(text(&sc.help).font(theme::ui(10.0, 400.0)).color(theme::TEXT_MUTE).wrap());
        }
        if sc.fields.is_empty() {
            body = body.child(text("Marker component (no fields)").font(theme::ui(10.5, 400.0)).color(theme::TEXT_MUTE));
        }
        for f in &sc.fields {
            let raw = ent.raw_value(comp_name, &f.name, &s.model.schemas);
            let is_def = ent.is_default(comp_name, &f.name);
            body = body.child(field_row(s, &ent.name, sc, f, &raw, is_def, false));
        }
    } else if let Some(raw_fields) = ent.components.get(comp_name) {
        for (k, v) in raw_fields {
            let fake = FieldSchema { name: k.clone(), kind: "text".into(), default: String::new(), range: None, help: String::new() };
            body = body.child(row().w_full().justify_between().child(text(&fake.name).font(theme::ui(11.0, 400.0)).color(theme::TEXT_DIM)).child(text(v).font(theme::mono(11.0, 400.0)).color(theme::TEXT)));
        }
    }
    card = card.child(body);
    card
}

fn field_row(
    s: &AppState,
    ent_name: &str,
    sc: &ComponentSchema,
    f: &FieldSchema,
    raw: &str,
    is_default: bool,
    tuning_mode: bool,
) -> El {
    let comp = sc.name.clone();
    let fname = f.name.clone();
    let ent_rst = ent_name.to_string();
    let comp_rst = comp.clone();
    let fname_rst = fname.clone();
    let addr = format!("{ent_name}.{comp}.{fname}");

    let label = row()
        .w(84.0)
        .shrink()
        .items_center()
        .gap(4.0)
        .child(el().size(4.0, 4.0).radius(2.0).fill(if is_default { Color::TRANSPARENT } else { theme::ACCENT }))
        .child(
            text(&f.name)
                .font(theme::ui(11.0, if is_default { 400.0 } else { 500.0 }))
                .color(if is_default { theme::TEXT_DIM } else { theme::TEXT })
                .truncate(),
        );

    let ctrl = match f.kind.as_str() {
        "bool" => {
            let on = matches!(raw, "true" | "1" | "on" | "yes");
            let e = ent_name.to_string();
            let c = comp.clone();
            let fn_ = fname.clone();
            row().grow(1.0).justify_end().child(switch_el(format!("sw-{addr}"), on, move |s: &mut AppState| {
                let next = if on { "false" } else { "true" };
                s.apply_field_edit(&e, &c, &fn_, next, tuning_mode);
            }))
        }
        "f32" | "i32" | "u32" => {
            let v = parse_numbers(raw, 1)[0];
            let is_int = f.kind != "f32";
            let angle_rad = is_angle_rad_field(&f.name, &comp, &f.kind);
            if angle_rad {
                let deg = v.to_degrees();
                let range_deg = f.range.map(|(a, b)| (a.to_degrees(), b.to_degrees()));
                scrubber_ctrl(s, &addr, ent_name, &comp, &fname, deg, range_deg, false, "°", theme::ACCENT, true, tuning_mode)
            } else {
                scrubber_ctrl(s, &addr, ent_name, &comp, &fname, v, f.range, is_int, "", theme::ACCENT, false, tuning_mode)
            }
        }
        "vec2" => vec_ctrl(s, &addr, ent_name, &comp, &fname, raw, 2, f.range, tuning_mode),
        "vec3" | "vec4" => {
            let count = if f.kind == "vec4" { 4 } else { 3 };
            if is_color_field(&f.name, &f.kind) {
                color_ctrl(s, &addr, ent_name, &comp, &fname, raw, count, tuning_mode)
            } else {
                vec_ctrl(s, &addr, ent_name, &comp, &fname, raw, count, f.range, tuning_mode)
            }
        }
        "quat" => {
            let vals = parse_numbers(raw, 3);
            let mut r = col().grow(1.0).min_w(0.0).gap(3.0);
            for (i, (axis, color)) in [("Y°", theme::AXIS_Y), ("P°", theme::AXIS_X), ("R°", theme::AXIS_Z)].into_iter().enumerate() {
                r = r.child(
                    row()
                        .w_full()
                        .gap(3.0)
                        .items_center()
                        .child(text(axis).font(theme::mono(9.5, 600.0)).color(color).w(16.0))
                        .child(vec_elem_scrubber(
                            &format!("{addr}-{i}"),
                            ent_name,
                            &comp,
                            &fname,
                            vals.clone(),
                            i,
                            Some((-180.0, 180.0)),
                            color,
                            tuning_mode,
                        )),
                );
            }
            r
        }
        "entity" => entity_picker_ctrl(s, &addr, ent_name, &comp, &fname, raw),
        _ => text_field_ctrl(s, &addr, ent_name, &comp, &fname, raw, tuning_mode),
    };

    let reset_btn = if !is_default && !tuning_mode {
        el().size(16.0, 16.0)
            .center()
            .cursor(Cursor::Pointer)
            .label("Reset to default")
            .on_press(move |s: &mut AppState| {
                if let Some(cmd) = cmd_reset_field(&ent_rst, &comp_rst, &fname_rst, &s.model.schemas) {
                    s.send_edit(&cmd);
                }
            })
            .child(rune::canvas(theme::icon_undo(theme::TEXT_MUTE)).size(10.0, 10.0))
    } else {
        el().size(16.0, 16.0)
    };

    row()
        .w_full()
        .min_h(22.0)
        .gap(4.0)
        .items_center()
        .child(label)
        .child(ctrl)
        .child(reset_btn)
}

#[allow(clippy::too_many_arguments)]
fn scrubber_ctrl(
    s: &AppState,
    addr: &str,
    ent: &str,
    comp: &str,
    field: &str,
    val: f32,
    range: Option<(f32, f32)>,
    is_int: bool,
    suffix: &str,
    bar_color: Color,
    to_rad: bool,
    tuning_mode: bool,
) -> El {
    if s.editing_field.as_deref() == Some(addr) {
        let e = ent.to_string();
        let c = comp.to_string();
        let f = field.to_string();
        return text_input(&s.field_edit, theme::mono(11.0, 500.0))
            .key(format!("ed-{addr}"))
            .label(format!("Edit {field}"))
            .single_line()
            .grow(1.0)
            .h(20.0)
            .px(4.0)
            .radius(3.0)
            .fill(theme::WELL)
            .border_sides([1.0; 4], theme::ACCENT)
            .color(theme::TEXT)
            .on_edit(|s: &mut AppState| &mut s.field_edit)
            .on_submit(move |s: &mut AppState, _tx| {
                let txt = s.field_edit.text.trim().to_string();
                let out = if to_rad {
                    txt.parse::<f32>().ok().map(|d| fmt_num(d.to_radians())).unwrap_or(txt)
                } else {
                    txt
                };
                s.apply_field_edit(&e, &c, &f, &out, tuning_mode);
                s.editing_field = None;
            });
    }

    let frac = range.map(|(lo, hi)| if hi > lo { ((val - lo) / (hi - lo)).clamp(0.0, 1.0) } else { 0.0 });
    let speed = match range {
        Some((lo, hi)) => (hi - lo).max(0.01) / 140.0,
        None => if is_int { 0.15 } else { 0.05 },
    };
    let e_d = ent.to_string();
    let c_d = comp.to_string();
    let f_d = field.to_string();
    let a_edit = addr.to_string();
    let val_txt = if to_rad {
        format!("{:.1}{suffix}", val)
    } else {
        format!("{}{suffix}", fmt_num(val))
    };
    let init_txt = fmt_num(val);

    let bar = if let Some(fr) = frac {
        frac_bar(fr, Color { a: 0.24, ..bar_color }, 0.0).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
    } else {
        el()
    };

    el().key(format!("scr-{addr}"))
        .grow(1.0)
        .min_w(44.0)
        .h(20.0)
        .radius(3.0)
        .fill(theme::WELL)
        .border_sides([1.0; 4], theme::BORDER)
        .clip_soft(0.0)
        .cursor(Cursor::ResizeEw)
        .on_drag(move |s: &mut AppState, d: &mut Drag, _tx| match d.phase {
            Phase::Down => d.data = val,
            Phase::Move => {
                let mut next = d.data + d.dx * speed;
                if let Some((lo, hi)) = range { next = next.clamp(lo, hi); }
                if is_int { next = next.round(); }
                let send_v = if to_rad { next.to_radians() } else { next };
                s.preview_field_tuning(&e_d, &c_d, &f_d, &fmt_num(send_v), tuning_mode);
            }
            Phase::Up => {
                if !d.cancelled() && d.dx.abs() > 2.0 {
                    let mut next = d.data + d.dx * speed;
                    if let Some((lo, hi)) = range { next = next.clamp(lo, hi); }
                    if is_int { next = next.round(); }
                    let send_v = if to_rad { next.to_radians() } else { next };
                    s.apply_field_edit(&e_d, &c_d, &f_d, &fmt_num(send_v), tuning_mode);
                }
            }
        })
        .on_press(move |s: &mut AppState| {
            s.editing_field = Some(a_edit.clone());
            s.field_edit.text = init_txt.clone();
        })
        .child(bar)
        .child(
            row()
                .w_full()
                .h_full()
                .px(5.0)
                .items_center()
                .justify_end()
                .child(text(val_txt).font(theme::mono(10.5, 500.0)).color(theme::TEXT)),
        )
}

fn vec_ctrl(
    _s: &AppState,
    addr: &str,
    ent: &str,
    comp: &str,
    field: &str,
    raw: &str,
    count: usize,
    range: Option<(f32, f32)>,
    tuning_mode: bool,
) -> El {
    let vals = parse_numbers(raw, count);
    let axes = [("X", theme::AXIS_X), ("Y", theme::AXIS_Y), ("Z", theme::AXIS_Z), ("W", theme::TEXT_DIM)];
    let mut r = col().grow(1.0).min_w(0.0).gap(2.0);
    for i in 0..count {
        let (lbl, color) = axes[i];
        r = r.child(
            row()
                .w_full()
                .gap(3.0)
                .items_center()
                .child(text(lbl).font(theme::mono(9.5, 700.0)).color(color).w(10.0))
                .child(vec_elem_scrubber(
                    &format!("{addr}-{i}"),
                    ent,
                    comp,
                    field,
                    vals.clone(),
                    i,
                    range,
                    color,
                    tuning_mode,
                )),
        );
    }
    r
}

#[allow(clippy::too_many_arguments)]
fn vec_elem_scrubber(
    key: &str,
    ent: &str,
    comp: &str,
    field: &str,
    vals: Vec<f32>,
    idx: usize,
    range: Option<(f32, f32)>,
    bar_color: Color,
    tuning_mode: bool,
) -> El {
    let v = vals[idx];
    let speed = match range {
        Some((lo, hi)) => (hi - lo).max(0.01) / 140.0,
        None => 0.05,
    };
    let frac = range.map(|(lo, hi)| if hi > lo { ((v - lo) / (hi - lo)).clamp(0.0, 1.0) } else { 0.0 });
    let e_d = ent.to_string();
    let c_d = comp.to_string();
    let f_d = field.to_string();
    let bar = if let Some(fr) = frac {
        frac_bar(fr, Color { a: 0.24, ..bar_color }, 0.0).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
    } else {
        el()
    };
    el().key(format!("vs-{key}"))
        .grow(1.0)
        .min_w(38.0)
        .h(18.0)
        .radius(3.0)
        .fill(theme::WELL)
        .border_sides([1.0; 4], theme::BORDER)
        .clip_soft(0.0)
        .cursor(Cursor::ResizeEw)
        .on_drag(move |s: &mut AppState, d: &mut Drag, _tx| match d.phase {
            Phase::Down => d.data = v,
            Phase::Move => {
                let mut arr = vals.clone();
                let mut next = d.data + d.dx * speed;
                if let Some((lo, hi)) = range { next = next.clamp(lo, hi); }
                arr[idx] = next;
                s.preview_field_tuning(&e_d, &c_d, &f_d, &fmt_vec(&arr), tuning_mode);
            }
            Phase::Up => {
                if !d.cancelled() && d.dx.abs() > 1.0 {
                    let mut arr = vals.clone();
                    let mut next = d.data + d.dx * speed;
                    if let Some((lo, hi)) = range { next = next.clamp(lo, hi); }
                    arr[idx] = next;
                    s.apply_field_edit(&e_d, &c_d, &f_d, &fmt_vec(&arr), tuning_mode);
                }
            }
        })
        .child(bar)
        .child(row().w_full().h_full().px(4.0).items_center().justify_end().child(text(fmt_num(v)).font(theme::mono(10.0, 500.0)).color(theme::TEXT)))
}

fn color_ctrl(
    _s: &AppState,
    addr: &str,
    ent: &str,
    comp: &str,
    field: &str,
    raw: &str,
    count: usize,
    tuning_mode: bool,
) -> El {
    let vals = parse_numbers(raw, count);
    let sw = Color {
        a: if count == 4 { vals[3].clamp(0.0, 1.0) } else { 1.0 },
        ..Color::srgb_u8(
            (vals[0].clamp(0.0, 1.0) * 255.0).round() as u8,
            (vals[1].clamp(0.0, 1.0) * 255.0).round() as u8,
            (vals[2].clamp(0.0, 1.0) * 255.0).round() as u8,
        )
    };
    let mut sliders = col().grow(1.0).min_w(0.0).gap(2.0);
    let ch = [("R", theme::AXIS_X), ("G", theme::AXIS_Y), ("B", theme::AXIS_Z), ("A", theme::TEXT_DIM)];
    for i in 0..count {
        let (lbl, col_c) = ch[i];
        sliders = sliders.child(
            row()
                .w_full()
                .gap(3.0)
                .items_center()
                .child(text(lbl).font(theme::mono(9.5, 600.0)).color(col_c).w(10.0))
                .child(vec_elem_scrubber(
                    &format!("{addr}-c{i}"),
                    ent,
                    comp,
                    field,
                    vals.clone(),
                    i,
                    Some((0.0, 1.0)),
                    col_c,
                    tuning_mode,
                )),
        );
    }
    row()
        .grow(1.0)
        .gap(5.0)
        .items_center()
        .child(el().w(24.0).h(if count == 4 { 40.0 } else { 30.0 }).radius(4.0).fill(sw).border_sides([1.0; 4], theme::BORDER_STRONG))
        .child(sliders)
}

fn entity_picker_ctrl(s: &AppState, addr: &str, ent: &str, comp: &str, field: &str, raw: &str) -> El {
    let open = s.open_entity_picker.as_deref() == Some(addr);
    let addr_k = addr.to_string();
    let display = if raw.is_empty() { "none" } else { raw };
    let mut wrapper = col().grow(1.0).min_w(0.0).gap(2.0);
    wrapper = wrapper.child(
        row()
            .key(format!("ep-{addr}"))
            .w_full()
            .h(20.0)
            .px(5.0)
            .radius(3.0)
            .fill(theme::WELL)
            .border_sides([1.0; 4], if open { theme::ACCENT } else { theme::BORDER })
            .items_center()
            .justify_between()
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut AppState| {
                s.open_entity_picker = if open { None } else { Some(addr_k.clone()) };
            })
            .child(text(display).font(theme::mono(10.5, 500.0)).color(theme::TEXT).truncate())
            .child(rune::canvas(theme::icon_chevron(open, theme::TEXT_DIM)).size(9.0, 9.0)),
    );
    if open {
        let mut menu = col().w_full().padding(2.0).gap(1.0).radius(3.0).fill(theme::SURFACE_ALT).border_sides([1.0; 4], theme::BORDER_STRONG);
        let choices = std::iter::once("none".to_string()).chain(
            s.model.entities.iter().filter(|e| e.name != ent && e.name != "editor-cam").map(|e| e.name.clone()),
        );
        for choice in choices.take(12) {
            let e_n = ent.to_string();
            let c_n = comp.to_string();
            let f_n = field.to_string();
            let val = choice.clone();
            menu = menu.child(
                el().key(format!("epc-{addr}-{choice}"))
                    .w_full()
                    .h(18.0)
                    .px(5.0)
                    .radius(2.0)
                    .fill(if choice == raw { theme::ACCENT_SOFT } else { Color::TRANSPARENT })
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut AppState| {
                        s.apply_field_edit(&e_n, &c_n, &f_n, &val, false);
                        s.open_entity_picker = None;
                    })
                    .child(text(choice).font(theme::mono(10.5, 400.0)).color(theme::TEXT).truncate()),
            );
        }
        wrapper = wrapper.child(menu);
    }
    wrapper
}

fn text_field_ctrl(s: &AppState, addr: &str, ent: &str, comp: &str, field: &str, raw: &str, tuning_mode: bool) -> El {
    if s.editing_field.as_deref() == Some(addr) {
        let e = ent.to_string();
        let c = comp.to_string();
        let f = field.to_string();
        return text_input(&s.field_edit, theme::mono(10.5, 400.0))
            .key(format!("tf-{addr}"))
            .label(format!("Edit {field}"))
            .single_line()
            .grow(1.0)
            .h(20.0)
            .px(4.0)
            .radius(3.0)
            .fill(theme::WELL)
            .border_sides([1.0; 4], theme::ACCENT)
            .color(theme::TEXT)
            .on_edit(|s: &mut AppState| &mut s.field_edit)
            .on_submit(move |s: &mut AppState, _tx| {
                let txt = s.field_edit.text.clone();
                s.apply_field_edit(&e, &c, &f, &txt, tuning_mode);
                s.editing_field = None;
            });
    }
    let a_edit = addr.to_string();
    let init = raw.to_string();
    el().key(format!("tv-{addr}"))
        .grow(1.0)
        .min_w(44.0)
        .h(20.0)
        .px(5.0)
        .radius(3.0)
        .fill(theme::WELL)
        .border_sides([1.0; 4], theme::BORDER)
        .cursor(Cursor::Text)
        .on_press(move |s: &mut AppState| {
            s.editing_field = Some(a_edit.clone());
            s.field_edit.text = init.clone();
        })
        .child(
            row()
                .w_full()
                .h_full()
                .items_center()
                .child(
                    text(if raw.is_empty() { "—" } else { raw })
                        .font(theme::mono(10.5, 400.0))
                        .color(if raw.is_empty() { theme::TEXT_MUTE } else { theme::TEXT })
                        .truncate(),
                ),
        )
}

fn tuning_view(s: &AppState) -> El {
    let img_sz = s.viewport_pixels.size();
    let preview = if img_sz.0 > 0 && img_sz.1 > 0 {
        el().w_full().h(152.0).radius(5.0).fill(theme::WELL).border_sides([1.0; 4], theme::BORDER).clip_soft(0.0).pixels_fit(&s.viewport_pixels, SurfaceFit::Fit)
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
        }))
        .child(btn("pre-noon", "Noon", false, |s: &mut AppState| {
            let cmd = cmd_tuning_set(&s.model.entities, "sky", "hour", "12.5");
            s.send_edit(&cmd);
            let w = cmd_tuning_set(&s.model.entities, "look", "warmth", "0");
            s.send_edit(&w);
        }))
        .child(btn("pre-dusk", "Dusk", false, |s: &mut AppState| {
            let cmd = cmd_tuning_set(&s.model.entities, "sky", "hour", "18.2");
            s.send_edit(&cmd);
            let w = cmd_tuning_set(&s.model.entities, "look", "warmth", "0.45");
            s.send_edit(&w);
        }))
        .child(btn("pre-night", "Night", false, |s: &mut AppState| {
            let cmd = cmd_tuning_set(&s.model.entities, "sky", "hour", "23.0");
            s.send_edit(&cmd);
            let w = cmd_tuning_set(&s.model.entities, "look", "warmth", "-0.35");
            s.send_edit(&w);
        }));

    let mut content = col().w_full().padding(6.0).gap(6.0).child(preview).child(presets);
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
                        .child(text(if ent.is_some() { ent_name } else { "auto-create" }).font(theme::mono(10.0, 400.0)).color(theme::TEXT_MUTE)),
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
        .child(el().key("tuning-scroll").w_full().grow(1.0).min_h(0.0).scroll(rune::ScrollSpec::default()).child(content))
}
