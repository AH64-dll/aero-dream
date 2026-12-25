//! Full pipe-delimited shape DSL with transforms, mirror, repeat, lathe/sweep/pipe,
//! named parts/materials, exact error positions, and global text cache (`shape("...")`).
use crate::boolean::{boolean_op, BoolOp};
use crate::dsl_ext::{
    mirror_mesh, prism, repeat_grid, repeat_line, repeat_ring, tokenize, wedge, NamedShape,
    ShapeError, ShapePart, Tok,
};
use crate::mesh::ShapeMesh;
use crate::primitives::{
    beveled_box, capsule, cone, cylinder, icosphere, sweep_profile, torus, tube_along_spline,
};
use crate::primitives_ext::{arch, lathe, rounded_panel, stairs};
use crate::spline::{Spline, SplineKind};
use crate::subdiv::loop_subdivide;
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

    let (mut mesh, mut p_name, mut p_mat) = parse_stage(src, stages[0])?;
    let mut parts = vec![ShapePart {
        name: p_name, material: p_mat, tri_start: 0, tri_count: mesh.tri_count(),
    }];

    for stage in &stages[1..] {
        let op_tok = stage[0];
        let op_low = op_tok.text.to_ascii_lowercase();
        if stage.len() < 2 {
            return Err(ShapeError::at(src, op_tok.offset, "missing shape after operator"));
        }
        let (rhs, rname, rmat) = parse_stage(src, &stage[1..])?;
        match op_low.as_str() {
            "join" | "merge" => {
                let tri_start = mesh.tri_count();
                let tri_count = rhs.tri_count();
                mesh.merge(&rhs);
                parts.push(ShapePart { name: rname, material: rmat, tri_start, tri_count });
            }
            "union" | "plus" | "add" => {
                mesh = boolean_op(&mesh, &rhs, BoolOp::Union);
                p_name = rname; p_mat = rmat;
                parts = vec![ShapePart {
                    name: p_name, material: p_mat, tri_start: 0, tri_count: mesh.tri_count(),
                }];
            }
            "minus" | "sub" | "subtract" | "cut" => {
                mesh = boolean_op(&mesh, &rhs, BoolOp::Difference);
                parts = vec![ShapePart {
                    name: parts[0].name.clone(), material: parts[0].material.clone(),
                    tri_start: 0, tri_count: mesh.tri_count(),
                }];
            }
            "intersect" | "and" => {
                mesh = boolean_op(&mesh, &rhs, BoolOp::Intersection);
                parts = vec![ShapePart {
                    name: parts[0].name.clone(), material: parts[0].material.clone(),
                    tri_start: 0, tri_count: mesh.tri_count(),
                }];
            }
            other => {
                return Err(ShapeError::at(
                    src, op_tok.offset, format!("unknown boolean operator '{other}'"),
                ));
            }
        }
    }
    Ok(NamedShape { mesh, parts })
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

fn parse_stage(src: &str, toks: &[Tok<'_>]) -> Result<(ShapeMesh, String, String), ShapeError> {
    let kind_tok = toks[0];
    let kind = kind_tok.text.to_ascii_lowercase();
    let mut i = 1usize;
    let mut mesh = match kind.as_str() {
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
        other => {
            return Err(ShapeError::at(src, kind_tok.offset, format!("unknown primitive '{other}'")));
        }
    };

    let mut part_name = kind;
    let mut mat_name = "default".to_string();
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
                mesh.transform(&Affine::at(p));
            }
            "rot" => {
                let deg = PI / 180.0;
                let rx = num(src, toks, &mut i, "rx")? * deg;
                let ry = num(src, toks, &mut i, "ry")? * deg;
                let rz = num(src, toks, &mut i, "rz")? * deg;
                mesh.transform(&Affine {
                    position: Vec3::ZERO, rotation: Quat::from_euler(ry, rx, rz), scale: Vec3::ONE,
                });
            }
            "scale" => {
                let s = Vec3::new(
                    pos_num(src, toks, &mut i, "sx")?,
                    pos_num(src, toks, &mut i, "sy")?,
                    pos_num(src, toks, &mut i, "sz")?,
                );
                mesh.transform(&Affine { position: Vec3::ZERO, rotation: Quat::IDENTITY, scale: s });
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
                mesh = mirror_mesh(&mesh, ch);
            }
            "subdiv" => {
                let lv = num(src, toks, &mut i, "subdiv level")?.clamp(0.0, 2.0) as usize;
                if lv > 0 { mesh = loop_subdivide(&mesh, lv); }
            }
            "repeat" => {
                let mode = toks.get(i).ok_or_else(|| {
                    ShapeError::at(src, mtok.offset, "missing repeat kind (line, ring, grid)")
                })?;
                i += 1;
                mesh = match mode.text.to_ascii_lowercase().as_str() {
                    "line" => {
                        let cnt = pos_num(src, toks, &mut i, "repeat count")? as usize;
                        let step = Vec3::new(
                            num(src, toks, &mut i, "dx")?,
                            num(src, toks, &mut i, "dy")?,
                            num(src, toks, &mut i, "dz")?,
                        );
                        repeat_line(&mesh, cnt, step)
                    }
                    "ring" => {
                        let cnt = pos_num(src, toks, &mut i, "ring count")? as usize;
                        let rad = num(src, toks, &mut i, "ring radius")?;
                        repeat_ring(&mesh, cnt, rad, 0.0)
                    }
                    "grid" => {
                        let nx = pos_num(src, toks, &mut i, "nx")? as usize;
                        let ny = pos_num(src, toks, &mut i, "ny")? as usize;
                        let nz = pos_num(src, toks, &mut i, "nz")? as usize;
                        let step = Vec3::new(
                            num(src, toks, &mut i, "dx")?,
                            num(src, toks, &mut i, "dy")?,
                            num(src, toks, &mut i, "dz")?,
                        );
                        repeat_grid(&mesh, [nx, ny, nz], step)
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
                part_name = nt.text.to_string();
            }
            "mat" => {
                let nt = toks.get(i).ok_or_else(|| {
                    ShapeError::at(src, mtok.offset, "missing material name")
                })?;
                i += 1;
                mat_name = nt.text.to_string();
            }
            other => {
                return Err(ShapeError::at(
                    src, mtok.offset, format!("unexpected token '{other}'"),
                ));
            }
        }
    }
    Ok((mesh, part_name, mat_name))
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
