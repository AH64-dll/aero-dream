//! Retained widget states covering menus, HUDs, virtualized lists, and editable text fields.
use crate::a11y::Role;
use crate::draw::Path;
use crate::motion::TextEffect;
use crate::text::{layout_rich_text, FontProvider, TextAlign, TextSpan};
use aero_math::Vec2;

/// One floating damage popup entry.
#[derive(Clone, Debug, PartialEq)]
pub struct DamagePopup {
    pub text: String,
    pub pos: Vec2,
    pub vel: Vec2,
    pub life: f32,
    pub max_life: f32,
    pub color: [f32; 4],
}

/// One timed subtitle entry.
#[derive(Clone, Debug, PartialEq)]
pub struct SubtitleEntry {
    pub speaker: String,
    pub text: String,
    pub remaining: f32,
}

/// One minimap blip marker in normalized `-1..=1` map space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MinimapBlip {
    pub pos: Vec2,
    pub color: [f32; 4],
    pub radius: f32,
}

/// Reversible edit snapshot for `TextFieldState` undo/redo stacks.
#[derive(Clone, Debug, PartialEq, Eq)]
struct EditSnap {
    text: String,
    cursor: usize,
    sel_anchor: usize,
}

/// Editable text input with cursor, selection range, and undo/redo history.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextFieldState {
    pub text: String,
    pub placeholder: String,
    pub cursor: usize,
    pub sel_anchor: usize,
    undo: Vec<EditSnap>,
    redo: Vec<EditSnap>,
}

impl TextFieldState {
    pub fn new(text: impl Into<String>, placeholder: impl Into<String>) -> Self {
        let t = text.into();
        let len = t.len();
        Self {
            text: t,
            placeholder: placeholder.into(),
            cursor: len,
            sel_anchor: len,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    pub fn selection(&self) -> (usize, usize) {
        (self.cursor.min(self.sel_anchor), self.cursor.max(self.sel_anchor))
    }

    fn save_undo(&mut self) {
        self.undo.push(EditSnap {
            text: self.text.clone(),
            cursor: self.cursor,
            sel_anchor: self.sel_anchor,
        });
        if self.undo.len() > 128 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn insert(&mut self, s: &str) {
        self.save_undo();
        let (a, b) = self.selection();
        if a != b {
            self.text.drain(a..b);
            self.cursor = a;
        }
        self.text.insert_str(self.cursor, s);
        self.cursor += s.len();
        self.sel_anchor = self.cursor;
    }

    pub fn backspace(&mut self) {
        let (a, b) = self.selection();
        if a != b {
            self.save_undo();
            self.text.drain(a..b);
            self.cursor = a;
            self.sel_anchor = a;
            return;
        }
        if self.cursor == 0 {
            return;
        }
        self.save_undo();
        let mut prev = self.cursor - 1;
        while prev > 0 && !self.text.is_char_boundary(prev) {
            prev -= 1;
        }
        self.text.drain(prev..self.cursor);
        self.cursor = prev;
        self.sel_anchor = prev;
    }

    pub fn select_all(&mut self) {
        self.sel_anchor = 0;
        self.cursor = self.text.len();
    }

    /// Move the caret left (`-n`) or right (`+n`) by `n` Unicode scalar values.
    pub fn move_cursor(&mut self, dir: i32, extend_sel: bool) {
        let steps = dir.unsigned_abs();
        for _ in 0..steps {
            if dir < 0 && self.cursor > 0 {
                let mut p = self.cursor - 1;
                while p > 0 && !self.text.is_char_boundary(p) {
                    p -= 1;
                }
                self.cursor = p;
            } else if dir > 0 && self.cursor < self.text.len() {
                let mut p = self.cursor + 1;
                while p < self.text.len() && !self.text.is_char_boundary(p) {
                    p += 1;
                }
                self.cursor = p;
            } else {
                break;
            }
        }
        if !extend_sel {
            self.sel_anchor = self.cursor;
        }
    }

    pub fn undo(&mut self) -> bool {
        let Some(snap) = self.undo.pop() else { return false };
        self.redo.push(EditSnap {
            text: self.text.clone(),
            cursor: self.cursor,
            sel_anchor: self.sel_anchor,
        });
        self.text = snap.text;
        self.cursor = snap.cursor;
        self.sel_anchor = snap.sel_anchor;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(snap) = self.redo.pop() else { return false };
        self.undo.push(EditSnap {
            text: self.text.clone(),
            cursor: self.cursor,
            sel_anchor: self.sel_anchor,
        });
        self.text = snap.text;
        self.cursor = snap.cursor;
        self.sel_anchor = snap.sel_anchor;
        true
    }
}

/// Complete widget payload variants supported by `aero-ui`.
#[derive(Clone, Debug)]
pub enum WidgetKind {
    Container,
    Text {
        spans: Vec<TextSpan>,
        align: TextAlign,
        effect: Option<TextEffect>,
    },
    Button {
        label: String,
        font_size: f32,
        pressed: bool,
    },
    Toggle {
        label: String,
        checked: bool,
    },
    Slider {
        value: f32,
        min: f32,
        max: f32,
    },
    VirtualList {
        item_count: usize,
        row_height: f32,
        scroll_y: f32,
        selected: Option<usize>,
        items: Vec<String>,
    },
    Tabs {
        labels: Vec<String>,
        active: usize,
    },
    TextField(TextFieldState),
    Dropdown {
        options: Vec<String>,
        selected: usize,
        open: bool,
    },
    Dialog {
        title: String,
        modal: bool,
    },
    Tooltip {
        text: String,
        open: bool,
    },
    Progress {
        value: f32,
        label: String,
    },
    KeyPrompt {
        key: String,
        action: String,
    },
    RadialMenu {
        items: Vec<String>,
        selected: Option<usize>,
        inner_r: f32,
        outer_r: f32,
    },
    Minimap {
        heading_rad: f32,
        blips: Vec<MinimapBlip>,
    },
    DamageNumbers(Vec<DamagePopup>),
    Subtitles(Vec<SubtitleEntry>),
    HealthBar {
        value: f32,
        max: f32,
        trail: f32,
    },
    VectorPath {
        path: Path,
        fill: Option<[f32; 4]>,
        stroke: Option<([f32; 4], f32)>,
        trim_start: f32,
        trim_end: f32,
    },
}

impl WidgetKind {
    pub fn plain_text(text: impl Into<String>, size: f32, color: [f32; 4]) -> Self {
        WidgetKind::Text {
            spans: vec![TextSpan::plain(text, size, color)],
            align: TextAlign::Start,
            effect: None,
        }
    }

    pub fn is_focusable(&self) -> bool {
        matches!(
            self,
            WidgetKind::Button { .. }
                | WidgetKind::Toggle { .. }
                | WidgetKind::Slider { .. }
                | WidgetKind::VirtualList { .. }
                | WidgetKind::Tabs { .. }
                | WidgetKind::TextField(_)
                | WidgetKind::Dropdown { .. }
                | WidgetKind::RadialMenu { .. }
        )
    }

    pub fn role(&self) -> Role {
        match self {
            WidgetKind::Container | WidgetKind::VectorPath { .. } => Role::Panel,
            WidgetKind::Text { .. } | WidgetKind::DamageNumbers(_) => Role::Text,
            WidgetKind::Button { .. } => Role::Button,
            WidgetKind::Toggle { .. } => Role::Checkbox,
            WidgetKind::Slider { .. } => Role::Slider,
            WidgetKind::VirtualList { .. } => Role::List,
            WidgetKind::Tabs { .. } => Role::Tab,
            WidgetKind::TextField(_) => Role::TextField,
            WidgetKind::Dropdown { .. } => Role::Dropdown,
            WidgetKind::Dialog { .. } => Role::Dialog,
            WidgetKind::Tooltip { .. } => Role::Tooltip,
            WidgetKind::Progress { .. } => Role::ProgressBar,
            WidgetKind::KeyPrompt { .. } => Role::KeyPrompt,
            WidgetKind::RadialMenu { .. } => Role::RadialMenu,
            WidgetKind::Minimap { .. } => Role::Minimap,
            WidgetKind::Subtitles(_) => Role::Subtitle,
            WidgetKind::HealthBar { .. } => Role::HealthBar,
        }
    }

    /// Compute the visible `[start, end)` row range of a virtualized list.
    pub fn visible_list_range(
        item_count: usize,
        row_height: f32,
        scroll_y: f32,
        viewport_h: f32,
    ) -> (usize, usize) {
        if item_count == 0 || row_height <= 0.0 {
            return (0, 0);
        }
        let first = (scroll_y / row_height).floor().max(0.0) as usize;
        let vis = (viewport_h / row_height).ceil().max(1.0) as usize + 1;
        let end = (first + vis).min(item_count);
        (first.min(item_count), end)
    }

    /// Map a pointer offset relative to a radial menu center to the selected slice index.
    pub fn radial_hit(count: usize, delta: Vec2, inner_r: f32) -> Option<usize> {
        if count == 0 || delta.length() < inner_r {
            return None;
        }
        let mut ang = aero_math::atan2(delta.y, delta.x) + aero_math::PI * 0.5;
        while ang < 0.0 {
            ang += aero_math::TAU;
        }
        let slice = aero_math::TAU / count as f32;
        Some(((ang / slice) as usize) % count)
    }

    pub fn measure(&self, font: &dyn FontProvider, scale: f32, max_w: f32, rtl: bool) -> Vec2 {
        match self {
            WidgetKind::Text { spans, .. } => {
                let mut scaled = spans.clone();
                for s in &mut scaled {
                    s.size *= scale;
                }
                layout_rich_text(&scaled, font, if max_w > 0.0 { Some(max_w) } else { None }, rtl).size
            }
            WidgetKind::Button { label, font_size, .. } => {
                let tl = font.layout_text(label, *font_size * scale, None, rtl);
                Vec2::new(tl.size.x + 24.0 * scale, tl.size.y + 12.0 * scale)
            }
            WidgetKind::Toggle { label, .. } => {
                let tl = font.layout_text(label, 15.0 * scale, None, rtl);
                Vec2::new(tl.size.x + 34.0 * scale, tl.size.y.max(20.0 * scale))
            }
            WidgetKind::Slider { .. } | WidgetKind::Progress { .. } | WidgetKind::HealthBar { .. } => {
                Vec2::new(180.0 * scale, 22.0 * scale)
            }
            WidgetKind::TextField(_) => Vec2::new(220.0 * scale, 32.0 * scale),
            WidgetKind::Dropdown { .. } => Vec2::new(180.0 * scale, 32.0 * scale),
            WidgetKind::Tabs { labels, .. } => {
                let w: f32 = labels
                    .iter()
                    .map(|l| font.layout_text(l, 14.0 * scale, None, rtl).size.x + 20.0 * scale)
                    .sum();
                Vec2::new(w.max(60.0 * scale), 30.0 * scale)
            }
            WidgetKind::KeyPrompt { key, action } => {
                let kw = font.layout_text(key, 13.0 * scale, None, rtl).size.x + 12.0 * scale;
                let aw = font.layout_text(action, 14.0 * scale, None, rtl).size.x + 8.0 * scale;
                Vec2::new(kw + aw, 26.0 * scale)
            }
            WidgetKind::RadialMenu { outer_r, .. } => Vec2::splat(*outer_r * 2.0 * scale),
            WidgetKind::Minimap { .. } => Vec2::splat(160.0 * scale),
            WidgetKind::Tooltip { text, .. } => {
                let tl = font.layout_text(text, 13.0 * scale, Some(260.0 * scale), rtl);
                tl.size + Vec2::splat(12.0 * scale)
            }
            WidgetKind::Subtitles(entries) => {
                if let Some(last) = entries.last() {
                    let line = format!("{}: {}", last.speaker, last.text);
                    font.layout_text(&line, 16.0 * scale, Some(max_w.max(200.0 * scale)), rtl).size
                } else {
                    Vec2::ZERO
                }
            }
            _ => Vec2::ZERO,
        }
    }
}
