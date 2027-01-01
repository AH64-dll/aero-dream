//! Connects `aero-ui`'s `UiSystem` to the running game, input routing, mouse capture, and `UiOverlay`.
use aero_game::{Around, Hit, Hits, Said, System};
use aero_jobs::Pool;
use aero_math::{Mat4, Vec2};
use aero_render::{ImpactDust, PanelWish, UiOverlay};
use aero_ui::{hit_test, FocusDir, InputEvent, Key as UiKey, UiSystem, WidgetKind};
use aero_window::{Axis, Button, Event, Key};
use aero_world::{Value, World};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub(crate) type SharedUi = Rc<RefCell<UiSystem>>;
/// What the next picture has to show of things that hit each other.
#[derive(Default)]
pub(crate) struct Blows {
    pub hits: Vec<Hit>,
    /// In flat worlds, whose physics only says that something was hit.
    pub dust: Vec<ImpactDust>,
}
pub(crate) type SharedImpacts = Rc<RefCell<Blows>>;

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
    hits: Hits,
    last_err: Option<String>,
    /// The text of the `screen` component when it was looked at last.
    asked: Option<aero_world::Text>,
    /// Of the game, for its letters.
    folder: PathBuf,
}

impl Interface {
    pub fn new(ui: SharedUi, impacts: SharedImpacts, hits: Hits, folder: PathBuf) -> Self {
        Self { ui, impacts, hits, last_err: None, asked: Some(aero_world::Text(0)), folder }
    }
}

/// The first `screen` component, and whose it is.
fn screen(world: &World) -> Option<(aero_world::Entity, aero_script::Screen)> {
    let (ids, all) = aero_script::rows::<aero_script::Screen>(world);
    Some((world.entity(*ids.first()?)?, *all.first()?))
}

impl Interface {
    /// The hits of this tick, for the next picture.
    fn collect(&mut self, world: &World) {
        let known = self.hits.borrow();
        let mut blows = self.impacts.borrow_mut();
        let blows = &mut *blows;
        let is_known = known.of(world.tick).inspect(|all| {
            // A foot only stirs up earth.
            let shows = |h: &&Hit| if h.is_step { h.on == "dirt" } else { h.impulse * h.speed > 2.0 };
            let room = 64usize.saturating_sub(blows.hits.len());
            blows.hits.extend(all.iter().filter(shows).take(room));
            // Hard rubble/wall hits emit material-tinted dust clouds scaled by kinetic energy lost.
            for h in all.iter().filter(|h| !h.is_step && h.impulse * h.speed > (if h.of == "flesh" || h.on == "flesh" { 400.0 } else { 35.0 }) && h.at.is_finite()) {
                if blows.dust.len() >= 18 {
                    break;
                }
                let color = match h.of {
                    "brick" => [0.62, 0.36, 0.26],
                    "wood" => [0.58, 0.44, 0.28],
                    "glass" => [0.76, 0.80, 0.82],
                    "metal" => [0.34, 0.32, 0.30],
                    _ => [0.64, 0.62, 0.56],
                };
                let strength = (h.impulse * h.speed * 0.04).sqrt().clamp(2.4, 12.0);
                blows.dust.push(ImpactDust { at: h.at, speed: strength, color });
            }
        }).is_some();
        drop(known);
        let dust = &mut blows.dust;
        for ev in world.events.now() {
            if is_known || dust.len() >= 12 {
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
    }

    /// Scripts say what is shown by changing the component.
    fn show_asked(&mut self, world: &World) {
        let Some((_, screen)) = screen(world) else { return };
        // After loading, the interface knows better: it may have left a menu.
        if self.asked.is_some_and(|a| a != screen.show) {
            let name = world.texts.get(screen.show);
            let mut ui = self.ui.borrow_mut();
            // What is wrong with the file comes first: it may be why there is no such screen.
            if !ui.set_screen(name) && ui.error.is_none() {
                ui.error = Some(format!("no screen called '{name}' (have: {})", ui.screens().join(" ")));
            }
        }
        self.asked = Some(screen.show);
    }

    /// And they see where the player went.
    fn tell_shown(&mut self, world: &mut World) {
        let Some((entity, screen)) = screen(world) else { return };
        let ui = self.ui.borrow();
        let shown = if ui.active_screen.is_empty() { "none" } else { ui.active_screen.as_str() };
        if world.texts.get(screen.show) != shown && !ui.screens().is_empty() {
            let shown = world.texts.put(shown);
            let _ = world.set(entity, "screen", "show", &Value::Text(shown));
            self.asked = Some(shown);
        }
        if world.texts.get(screen.chosen) != ui.chosen() {
            let chosen = world.texts.put(ui.chosen());
            let _ = world.set(entity, "screen", "chosen", &Value::Text(chosen));
        }
    }
}

impl System for Interface {
    fn name(&self) -> &'static str {
        "ui"
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        self.collect(world);
        self.show_asked(world);
        if !aero_script::rows::<aero_script::Panel>(world).0.is_empty() {
            give_font(&mut self.ui.borrow_mut(), &self.folder);
        }
        // Looking for a new file asks the disk, so not in each tick.
        if world.tick % 30 == 0 && !self.ui.borrow().has_file() {
            if let Some(file) = find_ui_file(&self.folder) {
                self.ui.borrow_mut().read_from(file);
            }
        }
        self.ui.borrow_mut().step(world, around);
        // Everybody may look at another screen.
        if !around.is_shared {
            self.tell_shown(world);
        }
    }

    fn pauses(&self) -> bool {
        self.ui.borrow().pauses()
    }

    fn resume(&mut self) {
        self.ui.borrow_mut().resume();
    }

    fn did(&self) -> Vec<u8> {
        self.ui.borrow().did()
    }

    fn redo(&mut self, did: &[u8]) {
        self.ui.borrow_mut().redo(did);
    }

    fn share(&mut self, world: &World) -> Vec<u8> {
        self.ui.borrow_mut().share(world)
    }

    fn is_personal(&self) -> bool {
        true
    }

    fn wishes(&mut self) -> Vec<String> {
        self.ui.borrow_mut().wishes()
    }

    fn quits(&self) -> bool {
        self.ui.borrow().quits
    }

    fn press(&mut self, name: &str) -> Option<Result<(), String>> {
        let mut ui = self.ui.borrow_mut();
        Some(if ui.press(name) { Ok(()) } else { Err(format!("no button '{name}'. {}", ui.pressable_summary())) })
    }

    fn words(&self) -> String {
        self.ui.borrow().see()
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
        self.asked = if bytes.is_empty() { Some(aero_world::Text(0)) } else { None };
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

/// Which way the left stick was pushed just now. It counts once for each push, as a button does: from 0.6 on, and again
/// when it was back below 0.4. A stick tells its way many times on each journey.
fn pushed(stick: &mut [i8; 2], axis: Axis, value: f32) -> Option<(&'static str, FocusDir)> {
    let across = match axis {
        Axis::LeftX => 0,
        Axis::LeftY => 1,
        _ => return None,
    };
    let way = if value.abs() > 0.6 { value.signum() as i8 } else { 0 };
    if way == stick[across] || way == 0 && value.abs() >= 0.4 {
        return None;
    }
    stick[across] = way;
    [("left", FocusDir::Left), ("right", FocusDir::Right), ("up", FocusDir::Up), ("down", FocusDir::Down)]
        .into_iter()
        .nth(across * 2 + (way > 0) as usize)
        .filter(|_| way != 0)
}

fn give_font(ui: &mut UiSystem, folder: &Path) {
    if ui.font.is_none() {
        let (first, others) = aero_assets::load_font_chain(Some(folder));
        ui.font = Some(aero_ui::AeroFont::from_chain(first, others));
    }
}

/// In a hidden game nobody paints the menu, and without that a key wouldn't know which button is below another.
pub(crate) fn lay_out(shared: &SharedUi, folder: &Path, size: [u32; 2]) {
    let mut ui = shared.borrow_mut();
    if !ui.has_visible_content() {
        return;
    }
    give_font(&mut ui, folder);
    if let Some(font) = ui.font.take() {
        ui.lay_out(Vec2::new(size[0].max(1) as f32, size[1].max(1) as f32), &font);
        ui.font = Some(font);
    }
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
    let sx = pixel_scale[0].max(0.1);
    let sy = pixel_scale[1].max(0.1);
    let writes = ui.tree.focused.is_some_and(|id| {
        matches!(ui.tree.nodes.get(id.0 as usize).map(|n| &n.widget), Some(WidgetKind::TextField(_)))
    });
    for ev in events {
        if ui.listens.is_some() {
            if let Some(input) = crate::hands::Input::pressed(ev) {
                ui.hear(&input.name());
                continue;
            }
        }
        let push = match ev {
            Event::PadAxis { axis, value, .. } => pushed(&mut ui.stick, *axis, *value),
            _ => None,
        };
        let key = match ev {
            // Without a menu the stick is there to walk.
            Event::PadAxis { .. } if interactive || ui.pauses() => push.map_or(String::new(), |p| p.0.into()),
            Event::Key { key, down: true, repeat: false } if !writes || *key == Key::Escape => format!("{key:?}"),
            Event::PadButton { button, down: true, .. } => format!("{button:?}"),
            _ => String::new(),
        };
        if !key.is_empty() && ui.key(&key.to_ascii_lowercase()) {
            continue;
        }
        if !interactive && ui.input.captured.is_none() {
            out.push(ev.clone());
            continue;
        }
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
                // A hand that has just steered with W A S D goes on with them in a menu, but not where somebody writes.
                let writes = ui.tree.focused.is_some_and(|id| matches!(ui.tree.nodes.get(id.0 as usize).map(|n| &n.widget), Some(WidgetKind::TextField(_))));
                let ui_ev = match key {
                    Key::Up => Some(InputEvent::FocusMove(FocusDir::Up)),
                    Key::Down => Some(InputEvent::FocusMove(FocusDir::Down)),
                    Key::Left => Some(InputEvent::FocusMove(FocusDir::Left)),
                    Key::Right => Some(InputEvent::FocusMove(FocusDir::Right)),
                    Key::W if !writes => Some(InputEvent::FocusMove(FocusDir::Up)),
                    Key::S if !writes => Some(InputEvent::FocusMove(FocusDir::Down)),
                    Key::A if !writes => Some(InputEvent::FocusMove(FocusDir::Left)),
                    Key::D if !writes => Some(InputEvent::FocusMove(FocusDir::Right)),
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
            Event::PadAxis { axis: Axis::LeftX | Axis::LeftY, value, .. } => {
                if let Some((_, way)) = push {
                    ui.handle_input(InputEvent::FocusMove(way));
                }
                used = value.abs() > 0.6;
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

/// Paints those panels in the world that look different from before.
pub(crate) fn paint_panels(shared: &SharedUi, overlay: &mut UiOverlay, gpu: &mut aero_gpu::Gpu, library: &aero_render::Library) {
    let ui = shared.borrow();
    let wishes: Vec<PanelWish> = ui.panels.iter().map(|p| PanelWish { entity: p.entity.index, version: p.version, size: p.pixels }).collect();
    let done = overlay.sync_panels(gpu, library, &wishes, |which, font, list| ui.paint_panel(which, font, list));
    drop(ui);
    if let Err(why) = done {
        shared.borrow_mut().error = Some(format!("panels: {why}"));
    }
}

/// Short pressable control summary appended to `look`.
pub(crate) fn pressable_summary(shared: &SharedUi) -> String {
    shared.borrow().pressable_summary()
}

#[cfg(test)]
#[path = "interface_tests.rs"]
mod tests;
