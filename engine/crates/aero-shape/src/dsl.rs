//! Full pipe-delimited shape DSL with transforms, mirror, repeat, lathe/sweep/pipe,
//! named parts/materials, exact error positions, and global text cache (`shape("...")`).
use crate::boolean::{boolean_op, BoolOp};
use crate::dsl_ext::{
    mirror_mesh, prism, repeat_grid, repeat_line, repeat_ring, tokenize, wedge, NamedShape,
    ShapeError, ShapePart, Tok,
};
use crate::look::{is_picture, look, CHANGES};
use crate::mesh::ShapeMesh;
use crate::plants_words::{plant, Wish, PLANTS};
use crate::primitives::{
    beveled_box, capsule, cone, cylinder, extrude_polygon, icosphere, sweep_profile, torus, tube_along_spline,
};
use crate::primitives_ext::{arch, ladder, lathe, rounded_panel, stairs};
use crate::spline::{Spline, SplineKind};
use crate::subdiv::loop_subdivide;
use crate::triangulate::polygon_area2d;
use aero_math::{Affine, Quat, Vec2, Vec3, PI};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

const MAX_CACHE_ENTRIES: usize = 512;
static SHAPE_CACHE: Mutex<Option<BTreeMap<String, Arc<NamedShape>>>> = Mutex::new(None);

/// Evaluates and caches a shape DSL expression with named parts and materials. Never panics.
pub fn shape(expr: &str) -> Result<Arc<NamedShape>, ShapeError> {
    if let Ok(guard) = SHAPE_CACHE.lock() {
        if let Some(map) = guard.as_ref() {
            if let Some(cached) = map.get(expr) {
                return Ok(Arc::clone(cached));
            }
        }
    }
    let built = Arc::new(eval_named(expr)?);
    if let Ok(mut guard) = SHAPE_CACHE.lock() {
        let map = guard.get_or_insert_with(BTreeMap::new);
        if map.len() >= MAX_CACHE_ENTRIES { map.clear(); }
        map.insert(expr.to_string(), Arc::clone(&built));
    }
    Ok(built)
}

/// Clears the global [`shape`] expression cache.
pub fn clear_shape_cache() {
    if let Ok(mut guard) = SHAPE_CACHE.lock() {
        if let Some(map) = guard.as_mut() { map.clear(); }
    }
}

/// Backwards-compatible DSL entry point returning the combined `ShapeMesh`.
pub fn eval_dsl(input: &str) -> Result<ShapeMesh, String> {
    shape(input).map(|n| n.mesh.clone()).map_err(|e| e.to_string())
}

/// Evaluates a DSL expression into a [`NamedShape`] without touching the global cache.
pub fn eval_named(src: &str) -> Result<NamedShape, ShapeError> {
    let toks = tokenize(src);
    if toks.is_empty() {
        return Err(ShapeError::at(src, 0, "empty shape expression"));
    }
    let mut stages: Vec<&[Tok<'_>]> = Vec::new();
    let mut start = 0usize;
    for (idx, tok) in toks.iter().enumerate() {
        if tok.text == "|" {
            if idx == start {
                return Err(ShapeError::at(src, tok.offset, "empty stage before '|'"));
            }
            stages.push(&toks[start..idx]);
            start = idx + 1;
        }
    }
    if start >= toks.len() {
        let off = toks.last().map_or(0, |t| t.offset);
        return Err(ShapeError::at(src, off, "trailing '|' with no stage"));
    }
    stages.push(&toks[start..]);

    let mut parts = parse_stage(src, stages[0])?;
    for stage in &stages[1..] {
        let op_tok = stage[0];
        // `| box ..` without a word for how simply stands there, too.
        if STARTS.contains(&op_tok.text.to_ascii_lowercase().as_str()) {
            parts.extend(parse_stage(src, stage)?);
            continue;
        }
        if stage.len() < 2 {
            return Err(ShapeError::at(src, op_tok.offset, "missing shape after operator"));
        }
        let more = parse_stage(src, &stage[1..])?;
        // Each part is cut by itself, so that it keeps its name and material.
        let cut = |parts: &mut Vec<Part>, op: BoolOp| {
            let mut tool = ShapeMesh::new();
            more.iter().for_each(|(mesh, ..)| tool.merge(mesh));
            for (mesh, ..) in parts.iter_mut() {
                if op == BoolOp::Intersection || touches(mesh, &tool) { *mesh = boolean_op(mesh, &tool, op); }
            }
            parts.retain(|(mesh, ..)| !mesh.is_empty());
        };
        match op_tok.text.to_ascii_lowercase().as_str() {
            "join" | "merge" => parts.extend(more),
            "union" | "plus" | "add" => {
                // What is of the same material becomes one body. What isn't can only stand inside each other.
                for (rhs, name, material) in more {
                    match parts.iter_mut().find(|(mesh, _, m)| *m == material && touches(mesh, &rhs)) {
                        Some((mesh, n, _)) => (*mesh, *n) = (boolean_op(mesh, &rhs, BoolOp::Union), name),
                        None => parts.push((rhs, name, material)),
                    }
                }
            }
            "minus" | "sub" | "subtract" | "cut" => cut(&mut parts, BoolOp::Difference),
            "intersect" | "and" => cut(&mut parts, BoolOp::Intersection),
            other => {
                return Err(ShapeError::at(
                    src, op_tok.offset, format!("no '{other}' here. A stage after the first starts with join, union, minus or intersect"),
                ));
            }
        }
        if parts.is_empty() {
            return Err(ShapeError::at(src, op_tok.offset, "nothing is left after this"));
        }
    }
    let mut out = NamedShape::default();
    for (mesh, name, material) in parts {
        let (tri_start, tri_count) = (out.mesh.tri_count(), mesh.tri_count());
        out.mesh.merge(&mesh);
        out.parts.push(ShapePart { name, material, tri_start, tri_count });
    }
    Ok(out)
}

/// A mesh, its name and its material.
type Part = (ShapeMesh, String, String);

fn touches(a: &ShapeMesh, b: &ShapeMesh) -> bool {
    let ends = |m: &ShapeMesh| m.positions.iter().fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(l, h), p| (l.min(*p), h.max(*p)));
    let ((al, ah), (bl, bh)) = (ends(a), ends(b));
    al.x <= bh.x && al.y <= bh.y && al.z <= bh.z && bl.x <= ah.x && bl.y <= ah.y && bl.z <= ah.z
}

/// Whether a text is a shape and not the name of one: several words, and the first is something to start from.
pub fn is_shape(text: &str) -> bool {
    let toks = tokenize(text);
    toks.len() > 1 && STARTS.contains(&toks[0].text.to_ascii_lowercase().as_str())
}

const STARTS: [&str; 20] = [
    "box", "sphere", "cylinder", "cyl", "cone", "capsule", "torus", "stairs", "arch", "panel", "wedge", "prism",
    "pipe", "tube", "lathe", "sweep", "ladder", "ready", "plant", "plate",
];

/// No repeat makes more copies than this.
const MOST_COPIES: f32 = 4096.0;

fn copies(src: &str, toks: &[Tok<'_>], i: &mut usize, label: &str) -> Result<usize, ShapeError> {
    let off = toks.get(*i).map_or(src.len(), |t| t.offset);
    let n = pos_num(src, toks, i, label)?;
    if n > MOST_COPIES || n < 1.0 {
        return Err(ShapeError::at(src, off, format!("{label} is from 1 to {MOST_COPIES}")));
    }
    Ok(n as usize)
}

fn num(src: &str, toks: &[Tok<'_>], i: &mut usize, label: &str) -> Result<f32, ShapeError> {
    let tok = toks.get(*i).ok_or_else(|| {
        let off = toks.last().map_or(0, |t| t.offset + t.text.len());
        ShapeError::at(src, off, format!("missing {label}"))
    })?;
    *i += 1;
    let v: f32 = tok.text.parse().map_err(|_| {
        ShapeError::at(src, tok.offset, format!("invalid number '{}' for {label}", tok.text))
    })?;
    if !v.is_finite() {
        return Err(ShapeError::at(src, tok.offset, format!("non-finite number for {label}")));
    }
    Ok(v)
}

fn pos_num(src: &str, toks: &[Tok<'_>], i: &mut usize, label: &str) -> Result<f32, ShapeError> {
    let off = toks.get(*i).map_or(src.len(), |t| t.offset);
    let v = num(src, toks, i, label)?;
    if v <= 0.0 {
        return Err(ShapeError::at(src, off, format!("{label} must be > 0, got {v}")));
    }
    Ok(v)
}

fn is_keyword(t: &str) -> bool {
    matches!(
        t.to_ascii_lowercase().as_str(),
        "bevel" | "segs" | "subdiv" | "at" | "rot" | "scale" | "mirror"
            | "repeat" | "part" | "mat" | "closed" | "open"
    )
}

fn parse_stage(src: &str, toks: &[Tok<'_>]) -> Result<Vec<Part>, ShapeError> {
    let kind_tok = toks[0];
    let kind = kind_tok.text.to_ascii_lowercase();
    let mut i = 1usize;
    let mut parts: Vec<Part> = Vec::new();
    let mesh = match kind.as_str() {
        "box" => {
            let sx = pos_num(src, toks, &mut i, "box width")?;
            let sy = pos_num(src, toks, &mut i, "box height")?;
            let sz = pos_num(src, toks, &mut i, "box depth")?;
            let (mut bev, mut segs) = (0.0f32, 3usize);
            while i < toks.len() {
                match toks[i].text.to_ascii_lowercase().as_str() {
                    "bevel" => { i += 1; bev = num(src, toks, &mut i, "bevel")?.max(0.0); }
                    "segs" => { i += 1; segs = num(src, toks, &mut i, "segs")?.clamp(1.0, 12.0) as usize; }
                    _ => break,
                }
            }
            beveled_box(Vec3::new(sx * 0.5, sy * 0.5, sz * 0.5), bev, segs)
        }
        "sphere" => {
            let r = pos_num(src, toks, &mut i, "sphere radius")?;
            let mut sub = 2usize;
            if toks.get(i).is_some_and(|t| t.text.eq_ignore_ascii_case("subdiv")) {
                i += 1; sub = num(src, toks, &mut i, "subdiv")?.clamp(0.0, 4.0) as usize;
            }
            icosphere(r, sub)
        }
        "cylinder" | "cyl" => {
            let r = pos_num(src, toks, &mut i, "cylinder radius")?;
            let h = pos_num(src, toks, &mut i, "cylinder height")?;
            let mut segs = 20usize;
            if toks.get(i).is_some_and(|t| t.text.eq_ignore_ascii_case("segs")) {
                i += 1; segs = num(src, toks, &mut i, "segs")?.clamp(3.0, 64.0) as usize;
            }
            cylinder(r, h, segs)
        }
        "cone" => {
            let r = pos_num(src, toks, &mut i, "cone radius")?;
            let h = pos_num(src, toks, &mut i, "cone height")?;
            let mut segs = 20usize;
            if toks.get(i).is_some_and(|t| t.text.eq_ignore_ascii_case("segs")) {
                i += 1; segs = num(src, toks, &mut i, "segs")?.clamp(3.0, 64.0) as usize;
            }
            cone(r, h, segs)
        }
        "capsule" => {
            let r = pos_num(src, toks, &mut i, "capsule radius")?;
            let h = num(src, toks, &mut i, "capsule height")?.max(0.0);
            capsule(r, h, 16, 6)
        }
        "torus" => {
            let maj = pos_num(src, toks, &mut i, "torus major radius")?;
            let min = pos_num(src, toks, &mut i, "torus minor radius")?;
            torus(maj, min, 24, 12)
        }
        "stairs" => {
            let w = pos_num(src, toks, &mut i, "stairs width")?;
            let h = pos_num(src, toks, &mut i, "stairs height")?;
            let d = pos_num(src, toks, &mut i, "stairs depth")?;
            let st = pos_num(src, toks, &mut i, "stairs steps")?.clamp(1.0, 64.0) as usize;
            stairs(w, h, d, st)
        }
        "ladder" => {
            let w = pos_num(src, toks, &mut i, "ladder width")?;
            let h = pos_num(src, toks, &mut i, "ladder height")?;
            let is_number = toks.get(i).is_some_and(|t| t.text.starts_with(|c: char| c.is_ascii_digit() || c == '.'));
            let gap = if is_number { pos_num(src, toks, &mut i, "ladder gap between rungs")? } else { 0.3 };
            ladder(w, h, gap)
        }
        "arch" => {
            let w = pos_num(src, toks, &mut i, "arch width")?;
            let h = pos_num(src, toks, &mut i, "arch height")?;
            let d = pos_num(src, toks, &mut i, "arch depth")?;
            let th = pos_num(src, toks, &mut i, "arch thickness")?;
            arch(w, h, d, th, 16)
        }
        "panel" => {
            let w = pos_num(src, toks, &mut i, "panel width")?;
            let h = pos_num(src, toks, &mut i, "panel height")?;
            let th = pos_num(src, toks, &mut i, "panel thickness")?;
            let cr = num(src, toks, &mut i, "panel corner radius")?.max(0.0);
            rounded_panel(w, h, th, cr, 4)
        }
        "wedge" => {
            let w = pos_num(src, toks, &mut i, "wedge width")?;
            let h = pos_num(src, toks, &mut i, "wedge height")?;
            let d = pos_num(src, toks, &mut i, "wedge depth")?;
            wedge(w, h, d)
        }
        "prism" => {
            let r = pos_num(src, toks, &mut i, "prism radius")?;
            let h = pos_num(src, toks, &mut i, "prism height")?;
            let sides = pos_num(src, toks, &mut i, "prism sides")?.clamp(3.0, 64.0) as usize;
            prism(r, h, sides)
        }
        "pipe" | "tube" => parse_pipe(src, toks, &mut i)?,
        "lathe" => parse_lathe(src, toks, &mut i)?,
        "sweep" => parse_sweep(src, toks, &mut i)?,
        "plate" => parse_plate(src, toks, &mut i)?,
        "plant" => {
            let name = toks.get(i).ok_or_else(|| ShapeError::at(src, kind_tok.offset, "missing the kind of plant"))?;
            i += 1;
            let all = || PLANTS.iter().map(|p| p.0).collect::<Vec<_>>().join(" ");
            let known = PLANTS.iter().find(|p| p.0 == name.text);
            let (_, height, _) = known.ok_or_else(|| ShapeError::at(src, name.offset, format!("no plant '{}', only: {}", name.text, all())))?;
            let mut wish = Wish { height: *height, spread: 1.0, lean: 0.0, moss: None, seed: 1 };
            while let Some(word) = toks.get(i) {
                i += 1;
                match word.text {
                    "height" => wish.height = pos_num(src, toks, &mut i, "height")?.clamp(0.05, 80.0),
                    "spread" => wish.spread = pos_num(src, toks, &mut i, "spread")?.clamp(0.1, 5.0),
                    "lean" => wish.lean = num(src, toks, &mut i, "lean")?.clamp(-1.0, 1.0),
                    "moss" => wish.moss = Some(num(src, toks, &mut i, "moss")?.clamp(0.0, 3.0)),
                    "seed" => wish.seed = num(src, toks, &mut i, "seed")?.max(0.0) as u32,
                    _ => {
                        i -= 1;
                        break;
                    }
                }
            }
            let made = plant(name.text, &wish).unwrap_or_default();
            for part in &made.parts {
                let mut mesh = ShapeMesh::new();
                mesh.add_triangles(&made.mesh, part.tri_start..part.tri_start + part.tri_count);
                parts.push((mesh, part.name.clone(), part.material.clone()));
            }
            ShapeMesh::new()
        }
        "ready" => {
            let name = toks.get(i).ok_or_else(|| ShapeError::at(src, kind_tok.offset, "missing the name of a ready-made thing"))?;
            i += 1;
            let made = crate::ready_made(name.text).ok_or_else(|| {
                let all: Vec<&str> = crate::names().collect();
                ShapeError::at(src, name.offset, format!("nothing ready-made is called '{}', only: {}", name.text, all.join(" ")))
            })?;
            for part in &made.parts {
                let mut mesh = ShapeMesh::new();
                mesh.add_triangles(&made.mesh, part.tri_start..part.tri_start + part.tri_count);
                parts.push((mesh, part.name.clone(), part.material.clone()));
            }
            ShapeMesh::new()
        }
        other => {
            return Err(ShapeError::at(src, kind_tok.offset, format!("unknown primitive '{other}'. It is one of: {}", STARTS.join(" "))));
        }
    };

    if parts.is_empty() { parts.push((mesh, kind, "default".into())); }
    while i < toks.len() {
        let mtok = toks[i];
        i += 1;
        match mtok.text.to_ascii_lowercase().as_str() {
            "at" => {
                let p = Vec3::new(
                    num(src, toks, &mut i, "x")?,
                    num(src, toks, &mut i, "y")?,
                    num(src, toks, &mut i, "z")?,
                );
                each(&mut parts, |mesh| mesh.transform(&Affine::at(p)));
            }
            "rot" => {
                let deg = PI / 180.0;
                let rx = num(src, toks, &mut i, "rx")? * deg;
                let ry = num(src, toks, &mut i, "ry")? * deg;
                let rz = num(src, toks, &mut i, "rz")? * deg;
                let turn = Affine { position: Vec3::ZERO, rotation: Quat::from_euler(ry, rx, rz), scale: Vec3::ONE };
                each(&mut parts, |mesh| mesh.transform(&turn));
            }
            "scale" => {
                let x = pos_num(src, toks, &mut i, "scale")?;
                let one = toks.get(i).is_none_or(|t| t.text.parse::<f32>().is_err());
                let s = if one { Vec3::splat(x) } else {
                    Vec3::new(x, pos_num(src, toks, &mut i, "sy")?, pos_num(src, toks, &mut i, "sz")?)
                };
                each(&mut parts, |mesh| mesh.transform(&Affine { position: Vec3::ZERO, rotation: Quat::IDENTITY, scale: s }));
            }
            "mirror" => {
                let ax = toks.get(i).ok_or_else(|| {
                    ShapeError::at(src, mtok.offset, "missing mirror axis (x, y, or z)")
                })?;
                i += 1;
                let ch = ax.text.chars().next().unwrap_or('x').to_ascii_lowercase();
                if !matches!(ch, 'x' | 'y' | 'z') {
                    return Err(ShapeError::at(src, ax.offset, "mirror axis must be x, y, or z"));
                }
                each(&mut parts, |mesh| *mesh = mirror_mesh(mesh, ch));
            }
            "subdiv" => {
                let lv = num(src, toks, &mut i, "subdiv level")?.clamp(0.0, 2.0) as usize;
                if lv > 0 { each(&mut parts, |mesh| *mesh = loop_subdivide(mesh, lv)); }
            }
            "repeat" => {
                let mode = toks.get(i).ok_or_else(|| {
                    ShapeError::at(src, mtok.offset, "missing repeat kind (line, ring, grid)")
                })?;
                i += 1;
                match mode.text.to_ascii_lowercase().as_str() {
                    "line" => {
                        let cnt = copies(src, toks, &mut i, "repeat count")?;
                        let step = Vec3::new(
                            num(src, toks, &mut i, "dx")?,
                            num(src, toks, &mut i, "dy")?,
                            num(src, toks, &mut i, "dz")?,
                        );
                        each(&mut parts, |mesh| *mesh = repeat_line(mesh, cnt, step));
                    }
                    "ring" => {
                        let cnt = copies(src, toks, &mut i, "ring count")?;
                        let rad = num(src, toks, &mut i, "ring radius")?;
                        each(&mut parts, |mesh| *mesh = repeat_ring(mesh, cnt, rad, 0.0));
                    }
                    "grid" => {
                        let nx = copies(src, toks, &mut i, "nx")?;
                        let ny = copies(src, toks, &mut i, "ny")?;
                        let nz = copies(src, toks, &mut i, "nz")?;
                        let step = Vec3::new(
                            num(src, toks, &mut i, "dx")?,
                            num(src, toks, &mut i, "dy")?,
                            num(src, toks, &mut i, "dz")?,
                        );
                        if nx * ny * nz > MOST_COPIES as usize {
                            return Err(ShapeError::at(src, mode.offset, format!("a grid has at most {MOST_COPIES} copies")));
                        }
                        each(&mut parts, |mesh| *mesh = repeat_grid(mesh, [nx, ny, nz], step));
                    }
                    other => {
                        return Err(ShapeError::at(
                            src, mode.offset, format!("unknown repeat mode '{other}'"),
                        ));
                    }
                };
            }
            "part" => {
                let nt = toks.get(i).ok_or_else(|| {
                    ShapeError::at(src, mtok.offset, "missing part name")
                })?;
                i += 1;
                for (_, name, _) in &mut parts { *name = nt.text.to_string(); }
            }
            "mat" => {
                let nt = toks.get(i).ok_or_else(|| {
                    ShapeError::at(src, mtok.offset, "missing material name")
                })?;
                i += 1;
                let mut mat_name = nt.text.to_string();
                while let Some(change) = toks.get(i).filter(|t| is_picture(t.text) || CHANGES.iter().any(|(c, _)| *c == t.text)) {
                    if is_picture(change.text) {
                        mat_name.push_str(&format!(" {}", change.text));
                        i += 1;
                        continue;
                    }
                    let value = toks.get(i + 1).map_or("", |t| t.text);
                    mat_name.push_str(&format!(" {} {value}", change.text));
                    i += 2;
                }
                look(&mat_name).map_err(|why| ShapeError::at(src, nt.offset, why))?;
                for (.., material) in &mut parts { *material = mat_name.clone(); }
            }
            other => {
                return Err(ShapeError::at(
                    src, mtok.offset, format!(
                        "no '{other}' here. After a shape come: at, rot, scale, mirror, subdiv, repeat, part, mat, or '|' and the next stage"
                    ),
                ));
            }
        }
    }
    Ok(parts)
}

fn each(parts: &mut [Part], mut f: impl FnMut(&mut ShapeMesh)) {
    parts.iter_mut().for_each(|(mesh, ..)| f(mesh));
}

fn parse_points3(src: &str, toks: &[Tok<'_>], i: &mut usize) -> Result<Vec<Vec3>, ShapeError> {
    let mut pts = Vec::new();
    while *i + 2 < toks.len() && !is_keyword(toks[*i].text) {
        let x = num(src, toks, i, "point x")?;
        let y = num(src, toks, i, "point y")?;
        let z = num(src, toks, i, "point z")?;
        pts.push(Vec3::new(x, y, z));
        if pts.len() >= 64 { break; }
    }
    if pts.len() < 2 {
        let off = toks.get(*i).map_or(src.len(), |t| t.offset);
        return Err(ShapeError::at(src, off, "need at least 2 3D points"));
    }
    Ok(pts)
}

fn parse_pipe(src: &str, toks: &[Tok<'_>], i: &mut usize) -> Result<ShapeMesh, ShapeError> {
    let r = pos_num(src, toks, i, "pipe radius")?;
    let pts = parse_points3(src, toks, i)?;
    let mut closed = false;
    let mut segs = 12usize;
    while *i < toks.len() {
        match toks[*i].text.to_ascii_lowercase().as_str() {
            "closed" => { closed = true; *i += 1; }
            "segs" => { *i += 1; segs = num(src, toks, i, "segs")?.clamp(3.0, 32.0) as usize; }
            _ => break,
        }
    }
    let sp = Spline::new(SplineKind::CatmullRom, pts, closed, 12);
    Ok(tube_along_spline(&sp, r, segs, (sp.points.len() * 6).clamp(8, 64), !closed))
}

fn parse_lathe(src: &str, toks: &[Tok<'_>], i: &mut usize) -> Result<ShapeMesh, ShapeError> {
    let mut prof = Vec::new();
    while *i + 1 < toks.len() && !is_keyword(toks[*i].text) {
        let r = num(src, toks, i, "lathe radius")?.max(0.0);
        let y = num(src, toks, i, "lathe y")?;
        prof.push(Vec2::new(r, y));
        if prof.len() >= 64 { break; }
    }
    if prof.len() < 2 {
        let off = toks.get(*i).map_or(src.len(), |t| t.offset);
        return Err(ShapeError::at(src, off, "lathe needs at least 2 (r, y) points"));
    }
    let mut segs = 20usize;
    let mut cap = true;
    while *i < toks.len() {
        match toks[*i].text.to_ascii_lowercase().as_str() {
            "segs" => { *i += 1; segs = num(src, toks, i, "segs")?.clamp(6.0, 64.0) as usize; }
            "open" => { cap = false; *i += 1; }
            _ => break,
        }
    }
    Ok(lathe(&prof, segs, cap))
}

/// `plate 0.1 0 0 4 0 4 3 0 3 round ring 0.4`: an outline seen from above, as thick as the first number.
fn parse_plate(src: &str, toks: &[Tok<'_>], i: &mut usize) -> Result<ShapeMesh, ShapeError> {
    let high = pos_num(src, toks, i, "plate height")?;
    let start = toks.get(*i).map_or(src.len(), |t| t.offset);
    let mut flat = Vec::new();
    while toks.get(*i).is_some_and(|t| t.text.parse::<f32>().is_ok()) {
        flat.push(num(src, toks, i, "a corner")?);
    }
    if flat.len() < 6 || flat.len() % 2 != 0 {
        return Err(ShapeError::at(src, start, "a plate needs X Z of 3 corners or more, going around it"));
    }
    let mut outline: Vec<Vec2> = flat.chunks_exact(2).map(|p| Vec2::new(p[0], -p[1])).collect();
    if toks.get(*i).is_some_and(|t| t.text.eq_ignore_ascii_case("round")) {
        *i += 1;
        let around = Spline::new(SplineKind::CatmullRom, outline.iter().map(|p| p.extend(0.0)).collect(), true, 12);
        let count = (outline.len() * 8).clamp(24, 256);
        outline = (0..count).map(|k| around.sample_at_distance(around.total_length * k as f32 / count as f32)).map(|p| Vec2::new(p.x, p.y)).collect();
    }
    let mut hole = Vec::new();
    if toks.get(*i).is_some_and(|t| t.text.eq_ignore_ascii_case("ring")) {
        *i += 1;
        let wide = pos_num(src, toks, i, "ring width")?;
        hole = outline.clone();
        outline = grown(&hole, wide);
    }
    let holes: Vec<&[Vec2]> = if hole.is_empty() { Vec::new() } else { vec![&hole] };
    let mut mesh = extrude_polygon(&outline, &holes, high);
    let lain = |v: Vec3| Vec3::new(v.x, v.z, -v.y);
    mesh.positions.iter_mut().chain(&mut mesh.normals).for_each(|v| *v = lain(*v));
    mesh.apply_box_uvs(1.0);
    mesh.recompute_tangents();
    Ok(mesh)
}

/// The same outline, so many metres further out.
fn grown(outline: &[Vec2], wide: f32) -> Vec<Vec2> {
    let n = outline.len();
    let out = if polygon_area2d(outline) >= 0.0 { wide } else { -wide };
    let side = |a: Vec2, b: Vec2| Vec2::new(b.y - a.y, a.x - b.x).normalize_or(Vec2::ZERO);
    (0..n)
        .map(|k| {
            let (before, at, after) = (outline[(k + n - 1) % n], outline[k], outline[(k + 1) % n]);
            let (a, b) = (side(before, at), side(at, after));
            // Sharp corners go further out than their sides, but not to the moon.
            at + (a + b) * (out / (1.0 + a.dot(b)).max(0.35))
        })
        .collect()
}

fn parse_sweep(src: &str, toks: &[Tok<'_>], i: &mut usize) -> Result<ShapeMesh, ShapeError> {
    let hw = pos_num(src, toks, i, "sweep width")? * 0.5;
    let hh = pos_num(src, toks, i, "sweep height")? * 0.5;
    let pts = parse_points3(src, toks, i)?;
    let mut closed = false;
    if toks.get(*i).is_some_and(|t| t.text.eq_ignore_ascii_case("closed")) {
        closed = true; *i += 1;
    }
    let prof = [Vec2::new(-hw, -hh), Vec2::new(hw, -hh), Vec2::new(hw, hh), Vec2::new(-hw, hh)];
    let sp = Spline::new(SplineKind::CatmullRom, pts, closed, 12);
    Ok(sweep_profile(&sp, &prof, (sp.points.len() * 6).clamp(8, 64), !closed))
}
