//! Compact material recipe DSL parser and AST evaluator (never panics, helpful errors).
use crate::mat::{apply_dirt, apply_moss, apply_rust, apply_snow, apply_wet, MatKind, MaterialParams, Sample};
use crate::noise::{clamp01, lerp, p_fbm, smoothstep};
use crate::{PaintError, Result};

/// Post-process modifier applied via `| mod [amount]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Modifier {
    Wet(f32),
    Wear(f32),
    Dirt(f32),
    Moss(f32),
    Snow(f32),
    Rust(f32),
    Tile(i32),
    Rough(f32),
    Metal(f32),
    Tint([f32; 3]),
}

/// How two recipes are blended by `mix A B by <mode>`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MixMode {
    Const(f32),
    Height,
    Noise(i32),
    Up,
}

/// Parsed recipe tree evaluating one seamless PBR texel.
#[derive(Clone, Debug)]
pub enum Recipe {
    Base { kind: MatKind, params: MaterialParams },
    Mix { a: Box<Recipe>, b: Box<Recipe>, by: MixMode, seed: u32 },
    Mod { inner: Box<Recipe>, mods: Vec<Modifier>, seed: u32 },
}

impl Recipe {
    pub fn primary_kind(&self) -> MatKind {
        match self {
            Self::Base { kind, .. } => *kind,
            Self::Mix { a, .. } => a.primary_kind(),
            Self::Mod { inner, .. } => inner.primary_kind(),
        }
    }

    /// Whether one can see through it, as through a net.
    pub fn has_holes(&self) -> bool {
        self.primary_kind().has_holes()
    }

    pub fn eval(&self, u: f32, v: f32) -> Sample {
        match self {
            Self::Base { kind, params } => {
                let sc = params.scale.max(1) as f32;
                let su = (u * sc).fract();
                let sv = (v * sc).fract();
                kind.sample(su, sv, params)
            }
            Self::Mix { a, b, by, seed } => {
                let sa = a.eval(u, v);
                let sb = b.eval(u, v);
                let t = match *by {
                    MixMode::Const(k) => clamp01(k),
                    MixMode::Height => {
                        let n = (p_fbm(u, v, 6, 6, 3, seed.wrapping_add(17)) - 0.5) * 0.25;
                        smoothstep(0.32, 0.68, (sb.height - sa.height) + 0.5 + n)
                    }
                    MixMode::Noise(sc) => {
                        smoothstep(0.35, 0.65, p_fbm(u, v, sc.max(1), sc.max(1), 4, seed.wrapping_add(29)))
                    }
                    MixMode::Up => smoothstep(0.3, 0.7, 1.0 - v),
                };
                Sample::mix(sa, sb, t)
            }
            Self::Mod { inner, mods, seed } => {
                let mut su = u;
                let mut sv = v;
                for m in mods {
                    if let Modifier::Tile(n) = *m {
                        let k = n.clamp(1, 16) as f32;
                        su = (su * k).fract();
                        sv = (sv * k).fract();
                    }
                }
                let mut s = inner.eval(su, sv);
                for (i, m) in mods.iter().enumerate() {
                    let ms = seed.wrapping_add(i as u32 * 41);
                    match *m {
                        Modifier::Wet(k) => apply_wet(&mut s, su, sv, k, ms),
                        Modifier::Wear(k) => crate::mat::apply_wear(&mut s, su, sv, k, ms),
                        Modifier::Dirt(k) => apply_dirt(&mut s, su, sv, k, ms),
                        Modifier::Moss(k) => apply_moss(&mut s, su, sv, k, ms),
                        Modifier::Snow(k) => apply_snow(&mut s, su, sv, k, ms),
                        Modifier::Rust(k) => apply_rust(&mut s, su, sv, k, ms),
                        Modifier::Rough(r) => s.rough = r.clamp(0.04, 1.0),
                        Modifier::Metal(mt) => s.metal = clamp01(mt),
                        Modifier::Tint(t) => s.albedo = [s.albedo[0] * t[0], s.albedo[1] * t[1], s.albedo[2] * t[2]],
                        Modifier::Tile(_) => {}
                    }
                }
                let _ = lerp(0.0, 0.0, 0.0);
                s
            }
        }
    }
}

/// Parse a recipe string such as:
/// - `oak planks=6 wear=0.4 | wet 0.3`
/// - `mix brick moss by height | wet 0.2`
/// - `mix (oak planks=4) (rusty iron) by noise scale=4`
pub fn parse_recipe(input: &str) -> Result<Recipe> {
    if input.len() > 4096 {
        return Err(PaintError::new("recipe is longer than 4096 bytes", "keep material recipes concise"));
    }
    // In shapes a recipe is one word, as in `stripes/tint=#c33`. That is right here, too.
    let input = input.replace('/', " ");
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(PaintError::new("recipe is empty", "try e.g. 'oak planks=6 wear=0.3 | wet 0.25'"));
    }
    let stages = split_top_level(trimmed, '|')?;
    let mut rec = parse_expr(stages[0].trim())?;
    let mut mods = Vec::new();
    for seg in &stages[1..] {
        let seg = seg.trim();
        if seg.is_empty() {
            return Err(PaintError::new("empty modifier after '|'", "use e.g. '| wet 0.3' or '| moss 0.4'"));
        }
        mods.push(parse_modifier(seg)?);
    }
    if !mods.is_empty() {
        rec = Recipe::Mod { inner: Box::new(rec), mods, seed: 13 };
    }
    Ok(rec)
}

fn split_top_level(s: &str, sep: char) -> Result<Vec<&str>> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0usize;
    for (i, ch) in s.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return Err(PaintError::new(format!("unexpected ')' at byte {i}"), "balance parentheses"));
                }
            }
            c if c == sep && depth == 0 => {
                out.push(&s[start..i]);
                start = i + ch.len_utf8();
            }
            _ => {}
        }
    }
    if depth != 0 {
        return Err(PaintError::new("unclosed '(' in recipe", "add a matching ')'"));
    }
    out.push(&s[start..]);
    Ok(out)
}

fn tokenize(s: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch.is_whitespace() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else if ch == '(' {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            let mut depth = 1i32;
            let mut grp = String::from("(");
            for c in chars.by_ref() {
                grp.push(c);
                if c == '(' { depth += 1; } else if c == ')' { depth -= 1; if depth == 0 { break; } }
            }
            if depth != 0 {
                return Err(PaintError::new("unclosed '('", "add a matching ')'"));
            }
            out.push(grp);
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    Ok(out)
}

fn parse_expr(s: &str) -> Result<Recipe> {
    let s = s.trim();
    if s.starts_with('(') && s.ends_with(')') && split_top_level(&s[1..s.len() - 1], '|').is_ok() {
        // Only strip outer parens if they wrap the whole expression.
        let mut depth = 0i32;
        let mut wraps = true;
        for (i, ch) in s.char_indices() {
            if ch == '(' { depth += 1; } else if ch == ')' { depth -= 1; }
            if depth == 0 && i + ch.len_utf8() < s.len() { wraps = false; break; }
        }
        if wraps {
            return parse_recipe(&s[1..s.len() - 1]);
        }
    }
    let toks = tokenize(s)?;
    if toks.is_empty() {
        return Err(PaintError::new("expected a material name", "available: oak, brick, granite, steel, ..."));
    }
    if toks[0].eq_ignore_ascii_case("mix") {
        return parse_mix(&toks[1..]);
    }
    parse_base(&toks)
}

fn parse_mix(toks: &[String]) -> Result<Recipe> {
    if toks.len() < 2 {
        return Err(PaintError::new(
            "mix needs two materials",
            "usage: mix <A> <B> [by height|noise [scale=N]|up|0.5]",
        ));
    }
    let (a, i1) = consume_atom(toks, 0)?;
    let (b, i2) = consume_atom(toks, i1)?;
    let mut by = MixMode::Height;
    let mut seed = 7u32;
    if i2 < toks.len() {
        let kw = toks[i2].to_ascii_lowercase();
        let rest = if kw == "by" { &toks[i2 + 1..] } else { &toks[i2..] };
        if rest.is_empty() {
            return Err(PaintError::new("expected blend mode after 'by'", "use height, noise, up, or 0..1"));
        }
        match rest[0].to_ascii_lowercase().as_str() {
            "height" | "h" => by = MixMode::Height,
            "up" | "top" | "y" => by = MixMode::Up,
            "noise" | "n" => {
                let mut sc = 4i32;
                for t in &rest[1..] {
                    if let Some((k, v)) = t.split_once('=') {
                        if k.eq_ignore_ascii_case("scale") {
                            sc = v.parse::<i32>().unwrap_or(4).clamp(1, 32);
                        } else if k.eq_ignore_ascii_case("seed") {
                            seed = v.parse::<u32>().unwrap_or(seed);
                        }
                    }
                }
                by = MixMode::Noise(sc);
            }
            num => {
                let f = num.parse::<f32>().map_err(|_| {
                    PaintError::new(
                        format!("unknown mix mode '{num}'"),
                        "use height, noise, up, or a number between 0 and 1",
                    )
                })?;
                by = MixMode::Const(clamp01(f));
            }
        }
    }
    Ok(Recipe::Mix { a: Box::new(a), b: Box::new(b), by, seed })
}

fn consume_atom(toks: &[String], idx: usize) -> Result<(Recipe, usize)> {
    if idx >= toks.len() {
        return Err(PaintError::new("missing material operand in mix", "example: mix brick moss by height"));
    }
    if toks[idx].starts_with('(') {
        return Ok((parse_expr(&toks[idx])?, idx + 1));
    }
    // Greedy two-word match first (e.g. "clay brick", "rusty iron").
    if idx + 1 < toks.len() && !toks[idx + 1].contains('=') && !toks[idx + 1].starts_with('(') {
        let two = format!("{} {}", toks[idx], toks[idx + 1]);
        if let Some(kind) = MatKind::from_name(&two) {
            return Ok((Recipe::Base { kind, params: MaterialParams::default() }, idx + 2));
        }
    }
    let kind = MatKind::from_name(&toks[idx]).ok_or_else(|| unknown_mat(&toks[idx]))?;
    Ok((Recipe::Base { kind, params: MaterialParams::default() }, idx + 1))
}

fn parse_base(toks: &[String]) -> Result<Recipe> {
    let mut name_end = 1usize;
    let mut kind = MatKind::from_name(&toks[0]);
    if toks.len() >= 2 && !toks[1].contains('=') {
        let two = format!("{} {}", toks[0], toks[1]);
        if let Some(k2) = MatKind::from_name(&two) {
            kind = Some(k2);
            name_end = 2;
        }
    }
    let kind = kind.ok_or_else(|| unknown_mat(&toks[0]))?;
    let mut p = MaterialParams::default();
    for tok in &toks[name_end..] {
        let (k, v) = tok.split_once('=').ok_or_else(|| {
            PaintError::new(
                format!("unexpected token '{tok}'"),
                "use key=value parameters like planks=6 wear=0.4 seed=3, or '|' for modifiers",
            )
        })?;
        apply_param(&mut p, k, v)?;
    }
    Ok(Recipe::Base { kind, params: p })
}

fn apply_param(p: &mut MaterialParams, k: &str, v: &str) -> Result<()> {
    let parse_f = || {
        v.parse::<f32>().map_err(|_| PaintError::new(format!("'{v}' is not a number for '{k}'"), "pass a float"))
    };
    let parse_i = || {
        v.parse::<i32>().map_err(|_| PaintError::new(format!("'{v}' is not an integer for '{k}'"), "pass an integer"))
    };
    match k.to_ascii_lowercase().as_str() {
        "seed" => p.seed = parse_i()?.max(0) as u32,
        "scale" | "tile" => p.scale = parse_i()?.clamp(1, 16),
        "planks" => p.planks = parse_i()?.clamp(1, 32),
        "rows" => p.rows = parse_i()?.clamp(1, 32),
        "cols" => p.cols = parse_i()?.clamp(1, 32),
        "wear" => p.wear = clamp01(parse_f()?),
        "chips" => p.chips = clamp01(parse_f()?),
        "rust" => p.rust = clamp01(parse_f()?),
        "rivets" => p.rivets = parse_f()?.clamp(0.0, 1.0),
        "age" => p.age = clamp01(parse_f()?),
        "rough" | "roughness" => p.rough_override = Some(clamp01(parse_f()?)),
        "metal" | "metalness" => p.metal_override = Some(clamp01(parse_f()?)),
        "strength" | "normal" => p.normal_strength = parse_f()?.clamp(0.0, 8.0),
        "tint" | "color" => p.tint = Some(parse_color(v)?),
        "tint2" | "color2" => p.tint2 = Some(parse_color(v)?),
        other => {
            return Err(PaintError::new(
                format!("unknown parameter '{other}'"),
                "valid: seed, scale, planks, rows, cols, wear, chips, rust, rivets, age, rough, metal, strength, tint, tint2",
            ));
        }
    }
    Ok(())
}

fn parse_modifier(seg: &str) -> Result<Modifier> {
    let toks: Vec<&str> = seg.split_whitespace().collect();
    if toks.is_empty() {
        return Err(PaintError::new("empty modifier", "try '| wet 0.3'"));
    }
    let name = toks[0].to_ascii_lowercase();
    let arg_f = |default: f32| -> Result<f32> {
        match toks.get(1) {
            None => Ok(default),
            Some(s) => s.parse::<f32>().map(clamp01).map_err(|_| {
                PaintError::new(format!("bad modifier amount '{s}' for '{name}'"), "use a number in 0..1")
            }),
        }
    };
    match name.as_str() {
        "wet" => Ok(Modifier::Wet(arg_f(0.5)?)),
        "wear" => Ok(Modifier::Wear(arg_f(0.4)?)),
        "dirt" => Ok(Modifier::Dirt(arg_f(0.4)?)),
        "moss" => Ok(Modifier::Moss(arg_f(0.4)?)),
        "snow" => Ok(Modifier::Snow(arg_f(0.5)?)),
        "rust" => Ok(Modifier::Rust(arg_f(0.45)?)),
        "rough" | "roughness" => Ok(Modifier::Rough(arg_f(0.5)?)),
        "metal" | "metalness" => Ok(Modifier::Metal(arg_f(1.0)?)),
        "tile" | "scale" => {
            let n = toks.get(1).and_then(|s| s.parse::<i32>().ok()).unwrap_or(2).clamp(1, 16);
            Ok(Modifier::Tile(n))
        }
        "tint" | "color" => {
            let c = toks.get(1).ok_or_else(|| PaintError::new("tint needs a color", "e.g. '| tint #c8a070'"))?;
            Ok(Modifier::Tint(parse_color(c)?))
        }
        other => Err(PaintError::new(
            format!("unknown modifier '{other}'"),
            "valid: wet, wear, dirt, moss, snow, rust, rough, metal, tile, tint",
        )),
    }
}

fn parse_color(v: &str) -> Result<[f32; 3]> {
    if let Some(hex) = v.strip_prefix('#') {
        let long: String = if hex.len() == 3 { hex.chars().flat_map(|c| [c, c]).collect() } else { hex.into() };
        let hex = long.as_str();
        if hex.len() == 6 && hex.is_ascii() {
            let r = u8::from_str_radix(&hex[0..2], 16).map_err(|_| PaintError::new("bad hex color", "use #rrggbb"))?;
            let g = u8::from_str_radix(&hex[2..4], 16).map_err(|_| PaintError::new("bad hex color", "use #rrggbb"))?;
            let b = u8::from_str_radix(&hex[4..6], 16).map_err(|_| PaintError::new("bad hex color", "use #rrggbb"))?;
            let to_lin = |x: u8| {
                let s = x as f32 / 255.0;
                if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
            };
            return Ok([to_lin(r), to_lin(g), to_lin(b)]);
        }
    }
    let parts: Vec<&str> = v.split(',').collect();
    if parts.len() == 3 {
        let mut out = [1.0f32; 3];
        for i in 0..3 {
            out[i] = parts[i].parse::<f32>().map_err(|_| PaintError::new("bad rgb color", "use r,g,b or #rrggbb"))?.clamp(0.0, 4.0);
        }
        return Ok(out);
    }
    Err(PaintError::new(format!("invalid color '{v}'"), "use #rrggbb or r,g,b"))
}

fn unknown_mat(name: &str) -> PaintError {
    PaintError::new(
        format!("unknown material '{name}'"),
        "examples: oak, pine, planks, parquet, granite, marble, clay brick, brushed steel, rusty iron, copper, gold, leather, linen, lava",
    )
}
