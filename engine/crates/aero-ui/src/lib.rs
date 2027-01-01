//! Retained UI layout, styling, widgets, input, motion, paths, accessibility, and software rasterizer.
//!
//! ```no_run
//! use aero_math::Vec2;
//! use aero_ui::*;
//! let mut tree = UiTree::new();
//! let root = tree.add_node(None, WidgetKind::Container, LayoutSpec::default(), Style::default().with_token("bg"));
//! ```
pub mod a11y;
pub mod acts;
pub mod draw;
pub mod font_face;
pub mod icons;
pub mod input;
mod key_names;
pub mod layout;
pub mod motion;
pub mod paint;
pub mod panels;
pub mod raster;
pub mod text;
pub mod theme;
pub mod ui_bind;
pub mod ui_doc;
pub mod ui_system;
pub mod widgets;
pub mod world;

pub use a11y::{A11yNode, A11yTree, Role};
pub use acts::Did;
pub use draw::{BlurRequest, DrawGlyph, DrawList, DrawPath, DrawQuad, Path, PathCmd, Rect};
pub use font_face::{has_arabic, AeroFont};
pub use icons::{build_icon, ICON_NAMES};
pub use input::{hit_test, move_focus, FocusDir, InputEvent, InputState, Key, UiEvent};
pub use layout::{Anchor, Edges, LayoutMode, LayoutSpec, NodeId, SizeVal, UiNode, UiTree};
pub use motion::{AnimProp, Easing, MotionState, Spring, TextEffect, Transition, Tween};
pub use paint::{build_a11y_tree, paint};
pub use raster::{rasterize, rasterize_with_images, sample_rgba8_bilinear, Canvas, ImageSampler};
pub use text::{layout_rich_text, BitmapTestFont, FontProvider, ShapedGlyph, TextAlign, TextLayout, TextSpan};
pub use theme::{srgb, to_srgb8, BlendMode, Color, Focus, Gradient, NineSlice, Shadow, Style, Theme, Transform2D};
pub use ui_bind::{ActionMap, BindingState};
pub use ui_doc::{parse_ui, UiDoc, UiNodeDoc, UiNodeKind, UiParseError, UiProps, UiScreenDoc, UiSize};
pub use ui_system::UiSystem;
pub use widgets::{DamagePopup, MinimapBlip, SubtitleEntry, TextFieldState, WidgetKind};
pub use world::WorldPanel;

#[cfg(test)]
mod tests_suite;
#[cfg(test)]
mod tests_ui_system;

#[cfg(test)]
mod tests {
    use super::*;
    use aero_math::{Quat, Vec2, Vec3, Vec4};

    #[test]
    fn incremental_layout_and_rtl_and_safe_area() {
        let font = BitmapTestFont;
        let mut tree = UiTree::new();
        let root_l = LayoutSpec {
            mode: LayoutMode::Row,
            width: SizeVal::Percent(1.0),
            height: SizeVal::Percent(1.0),
            padding: Edges::all(10.0),
            gap: Vec2::new(8.0, 0.0),
            rtl: true,
            ..LayoutSpec::default()
        };
        let root = tree.add_node(None, WidgetKind::Container, root_l, Style::default());
        let a = tree.add_node(Some(root), WidgetKind::Button { label: "A".into(), font_size: 16.0, pressed: false }, LayoutSpec { width: SizeVal::Px(100.0), height: SizeVal::Px(40.0), ..LayoutSpec::default() }, Style::default());
        let b = tree.add_node(Some(root), WidgetKind::Button { label: "B".into(), font_size: 16.0, pressed: false }, LayoutSpec { width: SizeVal::Px(100.0), height: SizeVal::Px(40.0), ..LayoutSpec::default() }, Style::default());
        let vp = Vec2::new(800.0, 600.0);
        let safe = Edges { top: 20.0, right: 10.0, bottom: 20.0, left: 10.0 };
        assert!(tree.layout(vp, safe, 1.0, &font));
        assert!(tree.last_relaid_out == 3);
        // Unchanged tree costs zero work.
        assert!(!tree.layout(vp, safe, 1.0, &font));
        assert_eq!(tree.last_relaid_out, 0);
        // RTL puts B to the left of A inside the row.
        assert!(tree.get(b).unwrap().computed.x < tree.get(a).unwrap().computed.x);
        let mut dl = DrawList::default();
        assert!(paint(&mut tree, &Theme::dark(), &font, None, &mut dl));
        assert!(!paint(&mut tree, &Theme::dark(), &font, None, &mut dl));
    }

    #[test]
    fn widgets_input_focus_undo_and_virtual_list() {
        let font = BitmapTestFont;
        let mut tree = UiTree::new();
        let root = tree.add_node(None, WidgetKind::Container, LayoutSpec { width: SizeVal::Px(400.0), height: SizeVal::Px(300.0), gap: Vec2::new(0.0, 8.0), ..LayoutSpec::default() }, Style::default());
        let tog = tree.add_node(Some(root), WidgetKind::Toggle { label: "Mute".into(), checked: false }, LayoutSpec { height: SizeVal::Px(30.0), ..LayoutSpec::default() }, Style::default());
        let tf = tree.add_node(Some(root), WidgetKind::TextField(TextFieldState::new("hi", "name")), LayoutSpec { height: SizeVal::Px(32.0), ..LayoutSpec::default() }, Style::default());
        let list = tree.add_node(Some(root), WidgetKind::VirtualList { item_count: 10_000, row_height: 24.0, scroll_y: 1200.0, selected: None, items: Vec::new() }, LayoutSpec { height: SizeVal::Px(120.0), ..LayoutSpec::default() }, Style::default());
        tree.layout(Vec2::new(400.0, 300.0), Edges::default(), 1.0, &font);

        let mut inp = InputState::new();
        let evs = inp.handle(&mut tree, InputEvent::FocusMove(FocusDir::Down));
        assert_eq!(evs, vec![UiEvent::FocusChanged(Some(tog))]);
        let evs2 = inp.handle(&mut tree, InputEvent::Confirm);
        assert_eq!(evs2, vec![UiEvent::Toggled(tog, true)]);
        let evs3 = inp.handle(&mut tree, InputEvent::FocusMove(FocusDir::Down));
        assert_eq!(evs3, vec![UiEvent::FocusChanged(Some(tf))]);
        inp.handle(&mut tree, InputEvent::KeyDown(Key::Char('!')));
        assert_eq!(match &tree.get(tf).unwrap().widget { WidgetKind::TextField(s) => s.text.as_str(), _ => "" }, "hi!");
        inp.handle(&mut tree, InputEvent::KeyDown(Key::Undo));
        assert_eq!(match &tree.get(tf).unwrap().widget { WidgetKind::TextField(s) => s.text.as_str(), _ => "" }, "hi");
        // Wrap-around directional focus always lands on a focusable node.
        let _ = inp.handle(&mut tree, InputEvent::FocusMove(FocusDir::Down));
        let _ = inp.handle(&mut tree, InputEvent::FocusMove(FocusDir::Down));
        assert!(tree.focused.is_some());
        let (f0, f1) = WidgetKind::visible_list_range(10_000, 24.0, 1200.0, 120.0);
        assert!(f1 - f0 <= 8 && f0 == 50);
        assert_eq!(WidgetKind::radial_hit(4, Vec2::new(30.0, 0.0), 10.0), Some(1));
        let _ = list;
        let a11y = build_a11y_tree(&tree).to_agent_text();
        assert!(a11y.contains("toggle \"Mute\"") && a11y.contains("[on]"), "{a11y}");
    }

    #[test]
    fn motion_paths_world_panel_and_rasterizer() {
        let mut s = Spring::new(0.0, 200.0, 20.0);
        s.target = 100.0;
        for _ in 0..120 {
            s.step(1.0 / 60.0);
        }
        assert!((s.value - 100.0).abs() < 1.0);
        let mut p1 = Path::new();
        p1.move_to(Vec2::new(10.0, 10.0));
        p1.line_to(Vec2::new(50.0, 10.0));
        p1.line_to(Vec2::new(50.0, 50.0));
        p1.close();
        let trimmed = p1.trim(0.0, 0.5);
        assert!(!trimmed.cmds.is_empty());
        let mut p2 = Path::new();
        p2.move_to(Vec2::new(0.0, 0.0));
        p2.line_to(Vec2::new(60.0, 60.0));
        let morphed = p1.morph(&p2, 0.5, 16);
        assert_eq!(morphed.cmds.len(), 16);

        let panel = WorldPanel::new(Vec3::new(0.0, 1.5, -2.0), Quat::IDENTITY, Vec2::new(2.0, 1.0), Vec2::new(1000.0, 500.0));
        let ray = aero_math::Ray { origin: Vec3::new(0.0, 1.5, 0.0), direction: Vec3::new(0.0, 0.0, -1.0) };
        let (_, px) = panel.intersect_ray(ray).expect("panel hit");
        assert!((px.x - 500.0).abs() < 1e-2 && (px.y - 250.0).abs() < 1e-2);

        let mut tree = UiTree::new();
        let r = tree.add_node(
            None,
            WidgetKind::Button { label: "PLAY".into(), font_size: 16.0, pressed: false },
            LayoutSpec { width: SizeVal::Px(120.0), height: SizeVal::Px(48.0), anchor: Some(Anchor::Center), ..LayoutSpec::default() },
            Style::default().with_fill(Vec4::new(0.2, 0.5, 0.9, 1.0)).with_radius(8.0),
        );
        let font = BitmapTestFont;
        tree.layout(Vec2::new(160.0, 80.0), Edges::default(), 1.0, &font);
        let mut dl = DrawList::default();
        paint(&mut tree, &Theme::dark(), &font, None, &mut dl);
        let canvas = rasterize(&dl, 160, 80, Vec4::new(0.0, 0.0, 0.0, 1.0), &font);
        assert_eq!(canvas.pixel(0, 0), [0, 0, 0, 255]);
        assert!(canvas.pixel(80, 40)[2] > 100);
        let _ = r;
    }
}
