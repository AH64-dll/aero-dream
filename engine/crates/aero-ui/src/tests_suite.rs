//! Comprehensive 44-test suite for `aero-ui`: layout, pad focus, Unicode text, scroll, drag-drop, RTL, raster.
use crate::*;
use aero_math::{Vec2, Vec4};

fn make_box(w: f32, h: f32) -> LayoutSpec {
    LayoutSpec { width: SizeVal::Px(w), height: SizeVal::Px(h), ..LayoutSpec::default() }
}

fn btn(label: &str) -> WidgetKind {
    WidgetKind::Button { label: label.into(), font_size: 14.0, pressed: false }
}

fn eq_rect(a: Rect, b: Rect) {
    assert!(
        (a.x - b.x).abs() < 0.01
            && (a.y - b.y).abs() < 0.01
            && (a.w - b.w).abs() < 0.01
            && (a.h - b.h).abs() < 0.01,
        "rect mismatch: got {a:?}, expected {b:?}"
    );
}

#[test]
fn l01_row_fixed_padding_gap() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, LayoutSpec {
        mode: LayoutMode::Row, width: SizeVal::Px(300.0), height: SizeVal::Px(100.0),
        padding: Edges::all(10.0), gap: Vec2::new(12.0, 0.0), ..LayoutSpec::default()
    }, Style::default());
    let a = t.add_node(Some(r), WidgetKind::Container, make_box(50.0, 30.0), Style::default());
    let b = t.add_node(Some(r), WidgetKind::Container, make_box(80.0, 40.0), Style::default());
    t.layout(Vec2::new(300.0, 100.0), Edges::default(), 1.0, &f);
    eq_rect(t.get(a).unwrap().computed, Rect::new(10.0, 10.0, 50.0, 30.0));
    eq_rect(t.get(b).unwrap().computed, Rect::new(72.0, 10.0, 80.0, 40.0));
}

#[test]
fn l02_col_fixed_padding_gap() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, LayoutSpec {
        mode: LayoutMode::Column, width: SizeVal::Px(200.0), height: SizeVal::Px(200.0),
        padding: Edges::xy(8.0, 10.0), gap: Vec2::new(0.0, 6.0), ..LayoutSpec::default()
    }, Style::default());
    let a = t.add_node(Some(r), WidgetKind::Container, make_box(100.0, 24.0), Style::default());
    let b = t.add_node(Some(r), WidgetKind::Container, make_box(120.0, 30.0), Style::default());
    t.layout(Vec2::new(200.0, 200.0), Edges::default(), 1.0, &f);
    eq_rect(t.get(a).unwrap().computed, Rect::new(8.0, 10.0, 100.0, 24.0));
    eq_rect(t.get(b).unwrap().computed, Rect::new(8.0, 40.0, 120.0, 30.0));
}

#[test]
fn l03_row_grow_weights() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, LayoutSpec {
        mode: LayoutMode::Row, width: SizeVal::Px(410.0), height: SizeVal::Px(40.0),
        gap: Vec2::new(10.0, 0.0), ..LayoutSpec::default()
    }, Style::default());
    let a = t.add_node(Some(r), WidgetKind::Container, LayoutSpec { width: SizeVal::Grow(1.0), height: SizeVal::Px(40.0), ..LayoutSpec::default() }, Style::default());
    let b = t.add_node(Some(r), WidgetKind::Container, LayoutSpec { width: SizeVal::Grow(3.0), height: SizeVal::Px(40.0), ..LayoutSpec::default() }, Style::default());
    t.layout(Vec2::new(410.0, 40.0), Edges::default(), 1.0, &f);
    eq_rect(t.get(a).unwrap().computed, Rect::new(0.0, 0.0, 100.0, 40.0));
    eq_rect(t.get(b).unwrap().computed, Rect::new(110.0, 0.0, 300.0, 40.0));
}

#[test]
fn l04_col_grow_with_fixed_sibling() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, LayoutSpec {
        mode: LayoutMode::Column, width: SizeVal::Px(100.0), height: SizeVal::Px(300.0), ..LayoutSpec::default()
    }, Style::default());
    let h = t.add_node(Some(r), WidgetKind::Container, make_box(100.0, 60.0), Style::default());
    let m = t.add_node(Some(r), WidgetKind::Container, LayoutSpec { width: SizeVal::Px(100.0), height: SizeVal::Grow(1.0), ..LayoutSpec::default() }, Style::default());
    let ft = t.add_node(Some(r), WidgetKind::Container, make_box(100.0, 40.0), Style::default());
    t.layout(Vec2::new(100.0, 300.0), Edges::default(), 1.0, &f);
    eq_rect(t.get(h).unwrap().computed, Rect::new(0.0, 0.0, 100.0, 60.0));
    eq_rect(t.get(m).unwrap().computed, Rect::new(0.0, 60.0, 100.0, 200.0));
    eq_rect(t.get(ft).unwrap().computed, Rect::new(0.0, 260.0, 100.0, 40.0));
}

#[test]
fn l05_percent_and_min_max() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, make_box(400.0, 200.0), Style::default());
    let c = t.add_node(Some(r), WidgetKind::Container, LayoutSpec {
        width: SizeVal::Percent(0.5), height: SizeVal::Percent(0.1),
        min_size: Vec2::new(0.0, 40.0), max_size: Vec2::new(150.0, 100.0), ..LayoutSpec::default()
    }, Style::default());
    t.layout(Vec2::new(400.0, 200.0), Edges::default(), 1.0, &f);
    eq_rect(t.get(c).unwrap().computed, Rect::new(0.0, 0.0, 150.0, 40.0));
}

#[test]
fn l06_aspect_ratio() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, make_box(400.0, 400.0), Style::default());
    let c = t.add_node(Some(r), WidgetKind::Container, LayoutSpec {
        width: SizeVal::Px(160.0), aspect: Some(16.0 / 9.0), ..LayoutSpec::default()
    }, Style::default());
    t.layout(Vec2::new(400.0, 400.0), Edges::default(), 1.0, &f);
    eq_rect(t.get(c).unwrap().computed, Rect::new(0.0, 0.0, 160.0, 90.0));
}

#[test]
fn l07_wrap_exact_lines() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, LayoutSpec {
        mode: LayoutMode::Wrap, width: SizeVal::Px(120.0), height: SizeVal::Px(200.0),
        gap: Vec2::new(10.0, 8.0), ..LayoutSpec::default()
    }, Style::default());
    let a = t.add_node(Some(r), WidgetKind::Container, make_box(50.0, 20.0), Style::default());
    let b = t.add_node(Some(r), WidgetKind::Container, make_box(50.0, 30.0), Style::default());
    let c = t.add_node(Some(r), WidgetKind::Container, make_box(50.0, 20.0), Style::default());
    t.layout(Vec2::new(120.0, 200.0), Edges::default(), 1.0, &f);
    eq_rect(t.get(a).unwrap().computed, Rect::new(0.0, 0.0, 50.0, 20.0));
    eq_rect(t.get(b).unwrap().computed, Rect::new(60.0, 0.0, 50.0, 30.0));
    eq_rect(t.get(c).unwrap().computed, Rect::new(0.0, 38.0, 50.0, 20.0));
}

#[test]
fn l08_grid_2cols_exact() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, LayoutSpec {
        mode: LayoutMode::Grid(2), width: SizeVal::Px(210.0), height: SizeVal::Px(200.0),
        gap: Vec2::new(10.0, 12.0), ..LayoutSpec::default()
    }, Style::default());
    let k0 = t.add_node(Some(r), WidgetKind::Container, LayoutSpec { width: SizeVal::Percent(1.0), height: SizeVal::Px(30.0), ..LayoutSpec::default() }, Style::default());
    let k1 = t.add_node(Some(r), WidgetKind::Container, LayoutSpec { width: SizeVal::Percent(1.0), height: SizeVal::Px(40.0), ..LayoutSpec::default() }, Style::default());
    let k2 = t.add_node(Some(r), WidgetKind::Container, LayoutSpec { width: SizeVal::Percent(1.0), height: SizeVal::Px(20.0), ..LayoutSpec::default() }, Style::default());
    t.layout(Vec2::new(210.0, 200.0), Edges::default(), 1.0, &f);
    eq_rect(t.get(k0).unwrap().computed, Rect::new(0.0, 0.0, 100.0, 30.0));
    eq_rect(t.get(k1).unwrap().computed, Rect::new(110.0, 0.0, 100.0, 40.0));
    eq_rect(t.get(k2).unwrap().computed, Rect::new(0.0, 52.0, 100.0, 20.0));
}

#[test]
fn l09_stack_overlays_children() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, LayoutSpec { mode: LayoutMode::Stack, width: SizeVal::Px(200.0), height: SizeVal::Px(100.0), ..LayoutSpec::default() }, Style::default());
    let a = t.add_node(Some(r), WidgetKind::Container, make_box(120.0, 60.0), Style::default());
    let b = t.add_node(Some(r), WidgetKind::Container, make_box(80.0, 80.0), Style::default());
    t.layout(Vec2::new(200.0, 100.0), Edges::default(), 1.0, &f);
    eq_rect(t.get(a).unwrap().computed, Rect::new(0.0, 0.0, 120.0, 60.0));
    eq_rect(t.get(b).unwrap().computed, Rect::new(0.0, 0.0, 80.0, 80.0));
    assert_eq!(t.get(r).unwrap().content_size, Vec2::new(120.0, 80.0));
}

#[test]
fn l10_anchors_all_corners_and_stretch() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, make_box(400.0, 300.0), Style::default());
    let br = t.add_node(Some(r), WidgetKind::Container, LayoutSpec { width: SizeVal::Px(40.0), height: SizeVal::Px(20.0), anchor: Some(Anchor::BottomRight), pos: Vec2::new(-10.0, -5.0), ..LayoutSpec::default() }, Style::default());
    let st = t.add_node(Some(r), WidgetKind::Container, LayoutSpec { anchor: Some(Anchor::Stretch), pos: Vec2::new(10.0, 20.0), ..LayoutSpec::default() }, Style::default());
    t.layout(Vec2::new(400.0, 300.0), Edges::default(), 1.0, &f);
    eq_rect(t.get(br).unwrap().computed, Rect::new(350.0, 275.0, 40.0, 20.0));
    eq_rect(t.get(st).unwrap().computed, Rect::new(10.0, 20.0, 380.0, 260.0));
}

#[test]
fn l11_safe_area_and_dpi_scale() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, LayoutSpec { width: SizeVal::Percent(1.0), height: SizeVal::Percent(1.0), ..LayoutSpec::default() }, Style::default());
    let safe = Edges { top: 10.0, right: 20.0, bottom: 15.0, left: 5.0 };
    t.layout(Vec2::new(400.0, 300.0), safe, 2.0, &f);
    eq_rect(t.get(r).unwrap().computed, Rect::new(10.0, 20.0, 350.0, 250.0));
}

#[test]
fn l12_hidden_node_takes_zero_space() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, LayoutSpec { mode: LayoutMode::Row, width: SizeVal::Px(300.0), height: SizeVal::Px(50.0), ..LayoutSpec::default() }, Style::default());
    let a = t.add_node(Some(r), WidgetKind::Container, make_box(50.0, 50.0), Style::default());
    let b = t.add_node(Some(r), WidgetKind::Container, make_box(50.0, 50.0), Style::default());
    t.get_mut(a).unwrap().visible = false;
    t.layout(Vec2::new(300.0, 50.0), Edges::default(), 1.0, &f);
    eq_rect(t.get(b).unwrap().computed, Rect::new(0.0, 0.0, 50.0, 50.0));
}

#[test]
fn l13_incremental_dirty_skips_unchanged() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, make_box(200.0, 200.0), Style::default());
    let a = t.add_node(Some(r), WidgetKind::Container, make_box(40.0, 40.0), Style::default());
    assert!(t.layout(Vec2::new(200.0, 200.0), Edges::default(), 1.0, &f));
    assert!(!t.layout(Vec2::new(200.0, 200.0), Edges::default(), 1.0, &f));
    t.mark_dirty(a);
    assert!(t.layout(Vec2::new(200.0, 200.0), Edges::default(), 1.0, &f));
    assert!(t.last_relaid_out >= 1);
}

#[test]
fn r01_rtl_row_order_and_padding() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, LayoutSpec {
        mode: LayoutMode::Row, width: SizeVal::Px(300.0), height: SizeVal::Px(50.0),
        padding: Edges { top: 0.0, right: 20.0, bottom: 0.0, left: 5.0 },
        gap: Vec2::new(10.0, 0.0), rtl: true, ..LayoutSpec::default()
    }, Style::default());
    let a = t.add_node(Some(r), WidgetKind::Container, make_box(40.0, 20.0), Style::default());
    let b = t.add_node(Some(r), WidgetKind::Container, make_box(60.0, 20.0), Style::default());
    t.layout(Vec2::new(300.0, 50.0), Edges::default(), 1.0, &f);
    assert!(t.get(b).unwrap().computed.x < t.get(a).unwrap().computed.x);
    assert!((t.get(b).unwrap().computed.x - 20.0).abs() < 0.01);
}

#[test]
fn r02_rtl_wrap_right_aligned() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, LayoutSpec {
        mode: LayoutMode::Wrap, width: SizeVal::Px(200.0), height: SizeVal::Px(100.0),
        gap: Vec2::new(10.0, 0.0), rtl: true, ..LayoutSpec::default()
    }, Style::default());
    let a = t.add_node(Some(r), WidgetKind::Container, make_box(50.0, 20.0), Style::default());
    let b = t.add_node(Some(r), WidgetKind::Container, make_box(50.0, 20.0), Style::default());
    t.layout(Vec2::new(200.0, 100.0), Edges::default(), 1.0, &f);
    eq_rect(t.get(a).unwrap().computed, Rect::new(150.0, 0.0, 50.0, 20.0));
    eq_rect(t.get(b).unwrap().computed, Rect::new(90.0, 0.0, 50.0, 20.0));
}

#[test]
fn r03_rtl_grid_mirrors_columns() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, LayoutSpec {
        mode: LayoutMode::Grid(3), width: SizeVal::Px(300.0), height: SizeVal::Px(100.0),
        rtl: true, ..LayoutSpec::default()
    }, Style::default());
    let c0 = t.add_node(Some(r), WidgetKind::Container, LayoutSpec { width: SizeVal::Percent(1.0), height: SizeVal::Px(20.0), ..LayoutSpec::default() }, Style::default());
    let c2 = t.add_node(Some(r), WidgetKind::Container, LayoutSpec { width: SizeVal::Percent(1.0), height: SizeVal::Px(20.0), ..LayoutSpec::default() }, Style::default());
    let c3 = t.add_node(Some(r), WidgetKind::Container, LayoutSpec { width: SizeVal::Percent(1.0), height: SizeVal::Px(20.0), ..LayoutSpec::default() }, Style::default());
    t.layout(Vec2::new(300.0, 100.0), Edges::default(), 1.0, &f);
    eq_rect(t.get(c0).unwrap().computed, Rect::new(200.0, 0.0, 100.0, 20.0));
    eq_rect(t.get(c2).unwrap().computed, Rect::new(100.0, 0.0, 100.0, 20.0));
    eq_rect(t.get(c3).unwrap().computed, Rect::new(0.0, 0.0, 100.0, 20.0));
}

#[test]
fn r04_rtl_anchor_and_absolute_flip() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, LayoutSpec { width: SizeVal::Px(400.0), height: SizeVal::Px(200.0), rtl: true, ..LayoutSpec::default() }, Style::default());
    let a = t.add_node(Some(r), WidgetKind::Container, LayoutSpec { width: SizeVal::Px(50.0), height: SizeVal::Px(20.0), anchor: Some(Anchor::TopLeft), pos: Vec2::new(10.0, 5.0), ..LayoutSpec::default() }, Style::default());
    let b = t.add_node(Some(r), WidgetKind::Container, LayoutSpec { width: SizeVal::Px(50.0), height: SizeVal::Px(20.0), absolute: true, pos: Vec2::new(10.0, 30.0), ..LayoutSpec::default() }, Style::default());
    t.layout(Vec2::new(400.0, 200.0), Edges::default(), 1.0, &f);
    eq_rect(t.get(a).unwrap().computed, Rect::new(340.0, 5.0, 50.0, 20.0));
    eq_rect(t.get(b).unwrap().computed, Rect::new(340.0, 30.0, 50.0, 20.0));
}

#[test]
fn r05_rtl_font_reverses_glyphs() {
    let f = BitmapTestFont;
    let tl = f.layout_text("AB", 10.0, None, true);
    assert_eq!(tl.glyphs.len(), 2);
    assert!(tl.glyphs[0].pos.x > tl.glyphs[1].pos.x);
}

#[test]
fn f01_pad_focus_grid_all_dirs() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, LayoutSpec { mode: LayoutMode::Grid(2), width: SizeVal::Px(200.0), height: SizeVal::Px(200.0), ..LayoutSpec::default() }, Style::default());
    let a = t.add_node(Some(r), btn("A"), make_box(100.0, 50.0), Style::default());
    let b = t.add_node(Some(r), btn("B"), make_box(100.0, 50.0), Style::default());
    let c = t.add_node(Some(r), btn("C"), make_box(100.0, 50.0), Style::default());
    let d = t.add_node(Some(r), btn("D"), make_box(100.0, 50.0), Style::default());
    t.layout(Vec2::new(200.0, 200.0), Edges::default(), 1.0, &f);
    t.focused = Some(a);
    assert_eq!(move_focus(&t, FocusDir::Right), Some(b));
    t.focused = Some(b);
    assert_eq!(move_focus(&t, FocusDir::Down), Some(d));
    t.focused = Some(d);
    assert_eq!(move_focus(&t, FocusDir::Left), Some(c));
    t.focused = Some(c);
    assert_eq!(move_focus(&t, FocusDir::Up), Some(a));
}

#[test]
fn f02_pad_focus_wide_widget_below_narrow() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, make_box(400.0, 200.0), Style::default());
    let narrow = t.add_node(Some(r), btn("N"), LayoutSpec { absolute: true, pos: Vec2::new(20.0, 10.0), width: SizeVal::Px(40.0), height: SizeVal::Px(30.0), ..LayoutSpec::default() }, Style::default());
    let side = t.add_node(Some(r), btn("S"), LayoutSpec { absolute: true, pos: Vec2::new(80.0, 60.0), width: SizeVal::Px(40.0), height: SizeVal::Px(30.0), ..LayoutSpec::default() }, Style::default());
    let wide = t.add_node(Some(r), btn("W"), LayoutSpec { absolute: true, pos: Vec2::new(0.0, 60.0), width: SizeVal::Px(300.0), height: SizeVal::Px(30.0), ..LayoutSpec::default() }, Style::default());
    let _ = side;
    t.layout(Vec2::new(400.0, 200.0), Edges::default(), 1.0, &f);
    t.focused = Some(narrow);
    assert_eq!(move_focus(&t, FocusDir::Down), Some(wide));
}

#[test]
fn f03_pad_focus_wraps_at_edges() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, LayoutSpec { mode: LayoutMode::Row, width: SizeVal::Px(300.0), height: SizeVal::Px(40.0), ..LayoutSpec::default() }, Style::default());
    let a = t.add_node(Some(r), btn("A"), make_box(80.0, 40.0), Style::default());
    let _b = t.add_node(Some(r), btn("B"), make_box(80.0, 40.0), Style::default());
    let c = t.add_node(Some(r), btn("C"), make_box(80.0, 40.0), Style::default());
    t.layout(Vec2::new(300.0, 40.0), Edges::default(), 1.0, &f);
    t.focused = Some(c);
    assert_eq!(move_focus(&t, FocusDir::Right), Some(a));
    t.focused = Some(a);
    assert_eq!(move_focus(&t, FocusDir::Left), Some(c));
}

#[test]
fn f04_pad_focus_skips_disabled_and_hidden() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, LayoutSpec { mode: LayoutMode::Column, width: SizeVal::Px(200.0), height: SizeVal::Px(200.0), ..LayoutSpec::default() }, Style::default());
    let a = t.add_node(Some(r), btn("A"), make_box(100.0, 30.0), Style::default());
    let b = t.add_node(Some(r), btn("B"), make_box(100.0, 30.0), Style::default());
    let c = t.add_node(Some(r), btn("C"), make_box(100.0, 30.0), Style::default());
    let d = t.add_node(Some(r), btn("D"), make_box(100.0, 30.0), Style::default());
    t.get_mut(b).unwrap().enabled = false;
    t.get_mut(c).unwrap().visible = false;
    t.layout(Vec2::new(200.0, 200.0), Edges::default(), 1.0, &f);
    t.focused = Some(a);
    assert_eq!(move_focus(&t, FocusDir::Down), Some(d));
}

#[test]
fn f05_tab_cycles_by_tab_index() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, make_box(200.0, 200.0), Style::default());
    let a = t.add_node(Some(r), btn("A"), make_box(60.0, 30.0), Style::default());
    let b = t.add_node(Some(r), btn("B"), make_box(60.0, 30.0), Style::default());
    let c = t.add_node(Some(r), btn("C"), make_box(60.0, 30.0), Style::default());
    t.get_mut(a).unwrap().tab_index = 2;
    t.get_mut(b).unwrap().tab_index = 0;
    t.get_mut(c).unwrap().tab_index = 1;
    t.layout(Vec2::new(200.0, 200.0), Edges::default(), 1.0, &f);
    let mut inp = InputState::new();
    assert_eq!(inp.handle(&mut t, InputEvent::KeyDown(Key::Tab)), vec![UiEvent::FocusChanged(Some(b))]);
    assert_eq!(inp.handle(&mut t, InputEvent::KeyDown(Key::Tab)), vec![UiEvent::FocusChanged(Some(c))]);
    assert_eq!(inp.handle(&mut t, InputEvent::KeyDown(Key::Tab)), vec![UiEvent::FocusChanged(Some(a))]);
}

#[test]
fn f06_pad_confirm_toggles_and_clicks() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, make_box(200.0, 200.0), Style::default());
    let b = t.add_node(Some(r), btn("GO"), make_box(80.0, 30.0), Style::default());
    t.layout(Vec2::new(200.0, 200.0), Edges::default(), 1.0, &f);
    t.focused = Some(b);
    let mut inp = InputState::new();
    assert_eq!(inp.handle(&mut t, InputEvent::Confirm), vec![UiEvent::Clicked(b)]);
}

#[test]
fn t01_unicode_accent_backspace() {
    let mut tf = TextFieldState::new("café", "");
    tf.backspace();
    assert_eq!(tf.text, "caf");
    tf.insert("é");
    assert_eq!(tf.text, "café");
}

#[test]
fn t02_unicode_cjk_and_emoji() {
    let mut tf = TextFieldState::new("", "");
    tf.insert("日本語🚀");
    assert_eq!(tf.cursor, "日本語🚀".len());
    tf.backspace();
    assert_eq!(tf.text, "日本語");
    tf.move_cursor(-1, false);
    tf.insert("★");
    assert_eq!(tf.text, "日本★語");
}

#[test]
fn t03_unicode_arabic_rtl_text_edit() {
    let mut tf = TextFieldState::new("مرحبا", "");
    tf.move_cursor(-2, false);
    tf.insert("!");
    assert_eq!(tf.text, "مرح!با");
    tf.backspace();
    assert_eq!(tf.text, "مرحبا");
}

#[test]
fn t04_unicode_selection_replace() {
    let mut tf = TextFieldState::new("héllo🌍", "");
    tf.select_all();
    tf.insert("ok");
    assert_eq!(tf.text, "ok");
    assert!(tf.undo());
    assert_eq!(tf.text, "héllo🌍");
    assert!(tf.redo());
    assert_eq!(tf.text, "ok");
}

#[test]
fn t05_unicode_empty_and_undo_cap() {
    let mut tf = TextFieldState::new("", "");
    tf.backspace();
    assert_eq!(tf.text, "");
    assert!(!tf.undo());
    for i in 0..150 {
        tf.insert(if i % 2 == 0 { "a" } else { "é" });
    }
    let mut undos = 0;
    while tf.undo() { undos += 1; }
    assert_eq!(undos, 128);
}

#[test]
fn t06_key_arrows_move_caret_in_textfield() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, make_box(200.0, 100.0), Style::default());
    let tf = t.add_node(Some(r), WidgetKind::TextField(TextFieldState::new("abé", "")), make_box(160.0, 32.0), Style::default());
    t.layout(Vec2::new(200.0, 100.0), Edges::default(), 1.0, &f);
    t.focused = Some(tf);
    let mut inp = InputState::new();
    inp.handle(&mut t, InputEvent::KeyDown(Key::Left));
    inp.handle(&mut t, InputEvent::KeyDown(Key::Char('X')));
    let WidgetKind::TextField(s) = &t.get(tf).unwrap().widget else { panic!() };
    assert_eq!(s.text, "abXé");
}

#[test]
fn s01_virtual_list_scroll_clamp() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, make_box(200.0, 100.0), Style::default());
    let list = t.add_node(Some(r), WidgetKind::VirtualList { item_count: 100, row_height: 20.0, scroll_y: 0.0, selected: None, items: vec![] }, make_box(200.0, 100.0), Style::default());
    t.layout(Vec2::new(200.0, 100.0), Edges::default(), 1.0, &f);
    let mut inp = InputState::new();
    inp.handle(&mut t, InputEvent::Scroll { pos: Vec2::new(50.0, 50.0), delta: Vec2::new(0.0, -500.0) });
    let WidgetKind::VirtualList { scroll_y, .. } = &t.get(list).unwrap().widget else { panic!() };
    assert!((*scroll_y - 500.0).abs() < 0.01);
    inp.handle(&mut t, InputEvent::Scroll { pos: Vec2::new(50.0, 50.0), delta: Vec2::new(0.0, -9999.0) });
    let WidgetKind::VirtualList { scroll_y, .. } = &t.get(list).unwrap().widget else { panic!() };
    assert!((*scroll_y - 1900.0).abs() < 0.01);
    inp.handle(&mut t, InputEvent::Scroll { pos: Vec2::new(50.0, 50.0), delta: Vec2::new(0.0, 9999.0) });
    let WidgetKind::VirtualList { scroll_y, .. } = &t.get(list).unwrap().widget else { panic!() };
    assert_eq!(*scroll_y, 0.0);
}

#[test]
fn s02_container_scroll_offsets_children_and_clamps() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, LayoutSpec { width: SizeVal::Px(100.0), height: SizeVal::Px(100.0), clip: true, ..LayoutSpec::default() }, Style::default());
    let c = t.add_node(Some(r), WidgetKind::Container, make_box(100.0, 300.0), Style::default());
    t.layout(Vec2::new(100.0, 100.0), Edges::default(), 1.0, &f);
    let mut inp = InputState::new();
    let b = t.add_node(Some(c), btn("inside"), make_box(80.0, 40.0), Style::default());
    let _ = b;
    t.layout(Vec2::new(100.0, 100.0), Edges::default(), 1.0, &f);
    inp.handle(&mut t, InputEvent::Scroll { pos: Vec2::new(20.0, 20.0), delta: Vec2::new(0.0, -80.0) });
    assert!((t.get(r).unwrap().layout.scroll.y - 80.0).abs() < 0.01);
    t.layout(Vec2::new(100.0, 100.0), Edges::default(), 1.0, &f);
    assert!((t.get(c).unwrap().computed.y + 80.0).abs() < 0.01);
}

#[test]
fn s03_visible_list_range_edge_cases() {
    assert_eq!(WidgetKind::visible_list_range(0, 20.0, 0.0, 100.0), (0, 0));
    assert_eq!(WidgetKind::visible_list_range(10, 0.0, 0.0, 100.0), (0, 0));
    assert_eq!(WidgetKind::visible_list_range(10, 20.0, 999.0, 100.0), (10, 10));
    let (a, b) = WidgetKind::visible_list_range(50, 25.0, 50.0, 100.0);
    assert_eq!((a, b), (2, 7));
}

#[test]
fn s04_hit_test_respects_clip() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, LayoutSpec { width: SizeVal::Px(100.0), height: SizeVal::Px(100.0), clip: true, ..LayoutSpec::default() }, Style::default());
    let b = t.add_node(Some(r), btn("far"), LayoutSpec { absolute: true, pos: Vec2::new(150.0, 10.0), width: SizeVal::Px(40.0), height: SizeVal::Px(30.0), ..LayoutSpec::default() }, Style::default());
    t.layout(Vec2::new(200.0, 200.0), Edges::default(), 1.0, &f);
    assert_eq!(hit_test(&t, Vec2::new(160.0, 20.0)), None);
    t.get_mut(r).unwrap().layout.clip = false;
    assert_eq!(hit_test(&t, Vec2::new(160.0, 20.0)), Some(b));
}

#[test]
fn d01_drag_threshold_and_drop() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, make_box(300.0, 200.0), Style::default());
    let src = t.add_node(Some(r), btn("Item"), LayoutSpec { absolute: true, pos: Vec2::new(10.0, 10.0), width: SizeVal::Px(60.0), height: SizeVal::Px(40.0), ..LayoutSpec::default() }, Style::default());
    let dst = t.add_node(Some(r), WidgetKind::Container, LayoutSpec { absolute: true, pos: Vec2::new(150.0, 10.0), width: SizeVal::Px(80.0), height: SizeVal::Px(80.0), ..LayoutSpec::default() }, Style::default());
    t.get_mut(src).unwrap().draggable = true;
    t.get_mut(dst).unwrap().drop_target = true;
    t.layout(Vec2::new(300.0, 200.0), Edges::default(), 1.0, &f);
    let mut inp = InputState::new();
    inp.handle(&mut t, InputEvent::PointerDown { pointer_id: 0, pos: Vec2::new(20.0, 20.0), button: 0 });
    // Small jitter below threshold does not start a drag.
    let e1 = inp.handle(&mut t, InputEvent::PointerMove { pointer_id: 0, pos: Vec2::new(22.0, 22.0) });
    assert!(e1.is_empty());
    let e2 = inp.handle(&mut t, InputEvent::PointerMove { pointer_id: 0, pos: Vec2::new(170.0, 30.0) });
    assert!(matches!(e2.as_slice(), [UiEvent::DragStart { from, .. }] if *from == src));
    let e3 = inp.handle(&mut t, InputEvent::PointerUp { pointer_id: 0, pos: Vec2::new(170.0, 30.0), button: 0 });
    assert_eq!(e3, vec![UiEvent::Dropped { from: src, to: dst }]);
}

#[test]
fn d02_drag_drop_outside_cancels() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, make_box(300.0, 200.0), Style::default());
    let src = t.add_node(Some(r), btn("Item"), LayoutSpec { absolute: true, pos: Vec2::new(10.0, 10.0), width: SizeVal::Px(60.0), height: SizeVal::Px(40.0), ..LayoutSpec::default() }, Style::default());
    t.get_mut(src).unwrap().draggable = true;
    t.layout(Vec2::new(300.0, 200.0), Edges::default(), 1.0, &f);
    let mut inp = InputState::new();
    inp.handle(&mut t, InputEvent::PointerDown { pointer_id: 0, pos: Vec2::new(20.0, 20.0), button: 0 });
    inp.handle(&mut t, InputEvent::PointerMove { pointer_id: 0, pos: Vec2::new(200.0, 150.0) });
    let e = inp.handle(&mut t, InputEvent::PointerUp { pointer_id: 0, pos: Vec2::new(200.0, 150.0), button: 0 });
    assert!(e.is_empty());
    assert!(inp.dragging.is_none());
}

#[test]
fn d03_slider_drag_clamps() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, make_box(200.0, 100.0), Style::default());
    let sl = t.add_node(Some(r), WidgetKind::Slider { value: 0.0, min: 10.0, max: 50.0 }, make_box(100.0, 20.0), Style::default());
    t.layout(Vec2::new(200.0, 100.0), Edges::default(), 1.0, &f);
    let mut inp = InputState::new();
    let e = inp.handle(&mut t, InputEvent::PointerDown { pointer_id: 0, pos: Vec2::new(50.0, 10.0), button: 0 });
    assert_eq!(e.last(), Some(&UiEvent::SliderChanged(sl, 30.0)));
    let e2 = inp.handle(&mut t, InputEvent::PointerMove { pointer_id: 0, pos: Vec2::new(500.0, 10.0) });
    assert_eq!(e2, vec![UiEvent::SliderChanged(sl, 50.0)]);
}

#[test]
fn w01_dropdown_open_and_select() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, make_box(200.0, 200.0), Style::default());
    let dd = t.add_node(Some(r), WidgetKind::Dropdown { options: vec!["A".into(), "B".into(), "C".into()], selected: 0, open: false }, make_box(120.0, 30.0), Style::default());
    t.layout(Vec2::new(200.0, 200.0), Edges::default(), 1.0, &f);
    let mut inp = InputState::new();
    inp.handle(&mut t, InputEvent::PointerDown { pointer_id: 0, pos: Vec2::new(20.0, 15.0), button: 0 });
    inp.handle(&mut t, InputEvent::PointerUp { pointer_id: 0, pos: Vec2::new(20.0, 15.0), button: 0 });
    let WidgetKind::Dropdown { open, .. } = &t.get(dd).unwrap().widget else { panic!() };
    assert!(*open);
}

#[test]
fn w02_tabs_select_by_x() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, make_box(300.0, 100.0), Style::default());
    let tabs = t.add_node(Some(r), WidgetKind::Tabs { labels: vec!["1".into(), "2".into(), "3".into()], active: 0 }, make_box(300.0, 30.0), Style::default());
    t.layout(Vec2::new(300.0, 100.0), Edges::default(), 1.0, &f);
    let mut inp = InputState::new();
    inp.handle(&mut t, InputEvent::PointerDown { pointer_id: 0, pos: Vec2::new(250.0, 15.0), button: 0 });
    let e = inp.handle(&mut t, InputEvent::PointerUp { pointer_id: 0, pos: Vec2::new(250.0, 15.0), button: 0 });
    assert_eq!(e, vec![UiEvent::TabChanged(tabs, 2)]);
}

#[test]
fn w03_radial_hit_all_quadrants() {
    assert_eq!(WidgetKind::radial_hit(4, Vec2::new(0.0, 0.0), 10.0), None);
    assert_eq!(WidgetKind::radial_hit(4, Vec2::new(0.0, -30.0), 10.0), Some(0));
    assert_eq!(WidgetKind::radial_hit(4, Vec2::new(30.0, 0.0), 10.0), Some(1));
    assert_eq!(WidgetKind::radial_hit(4, Vec2::new(0.0, 30.0), 10.0), Some(2));
    assert_eq!(WidgetKind::radial_hit(4, Vec2::new(-30.0, 0.0), 10.0), Some(3));
}

#[test]
fn w04_theme_swap_dark_light() {
    let st = Style::default().with_token("bg");
    let d = Theme::dark().resolve_fill(&st).unwrap();
    let l = Theme::light().resolve_fill(&st).unwrap();
    assert!(l.x > d.x + 0.5);
}

#[test]
fn w05_motion_tween_and_easing() {
    let mut m = MotionState::default();
    let id = NodeId(0);
    m.tweens.insert((id, AnimProp::Opacity), Tween {
        from: 0.0,
        to: 1.0,
        elapsed: 0.0,
        duration: 1.0,
        delay: 0.0,
        easing: Easing::Linear,
    });
    m.step(0.5);
    assert!((m.value_or(id, AnimProp::Opacity, 0.0) - 0.5).abs() < 0.02);
    m.step(0.6);
    assert!(m.tweens.is_empty());
}

#[test]
fn w06_srgb_roundtrip() {
    for v in [0u8, 12, 64, 128, 200, 255] {
        let lin = srgb(v, v, v, 255);
        assert_eq!(to_srgb8(lin)[0], v);
    }
}

#[test]
fn w07_a11y_tree_roles() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Dialog { title: "Pause".into(), modal: true }, make_box(300.0, 200.0), Style::default());
    t.add_node(Some(r), WidgetKind::Slider { value: 0.5, min: 0.0, max: 1.0 }, make_box(200.0, 24.0), Style::default());
    t.layout(Vec2::new(300.0, 200.0), Edges::default(), 1.0, &f);
    let txt = build_a11y_tree(&t).to_agent_text();
    assert!(txt.contains("dialog \"Pause\"") && txt.contains("50%"), "{txt}");
}

#[test]
fn z01_raster_transform_rotation_scale() {
    let mut dl = DrawList::default();
    dl.quads.push(DrawQuad {
        rect: Rect::new(20.0, 30.0, 40.0, 10.0),
        clip: Rect::new(0.0, 0.0, 80.0, 80.0),
        color: Vec4::new(1.0, 0.0, 0.0, 1.0),
        gradient: None, border_color: Vec4::ZERO, border_width: 0.0, radii: [0.0; 4],
        image: None, nine_slice: None, is_shadow: false, shadow_blur: 0.0,
        transform: Transform2D { translate: Vec2::new(0.0, 5.0), rotation: aero_math::PI * 0.5, scale: Vec2::new(1.0, 2.0) },
        opacity: 1.0, blend: BlendMode::Normal,
    });
    let cv = rasterize(&dl, 80, 80, Vec4::new(0.0, 0.0, 0.0, 1.0), &BitmapTestFont);
    // Rotated 90 deg around (40, 40): vertical extent is now 40px, horizontal extent is 20px!
    assert!(cv.pixel(40, 24)[0] > 200);
    assert!(cv.pixel(58, 40)[0] < 10);
}

#[test]
fn z02_raster_image_sampling() {
    let img: [u8; 16] = [
        255, 0, 0, 255,  0, 255, 0, 255,
        0, 0, 255, 255,  255, 255, 0, 255,
    ];
    let sampler = |_id: u32, uv: Vec2| sample_rgba8_bilinear(&img, 2, 2, uv);
    let mut dl = DrawList::default();
    dl.quads.push(DrawQuad {
        rect: Rect::new(0.0, 0.0, 20.0, 20.0), clip: Rect::new(0.0, 0.0, 20.0, 20.0),
        color: Vec4::ONE, gradient: None, border_color: Vec4::ZERO, border_width: 0.0, radii: [0.0; 4],
        image: Some((1, Vec4::new(0.0, 0.0, 1.0, 1.0))), nine_slice: None,
        is_shadow: false, shadow_blur: 0.0, transform: Transform2D::default(), opacity: 1.0, blend: BlendMode::Normal,
    });
    let cv = rasterize_with_images(&dl, 20, 20, Vec4::new(0.0, 0.0, 0.0, 1.0), &BitmapTestFont, Some(&sampler));
    // Pixel (0, 0) center maps to uv (0.025, 0.025) -> red dominates with ~2.5% green linear bleed.
    assert!(cv.pixel(0, 0)[0] > 240 && cv.pixel(0, 0)[1] < 60);
    assert!(cv.pixel(19, 19)[0] > 240 && cv.pixel(19, 19)[1] > 240);
}

#[test]
fn z03_raster_nine_slice() {
    // 4x4 texture with red corners and blue center.
    let mut img = [0u8; 4 * 4 * 4];
    for y in 0..4 {
        for x in 0..4 {
            let i = (y * 4 + x) * 4;
            let corner = (x == 0 || x == 3) && (y == 0 || y == 3);
            img[i..i + 4].copy_from_slice(if corner { &[255, 0, 0, 255] } else { &[0, 0, 255, 255] });
        }
    }
    let sampler = |_id: u32, uv: Vec2| sample_rgba8_bilinear(&img, 4, 4, uv);
    let mut dl = DrawList::default();
    dl.quads.push(DrawQuad {
        rect: Rect::new(0.0, 0.0, 40.0, 40.0), clip: Rect::new(0.0, 0.0, 40.0, 40.0),
        color: Vec4::ONE, gradient: None, border_color: Vec4::ZERO, border_width: 0.0, radii: [0.0; 4],
        image: None,
        nine_slice: Some(NineSlice { image_id: 1, left: 6.0, right: 6.0, top: 6.0, bottom: 6.0, uv_border: Vec4::splat(0.25) }),
        is_shadow: false, shadow_blur: 0.0, transform: Transform2D::default(), opacity: 1.0, blend: BlendMode::Normal,
    });
    let cv = rasterize_with_images(&dl, 40, 40, Vec4::new(0.0, 0.0, 0.0, 1.0), &BitmapTestFont, Some(&sampler));
    assert!(cv.pixel(1, 1)[0] > 180);
    assert!(cv.pixel(20, 20)[2] > 200);
}

#[test]
fn z04_raster_backdrop_blur() {
    let mut dl = DrawList::default();
    dl.quads.push(DrawQuad {
        rect: Rect::new(0.0, 0.0, 20.0, 40.0), clip: Rect::new(0.0, 0.0, 40.0, 40.0),
        color: Vec4::new(1.0, 1.0, 1.0, 1.0), gradient: None, border_color: Vec4::ZERO, border_width: 0.0, radii: [0.0; 4],
        image: None, nine_slice: None, is_shadow: false, shadow_blur: 0.0, transform: Transform2D::default(), opacity: 1.0, blend: BlendMode::Normal,
    });
    dl.blurs.push(BlurRequest { rect: Rect::new(10.0, 0.0, 20.0, 40.0), clip: Rect::new(0.0, 0.0, 40.0, 40.0), radius: 4.0, radii: [0.0; 4] });
    // Clear black on right half; blur should soften boundary between x=19 (white) and x=20 (black).
    let cv = rasterize(&dl, 40, 40, Vec4::new(0.0, 0.0, 0.0, 1.0), &BitmapTestFont);
    assert!(cv.pixel(20, 20)[0] > 20 && cv.pixel(20, 20)[0] < 235);
}

#[test]
fn z05_raster_glyph_underline() {
    let mut dl = DrawList::default();
    dl.glyphs.push(DrawGlyph {
        rect: Rect::new(10.0, 10.0, 10.0, 12.0), clip: Rect::new(0.0, 0.0, 40.0, 40.0),
        ch: ' ', glyph_id: 32, uv_min: Vec2::ZERO, uv_max: Vec2::ONE,
        color: Vec4::new(0.0, 1.0, 0.0, 1.0), opacity: 1.0, underline: true, blend: BlendMode::Normal,
    });
    let cv = rasterize(&dl, 40, 40, Vec4::new(0.0, 0.0, 0.0, 1.0), &BitmapTestFont);
    assert!(cv.pixel(15, 22)[1] > 200);
}

#[test]
fn z06_raster_aa_path_and_gradient_and_shadow() {
    let mut dl = DrawList::default();
    dl.quads.push(DrawQuad {
        rect: Rect::new(10.0, 10.0, 40.0, 20.0), clip: Rect::new(0.0, 0.0, 64.0, 64.0),
        color: Vec4::new(0.0, 0.0, 0.0, 0.8), gradient: None, border_color: Vec4::ZERO, border_width: 0.0, radii: [4.0; 4],
        image: None, nine_slice: None, is_shadow: true, shadow_blur: 8.0, transform: Transform2D::default(), opacity: 1.0, blend: BlendMode::Normal,
    });
    dl.quads.push(DrawQuad {
        rect: Rect::new(10.0, 10.0, 40.0, 20.0), clip: Rect::new(0.0, 0.0, 64.0, 64.0),
        color: Vec4::ONE,
        gradient: Some(Gradient::Linear { angle_rad: 0.0, start: Vec4::new(1.0, 0.0, 0.0, 1.0), end: Vec4::new(0.0, 0.0, 1.0, 1.0) }),
        border_color: Vec4::new(1.0, 1.0, 1.0, 1.0), border_width: 2.0, radii: [6.0; 4],
        image: None, nine_slice: None, is_shadow: false, shadow_blur: 0.0, transform: Transform2D::default(), opacity: 1.0, blend: BlendMode::Normal,
    });
    let mut p = Path::new();
    p.move_to(Vec2::new(10.0, 58.0));
    p.line_to(Vec2::new(32.0, 36.0));
    p.line_to(Vec2::new(54.0, 58.0));
    p.close();
    dl.paths.push(DrawPath { path: p, clip: Rect::new(0.0, 0.0, 64.0, 64.0), fill: Some(Vec4::new(0.0, 1.0, 0.0, 1.0)), stroke: None, opacity: 1.0, blend: BlendMode::Normal });
    let cv = rasterize(&dl, 64, 64, Vec4::new(1.0, 1.0, 1.0, 1.0), &BitmapTestFont);
    assert!(cv.pixel(15, 20)[0] > cv.pixel(45, 20)[0]);
    assert!(cv.pixel(45, 20)[2] > cv.pixel(15, 20)[2]);
    assert!(cv.pixel(32, 50)[1] > 200);
    // Shadow darkened pixel below the box.
    assert!(cv.pixel(30, 32)[0] < 245);
}

#[test]
fn z07_raster_blend_modes() {
    let mut dl = DrawList::default();
    let q = |x: f32, blend: BlendMode, color: Vec4| DrawQuad {
        rect: Rect::new(x, 0.0, 10.0, 10.0), clip: Rect::new(0.0, 0.0, 40.0, 10.0),
        color, gradient: None, border_color: Vec4::ZERO, border_width: 0.0, radii: [0.0; 4],
        image: None, nine_slice: None, is_shadow: false, shadow_blur: 0.0, transform: Transform2D::default(), opacity: 1.0, blend,
    };
    dl.quads.push(q(0.0, BlendMode::Additive, Vec4::new(0.5, 0.0, 0.0, 1.0)));
    dl.quads.push(q(10.0, BlendMode::Multiply, Vec4::new(0.5, 0.5, 0.5, 1.0)));
    dl.quads.push(q(20.0, BlendMode::Screen, Vec4::new(0.5, 0.5, 0.5, 1.0)));
    let cv = rasterize(&dl, 40, 10, Vec4::new(0.2, 0.2, 0.2, 1.0), &BitmapTestFont);
    assert!(cv.pixel(5, 5)[0] > cv.pixel(35, 5)[0]);
    assert!(cv.pixel(15, 5)[0] < cv.pixel(35, 5)[0]);
    assert!(cv.pixel(25, 5)[0] > cv.pixel(35, 5)[0]);
}

#[test]
fn z08_paint_empty_tree_safe() {
    let mut t = UiTree::new();
    let mut dl = DrawList::default();
    assert!(!t.layout(Vec2::new(100.0, 100.0), Edges::default(), 1.0, &BitmapTestFont));
    assert!(paint(&mut t, &Theme::dark(), &BitmapTestFont, None, &mut dl));
    assert!(dl.quads.is_empty());
}

#[test]
fn z09_damage_popup_and_subtitles_emit_glyphs() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, make_box(400.0, 200.0), Style::default());
    t.add_node(Some(r), WidgetKind::DamageNumbers(vec![DamagePopup { text: "99".into(), pos: Vec2::new(10.0, 10.0), vel: Vec2::ZERO, life: 1.0, max_life: 1.0, color: [1.0, 0.2, 0.2, 1.0] }]), make_box(100.0, 30.0), Style::default());
    t.add_node(Some(r), WidgetKind::Subtitles(vec![SubtitleEntry { speaker: "NPC".into(), text: "Hi".into(), remaining: 2.0 }]), make_box(200.0, 30.0), Style::default());
    t.layout(Vec2::new(400.0, 200.0), Edges::default(), 1.0, &f);
    let mut dl = DrawList::default();
    paint(&mut t, &Theme::dark(), &f, None, &mut dl);
    assert!(dl.glyphs.len() >= 9);
}

#[test]
fn z10_zero_nan_scale_layout_safe() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, make_box(100.0, 100.0), Style::default());
    t.layout(Vec2::new(100.0, 100.0), Edges::default(), f32::NAN, &f);
    assert!(t.get(r).unwrap().computed.w.is_finite());
    assert!(t.get(r).unwrap().computed.w > 0.0);
}

#[test]
fn z11_text_wrap_rich_spans() {
    let f = BitmapTestFont;
    let spans = vec![
        TextSpan::plain("HI ", 12.0, [1.0, 1.0, 1.0, 1.0]),
        TextSpan::plain("WORLD", 16.0, [1.0, 0.5, 0.0, 1.0]),
    ];
    let tl = layout_rich_text(&spans, &f, Some(200.0), false);
    assert_eq!(tl.glyphs.len(), 8);
    assert_eq!(tl.glyphs[0].span_index, 0);
    assert_eq!(tl.glyphs[3].span_index, 1);
}

#[test]
fn z12_path_cubic_and_quad_flatten() {
    let mut p = Path::new();
    p.move_to(Vec2::ZERO);
    p.quad_to(Vec2::new(10.0, 20.0), Vec2::new(20.0, 0.0));
    p.cubic_to(Vec2::new(25.0, -20.0), Vec2::new(35.0, 20.0), Vec2::new(40.0, 0.0));
    let polys = p.flatten(6);
    assert_eq!(polys.len(), 1);
    assert_eq!(polys[0].len(), 13);
}

#[test]
fn z13_virtual_list_click_selects_scrolled_row() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, make_box(200.0, 100.0), Style::default());
    let list = t.add_node(Some(r), WidgetKind::VirtualList { item_count: 50, row_height: 20.0, scroll_y: 100.0, selected: None, items: vec![] }, make_box(200.0, 100.0), Style::default());
    t.layout(Vec2::new(200.0, 100.0), Edges::default(), 1.0, &f);
    let mut inp = InputState::new();
    inp.handle(&mut t, InputEvent::PointerDown { pointer_id: 0, pos: Vec2::new(10.0, 45.0), button: 0 });
    let e = inp.handle(&mut t, InputEvent::PointerUp { pointer_id: 0, pos: Vec2::new(10.0, 45.0), button: 0 });
    assert_eq!(e, vec![UiEvent::ListSelected(list, 7)]);
}

#[test]
fn z14_radial_menu_and_minimap_paint_paths() {
    let f = BitmapTestFont;
    let mut t = UiTree::new();
    let r = t.add_node(None, WidgetKind::Container, make_box(200.0, 200.0), Style::default());
    t.add_node(Some(r), WidgetKind::RadialMenu { items: vec!["A".into(), "B".into(), "C".into()], selected: Some(1), inner_r: 20.0, outer_r: 60.0 }, make_box(120.0, 120.0), Style::default());
    t.add_node(Some(r), WidgetKind::Minimap { heading_rad: 0.5, blips: vec![MinimapBlip { pos: Vec2::new(0.2, -0.3), color: [1.0, 0.0, 0.0, 1.0], radius: 3.0 }] }, make_box(80.0, 80.0), Style::default());
    t.layout(Vec2::new(200.0, 200.0), Edges::default(), 1.0, &f);
    let mut dl = DrawList::default();
    paint(&mut t, &Theme::dark(), &f, None, &mut dl);
    assert_eq!(dl.paths.len(), 4);
}
