//! Live `entity.component.field` world binding, smooth value interpolation, and `UiTree` builder.
use crate::layout::{Edges, LayoutMode, LayoutSpec, NodeId, SizeVal, UiTree};
use crate::motion::MotionState;
use crate::text::TextSpan;
use crate::theme::{srgb, Shadow, Style};
use crate::ui_doc::{UiNodeDoc, UiNodeKind, UiScreenDoc, UiSize};
use crate::widgets::WidgetKind;
use aero_math::{Vec2, Vec4};
use aero_world::{Value, World};
use std::collections::BTreeMap;

/// Smoothly animated numeric bindings keyed by `"entity.component.field"`.
#[derive(Clone, Debug, Default)]
pub struct BindingState {
    pub smooth: BTreeMap<String, f32>,
    pub raw_num: BTreeMap<String, f32>,
    pub raw_text: BTreeMap<String, String>,
    pub raw_bool: BTreeMap<String, bool>,
}

impl BindingState {
    /// Read a binding path from `world`, falling back to literal parsing if numeric.
    pub fn read_num(&self, expr: &str, default: f32) -> f32 {
        if expr.is_empty() {
            return default;
        }
        if let Ok(v) = expr.parse::<f32>() {
            return v;
        }
        self.smooth.get(expr).copied().or_else(|| self.raw_num.get(expr).copied()).unwrap_or(default)
    }

    pub fn read_text(&self, expr: &str) -> Option<&str> {
        self.raw_text.get(expr).map(String::as_str)
    }

    pub fn read_bool(&self, expr: &str, default: bool) -> bool {
        self.raw_bool.get(expr).copied().unwrap_or(default)
    }

    /// Resolve every referenced binding path in `screen` against `world` and smooth numeric values.
    pub fn sync(&mut self, screen: &UiScreenDoc, world: &World, dt: f32) -> bool {
        let mut paths = Vec::new();
        collect_paths(&screen.children, &mut paths);
        let k = (1.0 - (-10.0 * dt.max(0.0)).exp()).clamp(0.0, 1.0);
        let mut changed = false;
        for path in paths {
            let Some(val) = lookup_world(world, &path) else { continue };
            match val {
                Value::F32(x) => changed |= self.update_num(&path, x, k),
                Value::I32(x) => changed |= self.update_num(&path, x as f32, k),
                Value::U32(x) => changed |= self.update_num(&path, x as f32, k),
                Value::Bool(b) => {
                    let prev = self.raw_bool.insert(path.clone(), b);
                    changed |= prev != Some(b);
                }
                Value::Text(t) => {
                    let txt = world.texts.get(t).to_string();
                    if self.raw_text.get(&path).map(String::as_str) != Some(txt.as_str()) {
                        self.raw_text.insert(path, txt);
                        changed = true;
                    }
                }
                Value::Vec2(v) => changed |= self.update_num(&path, v.x, k),
                Value::Vec3(v) => changed |= self.update_num(&path, v.length(), k),
                Value::Vec4(v) => changed |= self.update_num(&path, v.x, k),
                _ => {}
            }
        }
        changed
    }

    fn update_num(&mut self, path: &str, target: f32, k: f32) -> bool {
        self.raw_num.insert(path.to_string(), target);
        let prev = self.smooth.get(path).copied().unwrap_or(target);
        let next = if (target - prev).abs() < 0.02 || k >= 0.99 {
            target
        } else {
            prev + (target - prev) * k
        };
        let moved = (next - prev).abs() > 1e-4;
        self.smooth.insert(path.to_string(), next);
        let s_txt = if next.fract().abs() < 0.05 { format!("{next:.0}") } else { format!("{next:.1}") };
        self.raw_text.insert(path.to_string(), s_txt);
        moved
    }
}

fn collect_paths(nodes: &[UiNodeDoc], out: &mut Vec<String>) {
    for n in nodes {
        for p in [&n.props.bind, &n.props.value, &n.props.max] {
            if p.contains('.') && !out.contains(p) {
                out.push(p.clone());
            }
        }
        collect_paths(&n.children, out);
    }
}

fn lookup_world(world: &World, path: &str) -> Option<Value> {
    let mut parts = path.split('.');
    let entity_name = parts.next()?;
    let comp = parts.next()?;
    let field = parts.next()?;
    let entity = world.names().get(entity_name).copied()?;
    world.get(entity, comp, field).ok()
}

/// Maps retained `NodeId` to declared `does=` event name and optional label.
#[derive(Clone, Debug, Default)]
pub struct ActionMap {
    pub events: BTreeMap<NodeId, String>,
    pub labels: BTreeMap<NodeId, String>,
}

/// Build a full `UiTree` from a parsed `UiScreenDoc` and current `BindingState`.
pub fn build_screen_tree(
    screen: &UiScreenDoc,
    binds: &BindingState,
    error_banner: Option<&str>,
    opacity: f32,
    slide_y: f32,
    font_scale: f32,
) -> (UiTree, ActionMap) {
    let mut tree = UiTree::new();
    let mut actions = ActionMap::default();
    let root_style = Style {
        fill: screen.bg,
        opacity: opacity.clamp(0.0, 1.0),
        ..Style::default()
    };
    let root_layout = LayoutSpec {
        mode: LayoutMode::Stack,
        width: SizeVal::Percent(1.0),
        height: SizeVal::Percent(1.0),
        pos: Vec2::new(0.0, slide_y),
        ..LayoutSpec::default()
    };
    let root = tree.add_node(None, WidgetKind::Container, root_layout, root_style);
    for child in &screen.children {
        add_doc_node(&mut tree, &mut actions, root, child, binds, font_scale);
    }
    if let Some(err) = error_banner {
        let banner = tree.add_node(
            Some(root),
            WidgetKind::Text {
                spans: vec![TextSpan::plain(err, 14.0 * font_scale, srgb(255, 226, 226, 255).to_array())],
                align: crate::text::TextAlign::Start,
                effect: None,
            },
            LayoutSpec {
                anchor: Some(crate::layout::Anchor::TopCenter),
                width: SizeVal::Percent(0.92),
                padding: Edges::xy(14.0, 8.0),
                pos: Vec2::new(0.0, 12.0),
                ..LayoutSpec::default()
            },
            Style::default()
                .with_fill(srgb(153, 27, 27, 235))
                .with_border(1.5, srgb(248, 113, 113, 255))
                .with_radius(8.0),
        );
        let _ = banner;
    }
    (tree, actions)
}

fn to_size(s: Option<UiSize>) -> SizeVal {
    match s {
        Some(UiSize::Auto) | None => SizeVal::Auto,
        Some(UiSize::Px(v)) => SizeVal::Px(v),
        Some(UiSize::Pct(v)) => SizeVal::Percent(v),
        Some(UiSize::Grow(v)) => SizeVal::Grow(v),
    }
}

fn add_doc_node(
    tree: &mut UiTree,
    actions: &mut ActionMap,
    parent: NodeId,
    doc: &UiNodeDoc,
    binds: &BindingState,
    font_scale: f32,
) -> NodeId {
    let p = &doc.props;
    let is_light = false;
    let text_col = p.color.unwrap_or_else(|| if is_light { srgb(15, 23, 42, 255) } else { srgb(241, 245, 249, 255) });
    let mut style = Style {
        fill: p.bg,
        border_color: p.border.unwrap_or(Vec4::ZERO),
        border_width: if p.border.is_some() { p.border_w.max(1.5) } else { p.border_w },
        radii: [p.radius; 4],
        backdrop_blur: p.blur,
        text_color: text_col,
        ..Style::default()
    };
    let auto_rtl = p.rtl || crate::font_face::has_arabic(&p.label) || crate::font_face::has_arabic(&p.prefix);
    let mut layout = LayoutSpec {
        mode: match doc.kind {
            UiNodeKind::Row => LayoutMode::Row,
            UiNodeKind::Stack => LayoutMode::Stack,
            _ => LayoutMode::Column,
        },
        width: to_size(p.width),
        height: to_size(p.height),
        padding: p.pad.unwrap_or_default(),
        gap: Vec2::new(p.gap, p.gap),
        anchor: p.anchor,
        rtl: auto_rtl,
        ..LayoutSpec::default()
    };
    if matches!(doc.kind, UiNodeKind::Panel) {
        if style.fill.is_none() {
            style.fill = Some(srgb(15, 23, 42, 224));
        }
        if style.border_width == 0.0 {
            style.border_color = srgb(100, 116, 139, 90);
            style.border_width = 1.0;
        }
        if p.radius == 0.0 {
            style.radii = [12.0; 4];
        }
        style.shadow = Some(Shadow {
            offset: Vec2::new(0.0, 8.0),
            blur: 18.0,
            spread: 0.0,
            color: srgb(2, 6, 23, 140),
        });
    }

    let widget = match doc.kind {
        UiNodeKind::Column | UiNodeKind::Row | UiNodeKind::Stack | UiNodeKind::Panel => WidgetKind::Container,
        UiNodeKind::Text => {
            let body = if !p.bind.is_empty() {
                let bound = binds.read_text(&p.bind).unwrap_or("0");
                format!("{}{}{}", p.prefix, bound, p.suffix)
            } else {
                p.label.clone()
            };
            let align = if p.align_center {
                crate::text::TextAlign::Center
            } else {
                crate::text::TextAlign::Start
            };
            WidgetKind::Text {
                spans: vec![TextSpan {
                    text: body,
                    size: p.size * font_scale,
                    color: text_col.to_array(),
                    bold: p.bold,
                    italic: false,
                    underline: false,
                }],
                align,
                effect: None,
            }
        }
        UiNodeKind::Bar => {
            let val = binds.read_num(&p.value, 60.0);
            let max = binds.read_num(&p.max, 100.0).max(0.001);
            if layout.height == SizeVal::Auto {
                layout.height = SizeVal::Px(22.0 * font_scale.max(1.0));
            }
            if layout.width == SizeVal::Auto {
                layout.width = SizeVal::Px(240.0);
            }
            if style.fill.is_none() {
                style.fill = Some(srgb(30, 41, 59, 225));
            }
            style.text_color = p.accent.or(p.color).unwrap_or_else(|| srgb(239, 68, 68, 255));
            style.radii = [p.radius.max(6.0); 4];
            WidgetKind::HealthBar { value: val, max, trail: val }
        }
        UiNodeKind::Button => {
            if layout.height == SizeVal::Auto {
                layout.height = SizeVal::Px((p.size * 2.4).max(40.0) * font_scale.min(1.35));
            }
            if layout.width == SizeVal::Auto {
                layout.width = SizeVal::Px(190.0 * font_scale.min(1.25));
            }
            if style.fill.is_none() {
                style.fill = Some(srgb(37, 99, 235, 240));
            }
            if style.radii[0] == 0.0 {
                style.radii = [p.radius.max(8.0); 4];
            }
            WidgetKind::Button { label: p.label.clone(), font_size: p.size * font_scale, pressed: false }
        }
        UiNodeKind::Toggle => {
            let checked = if !p.bind.is_empty() { binds.read_bool(&p.bind, p.checked) } else { p.checked };
            if layout.height == SizeVal::Auto {
                layout.height = SizeVal::Px(32.0 * font_scale.min(1.3));
            }
            WidgetKind::Toggle { label: p.label.clone(), checked }
        }
        UiNodeKind::Slider => {
            let val = if !p.bind.is_empty() {
                binds.read_num(&p.bind, p.slider_val)
            } else {
                p.slider_val
            };
            if layout.height == SizeVal::Auto {
                layout.height = SizeVal::Px(28.0 * font_scale.min(1.3));
            }
            if layout.width == SizeVal::Auto {
                layout.width = SizeVal::Px(220.0);
            }
            WidgetKind::Slider { value: val, min: p.min, max: p.max_num.max(p.min + 0.001) }
        }
        UiNodeKind::Image => {
            if layout.width == SizeVal::Auto {
                layout.width = SizeVal::Px(96.0);
            }
            if layout.height == SizeVal::Auto {
                layout.height = SizeVal::Px(96.0);
            }
            style.image = Some((p.image_id, Vec4::new(0.0, 0.0, 1.0, 1.0)));
            if style.fill.is_none() {
                style.fill = Some(srgb(51, 65, 85, 220));
            }
            WidgetKind::Container
        }
        UiNodeKind::List => {
            if layout.width == SizeVal::Auto {
                layout.width = SizeVal::Px(300.0);
            }
            if layout.height == SizeVal::Auto {
                layout.height = SizeVal::Px(220.0);
            }
            if style.fill.is_none() {
                style.fill = Some(srgb(15, 23, 42, 200));
            }
            style.border_color = srgb(71, 85, 105, 140);
            style.border_width = 1.0;
            style.radii = [p.radius.max(8.0); 4];
            WidgetKind::VirtualList {
                item_count: p.items.len(),
                row_height: p.row_h * font_scale.min(1.3),
                scroll_y: 0.0,
                selected: p.selected,
                items: p.items.clone(),
            }
        }
    };
    let id = tree.add_node(Some(parent), widget, layout, style);
    if let Some(n) = tree.get_mut(id) {
        n.label = if !p.label.is_empty() { p.label.clone() } else { p.id.clone() };
    }
    if !p.does.is_empty() {
        actions.events.insert(id, p.does.clone());
    }
    if !p.label.is_empty() {
        actions.labels.insert(id, p.label.clone());
    } else if !p.id.is_empty() {
        actions.labels.insert(id, p.id.clone());
    }
    for ch in &doc.children {
        add_doc_node(tree, actions, id, ch, binds, font_scale);
    }
    id
}

/// Apply smooth screen fade/slide offsets on the root node via `MotionState`.
pub fn apply_screen_transition(motion: &mut MotionState, _root: NodeId, alpha: &mut f32, slide: &mut f32, target_slide: f32, dt: f32, fade_s: f32) {
    let fade_rate = if fade_s > 0.01 { 1.0 / fade_s } else { 100.0 };
    *alpha = (*alpha + dt * fade_rate).clamp(0.0, 1.0);
    let k = (1.0 - (-12.0 * dt.max(0.0)).exp()).clamp(0.0, 1.0);
    *slide += (0.0 - *slide) * k;
    let _ = (motion, target_slide);
}
