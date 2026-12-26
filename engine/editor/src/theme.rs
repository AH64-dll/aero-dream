//! Visual tokens from `DESIGN.md` plus crisp vector icon `Shape` builders.

use rune::{Color, Family, LineCap, Path, Shape, TextStyle};

/// Converts one 8-bit sRGB channel to linear light matching Rune's `Color` storage.
const fn s2l(c: u32) -> f32 {
    let s = (c & 0xff) as f32 / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        // Classic polynomial sRGB->linear approximation (< 0.001 error across 0..255).
        s * (s * (s * 0.305_306 + 0.682_171_1) + 0.012_522_878)
    }
}

pub const fn hex(v: u32) -> Color {
    Color { r: s2l(v >> 16), g: s2l(v >> 8), b: s2l(v), a: 1.0 }
}

pub const fn hexa(v: u32, a: f32) -> Color {
    Color { r: s2l(v >> 16), g: s2l(v >> 8), b: s2l(v), a }
}

pub const WELL: Color = hex(0x0B0D11);
pub const PANEL: Color = hex(0x12151B);
pub const SURFACE: Color = hex(0x181C24);
pub const SURFACE_ALT: Color = hex(0x141820);
pub const HOVER: Color = hex(0x222836);
pub const PRESSED: Color = hex(0x28303E);
pub const BORDER: Color = hex(0x232936);
pub const BORDER_STRONG: Color = hex(0x364054);

pub const TEXT: Color = hex(0xE6EAF2);
pub const TEXT_DIM: Color = hex(0x9AA5B8);
pub const TEXT_MUTE: Color = hex(0x647084);

pub const ACCENT: Color = hex(0x5E9BFF);
pub const ACCENT_SOFT: Color = hex(0x182840);
pub const ACCENT_LINE: Color = hexa(0x5E9BFF, 0.55);
pub const FOCUS_RING: Color = hexa(0x5E9BFF, 0.70);
pub const AXIS_X: Color = hex(0xE05D66);
pub const AXIS_Y: Color = hex(0x5BC27E);
pub const AXIS_Z: Color = hex(0x5A9AF5);

pub const OK: Color = hex(0x52B788);
pub const OK_SOFT: Color = hexa(0x52B788, 0.16);
pub const WARN: Color = hex(0xE0A44A);
pub const WARN_SOFT: Color = hexa(0xE0A44A, 0.16);
pub const ERR: Color = hex(0xE06262);
pub const ERR_SOFT: Color = hexa(0xE06262, 0.18);

pub const PILL_BG: Color = hexa(0x0E1117, 0.90);

pub fn ui(size: f32, weight: f32) -> TextStyle {
    TextStyle { size, weight, family: Family::Sans, ..TextStyle::new(size, weight) }
}

pub fn mono(size: f32, weight: f32) -> TextStyle {
    TextStyle { size, weight, family: Family::SystemMono, ..TextStyle::new(size, weight) }
}

pub fn icon_play(c: Color) -> Shape {
    let p = Path::new().move_to([4.0, 2.5]).line_to([12.5, 8.0]).line_to([4.0, 13.5]).close();
    Shape::new().fill_path(&p, c).view_box(16.0, 16.0)
}

pub fn icon_pause(c: Color) -> Shape {
    Shape::new()
        .line([5.2, 3.0], [5.2, 13.0], 2.6, LineCap::Butt, c)
        .line([10.8, 3.0], [10.8, 13.0], 2.6, LineCap::Butt, c)
        .view_box(16.0, 16.0)
}

pub fn icon_step(c: Color) -> Shape {
    let p = Path::new().move_to([3.0, 3.0]).line_to([10.0, 8.0]).line_to([3.0, 13.0]).close();
    Shape::new()
        .fill_path(&p, c)
        .line([12.2, 3.0], [12.2, 13.0], 2.0, LineCap::Butt, c)
        .view_box(16.0, 16.0)
}

pub fn icon_record(c: Color) -> Shape {
    let mut pts = Vec::with_capacity(20);
    for i in 0..20 {
        let a = i as f32 * std::f32::consts::TAU / 20.0;
        pts.push([8.0 + a.cos() * 4.5, 8.0 + a.sin() * 4.5]);
    }
    Shape::new().fill(pts, c).view_box(16.0, 16.0)
}

pub fn icon_undo(c: Color) -> Shape {
    let head = Path::new().move_to([6.0, 4.0]).line_to([2.8, 7.2]).line_to([6.0, 10.4]);
    let arc = Path::new()
        .move_to([3.0, 7.2])
        .line_to([9.5, 7.2])
        .quad_to([13.2, 7.2], [13.2, 10.5])
        .quad_to([13.2, 13.0], [9.5, 13.0]);
    Shape::new()
        .stroke_path(&head, 1.6, LineCap::Round, c)
        .stroke_path(&arc, 1.6, LineCap::Round, c)
        .view_box(16.0, 16.0)
}

pub fn icon_redo(c: Color) -> Shape {
    let head = Path::new().move_to([10.0, 4.0]).line_to([13.2, 7.2]).line_to([10.0, 10.4]);
    let arc = Path::new()
        .move_to([13.0, 7.2])
        .line_to([6.5, 7.2])
        .quad_to([2.8, 7.2], [2.8, 10.5])
        .quad_to([2.8, 13.0], [6.5, 13.0]);
    Shape::new()
        .stroke_path(&head, 1.6, LineCap::Round, c)
        .stroke_path(&arc, 1.6, LineCap::Round, c)
        .view_box(16.0, 16.0)
}

pub fn icon_plus(c: Color) -> Shape {
    Shape::new()
        .line([8.0, 3.0], [8.0, 13.0], 1.7, LineCap::Round, c)
        .line([3.0, 8.0], [13.0, 8.0], 1.7, LineCap::Round, c)
        .view_box(16.0, 16.0)
}

pub fn icon_trash(c: Color) -> Shape {
    let body = Path::new().move_to([4.5, 4.5]).line_to([5.2, 13.0]).line_to([10.8, 13.0]).line_to([11.5, 4.5]);
    Shape::new()
        .line([3.0, 4.5], [13.0, 4.5], 1.4, LineCap::Round, c)
        .stroke_path(&body, 1.4, LineCap::Round, c)
        .line([6.3, 2.7], [9.7, 2.7], 1.4, LineCap::Round, c)
        .view_box(16.0, 16.0)
}

pub fn icon_copy(c: Color) -> Shape {
    let front = Path::new()
        .move_to([6.0, 5.5]).line_to([12.5, 5.5]).line_to([12.5, 13.0]).line_to([6.0, 13.0]).close();
    let back = Path::new()
        .move_to([10.0, 5.5]).line_to([10.0, 3.0]).line_to([3.5, 3.0]).line_to([3.5, 10.5]).line_to([6.0, 10.5]);
    Shape::new()
        .stroke_path(&front, 1.4, LineCap::Round, c)
        .stroke_path(&back, 1.4, LineCap::Round, c)
        .view_box(16.0, 16.0)
}

pub fn icon_chevron(expanded: bool, c: Color) -> Shape {
    let p = if expanded {
        Path::new().move_to([4.0, 6.0]).line_to([8.0, 10.5]).line_to([12.0, 6.0])
    } else {
        Path::new().move_to([6.0, 4.0]).line_to([10.5, 8.0]).line_to([6.0, 12.0])
    };
    Shape::new().stroke_path(&p, 1.5, LineCap::Round, c).view_box(16.0, 16.0)
}

pub fn icon_refresh(c: Color) -> Shape {
    let mut pts = Vec::new();
    for i in 0..=14 {
        let a = -0.3 + i as f32 * (std::f32::consts::TAU * 0.78) / 14.0;
        pts.push([8.0 + a.cos() * 4.8, 8.0 + a.sin() * 4.8]);
    }
    let arrow = Path::new().move_to([10.5, 3.2]).line_to([12.8, 6.0]).line_to([9.6, 6.8]);
    Shape::new().stroke(pts, 1.5, c).stroke_path(&arrow, 1.5, LineCap::Round, c).view_box(16.0, 16.0)
}

pub fn icon_move(c: Color) -> Shape {
    let up = Path::new().move_to([5.8, 4.2]).line_to([8.0, 2.0]).line_to([10.2, 4.2]);
    let right = Path::new().move_to([11.8, 5.8]).line_to([14.0, 8.0]).line_to([11.8, 10.2]);
    Shape::new()
        .line([8.0, 2.0], [8.0, 14.0], 1.4, LineCap::Round, c)
        .line([2.0, 8.0], [14.0, 8.0], 1.4, LineCap::Round, c)
        .stroke_path(&up, 1.3, LineCap::Round, c)
        .stroke_path(&right, 1.3, LineCap::Round, c)
        .view_box(16.0, 16.0)
}

pub fn icon_select(c: Color) -> Shape {
    let p = Path::new()
        .move_to([4.0, 2.5]).line_to([12.0, 9.2]).line_to([8.3, 9.8])
        .line_to([9.6, 13.5]).line_to([7.6, 14.1]).line_to([6.3, 10.5]).line_to([4.0, 12.6]).close();
    Shape::new().fill_path(&p, c).view_box(16.0, 16.0)
}

pub fn icon_rotate(c: Color) -> Shape {
    let mut pts = Vec::new();
    for i in 0..=16 {
        let a = 0.4 + i as f32 * (std::f32::consts::TAU * 0.72) / 16.0;
        pts.push([8.0 + a.cos() * 5.0, 8.0 + a.sin() * 5.0]);
    }
    let arrow = Path::new().move_to([9.5, 1.8]).line_to([12.8, 4.4]).line_to([9.2, 5.6]);
    Shape::new().stroke(pts, 1.5, c).stroke_path(&arrow, 1.4, LineCap::Round, c).view_box(16.0, 16.0)
}

pub fn icon_scale(c: Color) -> Shape {
    let sq = Path::new()
        .move_to([3.0, 3.0]).line_to([13.0, 3.0]).line_to([13.0, 13.0]).line_to([3.0, 13.0]).close();
    Shape::new()
        .stroke_path(&sq, 1.4, LineCap::Round, c)
        .line([6.0, 10.0], [11.0, 5.0], 1.5, LineCap::Round, c)
        .view_box(16.0, 16.0)
}

pub fn icon_cube(c: Color) -> Shape {
    let top = Path::new().move_to([8.0, 2.0]).line_to([13.5, 5.0]).line_to([8.0, 8.0]).line_to([2.5, 5.0]).close();
    let frame = Path::new()
        .move_to([2.5, 5.0]).line_to([2.5, 11.0]).line_to([8.0, 14.0]).line_to([13.5, 11.0]).line_to([13.5, 5.0]);
    Shape::new()
        .fill_path(&top, hexa(0x5E9BFF, 0.35))
        .stroke_path(&top, 1.3, LineCap::Round, c)
        .stroke_path(&frame, 1.3, LineCap::Round, c)
        .line([8.0, 8.0], [8.0, 14.0], 1.3, LineCap::Butt, c)
        .view_box(16.0, 16.0)
}

pub fn icon_audio(c: Color) -> Shape {
    Shape::new()
        .line([3.5, 6.0], [3.5, 10.0], 1.6, LineCap::Round, c)
        .line([6.5, 3.8], [6.5, 12.2], 1.6, LineCap::Round, c)
        .line([9.5, 5.2], [9.5, 10.8], 1.6, LineCap::Round, c)
        .line([12.5, 6.8], [12.5, 9.2], 1.6, LineCap::Round, c)
        .view_box(16.0, 16.0)
}

pub fn icon_close(c: Color) -> Shape {
    Shape::new()
        .line([4.5, 4.5], [11.5, 11.5], 1.5, LineCap::Round, c)
        .line([11.5, 4.5], [4.5, 11.5], 1.5, LineCap::Round, c)
        .view_box(16.0, 16.0)
}
