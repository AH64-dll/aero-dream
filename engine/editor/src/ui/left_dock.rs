//! Left dock: `Things` hierarchy tree, `Files` asset browser (draggable), and `Changes` feed.

use crate::model::LeftTab;
use crate::model::assets::format_bytes;
use crate::model::commands::{AssetKind, cmd_add_entity, cmd_copy_entity, cmd_del_entities, cmd_rename_entity};
use crate::model::math::Vec3;
use crate::model::tree::select_row;
use crate::theme;
use crate::ui::AppState;
use crate::ui::widgets::{badge, btn, icon_btn, tab_btn};
use rune::{Cursor, El, SurfaceFit, canvas, col, el, row, text, text_input};

#[derive(Clone, Debug)]
pub struct AssetDrag {
    pub rel_path: String,
    pub kind: AssetKind,
}

pub fn view(s: &AppState) -> El {
    let tab = s.model.left_tab;
    let tabs = row()
        .w_full()
        .h(28.0)
        .items_center()
        .fill(theme::SURFACE_ALT)
        .border_sides([0.0, 0.0, 1.0, 0.0], theme::BORDER)
        .child(tab_btn("lt-things", "Things", tab == LeftTab::Things, |s: &mut AppState| {
            s.model.left_tab = LeftTab::Things;
        }))
        .child(tab_btn("lt-files", "Files", tab == LeftTab::Files, |s: &mut AppState| {
            s.model.left_tab = LeftTab::Files;
        }))
        .child(tab_btn(
            "lt-changes",
            if s.model.changes.is_empty() {
                "Changes".into()
            } else {
                format!("Changes {}", s.model.changes.len())
            },
            tab == LeftTab::Changes,
            |s: &mut AppState| {
                s.model.left_tab = LeftTab::Changes;
            },
        ));

    let body = match tab {
        LeftTab::Things => things_view(s),
        LeftTab::Files => files_view(s),
        LeftTab::Changes => changes_view(s),
    };

    col()
        .key("left-dock")
        .w(232.0)
        .h_full()
        .min_h(0.0)
        .fill(theme::PANEL)
        .border_sides([0.0, 1.0, 0.0, 0.0], theme::BORDER)
        .child(tabs)
        .child(body)
}

fn things_view(s: &AppState) -> El {
    let rows = s.model.tree_rows();
    let total = s.model.entities.len();
    let search = row()
        .w_full()
        .h(28.0)
        .px(6.0)
        .gap(4.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], theme::BORDER)
        .child(
            text_input(&s.search_edit, theme::mono(11.0, 400.0))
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
        .child(badge(format!("{total}"), theme::TEXT_DIM, theme::SURFACE));

    let actions = row()
        .w_full()
        .h(28.0)
        .px(6.0)
        .gap(3.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], theme::BORDER)
        .child(icon_btn("act-add", theme::icon_plus(theme::TEXT), "Add box entity", false, |s: &mut AppState| {
            let cmd = cmd_add_entity("box", Vec3::new(0.0, 0.5, 0.0), Some("box"));
            s.send_edit(&cmd);
        }))
        .child(icon_btn("act-copy", theme::icon_copy(theme::TEXT), "Copy selected (Ctrl+D)", false, |s: &mut AppState| {
            if let Some(name) = s.model.selection.first().cloned() {
                let cmd = cmd_copy_entity(&name, Vec3::new(1.5, 0.0, 0.0));
                s.send_edit(&cmd);
            }
        }))
        .child(icon_btn("act-del", theme::icon_trash(theme::ERR), "Delete selected (Del)", false, |s: &mut AppState| {
            if !s.model.selection.is_empty() {
                let cmd = cmd_del_entities(&s.model.selection);
                s.send_edit(&cmd);
                s.model.selection.clear();
            }
        }))
        .child(icon_btn("act-refresh", theme::icon_refresh(theme::TEXT_DIM), "Refresh entities", false, |s: &mut AppState| {
            s.refresh_all();
        }))
        .child(el().grow(1.0))
        .child(btn("act-ren", "Rename", s.renaming.is_some(), |s: &mut AppState| {
            if let Some(first) = s.model.selection.first().cloned() {
                s.renaming = Some(first.clone());
                s.rename_edit.text = first;
            }
        }));

    let mut list = col().w_full().py(2.0);
    if rows.is_empty() {
        list = list.child(
            el().padding(12.0).child(
                text(if total == 0 { "No entities yet." } else { "No match." })
                    .font(theme::ui(11.5, 400.0))
                    .color(theme::TEXT_MUTE),
            ),
        );
    }
    for r in rows {
        let selected = s.model.selection.contains(&r.name);
        let bg = if selected { theme::ACCENT_SOFT } else { rune::Color::TRANSPARENT };
        let fg = if selected {
            theme::TEXT
        } else if r.matched {
            theme::TEXT_DIM
        } else {
            theme::TEXT_MUTE
        };
        let is_renaming = s.renaming.as_deref() == Some(r.name.as_str());
        let name_for_toggle = r.name.clone();
        let name_for_click = r.name.clone();
        let name_for_shift = r.name.clone();
        let name_for_ctrl = r.name.clone();
        let name_for_sub = r.name.clone();
        let indent = r.depth as f32 * 12.0;

        let chev = if r.has_children {
            el().size(14.0, 14.0)
                .center()
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut AppState| {
                    if !s.model.collapsed.remove(&name_for_toggle) {
                        s.model.collapsed.insert(name_for_toggle.clone());
                    }
                })
                .child(canvas(theme::icon_chevron(r.expanded, theme::TEXT_DIM)).size(10.0, 10.0))
        } else {
            el().size(14.0, 14.0)
        };

        let mut tags = row().gap(2.0).items_center();
        for (comp, letter, col_c) in [
            ("model", "M", theme::ACCENT),
            ("light", "L", theme::WARN),
            ("camera", "C", theme::OK),
            ("body", "B", theme::AXIS_X),
            ("sky", "S", theme::AXIS_Z),
        ] {
            if r.components.iter().any(|c| c == comp) {
                tags = tags.child(
                    el().size(13.0, 13.0)
                        .radius(2.0)
                        .fill(theme::SURFACE)
                        .center()
                        .child(text(letter).font(theme::mono(9.0, 600.0)).color(col_c)),
                );
            }
        }

        let label_el = if is_renaming {
            text_input(&s.rename_edit, theme::ui(11.5, 500.0))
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
                    if !target.is_empty() && target != name_for_sub {
                        s.send_edit(&cmd_rename_entity(&name_for_sub, &target));
                        s.model.selection = vec![target];
                    }
                    s.renaming = None;
                })
        } else {
            text(&r.name)
                .font(theme::ui(11.5, if selected { 600.0 } else { 400.0 }))
                .color(fg)
                .truncate()
                .grow(1.0)
        };

        let row_el = row()
            .key(format!("ent-{}", r.name))
            .w_full()
            .h(22.0)
            .pl(4.0 + indent)
            .pr(6.0)
            .gap(4.0)
            .items_center()
            .fill(bg)
            .hover_fill(if selected { theme::ACCENT_SOFT } else { theme::HOVER })
            .border_sides([0.0, 0.0, 0.0, if selected { 2.0 } else { 0.0 }], theme::ACCENT)
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut AppState| {
                let rows = s.model.tree_rows();
                select_row(&mut s.model.selection, &mut s.model.select_anchor, &rows, &name_for_click, false, false);
            })
            .on_press_with(rune::Mods::CMD, move |s: &mut AppState| {
                let rows = s.model.tree_rows();
                select_row(&mut s.model.selection, &mut s.model.select_anchor, &rows, &name_for_ctrl, true, false);
            })
            .on_press_with(rune::Mods::SHIFT, move |s: &mut AppState| {
                let rows = s.model.tree_rows();
                select_row(&mut s.model.selection, &mut s.model.select_anchor, &rows, &name_for_shift, false, true);
            })
            .child(chev)
            .child(label_el)
            .child(tags);
        list = list.child(row_el);
    }

    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(search)
        .child(actions)
        .child(el().key("things-scroll").w_full().grow(1.0).min_h(0.0).scroll(rune::ScrollSpec::default()).child(list))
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
            text_input(&s.asset_edit, theme::mono(11.0, 400.0))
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
                text("Drop .glb, .png, .wav assets into the game folder.")
                    .font(theme::ui(11.0, 400.0))
                    .color(theme::TEXT_MUTE)
                    .wrap(),
            ),
        );
    }
    for a in shown {
        let thumb = if let Some(px) = s.thumbs.get(&a.rel_path) {
            el().size(38.0, 38.0).radius(4.0).fill(theme::WELL).clip_soft(0.0).pixels_fit(px, SurfaceFit::Fill)
        } else {
            let sh = match a.kind {
                AssetKind::Model => theme::icon_cube(theme::ACCENT),
                AssetKind::Audio => theme::icon_audio(theme::OK),
                AssetKind::Image => theme::icon_scale(theme::WARN),
                _ => theme::icon_cube(theme::TEXT_DIM),
            };
            el().size(38.0, 38.0)
                .radius(4.0)
                .fill(theme::WELL)
                .border_sides([1.0; 4], theme::BORDER)
                .center()
                .child(canvas(sh).size(18.0, 18.0))
        };
        let kind_label = match a.kind {
            AssetKind::Model => "GLB",
            AssetKind::Image => "IMG",
            AssetKind::Audio => "SFX",
            AssetKind::Font => "FNT",
            AssetKind::Other => "FILE",
        };
        let drag_item = AssetDrag { rel_path: a.rel_path.clone(), kind: a.kind };
        let rel_click = a.rel_path.clone();
        let kind_click = a.kind;
        let card = row()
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
                s.place_asset_at(&rel_click, kind_click, Vec3::new(0.0, 0.5, 0.0));
            })
            .child(thumb)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(text(&a.name).font(theme::ui(11.5, 500.0)).color(theme::TEXT).truncate())
                    .child(
                        row()
                            .gap(5.0)
                            .items_center()
                            .child(badge(kind_label, theme::TEXT_DIM, theme::SURFACE_ALT))
                            .child(text(format_bytes(a.bytes)).font(theme::mono(10.0, 400.0)).color(theme::TEXT_MUTE)),
                    ),
            );
        list = list.child(card);
    }

    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(header)
        .child(
            el().px(8.0).py(4.0).border_sides([0.0, 0.0, 1.0, 0.0], theme::BORDER).child(
                text("Drag into view (or click) to place").font(theme::ui(10.5, 400.0)).color(theme::TEXT_MUTE),
            ),
        )
        .child(el().key("files-scroll").w_full().grow(1.0).min_h(0.0).scroll(rune::ScrollSpec::default()).child(list))
}

fn changes_view(s: &AppState) -> El {
    let mut list = col().w_full().padding(6.0).gap(4.0);
    if s.model.changes.is_empty() {
        list = list.child(
            el().padding(8.0).child(
                text("No edits in the last 60 seconds.").font(theme::ui(11.0, 400.0)).color(theme::TEXT_MUTE),
            ),
        );
    }
    for c in s.model.changes.iter().take(40) {
        let age = (s.model.now_secs - c.time_secs).max(0.0).round() as u64;
        let is_editor = c.author == "editor";
        let badge_col = if is_editor { theme::ACCENT } else { theme::WARN };
        let badge_bg = if is_editor { theme::ACCENT_SOFT } else { theme::WARN_SOFT };
        let cid = c.id;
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
                                .child(text(format!("{age}s ago")).font(theme::mono(10.0, 400.0)).color(theme::TEXT_MUTE)),
                        )
                        .child(undo_btn),
                )
                .child(text(&c.summary).font(theme::mono(10.5, 400.0)).color(theme::TEXT_DIM).wrap())
                .child(text(format!("entity: {}", c.entity)).font(theme::mono(9.5, 400.0)).color(theme::TEXT_MUTE)),
        );
    }
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(
            row()
                .w_full()
                .h(24.0)
                .px(8.0)
                .items_center()
                .justify_between()
                .border_sides([0.0, 0.0, 1.0, 0.0], theme::BORDER)
                .child(text("Last 60s").font(theme::ui(10.5, 600.0)).color(theme::TEXT_DIM))
                .child(text("via changes").font(theme::mono(9.5, 400.0)).color(theme::TEXT_MUTE)),
        )
        .child(el().key("changes-scroll").w_full().grow(1.0).min_h(0.0).scroll(rune::ScrollSpec::default()).child(list))
}
