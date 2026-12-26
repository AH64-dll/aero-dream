//! Input dispatch: mouse, touch, keyboard, pad, capture, bubbling, drag-drop, directional focus.
use crate::layout::{NodeId, UiTree};
use crate::widgets::WidgetKind;
use aero_math::Vec2;

/// Direction for gamepad/keyboard spatial focus movement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusDir {
    Up,
    Down,
    Left,
    Right,
}

/// Abstract keyboard keys consumed by widgets and navigation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Enter,
    Space,
    Escape,
    Tab,
    Backspace,
    Left,
    Right,
    Up,
    Down,
    Char(char),
    Undo,
    Redo,
    SelectAll,
}

/// Unified input event covering mouse, touch, keyboard, and gamepad.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InputEvent {
    PointerMove { pointer_id: u32, pos: Vec2 },
    PointerDown { pointer_id: u32, pos: Vec2, button: u8 },
    PointerUp { pointer_id: u32, pos: Vec2, button: u8 },
    Scroll { pos: Vec2, delta: Vec2 },
    KeyDown(Key),
    FocusMove(FocusDir),
    Confirm,
    Cancel,
}

/// High-level action produced by feeding an `InputEvent` into a `UiTree`.
#[derive(Clone, Debug, PartialEq)]
pub enum UiEvent {
    Clicked(NodeId),
    Toggled(NodeId, bool),
    SliderChanged(NodeId, f32),
    TabChanged(NodeId, usize),
    TextChanged(NodeId, String),
    DropdownSelected(NodeId, usize),
    ListSelected(NodeId, usize),
    FocusChanged(Option<NodeId>),
    DragStart { from: NodeId, pos: Vec2 },
    Dropped { from: NodeId, to: NodeId },
    Cancelled,
}

/// Persistent pointer capture and drag-and-drop state.
#[derive(Clone, Debug, Default)]
pub struct InputState {
    pub pointer_pos: Vec2,
    pub captured: Option<NodeId>,
    pub drag_origin: Option<(NodeId, Vec2)>,
    pub dragging: Option<NodeId>,
    pub drag_threshold: f32,
}

impl InputState {
    pub fn new() -> Self {
        Self { drag_threshold: 6.0, ..Self::default() }
    }

    /// Process one input event, returning bubbled `UiEvent`s and updating widget state.
    pub fn handle(&mut self, tree: &mut UiTree, ev: InputEvent) -> Vec<UiEvent> {
        let mut out = Vec::new();
        match ev {
            InputEvent::PointerMove { pos, .. } => {
                self.pointer_pos = pos;
                if let Some((from, start)) = self.drag_origin {
                    if self.dragging.is_none() && (pos - start).length() >= self.drag_threshold {
                        self.dragging = Some(from);
                        out.push(UiEvent::DragStart { from, pos });
                    }
                }
                if let Some(cap) = self.captured {
                    self.update_slider(tree, cap, pos, &mut out);
                } else {
                    tree.hovered = hit_test(tree, pos);
                }
            }
            InputEvent::PointerDown { pos, .. } => {
                self.pointer_pos = pos;
                let hit = hit_test(tree, pos);
                if let Some(nid) = hit {
                    self.captured = Some(nid);
                    tree.active = Some(nid);
                    if tree.nodes[nid.0 as usize].draggable {
                        self.drag_origin = Some((nid, pos));
                    }
                    if tree.nodes[nid.0 as usize].focusable && tree.nodes[nid.0 as usize].enabled {
                        if tree.focused != Some(nid) {
                            tree.focused = Some(nid);
                            out.push(UiEvent::FocusChanged(Some(nid)));
                        }
                    }
                    self.update_slider(tree, nid, pos, &mut out);
                    tree.paint_dirty = true;
                }
            }
            InputEvent::PointerUp { pos, .. } => {
                self.pointer_pos = pos;
                let hit = hit_test(tree, pos);
                if let Some(drag_from) = self.dragging.take() {
                    if let Some(target) = find_drop_target(tree, pos) {
                        out.push(UiEvent::Dropped { from: drag_from, to: target });
                    }
                } else if let Some(cap) = self.captured {
                    if hit == Some(cap) {
                        bubble_activate(tree, cap, pos, &mut out);
                    }
                }
                self.drag_origin = None;
                self.captured = None;
                tree.active = None;
                tree.paint_dirty = true;
            }
            InputEvent::Scroll { pos, delta } => {
                if let Some(mut cur) = hit_test(tree, pos) {
                    for _ in 0..tree.nodes.len() {
                        let n = &mut tree.nodes[cur.0 as usize];
                        if let WidgetKind::VirtualList { scroll_y, item_count, row_height, .. } = &mut n.widget {
                            let max_y = (*item_count as f32 * *row_height - n.computed.h).max(0.0);
                            *scroll_y = (*scroll_y - delta.y).clamp(0.0, max_y);
                            tree.paint_dirty = true;
                            break;
                        }
                        if n.layout.clip {
                            let max_x = (n.content_size.x - n.computed.w).max(0.0);
                            let max_y = (n.content_size.y - n.computed.h).max(0.0);
                            n.layout.scroll.x = (n.layout.scroll.x - delta.x).clamp(0.0, max_x);
                            n.layout.scroll.y = (n.layout.scroll.y - delta.y).clamp(0.0, max_y);
                            tree.mark_dirty(cur);
                            break;
                        }
                        match n.parent {
                            Some(p) => cur = p,
                            None => break,
                        }
                    }
                }
            }
            InputEvent::FocusMove(dir) => {
                if let Some(fid) = tree.focused {
                    if let Some(ev) = adjust_focused_widget(tree, fid, dir) {
                        out.push(ev);
                        return out;
                    }
                }
                let next = move_focus(tree, dir);
                if next != tree.focused {
                    tree.focused = next;
                    tree.paint_dirty = true;
                    out.push(UiEvent::FocusChanged(next));
                }
            }
            InputEvent::Confirm => {
                if let Some(fid) = tree.focused {
                    let center = tree.nodes[fid.0 as usize].computed.center();
                    bubble_activate(tree, fid, center, &mut out);
                }
            }
            InputEvent::Cancel => out.push(UiEvent::Cancelled),
            InputEvent::KeyDown(key) => {
                let in_text = tree.focused.is_some_and(|fid| {
                    matches!(tree.nodes.get(fid.0 as usize).map(|n| &n.widget), Some(WidgetKind::TextField(_)))
                });
                match key {
                    Key::Left if in_text => {
                        if let Some(fid) = tree.focused {
                            handle_text_key(tree, fid, key, &mut out);
                        }
                    }
                    Key::Right if in_text => {
                        if let Some(fid) = tree.focused {
                            handle_text_key(tree, fid, key, &mut out);
                        }
                    }
                    Key::Up => return self.handle(tree, InputEvent::FocusMove(FocusDir::Up)),
                    Key::Down => return self.handle(tree, InputEvent::FocusMove(FocusDir::Down)),
                    Key::Left => return self.handle(tree, InputEvent::FocusMove(FocusDir::Left)),
                    Key::Right => return self.handle(tree, InputEvent::FocusMove(FocusDir::Right)),
                    Key::Tab => {
                        let next = cycle_focus(tree);
                        tree.focused = next;
                        tree.paint_dirty = true;
                        out.push(UiEvent::FocusChanged(next));
                    }
                    Key::Enter | Key::Space => return self.handle(tree, InputEvent::Confirm),
                    Key::Escape => out.push(UiEvent::Cancelled),
                    other => {
                        if let Some(fid) = tree.focused {
                            handle_text_key(tree, fid, other, &mut out);
                        }
                    }
                }
            }
        }
        out
    }

    fn update_slider(&self, tree: &mut UiTree, nid: NodeId, pos: Vec2, out: &mut Vec<UiEvent>) {
        let Some(n) = tree.nodes.get_mut(nid.0 as usize) else { return };
        if !n.enabled {
            return;
        }
        let rect = n.computed;
        let rtl = n.layout.rtl;
        if let WidgetKind::Slider { value, min, max } = &mut n.widget {
            if rect.w > 1.0 {
                let raw = ((pos.x - rect.x) / rect.w).clamp(0.0, 1.0);
                let t = if rtl { 1.0 - raw } else { raw };
                let next = *min + (*max - *min) * t;
                if (next - *value).abs() > 1e-5 {
                    *value = next;
                    tree.paint_dirty = true;
                    out.push(UiEvent::SliderChanged(nid, next));
                }
            }
        }
    }
}

/// Depth-first reverse hit-test respecting visibility and clip rects.
pub fn hit_test(tree: &UiTree, pos: Vec2) -> Option<NodeId> {
    let root = tree.root?;
    let clip = Rect::new(-1.0e6, -1.0e6, 2.0e6, 2.0e6);
    hit_rec(tree, root, pos, clip)
}

use crate::draw::Rect;

fn hit_rec(tree: &UiTree, id: NodeId, pos: Vec2, clip: Rect) -> Option<NodeId> {
    let n = tree.nodes.get(id.0 as usize)?;
    if !n.visible {
        return None;
    }
    let next_clip = if n.layout.clip { clip.intersect(n.computed) } else { clip };
    for &cid in n.children.iter().rev() {
        if let Some(h) = hit_rec(tree, cid, pos, next_clip) {
            return Some(h);
        }
    }
    if n.computed.intersect(clip).contains(pos) && !matches!(n.widget, WidgetKind::Container) {
        return Some(id);
    }
    if n.computed.intersect(clip).contains(pos) && n.drop_target {
        return Some(id);
    }
    None
}

fn find_drop_target(tree: &UiTree, pos: Vec2) -> Option<NodeId> {
    for n in tree.nodes.iter().rev() {
        if n.visible && n.drop_target && n.computed.contains(pos) {
            return Some(n.id);
        }
    }
    None
}

/// Lets gamepad/keyboard arrows nudge sliders (Left/Right) and move list selection (Up/Down).
fn adjust_focused_widget(tree: &mut UiTree, fid: NodeId, dir: FocusDir) -> Option<UiEvent> {
    let n = tree.nodes.get_mut(fid.0 as usize)?;
    if !n.enabled || !n.visible {
        return None;
    }
    let rtl = n.layout.rtl;
    match (&mut n.widget, dir) {
        (WidgetKind::Slider { value, min, max }, FocusDir::Left | FocusDir::Right) => {
            let span = (*max - *min).max(1e-5);
            let step = span * 0.05;
            let inc = if rtl { dir == FocusDir::Left } else { dir == FocusDir::Right };
            let next = if inc { *value + step } else { *value - step }.clamp(*min, *max);
            if (next - *value).abs() <= 1e-6 {
                return None;
            }
            *value = next;
            tree.paint_dirty = true;
            Some(UiEvent::SliderChanged(fid, next))
        }
        (WidgetKind::VirtualList { item_count, row_height, scroll_y, selected, .. }, FocusDir::Up | FocusDir::Down) => {
            if *item_count == 0 {
                return None;
            }
            let cur = selected.unwrap_or(0);
            let next = if dir == FocusDir::Down {
                if cur + 1 >= *item_count { return None; }
                cur + 1
            } else {
                if cur == 0 { return None; }
                cur - 1
            };
            *selected = Some(next);
            let rh = (*row_height).max(1.0);
            let vis_h = (n.computed.h / tree.last_scale.max(0.1)).max(rh);
            let row_top = next as f32 * rh;
            if row_top < *scroll_y {
                *scroll_y = row_top;
            } else if row_top + rh > *scroll_y + vis_h {
                *scroll_y = row_top + rh - vis_h;
            }
            tree.paint_dirty = true;
            Some(UiEvent::ListSelected(fid, next))
        }
        _ => None,
    }
}

fn bubble_activate(tree: &mut UiTree, target: NodeId, pos: Vec2, out: &mut Vec<UiEvent>) {
    let mut cur = Some(target);
    for _ in 0..tree.nodes.len() {
        let Some(nid) = cur else { break };
        let Some(n) = tree.nodes.get_mut(nid.0 as usize) else { break };
        if !n.enabled {
            cur = n.parent;
            continue;
        }
        let rect = n.computed;
        let handled = match &mut n.widget {
            WidgetKind::Button { .. } => {
                out.push(UiEvent::Clicked(nid));
                true
            }
            WidgetKind::Toggle { checked, .. } => {
                *checked = !*checked;
                out.push(UiEvent::Toggled(nid, *checked));
                true
            }
            WidgetKind::Tabs { labels, active } if !labels.is_empty() => {
                let t = ((pos.x - rect.x) / rect.w.max(1.0)).clamp(0.0, 0.9999);
                *active = (t * labels.len() as f32) as usize;
                out.push(UiEvent::TabChanged(nid, *active));
                true
            }
            WidgetKind::Dropdown { options, selected, open } => {
                if *open && !options.is_empty() && pos.y > rect.y + rect.h * 0.5 {
                    let row = ((pos.y - rect.y) / rect.h.max(1.0)) as usize;
                    *selected = row.min(options.len() - 1);
                    *open = false;
                    out.push(UiEvent::DropdownSelected(nid, *selected));
                } else {
                    *open = !*open;
                }
                true
            }
            WidgetKind::VirtualList { item_count, row_height, scroll_y, selected, .. } if *item_count > 0 => {
                let idx = (((pos.y - rect.y) + *scroll_y) / row_height.max(1.0)) as usize;
                let clamped = idx.min(*item_count - 1);
                *selected = Some(clamped);
                out.push(UiEvent::ListSelected(nid, clamped));
                true
            }
            _ => false,
        };
        if handled {
            tree.paint_dirty = true;
            return;
        }
        cur = n.parent;
    }
}

fn handle_text_key(tree: &mut UiTree, fid: NodeId, key: Key, out: &mut Vec<UiEvent>) {
    let Some(n) = tree.nodes.get_mut(fid.0 as usize) else { return };
    if let WidgetKind::TextField(ref mut tf) = n.widget {
        match key {
            Key::Char(c) => tf.insert(&c.to_string()),
            Key::Backspace => tf.backspace(),
            Key::Left => { tf.move_cursor(-1, false); tree.paint_dirty = true; return; }
            Key::Right => { tf.move_cursor(1, false); tree.paint_dirty = true; return; }
            Key::Undo => { tf.undo(); }
            Key::Redo => { tf.redo(); }
            Key::SelectAll => tf.select_all(),
            _ => return,
        }
        let val = tf.text.clone();
        tree.paint_dirty = true;
        out.push(UiEvent::TextChanged(fid, val));
    }
}

/// Move focus spatially in `dir`; always returns a focusable node if at least one exists.
pub fn move_focus(tree: &UiTree, dir: FocusDir) -> Option<NodeId> {
    let candidates: Vec<(NodeId, Rect)> = tree
        .nodes
        .iter()
        .filter(|n| n.visible && n.enabled && n.focusable)
        .map(|n| (n.id, n.computed))
        .collect();
    if candidates.is_empty() {
        return None;
    }
    let Some(cur_id) = tree.focused else {
        return Some(candidates[0].0);
    };
    let Some((_, cur)) = candidates.iter().find(|(id, _)| *id == cur_id).copied() else {
        return Some(candidates[0].0);
    };
    let cur_c = cur.center();
    let dv = match dir {
        FocusDir::Up => Vec2::new(0.0, -1.0),
        FocusDir::Down => Vec2::new(0.0, 1.0),
        FocusDir::Left => Vec2::new(-1.0, 0.0),
        FocusDir::Right => Vec2::new(1.0, 0.0),
    };
    let mut best: Option<(NodeId, f32)> = None;
    for &(id, r) in &candidates {
        if id == cur_id {
            continue;
        }
        let d = r.center() - cur_c;
        let along = d.dot(dv);
        if along <= 1.0 {
            continue;
        }
        let (cross, center_cross) = match dir {
            FocusDir::Up | FocusDir::Down => {
                let gap = if r.x >= cur.x + cur.w {
                    r.x - (cur.x + cur.w)
                } else if cur.x >= r.x + r.w {
                    cur.x - (r.x + r.w)
                } else {
                    0.0
                };
                (gap, d.x.abs())
            }
            FocusDir::Left | FocusDir::Right => {
                let gap = if r.y >= cur.y + cur.h {
                    r.y - (cur.y + cur.h)
                } else if cur.y >= r.y + r.h {
                    cur.y - (r.y + r.h)
                } else {
                    0.0
                };
                (gap, d.y.abs())
            }
        };
        let score = along + cross * 2.5 + center_cross * 0.05;
        if best.map(|b| score < b.1).unwrap_or(true) {
            best = Some((id, score));
        }
    }
    if let Some((id, _)) = best {
        return Some(id);
    }
    // Wrap-around fallback guarantees directional navigation always lands on a valid widget.
    let mut wrap_best = cur_id;
    let mut min_proj = f32::INFINITY;
    for &(id, r) in &candidates {
        let proj = r.center().dot(dv);
        if proj < min_proj {
            min_proj = proj;
            wrap_best = id;
        }
    }
    Some(wrap_best)
}

fn cycle_focus(tree: &UiTree) -> Option<NodeId> {
    let mut ids: Vec<(i32, NodeId)> = tree
        .nodes
        .iter()
        .filter(|n| n.visible && n.enabled && n.focusable)
        .map(|n| (n.tab_index, n.id))
        .collect();
    if ids.is_empty() {
        return None;
    }
    ids.sort_by_key(|&(ti, id)| (ti, id.0));
    if let Some(cur) = tree.focused {
        if let Some(pos) = ids.iter().position(|&(_, id)| id == cur) {
            return Some(ids[(pos + 1) % ids.len()].1);
        }
    }
    Some(ids[0].1)
}
