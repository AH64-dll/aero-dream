//! Left dock: virtualized `Things` tree (with hide/lock/copy/paste/prefabs), `Create` palette,
//! `Files` browser (models/images/audio/prefabs), and `Changes` (5-min feed + active claims).

use crate::model::assets::format_bytes;
use crate::model::commands::{
    AssetKind, cmd_add_entity, cmd_copy_entity, cmd_del_entities, cmd_pack_group, cmd_rename_entity,
};
use crate::model::math::Vec3;
use crate::model::tree::{TreeFilter, select_row};
use crate::model::{ChangesFilter, LeftTab};
use crate::theme;
use crate::ui::AppState;
use crate::ui::icons::{icon_eye, icon_lock, icon_paste, icon_prefab};
use crate::ui::palette_view;
use crate::ui::widgets::{badge, btn, icon_btn, tab_btn};
use rune::{Color, Cursor, El, GrowthSpec, SurfaceFit, canvas, col, el, row, text, text_input};
use std::borrow::Cow;

#[derive(Clone, Debug)]
pub struct AssetDrag {
    pub rel_path: String,
    pub kind: AssetKind,
}

pub fn view(s: &AppState) -> El {
    let tab = s.model.left_tab;
    let narrow = s.model.window_w < 1100.0;
    let dock_w = if s.model.window_w < 920.0 {
        204.0
    } else if narrow {
        228.0
    } else {
        252.0
    };

    let ch_lbl = if s.model.changes.is_empty() {
        "Agents".into()
    } else {
        format!("Agents {}", s.model.changes.len().min(99))
    };

    let tabs = row()
        .w_full()
        .h(28.0)
        .items_center()
        .fill(theme::SURFACE_ALT)
        .border_sides([0.0, 0.0, 1.0, 0.0], theme::BORDER)
        .child(tab_btn("lt-things", "Things", tab == LeftTab::Things, |s: &mut AppState| {
            s.model.left_tab = LeftTab::Things;
        }).px(if narrow { 6.0 } else { 8.0 }))
        .child(tab_btn("lt-create", "Create", tab == LeftTab::Create, |s: &mut AppState| {
            s.model.left_tab = LeftTab::Create;
        }).px(if narrow { 6.0 } else { 8.0 }))
        .child(tab_btn("lt-files", "Files", tab == LeftTab::Files, |s: &mut AppState| {
            s.model.left_tab = LeftTab::Files;
        }).px(if narrow { 6.0 } else { 8.0 }))
        .child(tab_btn("lt-changes", ch_lbl, tab == LeftTab::Changes, |s: &mut AppState| {
            s.model.left_tab = LeftTab::Changes;
        }).px(if narrow { 6.0 } else { 8.0 }));

    let body = match tab {
        LeftTab::Things => things_view(s),
        LeftTab::Create => palette_view::view(s),
        LeftTab::Files => files_view(s),
        LeftTab::Changes => changes_view(s),
    };

    col()
        .key("left-dock")
        .w(dock_w)
        .h_full()
        .min_h(0.0)
        .fill(theme::PANEL)
        .border_sides([0.0, 1.0, 0.0, 0.0], theme::BORDER)
        .child(tabs)
        .child(body)
}

fn things_view(s: &AppState) -> El {
    let total = s.model.entities.len();
    let shown = s.tree_cache.len();
    let count_lbl = if shown == total { format!("{total}") } else { format!("{shown}/{total}") };

    let search = row()
        .w_full()
        .h(28.0)
        .px(6.0)
        .gap(4.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], theme::BORDER)
        .child(
            text_input(&s.search_edit, theme::mono(10.5, 400.0))
                .key("things-search")
                .label("Filter entities")
                .single_line()
                .grow(1.0)
                .h(20.0)
                .px(5.0)
                .radius(3.0)
                .fill(theme::WELL)
                .border_sides([1.0; 4], theme::BORDER)
                .color(theme::TEXT)
                .placeholder("Filter (crate*)...", theme::TEXT_MUTE)
                .on_edit(|s: &mut AppState| &mut s.search_edit),
        )
        .child(badge(count_lbl, theme::TEXT_DIM, theme::SURFACE));

    let mut chips = row()
        .w_full()
        .px(5.0)
        .py(3.0)
        .gap(2.0)
        .flex_wrap()
        .border_sides([0.0, 0.0, 1.0, 0.0], theme::BORDER);
    for f in TreeFilter::ALL {
        let active = s.model.tree_filter == f;
        let lbl = if s.model.window_w < 920.0 {
            match f {
                TreeFilter::Models => "Mod",
                TreeFilter::Lights => "Lit",
                TreeFilter::Groups => "Grp",
                _ => f.label(),
            }
        } else {
            f.label()
        };
        chips = chips.child(
            el().key(format!("tf-{}", f.label()))
                .h(16.0)
                .px(if s.model.window_w < 920.0 { 3.5 } else { 4.0 })
                .radius(3.0)
                .fill(if active { theme::ACCENT_SOFT } else { Color::TRANSPARENT })
                .hover_fill(if active { theme::ACCENT_SOFT } else { theme::HOVER })
                .border_sides([1.0; 4], if active { theme::ACCENT_LINE } else { Color::TRANSPARENT })
                .center()
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut AppState| {
                    s.model.tree_filter = f;
                    s.rebuild_tree_cache();
                })
                .child(
                    text(lbl)
                        .font(theme::ui(9.0, if active { 600.0 } else { 500.0 }))
                        .color(if active { theme::ACCENT } else { theme::TEXT_MUTE }),
                ),
        );
    }

    let can_paste = !s.model.clipboard.is_empty();
    let has_sel = !s.model.selection.is_empty();
    let actions = row()
        .w_full()
        .h(28.0)
        .px(5.0)
        .gap(2.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], theme::BORDER)
        .child(icon_btn("act-add", theme::icon_plus(theme::TEXT), "Add box entity", false, |s: &mut AppState| {
            let pos = s.placement_point_ahead();
            let cmd = cmd_add_entity("box", pos, Some("box"));
            s.send_edit(&cmd);
        }))
        .child(icon_btn("act-copy", theme::icon_copy(if has_sel { theme::TEXT } else { theme::TEXT_MUTE }), "Copy (Ctrl+C)", false, |s: &mut AppState| {
            s.copy_selected();
        }))
        .child(icon_btn("act-paste", icon_paste(if can_paste { theme::TEXT } else { theme::TEXT_MUTE }), "Paste (Ctrl+V)", false, |s: &mut AppState| {
            s.paste_clipboard();
        }))
        .child(icon_btn("act-dup", icon_prefab(if has_sel { theme::ACCENT } else { theme::TEXT_MUTE }), "Pack selection to prefab (.aero)", false, |s: &mut AppState| {
            s.toggle_pack_bar();
        }))
        .child(icon_btn("act-del", theme::icon_trash(if has_sel { theme::ERR } else { theme::TEXT_MUTE }), "Delete (Del)", false, |s: &mut AppState| {
            s.delete_selected();
        }))
        .child(icon_btn("act-refresh", theme::icon_refresh(theme::TEXT_DIM), "Refresh entities", false, |s: &mut AppState| {
            s.refresh_all();
        }))
        .child(el().grow(1.0))
        .child(btn("act-ren", "Ren", s.renaming.is_some(), |s: &mut AppState| {
            if let Some(first) = s.model.selection.first().cloned() {
                s.renaming = Some(first.clone());
                s.rename_edit.text = first;
            }
        }));

    let pack_bar = if s.show_pack_bar {
        row()
            .w_full()
            .h(26.0)
            .px(6.0)
            .gap(4.0)
            .items_center()
            .fill(theme::SURFACE_ALT)
            .border_sides([0.0, 0.0, 1.0, 0.0], theme::BORDER_STRONG)
            .child(
                text_input(&s.pack_edit, theme::mono(10.0, 400.0))
                    .key("pack-file")
                    .label("Prefab file name")
                    .single_line()
                    .grow(1.0)
                    .h(18.0)
                    .px(4.0)
                    .radius(3.0)
                    .fill(theme::WELL)
                    .border_sides([1.0; 4], theme::ACCENT)
                    .color(theme::TEXT)
                    .placeholder("group.aero", theme::TEXT_MUTE)
                    .on_edit(|s: &mut AppState| &mut s.pack_edit)
                    .on_submit(|s: &mut AppState, _tx| s.commit_pack_group()),
            )
            .child(btn("pack-ok", "Pack", true, |s: &mut AppState| s.commit_pack_group()))
    } else {
        el()
    };

    let list_area = if shown == 0 {
        el().padding(12.0)
            .grow(1.0)
            .child(
                text(if total == 0 { "No entities yet." } else { "No match." })
                    .font(theme::ui(11.0, 400.0))
                    .color(theme::TEXT_MUTE),
            )
    } else {
        col()
            .key("things-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(rune::ScrollSpec::default())
            .child(
                col()
                    .key("things-vrows")
                    .w_full()
                    .growth(GrowthSpec::default())
                    .virtual_rows(
                        shown,
                        22.0,
                        |s: &AppState, i| {
                            s.tree_cache
                                .get(i)
                                .map(|r| Cow::Borrowed(r.name.as_str()))
                                .unwrap_or(Cow::Borrowed(""))
                        },
                        build_tree_row,
                    )
                    .virtual_rows_version(s.tree_cache_ver),
            )
    };

    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(search)
        .child(chips)
        .child(actions)
        .child(pack_bar)
        .child(list_area)
}

fn build_tree_row(s: &AppState, idx: usize) -> El {
    let Some(r) = s.tree_cache.get(idx) else { return el().h(22.0) };
    let selected = s.model.selection.contains(&r.name);
    let hidden = s.model.is_hidden(&r.name);
    let locked = s.model.is_locked(&r.name);
    let bg = if selected { theme::ACCENT_SOFT } else { Color::TRANSPARENT };
    let fg = if selected {
        theme::TEXT
    } else if hidden {
        theme::TEXT_MUTE
    } else if r.matched {
        theme::TEXT_DIM
    } else {
        theme::TEXT_MUTE
    };
    let is_renaming = s.renaming.as_deref() == Some(r.name.as_str());
    let name_toggle = r.name.clone();
    let name_click = r.name.clone();
    let name_shift = r.name.clone();
    let name_ctrl = r.name.clone();
    let name_sub = r.name.clone();
    let name_eye = r.name.clone();
    let name_lock = r.name.clone();
    let indent = (r.depth.min(6) as f32) * 11.0;

    let mut guides = row().h_full().items_center();
    for _ in 0..r.depth.min(6) {
        guides = guides.child(
            el().w(11.0).h_full().center().child(el().w(1.0).h_full().fill(theme::hexa(0x364054, 0.4))),
        );
    }

    let chev = if r.has_children {
        el().size(14.0, 14.0)
            .center()
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut AppState| {
                if !s.model.collapsed.remove(&name_toggle) {
                    s.model.collapsed.insert(name_toggle.clone());
                }
                s.rebuild_tree_cache();
            })
            .child(canvas(theme::icon_chevron(r.expanded, theme::TEXT_DIM)).size(9.0, 9.0))
    } else if r.group_file.is_some() {
        el().size(14.0, 14.0).center().child(canvas(icon_prefab(theme::WARN)).size(9.5, 9.5))
    } else {
        el().size(12.0, 14.0)
    };

    let mut tags = row().gap(2.0).items_center();
    for (comp, letter, col_c) in [
        ("group", "G", theme::WARN),
        ("model", "M", theme::ACCENT),
        ("light", "L", theme::WARN),
        ("camera", "C", theme::OK),
        ("terrain", "T", theme::OK),
        ("body", "B", theme::AXIS_X),
        ("sky", "S", theme::AXIS_Z),
    ] {
        if r.components.iter().any(|c| c == comp) {
            tags = tags.child(
                el().size(12.0, 12.0)
                    .radius(2.0)
                    .fill(theme::SURFACE)
                    .center()
                    .child(text(letter).font(theme::mono(8.0, 600.0)).color(col_c)),
            );
            if tags_len_limit(&r.components) >= 3 { break; }
        }
    }

    let label_el = if is_renaming {
        text_input(&s.rename_edit, theme::ui(11.0, 500.0))
            .key("rename-input")
            .label("Rename entity")
            .single_line()
            .grow(1.0)
            .h(18.0)
            .px(3.0)
            .fill(theme::WELL)
            .border_sides([1.0; 4], theme::ACCENT)
            .color(theme::TEXT)
            .on_edit(|s: &mut AppState| &mut s.rename_edit)
            .on_submit(move |s: &mut AppState, _tx| {
                let target = s.rename_edit.text.trim().to_string();
                if !target.is_empty() && target != name_sub {
                    s.send_edit(&cmd_rename_entity(&name_sub, &target));
                    s.model.selection = vec![target];
                }
                s.renaming = None;
            })
    } else {
        text(&r.name)
            .font(theme::ui(11.0, if selected { 600.0 } else { 400.0 }))
            .color(fg)
            .truncate()
            .grow(1.0)
    };

    let eye_btn = el()
        .size(16.0, 16.0)
        .radius(2.0)
        .hover_fill(theme::HOVER)
        .center()
        .cursor(Cursor::Pointer)
        .label(if hidden { "Show entity" } else { "Hide entity" })
        .on_press(move |s: &mut AppState| s.toggle_entity_hidden(&name_eye))
        .child(
            canvas(icon_eye(!hidden, if hidden { theme::WARN } else { theme::TEXT_MUTE }))
                .size(10.0, 10.0),
        );

    let lock_btn = el()
        .size(16.0, 16.0)
        .radius(2.0)
        .hover_fill(theme::HOVER)
        .center()
        .cursor(Cursor::Pointer)
        .label(if locked { "Unlock entity" } else { "Lock entity" })
        .on_press(move |s: &mut AppState| s.toggle_entity_locked(&name_lock))
        .child(
            canvas(icon_lock(locked, if locked { theme::ACCENT } else { theme::TEXT_MUTE }))
                .size(9.5, 9.5),
        );

    let _ = indent;
    row()
        .key(format!("ent-{}", r.name))
        .w_full()
        .h(22.0)
        .pl(3.0)
        .pr(4.0)
        .gap(3.0)
        .items_center()
        .fill(bg)
        .hover_fill(if selected { theme::ACCENT_SOFT } else { theme::HOVER })
        .border_sides([0.0, 0.0, 0.0, if selected { 2.0 } else { 0.0 }], theme::ACCENT)
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut AppState| {
            select_row(&mut s.model.selection, &mut s.model.select_anchor, &s.tree_cache, &name_click, false, false);
            s.refresh_material_ball();
        })
        .on_press_with(rune::Mods::CMD, move |s: &mut AppState| {
            select_row(&mut s.model.selection, &mut s.model.select_anchor, &s.tree_cache, &name_ctrl, true, false);
            s.refresh_material_ball();
        })
        .on_press_with(rune::Mods::SHIFT, move |s: &mut AppState| {
            select_row(&mut s.model.selection, &mut s.model.select_anchor, &s.tree_cache, &name_shift, false, true);
            s.refresh_material_ball();
        })
        .child(guides)
        .child(chev)
        .child(label_el)
        .child(tags)
        .child(if selected || hidden { eye_btn } else { el().size(16.0, 16.0) })
        .child(if selected || locked { lock_btn } else { el().size(16.0, 16.0) })
}

fn tags_len_limit(comps: &[String]) -> usize {
    comps
        .iter()
        .filter(|c| matches!(c.as_str(), "group" | "model" | "light" | "camera" | "terrain" | "body" | "sky"))
        .count()
}

fn files_view(s: &AppState) -> El {
    let q = s.model.asset_filter.trim().to_ascii_lowercase();
    let header = row()
        .w_full()
        .h(28.0)
        .px(6.0)
        .gap(4.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], theme::BORDER)
        .child(
            text_input(&s.asset_edit, theme::mono(10.5, 400.0))
                .key("files-filter")
                .label("Filter assets")
                .single_line()
                .grow(1.0)
                .h(20.0)
                .px(5.0)
                .radius(3.0)
                .fill(theme::WELL)
                .border_sides([1.0; 4], theme::BORDER)
                .color(theme::TEXT)
                .placeholder("Filter assets...", theme::TEXT_MUTE)
                .on_edit(|s: &mut AppState| &mut s.asset_edit),
        )
        .child(icon_btn("files-ref", theme::icon_refresh(theme::TEXT_DIM), "Rescan folder", false, |s: &mut AppState| {
            s.rescan_assets();
        }));

    let mut list = col().w_full().padding(6.0).gap(5.0);
    let shown: Vec<_> = s
        .model
        .assets
        .iter()
        .filter(|a| q.is_empty() || a.rel_path.to_ascii_lowercase().contains(&q))
        .collect();
    if shown.is_empty() {
        list = list.child(
            el().padding(8.0).child(
                text("Drop .glb, .png, .wav, .aero files onto the window to import and place them.")
                    .font(theme::ui(11.0, 400.0))
                    .color(theme::TEXT_MUTE)
                    .wrap(),
            ),
        );
    }
    for a in shown {
        let thumb = if let Some(px) = s.thumbs.get(&a.rel_path) {
            el().size(36.0, 36.0).radius(4.0).fill(theme::WELL).clip_soft(0.0).pixels_fit(px, SurfaceFit::Fill)
        } else {
            let sh = match a.kind {
                AssetKind::Model => theme::icon_cube(theme::ACCENT),
                AssetKind::Prefab => icon_prefab(theme::WARN),
                AssetKind::Audio => theme::icon_audio(theme::OK),
                AssetKind::Image => theme::icon_scale(theme::WARN),
                _ => theme::icon_cube(theme::TEXT_DIM),
            };
            el().size(36.0, 36.0)
                .radius(4.0)
                .fill(theme::WELL)
                .border_sides([1.0; 4], theme::BORDER)
                .center()
                .child(canvas(sh).size(16.0, 16.0))
        };
        let kind_label = match a.kind {
            AssetKind::Model => "MOD",
            AssetKind::Prefab => "GRP",
            AssetKind::Image => "IMG",
            AssetKind::Audio => "SFX",
            AssetKind::Font => "FNT",
            AssetKind::Other => "FILE",
        };
        let drag_item = AssetDrag { rel_path: a.rel_path.clone(), kind: a.kind };
        let rel_click = a.rel_path.clone();
        let kind_click = a.kind;
        list = list.child(
            row()
                .key(format!("asset-{}", a.rel_path))
                .w_full()
                .padding(5.0)
                .gap(7.0)
                .items_center()
                .radius(5.0)
                .fill(theme::SURFACE)
                .hover_fill(theme::HOVER)
                .border_sides([1.0; 4], theme::BORDER)
                .hover_border(theme::BORDER_STRONG)
                .cursor(Cursor::Pointer)
                .drag_payload(drag_item)
                .drag_preview_label(a.name.clone())
                .on_press(move |s: &mut AppState| {
                    let pos = s.placement_point_ahead();
                    s.place_asset_at(&rel_click, kind_click, pos);
                })
                .child(thumb)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(text(&a.name).font(theme::ui(11.0, 500.0)).color(theme::TEXT).truncate())
                        .child(
                            row()
                                .gap(5.0)
                                .items_center()
                                .child(badge(kind_label, if a.kind == AssetKind::Prefab { theme::WARN } else { theme::TEXT_DIM }, theme::SURFACE_ALT))
                                .child(text(format_bytes(a.bytes)).font(theme::mono(9.5, 400.0)).color(theme::TEXT_MUTE)),
                        ),
                ),
        );
    }

    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(header)
        .child(
            el().px(8.0).py(4.0).border_sides([0.0, 0.0, 1.0, 0.0], theme::BORDER).child(
                text("Drag into view or drop files onto window").font(theme::ui(10.0, 400.0)).color(theme::TEXT_MUTE).truncate(),
            ),
        )
        .child(el().key("files-scroll").w_full().grow(1.0).min_h(0.0).scroll(rune::ScrollSpec::default()).child(list))
}

fn changes_view(s: &AppState) -> El {
    let sel_first = s.model.selection.first().cloned();
    let mut claims_card = col()
        .w_full()
        .padding(6.0)
        .gap(4.0)
        .fill(theme::SURFACE_ALT)
        .border_sides([0.0, 0.0, 1.0, 0.0], theme::BORDER)
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .child(text("CLAIMS").font(theme::ui(9.5, 700.0)).color(theme::TEXT_DIM))
                .child(
                    row()
                        .gap(3.0)
                        .child(btn("cl-add", "Claim sel", sel_first.is_some(), |s: &mut AppState| {
                            if let Some(name) = s.model.selection.first().cloned() {
                                s.send_raw(&format!("claim {name}"), true);
                                s.model.note_claim("editor", &name);
                            }
                        }))
                        .child(btn("cl-clr", "Free", !s.model.claims.is_empty(), |s: &mut AppState| {
                            s.send_raw("unclaim", true);
                            s.model.clear_claim("editor", "");
                        })),
                ),
        );
    if s.model.claims.is_empty() {
        claims_card = claims_card.child(
            text("No active claims.")
                .font(theme::ui(9.5, 400.0))
                .color(theme::TEXT_MUTE),
        );
    } else {
        for c in &s.model.claims {
            let is_me = c.who == "editor";
            let pat = c.pattern.clone();
            claims_card = claims_card.child(
                row()
                    .w_full()
                    .gap(4.0)
                    .items_center()
                    .justify_between()
                    .child(
                        row()
                            .gap(4.0)
                            .items_center()
                            .min_w(0.0)
                            .child(badge(&c.who, if is_me { theme::ACCENT } else { theme::WARN }, if is_me { theme::ACCENT_SOFT } else { theme::WARN_SOFT }))
                            .child(text(&c.pattern).font(theme::mono(10.0, 500.0)).color(theme::TEXT).truncate()),
                    )
                    .child(
                        el().cursor(Cursor::Pointer)
                            .on_press(move |s: &mut AppState| {
                                if s.model.entities.iter().any(|e| e.name == pat) {
                                    s.model.selection = vec![pat.clone()];
                                    s.refresh_material_ball();
                                }
                            })
                            .child(text("sel").font(theme::mono(9.0, 500.0)).color(theme::ACCENT)),
                    ),
            );
        }
    }

    let filter = s.model.changes_filter;
    let filters = row()
        .w_full()
        .h(24.0)
        .px(6.0)
        .gap(3.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], theme::BORDER)
        .child(text("Last 5m").font(theme::ui(9.5, 600.0)).color(theme::TEXT_MUTE))
        .child(el().grow(1.0))
        .child(btn("cf-all", "All", filter == ChangesFilter::All, |s: &mut AppState| s.model.changes_filter = ChangesFilter::All))
        .child(btn("cf-ed", "Me", filter == ChangesFilter::Editor, |s: &mut AppState| s.model.changes_filter = ChangesFilter::Editor))
        .child(btn("cf-ot", "Other", filter == ChangesFilter::Others, |s: &mut AppState| s.model.changes_filter = ChangesFilter::Others));

    let shown: Vec<_> = s
        .model
        .changes
        .iter()
        .filter(|c| match filter {
            ChangesFilter::All => true,
            ChangesFilter::Editor => c.author == "editor",
            ChangesFilter::Others => c.author != "editor",
        })
        .take(60)
        .collect();

    let mut list = col().w_full().padding(6.0).gap(4.0);
    if shown.is_empty() {
        list = list.child(
            el().padding(8.0).child(
                text("No edits recorded in the last 5 minutes.").font(theme::ui(11.0, 400.0)).color(theme::TEXT_MUTE).wrap(),
            ),
        );
    }
    for c in shown {
        let age = (s.model.now_secs - c.time_secs).max(0.0).round() as u64;
        let age_txt = if age < 60 { format!("{age}s") } else { format!("{}m {}s", age / 60, age % 60) };
        let is_editor = c.author == "editor";
        let badge_col = if is_editor { theme::ACCENT } else { theme::WARN };
        let badge_bg = if is_editor { theme::ACCENT_SOFT } else { theme::WARN_SOFT };
        let cid = c.id;
        let ent_name = c.entity.clone();
        let undo_btn = if c.from_editor_undo || c.revert_cmd.is_some() {
            btn(format!("ch-u-{cid}"), "Undo", false, move |s: &mut AppState| {
                s.undo_change(cid);
            })
        } else {
            el()
        };
        list = list.child(
            col()
                .key(format!("ch-{cid}"))
                .w_full()
                .padding(6.0)
                .gap(3.0)
                .radius(4.0)
                .fill(theme::SURFACE)
                .border_sides([1.0; 4], theme::BORDER)
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            row()
                                .gap(4.0)
                                .items_center()
                                .child(badge(&c.author, badge_col, badge_bg))
                                .child(text(age_txt).font(theme::mono(9.5, 400.0)).color(theme::TEXT_MUTE)),
                        )
                        .child(undo_btn),
                )
                .child(text(&c.summary).font(theme::mono(10.0, 400.0)).color(theme::TEXT_DIM).wrap())
                .child(if !ent_name.is_empty() {
                    let e_click = ent_name.clone();
                    el().cursor(Cursor::Pointer)
                        .on_press(move |s: &mut AppState| {
                            if s.model.entities.iter().any(|e| e.name == e_click) {
                                s.model.selection = vec![e_click.clone()];
                                s.refresh_material_ball();
                            }
                        })
                        .child(text(format!("-> {ent_name}")).font(theme::mono(9.5, 500.0)).color(theme::ACCENT))
                } else {
                    el()
                }),
        );
    }
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(claims_card)
        .child(filters)
        .child(el().key("changes-scroll").w_full().grow(1.0).min_h(0.0).scroll(rune::ScrollSpec::default()).child(list))
}

#[allow(dead_code)]
fn _unused(_: Vec3, _: fn(&str, Vec3) -> String) {
    let _ = cmd_copy_entity;
    let _ = cmd_del_entities;
    let _ = cmd_pack_group;
}
