//! Live `entity.component.field` world binding, smooth value interpolation, and `UiTree` builder.
use crate::layout::{Edges, LayoutMode, LayoutSpec, NodeId, SizeVal, UiTree};
use crate::motion::MotionState;
use crate::text::{TextAlign, TextSpan};
use crate::theme::{srgb, Gradient, NineSlice, Shadow, Style};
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
        // Most switches of the engine are numbers, 0 or 1.
        self.raw_bool.get(expr).copied().or_else(|| self.raw_num.get(expr).map(|n| *n != 0.0)).unwrap_or(default)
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
        for p in [&n.props.bind, &n.props.value, &n.props.max, &n.props.only_if] {
            let p = p.trim_start_matches('!');
            let p = p.split_once("==").map_or(p, |x| x.0);
            if p.contains('.') && !out.iter().any(|o| o == p) {
                out.push(p.to_string());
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
    // Each player sees how their own figure is doing.
    let own = if world.me > 0 { world.names().get(&format!("{entity_name}-p{}", world.me)) } else { None };
    let entity = own.or_else(|| world.names().get(entity_name)).copied()?;
    world.get(entity, comp, field).ok()
}

/// Maps retained `NodeId` to declared `does=` event name, label, and image asset names.
#[derive(Clone, Debug, Default)]
pub struct ActionMap {
    pub events: BTreeMap<NodeId, String>,
    pub labels: BTreeMap<NodeId, String>,
    pub ids: BTreeMap<NodeId, String>,
    /// Image asset paths referenced by `image=` / `src=`, indexed by `image_id` (`>= 1`).
    pub images: Vec<String>,
}

impl ActionMap {
    fn register_image(&mut self, name: &str, explicit_id: u32) -> u32 {
        if explicit_id > 0 {
            return explicit_id;
        }
        if name.is_empty() {
            return 0;
        }
        if let Some(pos) = self.images.iter().position(|s| s == name) {
            return pos as u32 + 1;
        }
        self.images.push(name.to_string());
        self.images.len() as u32
    }
}

fn is_there(doc: &UiNodeDoc, binds: &BindingState) -> bool {
    let what = doc.props.only_if.as_str();
    let (what, turned) = what.strip_prefix('!').map_or((what, false), |w| (w, true));
    if what.is_empty() {
        return true;
    }
    // `if=graphics.graphics.level==4` asks for one number or word.
    if let Some((of, is)) = what.split_once("==") {
        let same = match (binds.raw_num.get(of), is.parse::<f64>()) {
            (Some(n), Ok(is)) => (*n as f64 - is).abs() < 1e-4,
            _ => binds.raw_text.get(of).is_some_and(|t| t == is),
        };
        return same != turned;
    }
    let text = || binds.raw_text.get(what).is_some_and(|t| !t.is_empty());
    let yes = binds.raw_num.get(what).map(|n| *n != 0.0).or_else(|| binds.raw_bool.get(what).copied());
    yes.unwrap_or_else(text) != turned
}

/// `1:05`, `2:00:09`.
fn time(seconds: f32) -> String {
    let all = seconds.max(0.0) as u32;
    let (hours, minutes, seconds) = (all / 3600, all / 60 % 60, all % 60);
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}") } else { format!("{minutes}:{seconds:02}") }
}

fn subtree_has_rtl(doc: &UiNodeDoc) -> bool {
    doc.props.rtl
        || crate::font_face::has_arabic(&doc.props.label)
        || crate::font_face::has_arabic(&doc.props.prefix)
        || crate::font_face::has_arabic(&doc.props.suffix)
        || doc.children.iter().any(subtree_has_rtl)
}

/// Build a `UiTree` in unscaled 1080p logical units; `UiTree::layout` scales every metric uniformly.
pub fn build_screen_tree(
    screen: &UiScreenDoc,
    binds: &BindingState,
    error_banner: Option<&str>,
    opacity: f32,
    slide_y: f32,
    _font_scale: f32,
) -> (UiTree, ActionMap) {
    let mut tree = UiTree::new();
    let mut actions = ActionMap::default();
    let screen_rtl = screen.children.iter().any(subtree_has_rtl);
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
        rtl: screen_rtl,
        ..LayoutSpec::default()
    };
    let root = tree.add_node(None, WidgetKind::Container, root_layout, root_style);
    for child in screen.children.iter().filter(|c| is_there(c, binds)) {
        add_doc_node(&mut tree, &mut actions, root, child, binds, screen_rtl);
    }
    if let Some(err) = error_banner {
        let _ = tree.add_node(
            Some(root),
            WidgetKind::Text {
                spans: vec![TextSpan::plain(err, 14.0, srgb(255, 226, 226, 255).to_array())],
                align: TextAlign::Start,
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

fn lighten(c: Vec4, d: f32) -> Vec4 {
    Vec4::new((c.x + d).clamp(0.0, 1.0), (c.y + d).clamp(0.0, 1.0), (c.z + d).clamp(0.0, 1.0), c.w)
}

fn add_doc_node(
    tree: &mut UiTree,
    actions: &mut ActionMap,
    parent: NodeId,
    doc: &UiNodeDoc,
    binds: &BindingState,
    parent_rtl: bool,
) -> NodeId {
    let p = &doc.props;
    let text_col = p.color.unwrap_or_else(|| srgb(241, 245, 249, 255));
    let mut style = Style {
        fill: p.bg,
        border_color: p.border.unwrap_or(Vec4::ZERO),
        border_width: if p.border.is_some() { p.border_w.max(1.0) } else { p.border_w },
        radii: [p.radius.unwrap_or(0.0); 4],
        backdrop_blur: p.blur,
        focus: p.focus,
        text_color: text_col,
        ..Style::default()
    };
    let node_rtl = parent_rtl || subtree_has_rtl(doc);
    let mut layout = LayoutSpec {
        mode: match doc.kind {
            UiNodeKind::Row => LayoutMode::Row,
            UiNodeKind::Stack => LayoutMode::Stack,
            _ => LayoutMode::Column,
        },
        width: to_size(p.width),
        height: to_size(p.height),
        padding: p.pad.unwrap_or_else(|| {
            if matches!(doc.kind, UiNodeKind::Panel) { Edges::all(18.0) } else { Edges::default() }
        }),
        gap: Vec2::new(p.gap, p.gap),
        anchor: p.anchor,
        rtl: node_rtl,
        ..LayoutSpec::default()
    };
    if matches!(doc.kind, UiNodeKind::Panel) {
        if style.fill.is_none() {
            style.fill = Some(srgb(15, 22, 36, 228));
            style.gradient = Some(Gradient::Linear {
                angle_rad: 1.5708,
                start: srgb(22, 31, 49, 234),
                end: srgb(11, 17, 29, 236),
            });
        }
        if style.border_width == 0.0 {
            style.border_color = srgb(148, 163, 184, 58);
            style.border_width = 1.0;
        }
        if p.radius.is_none() {
            style.radii = [14.0; 4];
        }
        style.shadow = Some(Shadow {
            offset: Vec2::new(0.0, 10.0),
            blur: 24.0,
            spread: 0.0,
            color: srgb(2, 6, 23, 150),
        });
    }
    if let Some(ns) = p.nine_slice {
        let img_id = actions.register_image(&p.image, p.image_id);
        if img_id > 0 {
            style.nine_slice = Some(NineSlice {
                image_id: img_id,
                left: ns[0],
                right: ns[1],
                top: ns[2],
                bottom: ns[3],
                uv_border: Vec4::new(0.25, 0.25, 0.25, 0.25),
            });
        }
    }

    let widget = match doc.kind {
        UiNodeKind::Column | UiNodeKind::Row | UiNodeKind::Stack | UiNodeKind::Panel => WidgetKind::Container,
        UiNodeKind::Text => {
            let body = if !p.bind.is_empty() {
                let bound = binds.read_text(&p.bind).unwrap_or("0");
                let exact = binds.raw_num.get(&p.bind).copied().unwrap_or(0.0);
                let time = if p.is_whole { Some(format!("{}", exact.round() as i64)) } else { p.is_time.then(|| time(exact)) };
                format!("{}{}{}", p.prefix, time.as_deref().unwrap_or(bound), p.suffix)
            } else {
                p.label.clone()
            };
            let align = if p.align_center {
                TextAlign::Center
            } else if p.align_end || node_rtl {
                TextAlign::End
            } else {
                TextAlign::Start
            };
            WidgetKind::Text {
                spans: vec![TextSpan {
                    text: body,
                    size: p.size,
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
                layout.height = SizeVal::Px(18.0);
            }
            if layout.width == SizeVal::Auto {
                layout.width = SizeVal::Px(240.0);
            }
            if style.fill.is_none() {
                style.fill = Some(srgb(30, 41, 59, 225));
            }
            style.text_color = p.accent.or(p.color).unwrap_or_else(|| srgb(239, 68, 68, 255));
            style.radii = [p.radius.unwrap_or(6.0); 4];
            WidgetKind::HealthBar { value: val, max, trail: val }
        }
        UiNodeKind::Button => {
            if layout.height == SizeVal::Auto {
                layout.height = SizeVal::Px((p.size * 2.6).max(42.0));
            }
            if layout.width == SizeVal::Auto {
                layout.width = SizeVal::Px(220.0);
            }
            if style.fill.is_none() {
                let base = match p.variant.as_str() {
                    "secondary" | "subtle" => srgb(38, 49, 72, 238),
                    "danger" => srgb(185, 42, 52, 244),
                    "ghost" => srgb(255, 255, 255, 18),
                    _ => srgb(45, 114, 242, 245),
                };
                style.fill = Some(base);
                style.gradient = Some(Gradient::Linear {
                    angle_rad: 1.5708,
                    start: lighten(base, 0.05),
                    end: lighten(base, -0.04),
                });
            }
            if style.border_width == 0.0 {
                style.border_color = srgb(255, 255, 255, 36);
                style.border_width = 1.0;
            }
            style.radii = [p.radius.unwrap_or(10.0); 4];
            // What it is called may change while the game runs, such as a saved game.
            let bound = binds.read_text(&p.bind).filter(|t| !t.is_empty());
            let label = bound.map_or(p.label.clone(), |t| format!("{}{t}{}", p.prefix, p.suffix));
            WidgetKind::Button { label, font_size: p.size, pressed: false }
        }
        UiNodeKind::Toggle => {
            let checked = if !p.bind.is_empty() { binds.read_bool(&p.bind, p.checked) } else { p.checked };
            if layout.height == SizeVal::Auto {
                layout.height = SizeVal::Px(32.0);
            }
            WidgetKind::Toggle { label: p.label.clone(), checked }
        }
        UiNodeKind::Slider => {
            let val = if !p.bind.is_empty() {
                // Not the smoothed one, or it would run after the hand that moves it.
                binds.raw_num.get(&p.bind).copied().unwrap_or(p.slider_val)
            } else {
                p.slider_val
            };
            if layout.height == SizeVal::Auto {
                layout.height = SizeVal::Px(28.0);
            }
            if layout.width == SizeVal::Auto {
                layout.width = SizeVal::Px(220.0);
            }
            WidgetKind::Slider { value: val, min: p.min, max: p.max_num.max(p.min + 0.001) }
        }
        UiNodeKind::Image => {
            if layout.width == SizeVal::Auto {
                layout.width = SizeVal::Px(if p.icon.is_empty() { 96.0 } else { 24.0 });
            }
            if layout.height == SizeVal::Auto {
                layout.height = SizeVal::Px(if p.icon.is_empty() { 96.0 } else { 24.0 });
            }
            if p.icon.is_empty() {
                let img_id = actions.register_image(&p.image, p.image_id);
                if img_id > 0 && style.nine_slice.is_none() {
                    style.image = Some((img_id, Vec4::new(0.0, 0.0, 1.0, 1.0)));
                } else if style.fill.is_none() && style.nine_slice.is_none() {
                    style.fill = Some(srgb(51, 65, 85, 220));
                }
            }
            WidgetKind::Container
        }
        UiNodeKind::List => {
            if layout.width == SizeVal::Auto {
                layout.width = SizeVal::Px(300.0);
            }
            if layout.height == SizeVal::Auto {
                layout.height = SizeVal::Px(200.0);
            }
            if style.fill.is_none() {
                style.fill = Some(srgb(15, 23, 42, 210));
            }
            style.border_color = srgb(100, 116, 139, 95);
            style.border_width = 1.0;
            style.radii = [p.radius.unwrap_or(10.0); 4];
            WidgetKind::VirtualList {
                item_count: p.items.len(),
                row_height: p.row_h,
                scroll_y: 0.0,
                selected: p.selected,
                items: p.items.clone(),
            }
        }
    };
    let id = tree.add_node(Some(parent), widget, layout, style);
    if let Some(n) = tree.get_mut(id) {
        n.label = if !p.label.is_empty() { p.label.clone() } else { p.id.clone() };
        n.enabled = !p.disabled;
        if !p.icon.is_empty() {
            n.icon = Some(p.icon.clone());
        }
    }
    let is_moved = matches!(doc.kind, UiNodeKind::Toggle | UiNodeKind::Slider);
    if !p.does.is_empty() {
        actions.events.insert(id, p.does.clone());
    } else if is_moved && crate::acts::is_path(&p.bind) {
        // What shows a value also changes it.
        actions.events.insert(id, p.bind.clone());
    }
    if !p.id.is_empty() {
        actions.ids.insert(id, p.id.clone());
    }
    if !p.label.is_empty() {
        actions.labels.insert(id, p.label.clone());
    } else if !p.id.is_empty() {
        actions.labels.insert(id, p.id.clone());
    }
    for ch in doc.children.iter().filter(|c| is_there(c, binds)) {
        add_doc_node(tree, actions, id, ch, binds, node_rtl);
    }
    id
}

/// Apply smooth screen fade/slide offsets on the root node via `MotionState`.
pub fn apply_screen_transition(
    _motion: &mut MotionState,
    _root: NodeId,
    alpha: &mut f32,
    slide: &mut f32,
    _target_slide: f32,
    dt: f32,
    fade_s: f32,
) {
    let fade_rate = if fade_s > 0.01 { 1.0 / fade_s } else { 100.0 };
    *alpha = (*alpha + dt * fade_rate).clamp(0.0, 1.0);
    let k = (1.0 - aero_math::exp(-12.0 * dt.max(0.0))).clamp(0.0, 1.0);
    *slide += (0.0 - *slide) * k;
}
