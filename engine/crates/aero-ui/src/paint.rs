//! Emits renderer-ready `DrawList` and `A11yTree` from a laid-out `UiTree`, `Theme`, and `MotionState`.
use crate::a11y::{A11yNode, A11yTree};
use crate::draw::{BlurRequest, DrawGlyph, DrawList, DrawPath, DrawQuad, Path, Rect};
use crate::icons::build_icon;
use crate::layout::{NodeId, UiTree};
use crate::motion::{AnimProp, MotionState};
use crate::text::{layout_rich_text, FontProvider, TextAlign};
use crate::theme::{Color, Focus, Theme, Transform2D};
use crate::widgets::WidgetKind;
use aero_math::{cos, sin, Vec2, Vec4};

/// Paint a `UiTree` into `out` (skipping completely when unchanged and no motion is active).
pub fn paint(
    tree: &mut UiTree,
    theme: &Theme,
    font: &dyn FontProvider,
    motion: Option<&MotionState>,
    out: &mut DrawList,
) -> bool {
    let animating = motion
        .map(|m| !m.tweens.is_empty() || m.springs.values().any(|s| !s.settled()))
        .unwrap_or(false);
    if !tree.paint_dirty && !animating {
        return false;
    }
    out.clear();
    let Some(root) = tree.root else {
        tree.paint_dirty = false;
        return true;
    };
    let clip = Rect::new(0.0, 0.0, tree.last_viewport.x.max(1.0e5), tree.last_viewport.y.max(1.0e5));
    paint_node(tree, root, clip, 1.0, theme, font, motion, out);
    tree.paint_dirty = false;
    true
}

/// Build the accessibility snapshot for the live link from the current laid-out tree.
pub fn build_a11y_tree(tree: &UiTree) -> A11yTree {
    let Some(root) = tree.root else { return A11yTree::default() };
    let mut roots = Vec::new();
    if let Some(n) = a11y_node(tree, root) {
        roots.push(n);
    }
    A11yTree { roots }
}

fn a11y_node(tree: &UiTree, id: NodeId) -> Option<A11yNode> {
    let n = tree.nodes.get(id.0 as usize)?;
    if !n.visible {
        return None;
    }
    let (value, checked, label) = match &n.widget {
        WidgetKind::Text { spans, .. } => {
            let txt: String = spans.iter().map(|s| s.text.as_str()).collect();
            (String::new(), None, if n.label.is_empty() { txt } else { n.label.clone() })
        }
        WidgetKind::Button { label, .. } => (String::new(), None, label.clone()),
        WidgetKind::Toggle { label, checked } => (String::new(), Some(*checked), label.clone()),
        WidgetKind::Slider { value, min, max } => {
            let pct = ((*value - *min) / (*max - *min).max(1e-5) * 100.0).round();
            (format!("{pct:.0}%"), None, n.label.clone())
        }
        WidgetKind::TextField(tf) => (tf.text.clone(), None, n.label.clone()),
        WidgetKind::Progress { value, label } => (format!("{:.0}%", value * 100.0), None, label.clone()),
        WidgetKind::HealthBar { value, max, .. } => (format!("{value:.0}/{max:.0}"), None, n.label.clone()),
        WidgetKind::Tabs { labels, active } => {
            (labels.get(*active).cloned().unwrap_or_default(), None, n.label.clone())
        }
        WidgetKind::Dropdown { options, selected, .. } => {
            (options.get(*selected).cloned().unwrap_or_default(), None, n.label.clone())
        }
        WidgetKind::VirtualList { item_count, selected, .. } => {
            let val = selected.map(|i| i.to_string()).unwrap_or_default();
            (format!("{item_count}:{val}"), None, n.label.clone())
        }
        WidgetKind::Dialog { title, .. } => (String::new(), None, title.clone()),
        WidgetKind::Tooltip { text, .. } => (String::new(), None, text.clone()),
        WidgetKind::KeyPrompt { key, action } => (key.clone(), None, action.clone()),
        _ => (String::new(), None, n.label.clone()),
    };
    let mut children = Vec::new();
    for &cid in &n.children {
        if let Some(cn) = a11y_node(tree, cid) {
            children.push(cn);
        }
    }
    Some(A11yNode {
        node_id: id.0,
        role: n.widget.role(),
        label,
        value,
        rect: n.computed,
        focused: tree.focused == Some(id),
        enabled: n.enabled,
        checked,
        children,
    })
}

fn adjust_rgb(c: Color, delta: f32) -> Color {
    Vec4::new(
        (c.x + delta).clamp(0.0, 1.0),
        (c.y + delta).clamp(0.0, 1.0),
        (c.z + delta).clamp(0.0, 1.0),
        c.w,
    )
}

#[allow(clippy::too_many_arguments)]
fn paint_node(
    tree: &UiTree,
    id: NodeId,
    clip: Rect,
    parent_opacity: f32,
    theme: &Theme,
    font: &dyn FontProvider,
    motion: Option<&MotionState>,
    out: &mut DrawList,
) {
    let Some(n) = tree.nodes.get(id.0 as usize) else { return };
    if !n.visible {
        return;
    }
    let scale = tree.last_scale.max(0.1);
    let mut rect = n.computed;
    let state_op = if n.enabled { 1.0 } else { 0.48 };
    let mut opacity = parent_opacity * n.style.opacity * state_op;
    let mut tr = n.style.transform;
    if let Some(m) = motion {
        rect.x = m.value_or(id, AnimProp::LayoutX, rect.x) + m.value_or(id, AnimProp::OffsetX, 0.0);
        rect.y = m.value_or(id, AnimProp::LayoutY, rect.y) + m.value_or(id, AnimProp::OffsetY, 0.0);
        rect.w = m.value_or(id, AnimProp::LayoutW, rect.w);
        rect.h = m.value_or(id, AnimProp::LayoutH, rect.h);
        opacity *= m.value_or(id, AnimProp::Opacity, 1.0);
        tr.rotation += m.value_or(id, AnimProp::Rotation, 0.0);
        let sc = m.value_or(id, AnimProp::Scale, 1.0);
        tr.scale = tr.scale * sc;
    }
    let hovered = n.enabled && tree.hovered == Some(id);
    let active = n.enabled && tree.active == Some(id);
    let focused = n.enabled && tree.focused == Some(id);
    let is_btn = matches!(n.widget, WidgetKind::Button { .. });
    if active && is_btn {
        rect.y += 1.0 * scale;
    }
    if opacity <= 0.001 {
        return;
    }
    let next_clip = if n.layout.clip { clip.intersect(rect) } else { clip };
    if n.style.backdrop_blur > 0.0 {
        out.blurs.push(BlurRequest {
            rect,
            clip,
            radius: n.style.backdrop_blur * scale,
            radii: n.style.radii.map(|r| r * scale),
        });
    }
    if let Some(sh) = n.style.shadow {
        let srect = Rect::new(
            rect.x + sh.offset.x * scale - sh.spread * scale,
            rect.y + sh.offset.y * scale - sh.spread * scale,
            rect.w + sh.spread * 2.0 * scale,
            rect.h + sh.spread * 2.0 * scale,
        );
        out.quads.push(DrawQuad {
            rect: srect,
            clip,
            color: sh.color,
            gradient: None,
            border_color: Vec4::ZERO,
            border_width: 0.0,
            radii: n.style.radii.map(|r| r * scale),
            image: None,
            nine_slice: None,
            is_shadow: true,
            shadow_blur: sh.blur * scale,
            transform: tr,
            opacity,
            blend: n.style.blend,
        });
    }
    let mut fill = theme.resolve_fill(&n.style);
    let mut border_col = theme.resolve_border(&n.style);
    let mut border_w = n.style.border_width * scale;
    if is_btn {
        if active {
            fill = fill.map(|c| adjust_rgb(c, -0.06));
        } else if hovered {
            fill = fill.map(|c| adjust_rgb(c, 0.07));
            border_col = adjust_rgb(border_col, 0.12);
        }
    } else if hovered && n.focusable {
        border_col = theme.color("border.focus", Vec4::new(0.49, 0.75, 1.0, 0.9));
        border_w = border_w.max(1.25 * scale);
    }
    let chosen = if focused { n.style.focus } else { Focus::default() };
    let has_own_look = chosen != Focus::default();
    fill = chosen.fill.or(fill);
    if let Some(color) = chosen.border {
        (border_col, border_w) = (color, border_w.max(2.0 * scale));
    }
    let scaled_ns = n.style.nine_slice.map(|mut ns| {
        ns.left *= scale;
        ns.right *= scale;
        ns.top *= scale;
        ns.bottom *= scale;
        ns
    });
    if fill.is_some()
        || n.style.gradient.is_some()
        || border_w > 0.0
        || n.style.image.is_some()
        || scaled_ns.is_some()
    {
        let grad = if is_btn && (hovered || active) || chosen.fill.is_some() { None } else { n.style.gradient };
        out.quads.push(DrawQuad {
            rect,
            clip,
            color: fill.unwrap_or(Vec4::ZERO),
            gradient: grad,
            border_color: border_col,
            border_width: border_w,
            radii: n.style.radii.map(|r| r * scale),
            image: n.style.image,
            nine_slice: scaled_ns,
            is_shadow: false,
            shadow_blur: 0.0,
            transform: tr,
            opacity,
            blend: n.style.blend,
        });
    }
    let text_col = if n.enabled {
        chosen.text.unwrap_or_else(|| theme.resolve_text(&n.style))
    } else {
        theme.color("text.disabled", Vec4::new(0.44, 0.49, 0.57, 0.8))
    };
    let accent = theme.color("accent", Vec4::new(0.23, 0.51, 0.96, 1.0));
    let surface = theme.color("surface", Vec4::new(0.10, 0.13, 0.19, 0.95));
    if focused && !has_own_look {
        let pad = 2.0 * scale;
        let fcol = theme.color("border.focus", accent);
        out.quads.push(DrawQuad {
            rect: Rect::new(rect.x - pad, rect.y - pad, rect.w + pad * 2.0, rect.h + pad * 2.0),
            clip,
            color: Vec4::ZERO,
            gradient: None,
            border_color: fcol,
            border_width: 2.0 * scale,
            radii: n.style.radii.map(|r| r * scale + pad),
            image: None,
            nine_slice: None,
            is_shadow: false,
            shadow_blur: 0.0,
            transform: tr,
            opacity,
            blend: n.style.blend,
        });
    }
    paint_widget(n, rect, next_clip, opacity, scale, text_col, chosen.size, accent, surface, font, out);
    for &cid in &n.children {
        paint_node(tree, cid, next_clip, opacity, theme, font, motion, out);
    }
}

fn push_icon(
    name: &str,
    rect: Rect,
    clip: Rect,
    color: Color,
    stroke_w: f32,
    opacity: f32,
    blend: crate::theme::BlendMode,
    out: &mut DrawList,
) {
    if let Some((path, filled)) = build_icon(name, rect) {
        out.paths.push(DrawPath {
            path,
            clip,
            fill: filled.then_some(color),
            stroke: (!filled).then_some((color, stroke_w.max(1.0))),
            opacity,
            blend,
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_widget(
    n: &crate::layout::UiNode,
    rect: Rect,
    clip: Rect,
    opacity: f32,
    scale: f32,
    text_col: Color,
    letters: Option<f32>,
    accent: Color,
    surface: Color,
    font: &dyn FontProvider,
    out: &mut DrawList,
) {
    let rtl = n.layout.rtl;
    let solid = |r: Rect, color: Color, radius: f32| DrawQuad {
        rect: r,
        clip,
        color,
        gradient: None,
        border_color: Vec4::ZERO,
        border_width: 0.0,
        radii: [radius; 4],
        image: None,
        nine_slice: None,
        is_shadow: false,
        shadow_blur: 0.0,
        transform: Transform2D::default(),
        opacity,
        blend: n.style.blend,
    };
    let push_text = |text: &str, pos: Vec2, size: f32, col: Color, out: &mut DrawList| {
        let tl = font.layout_text(text, size * scale, None, rtl);
        for g in tl.glyphs {
            out.glyphs.push(DrawGlyph {
                rect: Rect::new(pos.x + g.pos.x, pos.y + g.pos.y, g.size.x, g.size.y),
                clip,
                ch: g.ch,
                glyph_id: g.glyph_id,
                uv_min: g.uv_min,
                uv_max: g.uv_max,
                color: col,
                opacity,
                underline: false,
                blend: n.style.blend,
            });
        }
    };
    match &n.widget {
        WidgetKind::Container => {
            if let Some(icon_name) = &n.icon {
                push_icon(icon_name, rect, clip, text_col, 2.0 * scale, opacity, n.style.blend, out);
            }
        }
        WidgetKind::Text { spans, align, effect } => {
            let mut scaled = spans.clone();
            for s in &mut scaled {
                s.size *= scale;
            }
            let max_w = (rect.w - (n.layout.padding.left + n.layout.padding.right) * scale).max(1.0);
            let tl = layout_rich_text(&scaled, font, Some(max_w), rtl);
            let pad_l = (if rtl { n.layout.padding.right } else { n.layout.padding.left }) * scale;
            let pad_r = (if rtl { n.layout.padding.left } else { n.layout.padding.right }) * scale;
            let ox = match align {
                TextAlign::Start => rect.x + pad_l,
                TextAlign::Center => rect.x + (rect.w - tl.size.x) * 0.5,
                TextAlign::End => rect.x + rect.w - tl.size.x - pad_r,
            };
            let oy = rect.y + n.layout.padding.top * scale;
            for (gi, g) in tl.glyphs.iter().enumerate() {
                let (ga, dy) = effect.map(|e| e.eval_glyph(gi)).unwrap_or((1.0, 0.0));
                if ga <= 0.001 {
                    continue;
                }
                let sp = scaled.get(g.span_index);
                let col = sp.map(|s| Vec4::from_array(s.color)).unwrap_or(text_col);
                out.glyphs.push(DrawGlyph {
                    rect: Rect::new(ox + g.pos.x, oy + g.pos.y + dy * scale, g.size.x, g.size.y),
                    clip,
                    ch: g.ch,
                    glyph_id: g.glyph_id,
                    uv_min: g.uv_min,
                    uv_max: g.uv_max,
                    color: col,
                    opacity: opacity * ga,
                    underline: sp.map(|s| s.underline).unwrap_or(false),
                    blend: n.style.blend,
                });
            }
        }
        WidgetKind::Button { label, font_size, .. } => {
            let font_size = &letters.unwrap_or(*font_size);
            let tl = font.layout_text(label, *font_size * scale, None, rtl);
            let icon_sz = if n.icon.is_some() { (*font_size * 1.15 * scale).min(rect.h * 0.58) } else { 0.0 };
            let gap = if n.icon.is_some() && !label.is_empty() { 8.0 * scale } else { 0.0 };
            let total_w = icon_sz + gap + tl.size.x;
            let start_x = rect.x + (rect.w - total_w) * 0.5;
            let text_y = rect.y + (rect.h - tl.size.y) * 0.5;
            let (icon_x, text_x) = if rtl {
                (start_x + tl.size.x + gap, start_x)
            } else {
                (start_x, start_x + icon_sz + gap)
            };
            if let Some(icon_name) = &n.icon {
                let ir = Rect::new(icon_x, rect.y + (rect.h - icon_sz) * 0.5, icon_sz, icon_sz);
                push_icon(icon_name, ir, clip, text_col, 1.8 * scale, opacity, n.style.blend, out);
            }
            push_text(label, Vec2::new(text_x, text_y), *font_size, text_col, out);
        }
        WidgetKind::Toggle { label, checked } => {
            let box_sz = 18.0 * scale;
            let gap = 9.0 * scale;
            let bx = if rtl { rect.x + rect.w - box_sz - 2.0 * scale } else { rect.x + 2.0 * scale };
            let by = rect.y + (rect.h - box_sz) * 0.5;
            let b_fill = if *checked { accent } else { surface };
            let mut bq = solid(Rect::new(bx, by, box_sz, box_sz), b_fill, 5.0 * scale);
            if !*checked {
                bq.border_color = Vec4::new(0.45, 0.54, 0.68, 0.8);
                bq.border_width = 1.5 * scale;
            }
            out.quads.push(bq);
            if *checked {
                let ir = Rect::new(bx + 2.0 * scale, by + 2.0 * scale, box_sz - 4.0 * scale, box_sz - 4.0 * scale);
                let chk = Vec4::new(0.98, 0.99, 1.0, 1.0);
                push_icon("check", ir, clip, chk, 2.2 * scale, opacity, n.style.blend, out);
            }
            let tl = font.layout_text(label, 15.0 * scale, None, rtl);
            let tx = if rtl { bx - gap - tl.size.x } else { bx + box_sz + gap };
            push_text(label, Vec2::new(tx, rect.y + (rect.h - tl.size.y) * 0.5), 15.0, text_col, out);
        }
        WidgetKind::Slider { value, min, max } => {
            let t = ((*value - *min) / (*max - *min).max(1e-5)).clamp(0.0, 1.0);
            let th = 6.0 * scale;
            let ty = rect.y + (rect.h - th) * 0.5;
            out.quads.push(solid(Rect::new(rect.x, ty, rect.w, th), surface, th * 0.5));
            let fill_w = rect.w * t;
            let fx = if rtl { rect.x + rect.w - fill_w } else { rect.x };
            out.quads.push(solid(Rect::new(fx, ty, fill_w, th), accent, th * 0.5));
            let kr = 8.0 * scale;
            let kx = if rtl { rect.x + rect.w * (1.0 - t) } else { rect.x + rect.w * t };
            out.quads.push(solid(Rect::new(kx - kr, rect.center().y - kr, kr * 2.0, kr * 2.0), text_col, kr));
        }
        WidgetKind::Progress { value, label } => {
            let t = value.clamp(0.0, 1.0);
            let rad = 5.0 * scale;
            out.quads.push(solid(rect, surface, rad));
            let fw = rect.w * t;
            let fx = if rtl { rect.x + rect.w - fw } else { rect.x };
            out.quads.push(solid(Rect::new(fx, rect.y, fw, rect.h), accent, rad));
            if !label.is_empty() {
                let tl = font.layout_text(label, 13.0 * scale, None, rtl);
                let tx = rect.x + (rect.w - tl.size.x) * 0.5;
                push_text(label, Vec2::new(tx, rect.y + (rect.h - tl.size.y) * 0.5), 13.0, text_col, out);
            }
        }
        WidgetKind::HealthBar { value, max, trail } => {
            let denom = (*max).max(1e-5);
            let tf = (*trail / denom).clamp(0.0, 1.0);
            let vf = (*value / denom).clamp(0.0, 1.0);
            let rad = (n.style.radii[0].max(4.0)) * scale;
            out.quads.push(solid(rect, Vec4::new(0.05, 0.07, 0.11, 0.86), rad));
            let tw = rect.w * tf;
            let tx = if rtl { rect.x + rect.w - tw } else { rect.x };
            out.quads.push(solid(Rect::new(tx, rect.y, tw, rect.h), Vec4::new(0.9, 0.72, 0.2, 0.9), rad));
            let bar_col = if n.style.text_color != crate::theme::Style::default().text_color {
                n.style.text_color
            } else {
                Vec4::new(0.85, 0.16, 0.16, 1.0)
            };
            let vw = rect.w * vf;
            let vx = if rtl { rect.x + rect.w - vw } else { rect.x };
            out.quads.push(solid(Rect::new(vx, rect.y, vw, rect.h), bar_col, rad));
        }
        WidgetKind::VirtualList { item_count, row_height, scroll_y, selected, items } => {
            let rh = *row_height * scale;
            let (first, end) = WidgetKind::visible_list_range(*item_count, *row_height, *scroll_y, rect.h / scale);
            for idx in first..end {
                let ry = rect.y + (idx as f32 * *row_height - *scroll_y) * scale;
                let row_r = Rect::new(rect.x, ry, rect.w, rh);
                if *selected == Some(idx) {
                    out.quads.push(solid(row_r, Vec4::new(accent.x, accent.y, accent.z, 0.35), 4.0 * scale));
                }
                let text = items.get(idx).map(String::as_str).unwrap_or("");
                let tl = font.layout_text(text, 14.0 * scale, None, rtl);
                let tx = if rtl { rect.x + rect.w - tl.size.x - 10.0 * scale } else { rect.x + 10.0 * scale };
                push_text(text, Vec2::new(tx, ry + (rh - tl.size.y) * 0.5), 14.0, text_col, out);
            }
        }
        WidgetKind::Tabs { labels, active } => {
            if !labels.is_empty() {
                let tw = rect.w / labels.len() as f32;
                for (i, lbl) in labels.iter().enumerate() {
                    let slot = if rtl { labels.len() - 1 - i } else { i };
                    let tr = Rect::new(rect.x + slot as f32 * tw, rect.y, tw - 2.0 * scale, rect.h);
                    out.quads.push(solid(tr, if i == *active { accent } else { surface }, 5.0 * scale));
                    let tl = font.layout_text(lbl, 14.0 * scale, None, rtl);
                    let tx = tr.x + (tr.w - tl.size.x) * 0.5;
                    push_text(lbl, Vec2::new(tx, tr.y + (tr.h - tl.size.y) * 0.5), 14.0, text_col, out);
                }
            }
        }
        WidgetKind::TextField(tf) => {
            let shown = if tf.text.is_empty() { tf.placeholder.as_str() } else { tf.text.as_str() };
            let col = if tf.text.is_empty() { Vec4::new(text_col.x, text_col.y, text_col.z, 0.5) } else { text_col };
            let tl = font.layout_text(shown, 15.0 * scale, None, rtl);
            let tx = if rtl { rect.x + rect.w - tl.size.x - 10.0 * scale } else { rect.x + 10.0 * scale };
            push_text(shown, Vec2::new(tx, rect.y + (rect.h - tl.size.y) * 0.5), 15.0, col, out);
        }
        WidgetKind::Dropdown { options, selected, open } => {
            let cur = options.get(*selected).map(String::as_str).unwrap_or("");
            let tl = font.layout_text(cur, 15.0 * scale, None, rtl);
            let tx = if rtl { rect.x + rect.w - tl.size.x - 10.0 * scale } else { rect.x + 10.0 * scale };
            push_text(cur, Vec2::new(tx, rect.y + (rect.h - tl.size.y) * 0.5), 15.0, text_col, out);
            if *open {
                for (i, opt) in options.iter().enumerate() {
                    let rr = Rect::new(rect.x, rect.y + (i + 1) as f32 * rect.h, rect.w, rect.h);
                    out.quads.push(solid(rr, surface, 4.0 * scale));
                    let otl = font.layout_text(opt, 14.0 * scale, None, rtl);
                    let ox = if rtl { rr.x + rr.w - otl.size.x - 10.0 * scale } else { rr.x + 10.0 * scale };
                    push_text(opt, Vec2::new(ox, rr.y + (rr.h - otl.size.y) * 0.5), 14.0, text_col, out);
                }
            }
        }
        WidgetKind::KeyPrompt { key, action } => {
            let kw = (font.layout_text(key, 13.0 * scale, None, rtl).size.x + 12.0 * scale).max(20.0 * scale);
            let kx = if rtl { rect.x + rect.w - kw } else { rect.x };
            out.quads.push(solid(Rect::new(kx, rect.y + 2.0 * scale, kw, rect.h - 4.0 * scale), accent, 5.0 * scale));
            let ktl = font.layout_text(key, 13.0 * scale, None, rtl);
            push_text(key, Vec2::new(kx + (kw - ktl.size.x) * 0.5, rect.y + (rect.h - ktl.size.y) * 0.5), 13.0, Vec4::new(0.05, 0.05, 0.08, 1.0), out);
            let atl = font.layout_text(action, 14.0 * scale, None, rtl);
            let ax = if rtl { kx - 8.0 * scale - atl.size.x } else { kx + kw + 8.0 * scale };
            push_text(action, Vec2::new(ax, rect.y + (rect.h - atl.size.y) * 0.5), 14.0, text_col, out);
        }
        WidgetKind::RadialMenu { items, selected, inner_r, outer_r } => {
            let c = rect.center();
            let count = items.len().max(1);
            let step = aero_math::TAU / count as f32;
            for i in 0..count {
                let a0 = -aero_math::PI * 0.5 + i as f32 * step;
                let a1 = a0 + step;
                let mut p = Path::new();
                p.move_to(c + Vec2::new(cos(a0), sin(a0)) * (*inner_r * scale));
                p.line_to(c + Vec2::new(cos(a0), sin(a0)) * (*outer_r * scale));
                p.line_to(c + Vec2::new(cos(a1), sin(a1)) * (*outer_r * scale));
                p.line_to(c + Vec2::new(cos(a1), sin(a1)) * (*inner_r * scale));
                p.close();
                let fill = if *selected == Some(i) { accent } else { surface };
                out.paths.push(DrawPath { path: p, clip, fill: Some(fill), stroke: Some((text_col, 1.0 * scale)), opacity, blend: n.style.blend });
            }
        }
        WidgetKind::Minimap { heading_rad, blips } => {
            let c = rect.center();
            for b in blips {
                let p = c + Vec2::new(b.pos.x * rect.w * 0.45, b.pos.y * rect.h * 0.45);
                let r = b.radius * scale;
                out.quads.push(solid(Rect::new(p.x - r, p.y - r, r * 2.0, r * 2.0), Vec4::from_array(b.color), r));
            }
            let dir = Vec2::new(sin(*heading_rad), -cos(*heading_rad)) * (10.0 * scale);
            let mut arrow = Path::new();
            arrow.move_to(c + dir);
            arrow.line_to(c - dir * 0.5);
            out.paths.push(DrawPath { path: arrow, clip, fill: None, stroke: Some((accent, 2.0 * scale)), opacity, blend: n.style.blend });
        }
        WidgetKind::DamageNumbers(popups) => {
            for p in popups {
                let a = (p.life / p.max_life.max(1e-4)).clamp(0.0, 1.0);
                let col = Vec4::new(p.color[0], p.color[1], p.color[2], p.color[3] * a);
                push_text(&p.text, Vec2::new(rect.x + p.pos.x * scale, rect.y + p.pos.y * scale), 18.0, col, out);
            }
        }
        WidgetKind::Subtitles(entries) => {
            if let Some(last) = entries.last() {
                let line = format!("{}: {}", last.speaker, last.text);
                push_text(&line, Vec2::new(rect.x + 8.0 * scale, rect.y + 4.0 * scale), 16.0, text_col, out);
            }
        }
        WidgetKind::Tooltip { text, open: true } => {
            out.quads.push(solid(rect, surface, 5.0 * scale));
            push_text(text, Vec2::new(rect.x + 6.0 * scale, rect.y + 4.0 * scale), 13.0, text_col, out);
        }
        WidgetKind::VectorPath { path, fill, stroke, trim_start, trim_end } => {
            let p = if *trim_start > 0.0 || *trim_end < 1.0 { path.trim(*trim_start, *trim_end) } else { path.clone() };
            out.paths.push(DrawPath {
                path: p,
                clip,
                fill: fill.map(Vec4::from_array),
                stroke: stroke.map(|(c, w)| (Vec4::from_array(c), w * scale)),
                opacity,
                blend: n.style.blend,
            });
        }
        WidgetKind::Dialog { title, .. } => {
            push_text(title, Vec2::new(rect.x + 12.0 * scale, rect.y + 10.0 * scale), 18.0, text_col, out);
        }
        _ => {}
    }
}
