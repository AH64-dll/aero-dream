//! Connects `aero-ui`'s `UiSystem` to the running game, input routing, `look`, and `aero-render`'s `UiOverlay`.
use aero_game::{Around, Said, System};
use aero_jobs::Pool;
use aero_math::Vec2;
use aero_render::UiOverlay;
use aero_ui::{hit_test, FocusDir, InputEvent, Key as UiKey, UiSystem, WidgetKind};
use aero_window::{Button, Event, Key};
use aero_world::World;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub(crate) type SharedUi = Rc<RefCell<UiSystem>>;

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
    last_err: Option<String>,
}

impl Interface {
    pub fn new(ui: SharedUi) -> Self {
        Self { ui, last_err: None }
    }
}

impl System for Interface {
    fn name(&self) -> &'static str {
        "ui"
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        self.ui.borrow_mut().step(world, around);
    }

    fn commands(&self) -> &'static [(&'static str, &'static str)] {
        &[(
            "ui",
            "ui [look|press NAME|screen NAME|scale F|reload|screens] - inspect, press or reload the interface",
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
fn has_interactive(ui: &UiSystem) -> bool {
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
                used = ui.input.captured.is_some();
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
            Event::Key { key, down: true, .. } => {
                let ui_ev = match key {
                    Key::Up => Some(InputEvent::FocusMove(FocusDir::Up)),
                    Key::Down => Some(InputEvent::FocusMove(FocusDir::Down)),
                    Key::Left => Some(InputEvent::FocusMove(FocusDir::Left)),
                    Key::Right => Some(InputEvent::FocusMove(FocusDir::Right)),
                    Key::Tab => Some(InputEvent::KeyDown(UiKey::Tab)),
                    Key::Enter | Key::Space => Some(InputEvent::Confirm),
                    Key::Escape => Some(InputEvent::Cancel),
                    _ => None,
                };
                if let Some(iev) = ui_ev {
                    used = !ui.handle_input(iev).is_empty() || matches!(key, Key::Tab | Key::Enter | Key::Space);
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
            _ => {}
        }
        if !used {
            out.push(ev.clone());
        }
    }
}

/// Paints `UiSystem` into `overlay.list` at exact target pixel dimensions.
pub(crate) fn paint_overlay(shared: &SharedUi, overlay: &mut UiOverlay, size: [u32; 2]) {
    let mut ui = shared.borrow_mut();
    if ui.active_screen.is_empty() && ui.error.is_none() {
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
    ui.paint_to(viewport, overlay.font(), &mut list);
    overlay.list = list;
}

/// Short pressable control summary appended to `look`.
pub(crate) fn pressable_summary(shared: &SharedUi) -> String {
    shared.borrow().pressable_summary()
}
