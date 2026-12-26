//! Bottom dock (`Console | Log | Perf`), command bar with completion, and status strip.

use crate::model::complete::{apply_completion, completions};
use crate::model::parse::{LogLevel, find_entity_mentions};
use crate::model::{BottomTab, LogFilter};
use crate::theme;
use crate::ui::AppState;
use crate::ui::widgets::{badge, btn, frac_bar, tab_btn};
use rune::{Color, Cursor, El, LineCap, Path, Shape, canvas, col, el, row, text, text_input};

pub fn view(s: &AppState) -> El {
    let tab = s.model.bottom_tab;
    let warns = s.model.warn_error_count();
    let latest_perf = s.model.perf.last();
    let perf_summary = match latest_perf {
        Some(p) if p.gpu_ms > 0.001 => format!(
            "tick {:.0} us · gpu {:.2} ms · {} things",
            p.tick_us, p.gpu_ms, p.things
        ),
        Some(p) => format!(
            "tick {:.0} us · {} ents · {:.0} fps",
            p.tick_us,
            s.model.entities.len(),
            s.model.view_fps
        ),
        None => "collecting perf...".into(),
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
                    if warns > 0 { format!("Issues ({warns})") } else { "Issues".into() },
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
                .gap(6.0)
                .items_center()
                .child(if tab == BottomTab::Log {
                    row()
                        .gap(3.0)
                        .child(btn("lf-all", "All", s.model.log_filter == LogFilter::All, |s: &mut AppState| {
                            s.model.log_filter = LogFilter::All;
                        }))
                        .child(btn("lf-warn", "Warn", s.model.log_filter == LogFilter::Warn, |s: &mut AppState| {
                            s.model.log_filter = LogFilter::Warn;
                        }))
                        .child(btn("lf-err", "Err", s.model.log_filter == LogFilter::Error, |s: &mut AppState| {
                            s.model.log_filter = LogFilter::Error;
                        }))
                } else {
                    el()
                })
                .child(text(perf_summary).font(theme::mono(10.0, 500.0)).color(theme::TEXT_DIM).truncate()),
        );

    let panel = match tab {
        BottomTab::Console => console_view(s),
        BottomTab::Log => log_view(s),
        BottomTab::Perf => perf_view(s),
    };

    let comps = completions(&s.cmd_edit.text, &s.model.verbs, &s.model.entities, &s.model.schemas);
    let comp_strip = if !comps.is_empty() && !s.cmd_edit.text.trim().is_empty() {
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
        .h(26.0)
        .px(8.0)
        .gap(6.0)
        .items_center()
        .fill(theme::WELL)
        .border_sides([1.0, 0.0, 0.0, 0.0], theme::BORDER)
        .child(text(">").font(theme::mono(12.0, 700.0)).color(theme::ACCENT))
        .child(
            text_input(&s.cmd_edit, theme::mono(11.0, 400.0))
                .key("cmd-input")
                .label("Command line")
                .single_line()
                .grow(1.0)
                .h(20.0)
                .color(theme::TEXT)
                .placeholder("set crate.place.position=0,2,0  (Tab complete · Up/Down history)", theme::TEXT_MUTE)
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
        "no sel".into()
    } else if s.model.selection.len() == 1 {
        format!("sel: {}", s.model.selection[0])
    } else {
        format!("sel: {} items", s.model.selection.len())
    };
    let toast = if !s.model.last_error.is_empty() {
        text(&s.model.last_error).font(theme::mono(9.5, 500.0)).color(theme::ERR).truncate()
    } else if !s.model.last_info.is_empty() {
        text(&s.model.last_info).font(theme::mono(9.5, 500.0)).color(theme::OK).truncate()
    } else {
        text("F5 Play · T Land · Space Pause · Q/W/E/R Gizmo · Ctrl+C/V Copy/Paste · Ctrl+Z Undo")
            .font(theme::mono(9.5, 400.0))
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

    let drawer_h = if s.model.window_w < 920.0 { 76.0 } else { 108.0 };

    col()
        .key("bottom-dock")
        .w_full()
        .fill(theme::PANEL)
        .child(tabs)
        .child(el().w_full().h(drawer_h).min_h(0.0).fill(theme::PANEL).child(panel))
        .child(comp_strip)
        .child(cmd_bar)
        .child(status)
}

fn console_view(s: &AppState) -> El {
    let mut list = col().w_full().padding(6.0).gap(3.0);
    if s.model.console.is_empty() {
        list = list.child(
            text("Ready. Type any live link command below (e.g. `help`, `ls light`, `ground at 0,0`).")
                .font(theme::mono(10.5, 400.0))
                .color(theme::TEXT_MUTE),
        );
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
    let mut list = col().w_full().padding(6.0).gap(3.0);
    let shown: Vec<_> = s
        .model
        .logs
        .iter()
        .filter(|l| match s.model.log_filter {
            LogFilter::All => true,
            LogFilter::Warn => l.level != LogLevel::Info,
            LogFilter::Error => l.level == LogLevel::Error,
        })
        .collect();
    if shown.is_empty() {
        list = list.child(text("No warnings, errors, or log messages.").font(theme::mono(10.5, 400.0)).color(theme::TEXT_MUTE));
    }
    for l in shown.iter().rev().take(80).rev() {
        let (lvl_txt, c, bg) = match l.level {
            LogLevel::Error => ("ERR", theme::ERR, theme::ERR_SOFT),
            LogLevel::Warn => ("WRN", theme::WARN, theme::WARN_SOFT),
            LogLevel::Info => ("INF", theme::TEXT_DIM, theme::SURFACE_ALT),
        };
        let mentions = find_entity_mentions(&l.text, &s.model.entities);
        let mut r = row()
            .w_full()
            .gap(5.0)
            .items_center()
            .child(badge(lvl_txt, c, bg))
            .child(text(&l.text).font(theme::mono(10.0, 400.0)).color(c).grow(1.0).truncate());
        for ent_name in mentions {
            let click_n = ent_name.clone();
            r = r.child(
                el().key(format!("lm-{ent_name}"))
                    .h(16.0)
                    .px(5.0)
                    .radius(3.0)
                    .fill(theme::ACCENT_SOFT)
                    .hover_fill(theme::hexa(0x233A5C, 1.0))
                    .border_sides([1.0; 4], theme::ACCENT_LINE)
                    .center()
                    .cursor(Cursor::Pointer)
                    .label(format!("Select {ent_name}"))
                    .on_press(move |s: &mut AppState| {
                        s.model.selection = vec![click_n.clone()];
                        s.refresh_material_ball();
                    })
                    .child(text(ent_name).font(theme::mono(9.5, 600.0)).color(theme::ACCENT)),
            );
        }
        list = list.child(r);
    }
    el().key("log-scroll").w_full().h_full().scroll(rune::ScrollSpec::default()).child(list)
}

fn perf_view(s: &AppState) -> El {
    let max_ms = compute_perf_scale(s);
    let graph = build_perf_graph(s, max_ms);

    let mut bars = col()
        .w(if s.model.window_w < 1000.0 { 220.0 } else { 320.0 })
        .h_full()
        .padding(6.0)
        .gap(3.0)
        .border_sides([0.0, 0.0, 0.0, 1.0], theme::BORDER);

    if let Some(last) = s.model.perf.last() {
        let mut combined: Vec<(String, f32, bool)> = Vec::new();
        for (n, us) in &last.systems {
            combined.push((n.clone(), *us / 1000.0, false));
        }
        for (n, ms) in &last.gpu_zones {
            combined.push((n.clone(), *ms, true));
        }
        combined.sort_by(|a, b| b.1.total_cmp(&a.1));
        bars = bars.child(
            text(format!(
                "Costliest ({}×{}, {} cls, {:.0} fps)",
                last.resolution.0.max(s.model.shown_size[0]),
                last.resolution.1.max(s.model.shown_size[1]),
                last.clusters,
                s.model.view_fps
            ))
            .font(theme::mono(9.5, 600.0))
            .color(theme::TEXT_DIM)
            .truncate(),
        );
        let max_v = combined.first().map(|x| x.1).unwrap_or(0.1).max(0.05);
        for (name, ms, is_gpu) in combined.iter().take(4) {
            let pct = (*ms / max_v).clamp(0.03, 1.0);
            let bar_c = if *is_gpu { theme::OK } else { theme::ACCENT };
            let val_txt = if *ms < 0.9 { format!("{:.0}us", ms * 1000.0) } else { format!("{ms:.2}ms") };
            bars = bars.child(
                row()
                    .w_full()
                    .gap(5.0)
                    .items_center()
                    .child(text(if *is_gpu { format!("g:{name}") } else { name.clone() }).font(theme::mono(9.5, 400.0)).color(theme::TEXT_DIM).w(74.0).truncate())
                    .child(
                        el().grow(1.0)
                            .h(7.0)
                            .radius(2.0)
                            .fill(theme::WELL)
                            .child(frac_bar(pct, bar_c, 2.0)),
                    )
                    .child(text(val_txt).font(theme::mono(9.5, 500.0)).color(theme::TEXT).w(46.0)),
            );
        }
        if combined.is_empty() {
            bars = bars.child(
                text(format!("Total tick: {:.0} us · UI {:.2} ms", last.tick_us, s.model.ui_frame_ms))
                    .font(theme::mono(9.5, 400.0))
                    .color(theme::TEXT_MUTE),
            );
        }
    } else {
        bars = bars.child(text("Collecting telemetry...").font(theme::mono(10.0, 400.0)).color(theme::TEXT_MUTE));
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
                        .child(text("Frame Time (blue CPU / green GPU)").font(theme::mono(9.5, 500.0)).color(theme::TEXT_DIM))
                        .child(text(if s.model.view_latency_ms > 0.01 {
                            format!("cam lat {:.1} ms · ui {:.2} ms", s.model.view_latency_ms, s.model.ui_frame_ms)
                        } else {
                            format!("stream {:.0} fps · ui {:.2} ms", s.model.view_fps, s.model.ui_frame_ms)
                        }).font(theme::mono(9.0, 400.0)).color(theme::TEXT_MUTE)),
                )
                .child(
                    row()
                        .grow(1.0)
                        .w_full()
                        .gap(4.0)
                        .child(
                            col()
                                .w(34.0)
                                .h_full()
                                .justify_between()
                                .items_end()
                                .child(text(format!("{max_ms:.0}ms")).font(theme::mono(8.5, 400.0)).color(theme::TEXT_MUTE))
                                .child(text(format!("{:.0}ms", max_ms * 0.5)).font(theme::mono(8.5, 400.0)).color(theme::TEXT_MUTE))
                                .child(text("0").font(theme::mono(8.5, 400.0)).color(theme::TEXT_MUTE)),
                        )
                        .child(el().grow(1.0).h_full().radius(4.0).fill(theme::WELL).border_sides([1.0; 4], theme::BORDER).child(canvas(graph).w_full().h_full())),
                ),
        )
        .child(bars)
}

fn compute_perf_scale(s: &AppState) -> f32 {
    let peak = s
        .model
        .perf
        .iter()
        .map(|p| (p.tick_us / 1000.0).max(p.gpu_ms))
        .fold(0.0_f32, f32::max);
    if peak < 2.0 {
        4.0
    } else if peak < 8.0 {
        10.0
    } else if peak < 18.0 {
        20.0
    } else {
        (peak * 1.25).ceil()
    }
}

fn build_perf_graph(s: &AppState, max_ms: f32) -> Shape {
    let w = 640.0_f32;
    let h = 80.0_f32;
    let mut sh = Shape::new();
    for frac in [0.25_f32, 0.5, 0.75] {
        let gy = h * frac;
        sh = sh.line([0.0, gy], [w, gy], 1.0, LineCap::Butt, theme::hexa(0x364054, 0.35));
    }
    if max_ms >= 16.66 {
        let budget_y = h * (1.0 - (16.66 / max_ms).clamp(0.0, 1.0));
        let mut x = 0.0;
        while x < w {
            sh = sh.line([x, budget_y], [(x + 6.0).min(w), budget_y], 1.0, LineCap::Butt, theme::hexa(0xE0A44A, 0.5));
            x += 12.0;
        }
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
        sh = sh.fill_path(&gpu_fill, theme::hexa(0x52B788, 0.14));
        sh = sh.fill_path(&cpu_fill, theme::hexa(0x5E9BFF, 0.18));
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
    } else if let Some(p) = samples.last() {
        let cy = (h - 3.0) - ((p.tick_us / 1000.0) / max_ms).clamp(0.0, 1.0) * (h - 6.0);
        sh = sh.line([2.0, cy], [w - 4.0, cy], 1.4, LineCap::Butt, theme::hexa(0x5E9BFF, 0.55));
        let mut dot = Vec::with_capacity(12);
        for i in 0..12 {
            let a = i as f32 * std::f32::consts::TAU / 12.0;
            dot.push([w * 0.5 + a.cos() * 3.0, cy + a.sin() * 3.0]);
        }
        sh = sh.fill(dot, theme::ACCENT);
    } else {
        sh = sh.line([0.0, h - 3.0], [w, h - 3.0], 1.0, LineCap::Butt, Color { a: 0.2, ..theme::TEXT_MUTE });
    }
    sh.view_box(w, h)
}
