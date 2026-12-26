//! Small reusable dense editor controls built directly on Rune elements.

use crate::theme;
use rune::{Color, Cursor, El, GridTrack, IntoMemoKey, IntoTextStr, Shape, canvas, el, text};

pub fn btn<S: 'static>(
    key: impl IntoMemoKey,
    label: impl IntoTextStr,
    active: bool,
    on_press: impl Fn(&mut S) + 'static,
) -> El {
    let fill = if active { theme::ACCENT_SOFT } else { theme::SURFACE };
    let hover_bg = if active { theme::hexa(0x213656, 1.0) } else { theme::HOVER };
    let border = if active { theme::ACCENT_LINE } else { theme::BORDER };
    let hover_bd = if active { theme::ACCENT } else { theme::BORDER_STRONG };
    let fg = if active { theme::ACCENT } else { theme::TEXT };
    el().key(key)
        .h(24.0)
        .px(7.0)
        .radius(4.0)
        .fill(fill)
        .hover_fill(hover_bg)
        .border_sides([1.0; 4], border)
        .hover_border(hover_bd)
        .focus_ring(1.5, 1.0, theme::FOCUS_RING)
        .center()
        .cursor(Cursor::Pointer)
        .focusable(true)
        .on_press(on_press)
        .child(text(label).font(theme::ui(11.0, if active { 600.0 } else { 500.0 })).color(fg))
}

pub fn icon_btn<S: 'static>(
    key: impl IntoMemoKey,
    shape: Shape,
    tooltip: impl Into<String>,
    active: bool,
    on_press: impl Fn(&mut S) + 'static,
) -> El {
    let fill = if active { theme::ACCENT_SOFT } else { Color::TRANSPARENT };
    let hover_bg = if active { theme::hexa(0x213656, 1.0) } else { theme::HOVER };
    let border = if active { theme::ACCENT_LINE } else { Color::TRANSPARENT };
    el().key(key)
        .size(24.0, 24.0)
        .radius(4.0)
        .fill(fill)
        .hover_fill(hover_bg)
        .border_sides([1.0; 4], border)
        .hover_border(if active { theme::ACCENT } else { theme::BORDER })
        .focus_ring(1.5, 1.0, theme::FOCUS_RING)
        .center()
        .cursor(Cursor::Pointer)
        .focusable(true)
        .label(tooltip)
        .on_press(on_press)
        .child(canvas(shape).size(14.0, 14.0))
}

pub fn tab_btn<S: 'static>(
    key: impl IntoMemoKey,
    label: impl IntoTextStr,
    active: bool,
    on_press: impl Fn(&mut S) + 'static,
) -> El {
    let fg = if active { theme::TEXT } else { theme::TEXT_DIM };
    let bar = if active { theme::ACCENT } else { Color::TRANSPARENT };
    el().key(key)
        .h(28.0)
        .px(10.0)
        .hover_fill(theme::hexa(0x222836, 0.65))
        .focus_ring(1.5, -1.5, theme::FOCUS_RING)
        .center()
        .cursor(Cursor::Pointer)
        .focusable(true)
        .border_sides([0.0, 0.0, 2.0, 0.0], bar)
        .on_press(on_press)
        .child(text(label).font(theme::ui(11.5, if active { 600.0 } else { 500.0 })).color(fg))
}

pub fn pill_btn<S: 'static>(
    key: impl IntoMemoKey,
    label: impl IntoTextStr,
    active: bool,
    on_press: impl Fn(&mut S) + 'static,
) -> El {
    let fill = if active { theme::ACCENT_SOFT } else { Color::TRANSPARENT };
    let fg = if active { theme::ACCENT } else { theme::TEXT_DIM };
    el().key(key)
        .h(22.0)
        .px(6.0)
        .radius(4.0)
        .fill(fill)
        .hover_fill(if active { theme::hexa(0x213656, 1.0) } else { theme::HOVER })
        .border_sides([1.0; 4], if active { theme::ACCENT_LINE } else { Color::TRANSPARENT })
        .focus_ring(1.5, 1.0, theme::FOCUS_RING)
        .center()
        .cursor(Cursor::Pointer)
        .focusable(true)
        .on_press(on_press)
        .child(text(label).font(theme::mono(10.5, if active { 600.0 } else { 500.0 })).color(fg))
}

pub fn badge(label: impl IntoTextStr, fg: Color, bg: Color) -> El {
    el().h(18.0)
        .px(5.0)
        .radius(3.0)
        .fill(bg)
        .center()
        .child(text(label).font(theme::mono(10.0, 600.0)).color(fg))
}

pub fn switch_el<S: 'static>(
    key: impl IntoMemoKey,
    on: bool,
    on_press: impl Fn(&mut S) + 'static,
) -> El {
    let bg = if on { theme::ACCENT } else { theme::PRESSED };
    let knob = el()
        .size(12.0, 12.0)
        .radius(6.0)
        .fill(theme::TEXT)
        .absolute(if on { 16.0 } else { 2.0 }, 2.0);
    el().key(key)
        .size(30.0, 16.0)
        .radius(8.0)
        .fill(bg)
        .hover_border(theme::BORDER_STRONG)
        .focus_ring(1.5, 1.0, theme::FOCUS_RING)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("switch")
        .checked(on)
        .on_press(on_press)
        .child(knob)
}

pub fn frac_bar(frac: f32, color: Color, radius: f32) -> El {
    let f = frac.clamp(0.0, 1.0);
    let lead = (f * 2.0).max(0.0);
    let trail = ((1.0 - f) * 2.0).max(0.0);
    if f <= 0.001 {
        return el().w_full().h_full();
    }
    el().w_full()
        .h_full()
        .grid_columns(&[GridTrack::new(0.0, lead), GridTrack::new(0.0, trail)])
        .child(el().grid_place(0, 1, 0, 1).h_full().radius(radius).fill(color))
}

pub fn v_divider() -> El {
    el().w(1.0).h(16.0).fill(theme::BORDER)
}
