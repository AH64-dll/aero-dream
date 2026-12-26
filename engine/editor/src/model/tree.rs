//! Entity hierarchy built from `place.parent`, wildcard search, category filters, and multi-selection.

use crate::model::parse::{EntityData, wildcard_match};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeFilter {
    All,
    Models,
    Lights,
    Groups,
    Fx,
    Hidden,
    Locked,
}

impl TreeFilter {
    pub const ALL: [Self; 7] = [
        Self::All,
        Self::Models,
        Self::Lights,
        Self::Groups,
        Self::Fx,
        Self::Hidden,
        Self::Locked,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Models => "Model",
            Self::Lights => "Light",
            Self::Groups => "Group",
            Self::Fx => "FX",
            Self::Hidden => "Hid",
            Self::Locked => "Lock",
        }
    }

    pub fn matches(self, e: &EntityData, hidden: &BTreeSet<String>, locked: &BTreeSet<String>) -> bool {
        match self {
            Self::All => true,
            Self::Models => e.components.contains_key("model"),
            Self::Lights => e.components.contains_key("light"),
            Self::Groups => e.components.contains_key("group"),
            Self::Fx => {
                e.components.contains_key("effect")
                    || e.components.contains_key("smoke")
                    || e.components.contains_key("water")
                    || e.components.contains_key("blast")
                    || e.components.contains_key("sound")
            }
            Self::Hidden => {
                hidden.contains(&e.name)
                    || e.components
                        .get("model")
                        .and_then(|m| m.get("visible"))
                        .is_some_and(|v| v == "0" || v == "false")
            }
            Self::Locked => locked.contains(&e.name),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TreeRow {
    pub name: String,
    pub depth: usize,
    pub has_children: bool,
    pub expanded: bool,
    pub matched: bool,
    pub components: Vec<String>,
    pub group_file: Option<String>,
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn build_tree(
    entities: &[EntityData],
    filter: &str,
    collapsed: &BTreeSet<String>,
    show_editor_cam: bool,
) -> Vec<TreeRow> {
    let empty = BTreeSet::new();
    build_tree_filtered(entities, filter, TreeFilter::All, &empty, &empty, collapsed, show_editor_cam)
}

pub fn build_tree_filtered(
    entities: &[EntityData],
    filter: &str,
    cat: TreeFilter,
    hidden: &BTreeSet<String>,
    locked: &BTreeSet<String>,
    collapsed: &BTreeSet<String>,
    show_editor_cam: bool,
) -> Vec<TreeRow> {
    let visible: Vec<&EntityData> = entities
        .iter()
        .filter(|e| show_editor_cam || e.name != "editor-cam")
        .collect();
    let names: BTreeSet<&str> = visible.iter().map(|e| e.name.as_str()).collect();
    let mut by_name: BTreeMap<&str, &EntityData> = BTreeMap::new();
    let mut children: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut roots: Vec<&str> = Vec::new();
    for e in &visible {
        by_name.insert(e.name.as_str(), e);
    }
    for e in &visible {
        let p = e.parent().filter(|p| names.contains(p) && *p != e.name.as_str());
        match p {
            Some(parent) => children.entry(parent).or_default().push(e.name.as_str()),
            None => roots.push(e.name.as_str()),
        }
    }
    roots.sort_by(|a, b| natural_cmp(a, b));
    for list in children.values_mut() {
        list.sort_by(|a, b| natural_cmp(a, b));
    }

    let q = filter.trim();
    let active_filter = !q.is_empty() || cat != TreeFilter::All;
    let direct_match: BTreeSet<&str> = visible
        .iter()
        .filter(|e| {
            let text_ok = q.is_empty()
                || wildcard_match(q, &e.name)
                || e.components.keys().any(|c| wildcard_match(q, c))
                || e.components
                    .get("group")
                    .and_then(|g| g.get("file"))
                    .is_some_and(|f| wildcard_match(q, f));
            text_ok && cat.matches(e, hidden, locked)
        })
        .map(|e| e.name.as_str())
        .collect();

    // Keep ancestors of matched entities visible when searching or filtering.
    let mut keep: BTreeSet<&str> = direct_match.clone();
    if active_filter {
        for &m in &direct_match {
            let mut cur = by_name.get(m).and_then(|e| e.parent());
            for _ in 0..32 {
                let Some(p) = cur else { break };
                if !keep.insert(p) { break; }
                cur = by_name.get(p).and_then(|e| e.parent());
            }
        }
    }

    let mut out = Vec::new();
    let mut visited = BTreeSet::new();
    let q_flag = if active_filter { "1" } else { "" };
    for root in roots {
        walk(root, 0, &by_name, &children, &direct_match, &keep, collapsed, q_flag, &mut visited, &mut out);
    }
    // Any entity trapped in a parent cycle still appears at root depth.
    for e in &visible {
        if !visited.contains(e.name.as_str()) && keep.contains(e.name.as_str()) {
            walk(&e.name, 0, &by_name, &children, &direct_match, &keep, collapsed, q_flag, &mut visited, &mut out);
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn walk<'a>(
    name: &'a str,
    depth: usize,
    by_name: &BTreeMap<&'a str, &'a EntityData>,
    children: &BTreeMap<&'a str, Vec<&'a str>>,
    direct_match: &BTreeSet<&'a str>,
    keep: &BTreeSet<&'a str>,
    collapsed: &BTreeSet<String>,
    query: &str,
    visited: &mut BTreeSet<&'a str>,
    out: &mut Vec<TreeRow>,
) {
    if !visited.insert(name) || !keep.contains(name) { return; }
    let Some(ent) = by_name.get(name) else { return };
    let kids = children.get(name);
    let has_children = kids.is_some_and(|v| v.iter().any(|k| keep.contains(k)));
    let expanded = !query.is_empty() || !collapsed.contains(name);
    let group_file = ent
        .components
        .get("group")
        .and_then(|g| g.get("file"))
        .map(|s| s.trim_matches('"').to_string())
        .filter(|s| !s.is_empty());
    out.push(TreeRow {
        name: name.to_string(),
        depth,
        has_children,
        expanded,
        matched: direct_match.contains(name),
        components: ent.components.keys().cloned().collect(),
        group_file,
    });
    if expanded {
        if let Some(list) = kids {
            for k in list {
                walk(k, depth + 1, by_name, children, direct_match, keep, collapsed, query, visited, out);
            }
        }
    }
}

fn split_natural(s: &str) -> (&str, u64) {
    match s.rsplit_once('-') {
        Some((stem, n)) if !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()) => {
            (stem, n.parse::<u64>().unwrap_or(0))
        }
        _ => (s, 0),
    }
}

/// Natural ordering so `crate-2` sorts before `crate-10`.
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (sa, na) = split_natural(a);
    let (sb, nb) = split_natural(b);
    sa.cmp(sb).then(na.cmp(&nb)).then(a.cmp(b))
}

/// Updates multi-selection for plain click, Ctrl/Cmd toggle, or Shift range.
pub fn select_row(
    selection: &mut Vec<String>,
    anchor: &mut Option<String>,
    rows: &[TreeRow],
    name: &str,
    toggle: bool,
    range: bool,
) {
    if range {
        if let Some(a) = anchor.as_deref() {
            let ia = rows.iter().position(|r| r.name == a);
            let ib = rows.iter().position(|r| r.name == name);
            if let (Some(ia), Some(ib)) = (ia, ib) {
                let (lo, hi) = if ia <= ib { (ia, ib) } else { (ib, ia) };
                selection.clear();
                for r in &rows[lo..=hi] {
                    selection.push(r.name.clone());
                }
                return;
            }
        }
    }
    if toggle {
        if let Some(pos) = selection.iter().position(|s| s == name) {
            selection.remove(pos);
        } else {
            selection.push(name.to_string());
        }
        *anchor = Some(name.to_string());
    } else {
        selection.clear();
        selection.push(name.to_string());
        *anchor = Some(name.to_string());
    }
}
