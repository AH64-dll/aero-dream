//! Top bar: game connection, Play (`F5`), time & transport, undo/redo, Sky toggle, snap, and camera.

use crate::model::ConnState;
use crate::theme;
use crate::ui::AppState;
use crate::ui::icons::{icon_mountain, icon_sun};
use crate::ui::widgets::{badge, btn, icon_btn, v_divider};
use rune::{El, el, row, text};

pub fn view(s: &AppState) -> El {
    let m = &s.model;
    let narrow = m.window_w < 1100.0;
    let very_narrow = m.window_w < 920.0;

    let (dot_col, status_txt) = match m.conn {
        ConnState::Connected => (theme::OK, format!("{} ms", m.latency_ms.round() as u32)),
        ConnState::Starting => (theme::WARN, "start".into()),
        ConnState::Connecting => (theme::WARN, "conn".into()),
        ConnState::Reconnecting => (theme::ERR, "retry".into()),
        ConnState::Offline => (theme::TEXT_MUTE, "off".into()),
    };
    let folder_name = if m.folder.is_empty() {
        "no folder"
    } else {
        m.folder.trim_end_matches('/').rsplit('/').next().unwrap_or(&m.folder)
    };
    let logo = rune::canvas(
        rune::Shape::new()
            .fill_path(
                &rune::Path::new()
                    .move_to([1.5, 13.0])
                    .line_to([8.0, 2.0])
                    .line_to([14.5, 13.0])
                    .line_to([10.5, 13.0])
                    .line_to([8.0, 8.2])
                    .line_to([5.5, 13.0])
                    .close(),
                theme::ACCENT,
            )
            .view_box(16.0, 16.0),
    )
    .size(13.0, 13.0);

    let mut left = row()
        .items_center()
        .gap(5.0)
        .min_w(0.0)
        .child(
            row()
                .items_center()
                .gap(4.0)
                .child(logo)
                .child(if very_narrow {
                    el()
                } else {
                    text("AERO").font(theme::ui(11.5, 700.0)).color(theme::TEXT)
                }),
        )
        .child(
            el().px(6.0)
                .h(22.0)
                .max_w(if very_narrow { 78.0 } else { 140.0 })
                .radius(4.0)
                .fill(theme::WELL)
                .border_sides([1.0; 4], theme::BORDER)
                .center()
                .child(text(folder_name).font(theme::mono(10.0, 500.0)).color(theme::TEXT_DIM).truncate()),
        )
        .child(
            row()
                .key("tb-conn")
                .items_center()
                .gap(4.0)
                .px(5.0)
                .h(22.0)
                .radius(4.0)
                .fill(theme::SURFACE_ALT)
                .hover_fill(theme::HOVER)
                .border_sides([1.0; 4], theme::BORDER)
                .hover_border(theme::BORDER_STRONG)
                .focus_ring(1.5, 1.0, theme::FOCUS_RING)
                .cursor(rune::Cursor::Pointer)
                .focusable(true)
                .label("Toggle live link connection")
                .on_press(|s: &mut AppState| s.toggle_connect())
                .child(el().size(6.0, 6.0).radius(3.0).fill(dot_col))
                .child(if very_narrow {
                    el()
                } else {
                    text(status_txt).font(theme::mono(9.5, 500.0)).color(dot_col)
                }),
        );
    if !very_narrow {
        left = left.child(btn(
            "tb-start",
            if m.conn == ConnState::Connected { "Restart" } else { "Start" },
            false,
            |s: &mut AppState| s.restart_game(),
        ));
    }

    let is_paused = m.pace_label == "step";
    let is_slow = m.pace_label == "slow" || m.pace_label == "0.25";
    let is_real = m.pace_label == "real" || m.pace_label == "1";

    let play_btn = el()
        .key("tb-play")
        .h(24.0)
        .px(if narrow { 7.0 } else { 10.0 })
        .radius(4.0)
        .fill(if m.play_mode { theme::ERR_SOFT } else { theme::ACCENT_SOFT })
        .hover_fill(if m.play_mode { theme::ERR_SOFT } else { theme::hexa(0x233A5C, 1.0) })
        .border_sides([1.0; 4], if m.play_mode { theme::ERR } else { theme::ACCENT })
        .focus_ring(1.5, 1.0, theme::FOCUS_RING)
        .center()
        .cursor(rune::Cursor::Pointer)
        .focusable(true)
        .label("Play / Stop in editor (F5)")
        .on_press(|s: &mut AppState| s.toggle_play_mode())
        .child(
            row()
                .items_center()
                .gap(4.0)
                .child(
                    rune::canvas(if m.play_mode {
                        theme::icon_close(theme::ERR)
                    } else {
                        theme::icon_play(theme::ACCENT)
                    })
                    .size(10.0, 10.0),
                )
                .child(
                    text(if m.play_mode { "Stop" } else if narrow { "Play" } else { "Play F5" })
                        .font(theme::ui(11.0, 600.0))
                        .color(if m.play_mode { theme::ERR } else { theme::ACCENT }),
                ),
        );

    let mut center = row()
        .items_center()
        .gap(3.0)
        .child(play_btn)
        .child(v_divider())
        .child(icon_btn(
            "tb-pause",
            if is_paused { theme::icon_play(theme::TEXT) } else { theme::icon_pause(theme::ACCENT) },
            "Pause / Step (Space)",
            is_paused,
            |s: &mut AppState| s.toggle_pause(),
        ))
        .child(icon_btn(
            "tb-step",
            theme::icon_step(theme::TEXT),
            "Step 1 tick (.)",
            false,
            |s: &mut AppState| s.send_raw("step 1t", false),
        ));
    if !very_narrow {
        center = center
            .child(btn("tb-slow", "0.25x", is_slow, |s: &mut AppState| s.set_pace("slow")))
            .child(btn("tb-real", "1x", is_real, |s: &mut AppState| s.set_pace("real")));
    }
    if !narrow {
        center = center
            .child(v_divider())
            .child(btn("tb-save", "Save", false, |s: &mut AppState| s.send_raw("save quick", true)))
            .child(btn("tb-load", "Load", false, |s: &mut AppState| s.send_raw("load quick", true)))
            .child(
                el().key("tb-rec")
                    .h(24.0)
                    .px(7.0)
                    .radius(4.0)
                    .fill(if m.recording { theme::ERR_SOFT } else { theme::SURFACE })
                    .hover_fill(if m.recording { theme::ERR_SOFT } else { theme::HOVER })
                    .border_sides([1.0; 4], if m.recording { theme::ERR } else { theme::BORDER })
                    .focus_ring(1.5, 1.0, theme::FOCUS_RING)
                    .center()
                    .cursor(rune::Cursor::Pointer)
                    .focusable(true)
                    .on_press(|s: &mut AppState| s.toggle_record())
                    .child(
                        row()
                            .items_center()
                            .gap(4.0)
                            .child(
                                rune::canvas(theme::icon_record(if m.recording {
                                    theme::ERR
                                } else {
                                    theme::TEXT_DIM
                                }))
                                .size(10.0, 10.0),
                            )
                            .child(
                                text(if m.recording { "Stop" } else { "Rec" })
                                    .font(theme::ui(11.0, 500.0))
                                    .color(if m.recording { theme::ERR } else { theme::TEXT }),
                            ),
                    ),
            )
            .child(btn("tb-replay", "Replay", false, |s: &mut AppState| {
                let name = s.model.record_name.clone();
                s.send_raw(&format!("replay {name}"), true);
            }));
    }

    let mut right = row()
        .items_center()
        .gap(3.0)
        .child(icon_btn(
            "tb-undo",
            theme::icon_undo(if m.undo_stack.is_empty() { theme::TEXT_MUTE } else { theme::TEXT }),
            "Undo (Ctrl+Z)",
            false,
            |s: &mut AppState| s.do_undo(),
        ))
        .child(icon_btn(
            "tb-redo",
            theme::icon_redo(if m.redo_stack.is_empty() { theme::TEXT_MUTE } else { theme::TEXT }),
            "Redo (Ctrl+Shift+Z)",
            false,
            |s: &mut AppState| s.do_redo(),
        ))
        .child(v_divider())
        .child(icon_btn(
            "tb-land",
            icon_mountain(if m.terrain.active { theme::ACCENT } else { theme::TEXT_DIM }),
            "Land Brushes (T)",
            m.terrain.active,
            |s: &mut AppState| s.toggle_terrain_mode(),
        ))
        .child(icon_btn(
            "tb-skybar",
            icon_sun(if m.sky_bar_open { theme::ACCENT } else { theme::TEXT_DIM }),
            "Toggle Sky & Weather bar",
            m.sky_bar_open,
            |s: &mut AppState| s.model.sky_bar_open = !s.model.sky_bar_open,
        ));
    if !very_narrow {
        right = right
            .child(btn(
                "tb-snap",
                if m.snap_enabled { "Snap" } else { "Free" },
                m.snap_enabled,
                |s: &mut AppState| s.model.snap_enabled = !s.model.snap_enabled,
            ))
            .child(btn(
                "tb-cam",
                if m.free_cam { "Game" } else { "Free" },
                m.free_cam,
                |s: &mut AppState| {
                    if s.model.free_cam {
                        s.return_game_cam();
                    } else {
                        s.ensure_free_cam();
                        s.push_cam_wish();
                    }
                },
            ));
    }
    right = right.child(badge(format!("t{}", m.tick), theme::TEXT_DIM, theme::SURFACE_ALT));

    row()
        .key("topbar")
        .w_full()
        .h(36.0)
        .px(8.0)
        .gap(6.0)
        .items_center()
        .justify_between()
        .fill(theme::PANEL)
        .border_sides([0.0, 0.0, 1.0, 0.0], theme::BORDER)
        .child(left)
        .child(center)
        .child(right)
}
