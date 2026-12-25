//! Emits renderer-ready `DrawList` and `A11yTree` from a laid-out `UiTree`, `Theme`, and `MotionState`.
use crate::a11y::{A11yNode, A11yTree};
use crate::draw::{BlurRequest, DrawGlyph, DrawList, DrawPath, DrawQuad, Path, Rect};
use crate::layout::{NodeId, UiTree};
use crate::motion::{AnimProp, MotionState};
use crate::text::{layout_rich_text, FontProvider, TextAlign};
use crate::theme::{Color, Theme, Transform2D};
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
    let mut opacity = parent_opacity * n.style.opacity;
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
    let fill = theme.resolve_fill(&n.style);
    let border_col = theme.resolve_border(&n.style);
    if fill.is_some()
        || n.style.gradient.is_some()
        || n.style.border_width > 0.0
        || n.style.image.is_some()
        || n.style.nine_slice.is_some()
    {
        out.quads.push(DrawQuad {
            rect,
            clip,
            color: fill.unwrap_or(Vec4::ZERO),
            gradient: n.style.gradient,
            border_color: border_col,
            border_width: n.style.border_width * scale,
            radii: n.style.radii.map(|r| r * scale),
            image: n.style.image,
            nine_slice: n.style.nine_slice,
            is_shadow: false,
            shadow_blur: 0.0,
            transform: tr,
            opacity,
            blend: n.style.blend,
        });
    }
    let text_col = theme.resolve_text(&n.style);
    let accent = theme.color("accent", Vec4::new(0.25, 0.62, 1.0, 1.0));
    let surface = theme.color("surface", Vec4::new(0.12, 0.14, 0.19, 0.95));
    let focused = tree.focused == Some(id);
    if focused {
        out.quads.push(DrawQuad {
            rect: Rect::new(rect.x - 2.0, rect.y - 2.0, rect.w + 4.0, rect.h + 4.0),
            clip,
            color: Vec4::ZERO,
            gradient: None,
            border_color: accent,
            border_width: 2.0 * scale,
            radii: n.style.radii.map(|r| r * scale + 2.0),
            image: None,
            nine_slice: None,
            is_shadow: false,
            shadow_blur: 0.0,
            transform: tr,
            opacity,
            blend: n.style.blend,
        });
    }
    paint_widget(n, rect, next_clip, opacity, scale, text_col, accent, surface, font, out);
    for &cid in &n.children {
        paint_node(tree, cid, next_clip, opacity, theme, font, motion, out);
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
    accent: Color,
    surface: Color,
    font: &dyn FontProvider,
    out: &mut DrawList,
) {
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
        let tl = font.layout_text(text, size * scale, None, n.layout.rtl);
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
        WidgetKind::Text { spans, align, effect } => {
            let mut scaled = spans.clone();
            for s in &mut scaled {
                s.size *= scale;
            }
            let tl = layout_rich_text(&scaled, font, Some(rect.w.max(1.0)), n.layout.rtl);
            let ox = match align {
                TextAlign::Start => rect.x + n.layout.padding.left * scale,
                TextAlign::Center => rect.x + (rect.w - tl.size.x) * 0.5,
                TextAlign::End => rect.x + rect.w - tl.size.x - n.layout.padding.right * scale,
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
            let tl = font.layout_text(label, *font_size * scale, None, n.layout.rtl);
            let pos = Vec2::new(rect.x + (rect.w - tl.size.x) * 0.5, rect.y + (rect.h - tl.size.y) * 0.5);
            push_text(label, pos, *font_size, text_col, out);
        }
        WidgetKind::Toggle { label, checked } => {
            let box_sz = 18.0 * scale;
            let bx = rect.x + 2.0 * scale;
            let by = rect.y + (rect.h - box_sz) * 0.5;
            out.quads.push(solid(Rect::new(bx, by, box_sz, box_sz), if *checked { accent } else { surface }, 4.0 * scale));
            push_text(label, Vec2::new(bx + box_sz + 8.0 * scale, rect.y + (rect.h - 15.0 * scale) * 0.5), 15.0, text_col, out);
        }
        WidgetKind::Slider { value, min, max } => {
            let t = ((*value - *min) / (*max - *min).max(1e-5)).clamp(0.0, 1.0);
            let th = 6.0 * scale;
            let ty = rect.y + (rect.h - th) * 0.5;
            out.quads.push(solid(Rect::new(rect.x, ty, rect.w, th), surface, th * 0.5));
            out.quads.push(solid(Rect::new(rect.x, ty, rect.w * t, th), accent, th * 0.5));
            let kr = 8.0 * scale;
            out.quads.push(solid(Rect::new(rect.x + rect.w * t - kr, rect.center().y - kr, kr * 2.0, kr * 2.0), text_col, kr));
        }
        WidgetKind::Progress { value, label } => {
            let t = value.clamp(0.0, 1.0);
            out.quads.push(solid(rect, surface, 4.0 * scale));
            out.quads.push(solid(Rect::new(rect.x, rect.y, rect.w * t, rect.h), accent, 4.0 * scale));
            if !label.is_empty() {
                push_text(label, Vec2::new(rect.x + 6.0 * scale, rect.y + 3.0 * scale), 13.0, text_col, out);
            }
        }
        WidgetKind::HealthBar { value, max, trail } => {
            let denom = (*max).max(1e-5);
            let tf = (*trail / denom).clamp(0.0, 1.0);
            let vf = (*value / denom).clamp(0.0, 1.0);
            out.quads.push(solid(rect, Vec4::new(0.08, 0.08, 0.1, 0.85), 3.0 * scale));
            out.quads.push(solid(Rect::new(rect.x, rect.y, rect.w * tf, rect.h), Vec4::new(0.9, 0.72, 0.2, 0.9), 3.0 * scale));
            let bar_col = if n.style.text_color != crate::theme::Style::default().text_color {
                n.style.text_color
            } else {
                Vec4::new(0.85, 0.16, 0.16, 1.0)
            };
            out.quads.push(solid(Rect::new(rect.x, rect.y, rect.w * vf, rect.h), bar_col, 3.0 * scale));
        }
        WidgetKind::VirtualList { item_count, row_height, scroll_y, selected, items } => {
            let rh = *row_height * scale;
            let (first, end) = WidgetKind::visible_list_range(*item_count, *row_height, *scroll_y, rect.h / scale);
            for idx in first..end {
                let ry = rect.y + (idx as f32 * *row_height - *scroll_y) * scale;
                let row_r = Rect::new(rect.x, ry, rect.w, rh);
                if *selected == Some(idx) {
                    out.quads.push(solid(row_r, Vec4::new(accent.x, accent.y, accent.z, 0.35), 2.0));
                }
                let text = items.get(idx).map(String::as_str).unwrap_or("");
                push_text(text, Vec2::new(rect.x + 8.0 * scale, ry + 4.0 * scale), 14.0, text_col, out);
            }
        }
        WidgetKind::Tabs { labels, active } => {
            if !labels.is_empty() {
                let tw = rect.w / labels.len() as f32;
                for (i, lbl) in labels.iter().enumerate() {
                    let tr = Rect::new(rect.x + i as f32 * tw, rect.y, tw - 2.0, rect.h);
                    out.quads.push(solid(tr, if i == *active { accent } else { surface }, 4.0 * scale));
                    push_text(lbl, Vec2::new(tr.x + 8.0 * scale, tr.y + 6.0 * scale), 14.0, text_col, out);
                }
            }
        }
        WidgetKind::TextField(tf) => {
            let shown = if tf.text.is_empty() { tf.placeholder.as_str() } else { tf.text.as_str() };
            let col = if tf.text.is_empty() { Vec4::new(text_col.x, text_col.y, text_col.z, 0.5) } else { text_col };
            push_text(shown, Vec2::new(rect.x + 8.0 * scale, rect.y + 7.0 * scale), 15.0, col, out);
        }
        WidgetKind::Dropdown { options, selected, open } => {
            let cur = options.get(*selected).map(String::as_str).unwrap_or("");
            push_text(cur, Vec2::new(rect.x + 8.0 * scale, rect.y + 7.0 * scale), 15.0, text_col, out);
            if *open {
                for (i, opt) in options.iter().enumerate() {
                    let rr = Rect::new(rect.x, rect.y + (i + 1) as f32 * rect.h, rect.w, rect.h);
                    out.quads.push(solid(rr, surface, 2.0));
                    push_text(opt, Vec2::new(rr.x + 8.0 * scale, rr.y + 7.0 * scale), 14.0, text_col, out);
                }
            }
        }
        WidgetKind::KeyPrompt { key, action } => {
            let kw = (key.len() as f32 * 9.0 + 12.0) * scale;
            out.quads.push(solid(Rect::new(rect.x, rect.y + 2.0, kw, rect.h - 4.0), accent, 4.0 * scale));
            push_text(key, Vec2::new(rect.x + 6.0 * scale, rect.y + 5.0 * scale), 13.0, Vec4::new(0.05, 0.05, 0.08, 1.0), out);
            push_text(action, Vec2::new(rect.x + kw + 6.0 * scale, rect.y + 5.0 * scale), 14.0, text_col, out);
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
                out.paths.push(DrawPath { path: p, clip, fill: Some(fill), stroke: Some((text_col, 1.0)), opacity, blend: n.style.blend });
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
                push_text(&p.text, rect.pos_add(p.pos * scale), 18.0, col, out);
            }
        }
        WidgetKind::Subtitles(entries) => {
            if let Some(last) = entries.last() {
                let line = format!("{}: {}", last.speaker, last.text);
                push_text(&line, Vec2::new(rect.x + 8.0 * scale, rect.y + 4.0 * scale), 16.0, text_col, out);
            }
        }
        WidgetKind::Tooltip { text, open: true } => {
            out.quads.push(solid(rect, surface, 4.0 * scale));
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

trait RectExt {
    fn pos_add(self, p: Vec2) -> Vec2;
}
impl RectExt for Rect {
    fn pos_add(self, p: Vec2) -> Vec2 {
        Vec2::new(self.x + p.x, self.y + p.y)
    }
}
