//! `UiSystem`: live-reloaded `aero_game::System` managing screens, bindings, focus, events, and agent `see`/`press`.
use crate::draw::DrawList;
use crate::input::{InputEvent, InputState, UiEvent};
use crate::layout::{Edges, NodeId, UiTree};
use crate::motion::MotionState;
use crate::paint::paint;
use crate::text::FontProvider;
use crate::theme::Theme;
use crate::ui_bind::{apply_screen_transition, build_screen_tree, ActionMap, BindingState};
use crate::ui_doc::{parse_ui, UiDoc};
use crate::widgets::WidgetKind;
use aero_game::{Around, Said, System};
use aero_math::Vec2;
use aero_world::{Entity, Event, World};
use std::path::PathBuf;
use std::time::SystemTime;

/// Retained game UI runtime driven by a compact `ui` text file with live hot reload.
pub struct UiSystem {
    path: Option<PathBuf>,
    last_mod: Option<SystemTime>,
    poll_accum: f32,
    doc: UiDoc,
    pub active_screen: String,
    pub tree: UiTree,
    pub motion: MotionState,
    pub theme: Theme,
    pub input: InputState,
    pub binds: BindingState,
    pub actions: ActionMap,
    pub font_scale: f32,
    pub error: Option<String>,
    pub log: Vec<String>,
    pub pending_events: Vec<(String, f32)>,
    fade_alpha: f32,
    slide_y: f32,
    dirty_tree: bool,
}

impl UiSystem {
    /// Load a live-reloaded `ui` file if present; starts empty if missing.
    pub fn new(path: Option<PathBuf>) -> Self {
        let mut s = Self {
            path,
            last_mod: None,
            poll_accum: 0.0,
            doc: UiDoc::default(),
            active_screen: String::new(),
            tree: UiTree::new(),
            motion: MotionState::new(),
            theme: Theme::dark(),
            input: InputState::new(),
            binds: BindingState::default(),
            actions: ActionMap::default(),
            font_scale: 1.0,
            error: None,
            log: Vec::new(),
            pending_events: Vec::new(),
            fade_alpha: 1.0,
            slide_y: 0.0,
            dirty_tree: true,
        };
        let _ = s.reload();
        s
    }

    /// Construct directly from `ui` text (useful for tests, previews, and embedded UIs).
    pub fn from_text(text: &str) -> Self {
        let mut s = Self::new(None);
        s.apply_source(text);
        s
    }

    /// Re-read and parse the live `ui` file from disk, keeping the last valid screen on error.
    pub fn reload(&mut self) -> bool {
        let Some(path) = self.path.clone() else { return false };
        let meta = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if meta.is_some() && meta == self.last_mod {
            return false;
        }
        let Ok(text) = std::fs::read_to_string(&path) else { return false };
        self.last_mod = meta;
        self.apply_source(&text)
    }

    /// Parse and apply new `ui` text, preserving the last good UI if parsing fails.
    pub fn apply_source(&mut self, text: &str) -> bool {
        match parse_ui(text) {
            Ok(doc) => {
                let keep = doc.screens.iter().any(|sc| sc.name == self.active_screen);
                if !keep {
                    self.active_screen = doc.screens.first().map(|sc| sc.name.clone()).unwrap_or_default();
                }
                self.doc = doc;
                self.error = None;
                self.log.push("ui loaded".into());
                self.dirty_tree = true;
                self.trigger_transition();
                true
            }
            Err(err) => {
                let msg = err.to_string();
                self.error = Some(msg.clone());
                self.log.push(msg);
                self.dirty_tree = true;
                false
            }
        }
    }

    /// List screen names defined in the loaded `ui` file.
    pub fn screens(&self) -> Vec<&str> {
        self.doc.screens.iter().map(|s| s.name.as_str()).collect()
    }

    /// Switch to another screen with its configured fade and slide transition.
    pub fn set_screen(&mut self, name: &str) -> bool {
        if !self.doc.screens.iter().any(|s| s.name == name) {
            return false;
        }
        if self.active_screen != name {
            self.active_screen = name.to_string();
            self.dirty_tree = true;
            self.trigger_transition();
        }
        true
    }

    fn trigger_transition(&mut self) {
        if let Some(sc) = self.doc.screens.iter().find(|s| s.name == self.active_screen) {
            self.fade_alpha = if sc.fade > 0.01 { 0.0 } else { 1.0 };
            self.slide_y = sc.slide;
        }
    }

    /// Forward mouse, keyboard, or gamepad input and queue named button/toggle/slider events.
    pub fn handle_input(&mut self, ev: InputEvent) -> Vec<UiEvent> {
        let out = self.input.handle(&mut self.tree, ev);
        for item in &out {
            match *item {
                UiEvent::Clicked(id) => {
                    if let Some(name) = self.actions.events.get(&id) {
                        self.pending_events.push((name.clone(), 1.0));
                    }
                }
                UiEvent::Toggled(id, on) => {
                    if let Some(name) = self.actions.events.get(&id) {
                        self.pending_events.push((name.clone(), if on { 1.0 } else { 0.0 }));
                    }
                }
                UiEvent::SliderChanged(id, val) => {
                    if let Some(name) = self.actions.events.get(&id) {
                        self.pending_events.push((name.clone(), val));
                    }
                }
                UiEvent::ListSelected(id, row) => {
                    if let Some(name) = self.actions.events.get(&id) {
                        self.pending_events.push((name.clone(), row as f32));
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// Press a button or toggle by visible label OR `does=` event name (for agents & tests).
    pub fn press(&mut self, name: &str) -> bool {
        let needle = name.trim().to_ascii_lowercase();
        let mut target: Option<NodeId> = None;
        for (id, ev_name) in &self.actions.events {
            if ev_name.to_ascii_lowercase() == needle {
                target = Some(*id);
                break;
            }
        }
        if target.is_none() {
            for (id, lbl) in &self.actions.labels {
                if lbl.to_ascii_lowercase() == needle {
                    target = Some(*id);
                    break;
                }
            }
        }
        let Some(id) = target else { return false };
        self.tree.focused = Some(id);
        self.tree.paint_dirty = true;
        if let Some(ev_name) = self.actions.events.get(&id) {
            self.pending_events.push((ev_name.clone(), 1.0));
        } else if let Some(lbl) = self.actions.labels.get(&id) {
            self.pending_events.push((lbl.clone(), 1.0));
        }
        true
    }

    /// Compact agent-readable description of what is currently on screen.
    pub fn see(&self) -> String {
        let mut parts = Vec::new();
        if let Some(err) = &self.error {
            parts.push(format!("error {err}"));
        }
        for n in &self.tree.nodes {
            if !n.visible {
                continue;
            }
            let focused = if self.tree.focused == Some(n.id) { " (focused)" } else { "" };
            match &n.widget {
                WidgetKind::Button { label, .. } => parts.push(format!("button {label}{focused}")),
                WidgetKind::Toggle { label, checked } => {
                    parts.push(format!("toggle {label} {}{focused}", if *checked { "on" } else { "off" }))
                }
                WidgetKind::Slider { value, min, max } => {
                    let pct = ((*value - *min) / (*max - *min).max(1e-5) * 100.0).round();
                    parts.push(format!("slider {} {pct:.0}%{focused}", n.label))
                }
                WidgetKind::HealthBar { value, max, .. } => {
                    let lbl = if n.label.is_empty() { "bar" } else { n.label.as_str() };
                    parts.push(format!("{lbl} {value:.0}/{max:.0}"))
                }
                WidgetKind::Text { spans, .. } => {
                    let txt: String = spans.iter().map(|s| s.text.as_str()).collect();
                    if !txt.trim().is_empty() {
                        parts.push(txt);
                    }
                }
                WidgetKind::VirtualList { items, selected, .. } => {
                    let sel = selected.and_then(|i| items.get(i)).map(String::as_str).unwrap_or("none");
                    parts.push(format!("list {} [{sel}]", items.len()));
                }
                _ => {}
            }
        }
        parts.join(", ")
    }

    /// Short one-line list of pressable interface controls for `look`.
    pub fn pressable_summary(&self) -> String {
        let mut items = Vec::new();
        for n in &self.tree.nodes {
            if !n.visible || !n.enabled {
                continue;
            }
            let foc = if self.tree.focused == Some(n.id) { "*" } else { "" };
            match &n.widget {
                WidgetKind::Button { label, .. } => items.push(format!("[{label}{foc}]")),
                WidgetKind::Toggle { label, checked } => {
                    items.push(format!("[{label}: {}{foc}]", if *checked { "on" } else { "off" }))
                }
                WidgetKind::Slider { value, min, max } => {
                    let pct = ((*value - *min) / (*max - *min).max(1e-5) * 100.0).round();
                    let name = if n.label.is_empty() { "slider" } else { n.label.as_str() };
                    items.push(format!("[{name} {pct:.0}%{foc}]"))
                }
                _ => {}
            }
        }
        if items.is_empty() { String::new() } else { format!("ui: {}", items.join(" ")) }
    }

    fn rebuild_tree(&mut self) {
        let Some(sc) = self.doc.screens.iter().find(|s| s.name == self.active_screen) else {
            self.tree = UiTree::new();
            self.actions = ActionMap::default();
            self.dirty_tree = false;
            return;
        };
        let focused_lbl = self.tree.focused.and_then(|id| self.actions.labels.get(&id).cloned());
        let (mut tree, actions) = build_screen_tree(
            sc,
            &self.binds,
            self.error.as_deref(),
            self.fade_alpha,
            self.slide_y,
            self.font_scale,
        );
        if let Some(lbl) = focused_lbl {
            tree.focused = actions.labels.iter().find(|(_, l)| **l == lbl).map(|(id, _)| *id);
        }
        if tree.focused.is_none() {
            tree.focused = tree.nodes.iter().find(|n| n.focusable && n.enabled && n.visible).map(|n| n.id);
        }
        self.tree = tree;
        self.actions = actions;
        self.dirty_tree = false;
    }

    /// Lay out and paint the active screen into `out` at `viewport` pixels.
    pub fn paint_to(&mut self, viewport: Vec2, font: &dyn FontProvider, out: &mut DrawList) -> bool {
        if self.dirty_tree {
            self.rebuild_tree();
        }
        self.tree.layout(viewport, Edges::all(0.0), 1.0, font);
        paint(&mut self.tree, &self.theme, font, Some(&self.motion), out)
    }

    /// Advance hot-reload, bindings, smooth transitions, and flush button events without needing `Around`.
    pub fn update(&mut self, world: &mut World, dt: f32) {
        self.poll_accum += dt.max(0.0);
        if self.poll_accum >= 0.25 {
            self.poll_accum = 0.0;
            self.reload();
        }
        let mut anim = false;
        if let Some(sc) = self.doc.screens.iter().find(|s| s.name == self.active_screen) {
            if self.binds.sync(sc, world, dt) {
                self.dirty_tree = true;
            }
            let was_a = self.fade_alpha;
            let was_y = self.slide_y;
            if let Some(root) = self.tree.root {
                apply_screen_transition(&mut self.motion, root, &mut self.fade_alpha, &mut self.slide_y, sc.slide, dt, sc.fade);
            }
            anim = (self.fade_alpha - was_a).abs() > 1e-4 || (self.slide_y - was_y).abs() > 1e-3;
        }
        if self.dirty_tree || anim {
            self.rebuild_tree();
        }
        self.motion.step(dt);
        if !self.pending_events.is_empty() {
            let drained = std::mem::take(&mut self.pending_events);
            for (name, value) in drained {
                let kind = world.texts.put(&name);
                world.events.send(Event {
                    kind,
                    source: Entity::NONE,
                    target: Entity::NONE,
                    value,
                    at: aero_math::Vec3::ZERO,
                });
            }
        }
    }
}

impl System for UiSystem {
    fn name(&self) -> &'static str {
        "ui"
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        self.update(world, around.dt);
    }

    fn commands(&self) -> &'static [(&'static str, &'static str)] {
        &[(
            "ui",
            "ui [look|press NAME|screen NAME|scale F|reload|screens] - inspect, press or reload the interface",
        )]
    }

    fn command(&mut self, _world: &World, verb: &str, args: &[String], _pool: &aero_jobs::Pool) -> Option<Result<Said, String>> {
        if verb != "ui" {
            return None;
        }
        let sub = args.first().map(String::as_str).unwrap_or("look");
        let rest = if args.len() > 1 { args[1..].join(" ") } else { String::new() };
        Some(match sub {
            "look" | "see" => {
                let s = self.see();
                Ok(Said::Words(if s.is_empty() { "ui empty".into() } else { s }))
            }
            "screens" => Ok(Said::Words(self.screens().join(" "))),
            "press" => {
                if rest.is_empty() {
                    Err("write: ui press NAME".into())
                } else if self.press(&rest) {
                    Ok(Said::Words(format!("pressed {rest}")))
                } else {
                    Err(format!("no button called '{rest}'"))
                }
            }
            "screen" | "show" => {
                if self.set_screen(&rest) {
                    Ok(Said::Words(format!("screen {rest}")))
                } else {
                    Err(format!("no screen called '{rest}' (have: {})", self.screens().join(" ")))
                }
            }
            "scale" => match rest.parse::<f32>() {
                Ok(s) if (0.5..=3.0).contains(&s) => {
                    self.font_scale = s;
                    self.dirty_tree = true;
                    Ok(Said::Words(format!("ui scale {s}")))
                }
                _ => Err("write: ui scale 0.5 to 3.0".into()),
            },
            "reload" => {
                self.last_mod = None;
                let ok = self.reload();
                if let Some(err) = &self.error {
                    Err(err.clone())
                } else if ok {
                    Ok(Said::Words("ui reloaded".into()))
                } else {
                    Ok(Said::Words("ui unchanged".into()))
                }
            }
            other => Err(format!("unknown ui command '{other}' (try: ui look|press|screen|scale|reload|screens)")),
        })
    }

    fn save(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let name = self.active_screen.as_bytes();
        out.extend_from_slice(&(name.len() as u32).to_le_bytes());
        out.extend_from_slice(name);
        out.extend_from_slice(&self.font_scale.to_le_bytes());
        out
    }

    fn load(&mut self, _world: &World, bytes: &[u8]) -> Result<(), String> {
        if bytes.len() < 8 {
            return Err("ui save data too short".into());
        }
        let n = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
        if bytes.len() < 4 + n + 4 {
            return Err("ui save data truncated".into());
        }
        let name = std::str::from_utf8(&bytes[4..4 + n]).map_err(|e| e.to_string())?.to_string();
        let scale = f32::from_le_bytes([bytes[4 + n], bytes[5 + n], bytes[6 + n], bytes[7 + n]]);
        self.font_scale = scale.clamp(0.5, 3.0);
        if !name.is_empty() {
            self.set_screen(&name);
        }
        Ok(())
    }
}
