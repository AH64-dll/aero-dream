//! `UiSystem`: live-reloaded `aero_game::System` managing screens, world tags, damage numbers, and `press`.
use crate::acts::Did;
use crate::draw::{DrawGlyph, DrawList, DrawQuad, Rect};
use crate::input::{InputEvent, InputState, UiEvent};
use crate::layout::{Edges, NodeId, UiTree};
use crate::motion::MotionState;
use crate::paint::paint;
use crate::text::FontProvider;
use crate::theme::{srgb, Theme, Transform2D};
use crate::ui_bind::{apply_screen_transition, build_screen_tree, ActionMap, BindingState};
use crate::ui_doc::{parse_ui, UiDoc};
use std::collections::BTreeMap;
use crate::widgets::WidgetKind;
use aero_game::{Around, Said, System};
use aero_math::{Mat4, Vec2, Vec3, Vec4};
use aero_world::{Entity, World};
use std::path::PathBuf;
use std::time::SystemTime;

/// A floating label anchored to a 3D world position (sharp in overlay resolution).
#[derive(Clone, Debug)]
pub struct WorldTag {
    pub entity: Option<Entity>,
    pub entity_name: String,
    pub pos: Vec3,
    pub text: String,
    pub color: Vec4,
}

/// A rising floating damage/score popup anchored to a 3D world position.
#[derive(Clone, Debug)]
pub struct WorldDamage {
    pub pos: Vec3,
    pub text: String,
    pub color: Vec4,
    pub life: f32,
    pub max_life: f32,
}

/// Retained game UI runtime driven by a compact `ui` text file with live hot reload.
pub struct UiSystem {
    path: Option<PathBuf>,
    last_mod: Option<SystemTime>,
    poll_accum: f32,
    pub(crate) doc: UiDoc,
    pub active_screen: String,
    pub tree: UiTree,
    pub motion: MotionState,
    pub theme: Theme,
    pub input: InputState,
    pub binds: BindingState,
    pub actions: ActionMap,
    /// Explicit scale override when `Some`; `None` auto-scales from viewport height (`h / 1080`).
    pub scale_override: Option<f32>,
    pub font_scale: f32,
    pub error: Option<String>,
    pub log: Vec<String>,
    pub pending_events: Vec<(String, Did)>,
    /// What players did in their menus, the same on all computers, with their numbers.
    pub(crate) agreed: Vec<(String, Did, u32)>,
    /// Which `NAME.COMPONENT.FIELD` gets the name of the next key that is pressed.
    pub listens: Option<String>,
    /// Where the left stick was pushed to last: -1, 0 or 1 to the right and down.
    pub stick: [i8; 2],
    /// `together host` and such, for the game.
    pub wishes: Vec<String>,
    /// A button with does=quit was pressed.
    pub quits: bool,
    /// The screens before this one, for does=back.
    before: Vec<String>,
    /// The button that led away from each of them, and the one to begin on after going back.
    left_by: BTreeMap<String, String>,
    returns_to: Option<String>,
    pub world_tags: Vec<WorldTag>,
    pub world_damage: Vec<WorldDamage>,
    /// Screens on things in the world. See `panel`.
    pub panels: Vec<crate::panels::PanelSeen>,
    /// The letters that decide where the buttons of panels are. The same as on the picture.
    pub font: Option<crate::AeroFont>,
    /// Another number whenever the file was read.
    pub(crate) file: u32,
    /// How often a panel looked different.
    pub(crate) looks: u32,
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
            scale_override: None,
            font_scale: 1.0,
            error: None,
            log: Vec::new(),
            pending_events: Vec::new(),
            agreed: Vec::new(),
            listens: None,
            stick: [0; 2],
            wishes: Vec::new(),
            quits: false,
            before: Vec::new(),
            left_by: BTreeMap::new(),
            returns_to: None,
            world_tags: Vec::new(),
            world_damage: Vec::new(),
            panels: Vec::new(),
            font: None,
            file: 1,
            looks: 0,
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

    /// Effective UI scale for `viewport`: explicit override or `height / 1080` clamped `0.5..=3.0`.
    pub fn effective_scale(&self, viewport: Vec2) -> f32 {
        self.scale_override.unwrap_or_else(|| (viewport.y / 1080.0).clamp(0.5, 3.0))
    }

    /// True if any overlay element (screen, error, tags, damage numbers, world screens) should draw.
    pub fn has_visible_content(&self) -> bool {
        !self.active_screen.is_empty()
            || self.error.is_some()
            || !self.world_tags.is_empty()
            || !self.world_damage.is_empty()
    }

    /// Whether there is a file that its screens come from.
    pub fn has_file(&self) -> bool {
        self.path.is_some()
    }

    /// For a file that is written while the game runs.
    pub fn read_from(&mut self, path: PathBuf) {
        self.path = Some(path);
        self.reload();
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
                self.file = self.file.wrapping_add(1);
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

    /// Switch to another screen (or `""` / `"none"` to hide UI) with fade/slide transition.
    pub fn set_screen(&mut self, name: &str) -> bool {
        if name.is_empty() || name.eq_ignore_ascii_case("none") || name.eq_ignore_ascii_case("off") {
            self.active_screen.clear();
            self.before.clear();
            self.tree = UiTree::new();
            self.actions = ActionMap::default();
            self.dirty_tree = false;
            return true;
        }
        if !self.doc.screens.iter().any(|s| s.name == name) {
            return false;
        }
        if self.active_screen != name {
            // Going to one that was there before is going back, so that menus don't pile up.
            if let Some(at) = self.before.iter().position(|b| b == name) {
                self.before.truncate(at);
                self.returns_to = self.left_by.remove(name);
            } else if !self.active_screen.is_empty() {
                let by = self.chosen().to_string();
                self.left_by.insert(self.active_screen.clone(), by);
                self.before.push(std::mem::take(&mut self.active_screen));
            }
            self.active_screen = name.to_string();
            self.dirty_tree = true;
            self.trigger_transition();
        }
        true
    }

    pub fn go_back(&mut self) {
        if let Some(name) = self.before.last().cloned() {
            self.set_screen(&name);
        }
    }

    /// While this screen is shown, time stands still.
    pub fn pauses(&self) -> bool {
        self.doc.screens.iter().any(|s| s.name == self.active_screen && s.pauses)
    }

    /// Leaves the screens that stop time, because another game was loaded.
    pub fn resume(&mut self) {
        while self.pauses() && !self.before.is_empty() {
            self.go_back();
        }
    }

    pub(crate) fn listen(&mut self, path: &str) {
        self.listens = Some(path.into());
        self.dirty_tree = true;
    }

    /// A menu asked for a key. Escape leaves the old one. True if somebody listened.
    pub fn hear(&mut self, name: &str) -> bool {
        let Some(path) = self.listens.take() else { return false };
        self.dirty_tree = true;
        if name != "escape" {
            self.pending_events.push((format!("{path}={name}"), Did::Is(1.0)));
        }
        true
    }

    /// A key or a button of a pad, called escape, e, f5, start, south. True if the screen uses it.
    pub fn key(&mut self, name: &str) -> bool {
        if self.hear(name) {
            return true;
        }
        let screen = self.doc.screens.iter().find(|s| s.name == self.active_screen);
        let Some((_, does)) = screen.and_then(|s| s.keys.iter().find(|k| k.0 == name)) else { return false };
        self.pending_events.push((does.clone(), Did::Pressed));
        true
    }

    /// What the button that keys and pads are on is called: by its `id`, or else by what it does.
    pub fn chosen(&self) -> &str {
        let name = |id| self.actions.ids.get(&id).or_else(|| self.actions.events.get(&id));
        self.tree.focused.and_then(name).map_or("", String::as_str)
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
            let (id, did) = match *item {
                UiEvent::Clicked(id) => (id, Did::Pressed),
                UiEvent::Toggled(id, on) => (id, Did::Is(if on { 1.0 } else { 0.0 })),
                UiEvent::SliderChanged(id, value) => (id, Did::Is(value)),
                UiEvent::ListSelected(id, row) => (id, Did::Is(row as f32)),
                _ => continue,
            };
            if let Some(does) = self.actions.events.get(&id) {
                self.pending_events.push((does.clone(), did));
            }
        }
        out
    }

    /// Press a button or toggle by visible label OR `does=` event name (for agents & tests).
    pub fn press(&mut self, name: &str) -> bool {
        if self.hear(&name.trim().to_ascii_lowercase()) {
            return true;
        }
        if self.dirty_tree {
            self.rebuild_tree();
        }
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
        // What a button is called can come from the world.
        let named = |n: &&crate::layout::UiNode| matches!(&n.widget, WidgetKind::Button { label, .. } if label.to_lowercase() == needle);
        let target = target.or_else(|| self.tree.nodes.iter().find(named).map(|n| n.id));
        let Some(id) = target else { return self.press_on_panels(&needle) || self.key(&needle) };
        self.tree.focused = Some(id);
        self.tree.paint_dirty = true;
        let did = match self.tree.nodes.get(id.0 as usize).map(|n| &n.widget) {
            Some(WidgetKind::Toggle { checked, .. }) => Did::Is(if *checked { 0.0 } else { 1.0 }),
            _ => Did::Pressed,
        };
        if let Some(does) = self.actions.events.get(&id).or_else(|| self.actions.labels.get(&id)) {
            self.pending_events.push((does.clone(), did));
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
            let dis = if n.enabled { "" } else { " (disabled)" };
            match &n.widget {
                WidgetKind::Button { label, .. } => parts.push(format!("button {label}{focused}{dis}")),
                WidgetKind::Toggle { label, checked } => {
                    parts.push(format!("toggle {label} {}{focused}{dis}", if *checked { "on" } else { "off" }))
                }
                WidgetKind::Slider { value, min, max } => {
                    let pct = ((*value - *min) / (*max - *min).max(1e-5) * 100.0).round();
                    parts.push(format!("slider {} {pct:.0}%{focused}{dis}", n.label))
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
        for tag in &self.world_tags {
            parts.push(format!("tag {} \"{}\"", tag.entity_name, tag.text));
        }
        parts.extend(self.panel_words());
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
        items.extend(self.panel_words());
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
            1.0,
        );
        // A heading on the next screen may be called like the button that led there.
        let can = |id: &NodeId| tree.nodes.get(id.0 as usize).is_some_and(|n| n.focusable && n.enabled && n.visible);
        let called = |names: &BTreeMap<NodeId, String>, name: &str| names.iter().find(|(id, n)| *n == name && can(id)).map(|(id, _)| *id);
        let back = self.returns_to.take().and_then(|by| called(&actions.ids, &by).or_else(|| called(&actions.events, &by)));
        tree.focused = back.or_else(|| called(&actions.labels, &focused_lbl?));
        if tree.focused.is_none() {
            tree.focused = tree.nodes.iter().find(|n| n.focusable && n.enabled && n.visible).map(|n| n.id);
        }
        for id in actions.events.iter().filter(|(_, does)| does.starts_with("listen ")).map(|b| *b.0) {
            if let Some(WidgetKind::Button { label, .. }) = tree.get_mut(id).map(|n| &mut n.widget) {
                *label = crate::key_names::readable(label);
            }
        }
        if let Some(path) = &self.listens {
            let button = actions.events.iter().find(|(_, does)| does.strip_prefix("listen ").is_some_and(|p| p.trim() == path)).map(|b| *b.0);
            if let Some(WidgetKind::Button { label, .. }) = button.and_then(|id| tree.get_mut(id)).map(|n| &mut n.widget) {
                *label = "press a key".into();
            }
        }
        self.tree = tree;
        self.actions = actions;
        self.dirty_tree = false;
    }

    /// Puts everything in its place without a picture, so that keys and mouse find the buttons of a menu that nobody looks at.
    pub fn lay_out(&mut self, viewport: Vec2, font: &dyn FontProvider) {
        if self.dirty_tree {
            self.rebuild_tree();
        }
        let scale = self.effective_scale(viewport);
        self.tree.layout(viewport, Edges::all(0.0), scale, font);
    }

    /// Lay out and paint the active screen into `out` at `viewport` pixels (auto-scaled if unset).
    pub fn paint_to(&mut self, viewport: Vec2, font: &dyn FontProvider, out: &mut DrawList) -> bool {
        self.paint_to_with_view(viewport, font, None, out)
    }

    /// Lay out and paint the active screen plus projected world tags, damage numbers, and world screens.
    pub fn paint_to_with_view(
        &mut self,
        viewport: Vec2,
        font: &dyn FontProvider,
        view_proj: Option<&Mat4>,
        out: &mut DrawList,
    ) -> bool {
        self.lay_out(viewport, font);
        let scale = self.effective_scale(viewport);
        let has_world = view_proj.is_some()
            && (!self.world_tags.is_empty() || !self.world_damage.is_empty());
        if has_world {
            self.tree.paint_dirty = true;
        }
        let painted = paint(&mut self.tree, &self.theme, font, Some(&self.motion), out);
        if let Some(vp) = view_proj {
            self.paint_world_overlays(viewport, vp, scale, font, out);
        }
        painted || has_world
    }

    fn paint_world_overlays(
        &self,
        viewport: Vec2,
        vp: &Mat4,
        scale: f32,
        font: &dyn FontProvider,
        out: &mut DrawList,
    ) {
        let clip = Rect::new(0.0, 0.0, viewport.x, viewport.y);
        let project = |world: Vec3| -> Option<Vec2> {
            let clip_p = *vp * Vec4::new(world.x, world.y, world.z, 1.0);
            if clip_p.w <= 1e-4 {
                return None;
            }
            let ndc = Vec2::new(clip_p.x / clip_p.w, clip_p.y / clip_p.w);
            let z = clip_p.z / clip_p.w;
            if !(0.0..=1.0).contains(&z) || ndc.x.abs() > 1.2 || ndc.y.abs() > 1.2 {
                return None;
            }
            Some(Vec2::new((ndc.x * 0.5 + 0.5) * viewport.x, (ndc.y * 0.5 + 0.5) * viewport.y))
        };
        let push_label = |pos: Vec2, text: &str, sz: f32, color: Vec4, bg: Option<Vec4>, out: &mut DrawList| {
            let rtl = crate::font_face::has_arabic(text);
            let tl = font.layout_text(text, sz * scale, None, rtl);
            let pad_x = 8.0 * scale;
            let pad_y = 4.0 * scale;
            let bw = tl.size.x + pad_x * 2.0;
            let bh = tl.size.y + pad_y * 2.0;
            let x = pos.x - bw * 0.5;
            let y = pos.y - bh;
            if let Some(bgc) = bg {
                out.quads.push(DrawQuad {
                    rect: Rect::new(x, y, bw, bh),
                    clip,
                    color: bgc,
                    gradient: None,
                    border_color: srgb(255, 255, 255, 48),
                    border_width: 1.0 * scale,
                    radii: [6.0 * scale; 4],
                    image: None,
                    nine_slice: None,
                    is_shadow: false,
                    shadow_blur: 0.0,
                    transform: Transform2D::default(),
                    opacity: 1.0,
                    blend: crate::theme::BlendMode::Normal,
                });
            }
            for g in tl.glyphs {
                out.glyphs.push(DrawGlyph {
                    rect: Rect::new(x + pad_x + g.pos.x, y + pad_y + g.pos.y, g.size.x, g.size.y),
                    clip,
                    ch: g.ch,
                    glyph_id: g.glyph_id,
                    uv_min: g.uv_min,
                    uv_max: g.uv_max,
                    color,
                    opacity: color.w,
                    underline: false,
                    blend: crate::theme::BlendMode::Normal,
                });
            }
        };
        for tag in &self.world_tags {
            if let Some(p) = project(tag.pos) {
                push_label(p, &tag.text, 14.0, tag.color, Some(srgb(15, 23, 42, 200)), out);
            }
        }
        for dmg in &self.world_damage {
            if let Some(p) = project(dmg.pos) {
                let a = (dmg.life / dmg.max_life.max(1e-4)).clamp(0.0, 1.0);
                let rise = (1.0 - a) * 34.0 * scale;
                let col = Vec4::new(dmg.color.x, dmg.color.y, dmg.color.z, dmg.color.w * a);
                push_label(Vec2::new(p.x, p.y - rise), &dmg.text, 22.0, col, None, out);
            }
        }
    }

    fn note(&mut self, done: Result<(), String>) {
        if let Err(why) = done {
            self.log.push(why.clone());
            self.error = Some(why);
        }
    }

    /// Advance hot-reload, bindings, smooth transitions, world tags/damage popups, and flush events.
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
        for tag in &mut self.world_tags {
            if let Some(e) = tag.entity.or_else(|| world.names().get(&tag.entity_name).copied()) {
                if let Ok(aero_world::Value::Vec3(pos)) = world.get(e, "place", "position") {
                    tag.pos = pos + Vec3::new(0.0, 1.35, 0.0);
                }
            }
        }
        for dmg in &mut self.world_damage {
            dmg.life -= dt.max(0.0);
        }
        self.world_damage.retain(|d| d.life > 0.0);
        if self.dirty_tree || anim {
            self.rebuild_tree();
        }
        self.motion.step(dt);
        if !self.pending_events.is_empty() || !self.agreed.is_empty() {
            let me = world.me;
            for (does, did) in std::mem::take(&mut self.pending_events) {
                crate::acts::click(world, did);
                let done = crate::acts::act(self, world, &does, did, me);
                self.note(done);
            }
            for (does, did, who) in std::mem::take(&mut self.agreed) {
                let done = crate::acts::act(self, world, &does, did, who);
                // Only who did it can do something about it.
                if who == me {
                    self.note(done);
                }
            }
            // What a button changed is seen at once, also while time stands still.
            if let Some(sc) = self.doc.screens.iter().find(|s| s.name == self.active_screen) {
                self.dirty_tree |= self.binds.sync(sc, world, 0.0);
            }
        }
    }
}

impl System for UiSystem {
    fn name(&self) -> &'static str {
        "ui"
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        self.step_panels(world, around);
        self.update(world, around.dt);
    }

    fn commands(&self) -> &'static [(&'static str, &'static str)] {
        &[(
            "ui",
            "ui [look|press NAME|screen NAME|scale F|auto|reload|screens|name ENT TXT|damage ENT NUM|panel ENT SCREEN] - inspect, press or decorate UI",
        )]
    }

    fn command(&mut self, world: &World, verb: &str, args: &[String], _pool: &aero_jobs::Pool) -> Option<Result<Said, String>> {
        if verb != "ui" {
            return None;
        }
        let sub = args.first().map(String::as_str).unwrap_or("look");
        let rest = if args.len() > 1 { args[1..].join(" ") } else { String::new() };
        Some(match sub {
            "look" | "see" => {
                if self.dirty_tree {
                    self.rebuild_tree();
                }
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
                    let key = rest.trim().to_ascii_lowercase();
                    let way = if crate::key_names::is_key(&key) { format!(". For a key: input key_{key}") } else { String::new() };
                    Err(format!("no button called '{rest}'{way}"))
                }
            }
            "screen" | "show" => {
                if self.set_screen(&rest) {
                    Ok(Said::Words(format!("screen {rest}")))
                } else {
                    Err(format!("no screen called '{rest}' (have: {})", self.screens().join(" ")))
                }
            }
            "scale" => {
                if rest.eq_ignore_ascii_case("auto") {
                    self.scale_override = None;
                    self.dirty_tree = true;
                    Ok(Said::Words("ui scale auto".into()))
                } else {
                    match rest.parse::<f32>() {
                        Ok(s) if (0.5..=3.0).contains(&s) => {
                            self.scale_override = Some(s);
                            self.font_scale = s;
                            self.dirty_tree = true;
                            Ok(Said::Words(format!("ui scale {s}")))
                        }
                        _ => Err("write: ui scale 0.5 to 3.0 or auto".into()),
                    }
                }
            }
            "name" => {
                let ent = args.get(1).map(String::as_str).unwrap_or("");
                let txt = if args.len() > 2 { args[2..].join(" ") } else { String::new() };
                if ent.is_empty() || txt.is_empty() {
                    return Some(Err("write: ui name ENTITY TEXT".into()));
                }
                let pos = world.names().get(ent)
                    .and_then(|&e| world.get(e, "place", "position").ok())
                    .and_then(|v| if let aero_world::Value::Vec3(p) = v { Some(p + Vec3::new(0.0, 1.35, 0.0)) } else { None })
                    .unwrap_or(Vec3::new(0.0, 1.5, 0.0));
                self.world_tags.retain(|t| t.entity_name != ent);
                self.world_tags.push(WorldTag {
                    entity: world.names().get(ent).copied(),
                    entity_name: ent.to_string(),
                    pos,
                    text: txt,
                    color: srgb(248, 250, 252, 255),
                });
                Ok(Said::Words(format!("tagged {ent}")))
            }
            "damage" => {
                let ent = args.get(1).map(String::as_str).unwrap_or("");
                let txt = args.get(2).map(String::as_str).unwrap_or("-25");
                let pos = world.names().get(ent)
                    .and_then(|&e| world.get(e, "place", "position").ok())
                    .and_then(|v| if let aero_world::Value::Vec3(p) = v { Some(p + Vec3::new(0.0, 1.1, 0.0)) } else { None })
                    .unwrap_or(Vec3::new(0.0, 1.2, 0.0));
                self.world_damage.push(WorldDamage {
                    pos,
                    text: txt.to_string(),
                    color: srgb(251, 191, 36, 255),
                    life: 1.2,
                    max_life: 1.2,
                });
                Ok(Said::Words(format!("damage {txt} on {ent}")))
            }
            "panel" => {
                let ent = args.get(1).map(String::as_str).unwrap_or("");
                let scr = args.get(2).map(String::as_str).unwrap_or("");
                if ent.is_empty() || scr.is_empty() {
                    return Some(Err("write: ui panel ENTITY SCREEN".into()));
                }
                if !self.doc.screens.iter().any(|s| s.name == scr) {
                    return Some(Err(format!("no screen called '{scr}' (have: {})", self.screens().join(" "))));
                }
                Ok(Said::Edit(format!("add {ent} panel screen={scr}")))
            }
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
            other => Err(format!("unknown ui command '{other}'")),
        })
    }

    fn save(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let name = self.active_screen.as_bytes();
        out.extend_from_slice(&(name.len() as u32).to_le_bytes());
        out.extend_from_slice(name);
        let saved_scale = self.scale_override.unwrap_or(0.0);
        out.extend_from_slice(&saved_scale.to_le_bytes());
        // Where `back` leads.
        self.before.iter().for_each(|name| aero_world::bytes::put_text(&mut out, name));
        out
    }

    fn did(&self) -> Vec<u8> {
        crate::acts::write(&self.pending_events.iter().map(|(does, did)| (does.clone(), *did, None)).collect::<Vec<_>>())
    }

    fn redo(&mut self, did: &[u8]) {
        for (does, did, who) in crate::acts::read(did) {
            match who {
                Some(who) => self.agreed.push((does, did, who)),
                None => self.pending_events.push((does, did)),
            }
        }
    }

    fn share(&mut self, world: &World) -> Vec<u8> {
        let mut out = Vec::new();
        for (does, did) in std::mem::take(&mut self.pending_events) {
            let mut left = Vec::new();
            for one in does.split(';').map(str::trim).filter(|o| !o.is_empty()) {
                match crate::acts::own(self, one) {
                    Some(done) => self.note(done),
                    None => left.push(crate::acts::mine(world, one, world.me)),
                }
            }
            if !left.is_empty() {
                out.push((left.join(";"), did, Some(world.me)));
            }
        }
        crate::acts::write(&out)
    }

    fn wishes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.wishes)
    }

    fn is_personal(&self) -> bool {
        true
    }

    fn load(&mut self, _world: &World, bytes: &[u8]) -> Result<(), String> {
        self.pending_events.clear();
        self.agreed.clear();
        if bytes.is_empty() {
            // A fresh game can start on the same named screen. set_screen
            // normally preserves that screen, including its running transition.
            // Rebuild from the document, keeping the loaded font and file watcher.
            self.scale_override = None;
            self.active_screen.clear();
            self.tree = UiTree::new();
            self.motion = MotionState::new();
            self.input = InputState::new();
            self.binds = BindingState::default();
            self.actions = ActionMap::default();
            self.world_tags.clear();
            self.world_damage.clear();
            self.panels.clear();
            self.wishes.clear();
            self.quits = false;
            self.poll_accum = 0.0;
            self.fade_alpha = 1.0;
            self.slide_y = 0.0;
            self.dirty_tree = true;
            self.before.clear();
            if let Some(first) = self.doc.screens.first().map(|s| s.name.clone()) {
                self.set_screen(&first);
            }
            return Ok(());
        }
        if bytes.len() < 8 {
            return Err("ui save data too short".into());
        }
        let n = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
        if bytes.len() < 4 + n + 4 {
            return Err("ui save data truncated".into());
        }
        let name = std::str::from_utf8(&bytes[4..4 + n]).map_err(|e| e.to_string())?.to_string();
        let scale = f32::from_le_bytes([bytes[4 + n], bytes[5 + n], bytes[6 + n], bytes[7 + n]]);
        // 0 follows the window, which may be another one than when it was saved.
        self.scale_override = (scale > 0.0).then(|| scale.clamp(0.5, 3.0));
        self.font_scale = self.scale_override.unwrap_or(self.font_scale);
        if !name.is_empty() {
            self.set_screen(&name);
        }
        let mut rest = aero_world::bytes::Reader::new(&bytes[8 + n..]);
        self.before.clear();
        while let Ok(name) = rest.text() {
            if self.doc.screens.iter().any(|s| s.name == name) {
                self.before.push(name.to_string());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod restart_tests {
    use super::*;
    #[test]
    fn a_fresh_restart_begins_the_same_transition_even_on_the_same_screen() {
        let mut ui=UiSystem::from_text("screen title\n  button \"Start\" does=\"go play\"\nscreen play\n  text \"Playing\"\n");
        let mut world=World::new();
        let mut states=Vec::new();
        for _ in 0..3 {
            ui.load(&world,&[]).unwrap();
            assert_eq!(ui.active_screen,"title");
            assert!(ui.before.is_empty());
            let mut sequence=Vec::new();
            for _ in 0..18 {
                ui.update(&mut world,1.0/60.0);
                sequence.push((ui.fade_alpha,ui.slide_y));
            }
            assert_ne!(sequence[0],sequence[17]);
            states.push(sequence);
        }
        assert!(states.windows(2).all(|v|v[0]==v[1]));
    }
}
