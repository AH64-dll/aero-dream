//! Incremental UI tree and layout solver: row, col, wrap, grid, stack, absolute, HUD anchors, RTL.
use crate::draw::Rect;
use crate::text::FontProvider;
use crate::theme::Style;
use crate::widgets::WidgetKind;
use aero_math::Vec2;

/// Stable node handle inside a `UiTree`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(pub u32);

/// Sizing rule along one axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SizeVal {
    Auto,
    Px(f32),
    Percent(f32),
    Grow(f32),
}

/// Container child placement mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutMode {
    Row,
    Column,
    Wrap,
    Grid(u32),
    Stack,
}

/// Four-sided padding or safe-area inset in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edges {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Edges {
    pub const fn all(v: f32) -> Self {
        Self { top: v, right: v, bottom: v, left: v }
    }
    pub const fn xy(x: f32, y: f32) -> Self {
        Self { top: y, right: x, bottom: y, left: x }
    }
}

/// HUD anchor preset relative to the safe-area viewport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    TopLeft,
    TopCenter,
    TopRight,
    MidLeft,
    Center,
    MidRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
    Stretch,
}

/// Layout constraints for one UI node.
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutSpec {
    pub mode: LayoutMode,
    pub width: SizeVal,
    pub height: SizeVal,
    pub min_size: Vec2,
    pub max_size: Vec2,
    pub aspect: Option<f32>,
    pub padding: Edges,
    pub gap: Vec2,
    pub scroll: Vec2,
    pub clip: bool,
    pub absolute: bool,
    pub pos: Vec2,
    pub anchor: Option<Anchor>,
    pub rtl: bool,
}

impl Default for LayoutSpec {
    fn default() -> Self {
        Self {
            mode: LayoutMode::Column,
            width: SizeVal::Auto,
            height: SizeVal::Auto,
            min_size: Vec2::ZERO,
            max_size: Vec2::new(1.0e6, 1.0e6),
            aspect: None,
            padding: Edges::default(),
            gap: Vec2::ZERO,
            scroll: Vec2::ZERO,
            clip: false,
            absolute: false,
            pos: Vec2::ZERO,
            anchor: None,
            rtl: false,
        }
    }
}

/// One node in the retained UI tree.
#[derive(Clone, Debug)]
pub struct UiNode {
    pub id: NodeId,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub layout: LayoutSpec,
    pub style: Style,
    pub widget: WidgetKind,
    pub label: String,
    pub icon: Option<String>,
    pub focusable: bool,
    pub enabled: bool,
    pub visible: bool,
    pub tab_index: i32,
    pub draggable: bool,
    pub drop_target: bool,
    pub computed: Rect,
    pub content_size: Vec2,
    pub dirty: bool,
}

/// Retained UI tree with dirty-tracking so unchanged frames skip layout and paint completely.
#[derive(Clone, Debug, Default)]
pub struct UiTree {
    pub nodes: Vec<UiNode>,
    pub root: Option<NodeId>,
    pub focused: Option<NodeId>,
    pub hovered: Option<NodeId>,
    pub active: Option<NodeId>,
    pub last_viewport: Vec2,
    pub last_safe: Edges,
    pub last_scale: f32,
    pub layout_runs: usize,
    pub last_relaid_out: usize,
    pub paint_dirty: bool,
}

impl UiTree {
    pub fn new() -> Self {
        Self { last_scale: 1.0, paint_dirty: true, ..Self::default() }
    }

    pub fn add_node(
        &mut self,
        parent: Option<NodeId>,
        widget: WidgetKind,
        layout: LayoutSpec,
        style: Style,
    ) -> NodeId {
        let id = NodeId(self.nodes.len() as u32);
        let focusable = widget.is_focusable();
        let node = UiNode {
            id,
            parent,
            children: Vec::new(),
            layout,
            style,
            widget,
            label: String::new(),
            icon: None,
            focusable,
            enabled: true,
            visible: true,
            tab_index: 0,
            draggable: false,
            drop_target: false,
            computed: Rect::default(),
            content_size: Vec2::ZERO,
            dirty: true,
        };
        self.nodes.push(node);
        if let Some(pid) = parent {
            if let Some(p) = self.nodes.get_mut(pid.0 as usize) {
                p.children.push(id);
            }
            self.mark_dirty(pid);
        } else {
            self.root = Some(id);
        }
        self.paint_dirty = true;
        id
    }

    pub fn get(&self, id: NodeId) -> Option<&UiNode> {
        self.nodes.get(id.0 as usize)
    }

    pub fn get_mut(&mut self, id: NodeId) -> Option<&mut UiNode> {
        self.paint_dirty = true;
        self.nodes.get_mut(id.0 as usize)
    }

    pub fn set_label(&mut self, id: NodeId, label: impl Into<String>) {
        if let Some(n) = self.nodes.get_mut(id.0 as usize) {
            n.label = label.into();
            self.paint_dirty = true;
        }
    }

    fn measure_node(
        &self,
        idx: usize,
        font: &dyn FontProvider,
        scale: f32,
        avail_w: f32,
        rtl: bool,
    ) -> Vec2 {
        let n = &self.nodes[idx];
        let own = n.widget.measure(font, scale, avail_w, rtl);
        if n.children.is_empty() || !matches!(n.widget, WidgetKind::Container) {
            return own;
        }
        let spec = &n.layout;
        let pad_x = (spec.padding.left + spec.padding.right) * scale;
        let gap = spec.gap * scale;
        let inner_w = match spec.width {
            SizeVal::Px(p) => (p * scale - pad_x).max(0.0),
            SizeVal::Percent(pct) => (avail_w * pct - pad_x).max(0.0),
            _ => (avail_w - pad_x).max(0.0),
        };
        let mut w = 0.0f32;
        let mut h = 0.0f32;
        let mut count = 0usize;
        for &cid in &n.children {
            let cn = &self.nodes[cid.0 as usize];
            if !cn.visible || cn.layout.absolute || cn.layout.anchor.is_some() {
                continue;
            }
            let c_avail_w = match cn.layout.width {
                SizeVal::Percent(pct) => (inner_w * pct).max(0.0),
                _ => inner_w,
            };
            let cs = self.measure_node(cid.0 as usize, font, scale, c_avail_w, rtl || cn.layout.rtl);
            let c_px = (cn.layout.padding.left + cn.layout.padding.right) * scale;
            let c_py = (cn.layout.padding.top + cn.layout.padding.bottom) * scale;
            let cw = match cn.layout.width {
                SizeVal::Px(p) => p * scale,
                SizeVal::Percent(pct) => (inner_w * pct).max(0.0),
                _ => cs.x + c_px,
            };
            let ch = match cn.layout.height {
                SizeVal::Px(p) => p * scale,
                _ => cs.y + c_py,
            };
            match spec.mode {
                LayoutMode::Row => {
                    w += cw;
                    h = h.max(ch);
                }
                LayoutMode::Column | LayoutMode::Wrap | LayoutMode::Grid(_) => {
                    w = w.max(cw);
                    h += ch;
                }
                LayoutMode::Stack => {
                    w = w.max(cw);
                    h = h.max(ch);
                }
            }
            count += 1;
        }
        if count > 1 {
            match spec.mode {
                LayoutMode::Row => w += (count - 1) as f32 * gap.x,
                LayoutMode::Column | LayoutMode::Wrap | LayoutMode::Grid(_) => h += (count - 1) as f32 * gap.y,
                LayoutMode::Stack => {}
            }
        }
        // `layout_node` adds pad again when resolving `Auto`, so return inner content only.
        Vec2::new(w.max(own.x), h.max(own.y))
    }

    /// Mark a node and all ancestors dirty so the next incremental layout pass updates them.
    pub fn mark_dirty(&mut self, id: NodeId) {
        let mut cur = Some(id);
        let mut guard = 0usize;
        while let Some(nid) = cur {
            if guard > self.nodes.len() {
                break;
            }
            guard += 1;
            let Some(n) = self.nodes.get_mut(nid.0 as usize) else { break };
            n.dirty = true;
            cur = n.parent;
        }
        self.paint_dirty = true;
    }

    /// Lay out only dirty nodes; returns `true` if any work ran.
    pub fn layout(
        &mut self,
        viewport: Vec2,
        safe_area: Edges,
        scale: f32,
        font: &dyn FontProvider,
    ) -> bool {
        let scale = if scale > 0.0 && scale.is_finite() { scale } else { 1.0 };
        let Some(root) = self.root else {
            self.last_relaid_out = 0;
            return false;
        };
        let env_changed = viewport != self.last_viewport
            || safe_area != self.last_safe
            || (scale - self.last_scale).abs() > 1e-6;
        if !env_changed && !self.nodes[root.0 as usize].dirty {
            self.last_relaid_out = 0;
            return false;
        }
        if env_changed {
            for n in &mut self.nodes {
                n.dirty = true;
            }
            self.last_viewport = viewport;
            self.last_safe = safe_area;
            self.last_scale = scale;
            self.paint_dirty = true;
        }
        let usable = Rect::new(
            safe_area.left * scale,
            safe_area.top * scale,
            (viewport.x - (safe_area.left + safe_area.right) * scale).max(0.0),
            (viewport.y - (safe_area.top + safe_area.bottom) * scale).max(0.0),
        );
        self.last_relaid_out = 0;
        self.layout_node(root, usable, scale, font, false);
        self.layout_runs += 1;
        true
    }

    fn layout_node(
        &mut self,
        id: NodeId,
        avail: Rect,
        scale: f32,
        font: &dyn FontProvider,
        parent_rtl: bool,
    ) {
        let idx = id.0 as usize;
        if !self.nodes[idx].visible {
            self.nodes[idx].computed = Rect::default();
            self.nodes[idx].dirty = false;
            return;
        }
        if !self.nodes[idx].dirty && self.nodes[idx].computed == avail {
            return;
        }
        self.last_relaid_out += 1;
        let spec = self.nodes[idx].layout.clone();
        let rtl = spec.rtl || parent_rtl;
        let pad = Edges {
            top: spec.padding.top * scale,
            right: (if rtl { spec.padding.left } else { spec.padding.right }) * scale,
            bottom: spec.padding.bottom * scale,
            left: (if rtl { spec.padding.right } else { spec.padding.left }) * scale,
        };
        let gap = spec.gap * scale;
        let intrinsic = self.measure_node(idx, font, scale, (avail.w - pad.left - pad.right).max(0.0), rtl);
        let stretch_text = matches!(
            &self.nodes[idx].widget,
            WidgetKind::Text { align, .. } if *align != crate::text::TextAlign::Start
        ) && spec.width == SizeVal::Auto;
        let mut w = if stretch_text {
            avail.w.max(intrinsic.x + pad.left + pad.right)
        } else {
            resolve_size(spec.width, avail.w, intrinsic.x + pad.left + pad.right, scale)
        };
        let mut h = resolve_size(spec.height, avail.h, intrinsic.y + pad.top + pad.bottom, scale);
        w = w.clamp(spec.min_size.x * scale, spec.max_size.x * scale);
        h = h.clamp(spec.min_size.y * scale, spec.max_size.y * scale);
        if let Some(aspect) = spec.aspect {
            if aspect > 0.0 {
                if spec.width != SizeVal::Auto {
                    h = w / aspect;
                } else {
                    w = h * aspect;
                }
            }
        }
        let rect = if let Some(anchor) = spec.anchor {
            place_anchor(anchor, avail, Vec2::new(w, h), spec.pos * scale, rtl)
        } else if spec.absolute {
            let x = if rtl { avail.x + avail.w - w - spec.pos.x * scale } else { avail.x + spec.pos.x * scale };
            Rect::new(x, avail.y + spec.pos.y * scale, w, h)
        } else {
            Rect::new(avail.x, avail.y, w, h)
        };
        self.nodes[idx].computed = rect;
        self.nodes[idx].dirty = false;

        let inner = Rect::new(
            rect.x + pad.left,
            rect.y + pad.top,
            (rect.w - pad.left - pad.right).max(0.0),
            (rect.h - pad.top - pad.bottom).max(0.0),
        );
        let scroll = spec.scroll * scale;
        let children = self.nodes[idx].children.clone();
        if children.is_empty() {
            self.nodes[idx].content_size = intrinsic;
            return;
        }
        let mut flow_kids = Vec::new();
        for &cid in &children {
            let cs = self.nodes[cid.0 as usize].layout.clone();
            if !self.nodes[cid.0 as usize].visible {
                continue;
            }
            if cs.absolute || cs.anchor.is_some() {
                self.layout_node(cid, inner, scale, font, rtl);
            } else {
                flow_kids.push(cid);
            }
        }
        let used = match spec.mode {
            LayoutMode::Row => self.layout_linear(&flow_kids, inner, gap, scale, font, rtl, true, scroll),
            LayoutMode::Column => self.layout_linear(&flow_kids, inner, gap, scale, font, rtl, false, scroll),
            LayoutMode::Wrap => self.layout_wrap(&flow_kids, inner, gap, scale, font, rtl, scroll),
            LayoutMode::Grid(cols) => self.layout_grid(&flow_kids, inner, gap, cols.max(1), scale, font, rtl, scroll),
            LayoutMode::Stack => {
                let mut mx = Vec2::ZERO;
                for &cid in &flow_kids {
                    self.layout_node(cid, inner, scale, font, rtl);
                    let r = self.nodes[cid.0 as usize].computed;
                    mx = mx.max(Vec2::new(r.w, r.h));
                }
                mx
            }
        };
        self.nodes[idx].content_size = used;
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_linear(
        &mut self,
        kids: &[NodeId],
        inner: Rect,
        gap: Vec2,
        scale: f32,
        font: &dyn FontProvider,
        rtl: bool,
        is_row: bool,
        scroll: Vec2,
    ) -> Vec2 {
        let count = kids.len();
        let total_gap = if count > 1 {
            (count - 1) as f32 * if is_row { gap.x } else { gap.y }
        } else {
            0.0
        };
        let avail_main = if is_row { inner.w } else { inner.h };
        let mut fixed_sum = 0.0f32;
        let mut grow_sum = 0.0f32;
        let mut base_sizes = vec![0.0f32; count];
        for (i, &cid) in kids.iter().enumerate() {
            let n = &self.nodes[cid.0 as usize];
            let sz = if is_row { n.layout.width } else { n.layout.height };
            let intr = self.measure_node(cid.0 as usize, font, scale, inner.w, rtl);
            let n = &self.nodes[cid.0 as usize];
            let pad_m = if is_row {
                (n.layout.padding.left + n.layout.padding.right) * scale
            } else {
                (n.layout.padding.top + n.layout.padding.bottom) * scale
            };
            match sz {
                SizeVal::Grow(wt) => grow_sum += wt.max(0.0),
                SizeVal::Px(p) => {
                    let v = p * scale;
                    base_sizes[i] = v;
                    fixed_sum += v;
                }
                SizeVal::Percent(pct) => {
                    let v = avail_main * pct;
                    base_sizes[i] = v;
                    fixed_sum += v;
                }
                SizeVal::Auto => {
                    let v = (if is_row { intr.x } else { intr.y }) + pad_m;
                    let v = v.max(if is_row { n.layout.min_size.x } else { n.layout.min_size.y } * scale);
                    base_sizes[i] = v;
                    fixed_sum += v;
                }
            }
        }
        let rem = (avail_main - fixed_sum - total_gap).max(0.0);
        let mut cursor = 0.0f32;
        let mut cross_max = 0.0f32;
        let iter_order: Vec<usize> = if is_row && rtl {
            (0..count).rev().collect()
        } else {
            (0..count).collect()
        };
        for i in iter_order {
            let cid = kids[i];
            let sz = if is_row { self.nodes[cid.0 as usize].layout.width } else { self.nodes[cid.0 as usize].layout.height };
            let main = match sz {
                SizeVal::Grow(wt) if grow_sum > 0.0 => rem * (wt.max(0.0) / grow_sum),
                _ => base_sizes[i],
            };
            let cell = if is_row {
                Rect::new(inner.x + cursor - scroll.x, inner.y - scroll.y, main, inner.h)
            } else {
                Rect::new(inner.x - scroll.x, inner.y + cursor - scroll.y, inner.w, main)
            };
            self.nodes[cid.0 as usize].dirty = true;
            self.layout_node(cid, cell, scale, font, rtl);
            let r = self.nodes[cid.0 as usize].computed;
            cursor += (if is_row { r.w } else { r.h }) + if is_row { gap.x } else { gap.y };
            cross_max = cross_max.max(if is_row { r.h } else { r.w });
        }
        let used_main = (cursor - if count > 0 { if is_row { gap.x } else { gap.y } } else { 0.0 }).max(0.0);
        if is_row { Vec2::new(used_main, cross_max) } else { Vec2::new(cross_max, used_main) }
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_wrap(
        &mut self,
        kids: &[NodeId],
        inner: Rect,
        gap: Vec2,
        scale: f32,
        font: &dyn FontProvider,
        rtl: bool,
        scroll: Vec2,
    ) -> Vec2 {
        let mut x = 0.0f32;
        let mut y = 0.0f32;
        let mut row_h = 0.0f32;
        let mut max_w = 0.0f32;
        for &cid in kids {
            let tmp = Rect::new(0.0, 0.0, inner.w, inner.h);
            self.nodes[cid.0 as usize].dirty = true;
            self.layout_node(cid, tmp, scale, font, rtl);
            let sz = self.nodes[cid.0 as usize].computed;
            if x > 0.0 && x + sz.w > inner.w {
                x = 0.0;
                y += row_h + gap.y;
                row_h = 0.0;
            }
            let draw_x = if rtl { inner.x + inner.w - x - sz.w } else { inner.x + x };
            self.nodes[cid.0 as usize].computed = Rect::new(draw_x - scroll.x, inner.y + y - scroll.y, sz.w, sz.h);
            x += sz.w + gap.x;
            max_w = max_w.max(x);
            row_h = row_h.max(sz.h);
        }
        Vec2::new(max_w, y + row_h)
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_grid(
        &mut self,
        kids: &[NodeId],
        inner: Rect,
        gap: Vec2,
        cols: u32,
        scale: f32,
        font: &dyn FontProvider,
        rtl: bool,
        scroll: Vec2,
    ) -> Vec2 {
        let c = cols as usize;
        let cell_w = ((inner.w - gap.x * (c.saturating_sub(1) as f32)) / c as f32).max(0.0);
        let mut y = 0.0f32;
        let mut row_h = 0.0f32;
        for (i, &cid) in kids.iter().enumerate() {
            let col = i % c;
            if i > 0 && col == 0 {
                y += row_h + gap.y;
                row_h = 0.0;
            }
            let draw_col = if rtl { c - 1 - col } else { col };
            let cell = Rect::new(
                inner.x + draw_col as f32 * (cell_w + gap.x) - scroll.x,
                inner.y + y - scroll.y,
                cell_w,
                inner.h,
            );
            self.nodes[cid.0 as usize].dirty = true;
            self.layout_node(cid, cell, scale, font, rtl);
            row_h = row_h.max(self.nodes[cid.0 as usize].computed.h);
        }
        Vec2::new(inner.w, y + row_h)
    }
}

fn resolve_size(val: SizeVal, parent: f32, auto_sz: f32, scale: f32) -> f32 {
    match val {
        SizeVal::Auto => auto_sz,
        SizeVal::Px(p) => p * scale,
        SizeVal::Percent(pct) => (parent * pct).max(0.0),
        SizeVal::Grow(_) => parent.max(0.0),
    }
}

fn place_anchor(anchor: Anchor, avail: Rect, sz: Vec2, off: Vec2, rtl: bool) -> Rect {
    let eff_x = if rtl { -off.x } else { off.x };
    if anchor == Anchor::Stretch {
        return Rect::new(avail.x + off.x, avail.y + off.y, (avail.w - off.x * 2.0).max(0.0), (avail.h - off.y * 2.0).max(0.0));
    }
    let ax = match anchor {
        Anchor::TopLeft | Anchor::MidLeft | Anchor::BottomLeft => if rtl { avail.w - sz.x } else { 0.0 },
        Anchor::TopCenter | Anchor::Center | Anchor::BottomCenter => (avail.w - sz.x) * 0.5,
        Anchor::TopRight | Anchor::MidRight | Anchor::BottomRight => if rtl { 0.0 } else { avail.w - sz.x },
        Anchor::Stretch => 0.0,
    };
    let ay = match anchor {
        Anchor::TopLeft | Anchor::TopCenter | Anchor::TopRight => 0.0,
        Anchor::MidLeft | Anchor::Center | Anchor::MidRight => (avail.h - sz.y) * 0.5,
        Anchor::BottomLeft | Anchor::BottomCenter | Anchor::BottomRight => avail.h - sz.y,
        Anchor::Stretch => 0.0,
    };
    Rect::new(avail.x + ax + eff_x, avail.y + ay + off.y, sz.x, sz.y)
}
