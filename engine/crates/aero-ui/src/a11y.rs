//! Accessibility tree exposing UI roles, labels, states, and bounds to the live link.
use crate::draw::Rect;

/// Semantic role exposed for assistive tools and live-link agents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Panel,
    Text,
    Button,
    Checkbox,
    Slider,
    List,
    ListItem,
    Tab,
    TextField,
    Dropdown,
    Dialog,
    Tooltip,
    ProgressBar,
    KeyPrompt,
    RadialMenu,
    Minimap,
    HealthBar,
    Subtitle,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Panel => "panel",
            Role::Text => "text",
            Role::Button => "button",
            Role::Checkbox => "toggle",
            Role::Slider => "slider",
            Role::List => "list",
            Role::ListItem => "item",
            Role::Tab => "tab",
            Role::TextField => "textfield",
            Role::Dropdown => "dropdown",
            Role::Dialog => "dialog",
            Role::Tooltip => "tooltip",
            Role::ProgressBar => "progress",
            Role::KeyPrompt => "prompt",
            Role::RadialMenu => "radial",
            Role::Minimap => "minimap",
            Role::HealthBar => "health",
            Role::Subtitle => "subtitle",
        }
    }
}

/// One node in the exported accessibility tree.
#[derive(Clone, Debug, PartialEq)]
pub struct A11yNode {
    pub node_id: u32,
    pub role: Role,
    pub label: String,
    pub value: String,
    pub rect: Rect,
    pub focused: bool,
    pub enabled: bool,
    pub checked: Option<bool>,
    pub children: Vec<A11yNode>,
}

/// Snapshot of everything interactive and readable currently on screen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct A11yTree {
    pub roots: Vec<A11yNode>,
}

impl A11yTree {
    /// Format a compact plain-text view matching the engine's live-link token rules.
    pub fn to_agent_text(&self) -> String {
        let mut out = String::new();
        for r in &self.roots {
            write_node(r, 0, &mut out);
        }
        out
    }

    /// Find a node by ID in depth-first order.
    pub fn find(&self, id: u32) -> Option<&A11yNode> {
        for r in &self.roots {
            if let Some(n) = find_rec(r, id) {
                return Some(n);
            }
        }
        None
    }
}

fn find_rec(node: &A11yNode, id: u32) -> Option<&A11yNode> {
    if node.node_id == id {
        return Some(node);
    }
    for c in &node.children {
        if let Some(hit) = find_rec(c, id) {
            return Some(hit);
        }
    }
    None
}

fn write_node(node: &A11yNode, depth: usize, out: &mut String) {
    for _ in 0..depth {
        out.push_str("  ");
    }
    out.push_str(node.role.as_str());
    if !node.label.is_empty() {
        out.push(' ');
        out.push('"');
        out.push_str(&node.label);
        out.push('"');
    }
    if !node.value.is_empty() {
        out.push('=');
        out.push_str(&node.value);
    }
    if node.focused {
        out.push_str(" [focus]");
    }
    if let Some(c) = node.checked {
        out.push_str(if c { " [on]" } else { " [off]" });
    }
    if !node.enabled {
        out.push_str(" [disabled]");
    }
    out.push_str(&format!(
        " @{:.0},{:.0} {:.0}x{:.0}\n",
        node.rect.x, node.rect.y, node.rect.w, node.rect.h
    ));
    for c in &node.children {
        write_node(c, depth + 1, out);
    }
}
