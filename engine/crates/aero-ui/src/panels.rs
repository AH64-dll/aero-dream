//! `panel`: screens of the .ui file on flat things in the world. Players press their buttons by looking at them. That
//! happens in a tick and from the world alone, so that it is the same on all computers and when a recording is played.
use crate::acts::{self, Did};
use crate::draw::DrawList;
use crate::input::{hit_test, InputEvent, InputState, UiEvent};
use crate::layout::{Edges, NodeId, UiTree};
use crate::paint::paint;
use crate::text::{BitmapTestFont, FontProvider};
use crate::ui_bind::{build_screen_tree, ActionMap, BindingState};
use crate::ui_doc::UiScreenDoc;
use crate::{UiSystem, WidgetKind, WorldPanel};
use aero_game::Around;
use aero_math::{Ray, Vec2, Vec3};
use aero_script::abi::RayAsk;
use aero_script::{placed, row_of, rows, Camera, Component, Controls, Panel};
use aero_world::{Entity, Value, World};

/// How a panel looks now.
pub struct PanelSeen {
    pub entity: Entity,
    name: String,
    screen: String,
    pub pixels: [u32; 2],
    binds: BindingState,
    /// What the player here looks at.
    hover: Option<NodeId>,
    /// The number of the file that it was last seen with.
    file: u32,
    /// Another number whenever it looks different.
    pub version: u32,
}

/// Where somebody looks: the panel, whose it is, and the pixel.
struct Aim {
    entity: Entity,
    at: Vec2,
}

fn tree_of(doc: &UiScreenDoc, binds: &BindingState, pixels: Vec2, font: &dyn FontProvider) -> (UiTree, ActionMap) {
    let (mut tree, actions) = build_screen_tree(doc, binds, None, 1.0, 0.0, 1.0);
    tree.layout(pixels, Edges::all(0.0), 1.0, font);
    (tree, actions)
}

/// Whether `one` is `of`, or hangs at it.
fn belongs(world: &World, one: Entity, of: Entity) -> bool {
    let mut now = of;
    for _ in 0..32 {
        if now == one {
            return true;
        }
        match row_of::<aero_script::Place>(world, now.index) {
            Some(p) if world.is_alive(p.parent) => now = p.parent,
            _ => return false,
        }
    }
    false
}

/// The first panel in the middle of what this player sees, if nothing is before it and the figure is near enough.
fn aim(world: &World, around: &Around, player: u32) -> Option<Aim> {
    let (panels, all) = rows::<Panel>(world);
    let eye = aero_script::view_of(world, player)?;
    if row_of::<Camera>(world, eye.index)?.flat > 0.0 {
        return None;
    }
    let from = placed(world, eye.index)?;
    let figure = aero_script::figure_of(world, player)?;
    let stands = placed(world, figure.index)?.position;
    let ray = Ray { origin: from.position, direction: from.rotation * -Vec3::Z };
    let mut best: Option<(f32, Aim)> = None;
    for (index, panel) in panels.iter().zip(all).filter(|p| p.1.reach > 0.0) {
        let (Some(entity), Some(place)) = (world.entity(*index), placed(world, *index)) else { continue };
        let size = Vec2::new(panel.size.x * place.scale.x.abs(), panel.size.y * place.scale.y.abs());
        let Some((far, at)) = WorldPanel::new(place.position, place.rotation, size, pixels(panel)).intersect_ray(ray) else { continue };
        if (ray.at(far) - stands).length() <= panel.reach && best.as_ref().is_none_or(|b| far < b.0) {
            best = Some((far, Aim { entity, at }));
        }
    }
    let (far, aim) = best?;
    let ask = RayAsk { from: ray.origin, direction: ray.direction, reach: far - 0.03, ignore: figure };
    let is_free = ask.reach <= 0.0 || around.ray(&ask).is_none_or(|hit| belongs(world, hit.entity, aim.entity));
    is_free.then_some(aim)
}

fn pixels(panel: &Panel) -> Vec2 {
    Vec2::new(panel.pixels.x.round().clamp(16.0, 2048.0), panel.pixels.y.round().clamp(16.0, 2048.0))
}

impl UiSystem {
    /// What the panels show, and who presses something on them.
    pub(crate) fn step_panels(&mut self, world: &mut World, around: &Around) {
        if rows::<Panel>(world).0.is_empty() {
            self.panels.clear();
            return;
        }
        let me = world.me;
        let players: Vec<(u32, bool)> = rows::<Controls>(world).1.iter().map(|c| (c.player, c.presses(Controls::USE))).collect();
        let mut hover = None;
        for (player, presses) in players.into_iter().filter(|p| p.1 || p.0 == me) {
            let Some(aim) = aim(world, around, player) else { continue };
            let Some(panel) = row_of::<Panel>(world, aim.entity.index).copied() else { continue };
            let doc = self.doc.screens.iter().find(|s| s.name == world.texts.get(panel.screen)).cloned();
            let Some(doc) = doc else { continue };
            // Not the numbers that still run to where they should be: those aren't the same on all computers.
            let mut binds = BindingState::default();
            binds.sync(&doc, world, 0.0);
            let bitmap = BitmapTestFont;
            let font: &dyn FontProvider = self.font.as_ref().map_or(&bitmap, |f| f);
            let (mut tree, actions) = tree_of(&doc, &binds, pixels(&panel), font);
            if player == me {
                hover = hit_test(&tree, aim.at).filter(|id| does_something(&tree, *id)).map(|id| (aim.entity, id));
            }
            if presses {
                self.press_at(world, around, &mut tree, &actions, &aim, player);
            }
        }
        self.look_at_panels(world, around.dt, hover);
    }

    fn press_at(&mut self, world: &mut World, around: &Around, tree: &mut UiTree, actions: &ActionMap, aim: &Aim, player: u32) {
        let mut finger = InputState::new();
        let mut all = finger.handle(tree, InputEvent::PointerDown { pointer_id: 0, pos: aim.at, button: 0 });
        all.extend(finger.handle(tree, InputEvent::PointerUp { pointer_id: 0, pos: aim.at, button: 0 }));
        for one in all {
            let (id, did) = match one {
                UiEvent::Clicked(id) => (id, Did::Pressed),
                UiEvent::Toggled(id, on) => (id, Did::Is(on as u32 as f32)),
                UiEvent::SliderChanged(id, value) => (id, Did::Is(value)),
                UiEvent::ListSelected(id, row) => (id, Did::Is(row as f32)),
                _ => continue,
            };
            let Some(does) = actions.events.get(&id) else { continue };
            let mut left = Vec::new();
            for one in does.split(';').map(str::trim).filter(|o| !o.is_empty()) {
                if let Some(name) = one.strip_prefix("go ") {
                    // On a panel it is the panel that goes to another screen, for everybody.
                    let name = world.texts.put(name.trim());
                    let _ = world.set(aim.entity, Panel::NAME, "screen", &Value::Text(name));
                } else if !acts::is_own(one) {
                    left.push(acts::mine(world, one, player));
                } else if player == world.me {
                    if let Some(Err(why)) = acts::own(self, one) {
                        self.error = Some(why);
                    }
                }
            }
            if !left.is_empty() {
                self.agreed.push((left.join(";"), did, player));
            }
            if !around.is_shared {
                acts::click(world, did);
            }
        }
    }

    /// Finds out which panels look different from before.
    fn look_at_panels(&mut self, world: &World, dt: f32, hover: Option<(Entity, NodeId)>) {
        let (ids, all) = rows::<Panel>(world);
        self.panels.retain(|p| world.is_alive(p.entity) && ids.contains(&p.entity.index));
        for (index, panel) in ids.iter().zip(all) {
            let Some(entity) = world.entity(*index) else { continue };
            let at = match self.panels.iter().position(|p| p.entity == entity) {
                Some(at) => at,
                None => {
                    self.panels.push(PanelSeen {
                        entity, name: world.name(entity), screen: String::new(), pixels: [0; 2], binds: BindingState::default(),
                        hover: None, file: 0, version: 0,
                    });
                    self.panels.len() - 1
                }
            };
            let size = pixels(panel);
            let (screen, pixels) = (world.texts.get(panel.screen), [size.x as u32, size.y as u32]);
            let doc = self.doc.screens.iter().find(|s| s.name == screen);
            let seen = &mut self.panels[at];
            let hover = hover.filter(|h| h.0 == entity).map(|h| h.1);
            let mut is_new = seen.screen != screen || seen.pixels != pixels || seen.hover != hover || seen.file != self.file;
            if seen.screen != screen || seen.file != self.file {
                seen.binds = BindingState::default();
                if doc.is_none() && !screen.is_empty() && !self.doc.screens.is_empty() {
                    let names: Vec<&str> = self.doc.screens.iter().map(|s| s.name.as_str()).collect();
                    self.error = Some(format!("{}.panel: no screen called '{screen}' (have: {})", seen.name, names.join(" ")));
                }
                seen.screen = screen.into();
            }
            if let Some(doc) = doc {
                is_new |= seen.binds.sync(doc, world, dt);
            }
            (seen.pixels, seen.hover, seen.file) = (pixels, hover, self.file);
            if is_new {
                // Never one that an older game had, whose pictures may still be there.
                self.looks = self.looks.wrapping_add(1);
                seen.version = self.looks;
            }
        }
    }

    /// Paints one of `panels`, and says which images it needs.
    pub fn paint_panel(&self, which: usize, font: &dyn FontProvider, out: &mut DrawList) -> Vec<String> {
        out.clear();
        let Some(seen) = self.panels.get(which) else { return Vec::new() };
        let Some(doc) = self.doc.screens.iter().find(|s| s.name == seen.screen) else { return Vec::new() };
        let (mut tree, actions) = tree_of(doc, &seen.binds, Vec2::new(seen.pixels[0] as f32, seen.pixels[1] as f32), font);
        tree.hovered = seen.hover;
        paint(&mut tree, &self.theme, font, None, out);
        actions.images
    }

    /// For agents: presses a button of a panel wherever its player looks. False if no panel has it.
    pub(crate) fn press_on_panels(&mut self, needle: &str) -> bool {
        for seen in &self.panels {
            let Some(doc) = self.doc.screens.iter().find(|s| s.name == seen.screen) else { continue };
            let (tree, actions) = build_screen_tree(doc, &seen.binds, None, 1.0, 0.0, 1.0);
            let is_it = |n: &crate::layout::UiNode| {
                let label = match &n.widget {
                    WidgetKind::Button { label, .. } | WidgetKind::Toggle { label, .. } => label.to_lowercase(),
                    _ => return false,
                };
                label == needle || actions.events.get(&n.id).is_some_and(|does| does.to_lowercase() == needle)
            };
            let Some(node) = tree.nodes.iter().find(|n| is_it(n)) else { continue };
            let Some(does) = actions.events.get(&node.id) else { continue };
            let did = if let WidgetKind::Toggle { checked, .. } = &node.widget { Did::Is(!checked as u32 as f32) } else { Did::Pressed };
            let words: Vec<String> = does.split(';').map(str::trim).map(|one| match one.strip_prefix("go ") {
                Some(to) => format!("{}.panel.screen={}", seen.name, to.trim()),
                None => one.to_string(),
            }).collect();
            self.pending_events.push((words.join(";"), did));
            return true;
        }
        false
    }

    /// What can be pressed on panels, for agents.
    pub(crate) fn panel_words(&self) -> Vec<String> {
        let mut out = Vec::new();
        for seen in &self.panels {
            let Some(doc) = self.doc.screens.iter().find(|s| s.name == seen.screen) else { continue };
            let (tree, _) = build_screen_tree(doc, &seen.binds, None, 1.0, 0.0, 1.0);
            let mut words = Vec::new();
            for n in tree.nodes.iter().filter(|n| n.visible) {
                match &n.widget {
                    WidgetKind::Button { label, .. } => words.push(format!("[{label}{}]", if seen.hover == Some(n.id) { "*" } else { "" })),
                    WidgetKind::Toggle { label, checked } => words.push(format!("[{label}: {}]", if *checked { "on" } else { "off" })),
                    WidgetKind::Text { spans, .. } => words.push(spans.iter().map(|s| s.text.as_str()).collect()),
                    _ => {}
                }
            }
            out.push(format!("panel {} {}: {}", seen.name, seen.screen, words.join(" ")));
        }
        out
    }
}

fn does_something(tree: &UiTree, id: NodeId) -> bool {
    tree.nodes.get(id.0 as usize).is_some_and(|n| {
        n.enabled && matches!(n.widget, WidgetKind::Button { .. } | WidgetKind::Toggle { .. } | WidgetKind::Slider { .. } | WidgetKind::VirtualList { .. })
    })
}
