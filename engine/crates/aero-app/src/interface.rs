//! Connects `aero-ui`'s `UiSystem` to the running game, input routing, mouse capture, and `UiOverlay`.
use aero_game::{Around, Said, System};
use aero_jobs::Pool;
use aero_math::{Mat4, Vec2};
use aero_render::{ImpactDust, UiOverlay};
use aero_ui::{hit_test, FocusDir, InputEvent, Key as UiKey, UiSystem, WidgetKind};
use aero_window::{Axis, Button, Event, Key};
use aero_world::{Value, World};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub(crate) type SharedUi = Rc<RefCell<UiSystem>>;
pub(crate) type SharedImpacts = Rc<RefCell<Vec<ImpactDust>>>;

/// Finds the game's declarative `.ui` file if present (`ui.ui`, `game.ui`, `main.ui`, `hud.ui`, or first `*.ui`).
pub(crate) fn find_ui_file(folder: &Path) -> Option<PathBuf> {
    for name in ["ui.ui", "game.ui", "main.ui", "hud.ui", "start.ui"] {
        let p = folder.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|ext| ext == "ui"))
        .collect();
    found.sort();
    found.into_iter().next()
}

pub(crate) struct Interface {
    ui: SharedUi,
    impacts: SharedImpacts,
    last_err: Option<String>,
}

impl Interface {
    pub fn new(ui: SharedUi, impacts: SharedImpacts) -> Self {
        Self { ui, impacts, last_err: None }
    }
}

impl System for Interface {
    fn name(&self) -> &'static str {
        "ui"
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        // Collect strong physics `hit` events emitted by `aero-mech` for material-tinted impact dust.
        let mut dust = self.impacts.borrow_mut();
        for ev in world.events.now() {
            if dust.len() >= 12 {
                break;
            }
            if ev.value >= 2.2 && world.texts.get(ev.kind) == "hit" && ev.at.is_finite() {
                let color = world
                    .get(ev.target, "material", "color")
                    .ok()
                    .or_else(|| world.get(ev.source, "material", "color").ok())
                    .and_then(|v| match v {
                        Value::Vec3(c) => Some([
                            c.x * 0.65 + 0.76 * 0.35,
                            c.y * 0.65 + 0.70 * 0.35,
                            c.z * 0.65 + 0.58 * 0.35,
                        ]),
                        _ => None,
                    })
                    .unwrap_or([0.76, 0.70, 0.58]);
                dust.push(ImpactDust { at: ev.at, speed: ev.value, color });
            }
        }
        drop(dust);
        self.ui.borrow_mut().step(world, around);
    }

    fn commands(&self) -> &'static [(&'static str, &'static str)] {
        &[(
            "ui",
            "ui [look|press NAME|screen NAME|scale F|auto|reload|screens|name ENT TXT|damage ENT NUM|panel ENT SCREEN] - inspect, press or decorate UI",
        )]
    }

    fn command(&mut self, world: &World, verb: &str, args: &[String], pool: &Pool) -> Option<Result<Said, String>> {
        self.ui.borrow_mut().command(world, verb, args, pool)
    }

    fn troubles(&mut self, _world: &World) -> Vec<String> {
        let cur = self.ui.borrow().error.clone();
        if cur != self.last_err {
            self.last_err = cur.clone();
            return cur.into_iter().collect();
        }
        Vec::new()
    }

    fn save(&self) -> Vec<u8> {
        self.ui.borrow().save()
    }

    fn load(&mut self, world: &World, bytes: &[u8]) -> Result<(), String> {
        self.ui.borrow_mut().load(world, bytes)
    }
}

/// Returns `true` if any visible, enabled interactive widget can receive focus or clicks.
pub(crate) fn has_interactive(ui: &UiSystem) -> bool {
    ui.tree.nodes.iter().any(|n| {
        n.visible
            && n.enabled
            && matches!(
                n.widget,
                WidgetKind::Button { .. }
                    | WidgetKind::Toggle { .. }
                    | WidgetKind::Slider { .. }
                    | WidgetKind::TextField(_)
                    | WidgetKind::Dropdown { .. }
                    | WidgetKind::VirtualList { .. }
                    | WidgetKind::Tabs { .. }
            )
    })
}

/// Returns `true` when the mouse cursor should be freed so the player can click UI controls.
pub(crate) fn wants_free_mouse(shared: &SharedUi) -> bool {
    let ui = shared.borrow();
    has_interactive(&ui) || ui.input.captured.is_some()
}

fn is_interactive_node(ui: &UiSystem, id: aero_ui::NodeId) -> bool {
    ui.tree.nodes.get(id.0 as usize).is_some_and(|n| {
        n.visible
            && n.enabled
            && matches!(
                n.widget,
                WidgetKind::Button { .. }
                    | WidgetKind::Toggle { .. }
                    | WidgetKind::Slider { .. }
                    | WidgetKind::TextField(_)
                    | WidgetKind::Dropdown { .. }
                    | WidgetKind::VirtualList { .. }
                    | WidgetKind::Tabs { .. }
            )
    })
}

/// Feeds window events to `UiSystem` before the game; returns only the events the UI did not consume.
pub(crate) fn filter_events(
    shared: &SharedUi,
    events: &[Event],
    out: &mut Vec<Event>,
    pixel_scale: [f32; 2],
) {
    out.clear();
    let mut ui = shared.borrow_mut();
    let interactive = has_interactive(&ui);
    if !interactive && ui.input.captured.is_none() {
        out.extend(events.iter().cloned());
        return;
    }
    let sx = pixel_scale[0].max(0.1);
    let sy = pixel_scale[1].max(0.1);
    for ev in events {
        let mut used = false;
        match ev {
            Event::Mouse { x, y, .. } => {
                let pos = Vec2::new(*x * sx, *y * sy);
                let prev_hover = ui.tree.hovered;
                ui.handle_input(InputEvent::PointerMove { pointer_id: 0, pos });
                if ui.tree.hovered != prev_hover {
                    ui.tree.paint_dirty = true;
                }
                used = ui.input.captured.is_some() || ui.tree.hovered.is_some();
            }
            Event::MouseButton { button, down, x, y } => {
                let pos = Vec2::new(*x * sx, *y * sy);
                let hit = hit_test(&ui.tree, pos);
                let hit_interactive = hit.is_some_and(|id| is_interactive_node(&ui, id));
                if *down {
                    if hit_interactive {
                        ui.handle_input(InputEvent::PointerDown { pointer_id: 0, pos, button: *button });
                        used = true;
                    }
                } else if ui.input.captured.is_some() {
                    ui.handle_input(InputEvent::PointerUp { pointer_id: 0, pos, button: *button });
                    used = true;
                }
            }
            Event::Wheel { x, y } => {
                let pos = ui.input.pointer_pos;
                if hit_test(&ui.tree, pos).is_some() {
                    ui.handle_input(InputEvent::Scroll { pos, delta: Vec2::new(*x * 24.0, *y * 24.0) });
                    used = true;
                }
            }
            Event::Text(text) => {
                let in_field = ui.tree.focused.is_some_and(|id| {
                    matches!(ui.tree.nodes.get(id.0 as usize).map(|n| &n.widget), Some(WidgetKind::TextField(_)))
                });
                if in_field {
                    for ch in text.chars() {
                        if !ch.is_control() {
                            ui.handle_input(InputEvent::KeyDown(UiKey::Char(ch)));
                        }
                    }
                    used = true;
                }
            }
            Event::Key { key, down: true, .. } => {
                let ui_ev = match key {
                    Key::Up => Some(InputEvent::FocusMove(FocusDir::Up)),
                    Key::Down => Some(InputEvent::FocusMove(FocusDir::Down)),
                    Key::Left => Some(InputEvent::FocusMove(FocusDir::Left)),
                    Key::Right => Some(InputEvent::FocusMove(FocusDir::Right)),
                    Key::Tab => Some(InputEvent::KeyDown(UiKey::Tab)),
                    Key::Backspace => Some(InputEvent::KeyDown(UiKey::Backspace)),
                    Key::Enter | Key::Space => Some(InputEvent::Confirm),
                    Key::Escape => Some(InputEvent::Cancel),
                    _ => None,
                };
                if let Some(iev) = ui_ev {
                    let evs = ui.handle_input(iev);
                    used = !evs.is_empty()
                        || matches!(key, Key::Tab | Key::Enter | Key::Space | Key::Up | Key::Down | Key::Left | Key::Right);
                }
            }
            Event::PadButton { button, down: true, .. } => {
                let ui_ev = match button {
                    Button::Up => Some(InputEvent::FocusMove(FocusDir::Up)),
                    Button::Down => Some(InputEvent::FocusMove(FocusDir::Down)),
                    Button::Left => Some(InputEvent::FocusMove(FocusDir::Left)),
                    Button::Right => Some(InputEvent::FocusMove(FocusDir::Right)),
                    Button::South => Some(InputEvent::Confirm),
                    Button::East => Some(InputEvent::Cancel),
                    _ => None,
                };
                if let Some(iev) = ui_ev {
                    ui.handle_input(iev);
                    used = true;
                }
            }
            Event::PadAxis { axis, value, .. } => {
                if value.abs() > 0.6 {
                    let dir = match axis {
                        Axis::LeftX if *value > 0.0 => Some(FocusDir::Right),
                        Axis::LeftX => Some(FocusDir::Left),
                        Axis::LeftY if *value > 0.0 => Some(FocusDir::Down),
                        Axis::LeftY => Some(FocusDir::Up),
                        _ => None,
                    };
                    if let Some(d) = dir {
                        ui.handle_input(InputEvent::FocusMove(d));
                        used = true;
                    }
                }
            }
            _ => {}
        }
        if !used {
            out.push(ev.clone());
        }
    }
}

/// Paints `UiSystem` (and optional projected world tags/damage/panels) into `overlay.list`.
pub(crate) fn paint_overlay(
    shared: &SharedUi,
    overlay: &mut UiOverlay,
    size: [u32; 2],
    view_proj: Option<&Mat4>,
) {
    let mut ui = shared.borrow_mut();
    if !ui.has_visible_content() {
        overlay.list.clear();
        overlay.last_viewport = size;
        return;
    }
    if overlay.last_viewport != size {
        ui.tree.paint_dirty = true;
        overlay.last_viewport = size;
    }
    let viewport = Vec2::new(size[0].max(1) as f32, size[1].max(1) as f32);
    let mut list = std::mem::take(&mut overlay.list);
    ui.paint_to_with_view(viewport, overlay.font(), view_proj, &mut list);
    overlay.list = list;
}

/// Short pressable control summary appended to `look`.
pub(crate) fn pressable_summary(shared: &SharedUi) -> String {
    shared.borrow().pressable_summary()
}
