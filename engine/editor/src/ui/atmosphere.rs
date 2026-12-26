//! Slim top atmosphere strip: hour of day (sky gradient), clouds, rain, snow, and quick presets.

use crate::model::commands::cmd_tuning_set;
use crate::model::parse::fmt_num;
use crate::theme;
use crate::ui::AppState;
use crate::ui::icons::{icon_cloud, icon_rain, icon_snow, icon_sun};
use crate::ui::widgets::{btn, frac_bar, v_divider};
use rune::{Color, Cursor, Drag, El, Phase, canvas, el, row, text};

pub fn view(s: &AppState) -> El {
    let m = &s.model;
    if !m.sky_bar_open {
        return el();
    }
    let narrow = m.window_w < 1080.0;
    let hour = m.sky_field_f32("hour", 15.0).clamp(0.0, 24.0);
    let clouds = m.sky_field_f32("clouds", 0.3).clamp(0.0, 1.0);
    let rain = m.sky_field_f32("rain", 0.0).clamp(0.0, 1.0);
    let snow = m.sky_field_f32("snow", 0.0).clamp(0.0, 1.0);
    let hh = hour.floor() as u32 % 24;
    let mm = ((hour.fract() * 60.0).round() as u32) % 60;
    let sky_tint = hour_color(hour);

    let slider_w = if narrow { 74.0 } else { 104.0 };
    let hour_w = if narrow { 92.0 } else { 128.0 };

    let mut bar = row()
        .key("atmosphere-bar")
        .w_full()
        .h(30.0)
        .px(8.0)
        .gap(if narrow { 6.0 } else { 10.0 })
        .items_center()
        .justify_between()
        .fill(theme::SURFACE_ALT)
        .border_sides([0.0, 0.0, 1.0, 0.0], theme::BORDER);

    let sliders = row()
        .items_center()
        .gap(if narrow { 6.0 } else { 10.0 })
        .child(sky_slider(
            "atm-hour",
            icon_sun(sky_tint),
            if narrow { "" } else { "Hour" },
            format!("{hh:02}:{mm:02}"),
            "hour",
            hour,
            0.0,
            24.0,
            hour_w,
            sky_tint,
        ))
        .child(sky_slider(
            "atm-clouds",
            icon_cloud(theme::TEXT_DIM),
            if narrow { "" } else { "Cloud" },
            format!("{:.0}%", clouds * 100.0),
            "clouds",
            clouds,
            0.0,
            1.0,
            slider_w,
            theme::TEXT_DIM,
        ))
        .child(sky_slider(
            "atm-rain",
            icon_rain(theme::ACCENT),
            if narrow { "" } else { "Rain" },
            format!("{:.0}%", rain * 100.0),
            "rain",
            rain,
            0.0,
            1.0,
            slider_w,
            theme::ACCENT,
        ))
        .child(sky_slider(
            "atm-snow",
            icon_snow(theme::TEXT),
            if narrow { "" } else { "Snow" },
            format!("{:.0}%", snow * 100.0),
            "snow",
            snow,
            0.0,
            1.0,
            slider_w,
            theme::TEXT,
        ));

    bar = bar.child(sliders);

    if !narrow {
        let presets = row()
            .items_center()
            .gap(3.0)
            .child(v_divider())
            .child(btn("atm-dawn", "Dawn", false, |s: &mut AppState| apply_sky_preset(s, 6.2, 0.35, 0.0, 0.0)))
            .child(btn("atm-noon", "Noon", false, |s: &mut AppState| apply_sky_preset(s, 13.0, 0.2, 0.0, 0.0)))
            .child(btn("atm-dusk", "Dusk", false, |s: &mut AppState| apply_sky_preset(s, 18.2, 0.45, 0.0, 0.0)))
            .child(btn("atm-night", "Night", false, |s: &mut AppState| apply_sky_preset(s, 23.0, 0.25, 0.0, 0.0)))
            .child(btn("atm-storm", "Storm", rain > 0.5, |s: &mut AppState| apply_sky_preset(s, 16.0, 0.9, 0.85, 0.0)))
            .child(btn("atm-winter", "Snow", snow > 0.5, |s: &mut AppState| apply_sky_preset(s, 11.5, 0.8, 0.0, 0.85)));
        bar = bar.child(presets);
    }

    bar
}

fn apply_sky_preset(s: &mut AppState, hour: f32, clouds: f32, rain: f32, snow: f32) {
    for (field, val) in [("hour", hour), ("clouds", clouds), ("rain", rain), ("snow", snow)] {
        let cmd = cmd_tuning_set(&s.model.entities, "sky", field, &fmt_num(val));
        if let Some(e) = s.model.entities.iter_mut().find(|e| e.components.contains_key("sky")) {
            e.components.entry("sky".into()).or_default().insert(field.into(), fmt_num(val));
        }
        s.send_edit(&cmd);
    }
    s.model.last_info = format!("sky: {hour:.1}h, rain {rain:.1}, snow {snow:.1}");
}

#[allow(clippy::too_many_arguments)]
fn sky_slider(
    key: &'static str,
    icon: rune::Shape,
    label: &'static str,
    value_text: String,
    field: &'static str,
    val: f32,
    lo: f32,
    hi: f32,
    width: f32,
    tint: Color,
) -> El {
    let frac = ((val - lo) / (hi - lo).max(0.001)).clamp(0.0, 1.0);
    let track = el()
        .key(key)
        .w(width)
        .h(18.0)
        .radius(4.0)
        .fill(theme::WELL)
        .border_sides([1.0; 4], theme::BORDER)
        .hover_border(theme::BORDER_STRONG)
        .clip_soft(0.0)
        .cursor(Cursor::ResizeEw)
        .on_drag(move |s: &mut AppState, d: &mut Drag, _tx| {
            let w = d.w.max(1.0);
            let next = (lo + (d.x / w).clamp(0.0, 1.0) * (hi - lo)).clamp(lo, hi);
            let formatted = fmt_num(next);
            match d.phase {
                Phase::Down => {
                    s.drag_sent_preview = false;
                    s.drag_last_frame = u64::MAX;
                    s.drag_last_val.clear();
                    s.preview_field_tuning("sky", "sky", field, &formatted, true);
                }
                Phase::Move => {
                    s.preview_field_tuning("sky", "sky", field, &formatted, true);
                }
                Phase::Up => {
                    if d.cancelled() {
                        s.cancel_drag_preview();
                    } else {
                        s.commit_field_tuning("sky", "sky", field, &formatted, true);
                    }
                }
            }
        })
        .child(if field == "hour" {
            hour_gradient_track(frac, width)
        } else {
            frac_bar(frac, Color { a: 0.34, ..tint }, 0.0).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        })
        .child(
            row()
                .w_full()
                .h_full()
                .px(3.0)
                .items_center()
                .justify_end()
                .child(
                    el().px(3.0)
                        .h(13.0)
                        .radius(2.0)
                        .fill(if field == "hour" { theme::hexa(0x0B0D11, 0.78) } else { Color::TRANSPARENT })
                        .center()
                        .child(text(value_text).font(theme::mono(9.5, 600.0)).color(theme::TEXT)),
                ),
        );

    let mut r = row().items_center().gap(4.0).child(canvas(icon).size(12.0, 12.0));
    if !label.is_empty() {
        r = r.child(text(label).font(theme::ui(10.5, 500.0)).color(theme::TEXT_DIM));
    }
    r.child(track)
}

fn hour_color(hour: f32) -> Color {
    let h = hour.rem_euclid(24.0);
    if h < 5.0 || h >= 21.0 {
        theme::hex(0x6E8BFF) // night blue
    } else if h < 7.5 || h >= 17.5 {
        theme::hex(0xF09B54) // golden dawn/dusk
    } else {
        theme::hex(0xF2CE6E) // daylight sun
    }
}

fn hour_gradient_track(frac: f32, width: f32) -> El {
    let mut r = row()
        .w_full()
        .h_full()
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
    let stops = [
        0x1A2240_u32, 0x202C54, 0x4A4462, 0xA86B4C, 0x628EBA, 0x5094D1,
        0x66A8DE, 0x5094D1, 0x628EBA, 0xC67346, 0x4A4060, 0x1A2240,
    ];
    for hex_c in stops {
        r = r.child(el().grow(1.0).h_full().fill(theme::hexa(hex_c, 0.55)));
    }
    let nx = (frac * width).clamp(2.0, (width - 2.0).max(2.0));
    let needle = el().w(2.0).h_full().fill(theme::TEXT).absolute(nx - 1.0, 0.0);
    el().w_full()
        .h_full()
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .child(r)
        .child(needle)
}
