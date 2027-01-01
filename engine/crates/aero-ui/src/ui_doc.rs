//! Compact declarative `ui` text format parser for screens, layouts, widgets, and data bindings.
use crate::layout::{Anchor, Edges};
use crate::theme::{srgb, Color, Focus};

/// Parsed `ui` file holding one or more named screens.
#[derive(Clone, Debug, Default)]
pub struct UiDoc {
    pub screens: Vec<UiScreenDoc>,
}

/// One screen block (`screen main_menu fade=0.25 slide=20 bg=#0b1020`).
#[derive(Clone, Debug)]
pub struct UiScreenDoc {
    pub name: String,
    pub fade: f32,
    pub slide: f32,
    pub bg: Option<Color>,
    pub theme: String,
    /// Time stands still while it is shown.
    pub pauses: bool,
    /// Keys and buttons of a pad, and what they do.
    pub keys: Vec<(String, String)>,
    pub children: Vec<UiNodeDoc>,
}

/// Parsed widget element with optional live binding (`entity.component.field`).
#[derive(Clone, Debug)]
pub struct UiNodeDoc {
    pub kind: UiNodeKind,
    pub line: usize,
    pub props: UiProps,
    pub children: Vec<UiNodeDoc>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiNodeKind {
    Column,
    Row,
    Stack,
    Panel,
    Text,
    Bar,
    Button,
    Toggle,
    Slider,
    Image,
    List,
}

/// Parsed properties on any `ui` node.
#[derive(Clone, Debug, Default)]
pub struct UiProps {
    pub label: String,
    pub id: String,
    pub does: String,
    /// Presses it from the keyboard or pad.
    pub key: String,
    /// It is only there while this isn't 0.
    pub only_if: String,
    /// Shows seconds as minutes and hours.
    pub is_time: bool,
    /// `as=whole` leaves out the digits behind the point.
    pub is_whole: bool,
    pub bind: String,
    pub value: String,
    pub max: String,
    pub prefix: String,
    pub suffix: String,
    pub items: Vec<String>,
    pub image: String,
    pub icon: String,
    pub variant: String,
    pub nine_slice: Option<[f32; 4]>,
    pub disabled: bool,
    pub width: Option<UiSize>,
    pub height: Option<UiSize>,
    pub gap: f32,
    pub pad: Option<Edges>,
    /// 0 is square. Without it each kind has its usual corners.
    pub radius: Option<f32>,
    pub size: f32,
    /// How it looks while it is chosen, in place of a ring around it.
    pub focus: Focus,
    pub border_w: f32,
    pub bg: Option<Color>,
    pub color: Option<Color>,
    pub border: Option<Color>,
    pub accent: Option<Color>,
    pub anchor: Option<Anchor>,
    pub align_center: bool,
    pub align_end: bool,
    pub bold: bool,
    pub min: f32,
    pub max_num: f32,
    pub row_h: f32,
    pub blur: f32,
    pub rtl: bool,
    pub checked: bool,
    pub slider_val: f32,
    pub image_id: u32,
    pub selected: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum UiSize {
    Auto,
    Px(f32),
    Pct(f32),
    Grow(f32),
}

/// User-facing parse error with 1-based line number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiParseError {
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for UiParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ui line {}: {}", self.line, self.message)
    }
}

/// Menus of real games with two languages and pictures of every key have needed more than a quarter of this.
const MOST_TEXT: usize = 1024 * 1024;

/// Parse a `ui` text file into a `UiDoc` (never panics; reports clear errors with line numbers).
pub fn parse_ui(src: &str) -> Result<UiDoc, UiParseError> {
    if src.len() > MOST_TEXT {
        let message = format!("a ui file may have {} KB, and this one has {} KB", MOST_TEXT / 1024, src.len() / 1024);
        return Err(UiParseError { line: 1, message });
    }
    let mut screens: Vec<UiScreenDoc> = Vec::new();
    // Stack of (indent_level, index path from current screen's children).
    let mut stack: Vec<(usize, usize)> = Vec::new();

    for (idx, raw) in src.lines().enumerate() {
        let line_no = idx + 1;
        let expanded = raw.replace('\t', "    ");
        let trimmed = strip_comment(&expanded).trim();
        if trimmed.is_empty() || trimmed == "}" {
            continue;
        }
        let trimmed = trimmed.trim_end_matches('{').trim();
        if trimmed.is_empty() {
            continue;
        }
        let indent = expanded.len() - expanded.trim_start().len();
        let tokens = tokenize(trimmed, line_no)?;
        if tokens.is_empty() {
            continue;
        }
        let kw = tokens[0].as_str();
        if kw == "screen" {
            let name = tokens.get(1).cloned().ok_or_else(|| UiParseError {
                line: line_no,
                message: "screen needs a name (e.g. `screen main_menu`)".into(),
            })?;
            let props = parse_props(&tokens[2..], line_no)?;
            screens.push(UiScreenDoc {
                name,
                fade: 0.22,
                slide: 0.0,
                bg: props.bg,
                theme: if props.id.is_empty() { "dark".into() } else { props.id },
                pauses: false,
                keys: Vec::new(),
                children: Vec::new(),
            });
            // Override fade/slide/theme directly from kv pairs on screen line.
            if let Some(sc) = screens.last_mut() {
                for t in &tokens[2..] {
                    if let Some((k, v)) = t.split_once('=') {
                        match k {
                            "fade" => sc.fade = v.parse::<f32>().unwrap_or(0.22).clamp(0.0, 2.0),
                            "slide" => sc.slide = v.parse::<f32>().unwrap_or(0.0).clamp(-400.0, 400.0),
                            "theme" => sc.theme = v.to_string(),
                            "pause" => sc.pauses = v == "true" || v == "1",
                            "bg" => sc.bg = Some(parse_color(v, line_no)?),
                            _ => {}
                        }
                    }
                }
            }
            stack.clear();
            continue;
        }

        let kind = match kw {
            "column" | "col" => UiNodeKind::Column,
            "row" => UiNodeKind::Row,
            "stack" => UiNodeKind::Stack,
            "panel" | "card" => UiNodeKind::Panel,
            "text" | "label" => UiNodeKind::Text,
            "bar" | "progress" => UiNodeKind::Bar,
            "button" | "btn" => UiNodeKind::Button,
            "toggle" => UiNodeKind::Toggle,
            "slider" => UiNodeKind::Slider,
            "image" | "img" => UiNodeKind::Image,
            "list" => UiNodeKind::List,
            // Below, when there is a screen for sure.
            "key" => UiNodeKind::Text,
            other => {
                return Err(UiParseError {
                    line: line_no,
                    message: format!("unknown element '{other}' (expected screen, column, row, stack, panel, text, bar, button, toggle, slider, image, list, key)"),
                });
            }
        };

        // Ensure implicit root screen if author omitted `screen`.
        if screens.is_empty() {
            screens.push(UiScreenDoc {
                name: "main".into(),
                fade: 0.2,
                slide: 0.0,
                bg: None,
                theme: "dark".into(),
                pauses: false,
                keys: Vec::new(),
                children: Vec::new(),
            });
        }
        let props = parse_props(&tokens[1..], line_no)?;
        if let Some(screen) = screens.last_mut() {
            let does = if props.does.is_empty() { props.label.clone() } else { props.does.clone() };
            if kw == "key" {
                if props.label.is_empty() || props.does.is_empty() {
                    return Err(UiParseError { line: line_no, message: "write: key escape does=\"go menu\"".into() });
                }
                screen.keys.push((props.label.to_ascii_lowercase(), does));
                continue;
            }
            if !props.key.is_empty() {
                screen.keys.push((props.key.to_ascii_lowercase(), does));
            }
        }
        let node = UiNodeDoc { kind: kind.clone(), line: line_no, props, children: Vec::new() };

        while let Some(&(top_indent, _)) = stack.last() {
            if indent <= top_indent {
                stack.pop();
            } else {
                break;
            }
        }
        let screen = screens.last_mut().unwrap();
        let mut target = &mut screen.children;
        for &(_, child_idx) in &stack {
            target = &mut target[child_idx].children;
        }
        let my_idx = target.len();
        target.push(node);
        if matches!(kind, UiNodeKind::Column | UiNodeKind::Row | UiNodeKind::Stack | UiNodeKind::Panel) {
            stack.push((indent, my_idx));
        }
    }
    Ok(UiDoc { screens })
}

fn strip_comment(line: &str) -> &str {
    let mut in_quote = false;
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' && (i == 0 || bytes[i - 1] != b'\\') {
            in_quote = !in_quote;
        } else if !in_quote && bytes[i] == b'#' {
            // Do not treat hex color `#rrggbb` as a comment.
            let prev_ok = i == 0 || bytes[i - 1].is_ascii_whitespace();
            if prev_ok && bytes.get(i + 1).is_some_and(|b| *b == b' ' || *b == b'\t') {
                return &line[..i];
            }
            if prev_ok && i + 1 == bytes.len() {
                return &line[..i];
            }
        } else if !in_quote && bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'/') {
            return &line[..i];
        }
        i += 1;
    }
    line
}

fn tokenize(s: &str, line: usize) -> Result<Vec<String>, UiParseError> {
    let mut out = Vec::new();
    let mut chars = s.chars().peekable();
    while let Some(&ch) = chars.peek() {
        if ch.is_whitespace() {
            chars.next();
            continue;
        }
        let mut tok = String::new();
        while let Some(&c) = chars.peek() {
            if c.is_whitespace() {
                break;
            }
            if c == '"' {
                chars.next();
                let mut closed = false;
                while let Some(qc) = chars.next() {
                    if qc == '\\' {
                        if let Some(esc) = chars.next() {
                            match esc {
                                'n' => tok.push('\n'),
                                '"' => tok.push('"'),
                                '\\' => tok.push('\\'),
                                other => tok.push(other),
                            }
                        }
                    } else if qc == '"' {
                        closed = true;
                        break;
                    } else {
                        tok.push(qc);
                    }
                }
                if !closed {
                    return Err(UiParseError { line, message: "unterminated quote string".into() });
                }
            } else {
                tok.push(c);
                chars.next();
            }
        }
        out.push(tok);
    }
    Ok(out)
}

fn parse_props(tokens: &[String], line: usize) -> Result<UiProps, UiParseError> {
    let mut p = UiProps {
        gap: 8.0,
        size: 16.0,
        min: 0.0,
        max_num: 100.0,
        row_h: 34.0,
        slider_val: 0.5,
        ..UiProps::default()
    };
    for tok in tokens {
        let Some((k, v)) = tok.split_once('=') else {
            if p.label.is_empty() {
                p.label = tok.clone();
                if p.image.is_empty() {
                    p.image = tok.clone();
                }
            }
            continue;
        };
        match k {
            "id" => p.id = v.into(),
            "text" | "label" => p.label = v.into(),
            "does" | "event" => p.does = v.into(),
            "key" => p.key = v.into(),
            "if" => p.only_if = v.into(),
            "as" => (p.is_time, p.is_whole) = (v == "time", v == "whole"),
            "bind" => p.bind = v.into(),
            "value" | "val" => {
                p.value = v.into();
                if let Ok(fv) = v.parse::<f32>() {
                    p.slider_val = fv;
                }
            }
            "max" => {
                p.max = v.into();
                if let Ok(fv) = v.parse::<f32>() {
                    p.max_num = fv;
                }
            }
            "min" => p.min = parse_f32(v, k, line)?,
            "prefix" => p.prefix = v.into(),
            "suffix" => p.suffix = v.into(),
            "src" | "image" => p.image = v.into(),
            "icon" => p.icon = v.into(),
            "variant" => p.variant = v.into(),
            "disabled" => p.disabled = v == "true" || v == "1",
            "nine_slice" | "slice" => {
                let e = parse_edges(v, line)?;
                p.nine_slice = Some([e.left, e.right, e.top, e.bottom]);
            }
            "items" => p.items = v.split('|').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
            "w" | "width" => p.width = Some(parse_size(v, line)?),
            "h" | "height" => p.height = Some(parse_size(v, line)?),
            "gap" => p.gap = parse_f32(v, k, line)?.max(0.0),
            "pad" | "padding" => p.pad = Some(parse_edges(v, line)?),
            "radius" | "r" => p.radius = Some(parse_f32(v, k, line)?.max(0.0)),
            "focus_bg" => p.focus.fill = Some(parse_color(v, line)?),
            "focus_color" => p.focus.text = Some(parse_color(v, line)?),
            "focus_border" => p.focus.border = Some(parse_color(v, line)?),
            "focus_size" => p.focus.size = Some(parse_f32(v, k, line)?.clamp(6.0, 160.0)),
            "size" => p.size = parse_f32(v, k, line)?.clamp(6.0, 160.0),
            "bw" | "border_w" => p.border_w = parse_f32(v, k, line)?.max(0.0),
            "bg" => p.bg = Some(parse_color(v, line)?),
            "color" | "fg" => p.color = Some(parse_color(v, line)?),
            "border" => p.border = Some(parse_color(v, line)?),
            "accent" => p.accent = Some(parse_color(v, line)?),
            "anchor" => p.anchor = Some(parse_anchor(v, line)?),
            "align" => {
                p.align_center = v == "center";
                p.align_end = v == "end" || v == "right";
            }
            "bold" => p.bold = v == "true" || v == "1",
            "checked" | "on" => p.checked = v == "true" || v == "1",
            "row_h" => p.row_h = parse_f32(v, k, line)?.max(14.0),
            "blur" => p.blur = parse_f32(v, k, line)?.clamp(0.0, 64.0),
            "rtl" => p.rtl = v == "true" || v == "1",
            "image_id" => p.image_id = v.parse::<u32>().unwrap_or(0),
            "selected" => p.selected = v.parse::<usize>().ok(),
            "fade" | "slide" | "theme" | "pause" => {}
            other => {
                return Err(UiParseError { line, message: format!("unknown property '{other}'") });
            }
        }
    }
    Ok(p)
}

fn parse_f32(v: &str, name: &str, line: usize) -> Result<f32, UiParseError> {
    v.parse::<f32>().map_err(|_| UiParseError { line, message: format!("bad number '{v}' for '{name}'") })
}

fn parse_size(v: &str, line: usize) -> Result<UiSize, UiParseError> {
    if v == "auto" {
        return Ok(UiSize::Auto);
    }
    if let Some(p) = v.strip_suffix('%') {
        let n = parse_f32(p, "size%", line)?;
        return Ok(UiSize::Pct((n * 0.01).clamp(0.0, 4.0)));
    }
    if let Some(g) = v.strip_suffix("fr") {
        let n = if g.is_empty() { 1.0 } else { parse_f32(g, "grow", line)? };
        return Ok(UiSize::Grow(n.max(0.01)));
    }
    if v == "grow" {
        return Ok(UiSize::Grow(1.0));
    }
    let px = v.strip_suffix("px").unwrap_or(v);
    Ok(UiSize::Px(parse_f32(px, "size", line)?.max(0.0)))
}

fn parse_edges(v: &str, line: usize) -> Result<Edges, UiParseError> {
    let parts: Vec<&str> = v.split(',').collect();
    match parts.len() {
        1 => Ok(Edges::all(parse_f32(parts[0], "pad", line)?.max(0.0))),
        2 => Ok(Edges::xy(parse_f32(parts[0], "pad", line)?.max(0.0), parse_f32(parts[1], "pad", line)?.max(0.0))),
        4 => Ok(Edges {
            top: parse_f32(parts[0], "pad", line)?.max(0.0),
            right: parse_f32(parts[1], "pad", line)?.max(0.0),
            bottom: parse_f32(parts[2], "pad", line)?.max(0.0),
            left: parse_f32(parts[3], "pad", line)?.max(0.0),
        }),
        _ => Err(UiParseError { line, message: "pad expects 1, 2 (x,y), or 4 (t,r,b,l) numbers".into() }),
    }
}

fn parse_anchor(v: &str, line: usize) -> Result<Anchor, UiParseError> {
    Ok(match v.to_ascii_lowercase().replace('-', "_").as_str() {
        "top_left" | "tl" => Anchor::TopLeft,
        "top_center" | "top" | "tc" => Anchor::TopCenter,
        "top_right" | "tr" => Anchor::TopRight,
        "mid_left" | "left" | "ml" => Anchor::MidLeft,
        "center" | "c" => Anchor::Center,
        "mid_right" | "right" | "mr" => Anchor::MidRight,
        "bottom_left" | "bl" => Anchor::BottomLeft,
        "bottom_center" | "bottom" | "bc" => Anchor::BottomCenter,
        "bottom_right" | "br" => Anchor::BottomRight,
        "stretch" | "fill" => Anchor::Stretch,
        _ => return Err(UiParseError { line, message: format!("unknown anchor '{v}': top_left top top_right left center right bottom_left bottom bottom_right stretch") }),
    })
}

pub fn parse_color(v: &str, line: usize) -> Result<Color, UiParseError> {
    let hex = v.strip_prefix('#').ok_or_else(|| {
        UiParseError { line, message: format!("bad color '{v}' (use #rrggbb or #rrggbbaa)") }
    })?;
    let b = |i: usize| -> Result<u8, UiParseError> {
        u8::from_str_radix(&hex[i..i + 2], 16)
            .map_err(|_| UiParseError { line, message: format!("invalid hex color '{v}'") })
    };
    match hex.len() {
        6 => Ok(srgb(b(0)?, b(2)?, b(4)?, 255)),
        8 => Ok(srgb(b(0)?, b(2)?, b(4)?, b(6)?)),
        _ => Err(UiParseError { line, message: format!("color '{v}' must be #rrggbb or #rrggbbaa") }),
    }
}
