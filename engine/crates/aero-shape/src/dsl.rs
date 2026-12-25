//! Compact text CSG DSL for levels and agents:
//! `box 2 1 3 bevel 0.1 | minus cylinder 0.4 2 at 0 0 1`
use crate::boolean::{boolean_op, BoolOp};
use crate::mesh::ShapeMesh;
use crate::primitives::{beveled_box, capsule, cone, cylinder, icosphere, torus};
use crate::primitives_ext::{arch, rounded_panel, stairs};
use aero_math::{Affine, Quat, Vec3};

/// Evaluates a pipe-delimited CSG expression into a closed triangle mesh.
pub fn eval_dsl(input: &str) -> Result<ShapeMesh, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("empty shape expression".into());
    }
    let stages: Vec<&str> = trimmed.split('|').map(str::trim).filter(|s| !s.is_empty()).collect();
    if stages.is_empty() {
        return Err("empty shape expression".into());
    }
    let mut acc = parse_stage_shape(stages[0])?;
    for stage in &stages[1..] {
        let mut toks = stage.split_whitespace();
        let op_tok = toks.next().ok_or_else(|| "missing boolean operator".to_string())?;
        let op = match op_tok.to_ascii_lowercase().as_str() {
            "union" | "plus" | "add" => BoolOp::Union,
            "minus" | "sub" | "subtract" | "cut" => BoolOp::Difference,
            "intersect" | "and" => BoolOp::Intersection,
            other => return Err(format!("unknown boolean operator '{other}'")),
        };
        let rest: Vec<&str> = toks.collect();
        let rhs = parse_tokens(&rest)?;
        acc = boolean_op(&acc, &rhs, op);
    }
    Ok(acc)
}

fn parse_stage_shape(stage: &str) -> Result<ShapeMesh, String> {
    let toks: Vec<&str> = stage.split_whitespace().collect();
    parse_tokens(&toks)
}

fn num(toks: &[&str], idx: &mut usize, label: &str) -> Result<f32, String> {
    let raw = toks.get(*idx).ok_or_else(|| format!("missing {label}"))?;
    *idx += 1;
    let v: f32 = raw.parse().map_err(|_| format!("invalid number '{raw}' for {label}"))?;
    if !v.is_finite() {
        return Err(format!("non-finite number for {label}"));
    }
    Ok(v)
}

fn pos_num(toks: &[&str], idx: &mut usize, label: &str) -> Result<f32, String> {
    let v = num(toks, idx, label)?;
    if v <= 0.0 {
        return Err(format!("{label} must be > 0, got {v}"));
    }
    Ok(v)
}

fn parse_tokens(toks: &[&str]) -> Result<ShapeMesh, String> {
    if toks.is_empty() {
        return Err("missing primitive name".into());
    }
    let kind = toks[0].to_ascii_lowercase();
    let mut i = 1usize;
    let mut mesh = match kind.as_str() {
        "box" => {
            let sx = pos_num(toks, &mut i, "box width")?;
            let sy = pos_num(toks, &mut i, "box height")?;
            let sz = pos_num(toks, &mut i, "box depth")?;
            let mut bevel = 0.0f32;
            let mut segs = 3usize;
            while i < toks.len() {
                match toks[i].to_ascii_lowercase().as_str() {
                    "bevel" => { i += 1; bevel = num(toks, &mut i, "bevel")?.max(0.0); }
                    "segs" => { i += 1; segs = num(toks, &mut i, "segs")?.clamp(1.0, 12.0) as usize; }
                    _ => break,
                }
            }
            beveled_box(Vec3::new(sx * 0.5, sy * 0.5, sz * 0.5), bevel, segs)
        }
        "sphere" => {
            let r = pos_num(toks, &mut i, "sphere radius")?;
            let mut subdiv = 2usize;
            if toks.get(i).is_some_and(|t| t.eq_ignore_ascii_case("subdiv")) {
                i += 1;
                subdiv = num(toks, &mut i, "subdiv")?.clamp(0.0, 4.0) as usize;
            }
            icosphere(r, subdiv)
        }
        "cylinder" | "cyl" => {
            let r = pos_num(toks, &mut i, "cylinder radius")?;
            let h = pos_num(toks, &mut i, "cylinder height")?;
            let mut segs = 20usize;
            if toks.get(i).is_some_and(|t| t.eq_ignore_ascii_case("segs")) {
                i += 1;
                segs = num(toks, &mut i, "segs")?.clamp(6.0, 64.0) as usize;
            }
            cylinder(r, h, segs)
        }
        "cone" => {
            let r = pos_num(toks, &mut i, "cone radius")?;
            let h = pos_num(toks, &mut i, "cone height")?;
            let mut segs = 20usize;
            if toks.get(i).is_some_and(|t| t.eq_ignore_ascii_case("segs")) {
                i += 1;
                segs = num(toks, &mut i, "segs")?.clamp(6.0, 64.0) as usize;
            }
            cone(r, h, segs)
        }
        "capsule" => {
            let r = pos_num(toks, &mut i, "capsule radius")?;
            let h = num(toks, &mut i, "capsule body height")?.max(0.0);
            capsule(r, h, 16, 6)
        }
        "torus" => {
            let maj = pos_num(toks, &mut i, "torus major radius")?;
            let min = pos_num(toks, &mut i, "torus minor radius")?;
            torus(maj, min, 24, 12)
        }
        "stairs" => {
            let w = pos_num(toks, &mut i, "stairs width")?;
            let h = pos_num(toks, &mut i, "stairs height")?;
            let d = pos_num(toks, &mut i, "stairs depth")?;
            let steps = pos_num(toks, &mut i, "stairs steps")?.clamp(1.0, 64.0) as usize;
            stairs(w, h, d, steps)
        }
        "arch" => {
            let w = pos_num(toks, &mut i, "arch width")?;
            let h = pos_num(toks, &mut i, "arch height")?;
            let d = pos_num(toks, &mut i, "arch depth")?;
            let th = pos_num(toks, &mut i, "arch thickness")?;
            arch(w, h, d, th, 16)
        }
        "panel" => {
            let w = pos_num(toks, &mut i, "panel width")?;
            let h = pos_num(toks, &mut i, "panel height")?;
            let th = pos_num(toks, &mut i, "panel thickness")?;
            let cr = num(toks, &mut i, "panel corner radius")?.max(0.0);
            rounded_panel(w, h, th, cr, 4)
        }
        other => return Err(format!("unknown primitive '{other}'")),
    };

    let mut pos = Vec3::ZERO;
    let mut rot = Quat::IDENTITY;
    let mut scale = Vec3::ONE;
    while i < toks.len() {
        match toks[i].to_ascii_lowercase().as_str() {
            "at" => {
                i += 1;
                pos = Vec3::new(num(toks, &mut i, "x")?, num(toks, &mut i, "y")?, num(toks, &mut i, "z")?);
            }
            "rot" => {
                i += 1;
                let deg = aero_math::PI / 180.0;
                let rx = num(toks, &mut i, "rx")? * deg;
                let ry = num(toks, &mut i, "ry")? * deg;
                let rz = num(toks, &mut i, "rz")? * deg;
                rot = Quat::from_euler(ry, rx, rz);
            }
            "scale" => {
                i += 1;
                scale = Vec3::new(
                    pos_num(toks, &mut i, "sx")?,
                    pos_num(toks, &mut i, "sy")?,
                    pos_num(toks, &mut i, "sz")?,
                );
            }
            other => return Err(format!("unexpected token '{other}' in shape expression")),
        }
    }
    if pos != Vec3::ZERO || rot != Quat::IDENTITY || scale != Vec3::ONE {
        let aff = Affine { position: pos, rotation: rot, scale };
        mesh.transform(&aff);
    }
    Ok(mesh)
}
