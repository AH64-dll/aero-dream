//! Bottom dock (`Console | Log | Perf`), command bar with completion, and status strip.

use crate::model::BottomTab;
use crate::model::complete::{apply_completion, completions};
use crate::model::parse::LogLevel;
use crate::theme;
use crate::ui::AppState;
use crate::ui::widgets::{badge, btn, frac_bar, tab_btn};
use rune::{Color, Cursor, El, LineCap, Path, Shape, canvas, col, el, row, text, text_input};

pub fn view(s: &AppState) -> El {
    let tab = s.model.bottom_tab;
    let warns = s.model.warn_error_count();
    let latest_perf = s.model.perf.last();
    let perf_summary = match latest_perf {
        Some(p) => format!("tick {:.0} us  |  gpu {:.2} ms  |  {} things", p.tick_us, p.gpu_ms, p.things),
        None => "no perf yet".into(),
    };

    let tabs = row()
        .w_full()
        .h(26.0)
        .px(4.0)
        .items_center()
        .justify_between()
        .fill(theme::SURFACE_ALT)
        .border_sides([1.0, 0.0, 1.0, 0.0], theme::BORDER)
        .child(
            row()
                .items_center()
                .child(tab_btn("bt-con", "Console", tab == BottomTab::Console, |s: &mut AppState| {
                    s.model.bottom_tab = BottomTab::Console;
                }))
                .child(tab_btn(
                    "bt-log",
                    if warns > 0 { format!("Log ({warns})") } else { "Log".into() },
                    tab == BottomTab::Log,
                    |s: &mut AppState| s.model.bottom_tab = BottomTab::Log,
                ))
                .child(tab_btn("bt-perf", "Perf", tab == BottomTab::Perf, |s: &mut AppState| {
                    s.model.bottom_tab = BottomTab::Perf;
                })),
        )
        .child(
            row()
                .pr(6.0)
                .gap(8.0)
                .items_center()
                .child(text(perf_summary).font(theme::mono(10.5, 500.0)).color(theme::TEXT_DIM))
                .child(if tab == BottomTab::Log {
                    btn("log-filt", if s.model.log_warn_only { "Warn+Err" } else { "All" }, s.model.log_warn_only, |s: &mut AppState| {
                        s.model.log_warn_only = !s.model.log_warn_only;
                    })
                } else {
                    el()
                }),
        );

    let panel = match tab {
        BottomTab::Console => console_view(s),
        BottomTab::Log => log_view(s),
        BottomTab::Perf => perf_view(s),
    };

    let comps = completions(&s.cmd_edit.text, &s.model.verbs, &s.model.entities, &s.model.schemas);
    let comp_strip = if !comps.is_empty() && s.cmd_edit.text.trim().len() > 0 {
        let mut r = row()
            .w_full()
            .h(22.0)
            .px(8.0)
            .gap(4.0)
            .items_center()
            .fill(theme::SURFACE_ALT)
            .border_sides([1.0, 0.0, 0.0, 0.0], theme::BORDER);
        r = r.child(text("TAB:").font(theme::mono(9.5, 600.0)).color(theme::TEXT_MUTE));
        for ch in comps {
            let pick = ch.clone();
            r = r.child(
                el().key(format!("cmp-{ch}"))
                    .h(16.0)
                    .px(5.0)
                    .radius(3.0)
                    .fill(theme::SURFACE)
                    .hover_fill(theme::HOVER)
                    .border_sides([1.0; 4], theme::BORDER)
                    .hover_border(theme::ACCENT)
                    .center()
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut AppState| {
                        s.cmd_edit.text = apply_completion(&s.cmd_edit.text, &pick);
                    })
                    .child(text(ch).font(theme::mono(10.0, 500.0)).color(theme::ACCENT)),
            );
        }
        r
    } else {
        el()
    };

    let cmd_bar = row()
        .key("cmd-bar")
        .w_full()
        .h(28.0)
        .px(8.0)
        .gap(6.0)
        .items_center()
        .fill(theme::WELL)
        .border_sides([1.0, 0.0, 0.0, 0.0], theme::BORDER)
        .child(text(">").font(theme::mono(12.0, 700.0)).color(theme::ACCENT))
        .child(
            text_input(&s.cmd_edit, theme::mono(11.5, 400.0))
                .key("cmd-input")
                .label("Command line")
                .single_line()
                .grow(1.0)
                .h(22.0)
                .color(theme::TEXT)
                .placeholder("set crate.place.position=0,2,0   (Tab complete · Up/Down history)", theme::TEXT_MUTE)
                .on_edit(|s: &mut AppState| &mut s.cmd_edit)
                .on_submit(|s: &mut AppState, _tx| s.submit_console())
                .on_input_key(|s: &mut AppState, ev, _tx| {
                    match ev.key {
                        rune::Key::Tab => {
                            let c = completions(&s.cmd_edit.text, &s.model.verbs, &s.model.entities, &s.model.schemas);
                            if let Some(first) = c.first() {
                                s.cmd_edit.text = apply_completion(&s.cmd_edit.text, first);
                                let len = s.cmd_edit.text.len();
                                s.cmd_edit.set_caret(len);
                                return true;
                            }
                        }
                        rune::Key::Up => {
                            if let Some(prev) = s.model.step_cmd_history(true) {
                                s.cmd_edit.text = prev;
                                let len = s.cmd_edit.text.len();
                                s.cmd_edit.set_caret(len);
                                return true;
                            }
                        }
                        rune::Key::Down => {
                            if let Some(next) = s.model.step_cmd_history(false) {
                                s.cmd_edit.text = next;
                                let len = s.cmd_edit.text.len();
                                s.cmd_edit.set_caret(len);
                                return true;
                            }
                        }
                        _ => {}
                    }
                    false
                }),
        );

    let sel_info = if s.model.selection.is_empty() {
        "no selection".into()
    } else if s.model.selection.len() == 1 {
        format!("sel: {}", s.model.selection[0])
    } else {
        format!("sel: {} entities", s.model.selection.len())
    };
    let toast = if !s.model.last_error.is_empty() {
        text(&s.model.last_error).font(theme::mono(10.0, 500.0)).color(theme::ERR).truncate()
    } else if !s.model.last_info.is_empty() {
        text(&s.model.last_info).font(theme::mono(10.0, 500.0)).color(theme::OK).truncate()
    } else {
        text("Space Pause · . Step · Q/W/E/R Gizmo · X World/Local · G Snap · F Frame · 0 Game Cam · Ctrl+Z Undo")
            .font(theme::mono(10.0, 400.0))
            .color(theme::TEXT_MUTE)
            .truncate()
    };
    let status = row()
        .key("status-strip")
        .w_full()
        .h(20.0)
        .px(8.0)
        .gap(10.0)
        .items_center()
        .justify_between()
        .fill(theme::PANEL)
        .border_sides([1.0, 0.0, 0.0, 0.0], theme::BORDER)
        .child(badge(sel_info, theme::TEXT_DIM, theme::SURFACE_ALT))
        .child(toast);

    col()
        .key("bottom-dock")
        .w_full()
        .fill(theme::PANEL)
        .child(tabs)
        .child(el().w_full().h(112.0).min_h(0.0).fill(theme::PANEL).child(panel))
        .child(comp_strip)
        .child(cmd_bar)
        .child(status)
}

fn console_view(s: &AppState) -> El {
    let mut list = col().w_full().padding(6.0).gap(3.0);
    if s.model.console.is_empty() {
        list = list.child(text("Ready. Type any live link command below.").font(theme::mono(11.0, 400.0)).color(theme::TEXT_MUTE));
    }
    for e in s.model.console.iter().rev().take(30).rev() {
        let rc = if e.is_error { theme::ERR } else { theme::OK };
        list = list.child(
            col()
                .w_full()
                .gap(1.0)
                .child(text(format!("> {}", e.sent)).font(theme::mono(10.5, 600.0)).color(theme::TEXT))
                .child(text(&e.reply).font(theme::mono(10.5, 400.0)).color(rc).wrap()),
        );
    }
    el().key("con-scroll").w_full().h_full().scroll(rune::ScrollSpec::default()).child(list)
}

fn log_view(s: &AppState) -> El {
    let mut list = col().w_full().padding(6.0).gap(2.0);
    let shown: Vec<_> = s
        .model
        .logs
        .iter()
        .filter(|l| !s.model.log_warn_only || l.level != LogLevel::Info)
        .collect();
    if shown.is_empty() {
        list = list.child(text("No log messages.").font(theme::mono(11.0, 400.0)).color(theme::TEXT_MUTE));
    }
    for l in shown.iter().rev().take(80).rev() {
        let c = match l.level {
            LogLevel::Error => theme::ERR,
            LogLevel::Warn => theme::WARN,
            LogLevel::Info => theme::TEXT_DIM,
        };
        list = list.child(text(&l.text).font(theme::mono(10.5, 400.0)).color(c).wrap());
    }
    el().key("log-scroll").w_full().h_full().scroll(rune::ScrollSpec::default()).child(list)
}

fn perf_view(s: &AppState) -> El {
    let graph = build_perf_graph(s);
    let mut bars = col().w(240.0).h_full().padding(6.0).gap(4.0).border_sides([0.0, 0.0, 0.0, 1.0], theme::BORDER);
    if let Some(last) = s.model.perf.last() {
        bars = bars.child(
            text(format!("Top costs ({}x{}, {} clusters)", last.resolution.0, last.resolution.1, last.clusters))
                .font(theme::mono(10.0, 600.0))
                .color(theme::TEXT_DIM),
        );
        let max_us = last.systems.iter().map(|x| x.1).fold(100.0_f32, f32::max);
        for (name, us) in last.systems.iter().take(4) {
            let pct = (us / max_us * 100.0).clamp(2.0, 100.0);
            bars = bars.child(
                row()
                    .w_full()
                    .gap(6.0)
                    .items_center()
                    .child(text(name).font(theme::mono(10.0, 400.0)).color(theme::TEXT_DIM).w(64.0).truncate())
                    .child(
                        el().grow(1.0)
                            .h(8.0)
                            .radius(2.0)
                            .fill(theme::WELL)
                            .child(frac_bar(pct / 100.0, theme::ACCENT, 2.0)),
                    )
                    .child(text(format!("{us:.0}us")).font(theme::mono(10.0, 500.0)).color(theme::TEXT).w(40.0)),
            );
        }
    } else {
        bars = bars.child(text("Collecting telemetry...").font(theme::mono(10.5, 400.0)).color(theme::TEXT_MUTE));
    }

    row()
        .w_full()
        .h_full()
        .child(
            col()
                .grow(1.0)
                .h_full()
                .padding(6.0)
                .gap(2.0)
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .child(text("Frame & Tick Time (blue CPU us / green GPU ms)").font(theme::mono(10.0, 500.0)).color(theme::TEXT_DIM))
                        .child(text("dashed: 16.6ms budget").font(theme::mono(9.5, 400.0)).color(theme::TEXT_MUTE)),
                )
                .child(
                    row()
                        .grow(1.0)
                        .w_full()
                        .gap(4.0)
                        .child(
                            col()
                                .w(28.0)
                                .h_full()
                                .justify_between()
                                .items_end()
                                .child(text("20ms").font(theme::mono(8.5, 400.0)).color(theme::TEXT_MUTE))
                                .child(text("10ms").font(theme::mono(8.5, 400.0)).color(theme::TEXT_MUTE))
                                .child(text("0").font(theme::mono(8.5, 400.0)).color(theme::TEXT_MUTE)),
                        )
                        .child(el().grow(1.0).h_full().radius(4.0).fill(theme::WELL).border_sides([1.0; 4], theme::BORDER).child(canvas(graph).w_full().h_full())),
                ),
        )
        .child(bars)
}

fn build_perf_graph(s: &AppState) -> Shape {
    let w = 640.0_f32;
    let h = 84.0_f32;
    let mut sh = Shape::new();
    let max_ms = 20.0_f32;
    // Horizontal reference grid lines at 5ms, 10ms, 15ms.
    for ms in [5.0_f32, 10.0, 15.0] {
        let gy = h * (1.0 - ms / max_ms);
        sh = sh.line([0.0, gy], [w, gy], 1.0, LineCap::Butt, theme::hexa(0x364054, 0.35));
    }
    let budget_y = h * (1.0 - (16.66 / max_ms).clamp(0.0, 1.0));
    let mut x = 0.0;
    while x < w {
        sh = sh.line([x, budget_y], [(x + 6.0).min(w), budget_y], 1.0, LineCap::Butt, theme::hexa(0xE0A44A, 0.45));
        x += 12.0;
    }
    let samples = &s.model.perf;
    if samples.len() >= 2 {
        let n = (samples.len() - 1) as f32;
        let mut cpu_pts = Vec::with_capacity(samples.len());
        let mut gpu_pts = Vec::with_capacity(samples.len());
        for (i, p) in samples.iter().enumerate() {
            let px = (i as f32 / n) * (w - 8.0) + 2.0;
            let cpu_ms = p.tick_us / 1000.0;
            let cy = (h - 3.0) - (cpu_ms / max_ms).clamp(0.0, 1.0) * (h - 6.0);
            let gy = (h - 3.0) - (p.gpu_ms / max_ms).clamp(0.0, 1.0) * (h - 6.0);
            cpu_pts.push([px, cy]);
            gpu_pts.push([px, gy]);
        }
        let mut gpu_fill = Path::new().move_to([gpu_pts[0][0], h - 2.0]);
        for pt in &gpu_pts { gpu_fill = gpu_fill.line_to(*pt); }
        gpu_fill = gpu_fill.line_to([gpu_pts.last().unwrap()[0], h - 2.0]).close();
        let mut cpu_fill = Path::new().move_to([cpu_pts[0][0], h - 2.0]);
        for pt in &cpu_pts { cpu_fill = cpu_fill.line_to(*pt); }
        cpu_fill = cpu_fill.line_to([cpu_pts.last().unwrap()[0], h - 2.0]).close();
        sh = sh.fill_path(&gpu_fill, theme::hexa(0x52B788, 0.12));
        sh = sh.fill_path(&cpu_fill, theme::hexa(0x5E9BFF, 0.16));
        sh = sh.stroke(gpu_pts.clone(), 1.6, theme::OK);
        sh = sh.stroke(cpu_pts.clone(), 1.8, theme::ACCENT);
        for (end, c) in [(cpu_pts.last(), theme::ACCENT), (gpu_pts.last(), theme::OK)] {
            if let Some(p) = end {
                let mut dot = Vec::with_capacity(12);
                for i in 0..12 {
                    let a = i as f32 * std::f32::consts::TAU / 12.0;
                    dot.push([p[0] + a.cos() * 3.0, p[1] + a.sin() * 3.0]);
                }
                sh = sh.fill(dot, c);
            }
        }
    } else {
        sh = sh.line([0.0, h - 3.0], [w, h - 3.0], 1.0, LineCap::Butt, Color { a: 0.2, ..theme::TEXT_MUTE });
    }
    sh.view_box(w, h)
}
