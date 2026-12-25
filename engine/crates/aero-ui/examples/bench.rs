use aero_math::Vec2;
use aero_ui::*;
use std::time::Instant;

fn main() {
    let font = BitmapTestFont;
    let theme = Theme::dark();
    let mut tree = UiTree::new();
    let root = tree.add_node(
        None,
        WidgetKind::Container,
        LayoutSpec {
            mode: LayoutMode::Column,
            width: SizeVal::Px(1280.0),
            height: SizeVal::Px(720.0),
            gap: Vec2::new(0.0, 4.0),
            ..LayoutSpec::default()
        },
        Style::default().with_token("bg"),
    );
    let items: Vec<String> = (0..10_000).map(|i| format!("Row #{i}")).collect();
    tree.add_node(
        Some(root),
        WidgetKind::VirtualList {
            item_count: items.len(),
            row_height: 24.0,
            scroll_y: 2400.0,
            selected: Some(105),
            items,
        },
        LayoutSpec { height: SizeVal::Px(400.0), ..LayoutSpec::default() },
        Style::default().with_token("surface"),
    );
    for k in 0..20 {
        tree.add_node(
            Some(root),
            WidgetKind::Button { label: format!("Item {k}"), font_size: 14.0, pressed: false },
            LayoutSpec { height: SizeVal::Px(28.0), ..LayoutSpec::default() },
            Style::default().with_token("surface").with_radius(4.0),
        );
    }
    let vp = Vec2::new(1280.0, 720.0);
    let t0 = Instant::now();
    tree.layout(vp, Edges::default(), 1.0, &font);
    let first_us = t0.elapsed().as_secs_f64() * 1e6;
    let mut dl = DrawList::default();
    let t1 = Instant::now();
    paint(&mut tree, &theme, &font, None, &mut dl);
    let paint_us = t1.elapsed().as_secs_f64() * 1e6;
    let t2 = Instant::now();
    for _ in 0..1000 {
        tree.layout(vp, Edges::default(), 1.0, &font);
        paint(&mut tree, &theme, &font, None, &mut dl);
    }
    let noop_ns = t2.elapsed().as_secs_f64() * 1e9 / 1000.0;
    println!(
        "aero-ui: 10k virtual list + 20 buttons -> layout {first_us:.1} us, paint {paint_us:.1} us ({} quads, {} glyphs), unchanged {noop_ns:.1} ns",
        dl.quads.len(),
        dl.glyphs.len()
    );
}
