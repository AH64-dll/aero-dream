//! Built-in vector icon library drawn as crisp normalized `Path` shapes (zero external assets).
use crate::draw::{Path, Rect};
use aero_math::{cos, sin, Vec2, TAU};

/// Known built-in icon names supported by `icon=NAME` in `.ui` files and widgets.
pub const ICON_NAMES: &[&str] = &[
    "play", "pause", "settings", "volume", "mute", "check", "close", "arrow_left", "arrow_right",
    "arrow_up", "arrow_down", "shield", "heart", "star", "home", "warning", "info", "search",
    "plus", "minus", "coin", "clock", "lock",
];

/// Build a vector `Path` for `name` fitted inside `rect` (returns `None` if unknown).
/// Coordinates are normalized on `0..=24` and mapped uniformly inside `rect` with padding.
pub fn build_icon(name: &str, rect: Rect) -> Option<(Path, bool)> {
    let s = rect.w.min(rect.h).max(1.0);
    let ox = rect.x + (rect.w - s) * 0.5;
    let oy = rect.y + (rect.h - s) * 0.5;
    let pt = |x: f32, y: f32| Vec2::new(ox + (x / 24.0) * s, oy + (y / 24.0) * s);
    let mut p = Path::new();
    let filled = match name.to_ascii_lowercase().as_str() {
        "play" => {
            p.move_to(pt(7.0, 5.0));
            p.line_to(pt(19.0, 12.0));
            p.line_to(pt(7.0, 19.0));
            p.close();
            true
        }
        "pause" => {
            add_rect(&mut p, pt(6.0, 5.0), pt(10.0, 19.0));
            add_rect(&mut p, pt(14.0, 5.0), pt(18.0, 19.0));
            true
        }
        "check" => {
            p.move_to(pt(5.0, 12.5));
            p.line_to(pt(9.8, 17.5));
            p.line_to(pt(19.0, 7.0));
            false
        }
        "close" | "x" => {
            p.move_to(pt(6.0, 6.0));
            p.line_to(pt(18.0, 18.0));
            p.move_to(pt(18.0, 6.0));
            p.line_to(pt(6.0, 18.0));
            false
        }
        "plus" => {
            p.move_to(pt(12.0, 5.0));
            p.line_to(pt(12.0, 19.0));
            p.move_to(pt(5.0, 12.0));
            p.line_to(pt(19.0, 12.0));
            false
        }
        "minus" => {
            p.move_to(pt(5.0, 12.0));
            p.line_to(pt(19.0, 12.0));
            false
        }
        "arrow_left" => {
            p.move_to(pt(18.0, 12.0));
            p.line_to(pt(6.0, 12.0));
            p.move_to(pt(11.0, 7.0));
            p.line_to(pt(6.0, 12.0));
            p.line_to(pt(11.0, 17.0));
            false
        }
        "arrow_right" => {
            p.move_to(pt(6.0, 12.0));
            p.line_to(pt(18.0, 12.0));
            p.move_to(pt(13.0, 7.0));
            p.line_to(pt(18.0, 12.0));
            p.line_to(pt(13.0, 17.0));
            false
        }
        "arrow_up" => {
            p.move_to(pt(12.0, 18.0));
            p.line_to(pt(12.0, 6.0));
            p.move_to(pt(7.0, 11.0));
            p.line_to(pt(12.0, 6.0));
            p.line_to(pt(17.0, 11.0));
            false
        }
        "arrow_down" => {
            p.move_to(pt(12.0, 6.0));
            p.line_to(pt(12.0, 18.0));
            p.move_to(pt(7.0, 13.0));
            p.line_to(pt(12.0, 18.0));
            p.line_to(pt(17.0, 13.0));
            false
        }
        "home" => {
            p.move_to(pt(4.0, 11.5));
            p.line_to(pt(12.0, 4.5));
            p.line_to(pt(20.0, 11.5));
            p.move_to(pt(6.5, 10.0));
            p.line_to(pt(6.5, 19.5));
            p.line_to(pt(17.5, 19.5));
            p.line_to(pt(17.5, 10.0));
            false
        }
        "shield" => {
            p.move_to(pt(12.0, 3.5));
            p.line_to(pt(19.5, 6.5));
            p.line_to(pt(18.2, 14.0));
            p.line_to(pt(12.0, 20.5));
            p.line_to(pt(5.8, 14.0));
            p.line_to(pt(4.5, 6.5));
            p.close();
            false
        }
        "star" => {
            let spikes = 5usize;
            for i in 0..(spikes * 2) {
                let a = -TAU * 0.25 + i as f32 * (TAU / (spikes * 2) as f32);
                let r = if i % 2 == 0 { 8.8 } else { 3.9 };
                let v = pt(12.0 + cos(a) * r, 12.2 + sin(a) * r);
                if i == 0 { p.move_to(v); } else { p.line_to(v); }
            }
            p.close();
            true
        }
        "heart" => {
            p.move_to(pt(12.0, 19.8));
            p.line_to(pt(4.6, 12.4));
            p.line_to(pt(4.5, 8.2));
            p.line_to(pt(7.2, 5.4));
            p.line_to(pt(10.4, 5.8));
            p.line_to(pt(12.0, 8.0));
            p.line_to(pt(13.6, 5.8));
            p.line_to(pt(16.8, 5.4));
            p.line_to(pt(19.5, 8.2));
            p.line_to(pt(19.4, 12.4));
            p.close();
            true
        }
        "settings" | "gear" => {
            let teeth = 8usize;
            for i in 0..(teeth * 2) {
                let a = i as f32 * (TAU / (teeth * 2) as f32);
                let r = if i % 2 == 0 { 8.5 } else { 6.2 };
                let v = pt(12.0 + cos(a) * r, 12.0 + sin(a) * r);
                if i == 0 { p.move_to(v); } else { p.line_to(v); }
            }
            p.close();
            false
        }
        "volume" | "sound" => {
            p.move_to(pt(4.5, 9.5));
            p.line_to(pt(8.5, 9.5));
            p.line_to(pt(13.0, 5.5));
            p.line_to(pt(13.0, 18.5));
            p.line_to(pt(8.5, 14.5));
            p.line_to(pt(4.5, 14.5));
            p.close();
            p.move_to(pt(16.0, 9.0));
            p.line_to(pt(17.5, 12.0));
            p.line_to(pt(16.0, 15.0));
            p.move_to(pt(18.5, 6.5));
            p.line_to(pt(20.5, 12.0));
            p.line_to(pt(18.5, 17.5));
            false
        }
        "mute" => {
            p.move_to(pt(4.5, 9.5));
            p.line_to(pt(8.5, 9.5));
            p.line_to(pt(13.0, 5.5));
            p.line_to(pt(13.0, 18.5));
            p.line_to(pt(8.5, 14.5));
            p.line_to(pt(4.5, 14.5));
            p.close();
            p.move_to(pt(16.0, 9.0));
            p.line_to(pt(20.5, 15.0));
            p.move_to(pt(20.5, 9.0));
            p.line_to(pt(16.0, 15.0));
            false
        }
        "warning" | "alert" => {
            p.move_to(pt(12.0, 4.0));
            p.line_to(pt(20.5, 19.5));
            p.line_to(pt(3.5, 19.5));
            p.close();
            p.move_to(pt(12.0, 9.5));
            p.line_to(pt(12.0, 14.5));
            p.move_to(pt(12.0, 16.5));
            p.line_to(pt(12.0, 17.5));
            false
        }
        "info" => {
            add_circle(&mut p, 12.0, 12.0, 8.2, 16, &pt);
            p.move_to(pt(12.0, 10.5));
            p.line_to(pt(12.0, 16.5));
            p.move_to(pt(12.0, 7.2));
            p.line_to(pt(12.0, 8.0));
            false
        }
        "search" => {
            add_circle(&mut p, 10.5, 10.5, 5.5, 14, &pt);
            p.move_to(pt(14.6, 14.6));
            p.line_to(pt(19.5, 19.5));
            false
        }
        "coin" => {
            add_circle(&mut p, 12.0, 12.0, 7.8, 16, &pt);
            p.move_to(pt(12.0, 7.5));
            p.line_to(pt(12.0, 16.5));
            false
        }
        "clock" => {
            add_circle(&mut p, 12.0, 12.0, 8.2, 16, &pt);
            p.move_to(pt(12.0, 7.0));
            p.line_to(pt(12.0, 12.0));
            p.line_to(pt(15.8, 14.2));
            false
        }
        "lock" => {
            add_rect(&mut p, pt(6.0, 11.0), pt(18.0, 19.5));
            p.move_to(pt(8.5, 11.0));
            p.line_to(pt(8.5, 7.5));
            p.line_to(pt(12.0, 5.0));
            p.line_to(pt(15.5, 7.5));
            p.line_to(pt(15.5, 11.0));
            false
        }
        _ => return None,
    };
    Some((p, filled))
}

fn add_rect(p: &mut Path, a: Vec2, b: Vec2) {
    p.move_to(a);
    p.line_to(Vec2::new(b.x, a.y));
    p.line_to(b);
    p.line_to(Vec2::new(a.x, b.y));
    p.close();
}

fn add_circle(p: &mut Path, cx: f32, cy: f32, r: f32, segs: usize, pt: &dyn Fn(f32, f32) -> Vec2) {
    for i in 0..segs {
        let a = i as f32 * (TAU / segs as f32);
        let v = pt(cx + cos(a) * r, cy + sin(a) * r);
        if i == 0 { p.move_to(v); } else { p.line_to(v); }
    }
    p.close();
}
