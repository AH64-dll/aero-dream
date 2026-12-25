//! Parsers for replies from `aero-live`.

use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub struct FieldSchema {
    pub name: String,
    pub kind: String,
    pub default: String,
    pub range: Option<(f32, f32)>,
    pub help: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ComponentSchema {
    pub name: String,
    pub count: usize,
    pub help: String,
    pub fields: Vec<FieldSchema>,
}

impl ComponentSchema {
    pub fn field(&self, name: &str) -> Option<&FieldSchema> {
        self.fields.iter().find(|f| f.name == name)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EntityData {
    pub name: String,
    /// Map component name -> (field name -> non-default raw string value).
    pub components: BTreeMap<String, BTreeMap<String, String>>,
}

impl EntityData {
    pub fn raw_value(&self, comp: &str, field: &str, schemas: &BTreeMap<String, ComponentSchema>) -> String {
        if let Some(v) = self.components.get(comp).and_then(|fs| fs.get(field)) {
            return v.clone();
        }
        schemas
            .get(comp)
            .and_then(|s| s.field(field))
            .map(|f| f.default.clone())
            .unwrap_or_default()
    }
    pub fn is_default(&self, comp: &str, field: &str) -> bool {
        !self.components.get(comp).is_some_and(|fs| fs.contains_key(field))
    }
    pub fn parent(&self) -> Option<&str> {
        let v = self.components.get("place")?.get("parent")?.trim().trim_matches('"');
        if v.is_empty() || v == "none" { None } else { Some(v) }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PerfSample {
    pub tick_us: f32,
    pub budget_us: f32,
    pub systems: Vec<(String, f32)>,
    pub gpu_ms: f32,
    pub resolution: (u32, u32),
    pub things: u32,
    pub clusters: u32,
    pub gpu_zones: Vec<(String, f32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Warn,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LogLine {
    pub level: LogLevel,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DiffLine {
    pub entity: String,
    pub kind: DiffKind,
    pub summary: String,
    pub revert_cmd: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffKind {
    Added,
    Removed,
    Changed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShotInfo {
    pub path: String,
    pub width: u32,
    pub height: u32,
}

/// Splits a reply line ending with `+N more lines: more`.
pub fn split_more(reply: &str) -> (&str, bool) {
    if let Some((head, tail)) = reply.rsplit_once('\n') {
        if tail.starts_with('+') && tail.ends_with("more lines: more") {
            return (head, true);
        }
    }
    (reply, false)
}

/// Reads the `components:` line and verb/command names from bare `help`.
pub fn parse_help_index(text: &str) -> (Vec<String>, Vec<String>) {
    let mut verbs = Vec::new();
    let mut comps = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("components:") {
            comps.extend(rest.split_whitespace().map(str::to_string));
            continue;
        }
        if let Some(word) = t.split_whitespace().next() {
            if word.chars().all(|c| c.is_ascii_lowercase() || c == '_' || c == '-') && !word.is_empty() {
                if !verbs.iter().any(|v| v == word) {
                    verbs.push(word.to_string());
                }
            }
        }
    }
    (verbs, comps)
}

/// Reads `help COMPONENT` into a `ComponentSchema`.
pub fn parse_schema(text: &str) -> Option<ComponentSchema> {
    let mut lines = text.lines();
    let head = lines.next()?.trim();
    if head.starts_with("ERROR") { return None; }
    let (left, help) = head.split_once(':').map(|(a, b)| (a.trim(), b.trim())).unwrap_or((head, ""));
    let mut parts = left.split_whitespace();
    let name = parts.next()?.to_string();
    let count = parts
        .next()
        .and_then(|s| s.strip_prefix('x'))
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    let mut fields = Vec::new();
    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() { continue; }
        if let Some(f) = parse_field_line(trimmed) {
            fields.push(f);
        }
    }
    Some(ComponentSchema { name, count, help: help.to_string(), fields })
}

fn parse_field_line(line: &str) -> Option<FieldSchema> {
    // Format from `aero-live/src/help.rs`:
    // `name: kind = default [(least to most)] [help]`
    let (name, rest) = line.split_once(':')?;
    let rest = rest.trim();
    let (kind, rest) = rest.split_once('=').map(|(k, r)| (k.trim(), r.trim()))?;
    let (default, tail) = read_token(rest);
    let mut tail = tail.trim();
    let mut range = None;
    if tail.starts_with('(') {
        if let Some(end) = tail.find(')') {
            let inside = &tail[1..end];
            if let Some((a, b)) = inside.split_once(" to ") {
                if let (Ok(lo), Ok(hi)) = (a.trim().parse::<f32>(), b.trim().parse::<f32>()) {
                    range = Some((lo, hi));
                }
            }
            tail = tail[end + 1..].trim();
        }
    }
    Some(FieldSchema {
        name: name.trim().to_string(),
        kind: kind.to_string(),
        default: default.trim_matches('"').to_string(),
        range,
        help: tail.to_string(),
    })
}

fn read_token(s: &str) -> (&str, &str) {
    let s = s.trim_start();
    if let Some(rest) = s.strip_prefix('"') {
        let mut esc = false;
        for (i, ch) in rest.char_indices() {
            if esc { esc = false; continue; }
            if ch == '\\' { esc = true; continue; }
            if ch == '"' {
                return (&s[..i + 2], &rest[i + 1..]);
            }
        }
        return (s, "");
    }
    match s.find(char::is_whitespace) {
        Some(i) => (&s[..i], &s[i..]),
        None => (s, ""),
    }
}

/// Parses `ls *` lines: `name: comp k=v | comp2 k=v` or `name: empty`.
pub fn parse_ls_entities(text: &str) -> Vec<EntityData> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with("ERROR") || line.starts_with("tick ") { continue; }
        if line.starts_with('+') && line.ends_with("more lines: more") { continue; }
        let Some((name, rest)) = line.split_once(':') else { continue };
        let name = name.trim();
        if name.is_empty() || name.contains(' ') { continue; }
        let mut components = BTreeMap::new();
        let rest = rest.trim();
        if rest != "empty" && !rest.is_empty() {
            for seg in rest.split(" | ") {
                let mut tokens = split_tokens(seg);
                if tokens.is_empty() { continue; }
                let comp = tokens.remove(0);
                let mut fields = BTreeMap::new();
                for tok in tokens {
                    if let Some((k, v)) = tok.split_once('=') {
                        fields.insert(k.to_string(), v.trim_matches('"').to_string());
                    }
                }
                components.insert(comp, fields);
            }
        }
        out.push(EntityData { name: name.to_string(), components });
    }
    out
}

pub fn split_tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut esc = false;
    for c in s.chars() {
        if esc { cur.push(c); esc = false; continue; }
        match c {
            '\\' if quoted => esc = true,
            '"' => { quoted = !quoted; cur.push(c); }
            w if w.is_whitespace() && !quoted => {
                if !cur.is_empty() { out.push(std::mem::take(&mut cur)); }
            }
            other => cur.push(other),
        }
    }
    if !cur.is_empty() { out.push(cur); }
    out
}

pub fn parse_perf(text: &str) -> Option<PerfSample> {
    let mut lines = text.lines();
    let tick_line = lines.next()?.trim();
    if tick_line.starts_with("ERROR") { return None; }
    // `tick 42 us of 16666: physics 30, anim 12`
    let rest = tick_line.strip_prefix("tick ")?;
    let (tick_us_s, rest) = rest.split_once(" us of ")?;
    let tick_us = tick_us_s.trim().parse::<f32>().ok()?;
    let (budget_s, sys_s) = rest.split_once(':').unwrap_or((rest, ""));
    let budget_us = budget_s.trim().parse::<f32>().unwrap_or(16_666.0);
    let mut systems = Vec::new();
    for item in sys_s.split(',') {
        let mut p = item.split_whitespace();
        if let (Some(n), Some(v)) = (p.next(), p.next()) {
            if let Ok(us) = v.parse::<f32>() {
                systems.push((n.to_string(), us));
            }
        }
    }
    let mut gpu_ms = 0.0;
    let mut resolution = (0, 0);
    let mut things = 0;
    let mut clusters = 0;
    let mut gpu_zones = Vec::new();
    if let Some(gline) = lines.next().map(str::trim) {
        if let Some(grest) = gline.strip_prefix("gpu ") {
            // `gpu 1.23 ms at 640x360, 4 things, 12 clusters: cull 0.12, shade 0.80`
            if let Some((ms_s, tail)) = grest.split_once(" ms at ") {
                gpu_ms = ms_s.trim().parse::<f32>().unwrap_or(0.0);
                let (meta, zlist) = tail.split_once(':').unwrap_or((tail, ""));
                let mut mparts = meta.split(',').map(str::trim);
                if let Some(res) = mparts.next() {
                    if let Some((w, h)) = res.split_once('x') {
                        resolution = (w.parse().unwrap_or(0), h.parse().unwrap_or(0));
                    }
                }
                if let Some(th) = mparts.next() {
                    things = th.split_whitespace().next().and_then(|s| s.parse().ok()).unwrap_or(0);
                }
                if let Some(cl) = mparts.next() {
                    clusters = cl.split_whitespace().next().and_then(|s| s.parse().ok()).unwrap_or(0);
                }
                for item in zlist.split(',') {
                    let mut p = item.split_whitespace();
                    if let (Some(n), Some(v)) = (p.next(), p.next()) {
                        if let Ok(ms) = v.parse::<f32>() {
                            gpu_zones.push((n.to_string(), ms));
                        }
                    }
                }
            }
        }
    }
    Some(PerfSample { tick_us, budget_us, systems, gpu_ms, resolution, things, clusters, gpu_zones })
}

pub fn parse_log(text: &str) -> Vec<LogLine> {
    let t = text.trim();
    if t.is_empty() || t == "empty" || t.starts_with("ERROR") {
        return Vec::new();
    }
    t.lines()
        .map(|l| {
            let low = l.to_ascii_lowercase();
            let level = if l.starts_with("ERROR") || low.contains("error") || low.contains("panic") {
                LogLevel::Error
            } else if l.starts_with("WARNING") || low.contains("warn") {
                LogLevel::Warn
            } else {
                LogLevel::Info
            };
            LogLine { level, text: l.to_string() }
        })
        .collect()
}

pub fn parse_changes(text: &str) -> Vec<DiffLine> {
    let t = text.trim();
    if t.is_empty() || t.starts_with("nothing in") || t.starts_with("from now on") || t.starts_with("ERROR") {
        return Vec::new();
    }
    let mut out = Vec::new();
    for line in t.lines() {
        let l = line.trim();
        if l.is_empty() || l.ends_with("ticks:") { continue; }
        if let Some(rest) = l.strip_prefix('+') {
            let entity = rest.split(':').next().unwrap_or(rest).trim().to_string();
            let revert_cmd = Some(format!("del {}", entity));
            out.push(DiffLine { entity, kind: DiffKind::Added, summary: l.to_string(), revert_cmd });
        } else if let Some(rest) = l.strip_prefix('-') {
            let entity = rest.trim().to_string();
            out.push(DiffLine { entity, kind: DiffKind::Removed, summary: l.to_string(), revert_cmd: None });
        } else if let Some((entity, rest)) = l.split_once(':') {
            let entity = entity.trim().to_string();
            let revert_cmd = build_revert(&entity, rest);
            out.push(DiffLine {
                entity: entity.clone(),
                kind: DiffKind::Changed,
                summary: format!("{entity}: {}", rest.trim()),
                revert_cmd,
            });
        }
    }
    out
}

fn build_revert(entity: &str, rest: &str) -> Option<String> {
    let mut cmds = Vec::new();
    // `aero-live` joins diff items with ", " while vector values use bare ",".
    for part in rest.split(", ") {
        let p = part.trim();
        if let Some(comp) = p.strip_prefix('+') {
            cmds.push(format!("del {entity}.{comp}"));
            continue;
        }
        if p.starts_with('-') { return None; }
        // `comp.field old -> new`
        if let Some((addr, values)) = p.split_once(' ') {
            if let Some((old_val, _new_val)) = values.split_once(" -> ") {
                if addr.contains('.') {
                    let v = old_val.trim();
                    let v = if v.contains(' ') { format!("\"{v}\"") } else { v.to_string() };
                    cmds.push(format!("set {entity}.{addr}={v}"));
                }
            }
        }
    }
    if cmds.is_empty() { None } else { Some(cmds.join("; ")) }
}

pub fn parse_shot(text: &str) -> Option<ShotInfo> {
    let line = text.lines().find(|l| !l.trim().is_empty())?.trim();
    if line.starts_with("ERROR") { return None; }
    let (path, size) = line.rsplit_once(' ')?;
    let (w, h) = size.split_once('x')?;
    Some(ShotInfo { path: path.to_string(), width: w.parse().ok()?, height: h.parse().ok()? })
}

pub fn parse_numbers(raw: &str, count: usize) -> Vec<f32> {
    let clean = raw.trim().trim_matches(|c| c == '"' || c == '(' || c == ')' || c == '[' || c == ']');
    let mut out: Vec<f32> = clean
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<f32>().ok().filter(|v| v.is_finite()))
        .collect();
    out.resize(count, 0.0);
    out
}

pub fn fmt_num(v: f32) -> String {
    if !v.is_finite() { return "0".into(); }
    if v.abs() < 1e-5 { return "0".into(); }
    let s = format!("{v:.3}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { &s };
    if s == "-0" { "0".into() } else { s.to_string() }
}

pub fn fmt_vec(vals: &[f32]) -> String {
    vals.iter().copied().map(fmt_num).collect::<Vec<_>>().join(",")
}

pub fn is_color_field(name: &str, kind: &str) -> bool {
    matches!(kind, "vec3" | "vec4")
        && (name.contains("color") || name.contains("colour") || name.contains("tint"))
}

pub fn is_angle_rad_field(name: &str, comp: &str, kind: &str) -> bool {
    kind == "f32" && name == "angle" && matches!(comp, "camera" | "light")
}

pub fn parse_vec3(raw: &str, fallback: [f32; 3]) -> [f32; 3] {
    if raw.trim().is_empty() { return fallback; }
    let v = parse_numbers(raw, 3);
    [v[0], v[1], v[2]]
}

pub fn entity_affine(ent: &EntityData, all: &[EntityData]) -> Option<crate::model::math::Affine> {
    if !ent.components.contains_key("place") { return None; }
    let (mut aff, mut parent) = read_one_place(ent);
    for _ in 0..32 {
        let Some(pname) = parent else { break };
        let Some(p_ent) = all.iter().find(|e| e.name == pname) else { break };
        if !p_ent.components.contains_key("place") { break; }
        let (p_aff, next) = read_one_place(p_ent);
        aff = p_aff.child(aff);
        parent = next;
    }
    Some(aff)
}

fn read_one_place(e: &EntityData) -> (crate::model::math::Affine, Option<&str>) {
    let fs = e.components.get("place");
    let p = fs.and_then(|m| m.get("position")).map(|s| parse_vec3(s, [0.0, 0.0, 0.0])).unwrap_or([0.0; 3]);
    let r = fs.and_then(|m| m.get("rotation")).map(|s| parse_vec3(s, [0.0, 0.0, 0.0])).unwrap_or([0.0; 3]);
    let sc = fs.and_then(|m| m.get("scale")).map(|s| parse_vec3(s, [1.0, 1.0, 1.0])).unwrap_or([1.0; 3]);
    let aff = crate::model::math::Affine {
        position: crate::model::math::Vec3::new(p[0], p[1], p[2]),
        rotation: crate::model::math::Quat::from_euler_deg(r),
        scale: crate::model::math::Vec3::new(sc[0], sc[1], sc[2]),
    };
    (aff, e.parent())
}

pub fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p = pattern.to_ascii_lowercase();
    let t = text.to_ascii_lowercase();
    if !p.contains('*') {
        return t.contains(&p);
    }
    let (pb, tb) = (p.as_bytes(), t.as_bytes());
    let (mut i, mut j, mut star, mut from) = (0, 0, None, 0);
    while j < tb.len() {
        if i < pb.len() && pb[i] == b'*' {
            star = Some(i);
            from = j;
            i += 1;
        } else if i < pb.len() && pb[i] == tb[j] {
            i += 1;
            j += 1;
        } else if let Some(s) = star {
            from += 1;
            i = s + 1;
            j = from;
        } else {
            return false;
        }
    }
    pb[i..].iter().all(|&c| c == b'*')
}
